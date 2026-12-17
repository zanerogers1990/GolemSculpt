// ---- path tracing (render/path.rs) ------------------------------------------
//
// Every pixel's light traced from the camera on, as Cycles does: a ray from
// the eye through the pixel, and at each surface it meets, the light that
// reaches that point straight from each light, then one bounce on in a
// direction the surface would scatter light into, and so on, until the ray
// leaves the scene or the light it could still carry is too little to
// matter. One path per pixel per sample; refine.rs averages the samples.
//
// What the rays meet is the model as the viewport shows it: each finish's
// own colour, gloss and pattern (`surface_material`, run at the hit as the
// raster pass runs it at a pixel), on the mesh's smooth normals. Resin is
// glass: light bends into it, is tinted by as much of it as it crosses, and
// bends out again.
//
// Light comes from the Look's lights (softboxes as the rectangles they
// are, other lights as discs as wide as their size) and from the world: the
// sky's light for rays a matte surface sent out, the surroundings for rays a
// reflection sent out, the backdrop for what the camera sees. The floor is
// the shadow catcher the viewport draws, from traced shadows.
//
// Compiled after shader.wgsl and sculpt_pbr.wgsl, whose inputs and
// functions it uses, with the ray query extensions enabled ahead of both.
// Light carries pi in its colour as in sculpt_pbr.wgsl: a light of colour c
// gives a matte white surface facing it the brightness c.

struct PathParams {
    // Clip space back to the world, for the view as this sample draws it.
    unproject: mat4x4<f32>,
    // x the sample, y the most bounces, z 1 with no backdrop (Transparent
    // Background), w how far a ray reaches
    params: vec4<f32>,
    // x the most light one bounce may add, as Cycles' Clamp Indirect (0 for
    // no limit), y 1 while the samples are summed for the denoiser, z the
    // HDRI's ambient strength while its own lights are picked (`pt_env_pick`;
    // 0 while they are not), w the level of the HDRI their table is made from
    more: vec4<f32>,
    // The glowing triangles (`pt_glow`): x how many triangles the objects
    // have between them, y in how many blocks of `PT_GLOW_BLOCK`, z how
    // many objects, w 1 once the table is made for this picture.
    glow: vec4<u32>,
    // Depth of field: x how wide the lens is (as a fraction of the picture's
    // height, the blur far beyond the focus), y the focus distance from the
    // eye, z how far behind the eye the camera is parked (orthographic
    // views), w 1 for the original disc or 2 for physical iris radius in x.
    lens: vec4<f32>,
    // Several samples in one pass (a burst, `cs_path`): x how many (1: one,
    // as ever), y and z the first sample's offset. The resolve pass
    // uses w to read back the current average from the sums.
    burst: vec4<f32>,
    // Open tile count (zero for a full grid), dispatch width, tiles
    // across the image and first tile ID in the area buffer.
    schedule: vec4<u32>,
    // Camera offsets for up to 128 samples, computed once per pass.
    offsets: array<vec4<f32>, 64>,
};

// Where an object's mesh starts among the shared vertices and corners, where
// its triangles start among every object's (`pt_glow`), how many it has, and
// where it stands: its matrix by rows, less the last (as the acceleration
// structure has it).
struct ObjectRef {
    vertex_base: u32,
    index_base: u32,
    glow_base: u32,
    triangles: u32,
    row0: vec4<f32>,
    row1: vec4<f32>,
    row2: vec4<f32>,
    // 1 if it is drawn with its paint (its mesh's paint is in `pt_paint`
    // from `vertex_base` on, as its other vertex data is).
    painted: u32,
};

@group(1) @binding(0) var pt_scene: acceleration_structure<vertex_return>;
// Every traced mesh's normals (three floats a vertex), curvature and faces
// (three corners a triangle, numbered within the mesh), one after another.
@group(1) @binding(1) var<storage, read> pt_normals: array<f32>;
@group(1) @binding(2) var<storage, read> pt_curv: array<f32>;
@group(1) @binding(3) var<storage, read> pt_corners: array<u32>;
// By an object's place among the items drawn (its instance's custom data).
@group(1) @binding(4) var<storage, read> pt_objects: array<ObjectRef>;
@group(1) @binding(5) var<uniform> pt: PathParams;
// rgb the light reaching the camera through the pixel, a how much of the
// pixel is the model (and the floor's shadow on the backdrop).
@group(1) @binding(6) var pt_out: texture_storage_2d<rgba16float, write>;
// For the denoiser (denoise.wgsl), three to a pixel, summed over the
// samples so far: the light (rgb) and its brightness squared; what the
// camera's ray first met: its colour and its distance; its normal, and how
// much of the pixel is the model (`pt_out`'s a).
@group(1) @binding(7) var<storage, read_write> pt_sums: array<vec4<f32>>;
// Stop When Clean, area by area (path.rs's `Areas`): for each square of
// `PT_AREA` pixels a side, row by row, 0 while it still takes samples, else
// how many it had when it was found clean. A clean area is traced no more:
// its pixels give their average again, which leaves the picture's as it is.
@group(1) @binding(15) var<storage, read> pt_areas: array<u32>;
const PT_AREA: u32 = 8u;
// Every traced mesh's corner positions (three floats a vertex), as `pt_normals`.
@group(1) @binding(8) var<storage, read> pt_positions: array<f32>;
// The glowing triangles, to pick lights among: for each triangle of every
// object in order (an object's from its `glow_base`), x its glow seen
// straight on and y seen from low down (colours, as `pt_pack_light` packs
// them), z the light it gives off (a float's bits, as all the rest are) and
// w that summed over its block so far; then for each block, x its sum and y
// the blocks' summed so far, z and w the two sums `pt_glow_small` reads;
// then those two for all the blocks. Made by `cs_glow_power` and
// `cs_glow_blocks` once a picture, while glows are aimed at.
@group(1) @binding(9) var<storage, read_write> pt_glow: array<vec4<u32>>;
// The HDRI's lights, for picking directions by how bright it is there
// (render/envpick.rs): a texel wider and taller than the level of the HDRI
// it is made from. Row y, column x: red how likely a pick in that row falls
// left of cell x, green how dense the picks are in the cell (1 for picks
// spread evenly over the picture). The last row, column y: red how likely a
// pick falls above row y.
@group(1) @binding(14) var pt_env: texture_2d<f32>;

// What the camera's ray first met, for the denoiser: the surface's own
// colour (what light it gives back), its normal, how far it was (0 for
// nothing).
struct PtGuide {
    albedo: vec3<f32>,
    normal: vec3<f32>,
    depth: f32,
};

// Adds the sample's light and first hit to the pixel's sums (the first
// sample starts them).
fn pt_sum(pixel: vec2<u32>, width: u32, sample: u32, light: vec3<f32>, alpha: f32, guide: PtGuide) {
    let i = (pixel.y * width + pixel.x) * 3u;
    let l = luminance(light);
    var light_sum = vec4<f32>(light, l * l);
    var met = vec4<f32>(guide.albedo, guide.depth);
    var normal = vec4<f32>(guide.normal, alpha);
    if (sample > 0u) {
        light_sum += pt_sums[i];
        met += pt_sums[i + 1u];
        normal += pt_sums[i + 2u];
    }
    pt_sums[i] = light_sum;
    pt_sums[i + 1u] = met;
    pt_sums[i + 2u] = normal;
}

const PT_PI: f32 = 3.14159265;

// The finish (look.matcap_params.z) and whether the glow is on, fixed for
// each pipeline (path.rs makes one for each it meets): the card's compiler
// then leaves out every other finish's code, and the pass, holding less,
// runs more pixels at once.
override PT_FINISH: u32 = 0u;
override PT_GLOW: bool = false;
// Glows aimed at as lights ("glows as lights" below): the Look's glow
// (PT_GLOW) or a painted one, while the glows' Cast Light is above nothing.
// Without PT_GLOW_NEAR only the floor aims at them.
override PT_GLOW_LIGHTS: bool = false;
// Surfaces and the fog aim at them too, when they are a small part of the
// scene (`pt_glow_small`): only with a glow painted on, since the Look's
// own is a pattern over the whole model.
override PT_GLOW_NEAR: bool = false;
// Fog round the model (look.fog).
override PT_FOG: bool = false;
// The fog laid low as a mist (Mist Height, look.fog_at.w): its amounts
// along a line come from fog.wgsl. Without it the fog is the plain bell.
override PT_MIST: bool = false;
// Several samples to a pass (a burst, `cs_path`). A build of its own: a pass
// that takes one sample then holds nothing for the others, and runs as fast
// as it did before there were bursts.
override PT_BURST: bool = false;
// Paint on some object (`pt_painted`, made for the scene's palette by
// path.rs); only in a build with the paint's code.
override PT_PAINT: bool = false;
// Light that goes under the surface (look.under, `pt_walk`). A build of its
// own, as bursts are: every other picture runs as it did without it.
override PT_UNDER: bool = false;
override PT_GGX_FLOOR: bool = false;
override PT_SAMPLE_BOUNCES: bool = false;
override PT_WEAR: bool = false;
override PT_CAUSTICS: bool = false;

// ---- random numbers ---------------------------------------------------------

// Not plain random numbers: each pixel's samples spread their choices
// evenly over all there is to choose (an Owen-scrambled Sobol sequence,
// Burley's "Practical Hash-based Owen Scrambling", 2020, as Cycles has
// it), so a picture clears with fewer samples than with random ones. Each
// choice a path makes (a point on a light, a bounce's direction) is a
// "dimension" of its own: its pairs of numbers spread evenly over the
// square for each pixel, independent of every other dimension's and every
// other pixel's.

// The pixel's own scrambling, the sample's number, the next dimension.
var<private> pt_rng: u32;
var<private> pt_index: u32;
var<private> pt_dim: u32;

// How many dimensions each bounce may use: more than any uses (the lights,
// the glows' tries, a lobe, a direction, an ending), so one bounce's never
// take another's.
const PT_DIMS_PER_BOUNCE: u32 = 24u;

// The least roughness (GGX alpha) of a highlight seen past a matte bounce.
const PT_SOFTEN: f32 = 0.3;

// The bounce from which paths carrying little light may end.
const PT_ROULETTE_FROM: u32 = 2u;

// A PCG hash: a well mixed number from any number.
fn pt_hash(x: u32) -> u32 {
    let v = x * 747796405u + 2891336453u;
    let w = ((v >> ((v >> 28u) + 4u)) ^ v) * 277803737u;
    return (w >> 22u) ^ w;
}

// Starts the pixel's numbers for this sample.
fn pt_seed(pixel: vec2<u32>, sample: u32) {
    pt_rng = pt_hash(pixel.x ^ pt_hash(pixel.y + 0x9E3779B9u));
    pt_index = sample;
    pt_dim = 0u;
}

// The bounce's dimensions start here, whatever the bounces before used.
fn pt_bounce_dims(bounce: u32) {
    pt_dim = 1u + bounce * PT_DIMS_PER_BOUNCE;
}

// Owen scrambling of a number in 0..1 (as 32 bits): its halves swapped or
// not, each half's halves swapped or not, and so on, as `seed` says (Nathan
// Vegdahl's hash, the better of the Laine-Karras kind).
fn pt_owen(x_in: u32, seed: u32) -> u32 {
    var x = reverseBits(x_in);
    x ^= x * 0x3d20adeau;
    x += seed;
    x *= (seed >> 16u) | 1u;
    x ^= x * 0x05526c56u;
    x ^= x * 0x53a22864u;
    return reverseBits(x);
}

// Sobol's second dimension. Start at bit j of the index. Before
// reversing the bits, the recurrence v ^= v >> 1 sets each bit whose
// position is a subset of j's bits. Fold those subsets together for all
// 32 positions at once, one bit of the position per step.
fn pt_sobol1(i: u32) -> u32 {
    let a = i ^ ((i & 0xaaaaaaaau) >> 1u);
    let b = a ^ ((a & 0xccccccccu) >> 2u);
    let c = b ^ ((b & 0xf0f0f0f0u) >> 4u);
    let d = c ^ ((c & 0xff00ff00u) >> 8u);
    return reverseBits(d ^ (d >> 16u));
}

// This dimension's sample number, its samples shuffled for this pixel.
fn pt_shuffled() -> vec2<u32> {
    let seed = pt_hash(pt_rng ^ pt_hash(pt_dim + 0x68bc21ebu));
    pt_dim += 1u;
    return vec2<u32>(pt_owen(pt_index, seed), seed);
}

// The next number in 0..1.
fn pt_random() -> f32 {
    let s = pt_shuffled();
    return f32(pt_owen(reverseBits(s.x), pt_hash(s.y ^ 0xa511e9b3u)) >> 8u) / 16777216.0;
}

// The next pair, spread evenly over the square.
fn pt_random2() -> vec2<f32> {
    let s = pt_shuffled();
    let x = pt_owen(reverseBits(s.x), pt_hash(s.y ^ 0xa511e9b3u));
    let y = pt_owen(pt_sobol1(s.x), pt_hash(s.y ^ 0x63d83595u));
    return vec2<f32>(f32(x >> 8u), f32(y >> 8u)) / 16777216.0;
}

// ---- directions -------------------------------------------------------------

// Two axes across `n`, and `n` (Duff and others, 2017).
fn pt_frame(n: vec3<f32>) -> mat3x3<f32> {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    let t = vec3<f32>(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    let u = vec3<f32>(b, s + n.y * n.y * a, -n.y);
    return mat3x3<f32>(t, u, n);
}

// A direction over `n`, as likely as the light a matte surface takes from it.
fn pt_cosine(n: vec3<f32>, u: vec2<f32>) -> vec3<f32> {
    let r = sqrt(u.x);
    let turn = TAU * u.y;
    let local = vec3<f32>(r * cos(turn), r * sin(turn), sqrt(max(1.0 - u.x, 0.0)));
    return pt_frame(n) * local;
}

// A microfacet normal of a surface of roughness `a` seen from `v`, as likely
// as it is seen (Heitz, "Sampling the GGX distribution of visible normals",
// 2018).
fn pt_visible_normal(n: vec3<f32>, v: vec3<f32>, a: f32, u: vec2<f32>) -> vec3<f32> {
    return pt_visible_normal_in(pt_frame(n), v, vec2<f32>(a), u);
}

// The same for a surface rough by `al.x` along the frame's first axis and
// `al.y` along its second (brushed), the normal its third.
fn pt_visible_normal_in(f: mat3x3<f32>, v: vec3<f32>, al: vec2<f32>, u: vec2<f32>) -> vec3<f32> {
    let ve = transpose(f) * v;
    let vh = normalize(vec3<f32>(al.x * ve.x, al.y * ve.y, max(ve.z, 1e-4)));
    let across = vh.x * vh.x + vh.y * vh.y;
    let t1 = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(-vh.y, vh.x, 0.0) * inverseSqrt(across), across > 1e-7);
    let t2 = cross(vh, t1);
    let r = sqrt(u.x);
    let turn = TAU * u.y;
    let p1 = r * cos(turn);
    let blend = 0.5 * (1.0 + vh.z);
    let p2 = (1.0 - blend) * sqrt(max(1.0 - p1 * p1, 0.0)) + blend * r * sin(turn);
    let nh = p1 * t1 + p2 * t2 + sqrt(max(1.0 - p1 * p1 - p2 * p2, 0.0)) * vh;
    return f * normalize(vec3<f32>(al.x * nh.x, al.y * nh.y, max(nh.z, 1e-6)));
}

// `pt_reflection_pdf` stretched: `v` and `h` in the frame, `al` as above.
fn pt_reflection_pdf_in(v: vec3<f32>, h: vec3<f32>, al: vec2<f32>) -> f32 {
    let nv = max(v.z, 1e-4);
    let g1 = 2.0 * nv / max(nv + length(vec3<f32>(al.x * v.x, al.y * v.y, nv)), 1e-6);
    return g1 * d_ggx_aniso(h, al) / (4.0 * nv);
}

// Smith's masking of one direction `nx` (its cosine to the normal) for GGX.
fn pt_g1(nx: f32, a: f32) -> f32 {
    let a2 = a * a;
    return 2.0 * nx / max(nx + sqrt(a2 + (1.0 - a2) * nx * nx), 1e-6);
}

// How likely `pt_visible_normal` sends a reflection of `v` toward a
// direction with half vector cosine `nh`: per unit of solid angle.
fn pt_reflection_pdf(nv: f32, nh: f32, a: f32) -> f32 {
    return pt_g1(nv, a) * d_ggx(nh, a) / max(4.0 * nv, 1e-6);
}

// How far off a surface at `at` a ray starts, so it does not meet the
// surface it leaves: a little more for points far from the middle, where
// numbers are coarser.
fn pt_offset(at: vec3<f32>) -> f32 {
    return 4e-5 * (1.0 + max(abs(at.x), max(abs(at.y), abs(at.z))));
}

fn pt_max3(c: vec3<f32>) -> f32 {
    return max(c.x, max(c.y, c.z));
}

