//! How much of a scene its glows cover, told before the picture's first
//! sample, so a painted glow gets the build of the pass that suits it.
//!
//! A glow painted on is aimed at by surfaces and the fog only while it is a
//! small part of the scene (path.wgsl's `pt_glow_small`): glowing eyes,
//! runes. Whether it is can only be told from the table of glowing triangles,
//! which is made on the card. Until this was here every picture with a
//! painted glow took the build with aiming in it (`Variant::near`), and one
//! whose glow turned out wide (veins all over, a lava-like spread) ran 19 to
//! 35% slower for nothing: in that shader every place a ray is sent from
//! slows the whole pass, reached or not.
//!
//! Now the table is made ahead of the first sample, by its two passes alone
//! (they do not depend on the rest of the build), and the three numbers the
//! shader's own test reads are read back: a few bytes, once each time the
//! table has to be made again (the objects, the paint or the glow's settings
//! changed), never while samples add up. From them:
//!
//! - nothing glows (a Glow material in the palette that is painted nowhere
//!   in the picture, or only under resin): the plain build;
//! - a small part glows: the build that aims, as before;
//! - much glows: the plain build, or with a floor the one whose floor alone
//!   aims (`Variant::lights`), which draws the same picture as the aiming
//!   build did there, sooner.
//!
//! The picture is the same either way: in the aiming build the shader's own
//! test switched the aiming off for a wide glow, and the other builds are
//! that build with the unreached code left out.

use std::time::Instant;

use super::*;

/// How much of the scene the glows may cover and still count as a small part
/// of it: path.wgsl's `PT_GLOW_SMALL`.
const GLOW_SMALL: f32 = 0.05;
/// Bytes read back from the table: its last two rows.
const READ: u64 = 2 * GLOW_ROW;

/// How much of a scene its glows cover, as the table of glowing triangles
/// has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlowReach {
    /// Nothing in the picture gives off light to aim at.
    Dark,
    /// The glows are a small part of the scene: surfaces and the fog aim at
    /// them, and the floor.
    Small,
    /// They are spread over much of it: bounces find them as well as aiming
    /// would, for less. Only the floor aims.
    Wide,
}

impl GlowReach {
    /// From the table's sums: all the glows' light, the sum of each
    /// triangle's light squared over its area, and all the area. The test is
    /// `pt_glow_on` and `pt_glow_small` of path.wgsl, number for number.
    pub fn of(total: f32, spikes: f32, area: f32) -> GlowReach {
        if !(total > 0.0) {
            GlowReach::Dark
        } else if total * total < GLOW_SMALL * spikes * area {
            GlowReach::Small
        } else {
            GlowReach::Wide
        }
    }

    /// The build a picture with a glow painted on takes: `variant` with what
    /// aims at the glows settled, `floor` being whether the floor is on.
    pub fn build(self, variant: Variant, floor: bool) -> Variant {
        let (lights, near) = match self {
            GlowReach::Dark => (false, false),
            GlowReach::Small => (true, true),
            GlowReach::Wide => (floor, false),
        };
        Variant { lights, near, ..variant }
    }

    /// In a word, for an agent.
    pub fn word(self) -> &'static str {
        match self {
            GlowReach::Dark => "none",
            GlowReach::Small => "small",
            GlowReach::Wide => "wide",
        }
    }
}

/// What the table's two passes depend on of a build: the palette its paint's
/// code is for, the finish, and whether the Look's glow is on.
type TableKey = (u64, u32, bool);

fn table_key(variant: Variant) -> TableKey {
    (variant.paint, variant.finish, variant.glow)
}

/// What the table is made for, as `Path::trace` keys it (`Pool::glow_made`):
/// the objects, the glow's settings and the palette (`wanted`, from
/// `prepare`), and what of the build tells on the table.
fn made_for(wanted: &[u8], variant: Variant) -> Vec<u8> {
    let mut key = wanted.to_vec();
    key.extend_from_slice(&variant.finish.to_le_bytes());
    key.push(variant.glow as u8);
    key.extend_from_slice(&variant.paint.to_le_bytes());
    key
}

