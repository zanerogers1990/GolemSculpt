//! Path Traced renders (Phase 5 of docs/renderer-plan.md): Render Picture's
//! light traced the way Cycles traces it, on a graphics card with ray
//! queries (ray.rs says which cards). Nothing here runs while sculpting.
//!
//! **What is traced.** For each sample, a compute pass (path.wgsl) sends a
//! ray from the camera through every pixel. At each surface it meets, it
//! adds the light that reaches that point straight from each light, then
//! bounces on in a direction the surface scatters light into, up to
//! `MOST_BOUNCES` times, twice that for continuing glossy metal
//! reflections. Its picture goes where the raster pass's sample
//! would have gone, so refinement (refine.rs), bloom, the tone curve and the
//! colour table treat it as they treat any picture.
//!
//! **What the rays meet.** The acceleration structures ray.rs builds (one
//! per mesh, from the buffers it is drawn from, and one over the objects as
//! placed), and for the smooth normals and curvature at a hit, each mesh's
//! normals, curvature and faces copied once a render into shared buffers
//! (`Pool`). At a hit the finish itself is run (`surface_material`'s
//! finishes), so clay, metal, wood and plastic look as they do in the
//! viewport, in reflections and bounced light too. Resin is glass.
//!
//! **What it leaves to the hybrid.** Objects shown with paint, and depth of
//! field, are rendered by the Phase 4 pass (ray.rs) until the path tracer
//! learns them (stages 1b and 4 of the plan).

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};

use super::{DrawItem, Gpu, HDR_FORMAT, MeshBuffers};

mod reach;
pub use reach::GlowReach;
mod settle;
pub use settle::Judge;

/// Ordinary bounce limit. Glossy metal can extend this up to twice the
/// limit in `pt_take`. Most paths end sooner (they
/// leave the scene, or carry too little light to go on).
pub const MOST_BOUNCES: u32 = 8;
/// The most light one bounce may add to a pixel's sample: rare paths that
/// find a bright light through a narrow gap otherwise leave lone bright
/// dots for hundreds of samples. Cycles' Clamp Indirect, at its default.
pub const CLAMP_INDIRECT: f32 = 10.0;
/// How far a ray reaches: past anything a scene holds.
const REACH: f32 = 1.0e6;

/// What the camera sees through each pixel, before refinement folds it in.
const OUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Stop When Clean works area by area: the side, in pixels, of the squares
/// a picture is judged and stopped by (`PT_AREA` in path.wgsl, `DN_AREA` in
/// denoise.wgsl). One tracing workgroup per area. A group can stop
/// without waiting for a noisy neighbour or splitting a GPU wave.
pub const AREA: u32 = 8;

/// How many areas a picture of `size` has, across and down.
pub fn areas_in(size: (u32, u32)) -> (u32, u32) {
    (size.0.div_ceil(AREA).max(1), size.1.div_ceil(AREA).max(1))
}

/// What `Path::noise` found of a picture part-way through its samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoiseLeft {
    /// Of the picture's pixels, the share still noisier than the limit.
    pub noisy: f32,
    /// How many of its areas still take samples, of how many.
    pub open: u32,
    pub areas: u32,
}

/// How many samples a picture's areas took (`Path::taken`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplesTaken {
    pub least: u32,
    pub most: u32,
    pub average: f32,
}

/// `SamplesTaken` of a picture of `samples` samples from its areas' counts
/// (`pt_areas`: 0 for an area that took them all).
pub fn taken(areas: &[u32], samples: u32) -> SamplesTaken {
    let of = |a: &u32| if *a == 0 { samples } else { (*a).min(samples) };
    let (mut least, mut most, mut sum) = (samples, 0, 0u64);
    for a in areas {
        let n = of(a);
        (least, most, sum) = (least.min(n), most.max(n), sum + n as u64);
    }
    if areas.is_empty() {
        return SamplesTaken { least: samples, most: samples, average: samples as f32 };
    }
    SamplesTaken { least, most, average: sum as f32 / areas.len() as f32 }
}

/// Brings the sums of a picture of `size` (twelve floats a pixel) whose
/// areas stopped at different counts (`areas`) to what they would be had
/// every area taken `samples`: an area that stopped at fewer is scaled up,
/// so its averages are the same and whoever reads the sums divides them all
/// by one number.
pub fn level(sums: &mut [f32], areas: &[u32], size: (u32, u32), samples: u32) {
    let (across, _) = areas_in(size);
    for (a, &had) in areas.iter().enumerate() {
        if had == 0 || had == samples {
            continue;
        }
        let scale = samples as f32 / had as f32;
        let (ax, ay) = (a as u32 % across * AREA, a as u32 / across * AREA);
        for y in ay..(ay + AREA).min(size.1) {
            let row = (y as usize * size.0 as usize + ax as usize) * 12;
            let end = (y as usize * size.0 as usize + (ax + AREA).min(size.0) as usize) * 12;
            if let Some(pixels) = sums.get_mut(row..end) {
                pixels.iter_mut().for_each(|v| *v *= scale);
            }
        }
    }
}

/// The pass's shader: the surface shader's inputs and finishes, then
/// path.wgsl, with the ray query extensions enabled ahead of them all.
pub fn shader_source() -> String {
    shader_source_with(None)
}

/// The pass's shader, with the paint's code for a palette when `paint` is
/// its part made by paint.rs (`generated`): painted.wgsl, its bindings moved
/// to the pass's own group, and `pt_painted`, which reads the paint at a hit
/// and mixes its materials as a painted pixel does. Without, `pt_painted`
/// is only the finish (no object is painted in such a build).
pub fn shader_source_with(paint: Option<&str>) -> String {
    let mut out = String::from("enable wgpu_ray_query;\nenable wgpu_ray_query_vertex_return;\n");
    out.push_str(include_str!("shader.wgsl"));
    out.push_str(include_str!("sculpt_pbr.wgsl"));
    out.push_str(include_str!("path.wgsl"));
    out.push_str(include_str!("path/caustics.wgsl"));
    // The fog's amounts along a line, for the mist (fog.rs).
    out.push_str(include_str!("fog.wgsl"));
    match paint {
        Some(part) => {
            let mut painted = include_str!("painted.wgsl").to_owned();
            for (from, to) in PAINT_BINDINGS {
                assert!(painted.contains(from), "painted.wgsl binds {from}");
                painted = painted.replace(from, to);
            }
            out.push_str(&painted);
            out.push_str(part);
            out.push_str(PAINT_AT_HITS);
        }
        None => out.push_str(NO_PAINT),
    }
    out
}

/// painted.wgsl's bindings, and where the pass's own group has them.
const PAINT_BINDINGS: [(&str, &str); 3] = [
    ("@group(1) @binding(0) var<storage, read> palette", "@group(1) @binding(10) var<storage, read> palette"),
    ("@group(1) @binding(1) var<storage, read> tables", "@group(1) @binding(11) var<storage, read> tables"),
    ("@group(1) @binding(2) var<uniform> paint_flags", "@group(1) @binding(12) var<uniform> paint_flags"),
];

const NO_PAINT: &str = r#"
// No object is painted in this build.
fn pt_painted(s: Surface, h: PtHit) -> MaterialSample {
    return pt_material(s, PT_FINISH);
}

fn pt_painted_glow(s: Surface, h: PtHit) -> vec3<f32> {
    return vec3<f32>(0.0);
}
"#;

/// The paint at a hit (`pt_paint_at`): its three corners' paint (the composite of
/// paint.rs, sent as the painted pipelines' vertex buffer has it, then
/// prepared as `vs_painted` does), mixed by where the hit is between them,
/// then made a mixture of materials (`paint_from`) and evaluated as a
/// painted pixel is (`evaluate_surface`, the Look's own finish for its share
/// by the `FINISH` this build is made with).
const PAINT_AT_HITS: &str = r#"
// ---- paint at hits (path.rs) ----

// Every traced mesh's paint, four lots of four bytes a vertex (colour and
// coverage; roughness, metal and their weights; two of four material
// weights), as `pt_normals`; only an object drawn painted reads it.
@group(1) @binding(13) var<storage, read> pt_paint: array<vec4<u32>>;

fn pt_paint_at(h: PtHit) -> Paint {
    let w = vec3<f32>(1.0 - h.bary.x - h.bary.y, h.bary.x, h.bary.y);
    var colour = vec4<f32>(0.0);
    var rough_metal = vec4<f32>(0.0);
    var weights_a = vec4<f32>(0.0);
    var weights_b = vec4<f32>(0.0);
    for (var k = 0u; k < 3u; k++) {
        let q = pt_paint[h.corners[k]];
        let c = unpack4x8unorm(q.x);
        colour += vec4<f32>(paint_linear(c.rgb) * c.a, c.a) * w[k];
        let rm = unpack4x8unorm(q.y);
        rough_metal += vec4<f32>(rm.x * rm.z, rm.z, rm.y * rm.w, rm.w) * w[k];
        weights_a += unpack4x8unorm(q.z) * w[k];
        weights_b += unpack4x8unorm(q.w) * w[k];
    }
    return paint_from(colour, rough_metal, weights_a, weights_b, h.object);
}

fn pt_painted(s: Surface, h: PtHit) -> MaterialSample {
    return evaluate_surface(s, pt_paint_at(h));
}

// The glow painted at a hit: each glowing material's, by its share of the
// paint there (what `evaluate_surface` adds of them to the light given
// off), apart from the rest, for aiming at glows as lights.
fn pt_painted_glow(s: Surface, h: PtHit) -> vec3<f32> {
    if (!PAINT_HAS_GLOW) {
        return vec3<f32>(0.0);
    }
    let p = pt_paint_at(h);
    var sum = vec3<f32>(0.0);
    for (var k = 0u; k < 8u; k++) {
        let lane = k & 3u;
        let w = select(p.w_b, p.w_a, k < 4u)[lane];
        if (w > 0.0) {
            let row = select(p.rows_b, p.rows_a, vec4<bool>(k < 4u))[lane];
            sum += glow_slot(row, s) * w;
        }
    }
    return sum;
}
"#;

/// What a painted build of the pass reads besides its own: the palette's
/// rows, each drawn object's local table and which of the paint shows
/// (paint.rs's `Painted`).
pub struct PaintInputs<'a> {
    pub palette: &'a wgpu::Buffer,
    pub tables: &'a wgpu::Buffer,
    pub flags: &'a wgpu::Buffer,
}