// ---- what a ray meets --------------------------------------------------------

struct PtHit {
    // 0 nothing, 1 the model, 2 the floor.
    kind: u32,
    t: f32,
    at: vec3<f32>,
    // The face's own normal, and the smooth one, both turned back toward
    // where the ray came from.
    geo: vec3<f32>,
    smooth_n: vec3<f32>,
    // The outside of the surface was met (not the inside of a shell).
    front: bool,
    curv: f32,
    // The way the surface bends least, and how sure (see `least_bend`):
    // only worked out for brushing along the shape.
    flow: vec4<f32>,
    // Which object (its place among the items) and which of its triangles,
    // and the triangle's area in the world (only worked out with the glow
    // on, for how likely a glowing triangle was picked as a light).
    object: u32,
    prim: u32,
    area: f32,
    // The point in the object's own space, and the object's axes.
    local: vec3<f32>,
    mx: vec3<f32>,
    my: vec3<f32>,
    mz: vec3<f32>,
    // The triangle's corners among the shared vertices, and where in it
    // the point is (the second and third corners' shares): for its paint.
    corners: vec3<u32>,
    bary: vec2<f32>,
};

fn pt_normal_of(i: u32) -> vec3<f32> {
    return vec3<f32>(pt_normals[i * 3u], pt_normals[i * 3u + 1u], pt_normals[i * 3u + 2u]);
}

// Whether nothing of the model is between `start` and `far` along `dir`.
fn pt_clear(start: vec3<f32>, dir: vec3<f32>, far: f32) -> bool {
    var q: ray_query<vertex_return>;
    rayQueryInitialize(&q, pt_scene, RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, 0xFFu, 0.0, far, start, dir));
    while (rayQueryProceed(&q)) {}
    return rayQueryGetCommittedIntersection(&q).kind == RAY_QUERY_INTERSECTION_NONE;
}

// How much of a light along `dir` gets from `far` away to `start`: all or
// nothing past an opaque model; through resin, tinted by as much of it as
// the light crosses and dimmed by each surface it passes and by the resin's
// milkiness, as a studio renderer lets light through glass (KeyShot's way;
// the light is not bent, so glass casts a coloured shadow, not caustics).
fn pt_visibility(start: vec3<f32>, dir: vec3<f32>, far: f32) -> vec3<f32> {
    if (PT_FINISH != PT_RESIN) {
        return select(vec3<f32>(0.0), vec3<f32>(1.0), pt_clear(start, dir, far));
    }
    let tint = max(look.finish.v[0].rgb, vec3<f32>(1e-3));
    let depth = max(look.finish.v[0].w, 1e-5);
    let sigma = look.under_tint.w;
    let clear = select(1.0 - saturate(look.finish.v[1].x), 1.0, sigma > 0.0);
    var through = vec3<f32>(1.0);
    var at = start;
    var left = far;
    for (var k = 0; k < 8; k++) {
        let h = pt_closest(at, dir, left);
        if (h.kind == 0u) {
            return through;
        }
        if (!h.front) {
            // Leaving the resin: tinted by what it crossed.
            through *= pow(tint, vec3<f32>(h.t / depth));
            if (sigma > 0.0) {
                through *= exp(-sigma * h.t);
            }
        }
        // What each surface lets through, less at a glancing angle and none
        // where light inside meets it too steeply to leave: the light such
        // a surface turns aside is what leaves a glass ball's shadow its
        // dark rim.
        let eta = select(1.5, 1.0 / 1.5, h.front);
        through *= (1.0 - pt_fresnel_dielectric(saturate(dot(-dir, h.geo)), eta)) * clear;
        if (pt_max3(through) < 1e-3) {
            return vec3<f32>(0.0);
        }
        let step = h.t + pt_offset(h.at) * 2.0;
        at = at + dir * step;
        left -= step;
        if (left <= 0.0) {
            return through;
        }
    }
    return vec3<f32>(0.0);
}

// The nearest point of the model along `dir`, within `far`.
fn pt_closest(start: vec3<f32>, dir: vec3<f32>, far: f32) -> PtHit {
    var q: ray_query<vertex_return>;
    rayQueryInitialize(&q, pt_scene, RayDesc(RAY_FLAG_NONE, 0xFFu, 0.0, far, start, dir));
    while (rayQueryProceed(&q)) {}
    let hit = rayQueryGetCommittedIntersection(&q);
    var h: PtHit;
    h.kind = 0u;
    if (hit.kind != RAY_QUERY_INTERSECTION_TRIANGLE) {
        return h;
    }
    h.kind = 1u;
    h.t = hit.t;
    h.at = start + dir * hit.t;
    let c = getCommittedHitVertexPositions(&q);
    let b = hit.barycentrics;
    let w0 = 1.0 - b.x - b.y;
    h.local = c[0] * w0 + c[1] * b.x + c[2] * b.y;
    let m = hit.object_to_world;
    h.mx = m[0];
    h.my = m[1];
    h.mz = m[2];
    // Normals into the world as shader.wgsl turns them: by the matrix's
    // cofactors, the right way round for a mirrored object too.
    let cofactors = mat3x3<f32>(cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1]));
    let hand = select(-1.0, 1.0, dot(m[0], cross(m[1], m[2])) >= 0.0);
    var geo = normalize(cofactors * cross(c[1] - c[0], c[2] - c[0]) * hand);

    // The smooth normal and the curvature, from the triangle's corners.
    let object = pt_objects[hit.instance_custom_data];
    h.object = hit.instance_custom_data;
    h.prim = hit.primitive_index;
    h.area = 0.0;
    if (PT_GLOW_LIGHTS) {
        let to_world = mat3x3<f32>(m[0], m[1], m[2]);
        h.area = 0.5 * length(cross(to_world * (c[1] - c[0]), to_world * (c[2] - c[0])));
    }
    let first = object.index_base + hit.primitive_index * 3u;
    let i0 = object.vertex_base + pt_corners[first];
    let i1 = object.vertex_base + pt_corners[first + 1u];
    let i2 = object.vertex_base + pt_corners[first + 2u];
    h.corners = vec3<u32>(i0, i1, i2);
    h.bary = b;
    let n_local = pt_normal_of(i0) * w0 + pt_normal_of(i1) * b.x + pt_normal_of(i2) * b.y;
    h.curv = pt_curv[i0] * w0 + pt_curv[i1] * b.x + pt_curv[i2] * b.y;
    var smooth_n = geo;
    h.flow = vec4<f32>(0.0);
    if (look.layers.z > 0.0 && look.layers.w < 0.5) {
        // How the corners' normals turn across the triangle, against its
        // sides, in the world.
        let n0 = cofactors * pt_normal_of(i0) * hand;
        let n1 = cofactors * pt_normal_of(i1) * hand;
        let n2 = cofactors * pt_normal_of(i2) * hand;
        if (dot(n0, n0) > 1e-20 && dot(n1, n1) > 1e-20 && dot(n2, n2) > 1e-20 && dot(n_local, n_local) > 1e-12) {
            let u0 = normalize(n0);
            let to_world = mat3x3<f32>(m[0], m[1], m[2]);
            h.flow = least_bend(normalize(cofactors * n_local * hand), to_world * (c[1] - c[0]), to_world * (c[2] - c[0]),
                normalize(n1) - u0, normalize(n2) - u0);
        }
    }
    if (dot(n_local, n_local) > 1e-12) {
        smooth_n = normalize(cofactors * n_local * hand);
        // The mesh's normals say which side is outside, whichever way its
        // corners go round.
        geo = select(geo, -geo, dot(geo, smooth_n) < 0.0);
    }
    h.front = dot(geo, dir) < 0.0;
    if (!h.front) {
        geo = -geo;
        smooth_n = -smooth_n;
    }
    // A smooth normal turned away from where the ray came from (along a
    // silhouette of coarse faces) would light the surface from behind.
    if (dot(smooth_n, -dir) <= 0.0) {
        smooth_n = geo;
    }
    h.geo = geo;
    h.smooth_n = smooth_n;
    return h;
}

// The nearest of the model or the floor (where it shows: its fading edge is
// met as often as it is opaque there).
fn pt_meet(start: vec3<f32>, dir: vec3<f32>, far: f32) -> PtHit {
    var h = pt_closest(start, dir, far);
    if (look.floor.x > 0.5 && dir.y < -1e-6) {
        let t = (look.floor.y - start.y) / dir.y;
        if (t > 0.0 && (h.kind == 0u || t < h.t)) {
            let at = start + dir * t;
            if (floor_fade(at) > pt_random()) {
                h.kind = 2u;
                h.t = t;
                h.at = at;
                h.geo = vec3<f32>(0.0, 1.0, 0.0);
                h.smooth_n = h.geo;
                h.front = true;
            }
        }
    }
    return h;
}

// ---- the lights ---------------------------------------------------------------

fn pt_is_softbox(i: i32) -> bool {
    return look.light_pos[i].w > 0.5;
}

// The way softbox `i`'s face looks: toward the subject.
fn pt_softbox_facing(i: i32) -> vec3<f32> {
    let n = normalize(cross(look.light_side[i].xyz, look.light_up[i].xyz));
    return select(n, -n, dot(n, look.light_dir[i].xyz) > 0.0);
}

// Softbox `i`'s radiance: what gives its intensity at the subject.
fn pt_softbox_radiance(i: i32) -> vec3<f32> {
    return look.light_color[i].rgb * look.light_side[i].w;
}

fn pt_softbox_area(i: i32) -> f32 {
    return 4.0 * length(look.light_side[i].xyz) * length(look.light_up[i].xyz);
}

// Where along `dir` from `start` the ray meets the lit face of softbox `i`,
// within `far`; below 0 when it does not.
fn pt_softbox_hit(i: i32, start: vec3<f32>, dir: vec3<f32>, far: f32) -> f32 {
    let facing = pt_softbox_facing(i);
    let toward = dot(dir, facing);
    if (toward >= 0.0) {
        return -1.0;
    }
    let c = look.light_pos[i].xyz;
    let t = dot(c - start, facing) / toward;
    if (t <= 0.0 || t >= far) {
        return -1.0;
    }
    let p = start + dir * t - c;
    let side = look.light_side[i].xyz;
    let up = look.light_up[i].xyz;
    if (abs(dot(p, side)) > dot(side, side) || abs(dot(p, up)) > dot(up, up)) {
        return -1.0;
    }
    return t;
}

// How likely a point picked evenly over softbox `i` lies along a direction:
// per unit of solid angle, for a point `d` away whose face is seen at
// cosine `facing`.
fn pt_softbox_pdf(i: i32, d: f32, facing: f32) -> f32 {
    return d * d / max(pt_softbox_area(i) * facing, 1e-12);
}

// The power heuristic for two ways of picking the same direction.
fn pt_mis(a: f32, b: f32) -> f32 {
    let a2 = a * a;
    return a2 / max(a2 + b * b, 1e-20);
}

// ---- surfaces -----------------------------------------------------------------

// How a surface scatters light: matte, a GGX highlight (stretched across
// the grooves where it is brushed), a second, sharper one (the finish's wet
// film or wax), and over them all the lacquer's, each picked as often as it
// is likely to matter.
struct PtBsdf {
    n: vec3<f32>,
    diffuse: vec3<f32>,
    f0: vec3<f32>,
    // The highlight's roughness along and across the frame's first two axes
    // (the grooves and across them; equal where it is not brushed), and the
    // frame, the normal its third axis.
    al: vec2<f32>,
    frame: mat3x3<f32>,
    // What returns the light that bounces between microfacets more than once.
    energy: vec3<f32>,
    sheen: f32,
    sheen_a: f32,
    scatter: vec3<f32>,
    wrap: f32,
    scatter_shadow: f32,
    // The lacquer: how much (0 none), its roughness, the smooth normal it
    // lies on, and how much of the light the finish under it gets through
    // toward the eye.
    coat: f32,
    coat_a: f32,
    coat_n: vec3<f32>,
    coat_through: f32,
    p_diffuse: f32,
    p_spec: f32,
    p_sheen: f32,
    p_coat: f32,
    // Light that goes under the surface in place of some of the matte
    // light (`pt_go_under`): how likely a path takes that way, what a path
    // that does carries on with, and the colour the surface would have
    // been as plain matte, which the walk inside gives the light.
    p_under: f32,
    under_gain: f32,
    under_albedo: vec3<f32>,
};

// `least_a` the least roughness a highlight may have here: highlights seen
// only by way of a matte bounce are blurred, which costs little of the look
// and keeps the paths that find a light by a pinpoint highlight from
// leaving sparkles (as Cycles' Filter Glossy does).
fn pt_bsdf(m: MaterialSample, s: Surface, v: vec3<f32>, geo: vec3<f32>, least_a: f32) -> PtBsdf {
    var b: PtBsdf;
    // A bumped normal facing away from the eye shades as one just facing it.
    var n = normalize(m.normal);
    let nv0 = dot(n, v);
    if (nv0 < 1e-3) {
        n = normalize(n + v * (1e-3 - nv0));
    }
    b.n = n;
    let metallic = saturate(m.metallic);
    b.diffuse = m.albedo * (1.0 - metallic);
    b.f0 = film_f0(s, dot(n, v), mix(vec3<f32>(0.04), m.albedo, metallic));
    let rough = saturate(1.0 - m.smoothness);
    let a = max(rough * rough, 0.0078125);
    if (look.layers.z > 0.0) {
        let groove = groove_direction(s, n);
        b.frame = mat3x3<f32>(groove, cross(n, groove), n);
        b.al = max(brushed_alphas(a, look.layers.z), vec2<f32>(least_a));
    } else {
        b.frame = pt_frame(n);
        b.al = vec2<f32>(max(a, least_a));
    }
    let nv = max(dot(n, v), 1e-4);
    let dfg = dfg_lookup(nv, sqrt(sqrt(b.al.x * b.al.y)));
    b.energy = 1.0 + b.f0 * (1.0 / max(dfg.y, 1e-3) - 1.0);
    b.sheen = max(m.sheen_amount, 0.0);
    b.sheen_a = max(clamp(sqrt(2.0 / (max(m.sheen_power, 0.0) + 2.0)), 0.0078125, 1.0), least_a);
    b.scatter = m.scatter_color;
    b.wrap = m.scatter_wrap;
    b.scatter_shadow = m.scatter_shadow;

    b.coat = look.layers.x;
    b.coat_a = max(coat_alpha(), least_a);
    var cn = s.smooth_n;
    let cnv0 = dot(cn, v);
    if (cnv0 < 1e-3) {
        cn = normalize(cn + v * (1e-3 - cnv0));
    }
    b.coat_n = cn;
    let w_coat = b.coat * coat_fresnel(dot(cn, v));
    b.coat_through = 1.0 - w_coat;

    let fresnel = b.f0 + (vec3<f32>(1.0) - b.f0) * pow5(1.0 - nv);
    let w_spec = luminance(fresnel * b.energy) * b.coat_through;
    let w_diffuse = luminance(b.diffuse) * (1.0 - luminance(fresnel)) * b.coat_through;
    let w_sheen = b.sheen * (0.04 + 0.96 * pow5(1.0 - nv)) * b.coat_through;
    let total = w_spec + w_diffuse + w_sheen + w_coat;
    b.p_under = 0.0;
    b.under_gain = 0.0;
    b.under_albedo = vec3<f32>(0.0);
    if (total <= 1e-6) {
        b.p_diffuse = 1.0;
        b.p_spec = 0.0;
        b.p_sheen = 0.0;
        b.p_coat = 0.0;
    } else {
        b.p_diffuse = w_diffuse / total;
        b.p_spec = w_spec / total;
        b.p_sheen = w_sheen / total;
        b.p_coat = w_coat / total;
    }
    return b;
}

// The light the surface sends toward `v` from light arriving along `l`,
// per unit of that light, times the cosine (rgb), and how likely
// `pt_sample` picks `l` (a).
fn pt_eval(b: PtBsdf, v: vec3<f32>, l: vec3<f32>) -> vec4<f32> {
    let parts = pt_eval_parts(b, v, l);
    return vec4<f32>(parts.matte + parts.gloss, parts.pdf);
}

// The same with the matte light and the highlights' apart: an HDRI's
// Ambient and Reflection strengths weigh them apart.
struct PtParts {
    matte: vec3<f32>,
    gloss: vec3<f32>,
    pdf: f32,
};