/// What telling the glows' reach keeps between pictures.
#[derive(Default)]
pub(super) struct Reach {
    /// The table's two passes, for each palette, finish and glow met.
    tables: Vec<(TableKey, [wgpu::ComputePipeline; 2])>,
    refused: Vec<TableKey>,
    /// The last reach told, and the table it was told from (`made_for`).
    settled: Option<(Vec<u8>, GlowReach)>,
    /// Bound where the pass's picture goes: the table's passes write none.
    out: Option<wgpu::TextureView>,
    /// Where the table's last rows are read back from.
    read: Option<wgpu::Buffer>,
    /// Bound where the pass's rays go: the table's passes send none. One of
    /// its own, empty, since what the scene's rays meet may be built only in
    /// this frame's work, which goes to the card after the table's.
    rays: Option<wgpu::Tlas>,
    /// How long the last telling took, the card's work and the wait for it.
    pub(super) took: Option<std::time::Duration>,
}

impl Reach {
    /// The table's two passes for `variant`, if they are made.
    pub(super) fn table(&self, variant: Variant) -> Option<[wgpu::ComputePipeline; 2]> {
        let key = table_key(variant);
        self.tables.iter().find(|(k, _)| *k == key).map(|(_, pair)| pair.clone())
    }
}

impl Path {
    /// Whether the pool holds `items`' meshes as last sent (`uploads`):
    /// `prepare` then copies nothing.
    fn holds(&self, items: &[DrawItem], uploads: u64) -> bool {
        self.pool.as_ref().is_some_and(|pool| {
            pool.made_from
                .as_ref()
                .is_some_and(|(u, ids)| *u == uploads && ids.iter().copied().eq(items.iter().map(|i| i.mesh)))
        })
    }