/// Camera positions for the sample counts most pictures reach. Each
/// prefix covers the pixel by itself. Continue with Halton for long
/// renders, starting after the centre we already took at sample zero.
const CAMERA: [u32; 256] = include!("path/camera.in");
pub(super) const MAX_BURST: u32 = 128;

pub(super) fn jitter(sample: u32) -> [f32; 2] {
    if let Some(&point) = CAMERA.get(sample as usize) {
        let shift = |x: u32| x as f32 / 65536.0 - 0.5;
        [shift(point & 0xffff), shift(point >> 16)]
    } else {
        super::refine::jitter(sample - CAMERA.len() as u32 + 1)
    }
}

/// The pass's own settings; `PathParams` in path.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct PathParams {
    /// Clip space back to the world, for the view as this sample draws it.
    pub unproject: [[f32; 4]; 4],
    /// x the sample, y the most bounces, z 1 with no backdrop, w how far a
    /// ray reaches.
    pub params: [f32; 4],
    /// x the most light one bounce may add (0 for no limit), y 1 while the
    /// samples are summed for the denoiser, z the HDRI's ambient strength
    /// while its own lights are picked (0 while they are not), w the level
    /// of the HDRI their table is made from (render/envpick.rs).
    pub more: [f32; 4],
    /// The glowing triangles' table: x the objects' triangles between them,
    /// y in how many blocks, z how many objects, w 1 once it is made. The
    /// pass sets it (`trace`).
    pub glow: [u32; 4],
    /// Lens size, focus distance, orthographic eye offset and mode.
    /// Size is a blur fraction in mode 1 and a world radius in mode 2.
    pub lens: [f32; 4],
    /// A burst: x how many samples the pass takes (1 as a rule), y and z
    /// how far `unproject`'s view is moved, in pixels across and down.
    /// w 0 for ordinary folding, negative to update only the sums, or
    /// the sample count to resolve from the sums in this pass.
    pub burst: [f32; 4],
    /// Active tiles, dispatch width, image width in tiles and list base.
    /// A zero first component selects the ordinary rectangular grid.
    pub schedule: [u32; 4],
    /// Two camera offsets per uniform row, relative to the first sample.
    pub offsets: [[f32; 4]; MAX_BURST as usize / 2],
}

/// Bytes to a row of the glowing triangles' table (`pt_glow`).
const GLOW_ROW: u64 = 16;
/// Triangles to a block of the glowing triangles' table (`PT_GLOW_BLOCK`).
const GLOW_BLOCK: u64 = 1024;
/// The most groups a side of a dispatch may have.
const MOST_GROUPS: u64 = 65535;

// Retain spatial locality on dense frames. Balance long lists across rows
// to stay within the dispatch limit with at most one short final row.
fn tile_dispatch(across: u32, down: u32, active: Option<u32>) -> ((u32, u32), [u32; 4]) {
    let total = across * down;
    if let Some(n) = active.filter(|&n| n > 0 && n <= total / 2) {
        let rows = n.div_ceil(MOST_GROUPS as u32);
        let width = n.div_ceil(rows);
        return ((width, rows), [n, width, across, total]);
    }
    ((across, down), [0; 4])
}

/// The pass's settings for a sample: `view_proj` the view as the sample
/// draws it (moved a fraction of a pixel), `sample` its number,
/// `transparent` no backdrop, `denoise` the samples summed for the denoiser,
/// `env` the HDRI's ambient strength while its own lights are picked (0
/// while they are not) and the level of it their table is made from.
/// `burst` is how many samples the pass takes, numbered from `sample` (1 as
/// a rule), and `shift` how far `view_proj` was moved, in pixels: each
/// sample of a burst moves the view its own way in place of that.
#[allow(clippy::too_many_arguments)]
pub fn params(
    view_proj: &[[f32; 4]; 4],
    sample: u32,
    transparent: bool,
    denoise: bool,
    lens: [f32; 4],
    env: [f32; 2],
    burst: u32,
    shift: [f32; 2],
) -> PathParams {
    // Inverted in double precision: with the near plane close the matrix is
    // far from even, and in single precision the rays it gives wander.
    let unproject = glam::Mat4::from_cols_array_2d(view_proj).as_dmat4().inverse().as_mat4();
    let burst = burst.clamp(1, MAX_BURST);
    let mut offsets = [[0.0; 4]; MAX_BURST as usize / 2];
    for k in 1..burst {
        let [x, y] = jitter(sample + k);
        let row = &mut offsets[k as usize / 2];
        let start = (k as usize % 2) * 2;
        row[start..start + 2].copy_from_slice(&[shift[0] - x, shift[1] - y]);
    }
    PathParams {
        offsets,
        schedule: [0; 4],
        unproject: unproject.to_cols_array_2d(),
        params: [sample as f32, MOST_BOUNCES as f32, if transparent { 1.0 } else { 0.0 }, REACH],
        more: [CLAMP_INDIRECT, if denoise { 1.0 } else { 0.0 }, env[0], env[1]],
        glow: [0; 4],
        lens,
        burst: [burst as f32, shift[0], shift[1], 0.0],
    }
}

/// What of the renderer's own the pass reads, at the binding numbers the
/// surface shader gives them (group 0): the shared uniforms, the
/// surroundings and the reflection table.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shared {
    Uniform,
    Texture(wgpu::TextureViewDimension),
    Sampler,
}

const SHARED: [(u32, Shared); 10] = [
    (0, Shared::Uniform),
    (4, Shared::Uniform),
    (5, Shared::Texture(wgpu::TextureViewDimension::Cube)),
    (6, Shared::Sampler),
    (11, Shared::Texture(wgpu::TextureViewDimension::D2)),
    (12, Shared::Sampler),
    (13, Shared::Texture(wgpu::TextureViewDimension::D2)),
    // The view through resin, which a painted resin's code names but never
    // reads under the tracer (it traces the resin itself).
    (19, Shared::Texture(wgpu::TextureViewDimension::D2)),
    // The detail volume the finishes read (detail.rs).
    (20, Shared::Texture(wgpu::TextureViewDimension::D3)),
    (21, Shared::Sampler),
];

pub struct Inputs<'a> {
    pub globals: &'a wgpu::Buffer,
    pub look: &'a wgpu::Buffer,
    pub env: &'a wgpu::TextureView,
    pub env_sampler: &'a wgpu::Sampler,
    pub hdri: &'a wgpu::TextureView,
    pub hdri_sampler: &'a wgpu::Sampler,
    pub dfg: &'a wgpu::TextureView,
    /// Bound as the view through resin (`SHARED`'s 19): a stand-in.
    pub through: &'a wgpu::TextureView,
    pub detail: &'a wgpu::TextureView,
    pub detail_sampler: &'a wgpu::Sampler,
    /// The table the HDRI's lights are picked by (render/envpick.rs).
    pub env_pick: &'a wgpu::TextureView,
}

/// Every traced mesh's positions, normals, curvature and faces one after
/// another, and each object's place among them and in the world; what they
/// were made from; and the glowing triangles' table.
struct Pool {
    positions: wgpu::Buffer,
    normals: wgpu::Buffer,
    curv: wgpu::Buffer,
    corners: wgpu::Buffer,
    objects: wgpu::Buffer,
    /// The painted meshes' paint (`pt_paint`), when any mesh has paint, and
    /// which meshes it holds.
    paint: Option<wgpu::Buffer>,
    painted: std::collections::HashSet<u64>,
    /// Room, in vertices, corners and objects.
    room: (u64, u64, u64),
    /// The renderer's upload count and the meshes of the items, in order.
    made_from: Option<(u64, Vec<u64>)>,
    /// The objects as placed (`objects`), and what they were made from: the
    /// upload count, and each item's mesh and matrix.
    placed: Vec<u8>,
    /// Where each mesh starts among the vertices and corners.
    bases: HashMap<u64, (u64, u64)>,
    /// The objects' triangles between them, how many objects there are, and
    /// the glowing triangles' table (`pt_glow`), with room for that many
    /// and their blocks.
    triangles: u64,
    objects_count: u64,
    glow: Option<(wgpu::Buffer, u64)>,
    /// What the table was last made for (`placed` and the glow's
    /// settings); none until it is made.
    glow_made: Option<Vec<u8>>,
    /// What it should be made for now.
    glow_wanted: Vec<u8>,
}

/// One object's place in the pool and in the world; `ObjectRef` in path.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct ObjectRef {
    vertex_base: u32,
    index_base: u32,
    /// Where its triangles start among every object's, and how many.
    glow_base: u32,
    triangles: u32,
    /// Its matrix by rows, less the last.
    rows: [[f32; 4]; 3],
    /// 1 if it is drawn with its paint.
    painted: u32,
    _pad: [u32; 3],
}

/// Which build of the pass a picture needs: its finish and whether the glow
/// and the fog are on are fixed in each (`PT_FINISH`, `PT_GLOW`, `PT_FOG` in
/// path.wgsl), so the
/// card's compiler leaves out the code of every other finish. A pass with
/// less to hold runs more pixels side by side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variant {
    pub finish: u32,
    pub glow: bool,
    pub fog: bool,
    /// The palette the paint's code is made for (a hash of paint.rs's
    /// `ModuleKey`), 0 for a build with no paint.
    pub paint: u64,
    /// Several samples to a pass (`PT_BURST`): its own build, since the
    /// one-sample pass runs faster without the room for them.
    pub burst: bool,
    /// Light that goes under the surface (`PT_UNDER`, the Look's
    /// Translucency): its own build too, for the same reason.
    pub under: bool,
    /// Glows aimed at as lights (`PT_GLOW_LIGHTS`, path.wgsl's "glows as
    /// lights"), from a table of the glowing triangles made once a
    /// picture: the Look's glow or a painted one, while their Cast Light is
    /// above nothing. `of` knows only the Look's; the renderer adds the
    /// painted ones.
    ///
    /// The first try at this (2026-12-09) sent a shadow ray to one triangle
    /// picked by how much light it gives, and lost at equal time: with a
    /// glow all over a model 53-74% of the picks lay behind the surface
    /// being lit and most of the rest faced away or were hidden, so 1%
    /// reached it. Now several are tried at each point, those that cannot
    /// light it drop out before any ray is sent, and a glow all over the
    /// model is left to the bounces.
    pub lights: bool,
    /// Surfaces and the fog aim at the glows too, while those are a small
    /// part of the scene (`PT_GLOW_NEAR`): with a glow painted on. Without
    /// it only the floor aims, and the build is smaller.
    pub near: bool,
    /// The fog laid low as a mist (`PT_MIST`, the Look's Mist Height under
    /// Whole Scene): its own build, so the fog that fills the scene is
    /// traced exactly as before.
    pub mist: bool,
    pub ggx_floor: bool,
    pub sample_bounces: bool,
    pub caustics: bool,
    pub wear: bool,
}