fn pt_eval_parts(b: PtBsdf, v: vec3<f32>, l: vec3<f32>) -> PtParts {
    var f = vec3<f32>(0.0);
    var lit = vec3<f32>(0.0);
    var pdf = 0.0;
    let h = normalize(v + l);
    let vh = saturate(dot(v, h));
    let nl = dot(b.n, l);
    if (nl > 0.0) {
        let nv = max(dot(b.n, v), 1e-4);
        let nh = saturate(dot(b.n, h));
        let to_frame = transpose(b.frame);
        let vf = to_frame * v;
        let lf = to_frame * l;
        let hf = to_frame * h;
        let fresnel = b.f0 + (vec3<f32>(1.0) - b.f0) * pow5(1.0 - vh);
        let spec = fresnel * (d_ggx_aniso(hf, b.al) * v_smith_aniso(vf, lf, b.al)) * b.energy;
        let matte = b.diffuse * ((1.0 - 0.04) / PT_PI);
        var sheen = 0.0;
        var p_sheen = 0.0;
        if (b.sheen > 0.0) {
            sheen = b.sheen * (0.04 + 0.96 * pow5(1.0 - vh)) * d_ggx(nh, b.sheen_a) * v_smith(nv, nl, b.sheen_a);
            p_sheen = pt_reflection_pdf(nv, nh, b.sheen_a);
        }
        // Light the lacquer reflects on the way in or out never reaches
        // the finish under it, or the eye.
        var through = 1.0;
        if (b.coat > 0.0) {
            through = b.coat_through * (1.0 - b.coat * coat_fresnel(dot(b.coat_n, l)));
        }
        lit = matte * (nl * through);
        f = (spec + vec3<f32>(sheen)) * (nl * through);
        pdf = b.p_diffuse * nl / PT_PI + b.p_spec * pt_reflection_pdf_in(vf, hf, b.al) + b.p_sheen * p_sheen;
    }
    if (b.coat > 0.0) {
        let cl = dot(b.coat_n, l);
        if (cl > 0.0) {
            let cnv = max(dot(b.coat_n, v), 1e-4);
            let cnh = saturate(dot(b.coat_n, h));
            let coat = b.coat * coat_fresnel(vh) * d_ggx(cnh, b.coat_a) * v_smith(cnv, cl, b.coat_a);
            f += vec3<f32>(coat * cl);
            pdf += b.p_coat * pt_reflection_pdf(cnv, cnh, b.coat_a);
        }
    }
    return PtParts(lit, f, pdf);
}

// A direction to carry the path on along, picked by one of the lobes, and
// whether a highlight picked it (not the matte lobe).
struct PtSampled {
    dir: vec3<f32>,
    glossy: bool,
    // The way under the surface was picked: no direction yet (`pt_walk`).
    under: bool,
};

fn pt_sample(b: PtBsdf, v: vec3<f32>) -> PtSampled {
    var s: PtSampled;
    var pick = pt_random();
    let u = pt_random2();
    s.glossy = true;
    s.under = false;
    if (pick < b.p_under) {
        s.under = true;
        s.glossy = false;
        s.dir = b.n;
        return s;
    }
    pick -= b.p_under;
    if (pick < b.p_diffuse) {
        s.dir = pt_cosine(b.n, u);
        s.glossy = false;
    } else if (pick < b.p_diffuse + b.p_spec) {
        s.dir = reflect(-v, pt_visible_normal_in(b.frame, v, b.al, u));
    } else if (pick < b.p_diffuse + b.p_spec + b.p_sheen) {
        s.dir = reflect(-v, pt_visible_normal(b.n, v, b.sheen_a, u));
    } else {
        s.dir = reflect(-v, pt_visible_normal(b.coat_n, v, b.coat_a, u));
    }
    return s;
}

// The pattern's view of a surface point a ray met: what `mesh_surface`
// makes of a pixel, from the hit. `width` is how wide the ray is there.
fn pt_surface(h: PtHit, v: vec3<f32>, pixel: vec2<u32>, width: f32) -> Surface {
    var s: Surface;
    s.world = h.at;
    s.v = v;
    s.pixel = vec2<i32>(pixel);
    s.mx = h.mx;
    s.my = h.my;
    s.mz = h.mz;
    s.scale = vec3<f32>(length(s.mx), length(s.my), length(s.mz));
    s.p = h.local * s.scale;
    let across = pt_frame(h.smooth_n);
    s.p_dx = to_object_dir(s, across[0] * width) * s.scale;
    s.p_dy = to_object_dir(s, across[1] * width) * s.scale;
    s.footprint = length(abs(s.p_dx) + abs(s.p_dy));
    s.smooth_n = h.smooth_n;
    var n = h.smooth_n;
    if (g.shading.y > 0.5) {
        // Flat shading: the true facet.
        n = h.geo;
    }
    if (look.base_params.z > 0.0001) {
        // Surface grain, as mesh_surface has it.
        n = perturb_normal(n, h.local * look.base_params.w, look.base_params.z);
    }
    s.n = n;
    s.curv = h.curv;
    s.base_color = g.base_color.rgb;
    s.shadow = 1.0;
    s.contact = vec4<f32>(1.0);
    s.contact_last = 1.0;
    s.contact_more = vec3<f32>(1.0);
    s.ao = 1.0;
    s.ao_direct = 1.0;
    s.bent = h.smooth_n;
    s.back_depth = 0.0;
    s.flow = h.flow;
    return s;
}

// What the finish (look.matcap_params.z) makes of a surface point.
fn pt_material(s: Surface, finish: u32) -> MaterialSample {
    switch finish {
        case 1u: {
            return finish_plastic(s, look.finish);
        }
        case 2u: {
            return finish_metal(s, look.finish);
        }
        case 3u: {
            return finish_clay(s, look.finish);
        }
        case 4u: {
            return finish_wood(s, look.finish);
        }
        default: {
            return finish_pbr(s, look.finish);
        }
    }
}

// The finish is resin (glass).
const PT_RESIN: u32 = 6u;

fn pt_resin_alpha(s: Surface) -> f32 {
    var polish = look.finish.v[1].y;
    if (PT_WEAR) {
        polish = worn_smoothness(s, polish);
    }
    let rough = saturate(1.0 - polish);
    return max(max(rough * rough, 0.0078125), 0.3 * saturate(look.finish.v[1].w));
}

// How much light glass of refractive index ratio `eta` reflects at the
// cosine `c` to its microfacet; 1 past the critical angle.
fn pt_fresnel_dielectric(c: f32, eta: f32) -> f32 {
    let s2 = eta * eta * (1.0 - c * c);
    if (s2 >= 1.0) {
        return 1.0;
    }
    let ct = sqrt(1.0 - s2);
    let rs = (eta * c - ct) / (eta * c + ct);
    let rp = (c - eta * ct) / (c + eta * ct);
    return 0.5 * (rs * rs + rp * rp);
}

// ---- light ----------------------------------------------------------------------

// The world a glossy bounce sees, read as blurred as the bounce's own spread
// of directions allows (filtered importance sampling, Colbert and Krivanek):
// a direction picked with a small chance stands for a wide patch of the
// sky, more so in the early samples. Read sharp, a picture's small bright
// panels are found only now and then, and show as speckles that crawl when
// the camera moves. The blur narrows as the samples add up, so the picture
// still comes to the sharp reflection.
fn pt_environment(dir: vec3<f32>, pdf: f32) -> vec3<f32> {
    if (look.env_params.x <= 0.5 || pdf <= 0.0) {
        return environment(dir, 0.0);
    }
    let size = vec2<f32>(textureDimensions(hdri_tex));
    let samples = f32(pt_index) + 1.0;
    // The patch of sky this sample stands for, over one texel's (on average).
    let footprint = 1.0 / (samples * pdf);
    let texel = 4.0 * PT_PI / (size.x * size.y);
    // Never sharper than `environment` reads it for the pixel.
    let pixel = select(2.0 * g.viewport.z / max(g.viewport.y, 1.0), 0.002, g.viewport.z <= 0.0) * 3.0;
    let least = max(log2(pixel * size.x / TAU), 0.0);
    let lod = max(0.5 * log2(footprint / texel), least);
    return textureSampleLevel(hdri_tex, hdri_smp, hdri_uv(dir, look.bg_params.y), lod).rgb
        * look.bg_params.z * look.env_params.y;
}

// The sky's light from one direction: the ambient light narrowed back, so a
// matte surface averaging it over an open sky gets exactly `ambient` again
// (as ray.wgsl's `sky_light`).
fn pt_sky(d: vec3<f32>) -> vec3<f32> {
    if (look.env_params.x > 0.5) {
        return max(look.sh[0].rgb
            + (look.sh[1].rgb * d.y + look.sh[2].rgb * d.z + look.sh[3].rgb * d.x) * 1.5
            + (look.sh[4].rgb * (d.x * d.y) + look.sh[5].rgb * (d.y * d.z)
                + look.sh[6].rgb * (3.0 * d.z * d.z - 1.0) + look.sh[7].rgb * (d.x * d.z)
                + look.sh[8].rgb * (d.x * d.x - d.y * d.y)) * 4.0, vec3<f32>(0.0));
    }
    let y = d.y;
    let second = 1.875 * (y * y - 1.0 / 3.0);
    let up = (0.25 + 0.75 * y + second) * (16.0 / 17.0);
    let down = (0.25 - 0.75 * y + second) * (16.0 / 17.0);
    let eq = look.ambient_equator.rgb;
    return max(eq + (look.ambient_sky.rgb - eq) * up + (look.ambient_ground.rgb - eq) * down, vec3<f32>(0.0));
}

// ---- the HDRI's own lights ---------------------------------------------------
//
// With HDRI Casts Shadows on, the picture that lights the scene is aimed at
// from every surface, as the softboxes are: a direction is picked as often
// as the picture is bright there (a sun, a window, a studio panel), its
// light taken if nothing of the model is in the way. So the HDRI lights the
// model from where its lights are and casts their shadows, where without
// this a matte surface got it smoothed to an even glow (`pt_sky`). A bounce
// that leaves the scene sees the same picture, weighed against the pick by
// how likely each way finds that direction (the power heuristic), so no
// light is counted twice. The pick takes its light from the level of the
// picture the table was made from, a cell of it at a time, which is exactly
// what it was picked by; a bounce reads the picture as fine as the pixel,
// never coarser than that level, so nothing of a small sun is spread into
// the cells beside it and met a second time.

fn pt_env_lights() -> bool {
    return pt.more.z > 0.0 && look.env_params.x > 0.5;
}

// The table's cell a direction falls in.
fn pt_env_cell(dir: vec3<f32>) -> vec2<i32> {
    let cells = vec2<i32>(textureDimensions(pt_env)) - vec2<i32>(1);
    let uv = hdri_uv(dir, look.bg_params.y);
    return clamp(vec2<i32>(uv * vec2<f32>(cells)), vec2<i32>(0), cells - vec2<i32>(1));
}

// How much of the sky a cell covers at `dir`'s height, against one at the
// horizon: the picture's rows shrink toward its poles.
fn pt_env_covers(dir: vec3<f32>) -> f32 {
    return sqrt(max(1.0 - dir.y * dir.y, 1e-8));
}

// How likely `pt_env_pick` picks `dir`, per unit of solid angle.
fn pt_env_pdf(dir: vec3<f32>) -> f32 {
    return textureLoad(pt_env, pt_env_cell(dir), 0).g / (2.0 * PT_PI * PT_PI * pt_env_covers(dir));
}

// The HDRI's light from `dir` as a pick takes it: its cell's, with the
// picture's exposure (the ambient or reflection strength is the caller's).
fn pt_env_light(dir: vec3<f32>) -> vec3<f32> {
    return textureLoad(hdri_tex, pt_env_cell(dir), i32(pt.more.w)).rgb * look.bg_params.z;
}

// The HDRI as a ray that leaves the scene sees it: as fine as a pixel of
// the view, and never coarser than the table's level.
fn pt_env_seen(dir: vec3<f32>) -> vec3<f32> {
    let width = f32(textureDimensions(hdri_tex).x);
    let pixel = select(2.0 * g.viewport.z / max(g.viewport.y, 1.0), 0.002, g.viewport.z <= 0.0) * 3.0;
    let lod = min(max(log2(pixel * width / TAU), 0.0), pt.more.w);
    return textureSampleLevel(hdri_tex, hdri_smp, hdri_uv(dir, look.bg_params.y), lod).rgb * look.bg_params.z;
}