    /// `prepare` for a picture whose glows' reach may have to be told before
    /// its first sample (`settle_glow`): what it copies into the pool goes to
    /// the card at once, as a batch of its own, since the table is made from
    /// the pool before the frame's own work goes. With the pool already
    /// filled it is `prepare`, into the frame's `encoder`.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_ahead(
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
        if self.holds(items, uploads) {
            return self.prepare(gpu, encoder, meshes, items, painted, uploads, glow, palette);
        }
        let mut ahead = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("path pool") });
        let held = self.prepare(gpu, &mut ahead, meshes, items, painted, uploads, glow, palette);
        gpu.queue.submit([ahead.finish()]);
        held
    }

    /// The glows' reach in the picture as `prepare` last found it, drawn by a
    /// build like `variant`, if it has been told (`settle_glow`): nothing
    /// that the table is made from has changed since.
    pub fn glow_reach(&self, variant: Variant) -> Option<GlowReach> {
        let pool = self.pool.as_ref()?;
        let (key, reach) = self.reach.settled.as_ref()?;
        (*key == made_for(&pool.glow_wanted, variant)).then_some(*reach)
    }

    /// The build a picture with a glow painted on is drawn by, its glows'
    /// reach being `reach`: `variant` is the one that aims, as the picture
    /// asks for it. The build the reach asks for (`GlowReach::build`), but
    /// for the view (not a `picture`): there a build takes seconds to make
    /// and the view stands still meanwhile, so while the one wanted is not
    /// made and the one that aims is, that one goes on drawing. It draws the
    /// same picture, only slower, and nothing is made that was not before.
    pub fn build_for(&self, reach: GlowReach, variant: Variant, floor: bool, picture: bool) -> Variant {
        let best = reach.build(variant, floor);
        let made = |v: Variant| self.pipelines.iter().any(|(m, _)| *m == v);
        if picture || made(best) || !made(variant) { best } else { variant }
    }

    /// How long the last telling of the glows' reach took.
    pub fn glow_reach_took(&self) -> Option<std::time::Duration> {
        self.reach.took
    }

    /// The shader a build for `paint`'s palette is made from, made now if it
    /// has not been (as `ready` makes it): whether there is one.
    fn module_ready(&mut self, device: &wgpu::Device, paint: u64, part: impl FnOnce() -> String) -> bool {
        if paint == 0 || self.paint_modules.iter().any(|(p, _)| *p == paint) {
            return true;
        }
        let Some(module) = Self::paint_module(device, part()) else { return false };
        self.paint_modules.push((paint, module));
        true
    }

    pub(super) fn paint_module(device: &wgpu::Device, part: String) -> Option<wgpu::ShaderModule> {
        let source = shader_source_with(Some(&part));
        if let Err(why) = validate(&source) {
            log::warn!("the path tracing shader with paint was refused: {why}");
            return None;
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("path tracing with paint"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        if let Some(e) = pollster::block_on(scope.pop()) {
            log::warn!("the path tracing shader with paint could not be made: {e}");
            return None;
        }
        Some(module)
    }

    /// The table's two passes for `variant` (`cs_glow_power`,
    /// `cs_glow_blocks`), made now unless they are: those a build of the pass
    /// already has (`ready`'s) serve, since nothing else of a build tells on
    /// them. `part` gives the paint's code for the palette, as for `ready`.
    pub(super) fn glow_table(
        &mut self,
        device: &wgpu::Device,
        variant: Variant,
        part: impl FnOnce() -> String,
    ) -> Option<[wgpu::ComputePipeline; 2]> {
        let key = table_key(variant);
        if let Some(pair) = self.reach.table(variant) {
            return Some(pair);
        }
        if self.reach.refused.contains(&key) {
            return None;
        }
        if let Some((_, pair)) = self.glow_pipelines.iter().find(|(v, _)| table_key(*v) == key) {
            let pair = pair.clone();
            self.reach.tables.push((key, pair.clone()));
            return Some(pair);
        }
        if !self.module_ready(device, variant.paint, part) {
            self.reach.refused.push(key);
            return None;
        }
        let module = match variant.paint {
            0 => &self.module,
            p => &self.paint_modules.iter().find(|(q, _)| *q == p)?.1,
        };
        let mut constants =
            vec![("PT_FINISH", variant.finish as f64), ("PT_GLOW", if variant.glow { 1.0 } else { 0.0 })];
        if variant.paint != 0 {
            constants.push(("PT_PAINT", 1.0));
            constants.push(("FINISH", variant.finish as f64));
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let make = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&self.layout),
                module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    zero_initialize_workgroup_memory: false,
                },
                cache: None,
            })
        };
        let pair = [make("cs_glow_power"), make("cs_glow_blocks")];
        if let Some(e) = pollster::block_on(scope.pop()) {
            log::warn!("the glowing triangles' table for {variant:?} could not be made: {e}");
            self.reach.refused.push(key);
            return None;
        }
        self.reach.tables.push((key, pair.clone()));
        Some(pair)
    }

    /// Tells the glows' reach for the picture `prepare_ahead` got ready,
    /// before its first sample: makes the table of glowing triangles for a
    /// build like `variant` (which `trace` then finds made) and reads its
    /// sums back. Waits for the card, a few thousandths of a second. `None`
    /// if it could not be told (the card refused something): the picture is
    /// then drawn by the build that aims, as it used to be.
    #[allow(clippy::too_many_arguments)]
    pub fn settle_glow(
        &mut self,
        gpu: &Gpu,
        inputs: &Inputs,
        params: &PathParams,
        variant: Variant,
        paint: Option<PaintInputs>,
        part: impl FnOnce() -> String,
    ) -> Option<GlowReach> {
        let started = Instant::now();
        let device = &gpu.device;
        let key = made_for(&self.pool.as_ref()?.glow_wanted, variant);
        let (tris, objects) = self.pool.as_ref().map(|pool| (pool.triangles, pool.objects_count))?;
        let blocks = tris.div_ceil(GLOW_BLOCK);
        let rows = tris + blocks + 1;
        let limit = device.limits().max_storage_buffer_binding_size as u64;
        if tris == 0 || rows * GLOW_ROW > limit || rows >= u32::MAX as u64 {
            // No table (`trace` makes none either): nothing aims.
            self.reach.settled = Some((key, GlowReach::Dark));
            return Some(GlowReach::Dark);
        }
        let [power, sums] = self.glow_table(device, variant, part)?;

        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        // Room for the table as `trace` gives it, in a buffer that can also
        // be read back from.
        let pool = self.pool.as_mut()?;
        let readable = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
        if pool.glow.as_ref().is_none_or(|(buffer, room)| *room < rows || !buffer.usage().contains(readable)) {
            let room = (rows + rows / 4).min(limit / GLOW_ROW);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("path glow"),
                size: room * GLOW_ROW,
                usage: readable,
                mapped_at_creation: false,
            });
            pool.glow = Some((buffer, room));
        }
        pool.glow_made = None;
        let table = pool.glow.as_ref()?.0.clone();
        let out = self
            .reach
            .out
            .get_or_insert_with(|| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("path glow token"),
                        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: OUT_FORMAT,
                        usage: wgpu::TextureUsages::STORAGE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            })
            .clone();
        let read = self
            .reach
            .read
            .get_or_insert_with(|| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("path glow read"),
                    size: READ,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .clone();

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("path glow") });
        if self.reach.rays.is_none() {
            let rays = device.create_tlas(&wgpu::CreateTlasDescriptor {
                label: Some("path glow token"),
                max_instances: 1,
                flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE
                    | wgpu::AccelerationStructureFlags::ALLOW_RAY_HIT_VERTEX_RETURN,
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            });
            encoder.build_acceleration_structures(std::iter::empty::<&wgpu::BlasBuildEntry>(), std::iter::once(&rays));
            self.reach.rays = Some(rays);
        }
        let rays = self.reach.rays.clone()?;

        let glow = [tris as u32, blocks as u32, objects as u32, 1];
        gpu.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&PathParams { glow, ..*params }));
        let pool = self.pool.as_ref()?;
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
                    _ => unreachable!("binding {binding} is not one the pass reads"),
                };
                wgpu::BindGroupEntry { binding, resource }
            })
            .collect();
        let group_read = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("path glow inputs"),
            layout: &self.inputs,
            entries: &shared,
        });
        // The pass's own group, with stand-ins where the table's passes read
        // and write nothing: what rays meet (0), the picture (6), its sums (7, the glow table's
        // own stand-in, free while the table itself is bound) and its areas
        // (15).
        let group_own = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("path glow"),
            layout: &self.own,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: rays.as_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: pool.normals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: pool.curv.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: pool.corners.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: pool.objects.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&out) },
                wgpu::BindGroupEntry { binding: 7, resource: self.token.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 8, resource: pool.positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 9, resource: table.as_entire_binding() },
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
                wgpu::BindGroupEntry { binding: 15, resource: self.paint_token.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 16, resource: self.photon_token.as_entire_binding() },
            ],
        });
        // As `trace` lays the two passes out: a group a block of triangles,
        // over two sides when one cannot hold them; then the blocks.
        let across = blocks.min(MOST_GROUPS);
        for (pipeline, size) in [(&power, (across as u32, blocks.div_ceil(across) as u32)), (&sums, (1, 1))] {
            let mut pass =
                encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("path glow"), timestamp_writes: None });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group_read, &[]);
            pass.set_bind_group(1, &group_own, &[]);
            pass.dispatch_workgroups(size.0, size.1, 1);
        }
        // The last block's row (all the light, summed) and the row after it
        // (the two sums `pt_glow_small` reads).
        encoder.copy_buffer_to_buffer(&table, (tris + blocks - 1) * GLOW_ROW, &read, 0, Some(READ));
        let sent = gpu.queue.submit([encoder.finish()]);
        if let Some(e) = pollster::block_on(scope.pop()) {
            log::warn!("the glows' reach could not be told: {e}");
            self.reach.rays = None;
            return None;
        }
        let slice = read.slice(..);
        let (send, mapped) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = send.send(r);
        });
        gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(sent), timeout: None }).ok()?;
        mapped.recv().ok()?.ok()?;
        let numbers: [f32; 8] = bytemuck::pod_read_unaligned(&slice.get_mapped_range().ok()?);
        read.unmap();
        let reach = GlowReach::of(numbers[1], numbers[4], numbers[5]);
        if let Some(pool) = self.pool.as_mut() {
            pool.glow_made = Some(key.clone());
        }
        self.reach.settled = Some((key, reach));
        self.reach.took = Some(started.elapsed());
        log::info!("glows' reach: {reach:?} ({tris} triangles, told in {:.1?})", started.elapsed());
        Some(reach)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain() -> Variant {
        Variant { finish: 3, glow: false, fog: true, paint: 7, burst: true, under: false, lights: true, near: true, mist: false, ggx_floor: false, sample_bounces: false, caustics: false, wear: false }
    }

    #[test]
    fn the_reach_is_told_as_the_shader_tells_it() {
        // Nothing glows, or the sums are not numbers.
        assert_eq!(GlowReach::of(0.0, 0.0, 10.0), GlowReach::Dark);
        assert_eq!(GlowReach::of(f32::NAN, 1.0, 1.0), GlowReach::Dark);
        // One triangle of a hundred alike glows: light 1 over area 1, so its
        // light squared over its area is 1, and it counts as 1% of the area.
        assert_eq!(GlowReach::of(1.0, 1.0, 100.0), GlowReach::Small);
        // Ten of the hundred: all their light 10, squares over areas 10.
        assert_eq!(GlowReach::of(10.0, 10.0, 100.0), GlowReach::Wide);
        // Five of them is where it turns: under 5% is small.
        assert_eq!(GlowReach::of(4.0, 4.0, 100.0), GlowReach::Small);
        assert_eq!(GlowReach::of(6.0, 6.0, 100.0), GlowReach::Wide);
        // The shader's own limit and names: the two must agree.
        let shader = include_str!("../path.wgsl");
        assert!(shader.contains(&format!("const PT_GLOW_SMALL: f32 = {GLOW_SMALL};")));
        assert!(shader.contains("return total * total < PT_GLOW_SMALL * sums.x * sums.y;"));
        assert!(shader.contains(&format!("const PT_GLOW_BLOCK: u32 = {GLOW_BLOCK}u;")));
    }

    #[test]
    fn a_painted_glow_gets_the_build_its_reach_asks_for() {
        let asked = plain();
        // Nothing to aim at: the build without any of it, floor or not.
        for floor in [false, true] {
            let dark = GlowReach::Dark.build(asked, floor);
            assert!(!dark.lights && !dark.near);
            // Glowing eyes: the build that aims, as it always was.
            assert_eq!(GlowReach::Small.build(asked, floor), asked);
        }
        // A glow all over: nothing aims without a floor, so the plain build,
        // the one the picture takes with Cast Light at nothing.
        let wide = GlowReach::Wide.build(asked, false);
        assert_eq!(wide, Variant { lights: false, near: false, ..asked });
        // Over a floor the floor still aims (its pool of light), alone.
        let pooled = GlowReach::Wide.build(asked, true);
        assert!(pooled.lights && !pooled.near);
        // Nothing else of the build is touched.
        assert_eq!((pooled.finish, pooled.fog, pooled.paint, pooled.burst), (3, true, 7, true));
    }

    #[test]
    fn the_table_is_keyed_by_what_tells_on_it() {
        let a = plain();
        // Fog, bursts, light under the surface and what aims do not tell on
        // the table: one pair of passes serves them all.
        let other = Variant { fog: false, burst: false, under: true, lights: false, near: false, ..a };
        assert_eq!(table_key(a), table_key(other));
        assert_eq!(made_for(&[1, 2, 3], a), made_for(&[1, 2, 3], other));
        // The finish, the Look's glow and the palette do.
        for changed in [Variant { finish: 6, ..a }, Variant { glow: true, ..a }, Variant { paint: 9, ..a }] {
            assert_ne!(table_key(a), table_key(changed));
            assert_ne!(made_for(&[1, 2, 3], a), made_for(&[1, 2, 3], changed));
        }
        // And what `prepare` found: the objects, the glow, the palette.
        assert_ne!(made_for(&[1, 2, 3], a), made_for(&[1, 2, 4], a));
    }

    /// The table's two passes are run ahead of a picture with stand-ins
    /// bound where the picture, its sums and its areas go (`settle_glow`):
    /// they must read and write none of those, nor need anything else of a
    /// build than the finish, the glow and the paint.
    #[test]
    fn the_tables_passes_leave_the_picture_alone() {
        use crate::materials::Kind;
        let kinds = [Kind::Plain, Kind::Lure, Kind::Metal, Kind::Clay, Kind::Wood, Kind::Resin, Kind::Glow].into_iter().collect();
        let painted = crate::render::paint::generated(&kinds, &[]);
        for source in [shader_source(), shader_source_with(Some(&painted))] {
            let module = naga::front::wgsl::parse_str(&source).unwrap();
            let info = validate(&source).unwrap();
            for name in ["cs_glow_power", "cs_glow_blocks"] {
                let entry = module.entry_points.iter().position(|e| e.name == name).expect(name);
                let function = info.get_entry_point(entry);
                let read: Vec<(u32, u32)> = module
                    .global_variables
                    .iter()
                    .filter(|(handle, _)| !function[*handle].is_empty())
                    .filter_map(|(_, global)| global.binding.as_ref())
                    .map(|binding| (binding.group, binding.binding))
                    .collect();
                for stand_in in [(1, 0), (1, 6), (1, 7), (1, 15)] {
                    assert!(!read.contains(&stand_in), "{name} reads binding {stand_in:?}");
                }
                assert!(read.contains(&(1, 9)), "{name} makes the table");
                // Of the build's constants only these may tell on the table:
                // those the pass, or anything it calls, reads.
                let used = constants_read(&module, &module.entry_points[entry].function);
                assert!(name == "cs_glow_blocks" || used.contains(&"PT_GLOW".to_owned()), "{name} reads {used:?}");
                for constant in used {
                    assert!(
                        ["PT_FINISH", "PT_GLOW", "PT_PAINT", "FINISH"].contains(&constant.as_str()),
                        "{name} reads {constant}, which the table's passes are not made with"
                    );
                }
            }
        }
    }

    /// The names of the build's constants (`override`s) that `function` or
    /// anything it calls reads.
    fn constants_read(module: &naga::Module, function: &naga::Function) -> Vec<String> {
        fn calls(block: &naga::Block, into: &mut Vec<naga::Handle<naga::Function>>) {
            for statement in block.iter() {
                match statement {
                    naga::Statement::Call { function, .. } => into.push(*function),
                    naga::Statement::Block(inner) => calls(inner, into),
                    naga::Statement::If { accept, reject, .. } => {
                        calls(accept, into);
                        calls(reject, into);
                    }
                    naga::Statement::Switch { cases, .. } => cases.iter().for_each(|case| calls(&case.body, into)),
                    naga::Statement::Loop { body, continuing, .. } => {
                        calls(body, into);
                        calls(continuing, into);
                    }
                    _ => {}
                }
            }
        }
        let mut names = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut waiting = Vec::new();
        let mut look_at = |f: &naga::Function, waiting: &mut Vec<naga::Handle<naga::Function>>| {
            for (_, expression) in f.expressions.iter() {
                if let naga::Expression::Override(handle) = expression
                    && let Some(name) = &module.overrides[*handle].name
                    && !names.contains(name)
                {
                    names.push(name.clone());
                }
            }
            calls(&f.body, waiting);
        };
        look_at(function, &mut waiting);
        while let Some(handle) = waiting.pop() {
            if seen.insert(handle) {
                look_at(&module.functions[handle], &mut waiting);
            }
        }
        names
    }
}