impl Variant {
    pub fn of(look: &crate::look::LookUniform) -> Variant {
        Variant {
            finish: look.matcap_params[2].round().max(0.0) as u32,
            glow: look.glow.v[2][0] > 0.5,
            fog: look.fog[3] > 0.5 && look.fog[0] > 0.0,
            paint: 0,
            burst: false,
            under: look.under[0] > 0.0,
            ggx_floor: look.under[3] > 0.5,
            sample_bounces: look.light_color[0][3] > 0.0,
            caustics: look.caustics[0] > 0.0,
            wear: look.wear[3] > 0.0,
            // The Look's glow is spread over the model, which it lights well
            // enough by bounces: aiming gives it only the floor's pool.
            lights: look.glow.v[2][0] > 0.5 && look.glow_light[0] > 0.0 && look.floor[0] > 0.5,
            near: false,
            mist: look.fog[3] > 0.5 && look.fog[0] > 0.0 && look.fog_at[3] > 0.0,
        }
    }
}

// Two RGB grids, one for the flux and one for the intermediate blur.
const PHOTON_SIDE: u32 = 512;
const PHOTON_BYTES: u64 = PHOTON_SIDE as u64 * PHOTON_SIDE as u64 * 6 * 4;
type PhotonPasses = [wgpu::ComputePipeline; 3];

struct Build {
    photons: Option<PhotonPasses>,
    module: wgpu::ShaderModule,
    pipeline: wgpu::ComputePipeline,
    glow: Option<[wgpu::ComputePipeline; 2]>,
}

/// The path tracing pass.
pub struct Path {
    building: Option<(Variant, std::thread::JoinHandle<Option<Build>>)>,
    module: wgpu::ShaderModule,
    /// The shader with the paint's code, for each palette met (by
    /// `Variant::paint`).
    paint_modules: Vec<(u64, wgpu::ShaderModule)>,
    layout: wgpu::PipelineLayout,
    /// The builds made so far, and those the card refused.
    pipelines: Vec<(Variant, wgpu::ComputePipeline)>,
    /// For builds with the glow on, the two passes that make the glowing
    /// triangles' table (`cs_glow_power`, `cs_glow_blocks`).
    glow_pipelines: Vec<(Variant, [wgpu::ComputePipeline; 2])>,
    photon_pipelines: Vec<(Variant, PhotonPasses)>,
    photons: Option<wgpu::Buffer>,
    photon_token: wgpu::Buffer,
    refused: Vec<Variant>,
    inputs: wgpu::BindGroupLayout,
    own: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    /// Bound where the glowing triangles' table goes while there is none,
    /// and (apart: that one is written, these only read) where the paint's
    /// buffers go in a build without paint.
    token: wgpu::Buffer,
    paint_token: wgpu::Buffer,
    uniform_token: wgpu::Buffer,
    pool: Option<Pool>,
    /// Where the pass writes, at the picture's size.
    out: Option<(wgpu::TextureView, (u32, u32))>,
    /// Copies what the pass wrote into the picture's own target.
    copy: wgpu::RenderPipeline,
    copy_layout: wgpu::BindGroupLayout,
    /// The samples summed for the denoiser (`pt_sums` in path.wgsl), at the
    /// picture's size, and the denoiser.
    sums: Option<(wgpu::Buffer, (u32, u32))>,
    /// For each area of the picture (`AREA` pixels a side, row by row): 0
    /// while it takes samples, else how many it had when `noise` found it
    /// clean (`pt_areas` in path.wgsl). The second half holds open tile IDs
    /// appended by the latest adaptive check. Only the first half is read back.
    areas: Option<(wgpu::Buffer, (u32, u32))>,
    // Valid only between the last successful adaptive check and a restart.
    active_tiles: Option<u32>,
    pub(super) denoise: super::denoise::Denoise,
    /// What measures how much noise is left (`noise`), made the first time.
    noise: Option<Noise>,
    /// Stop When Clean's look at the denoised picture (path/settle.rs), made
    /// the first time a picture bound for the denoiser is measured.
    settle: Option<settle::Settle>,
    /// How much of the scene its glows cover, told ahead of a picture with a
    /// glow painted on (path/reach.rs).
    reach: reach::Reach,
}

/// Bytes of the noise pass's counts: four numbers.
const COUNTS: u64 = 16;

/// The pass that looks at a picture's noise area by area (`NOISE`), its
/// inputs, and where its counts are read back from.
struct Noise {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    counts: wgpu::Buffer,
    read: wgpu::Buffer,
}

impl Noise {
    fn new(device: &wgpu::Device) -> Noise {
        let storage = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("path noise"),
            entries: &[
                storage(0, true),
                storage(1, false),
                storage(3, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("path noise"),
            source: wgpu::ShaderSource::Wgsl(NOISE.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("path noise"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("path noise"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            })),
            module: &module,
            entry_point: Some("cs_noise"),
            compilation_options: Default::default(),
            cache: None,
        });
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        use wgpu::BufferUsages as U;
        Noise {
            pipeline,
            layout,
            params: buffer("path noise params", 32, U::UNIFORM | U::COPY_DST),
            counts: buffer("path noise counts", COUNTS, U::STORAGE | U::COPY_SRC | U::COPY_DST),
            read: buffer("path noise read", COUNTS, U::MAP_READ | U::COPY_DST),
        }
    }
}