// A direction toward the HDRI's light, picked as often as it is bright
// there (xyz), and how likely per unit of solid angle (w). The row, then
// the cell along it, are each found by halving, which keeps the picks as
// evenly spread as `u` is.
fn pt_env_pick(u: vec2<f32>) -> vec4<f32> {
    let cells = vec2<i32>(textureDimensions(pt_env)) - vec2<i32>(1);
    var lo = 0;
    var hi = cells.y;
    for (var k = 0; k < 16; k++) {
        if (hi - lo <= 1) {
            break;
        }
        let mid = (lo + hi) / 2;
        if (textureLoad(pt_env, vec2<i32>(mid, cells.y), 0).r <= u.y) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let y = lo;
    let y0 = textureLoad(pt_env, vec2<i32>(y, cells.y), 0).r;
    let y1 = textureLoad(pt_env, vec2<i32>(y + 1, cells.y), 0).r;
    lo = 0;
    hi = cells.x;
    for (var k = 0; k < 16; k++) {
        if (hi - lo <= 1) {
            break;
        }
        let mid = (lo + hi) / 2;
        if (textureLoad(pt_env, vec2<i32>(mid, y), 0).r <= u.x) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let x = lo;
    let here = textureLoad(pt_env, vec2<i32>(x, y), 0);
    let x1 = textureLoad(pt_env, vec2<i32>(x + 1, y), 0).r;
    let within = clamp(
        vec2<f32>((u.x - here.r) / max(x1 - here.r, 1e-12), (u.y - y0) / max(y1 - y0, 1e-12)),
        vec2<f32>(0.0), vec2<f32>(0.9999));
    let uv = (vec2<f32>(f32(x), f32(y)) + within) / vec2<f32>(cells);
    // Back into the world, the other way from `hdri_uv`.
    let around = (uv.x - 0.5) * TAU;
    let up = (0.5 - uv.y) * PT_PI;
    let d = vec3<f32>(cos(around) * cos(up), sin(up), sin(around) * cos(up));
    let s = sin(look.bg_params.y);
    let c = cos(look.bg_params.y);
    let dir = vec3<f32>(c * d.x + s * d.z, d.y, c * d.z - s * d.x);
    return vec4<f32>(dir, here.g / (2.0 * PT_PI * PT_PI * pt_env_covers(dir)));
}

// The backdrop as the camera sees it through the pixel at `ndc` along
// `dir`, as fs_background draws it.
fn pt_background(dir_in: vec3<f32>, ndc: vec2<f32>) -> vec3<f32> {
    var dir = dir_in;
    if (g.viewport.z <= 0.0) {
        dir = g.cam_forward.xyz;
    }
    let mode = look.bg_params.x;
    if (mode > 1.5) {
        // A level of the picture as fine as one pixel of the view.
        let angle = select(2.0 * g.viewport.z, 0.002, g.viewport.z <= 0.0) / max(f32(textureDimensions(pt_out).y), 1.0);
        let width = f32(textureDimensions(hdri_tex).x);
        let lod = max(log2(max(angle * width / TAU, 1e-6)), 0.0);
        return textureSampleLevel(hdri_tex, hdri_smp, hdri_uv(dir, look.bg_params.y), lod).rgb * look.bg_params.z;
    }
    if (mode > 0.5) {
        var t = ndc.y * 0.5 + 0.5;
        if (g.viewport.z > 0.0) {
            t = clamp(dir.y * 0.5 + 0.5, 0.0, 1.0);
        }
        t = pow(t, 1.0 / max(look.bg_params.w, 0.001));
        return mix(g.bg_bottom.rgb, g.bg_top.rgb, t);
    }
    return g.bg_bottom.rgb;
}

// Toward light `i` (a distant one) from `at`, through a point of the disc it
// covers, as wide as the light's own size (a preset's are all the key's).
fn pt_distant_toward(i: i32) -> vec3<f32> {
    let l = look.light_dir[i].xyz;
    let u = pt_random2();
    let r = sqrt(u.x) * look.light_dir[i].w;
    let turn = TAU * u.y;
    let f = pt_frame(l);
    return normalize(l + f[0] * (r * cos(turn)) + f[1] * (r * sin(turn)));
}

// Draw a point on the panel near the mirror direction. Each axis
// uses the inverse of x/(w+abs(x)), truncated at the two edges. The
// third component corrects for the change in area. The two estimators
// still share a highlight using the original, uniform-panel MIS split.
fn pt_gloss_panel(i: i32, u: vec2<f32>, at: vec3<f32>, mirror: vec3<f32>, rough: f32) -> vec3<f32> {
    let centre = look.light_pos[i].xyz - at;
    let side = look.light_side[i].xyz;
    let up = look.light_up[i].xyz;
    let axis = vec2<f32>(dot(side, side), dot(up, up));
    let face = pt_softbox_facing(i);
    let along = -dot(mirror, face);
    let height = -dot(centre, face);
    if (along < 0.1 || height <= 0.0 || any(axis < vec2<f32>(1e-12))) {
        return vec3<f32>(u * 2.0 - 1.0, 1.0);
    }
    let d = height / along;
    let offset = d * mirror - centre;
    let aim = vec2<f32>(dot(offset, side), dot(offset, up)) / axis;
    let mid = clamp(aim, vec2<f32>(-1.0), vec2<f32>(1.0));
    // A reflected ray covers roughly twice the microfacet slope. Keep
    // a broad tail for oblique views and for mirrors missing the panel.
    let width = max(vec2<f32>(0.42), 2.5 * rough * d * inverseSqrt(axis) + abs(aim - mid));
    let low = (-1.0 - mid) / (width + abs(-1.0 - mid));
    let high = (1.0 - mid) / (width + abs(1.0 - mid));
    let z = mix(low, high, u);
    let denom = 1.0 - abs(z);
    let scale = (high - low) * width / (denom * denom);
    return vec3<f32>(mid + width * z / denom, 0.25 * scale.x * scale.y);
}

// The light reaching a surface point straight from every light and sent
// toward `v`, with `start` just off the surface (on the side `geo` faces).
fn pt_direct(b: PtBsdf, at: vec3<f32>, start: vec3<f32>, geo: vec3<f32>, v: vec3<f32>, glow: PtGlowAim, indirect: bool) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let scatters = any(b.scatter != vec3<f32>(0.0));
    let count = light_count();
    // A glowing spot aimed at is one more light of the loop: its shadow ray
    // is the lights' own (every other place a ray is sent from slows the
    // whole pass, sent or not).
    // Two stratified draws from the studio CDF. Apply the inverse
    // selection probability to the complete per-light estimate. Its MIS
    // split with BSDF hits is unchanged, so those hits need no reweighting.
    let choose = PT_SAMPLE_BOUNCES && indirect && count > 2;
    let studio = select(count, 2, choose);
    let turns = studio + select(0, 1, glow.on);
    var offset = 0.0;
    if (choose) {
        offset = pt_random();
    }
    for (var j = 0; j < turns; j++) {
        var i = select(j, count, j == studio);
        var gain = 1.0;
        if (choose && j < studio) {
            let pick = (f32(j) + offset) * 0.5;
            i = 0;
            var lo = 0.0;
            while (i + 1 < count && pick >= look.light_color[i].w) {
                lo = look.light_color[i].w;
                i++;
            }
            gain = 0.5 / max(look.light_color[i].w - lo, 1e-6);
        }
        var l: vec3<f32>;
        var far: f32;
        var strength: vec3<f32>;
        var box_pdf = 0.0;
        let glows = i >= count;
        var softbox = false;
        if (!glows) {
            softbox = pt_is_softbox(i);
        }
        if (glows) {
            l = glow.l;
            far = glow.far;
            strength = vec3<f32>(0.0);
        } else if (softbox) {
            let u = pt_random2();
            var panel = vec3<f32>(u * 2.0 - 1.0, 1.0);
            // A panel reflected between polished parts can be just as
            // narrow as one seen in the first reflection.
            if (b.p_spec > 0.8 && !scatters) {
                panel = pt_gloss_panel(i, u, at, reflect(-v, b.n), max(b.al.x, b.al.y));
                gain *= panel.z;
            }
            let q = look.light_pos[i].xyz + look.light_side[i].xyz * panel.x + look.light_up[i].xyz * panel.y;
            let to = q - at;
            let d = length(to);
            l = to / max(d, 1e-9);
            far = d * 0.999;
            let facing = -dot(l, pt_softbox_facing(i));
            if (facing <= 0.0) {
                continue;
            }
            gain *= spot_gain(i, at, false);
            if (gain <= 0.0) { continue; }
            box_pdf = pt_softbox_pdf(i, d, facing);
            strength = pt_softbox_radiance(i) / box_pdf;
        } else {
            l = pt_distant_toward(i);
            far = pt.params.w;
            // The colour carries pi: the light a perfect mirror of the
            // whole sky would see from it.
            strength = look.light_color[i].rgb * PT_PI;
        }
        let nl = dot(b.n, l);
        let wraps = !glows && scatters && nl > -b.wrap;
        let facing = dot(geo, l) > 0.0;
        if (!glows && !wraps && (nl <= 0.0 || !facing)) {
            continue;
        }
        // Past the surface's own horizon it shadows itself.
        var lit = vec3<f32>(0.0);
        if (facing) {
            lit = pt_visibility(start, l, far);
        }
        if (glows) {
            // What the spot brings is worked out already (`pt_glow_aim`).
            var brings = glow.brings * lit;
            if (PT_FOG) {
                brings *= pt_fog_through(start, l, far);
            }
            sum += brings;
            continue;
        }
        // Less of it gets through the fog.
        if (PT_FOG) {
            strength *= pt_fog_through(start, l, far);
        }
        if (nl > 0.0 && facing) {
            // A shadow as dark as the lighting's Shadow strength makes it,
            // as the viewport has it: a studio's bounce cards lift it.
            let shade = mix(vec3<f32>(1.0), lit, look.light_params.z);
            // For a softbox the same evaluation gives both the reflected
            // light and the probability needed to weigh it against a bounce.
            let f = pt_eval(b, v, l);
            let weight = select(1.0, pt_mis(box_pdf, f.a), softbox);
            sum += f.rgb * strength * shade * weight * gain;
        }
        if (wraps) {
            // Scattered light gets a little past the terminator, as
            // `light_sample` has it: what a wrapped Lambert gets over the
            // plain one.
            let wrapped = saturate((nl + b.wrap) / (1.0 + b.wrap));
            var given = look.light_color[i].rgb;
            if (PT_FOG) {
                given *= pt_fog_through(start, l, far);
            }
            if (softbox) {
                let c = look.light_pos[i].xyz - at;
                given *= panel_falloff(i, c);
            }
            let seen = mix(vec3<f32>(1.0), lit, b.scatter_shadow);
            sum += given * seen * max(wrapped - saturate(nl), 0.0) * b.scatter * gain;
        }
    }
    // The HDRI's own lights: one direction picked by how bright the picture
    // is there, weighed against a bounce finding it.
    if (pt_env_lights()) {
        let pick = pt_env_pick(pt_random2());
        let l = pick.xyz;
        if (pick.w > 0.0 && dot(geo, l) > 0.0) {
            let parts = pt_eval_parts(b, v, l);
            let sent = parts.matte * pt.more.z + parts.gloss * look.env_params.y;
            if (pt_max3(sent) > 0.0) {
                var lit = pt_visibility(start, l, pt.params.w);
                if (PT_FOG) {
                    lit *= pt_fog_through(start, l, pt.params.w);
                }
                sum += pt_env_light(l) * sent * lit * (pt_mis(pick.w, parts.pdf) / pick.w);
            }
        }
    }
    return sum;
}

// How dark the floor is at `at` (0..1, by how much of the lights and the
// sky the model takes from it, as fs_floor has it), from one traced ray
// toward each light and one toward the sky: in colour, for light through resin.
fn pt_floor_dark(at: vec3<f32>, glow: PtGlowAim, glow_lit: ptr<function, vec3<f32>>,
                 focused: ptr<function, vec3<f32>>) -> vec3<f32> {
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let start = at + up * pt_offset(at);
    var given = 0.0;
    var reaching = vec3<f32>(0.0);
    let count = light_count();
    // A glowing spot aimed at is one more light of the loop (`pt_direct`):
    // what of its light reaches the floor goes to `glow_lit`.
    let turns = count + select(0, 1, glow.on);
    for (var i = 0; i < turns; i++) {
        let glows = i >= count;
        var w = 0.0;
        var l: vec3<f32>;
        var far = pt.params.w;
        if (glows) {
            l = glow.l;
            far = glow.far;
        } else {
            w = floor_weight(i, at);
            if (w <= 0.0) {
                continue;
            }
            given += w;
            if (pt_is_softbox(i)) {
                let u = pt_random2();
                let q = look.light_pos[i].xyz + look.light_side[i].xyz * (u.x * 2.0 - 1.0)
                    + look.light_up[i].xyz * (u.y * 2.0 - 1.0);
                let to = q - start;
                far = length(to) * 0.999;
                l = to / max(far, 1e-9);
            } else {
                l = pt_distant_toward(i);
            }
            if (l.y <= 0.0) {
                reaching += vec3<f32>(w);
                continue;
            }
        }
        // Full caustics use only the unobstructed part here. The photon
        // pass already did all the work inside the resin.
        var through: vec3<f32>;
        if (PT_CAUSTICS && !glows && look.caustics.x >= 1.0) {
            through = vec3<f32>(select(0.0, 1.0, pt_clear(start, l, far)));
        } else {
            through = pt_visibility(start, l, far);
        }
        if (glows) {
            var brings = glow.brings * through;
            if (PT_FOG) {
                brings *= pt_fog_through(start, l, far);
            }
            *glow_lit = brings;
        } else {
            // An unobstructed ray returns exactly one. At a glass
            // crossing replace the straight transmission by focused
            // illumination, leaving direct light outside the shadow alone.
            var fraction = 1.0;
            if (PT_CAUSTICS && any(through < vec3<f32>(1.0))) {
                fraction -= look.caustics.x;
            }
            reaching += w * through * fraction;
        }
    }
    // Sky and panels fill each other's shadows. Only near contact does
    // the model screen both. Match the Lambertian panel term to ambient
    // irradiance, keeping a sky-only catcher when the entire rig is off.
    let sky = max(luminance(ambient(up)), 0.0);
    let total_light = given + sky;
    if (PT_CAUSTICS && given > 0.0) {
        *focused = pt_focus(at) * (look.caustics.x * look.floor.w / max(total_light, 0.05));
    }
    // The sky: one direction, as the floor takes light from it. With the
    // HDRI's own lights picked, toward the one of a few picks that lights
    // the floor most, so a sun in the picture lays its shadow on the floor;
    // an open floor still comes out exactly unshadowed.
    var toward = pt_cosine(up, pt_random2());
    if (pt_env_lights()) {
        var u = pt_random();
        var total = 0.0;
        for (var k = 0; k < 4; k++) {
            let pick = pt_env_pick(pt_random2());
            let w = max(pick.y, 0.0) * luminance(pt_env_light(pick.xyz)) / max(pick.w, 1e-12);
            if (w > 0.0) {
                total += w;
                let share = w / total;
                if (u < share) {
                    toward = pick.xyz;
                    u = u / share;
                } else {
                    u = (u - share) / max(1.0 - share, 1e-6);
                }
            }
        }
    }
    // Reuse the sky ray to find the gap under the model. Only close
    // blockers suppress the studio fill. A distant overhang can still
    // receive light from the sides. Resin keeps its tinted transmission.
    var contact = 0.0;
    var open: vec3<f32>;
    if (PT_FINISH != PT_RESIN && look.contact.x > 0.0) {
        var q: ray_query<vertex_return>;
        rayQueryInitialize(&q, pt_scene, RayDesc(RAY_FLAG_NONE, 0xFFu, 0.0, pt.params.w, start, toward));
        while (rayQueryProceed(&q)) {}
        let h = rayQueryGetCommittedIntersection(&q);
        open = vec3<f32>(1.0);
        if (h.kind == RAY_QUERY_INTERSECTION_TRIANGLE) {
            open = vec3<f32>(0.0);
            // Scale with the model, independent of zoom and output size.
            contact = 1.0 - smoothstep(0.08, 0.32, h.t / look.floor.z);
        }
    } else {
        open = pt_visibility(start, toward, pt.params.w);
    }
    var lit = open;
    if (total_light > 0.0) {
        lit = (reaching + sky * open) / total_light;
    }
    let shade = saturate(1.0 - lit) * look.floor.w;
    let seal = contact * smoothstep(0.0, 1.0, look.floor.w);
    return mix(shade, vec3<f32>(1.0), seal) * floor_fade(at);
}

// ---- fog ----------------------------------------------------------------------
//
// A bell of fog round the model (look.fog): thickest at its middle, thinning
// smoothly out (a Gaussian, so it has no edge to see). Along a straight line
// how much it holds comes out exactly, with the error function, so where a
// ray scatters in it is picked as often as light would, with no stepping,
// and how much light gets through it is exact too. Where a ray scatters,
// the fog is lit straight from each light, unless the model is in the way:
// its shadow cuts the lit haze into beams. Then the ray goes on in a new
// direction, picked as the fog scatters light (Henyey and Greenstein's
// phase, brighter toward a light behind it).

// erf(x), to within 1.5e-7 (Abramowitz and Stegun 7.1.26).
fn pt_erf(x: f32) -> f32 {
    let a = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let p = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    return sign(x) * (1.0 - p * exp(-a * a));
}

// The x whose erf is `y` (Giles, single precision).
fn pt_erfinv(y: f32) -> f32 {
    var w = -log(max((1.0 - y) * (1.0 + y), 1e-30));
    var p: f32;
    if (w < 5.0) {
        w -= 2.5;
        p = 2.81022636e-08;
        p = 3.43273939e-07 + p * w;
        p = -3.5233877e-06 + p * w;
        p = -4.39150654e-06 + p * w;
        p = 0.00021858087 + p * w;
        p = -0.00125372503 + p * w;
        p = -0.00417768164 + p * w;
        p = 0.246640727 + p * w;
        p = 1.50140941 + p * w;
    } else {
        w = sqrt(w) - 3.0;
        p = -0.000200214257;
        p = 0.000100950558 + p * w;
        p = 0.00134934322 + p * w;
        p = -0.00367342844 + p * w;
        p = 0.00573950773 + p * w;
        p = -0.0076224613 + p * w;
        p = 0.00943887047 + p * w;
        p = 1.00167406 + p * w;
        p = 2.83297682 + p * w;
    }
    return p * y;
}

// The fog along the line from `o` along `d` (of unit length): where along it
// it is thickest (`middle`), how fast it thins (`scale`, the bell's spread
// times the square root of 2) and how much it holds, so that between `a`
// and `b` there is amount * (erf((b - middle) / scale) - erf((a - middle) / scale)).
struct PtFogLine {
    middle: f32,
    scale: f32,
    amount: f32,
};

fn pt_fog_line(o: vec3<f32>, d: vec3<f32>) -> PtFogLine {
    let c = look.fog_at.xyz - o;
    let middle = dot(c, d);
    let off = max(dot(c, c) - middle * middle, 0.0);
    let s = look.fog.y;
    var line: PtFogLine;
    line.middle = middle;
    line.scale = s * 1.41421356;
    line.amount = look.fog.x * exp(-off / (2.0 * s * s)) * s * 1.25331414;
    return line;
}

// How much of the light from `far` along `d` gets through the fog to `o`.
fn pt_fog_through(o: vec3<f32>, d: vec3<f32>, far: f32) -> f32 {
    if (!PT_FOG) { return 1.0; }
    if (PT_MIST) {
        return exp(-fog_depth(o, d, far, look.fog, look.fog_at, look.fog_color.w));
    }
    let line = pt_fog_line(o, d);
    let depth = line.amount * (pt_erf((far - line.middle) / line.scale) - pt_erf(-line.middle / line.scale));
    return exp(-max(depth, 0.0));
}

// Where along `d` from `o` a ray scatters in the fog, by `u` in 0..1, as
// often as light would there; below 0 when it gets `far` without.
fn pt_fog_flight(o: vec3<f32>, d: vec3<f32>, far: f32, u: f32) -> f32 {
    if (PT_MIST) {
        return fog_flight(o, d, far, u, look.fog, look.fog_at, look.fog_color.w);
    }
    let line = pt_fog_line(o, d);
    if (line.amount <= 1e-12) {
        return -1.0;
    }
    let near_end = pt_erf(-line.middle / line.scale);
    let to = pt_erf((far - line.middle) / line.scale);
    let goal = -log(max(1.0 - u, 1e-30));
    if (line.amount * (to - near_end) <= goal) {
        return -1.0;
    }
    let z = clamp(near_end + goal / line.amount, -0.9999999, 0.9999999);
    return clamp(line.middle + line.scale * pt_erfinv(z), 1e-6, far);
}

// How much of the light going along `a` the fog scatters along `b` (the
// cosine between them `c`), per unit of solid angle; also how likely
// `pt_hg_turn` picks `b`.
fn pt_phase(c: f32, g: f32) -> f32 {
    let d = max(1.0 + g * g - 2.0 * g * c, 1e-6);
    return (1.0 - g * g) / (4.0 * PT_PI * d * sqrt(d));
}

// A new direction for a ray going along `dir` that scatters in the fog.
fn pt_hg_turn(dir: vec3<f32>, u: vec2<f32>, g: f32) -> vec3<f32> {
    var c = 1.0 - 2.0 * u.x;
    if (abs(g) > 1e-3) {
        let q = (1.0 - g * g) / (1.0 + g - 2.0 * g * u.x);
        c = clamp((1.0 + g * g - q * q) / (2.0 * g), -1.0, 1.0);
    }
    let s = sqrt(max(1.0 - c * c, 0.0));
    let turn = TAU * u.y;
    let f = pt_frame(dir);
    return normalize(dir * c + f[0] * (s * cos(turn)) + f[1] * (s * sin(turn)));
}

// The light the fog at `at` scatters back along a ray that came along
// `dir`, straight from every light, through the fog and past the model.
fn pt_medium_direct(at: vec3<f32>, dir: vec3<f32>, glow: PtGlowAim, g: f32, air: bool) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let count = light_count();
    // A glowing spot aimed at is one more light of the loop (`pt_direct`).
    let turns = count + select(0, 1, glow.on);
    for (var i = 0; i < turns; i++) {
        var l: vec3<f32>;
        var far: f32;
        var strength: vec3<f32>;
        var weight = 1.0;
        let glows = i >= count;
        var softbox = false;
        if (!glows) {
            softbox = pt_is_softbox(i);
        }
        if (glows) {
            l = glow.l;
            far = glow.far;
            // All but what is in the way is worked out (`pt_glow_fog_aim`).
            strength = glow.brings;
        } else if (softbox) {
            let u = pt_random2();
            let q = look.light_pos[i].xyz + look.light_side[i].xyz * (u.x * 2.0 - 1.0)
                + look.light_up[i].xyz * (u.y * 2.0 - 1.0);
            let to = q - at;
            let d = length(to);
            l = to / max(d, 1e-9);
            far = d * 0.999;
            let facing = -dot(l, pt_softbox_facing(i));
            if (facing <= 0.0) {
                continue;
            }
            let pdf = pt_softbox_pdf(i, d, facing);
            let cone = spot_gain(i, at, air);
            if (cone <= 0.0) { continue; }
            strength = pt_softbox_radiance(i) * cone / pdf;
            weight = pt_mis(pdf, pt_phase(dot(dir, l), g));
        } else {
            l = pt_distant_toward(i);
            far = pt.params.w;
            strength = look.light_color[i].rgb * PT_PI;
        }
        let lit = pt_visibility(at, l, far);
        if (pt_max3(lit) <= 0.0) {
            continue;
        }
        if (glows) {
            sum += strength * lit * pt_fog_through(at, l, far);
            continue;
        }
        sum += strength * lit * (pt_phase(dot(dir, l), g) * weight * pt_fog_through(at, l, far));
    }
    // The HDRI's own lights, as a surface takes them (`pt_direct`): a sun in
    // the picture cuts its beams through the haze too.
    if (pt_env_lights()) {
        let pick = pt_env_pick(pt_random2());
        if (pick.w > 0.0) {
            let l = pick.xyz;
            let lit = pt_visibility(at, l, pt.params.w);
            if (pt_max3(lit) > 0.0) {
                let phase = pt_phase(dot(dir, l), g);
                sum += pt_env_light(l) * lit
                    * (pt.more.z * phase * pt_mis(pick.w, phase) / pick.w * pt_fog_through(at, l, pt.params.w));
            }
        }
    }
    return sum;
}