impl Path {
    /// The pass, if the card takes its shader: a driver refusing it leaves
    /// renders to the hybrid pass, never an error the app stops on.
    pub fn new(device: &wgpu::Device) -> Option<Path> {
        let source = shader_source();
        if let Err(why) = validate(&source) {
            log::warn!("the path tracing shader was refused: {why}");
            return None;
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let compute = wgpu::ShaderStages::COMPUTE;
        let buffer_entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: compute,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let inputs = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("path inputs"),
            entries: &SHARED.map(|(binding, kind)| match kind {
                Shared::Uniform => buffer_entry(binding, wgpu::BufferBindingType::Uniform),
                Shared::Texture(view_dimension) => wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: compute,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension,
                        multisampled: false,
                    },
                    count: None,
                },
                Shared::Sampler => wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: compute,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            }),
        });
        let storage = wgpu::BufferBindingType::Storage { read_only: true };
        let own = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("path"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: compute,
                    ty: wgpu::BindingType::AccelerationStructure { vertex_return: true },
                    count: None,
                },
                buffer_entry(1, storage),
                buffer_entry(2, storage),
                buffer_entry(3, storage),
                buffer_entry(4, storage),
                buffer_entry(5, wgpu::BufferBindingType::Uniform),
                buffer_entry(7, wgpu::BufferBindingType::Storage { read_only: false }),
                buffer_entry(8, storage),
                buffer_entry(9, wgpu::BufferBindingType::Storage { read_only: false }),
                buffer_entry(10, storage),
                buffer_entry(11, storage),
                buffer_entry(12, wgpu::BufferBindingType::Uniform),
                buffer_entry(13, storage),
                buffer_entry(15, storage),
                buffer_entry(16, wgpu::BufferBindingType::Storage { read_only: false }),
                wgpu::BindGroupLayoutEntry {
                    binding: 14,
                    visibility: compute,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: compute,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: OUT_FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("path tracing"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("path tracing"),
            bind_group_layouts: &[Some(&inputs), Some(&own)],
            immediate_size: 0,
        });
        // The copy into the picture: one triangle over it, each pixel read as is.
        let read_buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let storage = wgpu::BufferBindingType::Storage { read_only: true };
        let copy_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("path copy"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                read_buffer(1, storage),
                read_buffer(2, storage),
                read_buffer(3, wgpu::BufferBindingType::Uniform),
            ],
        });
        let copy_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("path copy"),
            source: wgpu::ShaderSource::Wgsl(COPY.into()),
        });
        let copy = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("path copy"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("path copy"),
                bind_group_layouts: &[Some(&copy_layout)],
                immediate_size: 0,
            })),
            vertex: wgpu::VertexState {
                module: &copy_module,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &copy_module,
                entry_point: Some("fs"),
                targets: &[Some(HDR_FORMAT.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        if let Some(e) = pollster::block_on(scope.pop()) {
            log::warn!("the path tracing pass could not be made: {e}");
            return None;
        }
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("path params"),
            size: std::mem::size_of::<PathParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let token = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("path glow token"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let paint_token = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("path paint token"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let uniform_token = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("path paint token"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        Some(Path {
            building: None,
            token,
            paint_token,
            uniform_token,
            module,
            paint_modules: Vec::new(),
            layout,
            pipelines: Vec::new(),
            glow_pipelines: Vec::new(),
            photon_pipelines: Vec::new(),
            photons: None,
            photon_token: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("empty caustics"),
                size: 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            refused: Vec::new(),
            inputs,
            own,
            params,
            pool: None,
            out: None,
            copy,
            copy_layout,
            sums: None,
            areas: None,
            active_tiles: None,
            denoise: super::denoise::Denoise::new(device),
            noise: None,
            settle: None,
            reach: Default::default(),
        })
    }

    fn made(&self, variant: Variant) -> bool {
        self.pipelines.iter().any(|(v, _)| *v == variant)
    }

    /// Only a request for this very build can wait for it. In particular,
    /// changing the finish while a build is under way never waits for the old one.
    fn collect_build(&mut self, needed: Option<Variant>) {
        if let Some((key, job)) = &self.building
            && (Some(*key) == needed || job.is_finished())
        {
            let (key, job) = self.building.take().unwrap();
            match job.join() {
                Ok(result) => { self.store_build(key, result); }
                Err(_) => log::warn!("building {key:?} in the background failed; will retry on demand"),
            }
        }
    }

    /// Compile just the current finish, with at most one build in flight.
    /// No scene buffers, samples or acceleration structures move to the worker.
    pub fn warm(&mut self, device: &wgpu::Device, variant: Variant, paint: impl FnOnce() -> String) {
        self.collect_build(None);
        if self.building.is_some() || self.made(variant) || self.refused.contains(&variant) {
            return;
        }
        let device = device.clone();
        let layout = self.layout.clone();
        let table = self.reach.table(variant);
        let module = self.module_for(variant.paint);
        let part = module.is_none().then(paint);
        let job = std::thread::Builder::new().name("path shader".into()).spawn(move || {
            Self::compile(&device, &layout, variant, module, table, || part.unwrap())
        });
        if let Ok(job) = job {
            self.building = Some((variant, job));
        }
    }

    /// While the card stays open, fill the cache in first-use order.
    /// Reuse the parsed paint module. At most one compilation runs at a time.
    pub fn warm_picture(&mut self, device: &wgpu::Device, single: Variant, paint: impl FnOnce() -> String) {
        self.collect_build(None);
        let variant = Variant { burst: self.made(single), ..single };
        self.warm(device, variant, paint);
    }

    /// A render already taking single samples can carry on doing so until
    /// the faster build arrives. The caller counts the samples actually taken.
    pub fn burst_ready(&mut self, device: &wgpu::Device, variant: Variant, paint: impl FnOnce() -> String) -> bool {
        debug_assert!(variant.burst);
        if self.made(variant) {
            return true;
        }
        if self.made(Variant { burst: false, ..variant }) {
            self.warm(device, variant, paint);
            return self.made(variant);
        }
        self.ready(device, variant, paint)
    }

    /// A render needs this build now. Reuse the worker's result or compile
    /// here if no matching job was started.
    pub fn ready(&mut self, device: &wgpu::Device, variant: Variant, paint: impl FnOnce() -> String) -> bool {
        if self.made(variant) {
            return true;
        }
        self.collect_build(Some(variant));
        if self.made(variant) {
            return true;
        }
        if self.refused.contains(&variant) {
            return false;
        }
        let result = Self::compile(device, &self.layout, variant, self.module_for(variant.paint), self.reach.table(variant), paint);
        self.store_build(variant, result)
    }

    fn module_for(&self, paint: u64) -> Option<wgpu::ShaderModule> {
        if paint == 0 {
            return Some(self.module.clone());
        }
        self.paint_modules.iter().find(|(key, _)| *key == paint).map(|(_, m)| m.clone())
    }

    fn store_build(&mut self, variant: Variant, result: Option<Build>) -> bool {
        let Some(build) = result else {
            self.refused.push(variant);
            return false;
        };
        if variant.paint != 0 && self.module_for(variant.paint).is_none() {
            self.paint_modules.push((variant.paint, build.module));
        }
        self.pipelines.push((variant, build.pipeline));
        if let Some(photons) = build.photons {
            self.photon_pipelines.push((variant, photons));
        }
        if let Some(glow) = build.glow {
            self.glow_pipelines.push((variant, glow));
        }
        true
    }

    fn compile(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        variant: Variant,
        module: Option<wgpu::ShaderModule>,
        table: Option<[wgpu::ComputePipeline; 2]>,
        paint: impl FnOnce() -> String,
    ) -> Option<Build> {
        let module = match module {
            Some(module) => module,
            None => Self::paint_module(device, paint())?,
        };
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let lights = variant.lights;
        let mut constants = vec![
            ("PT_FINISH", variant.finish as f64),
            ("PT_GLOW", if variant.glow { 1.0 } else { 0.0 }),
            ("PT_GLOW_LIGHTS", if lights { 1.0 } else { 0.0 }),
            ("PT_GLOW_NEAR", if variant.near { 1.0 } else { 0.0 }),
            ("PT_FOG", if variant.fog { 1.0 } else { 0.0 }),
            ("PT_BURST", if variant.burst { 1.0 } else { 0.0 }),
            ("PT_UNDER", if variant.under { 1.0 } else { 0.0 }),
            ("PT_MIST", if variant.mist { 1.0 } else { 0.0 }),
            ("PT_GGX_FLOOR", if variant.ggx_floor { 1.0 } else { 0.0 }),
            ("PT_SAMPLE_BOUNCES", if variant.sample_bounces { 1.0 } else { 0.0 }),
            ("PT_CAUSTICS", if variant.caustics { 1.0 } else { 0.0 }),
            ("PT_WEAR", if variant.wear { 1.0 } else { 0.0 }),
        ];
        if variant.paint != 0 {
            // The Look's own finish under the paint, as the painted
            // pipelines have it (the numbers are the same).
            constants.push(("PT_PAINT", 1.0));
            constants.push(("FINISH", variant.finish as f64));
        }
        let make = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    // Every pass writes its group's shared memory before reading it.
                    zero_initialize_workgroup_memory: false,
                },
                cache: None,
            })
        };
        let pipeline = make("cs_path");
        let photons = variant.caustics.then(|| [make("cs_photons"), make("cs_focus_x"), make("cs_focus_y")]);
        // The table's two passes, unless they were made ahead (path/reach.rs).
        let glow =
            lights.then(|| table.unwrap_or_else(|| [make("cs_glow_power"), make("cs_glow_blocks")]));
        if let Some(e) = pollster::block_on(scope.pop()) {
            log::warn!("the path tracing pass for {variant:?} could not be made: {e}");
            return None;
        }
        Some(Build { module, pipeline, glow, photons })
    }

    /// Copies the positions, normals, curvature and faces of every mesh
    /// among `items` into the pool, into `encoder` ahead of the pass, unless
    /// they are there already, and writes where each object stands.
    /// `uploads` is the renderer's upload count, which moves whenever any
    /// mesh is sent again (and the acceleration structures are built again
    /// with it, so the faces here match theirs). `glow` is the glow's
    /// settings and `palette` the painted palette's count of changes: the
    /// glowing triangles' table is made again when they or the objects
    /// change. Gives back whether the pool holds them all; a
    /// scene too large for one buffer is left to the hybrid pass.
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        meshes: &HashMap<u64, MeshBuffers>,
        items: &[DrawItem],
        painted: &[bool],
        uploads: u64,
        glow: &crate::look::FinishParams,
        palette: u64,
    ) -> bool {
        let wanted: Vec<u64> = items.iter().map(|i| i.mesh).collect();
        let current =
            self.pool.as_ref().is_some_and(|pool| pool.made_from.as_ref().is_some_and(|(u, ids)| *u == uploads && *ids == wanted));
        if !current && !self.fill(gpu, encoder, meshes, &wanted, uploads) {
            return false;
        }
        let pool = self.pool.as_mut().unwrap();

        // Where each object stands, and where its triangles start among all.
        let mut placed = uploads.to_le_bytes().to_vec();
        for (k, item) in items.iter().enumerate() {
            placed.extend_from_slice(&item.mesh.to_le_bytes());
            placed.extend_from_slice(bytemuck::bytes_of(&item.model));
            placed.push(painted.get(k).copied().unwrap_or(false) as u8);
        }
        if pool.placed != placed {
            let mut triangles = 0u64;
            let table: Vec<ObjectRef> = items
                .iter()
                .enumerate()
                .map(|(k, item)| {
                    let m = item.model;
                    let rows = [
                        [m[0][0], m[1][0], m[2][0], m[3][0]],
                        [m[0][1], m[1][1], m[2][1], m[3][1]],
                        [m[0][2], m[1][2], m[2][2], m[3][2]],
                    ];
                    let Some(&(v, i)) = pool.bases.get(&item.mesh) else {
                        return ObjectRef { glow_base: triangles.min(u32::MAX as u64) as u32, rows, ..Default::default() };
                    };
                    let count = meshes.get(&item.mesh).map_or(0, |mesh| mesh.index_count as u64 / 3);
                    let at = triangles;
                    triangles += count;
                    ObjectRef {
                        vertex_base: v as u32,
                        index_base: i as u32,
                        glow_base: at.min(u32::MAX as u64) as u32,
                        triangles: count.min(u32::MAX as u64) as u32,
                        rows,
                        painted: (painted.get(k).copied().unwrap_or(false) && pool.painted.contains(&item.mesh)) as u32,
                        _pad: [0; 3],
                    }
                })
                .collect();
            gpu.queue.write_buffer(&pool.objects, 0, bytemuck::cast_slice(&table));
            pool.triangles = triangles;
            pool.objects_count = items.len() as u64;
            pool.placed = placed;
        }
        pool.glow_wanted = pool.placed.clone();
        pool.glow_wanted.extend_from_slice(bytemuck::bytes_of(glow));
        pool.glow_wanted.extend_from_slice(&palette.to_le_bytes());
        true
    }

    /// Fills the pool with the meshes `wanted` (each once however many
    /// objects show it), making it larger first if it must be.
    fn fill(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        meshes: &HashMap<u64, MeshBuffers>,
        wanted: &[u64],
        uploads: u64,
    ) -> bool {
        let mut bases: HashMap<u64, (u64, u64)> = HashMap::new();
        let (mut vertices, mut corners) = (0u64, 0u64);
        for id in wanted {
            let Some(mesh) = meshes.get(id) else { continue };
            if mesh.index_count < 3 || bases.contains_key(id) {
                continue;
            }
            bases.insert(*id, (vertices, corners));
            vertices += mesh.vertex_room as u64;
            corners += mesh.index_count as u64;
        }
        if bases.is_empty() {
            return false;
        }
        let limit = gpu.device.limits().max_storage_buffer_binding_size as u64;
        if vertices * 12 > limit || corners * 4 > limit || vertices > u32::MAX as u64 || corners > u32::MAX as u64 {
            log::warn!("the scene is too large to path trace in one go ({vertices} vertices, {corners} corners)");
            return false;
        }

        let device = &gpu.device;
        let objects = wanted.len().max(1) as u64;
        let fits = self.pool.as_ref().is_some_and(|p| p.room.0 >= vertices && p.room.1 >= corners && p.room.2 >= objects);
        if !fits {
            // With room to spare, so a stroke's few new vertices between
            // renders do not make them all again.
            let room = (vertices + vertices / 4, corners + corners / 4, objects.next_power_of_two().max(16));
            let make = |label, size: u64| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: size.max(16),
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            };
            self.pool = Some(Pool {
                positions: make("path positions", (room.0 * 12).min(limit)),
                normals: make("path normals", (room.0 * 12).min(limit)),
                curv: make("path curvature", (room.0 * 4).min(limit)),
                corners: make("path corners", (room.1 * 4).min(limit)),
                objects: make("path objects", room.2 * std::mem::size_of::<ObjectRef>() as u64),
                paint: None,
                painted: Default::default(),
                room,
                made_from: None,
                bases: HashMap::new(),
                placed: Vec::new(),
                triangles: 0,
                objects_count: 0,
                glow: None,
                glow_made: None,
                glow_wanted: Vec::new(),
            });
        }
        let pool = self.pool.as_mut().unwrap();
        // The paint, sixteen bytes a vertex, only while some mesh has any
        // (and fits: else its objects are traced without it).
        let any_paint = bases.keys().any(|id| meshes[id].paint.is_some());
        let paint_room = pool.room.0 * super::paint::STRIDE;
        if !any_paint || paint_room > limit {
            pool.paint = None;
        } else if pool.paint.as_ref().is_none_or(|b| b.size() < paint_room) {
            pool.paint = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("path paint"),
                size: paint_room,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        pool.painted.clear();
        for (id, &(vertex_base, index_base)) in &bases {
            let mesh = &meshes[id];
            let room = mesh.vertex_room as u64;
            encoder.copy_buffer_to_buffer(&mesh.positions, 0, &pool.positions, vertex_base * 12, Some(room * 12));
            encoder.copy_buffer_to_buffer(&mesh.normals, 0, &pool.normals, vertex_base * 12, Some(room * 12));
            encoder.copy_buffer_to_buffer(&mesh.curv, 0, &pool.curv, vertex_base * 4, Some(room * 4));
            encoder.copy_buffer_to_buffer(&mesh.indices, 0, &pool.corners, index_base * 4, Some(mesh.index_count as u64 * 4));
            if let (Some(from), Some(into)) = (&mesh.paint, &pool.paint) {
                let bytes = from.size().min(room * super::paint::STRIDE);
                encoder.copy_buffer_to_buffer(from, 0, into, vertex_base * super::paint::STRIDE, Some(bytes));
                pool.painted.insert(*id);
            }
        }
        pool.bases = bases;
        pool.made_from = Some((uploads, wanted.to_vec()));
        // The objects' table and the glowing triangles' table follow.
        pool.placed.clear();
        pool.glow_made = None;
        true
    }

    /// Traces a sample of the picture against `scene` (ray.rs) and writes
    /// it into `target` (a picture target of the renderer's, `size` big),
    /// after `prepare`.
    #[allow(clippy::too_many_arguments)]
    pub fn trace(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        inputs: &Inputs,
        scene: &wgpu::Tlas,
        params: &PathParams,
        target: &wgpu::TextureView,
        size: (u32, u32),
        variant: Variant,
        paint: Option<PaintInputs>,
    ) {
        let device = &gpu.device;
        // The glowing triangles' table: room for it, and whether it is to be
        // made now (once a picture, or when the objects or the glow change).
        let mut glow = [0u32; 4];
        let mut make_glow = false;
        if variant.lights
            && let Some(pool) = self.pool.as_mut()
        {
            let tris = pool.triangles;
            let blocks = tris.div_ceil(GLOW_BLOCK);
            let limit = device.limits().max_storage_buffer_binding_size as u64;
            // A row (four numbers) a triangle, one a block, and one for the
            // whole.
            let rows = tris + blocks + 1;
            if tris > 0 && rows * GLOW_ROW <= limit && rows < u32::MAX as u64 {
                if pool.glow.as_ref().is_none_or(|(_, room)| *room < rows) {
                    let room = (rows + rows / 4).min(limit / GLOW_ROW);
                    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("path glow"),
                        size: room * GLOW_ROW,
                        usage: wgpu::BufferUsages::STORAGE,
                        mapped_at_creation: false,
                    });
                    pool.glow = Some((buffer, room));
                    pool.glow_made = None;
                }
                glow = [tris as u32, blocks as u32, pool.objects_count as u32, 1];
                // The table is of what this build takes to glow: resin has no
                // painted glows, a build without the Look's glow none of it.
                let mut wanted = pool.glow_wanted.clone();
                wanted.extend_from_slice(&variant.finish.to_le_bytes());
                wanted.push(variant.glow as u8);
                wanted.extend_from_slice(&variant.paint.to_le_bytes());
                make_glow = pool.glow_made.as_ref() != Some(&wanted);
                if make_glow {
                    pool.glow_made = Some(wanted);
                }
            }
        }
        let Some(pool) = &self.pool else { return };
        let Some((_, pipeline)) = self.pipelines.iter().find(|(v, _)| *v == variant) else { return };
        if self.out.as_ref().is_none_or(|(_, s)| *s != size) {
            let view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("path traced"),
                    size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: OUT_FORMAT,
                    usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            self.out = Some((view, size));
        }
        let out = &self.out.as_ref().unwrap().0;
        if self.sums.as_ref().is_none_or(|(_, s)| *s != size) {
            // A pixel's sums when the picture may be denoised; a token
            // otherwise, which the pass never touches.
            let pixels = if super::denoise::Denoise::fits(device, size) { size.0 as u64 * size.1 as u64 } else { 1 };
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("path sums"),
                size: pixels * super::denoise::SUMS,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            self.sums = Some((buffer, size));
        }
        let sums = &self.sums.as_ref().unwrap().0;
        if self.areas.as_ref().is_none_or(|(_, s)| *s != size) {
            self.active_tiles = None;
            let (across, down) = areas_in(size);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("path areas"),
                size: across as u64 * down as u64 * 8, // counts, then open tile IDs
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.areas = Some((buffer, size));
        } else if params.params[0] == 0.0 {
            // A picture drawn afresh: every area takes samples again.
            self.active_tiles = None;
            encoder.clear_buffer(&self.areas.as_ref().unwrap().0, 0, None);
        }
        let areas = &self.areas.as_ref().unwrap().0;
        let (across, down) = areas_in(size);
        let active = self.active_tiles.filter(|_| params.burst[3] != 0.0);
        let (dispatch, schedule) = tile_dispatch(across, down, active);
        let params = PathParams { glow, schedule, ..*params };
        gpu.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let shared: Vec<wgpu::BindGroupEntry> = SHARED
            .iter()
            .map(|&(binding, _)| {
                let resource = match binding {
                    0 => inputs.globals.as_entire_binding(),
                    4 => inputs.look.as_entire_binding(),
                    5 => wgpu::BindingResource::TextureView(inputs.env),
                    6 => wgpu::BindingResource::Sampler(inputs.env_sampler),
                    11 => wgpu::BindingResource::TextureView(inputs.hdri),
                    12 => wgpu::BindingResource::Sampler(inputs.hdri_sampler),
                    13 => wgpu::BindingResource::TextureView(inputs.dfg),
                    19 => wgpu::BindingResource::TextureView(inputs.through),
                    20 => wgpu::BindingResource::TextureView(inputs.detail),
                    21 => wgpu::BindingResource::Sampler(inputs.detail_sampler),
                    _ => unreachable!("binding {binding} is not one the pass reads"),
                };
                wgpu::BindGroupEntry { binding, resource }
            })
            .collect();
        let read = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("path inputs"),
            layout: &self.inputs,
            entries: &shared,
        });
        // Fixed lighting for the entire accumulation. A new scene, camera
        // or look starts again at sample zero, including a new recording frame.
        let focus = variant.caustics && (params.params[0] == 0.0 || self.photons.is_none());
        if focus {
            let map = self.photons.get_or_insert_with(|| device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("resin caustics"),
                size: PHOTON_BYTES,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            encoder.clear_buffer(map, 0, None);
        }
        let own = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("path"),
            layout: &self.own,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: scene.as_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: pool.normals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: pool.curv.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: pool.corners.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: pool.objects.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(out) },
                wgpu::BindGroupEntry { binding: 7, resource: sums.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 8, resource: pool.positions.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: pool.glow.as_ref().map_or(&self.token, |(buffer, _)| buffer).as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: paint.as_ref().map_or(&self.paint_token, |p| p.palette).as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: paint.as_ref().map_or(&self.paint_token, |p| p.tables).as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: paint.as_ref().map_or(&self.uniform_token, |p| p.flags).as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 13,
                    resource: pool.paint.as_ref().unwrap_or(&self.paint_token).as_entire_binding(),
                },
                wgpu::BindGroupEntry { binding: 14, resource: wgpu::BindingResource::TextureView(inputs.env_pick) },
                wgpu::BindGroupEntry { binding: 15, resource: areas.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 16,
                    resource: self.photons.as_ref().unwrap_or(&self.photon_token).as_entire_binding(),
                },
            ],
        });
        if focus {
            let (_, passes) = self.photon_pipelines.iter().find(|(v, _)| *v == variant).unwrap();
            for (pipeline, side) in passes.iter().zip([PHOTON_SIDE * 4, PHOTON_SIDE, PHOTON_SIDE]) {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("resin caustics"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &read, &[]);
                pass.set_bind_group(1, &own, &[]);
                pass.dispatch_workgroups(side / 8, side / 8, 1);
            }
        }
        if make_glow
            && let Some((_, [power, blocks])) = self.glow_pipelines.iter().find(|(v, _)| *v == variant)
        {
            // A group a block of triangles, laid out over two sides when
            // there are more blocks than one side holds; then the blocks.
            let groups = glow[1] as u64;
            let across = groups.min(MOST_GROUPS);
            for (pipeline, size) in [(power, (across as u32, groups.div_ceil(across) as u32)), (blocks, (1, 1))] {
                let mut pass =
                    encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("path glow"), timestamp_writes: None });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &read, &[]);
                pass.set_bind_group(1, &own, &[]);
                pass.dispatch_workgroups(size.0, size.1, 1);
            }
        }
        // If the last check closed every tile, only the resolve remains.
        if active != Some(0) {
            let mut pass =
                encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("path trace"), timestamp_writes: None });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &read, &[]);
            pass.set_bind_group(1, &own, &[]);
            pass.dispatch_workgroups(dispatch.0, dispatch.1, 1);
        }
        if params.burst[3] < 0.0 {
            return; // No intermediate picture requested.
        }
        let copy = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("path copy"),
            layout: &self.copy_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(out) },
                wgpu::BindGroupEntry { binding: 1, resource: sums.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: areas.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: self.params.as_entire_binding() },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("path copy"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.copy);
        pass.set_bind_group(0, &copy, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Whether a picture of `size` can be denoised (its sums fit the card).
    pub fn can_denoise(device: &wgpu::Device, size: (u32, u32)) -> bool {
        super::denoise::Denoise::fits(device, size)
    }

    /// Denoises the picture of `samples` samples the pass summed (with
    /// `params` saying so) into `target`'s colour.
    pub fn denoise(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (u32, u32),
        samples: u32,
        preview: bool,
    ) {
        if let (Some((sums, at)), Some((areas, of))) = (&self.sums, &self.areas)
            && *at == size
            && *of == size
        {
            self.denoise.run(gpu, encoder, sums, areas, size, samples, target, preview);
        }
    }

    /// The sums of a picture of `size` and `samples` samples (path.wgsl's
    /// `pt_sums`: twelve floats a pixel), read back from the card, for
    /// Intel's denoiser (oidn.rs). Where areas stopped early (Stop When
    /// Clean), theirs are brought to `samples` (`level`), so each pixel's
    /// averages are its sums over `samples`. Waits for the card.
    /// Keep the original area counts for estimating uncertainty after scaling.
    pub fn read_sums(&self, gpu: &Gpu, size: (u32, u32), samples: u32) -> Option<(Vec<f32>, Vec<u32>)> {
        let (sums, at) = self.sums.as_ref()?;
        if *at != size || !Self::can_denoise(&gpu.device, size) {
            return None;
        }
        let mut data: Vec<f32> = read_back(gpu, sums, size.0 as u64 * size.1 as u64 * super::denoise::SUMS)?;
        let areas = self.read_areas(gpu, size)?;
        if areas.iter().any(|a| *a != 0) {
            level(&mut data, &areas, size, samples);
        }
        Some((data, areas))
    }

    /// Each area's count (`pt_areas`), read back from the card.
    fn read_areas(&self, gpu: &Gpu, size: (u32, u32)) -> Option<Vec<u32>> {
        let (areas, of) = self.areas.as_ref()?;
        if *of != size {
            return None;
        }
        read_back(gpu, areas, areas.size() / 2)
    }

    /// Each area's count for a picture of `size` (`pt_areas`: 0 for one
    /// still taking samples, else how many it had when it was found clean),
    /// row by row (`areas_in`). Waits for the card.
    pub fn areas(&self, gpu: &Gpu, size: (u32, u32)) -> Option<Vec<u32>> {
        self.read_areas(gpu, size)
    }

    /// Looks at how much noise is left in a picture of `size` after
    /// `samples` samples, area by area (`NOISE`), and has each area that is
    /// clean take no more: one where no more than `share` of the pixels are
    /// still less sure of their brightness than `limit`. Gives back what is
    /// left. Needs the samples summed (`params`' denoise), as for the
    /// denoiser. Waits for the card, which has only a few numbers to give
    /// back.
    pub fn noise(&mut self, gpu: &Gpu, size: (u32, u32), samples: u32, limit: f32, share: f32) -> Option<NoiseLeft> {
        let (sums, at) = self.sums.as_ref()?;
        let (areas, of) = self.areas.as_ref()?;
        if *at != size || *of != size || samples < 2 || !Self::can_denoise(&gpu.device, size) {
            return None;
        }
        self.active_tiles = None;
        let noise = self.noise.get_or_insert_with(|| Noise::new(&gpu.device));
        let params: [u32; 8] = [size.0, size.1, samples, limit.to_bits(), AREA, share.to_bits(), 0, 0];
        gpu.queue.write_buffer(&noise.params, 0, bytemuck::cast_slice(&params));
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("path noise"),
            layout: &noise.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: sums.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: noise.counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: noise.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: areas.as_entire_binding() },
            ],
        });
        let (across, down) = areas_in(size);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&noise.counts, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&noise.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(across.div_ceil(8), down.div_ceil(8), 1);
        }
        encoder.copy_buffer_to_buffer(&noise.counts, 0, &noise.read, 0, COUNTS);
        gpu.queue.submit([encoder.finish()]);
        let slice = noise.read.slice(..);
        let (send, mapped) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = send.send(r);
        });
        gpu.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).ok()?;
        mapped.recv().ok()?.ok()?;
        let counts: [u32; 4] = bytemuck::pod_read_unaligned(&slice.get_mapped_range().ok()?);
        noise.read.unmap();
        let pixels = (size.0 as f32 * size.1 as f32).max(1.0);
        self.active_tiles = Some(counts[1]);
        Some(NoiseLeft { noisy: counts[0] as f32 / pixels, open: counts[1], areas: across * down })
    }

    /// Puts `light`, denoised by Intel's denoiser, into `target`'s colour.
    pub fn show_light(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        light: &[f32],
        size: (u32, u32),
        target: &wgpu::TextureView,
    ) {
        self.denoise.show(gpu, encoder, light, size, target);
    }

    /// Lets go of the pool and the pass's picture once a render is done.
    pub fn release(&mut self) {
        self.pool = None;
        self.out = None;
        self.sums = None;
        self.areas = None;
        self.active_tiles = None;
        self.photons = None;
        self.denoise.release();
        if let Some(settle) = &mut self.settle {
            settle.release();
        }
    }
}