// ---- glows as lights ------------------------------------------------------------
//
// A glow (the Look's, or one painted on part of the model) lights what is
// round it. A bounce that happens to meet a glowing spot finds that light
// well where the spot is near and wide, and hardly ever where it is small
// or far: a glowing eye across a face, a lava crack over the floor. So
// glowing triangles are aimed at as well: by the floor always (a bounce
// never brought it their light), by surfaces and the fog while the glows
// are a small part of the scene (`pt_glow_small`). A few are picked, as
// often as each gives off light (from a table made once a picture); those
// that cannot light the point (behind it, facing away) drop out at once; of
// the rest one is taken, as often as it would matter there, and a shadow
// ray sent to it with the lights' own. Both ways of finding the light are
// weighed by how likely each finds it (the power heuristic), so none is
// counted twice.
//
// What was measured (2026-12-10, docs/renderer-plan.md has the numbers): a
// first try that sent a ray to every pick lost, since with a glow all over
// a model nearly all of them lay behind the surface or faced away. Working
// the glow's pattern out again at each spot aimed at cost several times the
// rest, so a spot glows as the table has its triangle. And every place a
// ray is sent from slows the whole pass, sent or not, so the shadow rays
// ride the lights' loops.

// Triangles to a block of the table (`cs_glow_power` sums a block a group).
const PT_GLOW_BLOCK: u32 = 1024u;
// How many glowing triangles are tried at each point of a surface or the
// fog, and of the floor (which nothing else lights with the glow, so more
// tries pay there).
const PT_GLOW_TRIES: u32 = 2u;
const PT_GLOW_FLOOR_TRIES: u32 = 4u;
// How many times as likely aiming is taken to find a spot as one pick of
// the table would: the tries that cannot light the point are dropped, so
// the rest are found more often than their share of the table.
const PT_GLOW_AIM: f32 = 2.0;
// How much of the scene's area the glows may cover and still count as a
// small part of it (`pt_glow_small`).
const PT_GLOW_SMALL: f32 = 0.05;
// How pale the floor is to a glow: the share of its light the floor gives
// back as matte light.
const PT_FLOOR_PALE: f32 = 0.5;

var<workgroup> pt_scan: array<f32, 256>;

fn pt_position_of(i: u32) -> vec3<f32> {
    return vec3<f32>(pt_positions[i * 3u], pt_positions[i * 3u + 1u], pt_positions[i * 3u + 2u]);
}

// The point at barycentrics `b` of triangle `prim` of object `oi`, as
// `pt_closest` makes a hit, from the pool's own positions; its normals face
// the way the mesh says outside is, until `pt_orient` turns them.
fn pt_hit_on(oi: u32, prim: u32, b: vec2<f32>) -> PtHit {
    let object = pt_objects[oi];
    let first = object.index_base + prim * 3u;
    let i0 = object.vertex_base + pt_corners[first];
    let i1 = object.vertex_base + pt_corners[first + 1u];
    let i2 = object.vertex_base + pt_corners[first + 2u];
    let c0 = pt_position_of(i0);
    let c1 = pt_position_of(i1);
    let c2 = pt_position_of(i2);
    let w0 = 1.0 - b.x - b.y;
    var h: PtHit;
    h.kind = 1u;
    h.t = 0.0;
    h.local = c0 * w0 + c1 * b.x + c2 * b.y;
    // The matrix's columns, from its rows.
    h.mx = vec3<f32>(object.row0.x, object.row1.x, object.row2.x);
    h.my = vec3<f32>(object.row0.y, object.row1.y, object.row2.y);
    h.mz = vec3<f32>(object.row0.z, object.row1.z, object.row2.z);
    let moved = vec3<f32>(object.row0.w, object.row1.w, object.row2.w);
    h.at = h.mx * h.local.x + h.my * h.local.y + h.mz * h.local.z + moved;
    let to_world = mat3x3<f32>(h.mx, h.my, h.mz);
    let cofactors = mat3x3<f32>(cross(h.my, h.mz), cross(h.mz, h.mx), cross(h.mx, h.my));
    let hand = select(-1.0, 1.0, dot(h.mx, cross(h.my, h.mz)) >= 0.0);
    h.area = 0.5 * length(cross(to_world * (c1 - c0), to_world * (c2 - c0)));
    var geo = normalize(cofactors * cross(c1 - c0, c2 - c0) * hand);
    let n_local = pt_normal_of(i0) * w0 + pt_normal_of(i1) * b.x + pt_normal_of(i2) * b.y;
    h.curv = pt_curv[i0] * w0 + pt_curv[i1] * b.x + pt_curv[i2] * b.y;
    var smooth_n = geo;
    if (dot(n_local, n_local) > 1e-12) {
        smooth_n = normalize(cofactors * n_local * hand);
        geo = select(geo, -geo, dot(geo, smooth_n) < 0.0);
    }
    h.geo = geo;
    h.smooth_n = smooth_n;
    h.front = true;
    h.flow = vec4<f32>(0.0);
    h.object = oi;
    h.prim = prim;
    h.corners = vec3<u32>(i0, i1, i2);
    h.bary = b;
    return h;
}

// Turns a hit's normals back toward where a ray along `dir` came from, as
// `pt_closest` does.
fn pt_orient(h: ptr<function, PtHit>, dir: vec3<f32>) {
    (*h).front = dot((*h).geo, dir) < 0.0;
    if (!(*h).front) {
        (*h).geo = -(*h).geo;
        (*h).smooth_n = -(*h).smooth_n;
    }
    if (dot((*h).smooth_n, -dir) <= 0.0) {
        (*h).smooth_n = (*h).geo;
    }
}

// A colour of light in 32 bits, nine a channel and five for how far all
// three are shifted (as the rgb9e5 texture format has it): the table holds
// two for every triangle.
fn pt_pack_light(c: vec3<f32>) -> u32 {
    let v = clamp(c, vec3<f32>(0.0), vec3<f32>(65000.0));
    let top = max(v.r, max(v.g, v.b));
    var e = max(floor(log2(max(top, 1e-30))), -16.0) + 1.0;
    if (round(top * exp2(9.0 - e)) >= 512.0) {
        e += 1.0;
    }
    let m = vec3<u32>(round(v * exp2(9.0 - e)));
    return m.r | (m.g << 9u) | (m.b << 18u) | (u32(e + 15.0) << 27u);
}

fn pt_unpack_light(x: u32) -> vec3<f32> {
    return vec3<f32>(f32(x & 511u), f32((x >> 9u) & 511u), f32((x >> 18u) & 511u)) * exp2(f32(x >> 27u) - 24.0);
}

// The cosine between a surface's outside and the low view the table keeps
// its glow from (`pt_glow_power_of`).
const PT_GLOW_LOW: f32 = 0.3011;

// A triangle's glow as the table has it (`lights`: straight on, and from low
// down), seen at `facing` (the cosine between the view and its outside):
// every glow changes with the view by that alone, and the two are near
// enough to all of it. Working the pattern out again where a ray is aimed
// cost several times what the rest of aiming does.
fn pt_glow_seen(lights: vec2<u32>, facing: f32) -> vec3<f32> {
    let straight = saturate((facing - PT_GLOW_LOW) / (1.0 - PT_GLOW_LOW));
    return mix(pt_unpack_light(lights.y), pt_unpack_light(lights.x), straight);
}

// A row of the table's that holds numbers.
fn pt_glow_row(i: u32) -> vec4<f32> {
    return bitcast<vec4<f32>>(pt_glow[i]);
}

// Every glowing triangle's light summed.
fn pt_glow_total() -> f32 {
    return pt_glow_row(pt.glow.x + pt.glow.y - 1u).y;
}

// Whether glowing triangles can be picked as lights in this picture.
fn pt_glow_on() -> bool {
    return PT_GLOW_LIGHTS && pt.glow.w == 1u && pt.glow.y > 0u && pt_glow_total() > 0.0;
}

// Whether the glows are a small part of the scene: glowing eyes, runes, a
// gem. Then a surface aims at them too, since a bounce seldom meets them and
// what it brings when it does is a bright speck. A glow spread over much of
// the model lights each point from all round: bounces find that as well as
// aiming would (twice measured), for less. The glows count as the area they
// would cover were they all as bright as their brightest (all their light,
// squared, over the sum of each triangle's light squared over its area),
// against the area of everything.
fn pt_glow_small() -> bool {
    let sums = pt_glow_row(pt.glow.x + pt.glow.y);
    let total = pt_glow_total();
    return total * total < PT_GLOW_SMALL * sums.x * sums.y;
}

// The object triangle `g` of all is one of: the last whose triangles start
// at or before it.
fn pt_glow_object(g: u32) -> u32 {
    var lo = 0u;
    var hi = max(pt.glow.z, 1u) - 1u;
    while (lo < hi) {
        let mid = (lo + hi + 1u) / 2u;
        if (pt_objects[mid].glow_base <= g) {
            lo = mid;
        } else {
            hi = mid - 1u;
        }
    }
    return lo;
}

// A triangle picked as often as it gives off light, by `u` in 0..1: the
// block whose running sum passes u's share of all, then the triangle in it.
fn pt_glow_pick(u: f32) -> u32 {
    let tris = pt.glow.x;
    var goal = u * pt_glow_total();
    var lo = 0u;
    var hi = pt.glow.y - 1u;
    while (lo < hi) {
        let mid = (lo + hi) / 2u;
        if (pt_glow_row(tris + mid).y > goal) {
            hi = mid;
        } else {
            lo = mid + 1u;
        }
    }
    if (lo > 0u) {
        goal -= pt_glow_row(tris + lo - 1u).y;
    }
    var a = lo * PT_GLOW_BLOCK;
    var z = min(a + PT_GLOW_BLOCK, tris) - 1u;
    while (a < z) {
        let mid = (a + z) / 2u;
        if (bitcast<f32>(pt_glow[mid].w) > goal) {
            z = mid;
        } else {
            a = mid + 1u;
        }
    }
    return a;
}

// The glow a surface point gives off toward `s.v`, as a ray meeting it there
// finds it on the whole: the Look's, and what is painted there of materials
// that glow (dimmed as the Look's glow dims what is under it). Not the light
// a finish works out for itself (glitter, light through plastic): that is
// no lamp. Resin is glass with no paint on it, and glows only where its
// milkiness scatters a ray: as often as it is milky.
fn pt_glow_of(s: Surface, h: PtHit) -> vec3<f32> {
    let resin = PT_FINISH == PT_RESIN;
    var given = vec3<f32>(0.0);
    if (PT_PAINT && !resin && pt_objects[h.object].painted != 0u) {
        given = pt_painted_glow(s, h);
    }
    if (PT_GLOW) {
        let glow = finish_glow(s, look.glow);
        given = given * glow.dim + glow.emission;
    }
    if (resin) {
        given *= saturate(look.finish.v[1].x);
    }
    return given;
}

// How likely one pick of the table lands on the point `h` a ray along `dir`
// met `t` away, per unit of solid angle: 0 where its triangle gives off
// nothing.
fn pt_glow_pdf(h: PtHit, t: f32, dir: vec3<f32>) -> f32 {
    let cos_l = abs(dot(h.geo, dir));
    if (h.area <= 0.0 || cos_l <= 1e-6) {
        return 0.0;
    }
    let light = bitcast<f32>(pt_glow[pt_objects[h.object].glow_base + h.prim].z);
    return light / pt_glow_total() / h.area * t * t / cos_l;
}

// A point of a glowing triangle, as a light to aim at.
struct PtGlowSpot {
    // Where it is, the way its outside faces, and its triangle's area.
    at: vec3<f32>,
    geo: vec3<f32>,
    area: f32,
    // The light its triangle gives off, and its glow (`pt_glow_seen`).
    power: f32,
    lights: vec2<u32>,
};

// The point at `b` of triangle `g` of all: `pt_hit_on` with only what
// aiming needs, its outside told as there (by the mesh's own normals).
fn pt_glow_spot(g: u32, b: vec2<f32>) -> PtGlowSpot {
    var spot: PtGlowSpot;
    let row = pt_glow[g];
    spot.lights = row.xy;
    spot.power = bitcast<f32>(row.z);
    let oi = pt_glow_object(g);
    let object = pt_objects[oi];
    let first = object.index_base + (g - object.glow_base) * 3u;
    let i0 = object.vertex_base + pt_corners[first];
    let i1 = object.vertex_base + pt_corners[first + 1u];
    let i2 = object.vertex_base + pt_corners[first + 2u];
    let c0 = pt_position_of(i0);
    let c1 = pt_position_of(i1);
    let c2 = pt_position_of(i2);
    let w0 = 1.0 - b.x - b.y;
    let local = c0 * w0 + c1 * b.x + c2 * b.y;
    let mx = vec3<f32>(object.row0.x, object.row1.x, object.row2.x);
    let my = vec3<f32>(object.row0.y, object.row1.y, object.row2.y);
    let mz = vec3<f32>(object.row0.z, object.row1.z, object.row2.z);
    spot.at = mx * local.x + my * local.y + mz * local.z + vec3<f32>(object.row0.w, object.row1.w, object.row2.w);
    let to_world = mat3x3<f32>(mx, my, mz);
    let cofactors = mat3x3<f32>(cross(my, mz), cross(mz, mx), cross(mx, my));
    let hand = select(-1.0, 1.0, dot(mx, cross(my, mz)) >= 0.0);
    spot.area = 0.5 * length(cross(to_world * (c1 - c0), to_world * (c2 - c0)));
    var geo = cofactors * cross(c1 - c0, c2 - c0) * hand;
    let n_local = pt_normal_of(i0) * w0 + pt_normal_of(i1) * b.x + pt_normal_of(i2) * b.y;
    if (dot(n_local, n_local) > 1e-12 && dot(geo, cofactors * n_local * hand) < 0.0) {
        geo = -geo;
    }
    spot.geo = geo / max(length(geo), 1e-30);
    return spot;
}

// A glowing spot as it would light a point `at`: the way to it, how far, how
// likely one pick of the table lands on it (per unit of solid angle from
// `at`), its glow as seen from there, and what that counts for there (by the
// cosine at the spot, over the distance squared and over how likely the
// table picks it by area). Not `ok` when it faces away, is dark, or is too
// near to tell.
struct PtGlowTry {
    ok: bool,
    l: vec3<f32>,
    d: f32,
    pdf: f32,
    light: vec3<f32>,
    geom: f32,
};