/// Looks at a picture's noise area by area, from the sums the pass keeps
/// (`pt_sum`), one area to each of its workers. A pixel is noisy while its
/// brightness is still unsure by more than the limit. Unsure is the standard
/// error of its mean (how far the samples' average may yet be from where
/// they settle), against the square root of that average, as Cycles' noise
/// threshold measures it: a grain in the dark shows as much as a larger one
/// in the light. An area with no more than its share of noisy pixels is
/// clean: its count is set to the samples it has had, and the path pass
/// traces it no more. Counted over the areas still open: their noisy pixels,
/// and how many stay open.
const NOISE: &str = r#"
struct NoiseParams {
    size: vec2<u32>,
    samples: u32,
    limit: u32,
    // x an area's side in pixels; y (a float's bits) the share of an area's
    // pixels that may still be noisy when it is found clean.
    area: vec4<u32>,
};

@group(0) @binding(0) var<storage, read> sums: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> counts: array<atomic<u32>, 4>;
@group(0) @binding(2) var<uniform> p: NoiseParams;
@group(0) @binding(3) var<storage, read_write> areas: array<u32>;

@compute @workgroup_size(8, 8)
fn cs_noise(@builtin(global_invocation_id) id: vec3<u32>) {
    let side = p.area.x;
    let across = (p.size.x + side - 1u) / side;
    let down = (p.size.y + side - 1u) / side;
    if (id.x >= across || id.y >= down) {
        return;
    }
    let a = id.y * across + id.x;
    if (areas[a] > 0u) {
        return;
    }
    let first = id.xy * side;
    let last = min(first + vec2<u32>(side), p.size);
    let n = f32(p.samples);
    let limit = bitcast<f32>(p.limit);
    var noisy = 0u;
    for (var y = first.y; y < last.y; y++) {
        for (var x = first.x; x < last.x; x++) {
            let light = sums[(y * p.size.x + x) * 3u];
            let mean = dot(light.xyz, vec3<f32>(0.2126729, 0.7151522, 0.0721750)) / n;
            let spread = max(light.w / n - mean * mean, 0.0);
            let unsure = sqrt(spread / n) / sqrt(max(mean, 0.0) + 1e-3);
            // A dark wire against a dark backdrop can look noise-free
            // before its coverage settles. Reserve a second camera prefix
            // for mixed silhouettes. A flat shadow catcher has a unit
            // normal even where its shadow makes alpha fractional.
            let guide = sums[(y * p.size.x + x) * 3u + 2u];
            let partial = p.samples < 128u && guide.w > 0.0 && guide.w < n
                && dot(guide.xyz, guide.xyz) < 0.99 * n * n
                // The fading floor and backdrop both have white albedo
                // and no horizontal normal component. Skip that transition.
                && (any(guide.xz != vec2<f32>(0.0)) || any(sums[(y * p.size.x + x) * 3u + 1u].xyz != vec3<f32>(n)));
            if (unsure > limit || partial) {
                noisy++;
            }
        }
    }
    let pixels = (last.x - first.x) * (last.y - first.y);
    if (f32(noisy) <= bitcast<f32>(p.area.y) * f32(pixels)) {
        areas[a] = p.samples;
        return;
    }
    atomicAdd(&counts[0], noisy);
    // Append to the second half of the area buffer using the existing
    // open counter. Each live tile owns exactly one slot.
    let slot = atomicAdd(&counts[1], 1u);
    areas[across * down + slot] = a;
}
"#;