fn pt_glow_try(spot: PtGlowSpot, at: vec3<f32>) -> PtGlowTry {
    var t: PtGlowTry;
    t.ok = false;
    let to = spot.at - at;
    let d2 = dot(to, to);
    if (d2 <= 1e-16 || spot.area <= 0.0 || spot.power <= 0.0) {
        return t;
    }
    t.d = sqrt(d2);
    t.l = to / t.d;
    let cos_l = -dot(spot.geo, t.l);
    if (cos_l <= 1e-4) {
        return t;
    }
    let share = spot.power / pt_glow_total() / spot.area;
    t.pdf = share * d2 / cos_l;
    t.geom = cos_l / d2 / share;
    t.light = pt_glow_seen(spot.lights, cos_l);
    t.ok = true;
    return t;
}

// A glowing spot taken to light a point: the way to it, how far a shadow ray
// to it goes, and the light it brings if nothing is in the way. The ray is
// sent with the lights' own (`pt_direct`, `pt_medium_direct`, `pt_floor_dark`),
// which also dim it by the fog.
struct PtGlowAim {
    on: bool,
    l: vec3<f32>,
    far: f32,
    brings: vec3<f32>,
};

// No spot.
fn pt_glow_none() -> PtGlowAim {
    return PtGlowAim(false, vec3<f32>(0.0, 1.0, 0.0), 0.0, vec3<f32>(0.0));
}

// The tries' own random numbers (where in each triangle), as the walk under
// the surface has its own: which triangles are tried, and which try is
// taken, come from the even sequence.
var<private> pt_glow_state: u32;

fn pt_glow_seed(salt: u32) {
    pt_glow_state = pt_hash(pt_rng ^ pt_hash(pt_index * 0x9E3779B9u + salt * 0x85EBCA6Bu + 0x27D4EB2Fu));
}

fn pt_glow_random() -> f32 {
    pt_glow_state = pt_glow_state * 747796405u + 2891336453u;
    let word = ((pt_glow_state >> ((pt_glow_state >> 28u) + 4u)) ^ pt_glow_state) * 277803737u;
    return f32(((word >> 22u) ^ word) >> 8u) / 16777216.0;
}

// A point of triangle `g`, picked evenly over it.
fn pt_glow_spot_in(g: u32) -> PtGlowSpot {
    let su = sqrt(pt_glow_random());
    let across = pt_glow_random();
    return pt_glow_spot(g, vec2<f32>(su * (1.0 - across), su * across));
}

// The glowing spot that lights a surface point, for what it sends toward
// `v`: `PT_GLOW_TRIES` are tried, one from each equal share of all the
// glows' light, and of those that can light the point one is taken as often
// as it would matter there were nothing in the way (its light by what the
// surface makes of it, and by how much better aiming finds it than a bounce
// does); only to that one a shadow ray is sent. `salt` tells this point's
// tries from every other's.
fn pt_glow_aim(b: PtBsdf, at: vec3<f32>, geo: vec3<f32>, v: vec3<f32>, salt: u32) -> PtGlowAim {
    // Drawn whether used or not, so the numbers after them stay in step.
    let first = pt_random();
    var keep = pt_random();
    if (!pt_glow_on()) {
        return pt_glow_none();
    }
    pt_glow_seed(salt);
    var sum = 0.0;
    var best = pt_glow_none();
    for (var k = 0u; k < PT_GLOW_TRIES; k++) {
        let spot = pt_glow_spot_in(pt_glow_pick((f32(k) + first) / f32(PT_GLOW_TRIES)));
        let t = pt_glow_try(spot, at);
        if (!t.ok || dot(geo, t.l) <= 0.0) {
            continue;
        }
        let f = pt_eval(b, v, t.l);
        let sent = f.rgb * t.light;
        let w = luminance(sent) * pt_mis(t.pdf * PT_GLOW_AIM, f.a) * t.geom;
        if (w <= 0.0) {
            continue;
        }
        sum += w;
        let share = w / sum;
        if (keep < share) {
            best = PtGlowAim(true, t.l, t.d - pt_offset(spot.at) * 4.0, sent / luminance(sent));
            keep = keep / share;
        } else {
            keep = (keep - share) / max(1.0 - share, 1e-6);
        }
    }
    best.brings *= sum / f32(PT_GLOW_TRIES);
    return best;
}

// The same for the fog at `at`, scattering light back along a ray that came
// along `dir`.
fn pt_glow_fog_aim(at: vec3<f32>, dir: vec3<f32>, salt: u32) -> PtGlowAim {
    let first = pt_random();
    var keep = pt_random();
    if (!pt_glow_on()) {
        return pt_glow_none();
    }
    pt_glow_seed(salt);
    var sum = 0.0;
    var best = pt_glow_none();
    for (var k = 0u; k < PT_GLOW_TRIES; k++) {
        let spot = pt_glow_spot_in(pt_glow_pick((f32(k) + first) / f32(PT_GLOW_TRIES)));
        let t = pt_glow_try(spot, at);
        if (!t.ok) {
            continue;
        }
        let phase = pt_phase(dot(dir, t.l), look.fog.z);
        let seen = luminance(t.light);
        let w = phase * seen * pt_mis(t.pdf * PT_GLOW_AIM, phase) * t.geom;
        if (w <= 0.0) {
            continue;
        }
        sum += w;
        let share = w / sum;
        if (keep < share) {
            best = PtGlowAim(true, t.l, t.d - pt_offset(spot.at) * 4.0, t.light / seen);
            keep = keep / share;
        } else {
            keep = (keep - share) / max(1.0 - share, 1e-6);
        }
    }
    best.brings *= sum / f32(PT_GLOW_TRIES);
    return best;
}

// The same for the floor at `at`, were it matte and white (the caller says
// how pale it is). Aiming does badly at a glow close over the floor: a ray
// sent up as a matte floor scatters light finds that (`pt_glow_gather`),
// and the two are weighed as everywhere.
fn pt_glow_floor_aim(at: vec3<f32>, salt: u32) -> PtGlowAim {
    let first = pt_random();
    var keep = pt_random();
    if (!pt_glow_on()) {
        return pt_glow_none();
    }
    pt_glow_seed(salt);
    var sum = 0.0;
    var best = pt_glow_none();
    for (var k = 0u; k < PT_GLOW_FLOOR_TRIES; k++) {
        let spot = pt_glow_spot_in(pt_glow_pick((f32(k) + first) / f32(PT_GLOW_FLOOR_TRIES)));
        let t = pt_glow_try(spot, at);
        if (!t.ok || t.l.y <= 0.0) {
            continue;
        }
        let matte = t.l.y / PT_PI;
        let seen = luminance(t.light);
        let w = matte * seen * pt_mis(t.pdf * PT_GLOW_AIM, matte) * t.geom;
        if (w <= 0.0) {
            continue;
        }
        sum += w;
        let share = w / sum;
        if (keep < share) {
            best = PtGlowAim(true, t.l, t.d - pt_offset(spot.at) * 4.0, t.light / seen);
            keep = keep / share;
        } else {
            keep = (keep - share) / max(1.0 - share, 1e-6);
        }
    }
    best.brings *= sum / f32(PT_GLOW_FLOOR_TRIES);
    return best;
}

// The glow one ray sent up from the floor (from `start`, just over it) meets,
// as a matte white floor would give it back: what it meets glows as the
// table has its triangle.
fn pt_glow_gather(start: vec3<f32>) -> vec3<f32> {
    let u = pt_random2();
    if (!pt_glow_on()) {
        return vec3<f32>(0.0);
    }
    var light = vec3<f32>(0.0);
    let dir = pt_cosine(vec3<f32>(0.0, 1.0, 0.0), u);
    if (dir.y > 1e-4) {
        let h = pt_closest(start, dir, pt.params.w);
        if (h.kind == 1u && h.area > 0.0) {
            let row = pt_glow[pt_objects[h.object].glow_base + h.prim];
            let given = pt_glow_seen(row.xy, abs(dot(h.geo, dir)));
            if (bitcast<f32>(row.z) > 0.0 && given.r + given.g + given.b > 0.0) {
                var weight = 1.0;
                if (h.front) {
                    weight = pt_mis(dir.y / PT_PI, PT_GLOW_AIM * pt_glow_pdf(h, h.t, dir));
                }
                if (PT_FOG) {
                    weight *= pt_fog_through(start, dir, h.t);
                }
                light += given * weight;
            }
        }
    }
    return light;
}

// Triangle `g` of all as a light, roughly: its glow (the Look's and what is
// painted there) at its middle seen straight on and from low down (the
// pattern smoothed to the triangle's own size, so a triangle bigger than
// the pattern's lines does not land between them), and its area.
struct PtGlowPower {
    straight: vec3<f32>,
    low: vec3<f32>,
    area: f32,
};

fn pt_glow_power_of(g: u32) -> PtGlowPower {
    var power = PtGlowPower(vec3<f32>(0.0), vec3<f32>(0.0), 0.0);
    if (g >= pt.glow.x) {
        return power;
    }
    let oi = pt_glow_object(g);
    let h = pt_hit_on(oi, g - pt_objects[oi].glow_base, vec2<f32>(1.0 / 3.0));
    if (h.area <= 0.0) {
        return power;
    }
    let n = h.smooth_n;
    // `PT_GLOW_LOW` is the cosine between this and the outside.
    let low = normalize(n * 0.3 + pt_frame(n)[0] * 0.95);
    for (var k = 0; k < 2; k++) {
        let view = select(n, low, k == 1);
        var seen = h;
        pt_orient(&seen, -view);
        let s = pt_surface(seen, view, vec2<u32>(0u), sqrt(h.area));
        let given = pt_glow_of(s, seen);
        if (k == 0) {
            power.straight = given;
        } else {
            power.low = given;
        }
    }
    power.area = h.area;
    return power;
}

// Running sums of `pt_scan` (one value a thread of the group), in place.
fn pt_scan_group(li: u32) {
    for (var step = 1u; step < 256u; step *= 2u) {
        var add = 0.0;
        if (li >= step) {
            add = pt_scan[li - step];
        }
        workgroupBarrier();
        pt_scan[li] += add;
        workgroupBarrier();
    }
}

// The table's first half: each group a block, each thread four triangles:
// their glow, the light each gives off (the two views' mean, by its area)
// and that summed within the block so far, then the block's sum; and, for
// telling whether the glows are a small part of the scene
// (`pt_glow_small`), the block's sums of each triangle's light squared over
// its area, and of the areas.
@compute @workgroup_size(256)
fn cs_glow_power(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>,
                 @builtin(local_invocation_index) li: u32) {
    let block = wg.y * groups.x + wg.x;
    if (block >= pt.glow.y) {
        return;
    }
    let first = block * PT_GLOW_BLOCK + li * 4u;
    var lights = array<vec2<u32>, 4>(vec2<u32>(0u), vec2<u32>(0u), vec2<u32>(0u), vec2<u32>(0u));
    var p = array<f32, 4>(0.0, 0.0, 0.0, 0.0);
    var run = 0.0;
    var spiky = 0.0;
    var area = 0.0;
    for (var k = 0u; k < 4u; k++) {
        let one = pt_glow_power_of(first + k);
        lights[k] = vec2<u32>(pt_pack_light(one.straight), pt_pack_light(one.low));
        p[k] = 0.5 * luminance(one.straight + one.low) * one.area;
        run += p[k];
        if (one.area > 0.0) {
            spiky += p[k] * p[k] / one.area;
            area += one.area;
        }
    }
    pt_scan[li] = run;
    workgroupBarrier();
    pt_scan_group(li);
    var before = pt_scan[li] - run;
    for (var k = 0u; k < 4u; k++) {
        let g = first + k;
        if (g < pt.glow.x) {
            before += p[k];
            pt_glow[g] = vec4<u32>(lights[k], bitcast<u32>(p[k]), bitcast<u32>(before));
        }
    }
    var whole = 0.0;
    if (li == 255u) {
        whole = pt_scan[255];
    }
    workgroupBarrier();
    pt_scan[li] = spiky;
    workgroupBarrier();
    pt_scan_group(li);
    var spikes = 0.0;
    if (li == 255u) {
        spikes = pt_scan[255];
    }
    workgroupBarrier();
    pt_scan[li] = area;
    workgroupBarrier();
    pt_scan_group(li);
    if (li == 255u) {
        pt_glow[pt.glow.x + block] = bitcast<vec4<u32>>(vec4<f32>(whole, 0.0, spikes, pt_scan[255]));
    }
}

// The table's second half: the blocks' running sums, by one group; and the
// two sums of every block's that `pt_glow_small` reads, last in the table.
@compute @workgroup_size(256)
fn cs_glow_blocks(@builtin(local_invocation_index) li: u32) {
    let tris = pt.glow.x;
    let blocks = pt.glow.y;
    let per = (blocks + 255u) / 256u;
    let first = min(li * per, blocks);
    let end = min(first + per, blocks);
    var run = 0.0;
    var spiky = 0.0;
    var area = 0.0;
    for (var k = first; k < end; k++) {
        let row = pt_glow_row(tris + k);
        run += row.x;
        spiky += row.z;
        area += row.w;
    }
    pt_scan[li] = run;
    workgroupBarrier();
    pt_scan_group(li);
    var before = pt_scan[li] - run;
    for (var k = first; k < end; k++) {
        let row = pt_glow_row(tris + k);
        before += row.x;
        pt_glow[tris + k] = bitcast<vec4<u32>>(vec4<f32>(row.x, before, row.z, row.w));
    }
    workgroupBarrier();
    pt_scan[li] = spiky;
    workgroupBarrier();
    pt_scan_group(li);
    var spikes = 0.0;
    if (li == 255u) {
        spikes = pt_scan[255];
    }
    workgroupBarrier();
    pt_scan[li] = area;
    workgroupBarrier();
    pt_scan_group(li);
    if (li == 255u) {
        pt_glow[tris + blocks] = bitcast<vec4<u32>>(vec4<f32>(spikes, pt_scan[255], 0.0, 0.0));
    }
}


// ---- the pass ---------------------------------------------------------------------

@compute @workgroup_size(8, 8)
fn cs_path(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(pt_out);
    var pixel = id.xy;
    if (pt.schedule.x != 0u) {
        let group = id.xy / PT_AREA;
        let slot = group.y * pt.schedule.y + group.x;
        if (slot >= pt.schedule.x) { return; }
        let tile = pt_areas[pt.schedule.w + slot];
        let cell = vec2<u32>(tile % pt.schedule.z, tile / pt.schedule.z);
        pixel = cell * PT_AREA + id.xy % PT_AREA;
    }
    if (any(pixel >= size)) { return; }
    if (pt.burst.w != 0.0 && pt.schedule.x == 0u) {
        // Adaptive passes resolve from sums or skip the preview. A closed
        // group need neither load those sums nor write a scratch image.
        let had = pt_areas[(pixel.y / PT_AREA) * ((size.x + PT_AREA - 1u) / PT_AREA) + pixel.x / PT_AREA];
        if (had > 0u) {
            return;
        }
    }
    // One sample of the pixel, or a burst of them in this one pass: where
    // few areas still take samples, a pass costs more to set going than to
    // trace, so each does the work of several. Their average goes out, and
    // is folded into the picture as that many samples (refine.rs).
    let first = u32(pt.params.x);
    if (!PT_BURST) {
        let value = pt_take(pixel, size, first, false);
        if (pt.burst.w == 0.0) {
            textureStore(pt_out, pixel, value);
        }
        return;
    }
    let burst = u32(max(pt.burst.x, 1.0));
    var total = vec4<f32>(0.0);
    for (var k = 0u; k < burst; k++) {
        total += pt_take(pixel, size, first + k, burst > 1u);
    }
    if (pt.burst.w == 0.0) {
        textureStore(pt_out, pixel, total / f32(burst));
    }
}

// ---- light under the surface ------------------------------------------------
//
// Skin, wax, jade, marble: some of the light that would have left as matte
// light where it arrived goes in instead, wanders about inside and comes
// out somewhere else, tinted by what it passed through. Followed as it
// happens (Cycles' Random Walk): into the surface, then flight after flight
// of a random length in a random direction, each losing a little to the
// material, until one meets the surface from inside. How far a flight goes
// and how much it loses come from the surface's own colour and how deep
// light is to get (Christensen and Burley's fit, as Cycles had it), so the
// surface still shows the colour it was given.

// The most flights a walk takes before it is given up (a white material
// loses next to nothing at each, and walks on for hundreds: cut short, it
// comes out darker than it should), and the flight from which one that
// carries little ends early.
const PT_WALK_FLIGHTS: u32 = 256u;
const PT_WALK_ROULETTE_FROM: u32 = 8u;
// Where the numbers of a walk and its way out start, in bounces' worth:
// past the last bounce a path can have (two bounces' worth to each walk).
const PT_WALK_DIMS: u32 = 128u;