const COPY: &str = r#"
@group(0) @binding(0) var traced: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> sums: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> areas: array<u32>;
// The ninth vec4 of PathParams is burst. Its w holds the sample count to show.
@group(0) @binding(3) var<uniform> params: array<vec4<f32>, 9>;
const COPY_AREA: u32 = 8u;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4<f32>(p, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let shown = params[8].w;
    if (shown > 0.0) {
        let p = vec2<u32>(pos.xy);
        let width = textureDimensions(traced).x;
        let across = (width + COPY_AREA - 1u) / COPY_AREA;
        let had = areas[p.y / COPY_AREA * across + p.x / COPY_AREA];
        let i = (p.y * width + p.x) * 3u;
        return vec4<f32>(sums[i].rgb, sums[i + 2u].w) / select(shown, f32(had), had > 0u);
    }
    return textureLoad(traced, vec2<i32>(pos.xy), 0);
}
"#;

/// The first `bytes` of `buffer`, read back from the card. Waits for it.
fn read_back<T: Pod>(gpu: &Gpu, buffer: &wgpu::Buffer, bytes: u64) -> Option<Vec<T>> {
    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("path read"),
        size: bytes,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, bytes);
    gpu.queue.submit([encoder.finish()]);
    let slice = staging.slice(..);
    let (send, mapped) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = send.send(r);
    });
    gpu.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).ok()?;
    mapped.recv().ok()?.ok()?;
    let data = bytemuck::cast_slice::<u8, T>(&slice.get_mapped_range().ok()?).to_vec();
    staging.unmap();
    Some(data)
}

/// Checks the path tracing shader with naga as the card would, without the card.
pub fn validate(source: &str) -> Result<naga::valid::ModuleInfo, String> {
    let module = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
    let capabilities = naga::valid::Capabilities::RAY_QUERY | naga::valid::Capabilities::RAY_HIT_VERTEX_POSITION;
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), capabilities)
        .validate(&module)
        .map_err(|e| e.emit_to_string(source))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The old Sobol recurrence gives one direction number for each bit
    // of the index. Both transforms are linear over XOR, so agreement on
    // those 32 inputs covers all u32 indices. Have naga evaluate the
    // actual shader expressions as constants, without a graphics card.
    #[test]
    fn sobol_directions_match_the_recurrence() {
        let body = include_str!("path.wgsl")
            .split_once("fn pt_sobol1(i: u32) -> u32 {").unwrap().1
            .split_once('}').unwrap().0;
        let (steps, result) = body.split_once("return ").unwrap();
        let steps = steps.replace("let ", "const ");
        let result = result.trim().trim_end_matches(';');
        let mut direction = 1u32 << 31;
        for bit in 0..32 {
            let index = 1u32 << bit;
            let check = format!("const i = {index}u; {steps} const_assert {result} == {direction}u;");
            naga::front::wgsl::parse_str(&check).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&check)));
            direction ^= direction >> 1;
        }
    }

    #[test]
    fn the_path_shader_is_valid() {
        if let Err(why) = validate(&shader_source()) {
            panic!("{why}");
        }
        if let Err(why) = validate(COPY) {
            panic!("adaptive resolve: {why}");
        }
        if let Err(why) = validate(NOISE) {
            panic!("the noise measure: {why}");
        }
    }

    #[test]
    fn optional_optics_have_distinct_pipelines_and_matching_grid_sizes() {
        let mut look = crate::look::LookUniform::zeroed();
        let plain = Variant::of(&look);
        assert!(!plain.caustics && !plain.wear);
        look.caustics[0] = 1.0;
        let focus = Variant::of(&look);
        assert!(focus.caustics && focus != plain);
        look.wear[3] = 0.5;
        assert_ne!(focus, Variant::of(&look));
        let shader = include_str!("path/caustics.wgsl");
        assert!(shader.contains(&format!("const PT_GRID: u32 = {PHOTON_SIDE}u;")));
        assert_eq!(PHOTON_SIDE % 8, 0);
        assert_eq!(PHOTON_BYTES, 6 * 1024 * 1024);
    }

    /// Glows are aimed at as lights only while there is a glow and its Cast
    /// Light is above nothing.
    #[test]
    fn a_glow_is_aimed_at_while_it_casts_light() {
        let mut look = crate::look::LookUniform::zeroed();
        assert!(!Variant::of(&look).lights);
        look.glow.v[2][0] = 1.0;
        let shown = Variant::of(&look);
        assert!(shown.glow && !shown.lights, "Cast Light at nothing: the glow only shows");
        look.glow_light[0] = 1.0;
        assert!(!Variant::of(&look).lights, "no floor to light: bounces light the model as well");
        look.floor[0] = 1.0;
        let pooled = Variant::of(&look);
        assert!(pooled.lights && !pooled.near, "a glow all over the model: the floor's pool only");
        look.glow.v[2][0] = 0.0;
        assert!(!Variant::of(&look).lights, "no glow of the Look's: the renderer adds the painted ones");
    }

    /// A painted glow can be told from the rest of the paint's light, so it
    /// can be aimed at; a palette with none leaves the code out.
    #[test]
    fn a_painted_glow_is_told_from_the_rest_of_the_paint() {
        use crate::materials::Kind;
        let with = super::super::paint::generated(&[Kind::Clay, Kind::Glow].into_iter().collect(), &[]);
        let without = super::super::paint::generated(&[Kind::Clay].into_iter().collect(), &[]);
        assert!(with.contains("const PAINT_HAS_GLOW: bool = true;"));
        assert!(with.contains("return finish_glow(s, e.params).emission;"));
        assert!(without.contains("const PAINT_HAS_GLOW: bool = false;") && !without.contains("finish_glow"));
        for part in [with, without] {
            if let Err(why) = validate(&shader_source_with(Some(&part))) {
                panic!("{why}");
            }
        }
    }

    /// The pass's layout holds exactly what its shader reads of the
    /// renderer's own bindings: a finish that starts reading another
    /// texture would otherwise only fail on the card.
    #[test]
    fn the_layout_holds_what_the_shader_reads() {
        // The build without paint, and one with every kind of material
        // painted: between them they read every binding laid out.
        use crate::materials::Kind;
        let kinds = [Kind::Plain, Kind::Lure, Kind::Metal, Kind::Clay, Kind::Wood, Kind::Resin, Kind::Glow].into_iter().collect();
        let painted = super::super::paint::generated(&kinds, &[]);
        let mut read = Vec::new();
        for source in [shader_source(), shader_source_with(Some(&painted))] {
            let module = naga::front::wgsl::parse_str(&source).unwrap();
            let info = validate(&source).unwrap();
            let entry = module.entry_points.iter().position(|e| e.name == "cs_path").expect("cs_path");
            let function = info.get_entry_point(entry);
            read.extend(
                module
                    .global_variables
                    .iter()
                    .filter(|(handle, _)| !function[*handle].is_empty())
                    .filter_map(|(_, global)| global.binding.as_ref())
                    .filter(|binding| binding.group == 0)
                    .map(|binding| binding.binding),
            );
        }
        read.sort_unstable();
        read.dedup();
        let laid_out: Vec<u32> = SHARED.iter().map(|(binding, _)| *binding).collect();
        assert_eq!(read, laid_out);
    }

    #[test]
    fn a_burst_visits_the_same_camera_positions_as_single_samples() {
        assert_eq!(jitter(0), [0.0; 2]);
        let identity = glam::Mat4::IDENTITY.to_cols_array_2d();
        for first in [0, 17, 128, 243, 256, 1072] {
            let base = jitter(first);
            let p = params(&identity, first, false, false, [0.0; 4], [0.0; 2], MAX_BURST, base);
            for k in 0..MAX_BURST as usize {
                let want = jitter(first + k as u32);
                for axis in 0..2 {
                    let actual = base[axis] - p.offsets[k / 2][2 * (k % 2) + axis];
                    assert!((actual - want[axis]).abs() < 1e-7);
                    assert!((-0.5..0.5).contains(&want[axis]));
                }
            }
        }
        assert!(include_str!("path.wgsl").contains(&format!("offsets: array<vec4<f32>, {}>", MAX_BURST / 2)));
    }

    #[test]
    fn camera_samples_resolve_subpixel_edges() {
        // Cut a unit pixel at different angles and compare the fraction
        // of samples on one side with the area of that part of the pixel.
        let error = |positions: fn(u32) -> [f32; 2], count: u32| {
            let mut sum = 0.0;
            for slope in -32..=32 {
                let m = (slope as f32 + 0.5) / 32.5;
                let a = m.abs();
                for step in 0..128 {
                    let cut = (step as f32 + 0.5) * (1.0 + a) / 128.0;
                    let sq = |x: f32| x.max(0.0).powi(2);
                    let area = (sq(cut) - sq(cut - 1.0) - sq(cut - a)) / (2.0 * a);
                    let hits = (0..count).filter(|&k| {
                        let [x, y] = positions(k);
                        x + m * y + (1.0 + a) * 0.5 < cut
                    }).count();
                    sum += (hits as f32 / count as f32 - area).powi(2);
                }
            }
            sum
        };
        for n in [16, 32, 64, 128, 256] {
            let before = error(super::super::refine::jitter, n);
            let after = error(jitter, n);
            assert!(after < 0.65 * before, "{n} samples, squared error {before} -> {after}");
        }
    }

    #[test]
    fn camera_samples_cover_thin_horizontal_and_vertical_wires() {
        // A wire wider than the largest gap must hit at least one ray,
        // even when it straddles the boundary between adjacent pixels.
        for (n, limit) in [(64, 3.3), (256, 3.5)] {
            for axis in 0..2 {
                let mut x: Vec<_> = (0..n).map(|k| jitter(k)[axis]).collect();
                x.sort_by(f32::total_cmp);
                let wrap = x[0] + 1.0 - x[x.len() - 1];
                let gap = x.windows(2).map(|w| w[1] - w[0]).fold(wrap, f32::max);
                assert!(gap * (n as f32) < limit, "{n} samples on axis {axis}: gap {gap}");
            }
        }
    }

    #[test]
    fn params_carry_the_sample_and_the_backdrop() {
        let identity = glam::Mat4::IDENTITY.to_cols_array_2d();
        let p = params(&identity, 7, true, true, [0.0; 4], [0.0; 2], 1, [0.0; 2]);
        assert_eq!(p.burst, [1.0, 0.0, 0.0, 0.0]);
        // A burst: so many samples from this one on, and the view's shift.
        let b = params(&identity, 40, false, true, [0.0; 4], [0.0; 2], 8, [0.25, -0.5]);
        assert_eq!((b.params[0], b.burst), (40.0, [8.0, 0.25, -0.5, 0.0]));
        assert_eq!(params(&identity, 3, false, false, [0.0; 4], [0.0; 2], 0, [0.0; 2]).burst[0], 1.0);
        assert_eq!(p.more[1], 1.0);
        assert_eq!(p.params[0], 7.0);
        assert_eq!(p.params[1], MOST_BOUNCES as f32);
        assert_eq!(p.params[2], 1.0);
        assert_eq!(params(&identity, 0, false, false, [0.0; 4], [0.0; 2], 1, [0.0; 2]).params[2], 0.0);
        assert_eq!(std::mem::size_of::<PathParams>(), 160 + MAX_BURST as usize * 8);
        assert_eq!(std::mem::size_of::<ObjectRef>(), 80);
    }

    #[test]
    fn sparse_tiles_fit_dispatch_limits_and_dense_grids_stay_in_order() {
        assert_eq!(tile_dispatch(11, 7, None), ((11, 7), [0; 4]));
        assert_eq!(tile_dispatch(11, 7, Some(39)), ((11, 7), [0; 4]));
        assert_eq!(tile_dispatch(11, 7, Some(1)), ((1, 1), [1, 1, 11, 77]));
        for n in [65535, 65536, 65537, 131071, 524288] {
            let ((x, y), schedule) = tile_dispatch(1024, 1024, Some(n));
            assert!(x <= 65535 && y <= 65535 && x * y >= n && x * y - n < y);
            assert_eq!(schedule, [n, x, 1024, 1024 * 1024]);
        }
    }

    #[test]
    fn a_picture_is_cut_into_areas_the_shaders_agree_on() {
        assert_eq!(areas_in((1920, 1009)), (240, 127));
        assert_eq!(areas_in((8, 8)), (1, 1));
        assert_eq!(areas_in((9, 1)), (2, 1));
        // The path pass, the denoiser and the noise pass all number the
        // areas alike: the same side, row by row.
        let side = format!("u32 = {AREA}u;");
        assert!(COPY.contains(&format!("const COPY_AREA: {side}")));
        assert_eq!(std::mem::offset_of!(PathParams, burst), 8 * 16);
        assert!(include_str!("path.wgsl").contains(&format!("const PT_AREA: {side}")));
        assert!(include_str!("denoise.wgsl").contains(&format!("const DN_AREA: {side}")));
    }

    #[test]
    fn an_open_area_counts_as_having_taken_every_sample() {
        let t = taken(&[0, 32, 64, 0], 100);
        assert_eq!((t.least, t.most), (32, 100));
        assert!((t.average - 74.0).abs() < 1e-4);
        // Nothing stopped early: every area took them all.
        assert_eq!(taken(&[0, 0], 48), SamplesTaken { least: 48, most: 48, average: 48.0 });
        assert_eq!(taken(&[], 48), SamplesTaken { least: 48, most: 48, average: 48.0 });
    }

    #[test]
    fn levelling_scales_only_the_areas_that_stopped_early() {
        // 12 by 10 pixels: two areas across and two down, the right and
        // bottom ones cut short by the picture's edge.
        let size = (12, 10);
        assert_eq!(areas_in(size), (2, 2));
        let mut sums = vec![1.0f32; 12 * 10 * 12];
        level(&mut sums, &[0, 50, 100, 25], size, 100);
        let at = |x: usize, y: usize| sums[(y * 12 + x) * 12];
        assert_eq!(at(0, 0), 1.0, "still open: as it was");
        assert_eq!(at(7, 7), 1.0);
        assert_eq!(at(8, 0), 2.0, "stopped at half: doubled");
        assert_eq!(at(11, 7), 2.0);
        assert_eq!(at(0, 8), 1.0, "stopped at the last sample: as it was");
        assert_eq!(at(8, 8), 4.0, "stopped at a quarter");
        assert_eq!(at(11, 9), 4.0);
        // Every one of a pixel's twelve numbers, and no pixel twice.
        assert!(sums[(8 * 12 + 8) * 12..(8 * 12 + 9) * 12].iter().all(|v| *v == 4.0));
        assert_eq!(sums.iter().filter(|v| **v == 2.0).count(), 4 * 8 * 12);
        assert_eq!(sums.iter().filter(|v| **v == 4.0).count(), 4 * 2 * 12);
    }

    fn ray_device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })) else {
            println!("no graphics card");
            return None;
        };
        if !adapter.features().contains(super::super::ray::FEATURES) {
            println!("no ray tracing on this card");
            return None;
        }
        let (device, _queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: super::super::ray::FEATURES,
            required_limits: adapter.limits(),
            // SAFETY: the experimental features are asked for knowingly, to
            // find out whether the pass is made with them.
            experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
            ..Default::default()
        }))
        .expect("device");
        Some((device, _queue))
    }

    /// Check the actual worker, including the handoff and the second
    /// pipeline a render requests when it can take several samples at once.
    #[test]
    #[ignore]
    fn warm_path_and_burst_on_card() {
        use std::time::Instant;
        let Some((device, _queue)) = ray_device() else { return };
        let start = Instant::now();
        let mut path = Path::new(&device).unwrap();
        let setup = start.elapsed();
        let single = Variant::of(&crate::look::LookUniform::zeroed());
        let burst = Variant { burst: true, ..single };
        let no_paint = || panic!("unpainted build requested paint");
        let start = Instant::now();
        path.warm(&device, single, no_paint);
        let scheduled = start.elapsed();
        assert!(path.building.is_some());
        path.warm(&device, single, no_paint);
        assert!(path.ready(&device, single, no_paint));
        assert!(path.building.is_none());
        let built = start.elapsed();
        let start = Instant::now();
        assert!(path.ready(&device, single, no_paint));
        let reuse = start.elapsed();
        let start = Instant::now();
        path.warm_picture(&device, single, no_paint);
        assert_eq!(path.building.as_ref().unwrap().0, burst);
        let switch = start.elapsed();
        assert!(path.building.is_some());
        assert!(path.ready(&device, single, no_paint));
        assert!(path.ready(&device, burst, no_paint));
        assert!(path.burst_ready(&device, burst, no_paint));
        assert_eq!(path.pipelines.len(), 2);
        println!("Setup {setup:?}, queued {scheduled:?}, first build {built:?}, reuse {reuse:?}, burst requested {switch:?}, burst ready {:?}", start.elapsed());

        let painted = Variant { paint: 7, finish: 3, ..single };
        path.warm(&device, painted, || super::super::paint::generated(&[crate::materials::Kind::Clay].into_iter().collect(), &[]));
        assert!(path.ready(&device, painted, || panic!("built the same palette twice")));
        assert!(path.module_for(7).is_some());
        path.warm_picture(&device, painted, || panic!("reparsed paint for a burst"));
        assert!(path.ready(&device, Variant { burst: true, ..painted }, no_paint));
        assert_eq!(path.pipelines.len(), 4);
    }

    /// Whether the pass is made on this card: the shader compiles for it and
    /// its layout matches. Needs the card, so it is run by name:
    /// `cargo test --release path::tests -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_pass_is_made_on_a_card_with_ray_queries() {
        let Some((device, _queue)) = ray_device() else { return };
        let mut path = Path::new(&device).expect("the path tracing pass was refused");
        // The pass that looks at the noise area by area is made the first
        // time a picture is measured: here, so the card's word on it is known.
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let _noise = Noise::new(&device);
        if let Some(e) = pollster::block_on(scope.pop()) {
            panic!("the noise pass was refused: {e}");
        }
        // Every finish (resin is 6), with the glow and without, with fog
        // and without.
        // And with paint of every kind of material.
        use crate::materials::Kind;
        let kinds = [Kind::Plain, Kind::Lure, Kind::Metal, Kind::Clay, Kind::Wood, Kind::Resin, Kind::Glow].into_iter().collect();
        let part = super::super::paint::generated(&kinds, &[]);
        // The glowing triangles' table's two passes made ahead of any build
        // (path/reach.rs), with paint and without: the builds below that
        // match then take these.
        for (finish, glow, paint) in [(3, false, 7), (0, true, 0)] {
            let started = std::time::Instant::now();
            let variant = Variant { finish, glow, fog: false, paint, burst: false, under: false, lights: false, near: false, mist: false, ggx_floor: false, sample_bounces: false, caustics: false, wear: false };
            assert!(path.glow_table(&device, variant, || part.clone()).is_some(), "the table for {variant:?} refused");
            println!("the table's passes for finish {finish}, glow {glow}, paint {paint}: made in {:.0?}", started.elapsed());
        }
        for finish in 0..=6 {
            for (glow, fog) in [(false, false), (true, false), (false, true), (true, true)] {
                for paint in [0, 7] {
                    let started = std::time::Instant::now();
                    // Glows are aimed at wherever there are any (the
                    // Look's, or the painted palette's).
                    let variant = Variant { finish, glow, fog, paint, burst: false, under: false, lights: glow || paint != 0, near: paint != 0, mist: false, ggx_floor: false, sample_bounces: false, caustics: false, wear: false };
                    assert!(path.ready(&device, variant, || part.clone()), "{variant:?} refused");
                    println!("{variant:?}: made in {:.0?}", started.elapsed());
                }
            }
        }
        // The builds that take several samples to a pass: each finish, and
        // one with everything else on as well.
        let plain =
            (0..=6).map(|finish| Variant { finish, glow: false, fog: false, paint: 0, burst: true, under: false, lights: false, near: false, mist: false, ggx_floor: false, sample_bounces: false, caustics: false, wear: false });
        let full = Variant { finish: 6, glow: true, fog: true, paint: 7, burst: true, under: false, lights: true, near: true, mist: false, ggx_floor: true, sample_bounces: false, caustics: true, wear: true };
        // A glow that lights nothing (Cast Light at 0): shown, not aimed at.
        let unlit = [0, 2, 6].map(|finish| Variant { finish, glow: true, fog: true, paint: 7, burst: false, under: false, lights: false, near: false, mist: false, ggx_floor: false, sample_bounces: false, caustics: false, wear: false });
        // The builds with light under the surface: each finish it goes on
        // (not resin), a sample to a pass and several, and one with
        // everything else on as well.
        let under = (0..=4).flat_map(|finish| {
            [false, true].map(|burst| Variant { finish, glow: false, fog: false, paint: 0, burst, under: true, lights: false, near: false, mist: false, ggx_floor: false, sample_bounces: false, caustics: false, wear: false })
        });
        let under_full = Variant { finish: 3, glow: true, fog: true, paint: 7, burst: true, under: true, lights: true, near: true, mist: false, ggx_floor: false, sample_bounces: false, caustics: false, wear: false };
        // The fog laid low as a mist: alone, and with everything else on.
        let mist = [
            Variant { finish: 3, glow: false, fog: true, paint: 0, burst: false, under: false, lights: false, near: false, mist: true, ggx_floor: true, sample_bounces: true, caustics: false, wear: true },
            Variant { mist: true, ..full },
        ];
        for variant in plain.chain([full]).chain(unlit).chain(under).chain([under_full]).chain(mist) {
            let started = std::time::Instant::now();
            assert!(path.ready(&device, variant, || part.clone()), "{variant:?} refused");
            println!("{variant:?}: made in {:.0?}", started.elapsed());
        }
        // A wide painted glow in the view goes on with the build that aims
        // while the one without is not made (path/reach.rs); a render takes
        // the one without, and once it is made the view does too.
        let aims = Variant { finish: 3, glow: false, fog: false, paint: 7, burst: false, under: false, lights: true, near: true, mist: false, ggx_floor: false, sample_bounces: false, caustics: false, wear: false };
        let bare = Variant { lights: false, near: false, ..aims };
        assert_eq!(path.build_for(GlowReach::Wide, aims, false, false), aims);
        assert_eq!(path.build_for(GlowReach::Wide, aims, false, true), bare);
        assert_eq!(path.build_for(GlowReach::Small, aims, false, false), aims);
        assert!(path.ready(&device, bare, || part.clone()), "{bare:?} refused");
        assert_eq!(path.build_for(GlowReach::Wide, aims, false, false), bare);
        // With a floor, the build whose floor alone aims.
        assert_eq!(path.build_for(GlowReach::Wide, aims, true, true), Variant { near: false, ..aims });
        assert_eq!(path.build_for(GlowReach::Wide, aims, true, false), aims);
    }
}