// The walk's own random numbers: it takes far more than a bounce's share of
// the even sequence, whose evenness is lost on so many steps anyway. Only
// its way in and its first flights, which say most about where it comes
// out, take theirs from the even sequence (`PT_WALK_EVEN` pairs of them).
var<private> pt_walk_state: u32;
const PT_WALK_EVEN: u32 = 2u;

fn pt_walk_seed(bounce: u32) {
    pt_walk_state = pt_hash(pt_rng ^ pt_hash(pt_index * 0x9E3779B9u + bounce * 0x85EBCA6Bu + 0x632BE5ABu));
}

fn pt_walk_random() -> f32 {
    pt_walk_state = pt_walk_state * 747796405u + 2891336453u;
    let word = ((pt_walk_state >> ((pt_walk_state >> 28u) + 4u)) ^ pt_walk_state) * 277803737u;
    return f32(((word >> 22u) ^ word) >> 8u) / 16777216.0;
}

// The surface as plain matte light would leave it with only `1 - share` of
// that light, the rest going under the surface: a way of its own for a path
// to take (`pt_sample`), as likely as that share of the matte way was.
fn pt_go_under(b: PtBsdf, share_in: f32) -> PtBsdf {
    var o = b;
    let share = saturate(share_in);
    let moved = b.p_diffuse * share;
    if (moved <= 0.0) {
        return o;
    }
    o.p_under = moved;
    o.p_diffuse = b.p_diffuse - moved;
    // The share that goes under, past the lacquer, over how likely the way
    // is picked.
    o.under_gain = b.coat_through / b.p_diffuse;
    o.under_albedo = b.diffuse;
    o.diffuse = b.diffuse * (1.0 - share);
    // The real thing, in place of the wrapped light that stood in for it.
    o.scatter = vec3<f32>(0.0);
    return o;
}

// A plain white matte surface facing `n`: what light from under the
// surface leaves through (its colour it has from the walk).
fn pt_matte(n: vec3<f32>) -> PtBsdf {
    var b: PtBsdf;
    b.n = n;
    b.diffuse = vec3<f32>(1.0);
    b.f0 = vec3<f32>(0.0);
    b.al = vec2<f32>(1.0);
    b.frame = pt_frame(n);
    b.energy = vec3<f32>(0.0);
    b.sheen = 0.0;
    b.sheen_a = 1.0;
    b.scatter = vec3<f32>(0.0);
    b.wrap = 0.0;
    b.scatter_shadow = 0.0;
    b.coat = 0.0;
    b.coat_a = 1.0;
    b.coat_n = n;
    b.coat_through = 1.0;
    b.p_diffuse = 1.0;
    b.p_spec = 0.0;
    b.p_sheen = 0.0;
    b.p_coat = 0.0;
    b.p_under = 0.0;
    b.under_gain = 0.0;
    b.under_albedo = vec3<f32>(0.0);
    return b;
}

struct PtWalked {
    // It came back out; what it carries of the light; and the surface it
    // met from inside (so its normals face inward).
    out: bool,
    carried: vec3<f32>,
    h: PtHit,
};

// A walk under the surface from `entry` (met from outside), whose matte
// colour would have been `albedo`, light getting `reach` deep (per colour,
// world units). Pieces pushed into each other count as one body: the walk
// is out when it has left as many surfaces as it has entered.
fn pt_walk(entry: PtHit, albedo: vec3<f32>, reach: vec3<f32>, bounce: u32) -> PtWalked {
    var w: PtWalked;
    w.out = false;
    w.carried = vec3<f32>(0.0);
    // What each scattering keeps of the light, and how thick the material
    // is to it, for the surface to come out `albedo` and the light to get
    // `reach` deep.
    let a = clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0));
    let kept = vec3<f32>(1.0) - exp(a * (vec3<f32>(-5.09406) + a * (vec3<f32>(2.61188) - a * 4.31805)));
    let fit = vec3<f32>(1.9) - a + 3.5 * (a - vec3<f32>(0.8)) * (a - vec3<f32>(0.8));
    // Convert reduced scattering to true scattering for a forward phase
    // function. Preserve absorption and transport length as directionality
    // changes. At zero the original isotropic walk is unchanged.
    let g = look.under.z;
    let extinction = vec3<f32>(1.0) / max(reach * fit, vec3<f32>(1e-7));
    let scatter = kept / (1.0 - g);
    let scale = (vec3<f32>(1.0) - kept) + scatter;
    let thick = extinction * scale;
    let retained = scatter / scale;

    pt_walk_seed(bounce);
    var at = entry.at - entry.geo * pt_offset(entry.at);
    var dir = pt_cosine(-entry.geo, pt_random2());
    var carried = vec3<f32>(1.0);
    var deep = 1;
    for (var flight = 0u; flight < PT_WALK_FLIGHTS; flight++) {
        // The flight's length is drawn for one colour, picked as often as
        // it still matters, and weighed for all three.
        let matters = carried * retained;
        let all = matters.x + matters.y + matters.z;
        if (!(all > 0.0)) {
            return w;
        }
        let share = matters / all;
        var flown = vec2<f32>(0.0);
        var turned = vec2<f32>(0.0);
        if (flight < PT_WALK_EVEN) {
            flown = pt_random2();
            turned = pt_random2();
        } else {
            flown = vec2<f32>(pt_walk_random(), pt_walk_random());
            turned = vec2<f32>(pt_walk_random(), pt_walk_random());
        }
        let pick = flown.x;
        var rate = thick.z;
        if (pick < share.x) {
            rate = thick.x;
        } else if (pick < share.x + share.y) {
            rate = thick.y;
        }
        let far = -log(max(1.0 - flown.y, 1e-12)) / rate;
        var left = far;
        var gone = 0.0;
        var met = false;
        for (var crossed = 0; crossed < 6; crossed++) {
            let h = pt_closest(at, dir, left);
            if (h.kind == 0u) {
                at += dir * left;
                break;
            }
            gone += h.t;
            deep += select(-1, 1, h.front);
            if (deep <= 0) {
                met = true;
                w.h = h;
                break;
            }
            // Into, or out of, a piece that lies inside this one: on.
            let past = h.t + pt_offset(h.at) * 2.0;
            at += dir * past;
            left -= past;
            if (left <= 0.0) {
                break;
            }
        }
        if (met) {
            let through = exp(-thick * gone);
            w.carried = carried * through / max(dot(share, through), 1e-20);
            w.out = true;
            return w;
        }
        let through = exp(-thick * far);
        carried *= retained * thick * through / max(dot(share, thick * through), 1e-20);
        if (flight >= PT_WALK_ROULETTE_FROM) {
            let keep = clamp(pt_max3(carried), 0.02, 1.0);
            if (pt_walk_random() > keep) {
                return w;
            }
            carried /= keep;
        }
        if (g > 1e-3) {
            dir = pt_hg_turn(dir, turned, g);
            continue;
        }
        // Scattered every way alike.
        let z = 1.0 - 2.0 * turned.x;
        let r = sqrt(max(1.0 - z * z, 0.0));
        let turn = TAU * turned.y;
        dir = vec3<f32>(r * cos(turn), r * sin(turn), z);
    }
    return w;
}

// ---- one sample ----------------------------------------------------------------

// One sample of `pixel`, numbered `sample`: its light, and whether it met
// anything (the picture's alpha); added to the pixel's sums while they are
// kept. With `own_shift` the sample moves the view its own fraction of a
// pixel (a burst's samples); otherwise the pass's shift is every pixel's.
fn pt_take(pixel: vec2<u32>, size: vec2<u32>, sample: u32, own_shift: bool) -> vec4<f32> {
    pt_seed(pixel, sample);
    let transparent = pt.params.z > 0.5;
    let reach = pt.params.w;
    let ordinary = u32(pt.params.y);
    var most = ordinary;
    let clamp_indirect = pt.more.x;
    let finish = PT_FINISH;

    // The pixel's line of sight (the view is moved a fraction of a pixel
    // each sample, which smooths the edges as the samples add up).
    var ndc = vec2<f32>((f32(pixel.x) + 0.5) / f32(size.x) * 2.0 - 1.0, 1.0 - (f32(pixel.y) + 0.5) / f32(size.y) * 2.0);
    if (own_shift) {
        // The pass's shift taken back out and the sample's own put in.
        let k = sample - u32(pt.params.x);
        let row = pt.offsets[k / 2u];
        let moved = select(row.xy, row.zw, k % 2u == 1u);
        ndc += vec2<f32>(moved.x * 2.0 / f32(size.x), -moved.y * 2.0 / f32(size.y));
    }
    let near = pt.unproject * vec4<f32>(ndc, 1.0, 1.0);
    var origin = near.xyz / near.w;
    // The direction without taking one point from another: two points on
    // the line of sight a little apart, far from the world's middle or with
    // the near plane close, differ by less than their numbers can hold, and
    // the rays came out in steps. In perspective the depth 0 point lies at
    // infinity, and its first three numbers are the direction itself; in
    // orthographic every ray runs along the depth column, backwards.
    let perspective = g.viewport.z > 0.0;
    var dir: vec3<f32>;
    if (perspective) {
        dir = (pt.unproject * vec4<f32>(ndc, 0.0, 1.0)).xyz;
    } else {
        dir = -pt.unproject[2].xyz;
    }
    dir = normalize(dir);
    if (dot(dir, g.cam_forward.xyz) < 0.0) {
        dir = -dir;
    }
    if (pt.lens.w > 0.5) {
        // Through a lens at the eye: the ray goes from a point of the lens's
        // disc through where its line of sight meets the plane in focus, so
        // what lies there stays sharp and the rest blurs. An orthographic
        // camera is parked behind the eye; its rays still start back there
        // (on the same line), so nothing between is lost. The disc is as
        // wide as the blur far behind the focus should be in perspective;
        // in an orthographic view, as wide as gives the same blur as far
        // off as what the camera turns about. Its numbers are the sample's
        // dimension 0, which no bounce takes.
        let forward = g.cam_forward.xyz;
        let eye = g.cam_pos.xyz + forward * pt.lens.z;
        let facing = max(dot(dir, forward), 1e-6);
        let at_eye = origin + dir * (dot(eye - origin, forward) / facing);
        let focus = origin + dir * (dot(eye + forward * pt.lens.y - origin, forward) / facing);
        let orbit = select(pt.lens.y, look.cam_params.w, look.cam_params.w > 0.0);
        let scale = select(look.cam_params.x / orbit, g.viewport.z, perspective);
        let radius = pt.lens.x * 2.0 * pt.lens.y * scale;
        pt_dim = 0u;
        let u = pt_random2();
        let turn = TAU * u.y;
        var pupil = radius * sqrt(u.x) * vec2<f32>(cos(turn), sin(turn));
        if (pt.lens.w > 1.5) {
            // Nine equal-area triangles. Uniform interpolation along the
            // selected blade and a square-root radius fill the iris evenly.
            let blade = 9.0 * u.y;
            let angle = (floor(blade) + 0.5) * (TAU / 9.0);
            let axis = vec2<f32>(cos(angle), sin(angle));
            let tangent = vec2<f32>(-axis.y, axis.x);
            let edge = cos(TAU / 18.0) * axis + (2.0 * fract(blade) - 1.0) * sin(TAU / 18.0) * tangent;
            pupil = pt.lens.x * sqrt(u.x) * edge;
        }
        let through = at_eye + g.cam_right.xyz * pupil.x + g.cam_up.xyz * pupil.y;
        dir = normalize(focus - through);
        origin = through - dir * (dot(through - origin, forward) / max(dot(dir, forward), 1e-6));
    }
    // How wide the ray is: one pixel, growing with distance in perspective.
    var width = select(2.0 * look.cam_params.x / f32(size.y), 0.0, perspective);
    var spread = select(0.0, 2.0 * g.viewport.z / f32(size.y), perspective);

    var light = vec3<f32>(0.0);
    var carried = vec3<f32>(1.0);
    var alpha = 0.0;
    // Only bent through glass since the camera: what lies beyond is what
    // the camera sees there (the backdrop, the floor as it shows).
    var seen = true;
    // The first resin reflection can account for a panel even when
    // the path goes through the glass. Count that panel just once.
    var first_panels = false;
    var from_air = false;
    // Whether the ray sampled the matte lobe, and how likely
    // it was picked (0 when it was not picked by a surface lit straight
    // from the lights, so a softbox it meets counts in full).
    var matte = false;
    var picked_pdf = 0.0;
    // Inside resin, which tints what crosses it.
    var inside = false;
    // Highlights are blurred (past a matte bounce).
    var least_a = 0.0;
    // Per-channel glossy share of the BSDF times cosine. The sampled
    // lobe chooses a direction, but both lobes transport light along it.
    var sky_gloss = vec3<f32>(1.0);
    // The ray left a surface (or the fog) that aimed at the lights itself,
    // so a light the ray meets is weighed against that; and it has gone
    // through glass since, which that aim went straight through, tinted:
    // a light it meets now was counted there already.
    var aimed = false;
    var counted = false;
    // Nothing has scattered the ray since the camera (glass and the floor's
    // mirror may have turned it): a glow it meets is as bright as it looks.
    // Past that the glow is lighting something, as strongly as its Cast
    // Light says.
    var plain = true;
    // How likely the surface or fog the ray left was to send it this way,
    // when that also aimed at the glows (0 when it did not).
    var aimed_glow = 0.0;
    // The ray has gone through glass since something that aimed at the
    // glows: that aim went straight through the glass, so a glow the ray
    // meets now was counted there already.
    var glow_counted = false;
    // Surfaces aim at the glows where those are a small part of the scene.
    var glow_near = false;
    if (PT_GLOW_LIGHTS) {
        glow_near = PT_GLOW_NEAR && pt_glow_on() && pt_glow_small();
    }
    // What the camera's ray met first: nothing, unless set below.
    var guide = PtGuide(vec3<f32>(1.0), vec3<f32>(0.0), 0.0);

    for (var bounce = 0u; bounce <= most; bounce++) {
        pt_bounce_dims(bounce);
        let h = pt_meet(origin, dir, reach);
        var far = select(reach, h.t, h.kind != 0u);
        // One medium at a time. Inside closed resin sample the distance
        // to a collision before the exit, with absorption over that segment.
        var fog_t = -1.0;
        let volume = PT_FINISH == PT_RESIN && inside && look.under_tint.w > 0.0;
        if (volume && h.kind != 0u) {
            let flight = -log(max(1.0 - pt_random(), 1e-7)) / look.under_tint.w;
            if (flight < far) {
                fog_t = max(flight, 1e-9);
                far = fog_t;
            }
        } else if (PT_FOG && !inside) {
            fog_t = pt_fog_flight(origin, dir, far, pt_random());
            if (fog_t > 0.0) {
                far = fog_t;
            }
        }
        // The light straight from the softboxes, for a ray a surface sent
        // out: the camera does not see the lights themselves.
        if (!seen && !(bounce == 1u && first_panels)) {
            let count = light_count();
            for (var i = 0; i < count; i++) {
                if (!pt_is_softbox(i)) {
                    continue;
                }
                let t = pt_softbox_hit(i, origin, dir, far);
                if (t > 0.0) {
                    var weight = 1.0;
                    if (counted) {
                        weight = 0.0;
                    } else if (picked_pdf > 0.0) {
                        let facing = -dot(dir, pt_softbox_facing(i));
                        weight = pt_mis(picked_pdf, pt_softbox_pdf(i, t, facing));
                    }
                    var add = carried * pt_softbox_radiance(i) * weight * spot_gain(i, origin, from_air);
                    if (clamp_indirect > 0.0 && bounce > 1u) {
                        add *= min(1.0, clamp_indirect / max(luminance(add), 1e-6));
                    }
                    light += add;
                }
            }
        }
        from_air = false;
        if (fog_t > 0.0) {
            // Scattered in fog or resin: lit there straight from the lights,
            // then on in a new direction.
            let at = origin + dir * fog_t;
            width += spread * fog_t;
            if (bounce == 0u) {
                alpha = 1.0;
                guide = PtGuide(look.fog_color.rgb, -dir, fog_t);
            }
            let g = select(look.fog.z, look.under.z, volume);
            if (volume) {
                let tint = max(look.finish.v[0].rgb, vec3<f32>(1e-3));
                carried *= pow(tint, vec3<f32>(fog_t / max(look.finish.v[0].w, 1e-5)));
            } else {
                carried *= look.fog_color.rgb;
            }
            let fog_aims = glow_near && !volume;
            var glow_aim = pt_glow_none();
            if (fog_aims) {
                glow_aim = pt_glow_fog_aim(at, dir, bounce * 4u + 2u);
                glow_aim.brings *= look.glow_light.x;
            }
            from_air = !volume;
            var add = carried * pt_medium_direct(at, dir, glow_aim, g, from_air);
            if (clamp_indirect > 0.0 && bounce > 0u) {
                add *= min(1.0, clamp_indirect / max(luminance(add), 1e-6));
            }
            light += add;
            let next = pt_hg_turn(dir, pt_random2(), g);
            picked_pdf = pt_phase(dot(dir, next), g);
            aimed_glow = select(0.0, picked_pdf, fog_aims);
            glow_counted = false;
            plain = false;
            origin = at;
            dir = next;
            seen = false;
            matte = true;
            sky_gloss = vec3<f32>(0.0);
            aimed = true;
            counted = false;
            least_a = max(least_a, PT_SOFTEN);
            spread = max(spread, 0.3);
            if (bounce >= PT_ROULETTE_FROM) {
                let keep = clamp(pt_max3(carried), 0.05, 0.95);
                if (pt_random() > keep) {
                    break;
                }
                carried /= keep;
            }
            continue;
        }
        if (inside && h.kind != 0u) {
            // Tinted by the resin crossed: Beer and Lambert.
            let tint = max(look.finish.v[0].rgb, vec3<f32>(1e-3));
            carried *= pow(tint, vec3<f32>(h.t / max(look.finish.v[0].w, 1e-5)));
        }

        // Nothing: the world beyond.
        if (h.kind == 0u) {
            var beyond: vec3<f32>;
            if (seen) {
                if (bounce == 0u) {
                    beyond = select(pt_background(dir, ndc), vec3<f32>(0.0), transparent);
                } else {
                    beyond = backdrop(dir);
                }
            } else if (pt_env_lights()) {
                // The HDRI itself, weighed against the surface's own aim at it.
                var weight = 1.0;
                if (counted) {
                    weight = 0.0;
                } else if (aimed && picked_pdf > 0.0) {
                    weight = pt_mis(picked_pdf, pt_env_pdf(dir));
                }
                let strength = mix(vec3<f32>(pt.more.z), vec3<f32>(look.env_params.y), sky_gloss);
                beyond = pt_env_seen(dir) * strength * weight;
            } else if (all(sky_gloss == vec3<f32>(0.0))) {
                beyond = pt_sky(dir);
            } else {
                beyond = pt_environment(dir, picked_pdf);
                if (any(sky_gloss < vec3<f32>(1.0))) {
                    beyond = mix(pt_sky(dir), beyond, sky_gloss);
                }
            }
            var add = carried * beyond;
            if (clamp_indirect > 0.0 && bounce > 1u) {
                add *= min(1.0, clamp_indirect / max(luminance(add), 1e-6));
            }
            light += add;
            break;
        }
        width += spread * h.t;

        // The floor.
        if (h.kind == 2u) {
            // The shadow catcher: the backdrop darkened where the model
            // takes light from the floor, and the model reflected in it.
            if (bounce == 0u) {
                guide = PtGuide(vec3<f32>(1.0), vec3<f32>(0.0, 1.0, 0.0), h.t);
            }
            // The glows' light on the floor: a pool of it under and round
            // the model, as a pale matte floor would give it back.
            var glow_aim = pt_glow_none();
            if (PT_GLOW_LIGHTS) {
                glow_aim = pt_glow_floor_aim(h.at, bounce * 4u + 3u);
            }
            var glow_lit = vec3<f32>(0.0);
            var focused = vec3<f32>(0.0);
            let dark = pt_floor_dark(h.at, glow_aim, &glow_lit, &focused);
            var behind = vec3<f32>(0.0);
            if (!seen) {
                // Keep the studio floor's bounce colour even for alpha
                // exports. Use the same rig visibility, coloured transmission,
                // sky occlusion and pools of light as the visible floor.
                behind = g.bg_bottom.rgb;
                if (look.bg_params.x > 1.5) {
                    behind = ambient(vec3<f32>(0.0, 1.0, 0.0)) * 0.5;
                }
            } else if (!transparent) {
                behind = select(backdrop(dir), pt_background(dir, ndc), bounce == 0u);
            }
            behind *= 1.0 - dark;
            let up = vec3<f32>(0.0, 1.0, 0.0);
            let fade = floor_fade(h.at);
            var k = look.floor_more.z * (0.3 + 0.7 * pow5(1.0 - saturate(-dir.y))) * fade;
            var mirrored = vec3<f32>(0.0);
            if (seen && k > 0.0) {
                let u = pt_random2();
                if (PT_GGX_FLOOR) {
                    // Sample visible microfacets. The distribution and the
                    // incident masking cancel the reflection PDF, leaving
                    // Fresnel at the facet and Smith masking toward the model.
                    let a = max(look.floor_more.w * look.floor_more.w * 0.25, 1e-5);
                    let m = pt_visible_normal(up, -dir, a, u);
                    mirrored = reflect(dir, m);
                    let fresnel = 0.3 + 0.7 * pow5(1.0 - saturate(dot(-dir, m)));
                    k = look.floor_more.z * fade * fresnel * pt_g1(max(mirrored.y, 0.0), a);
                } else {
                    let blur = look.floor_more.w * look.floor_more.w * 0.3 * sqrt(u.x);
                    let f = pt_frame(up);
                    let r0 = reflect(dir, up);
                    mirrored = normalize(r0 + f[0] * (blur * cos(TAU * u.y)) + f[1] * (blur * sin(TAU * u.y)));
                }
            }
            let start = h.at + up * pt_offset(h.at);
            var pool = 0.0;
            if (PT_CAUSTICS) {
                let lit = carried * focused * (PT_FLOOR_PALE * fade);
                light += lit;
                pool = saturate(pt_max3(lit));
            }
            if (PT_GLOW_LIGHTS) {
                var lit = carried * (glow_lit + pt_glow_gather(start)) * (PT_FLOOR_PALE * look.glow_light.x * fade);
                if (clamp_indirect > 0.0 && bounce > 0u) {
                    lit *= min(1.0, clamp_indirect / max(luminance(lit), 1e-6));
                }
                light += lit;
                pool = saturate(pool + pt_max3(lit));
            }
            if (!seen) {
                // Stop at the diffuse floor to avoid a mirror feedback loop.
                var add = carried * behind;
                if (clamp_indirect > 0.0 && bounce > 1u) {
                    add *= min(1.0, clamp_indirect / max(luminance(add), 1e-6));
                }
                light += add;
                break;
            }
            if (k > 0.0 && mirrored.y > 0.0 && !pt_clear(start, mirrored, reach)) {
                // The model shows in it: the path carries on into it.
                light += carried * behind * (1.0 - k);
                if (bounce == 0u) {
                    alpha = max(pt_max3(dark) + k * (1.0 - pt_max3(dark)), pool);
                }
                carried *= k;
                origin = start;
                dir = mirrored;
                seen = false;
                matte = false;
                picked_pdf = 0.0;
                aimed_glow = 0.0;
                glow_counted = false;
                sky_gloss = vec3<f32>(1.0);
                aimed = false;
                counted = false;
                continue;
            }
            light += carried * behind;
            if (bounce == 0u) {
                alpha = max(pt_max3(dark), pool);
            }
            break;
        }

        // The model.
        if (bounce == 0u) {
            alpha = 1.0;
        }
        let v = -dir;
        let s = pt_surface(h, v, pixel, width);
        let lifted = h.at + h.geo * pt_offset(h.at);
        let sunk = h.at - h.geo * pt_offset(h.at);

        // Resin: glass, unless the ray is scattered by its milkiness.
        let resin = finish == PT_RESIN;
        let haze = saturate(look.finish.v[1].x);
        if (bounce == 0u) {
            // Glass, until the finish says what else (below).
            guide = PtGuide(vec3<f32>(1.0), s.n, h.t);
        }
        if (resin && (look.under_tint.w > 0.0 || !(h.front && pt_random() < haze))) {
            let a = pt_resin_alpha(s);
            let n = s.n;
            let m = pt_visible_normal(n, v, a, pt_random2());
            let eta = select(1.5, 1.0 / 1.5, h.front);
            let reflects = pt_fresnel_dielectric(saturate(dot(v, m)), eta);
            // The key's glint on the glass: the reflection lit straight from
            // the distant lights, which no bounce can meet.
            if (h.front) {
                // Integrate the Fresnel choice for the first glint. The
                // visible GGX normal already sampled the reflection direction.
                // This avoids waiting for a rare reflected path to hit a bright
                // panel. Other bounces and scattering in fog keep their MIS.
                let mirror = reflect(-v, m);
                first_panels = bounce == 0u && !PT_FOG && dot(mirror, h.geo) > 0.0;
                var glint = vec3<f32>(0.0);
                let count = light_count();
                for (var i = 0; i < count; i++) {
                    if (pt_is_softbox(i)) {
                        if (first_panels) {
                            let distance = pt_softbox_hit(i, lifted, mirror, reach);
                            if (distance > 0.0 && pt_clear(lifted, mirror, distance)) {
                                var visible = 1.0;
                                if (look.floor.x > 0.5 && mirror.y < -1e-6) {
                                    let t = (look.floor.y - lifted.y) / mirror.y;
                                    if (t > 0.0 && t < distance) {
                                        visible -= floor_fade(lifted + t * mirror);
                                    }
                                }
                                glint += pt_softbox_radiance(i) * spot_gain(i, h.at, false) * (visible * reflects * pt_g1(abs(dot(n, mirror)), a));
                            }
                        }
                        continue;
                    }
                    let l = pt_distant_toward(i);
                    let nl = dot(n, l);
                    if (nl > 0.0 && dot(h.geo, l) > 0.0) {
                        let shade = mix(1.0, select(0.0, 1.0, pt_clear(lifted, l, reach)), look.light_params.z);
                        let hv = normalize(l + v);
                        let nv = max(dot(n, v), 1e-4);
                        let f = pt_fresnel_dielectric(saturate(dot(v, hv)), 1.0 / 1.5);
                        glint += look.light_color[i].rgb * PT_PI
                            * (f * d_ggx(saturate(dot(n, hv)), a) * v_smith(nv, nl, a) * nl * shade);
                    }
                }
                var add = carried * glint;
                if (clamp_indirect > 0.0 && bounce > 0u) {
                    add *= min(1.0, clamp_indirect / max(luminance(add), 1e-6));
                }
                light += add;
            }
            var next: vec3<f32>;
            if (pt_random() < reflects) {
                next = reflect(-v, m);
                if (dot(next, h.geo) <= 0.0) {
                    break;
                }
                origin = lifted;
                seen = false;
                aimed = false;
            } else {
                next = refract(-v, m, eta);
                if (dot(next, next) < 0.5 || dot(next, h.geo) >= 0.0) {
                    break;
                }
                origin = sunk;
                inside = h.front;
                counted = counted || aimed;
                glow_counted = glow_counted || aimed_glow > 0.0;
            }
            sky_gloss = vec3<f32>(1.0);
            carried *= pt_g1(abs(dot(n, next)), a);
            dir = next;
            matte = false;
            // No BSDF/light MIS on glass. The first reflection's direct
            // panel contribution was already integrated above.
            picked_pdf = 0.0;
            aimed_glow = 0.0;
            spread = max(spread, a);
            continue;
        }

        // An opaque surface: the finish's colour and gloss here.
        var m: MaterialSample;
        if (resin) {
            // A milky resin scatters light back out in its colour.
            m = material(s, look.finish.v[0].rgb);
            m.smoothness = look.finish.v[1].y;
        } else if (PT_PAINT && pt_objects[h.object].painted != 0u) {
            m = pt_painted(s, h);
        } else {
            m = pt_material(s, finish);
        }
        if (PT_WEAR) {
            m.smoothness = worn_smoothness(s, m.smoothness);
        }
        var dim = m.dim;
        var given_off = select(m.emission, vec3<f32>(0.0), resin);
        // What glows here: the Look's glow, and a glow painted here.
        var glows = vec3<f32>(0.0);
        if (PT_PAINT && !resin && pt_objects[h.object].painted != 0u) {
            glows = pt_painted_glow(s, h);
        }
        if (PT_GLOW) {
            let glow = finish_glow(s, look.glow);
            given_off = given_off * glow.dim + glow.emission;
            glows = glows * glow.dim + glow.emission;
            dim *= glow.dim;
        }
        if (!plain) {
            // A glow met by a ray something scattered is lighting that
            // thing: as strongly as the glows' Cast Light says. Where what
            // the ray left aimed at the glows itself, the light is weighed
            // against that way of finding it; and counted there already
            // where the ray has gone through glass since.
            var weight = look.glow_light.x;
            if (h.front && pt_glow_on()) {
                if (glow_counted) {
                    weight = 0.0;
                } else if (aimed_glow > 0.0) {
                    weight *= pt_mis(aimed_glow, PT_GLOW_AIM * pt_glow_pdf(h, h.t, dir));
                }
            }
            given_off += glows * (weight - 1.0);
        }
        var add = carried * given_off;
        carried *= dim;
        var b = pt_bsdf(m, s, v, h.geo, least_a);
        if (bounce == 0u) {
            guide = PtGuide(min((b.diffuse + b.f0) * dim, vec3<f32>(1.0)), b.n, h.t);
        }
        if (PT_UNDER && h.front && !matte) {
            // Some of its matte light goes under the surface. Only where
            // the surface is seen or mirrored: what a matte bounce gathers
            // from it is as bright either way, and much sooner had plain.
            b = pt_go_under(b, look.under.x);
        }
        let aims = glow_near;
        var glow_aim = pt_glow_none();
        if (aims) {
            glow_aim = pt_glow_aim(b, h.at, h.geo, v, bounce * 4u);
            glow_aim.brings *= look.glow_light.x;
        }
        add += carried * pt_direct(b, h.at, lifted, h.geo, v, glow_aim, bounce > 0u);
        if (clamp_indirect > 0.0 && bounce > 0u) {
            add *= min(1.0, clamp_indirect / max(luminance(add), 1e-6));
        }
        light += add;

        // On, in a direction the surface scatters light into.
        var next = pt_sample(b, v);
        var leave = lifted;
        var facing = h.geo;
        var toward = v;
        if (PT_UNDER && next.under) {
            // Under the surface, and out again somewhere else: lit there
            // as a matte surface is, and on from there.
            // The walk, the lights where it comes out and the way on from
            // there take numbers of their own, past every bounce's.
            pt_bounce_dims(PT_WALK_DIMS + bounce * 2u);
            let walked = pt_walk(h, b.under_albedo, look.under.y * look.under_tint.rgb, bounce);
            if (!walked.out) {
                break;
            }
            carried *= walked.carried * b.under_gain;
            facing = -walked.h.geo;
            toward = -walked.h.smooth_n;
            leave = walked.h.at + facing * pt_offset(walked.h.at);
            b = pt_matte(toward);
            var out_aim = pt_glow_none();
            if (aims) {
                out_aim = pt_glow_aim(b, walked.h.at, facing, toward, bounce * 4u + 1u);
                out_aim.brings *= look.glow_light.x;
            }
            var lit = carried * pt_direct(b, walked.h.at, leave, facing, toward, out_aim, bounce > 0u);
            if (clamp_indirect > 0.0 && bounce > 0u) {
                lit *= min(1.0, clamp_indirect / max(luminance(lit), 1e-6));
            }
            light += lit;
            next = pt_sample(b, toward);
        }
        if (dot(next.dir, facing) <= 0.0) {
            break;
        }
        let parts = pt_eval_parts(b, toward, next.dir);
        let f = vec4<f32>(parts.matte + parts.gloss, parts.pdf);
        if (f.a <= 0.0) {
            break;
        }
        carried *= f.rgb / f.a;
        sky_gloss = parts.gloss / max(f.rgb, vec3<f32>(1e-12));
        aimed = true;
        counted = false;
        origin = leave;
        dir = next.dir;
        seen = false;
        matte = !next.glossy;
        picked_pdf = f.a;
        aimed_glow = select(0.0, f.a, aims);
        glow_counted = false;
        plain = false;
        if (matte) {
            least_a = max(least_a, PT_SOFTEN);
        }
        spread = max(spread, select(0.3, max(b.al.x, b.al.y), next.glossy));
        inside = false;

        // Metal facing metal can reflect a panel or the sky through a
        // narrow gap well past the ordinary limit. Grant one more segment
        // at a time, only for a glossy metal reflection at the current
        // limit. An intervening diffuse hit cannot extend the chain.
        let metal = next.glossy && m.metallic >= 0.5 && !resin;
        if (metal && bounce == most && bounce < 2u * ordinary) {
            most += 1u;
        }

        // Prefer keeping glossy metal paths over compensating rare survivors
        // with a bright flash. Square-root survival still sheds dim paths.
        // Divide by exactly the probability used to keep this sample.
        if (bounce >= PT_ROULETTE_FROM) {
            let power = pt_max3(carried);
            var keep = clamp(power, 0.05, 0.95);
            if (metal) {
                keep = clamp(sqrt(max(power, 0.0)), 0.05, 1.0);
            }
            if (pt_random() > keep) {
                break;
            }
            carried /= keep;
        }
    }
    if (any(light != light) || any(abs(light) > vec3<f32>(1e30))) {
        light = vec3<f32>(0.0);
    }
    light = max(light, vec3<f32>(0.0));
    if (pt.more.y > 0.5) {
        pt_sum(pixel, size.x, sample, light, alpha, guide);
    }
    return vec4<f32>(light, alpha);
}
