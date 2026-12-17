//! Stop When Clean judged by the picture the denoiser gives.
//!
//! An area of a picture bound for a denoiser is found clean by its grain:
//! clean once all of its pixels are surer of their brightness
//! than a fixed allowance (`NOISE`). That allowance is one number for every
//! scene, so it is set for the hard parts: detail the denoiser must not
//! smear. Measured against long references (docs/renderer-plan.md, Phase 5
//! stage 2q) it is about right nearly everywhere, and for the built-in
//! denoiser everywhere: fewer samples there cost as much in the finished
//! picture as they save. One kind of area it serves badly: a plain one
//! (open fog before the backdrop or a bare floor: nothing but smooth light)
//! bound for Intel's denoiser, which makes the same picture of it from a
//! third of the samples.
//!
//! For a picture bound for Intel's denoiser, while enough plain areas
//! remain to benefit from it, each look at the noise also
//! denoises the picture as it stands (the built-in filter's passes without
//! their last step, a few thousandths of a second, standing in for Intel's,
//! which would take longer at every look than it could save) and compares
//! it with the denoised picture of the look before. Between two looks the
//! samples grow by a quarter, and how far the denoised picture moved in
//! that time says how far it still is from where it settles: were its
//! remaining error plain chance, a move of `m` between `n0` and `n` samples
//! means each sample is unsure by `m * m / (1 / n0 - 1 / n)`, and the
//! picture of `n` by the square root of that over `n`. That is measured as
//! `NOISE` measures grain (against the square root of the brightness, so
//! the dark counts as the light does), over each quarter of
//! the area (`part` pixels a side) with the worst of them standing for the
//! area, and evened out over the looks. An area is clean when
//!
//! - its grain is within the allowance, or
//! - it is plain (what the camera's rays first met there is one flat face
//!   of one colour, or nothing: so there is no detail but the light's own),
//!   its denoised picture has been compared `looks` times and is by that
//!   measure within `calm` of where it settles, and none of its pixels
//!   are grainier than `ceiling`: past that a denoiser
//!   has too little to go on, and a picture that holds still may only be
//!   smeared the same way twice.
//!
//! A plain face may still show detail in its light (a floor's reflection):
//! that is what the comparing is for, and why being plain is not enough.

use super::*;

/// Bytes a pixel takes in the denoiser's buffers, and an area in what is
/// kept of it between looks.
const LIGHT: u64 = 16;
const KEPT: u64 = 16;

/// What a look at a picture bound for the denoiser judges by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Judge {
    /// How unsure a pixel's brightness may be for its area to be clean by
    /// its grain alone, and the share of an area's pixels that may be
    /// unsurer (`NOISE`'s two).
    pub limit: f32,
    pub share: f32,
    /// How unsure a pixel may be at most for the denoised picture to be
    /// trusted there.
    pub ceiling: f32,
    /// How far the denoised picture may still be from where it settles for
    /// a plain area to be clean by it.
    pub calm: f32,
    /// The side in pixels of the parts an area is looked at in (the worst
    /// stands for the area), and how many looks at the denoised picture's
    /// move it takes before that is trusted.
    pub part: u32,
    pub looks: u32,
    /// How far what the camera's ray first met may range over an area for
    /// the denoised picture to be trusted there: the parts of its normal
    /// (with how much of each pixel is model), and of its colour.
    pub turn: f32,
    pub tint: f32,
}

/// The settings of a look; `JudgeParams` in `JUDGE`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct JudgeParams {
    /// Width, height, the samples now, the samples at the look before (0:
    /// this is the first).
    size: [u32; 4],
    /// `Judge`'s four: limit, share, ceiling, calm.
    limits: [f32; 4],
    /// x an area's side in pixels, y the side of the parts it is looked at
    /// in, z how many looks at the denoised picture's move it takes.
    area: [u32; 4],
    /// `Judge`'s turn and tint.
    plain: [f32; 4],
}

/// What is kept for one picture between looks.
struct Held {
    size: (u32, u32),
    /// Once few plain areas remain, spend the time tracing them to the
    /// stricter grain limit instead of filtering the whole picture again.
    grain_only: bool,
    /// The denoised picture of the look before, and how many samples it had.
    before: wgpu::Buffer,
    samples: u32,
    /// For each area: how unsure one sample of the denoised picture is
    /// (evened out over the looks), how many looks went into that, and how
    /// far the picture was from settled at the last.
    kept: wgpu::Buffer,
}

/// The pass that judges, made once.
pub(super) struct Settle {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    counts: wgpu::Buffer,
    read: wgpu::Buffer,
    held: Option<Held>,
}

impl Settle {
    fn new(device: &wgpu::Device) -> Settle {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let storage = |read_only| wgpu::BufferBindingType::Storage { read_only };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("path judge"),
            entries: &[
                entry(0, storage(true)),
                entry(1, storage(false)),
                entry(2, wgpu::BufferBindingType::Uniform),
                entry(3, storage(false)),
                entry(4, storage(true)),
                entry(5, storage(true)),
                entry(6, storage(false)),
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("path judge"),
            source: wgpu::ShaderSource::Wgsl(JUDGE.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("path judge"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("path judge"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            })),
            module: &module,
            entry_point: Some("cs_judge"),
            compilation_options: Default::default(),
            cache: None,
        });
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        Settle {
            layout,
            pipeline,
            params: buffer(
                "path judge params",
                std::mem::size_of::<JudgeParams>() as u64,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            ),
            counts: buffer(
                "path judge counts",
                COUNTS,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            ),
            read: buffer("path judge read", COUNTS, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
            held: None,
        }
    }

    /// One look, added to `encoder`: the picture of `size` after `samples`
    /// samples (`sums`, `areas`) judged with `now`, its denoised light, a
    /// pixel to each sixteen bytes; and `now` kept for the next look.
    #[allow(clippy::too_many_arguments)]
    fn look(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        sums: &wgpu::Buffer,
        areas: &wgpu::Buffer,
        now: &wgpu::Buffer,
        size: (u32, u32),
        samples: u32,
        judge: Judge,
    ) {
        let (across, down) = areas_in(size);
        let pixels = size.0 as u64 * size.1 as u64;
        if self.held.as_ref().is_none_or(|h| h.size != size) {
            let buffer = |label, size| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                })
            };
            self.held = Some(Held {
                size,
                grain_only: false,
                before: buffer("path judge before", (pixels * LIGHT).max(LIGHT)),
                samples: 0,
                kept: buffer("path judge kept", across as u64 * down as u64 * KEPT),
            });
        }
        let held = self.held.as_mut().unwrap();
        // A look at no more samples than the one before: the picture
        // started again, and so does this.
        let before = if held.samples < samples { held.samples } else { 0 };
        held.samples = samples;
        let params = JudgeParams {
            size: [size.0, size.1, samples, before],
            limits: [judge.limit, judge.share, judge.ceiling, judge.calm],
            area: [AREA, judge.part, judge.looks, 0],
            plain: [judge.turn, judge.tint, 0.0, 0.0],
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("path judge"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: sums.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: self.counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: areas.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: now.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: held.before.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: held.kept.as_entire_binding() },
            ],
        });
        encoder.clear_buffer(&self.counts, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(across.div_ceil(8), down.div_ceil(8), 1);
        }
        encoder.copy_buffer_to_buffer(now, 0, &held.before, 0, Some(pixels * LIGHT));
        encoder.copy_buffer_to_buffer(&self.counts, 0, &self.read, 0, Some(COUNTS));
    }

    /// What the look counted, once its work has gone to the card: the noisy
    /// pixels of the areas left open, how many those are, and how many
    /// areas it closed that their grain alone would have kept open. Waits
    /// for the card.
    fn counted(&self, device: &wgpu::Device) -> Option<[u32; 4]> {
        let slice = self.read.slice(..);
        let (send, mapped) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = send.send(r);
        });
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).ok()?;
        mapped.recv().ok()?.ok()?;
        let counts: [u32; 4] = bytemuck::pod_read_unaligned(&slice.get_mapped_range().ok()?);
        self.read.unmap();
        Some(counts)
    }

    /// Lets go of what was kept for a picture, once its render is done.
    pub(super) fn release(&mut self) {
        self.held = None;
    }
}

impl Path {
    /// `noise` for a picture bound for Intel's denoiser: looks at a picture
    /// of `size` after `samples` samples area by area, and has each area
    /// take no more that is clean by its grain (`noise`'s rule,
    /// `judge.limit`) or is plain and its denoised picture settled (this
    /// file's top). Gives back what
    /// is left, and how many areas this look found clean by the denoised
    /// picture alone. The first look of a picture only keeps the denoised
    /// picture for the next. `None` if the picture is not summed, or the
    /// card refused the look (the grain alone is then to judge by). Waits
    /// for the card.
    pub fn settled(&mut self, gpu: &Gpu, size: (u32, u32), samples: u32, judge: Judge) -> Option<(NoiseLeft, u32)> {
        let (sums, at) = self.sums.as_ref()?;
        let (areas, of) = self.areas.as_ref()?;
        if *at != size || *of != size || samples < 2 || !Self::can_denoise(&gpu.device, size) {
            return None;
        }
        if let Some(held) = self.settle.as_ref().and_then(|s| s.held.as_ref())
            && held.size == size
            && held.grain_only
            && samples > held.samples
        {
            return self.noise(gpu, size, samples, judge.limit, judge.share).map(|left| (left, 0));
        }
        let device = &gpu.device;
        self.active_tiles = None;
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("path judge") });
        // The picture as the denoiser has it now.
        self.denoise.filter(gpu, &mut encoder, sums, areas, size, samples, false);
        let now = self.denoise.finished()?;
        let settle = self.settle.get_or_insert_with(|| Settle::new(device));
        settle.look(device, &gpu.queue, &mut encoder, sums, areas, now, size, samples, judge);
        gpu.queue.submit([encoder.finish()]);
        // Refused, nothing was counted: not to be read as nothing left open.
        if let Some(e) = pollster::block_on(scope.pop()) {
            log::warn!("the look at the denoised picture was refused: {e}");
            return None;
        }
        let counts = settle.counted(device)?;
        let (across, down) = areas_in(size);
        // Only a plain area can finish sooner by comparing filtered
        // pictures. Below 0.5% coverage even a small saving on each of them
        // cannot usually pay for repeated full-frame filtering.
        if let Some(h) = &mut settle.held {
            h.grain_only = u64::from(counts[3]) * 200 < u64::from(across) * u64::from(down);
        }
        let pixels = (size.0 as f32 * size.1 as f32).max(1.0);
        self.active_tiles = Some(counts[1]);
        Some((NoiseLeft { noisy: counts[0] as f32 / pixels, open: counts[1], areas: across * down }, counts[2]))
    }
}

/// `NOISE` with the denoised picture beside it (this file's top): one area
/// to each worker, as there. Counted over the areas still open: their noisy
/// pixels, how many stay open, and how many this look closed that their
/// grain alone would have kept open. The last counter is the number of
/// still-open plain areas, the only candidates for that shortcut.
const JUDGE: &str = r#"
struct JudgeParams {
    // x, y the picture's size; z the samples now; w the samples at the look
    // before (0: there was none).
    size: vec4<u32>,
    // x how unsure a pixel may be for its area to be clean by its grain; y
    // the share of an area's pixels that may be unsurer; z how unsure a
    // pixel may be at most where the denoised picture is trusted; w how far
    // the denoised picture may be from where it settles.
    limits: vec4<f32>,
    // x an area's side in pixels; y the side of the parts it is looked at
    // in (the worst stands for it); z how many looks at the denoised
    // picture's move it takes before that is trusted.
    area: vec4<u32>,
    // How far what the camera's ray first met may range over an area where
    // the denoised picture is trusted: x the parts of its normal (and how
    // much of each pixel is model), y those of its colour.
    plain: vec4<f32>,
};

@group(0) @binding(0) var<storage, read> sums: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> counts: array<atomic<u32>, 4>;
@group(0) @binding(2) var<uniform> p: JudgeParams;
@group(0) @binding(3) var<storage, read_write> areas: array<u32>;
// The denoised picture now and at the look before.
@group(0) @binding(4) var<storage, read> now: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read> before: array<vec4<f32>>;
// For each area: x how unsure one sample of the denoised picture is, y how
// many looks went into that, z how far the picture is from settled.
@group(0) @binding(6) var<storage, read_write> kept: array<vec4<f32>>;

const LUMA: vec3<f32> = vec3<f32>(0.2126729, 0.7151522, 0.0721750);

@compute @workgroup_size(8, 8)
fn cs_judge(@builtin(global_invocation_id) id: vec3<u32>) {
    let side = p.area.x;
    let across = (p.size.x + side - 1u) / side;
    let down = (p.size.y + side - 1u) / side;
    if (id.x >= across || id.y >= down) {
        return;
    }
    let a = id.y * across + id.x;
    if (p.size.w == 0u) {
        kept[a] = vec4<f32>(0.0);
    }
    if (areas[a] > 0u) {
        return;
    }
    let first = id.xy * side;
    let last = min(first + vec2<u32>(side), p.size.xy);
    let n = f32(p.size.z);
    let PART = max(p.area.y, 1u);
    var noisy = 0u;
    var wild = 0u;
    var worst = 0.0;
    // The least and the most of what the camera's ray first met, over the
    // area: its colour and its normal (nothing met gives noughts).
    var least = vec4<f32>(1e9);
    var most = vec4<f32>(-1e9);
    var least_colour = vec3<f32>(1e9);
    var most_colour = vec3<f32>(-1e9);
    for (var py = first.y; py < last.y; py += PART) {
        for (var px = first.x; px < last.x; px += PART) {
            var moved = 0.0;
            var count = 0.0;
            for (var y = py; y < min(py + PART, last.y); y++) {
                for (var x = px; x < min(px + PART, last.x); x++) {
                    let i = y * p.size.x + x;
                    let light = sums[i * 3u];
                    let mean = dot(light.xyz, LUMA) / n;
                    let spread = max(light.w / n - mean * mean, 0.0);
                    let unsure = sqrt(spread / n) / sqrt(max(mean, 0.0) + 1e-3);
                    let guide = sums[i * 3u + 2u];
                    // Match the grain-only coverage guard in path.rs.
                    let partial = p.size.z < 128u && guide.w > 0.0 && guide.w < n
                        && dot(guide.xyz, guide.xyz) < 0.99 * n * n
                        // The fading floor and backdrop both have white albedo
                        // and no horizontal normal component. Skip that transition.
                        && (any(guide.xz != vec2<f32>(0.0)) || any(sums[i * 3u + 1u].xyz != vec3<f32>(n)));
                    if (unsure > p.limits.x || partial) {
                        noisy++;
                    }
                    if (unsure > p.limits.z || partial) {
                        wild++;
                    }
                    let met = guide / n;
                    least = min(least, met);
                    most = max(most, met);
                    let colour = sums[i * 3u + 1u].rgb / n;
                    least_colour = min(least_colour, colour);
                    most_colour = max(most_colour, colour);
                    let d = now[i].rgb - before[i].rgb;
                    moved += dot(d * d, LUMA) / (max(dot(now[i].rgb, LUMA), 0.0) + 1e-3);
                    count += 1.0;
                }
            }
            worst = max(worst, moved / max(count, 1.0));
        }
    }
    var k = kept[a];
    if (p.size.w > 0u) {
        // How unsure one sample of the denoised picture is, were the move
        // between the two looks plain chance; evened out with the looks
        // before, so one quiet stretch does not pass for a settled picture.
        let one = worst / (1.0 / f32(p.size.w) - 1.0 / n);
        k.x = select(0.5 * (k.x + one), one, k.y < 0.5);
        k.y += 1.0;
        k.z = sqrt(k.x / n);
        kept[a] = k;
    }
    let pixels = (last.x - first.x) * (last.y - first.y);
    let few = p.limits.y * f32(pixels);
    let by_grain = f32(noisy) <= few;
    // Plain: one flat face or none at all across the area, of one colour,
    // so the light is all there is for the denoiser to rebuild.
    let turn = most - least;
    let tint = most_colour - least_colour;
    let plain = max(max(turn.x, turn.y), max(turn.z, turn.w)) <= p.plain.x
        && max(tint.x, max(tint.y, tint.z)) <= p.plain.y;
    let by_picture = plain && k.y >= f32(p.area.z) && f32(wild) <= few && k.z <= p.limits.w;
    if (by_grain || by_picture) {
        areas[a] = p.size.z;
        if (!by_grain) {
            atomicAdd(&counts[2], 1u);
        }
        return;
    }
    if (plain) {
        atomicAdd(&counts[3], 1u);
    }
    atomicAdd(&counts[0], noisy);
    // Append to the second half of the area buffer using the existing
    // open counter. Each live tile owns exactly one slot.
    let slot = atomicAdd(&counts[1], 1u);
    areas[across * down + slot] = a;
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_judging_pass_is_valid() {
        if let Err(why) = validate(JUDGE) {
            panic!("{why}");
        }
    }

    /// The pass reads the samples' sums and the areas as `NOISE` and the
    /// denoiser lay them out, and measures grain as `NOISE` does, to the
    /// letter.
    #[test]
    fn the_judging_pass_reads_what_the_others_write() {
        assert!(JUDGE.contains("sums[i * 3u]"));
        assert_eq!(super::super::super::denoise::SUMS, 48);
        assert_eq!(AREA, 8);
        assert_eq!(std::mem::size_of::<JudgeParams>(), 64);
        for line in [
            "let mean = dot(light.xyz, LUMA) / n;",
            "let spread = max(light.w / n - mean * mean, 0.0);",
            "let unsure = sqrt(spread / n) / sqrt(max(mean, 0.0) + 1e-3);",
        ] {
            assert!(JUDGE.contains(line), "{line}");
        }
        assert!(NOISE.contains("let spread = max(light.w / n - mean * mean, 0.0);"));
        assert!(NOISE.contains("let unsure = sqrt(spread / n) / sqrt(max(mean, 0.0) + 1e-3);"));
    }

    /// The rule itself, on the card: six areas over three looks. One with
    /// no grain is clean at the first look. One grainy, whose denoised
    /// picture holds still, is clean at the third and not before. One
    /// grainy whose denoised picture keeps moving stays open, and so does
    /// one whose denoised picture holds still but a single pixel is past the
    /// ceiling; and so do two like the second that are not plain, one a
    /// face that turns and one of two colours. Needs a card, so it is run
    /// by name:
    /// `cargo test --release settle::tests -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn an_area_is_clean_once_its_denoised_picture_holds_still() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })) else {
            println!("no graphics card");
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).expect("device");
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut settle = Settle::new(&device);
        let size = (3 * AREA, 2 * AREA);
        let judge = Judge { limit: 0.07, share: 0.0, ceiling: 0.25, calm: 0.01, part: 4, looks: 2, turn: 0.1, tint: 0.1 };
        let buffer = |bytes: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let pixels = (size.0 * size.1) as u64;
        let (sums, areas, now) = (buffer(pixels * 48), buffer(12 * 4), buffer(pixels * 16));
        queue.write_buffer(&areas, 0, bytemuck::cast_slice(&[0u32; 6]));
        // Which of the six areas a pixel is in, and how unsure each area's
        // pixels are of a brightness of one half.
        let side = u64::from(AREA);
        let width = u64::from(size.0);
        let area_of = |i: u64| (i / width / side * 3 + i % width / side) as usize;
        let unsure = [0.0f32, 0.1, 0.1, 0.5, 0.1, 0.1];
        let mut closed = Vec::new();
        for (look, samples) in [64u32, 80, 100].into_iter().enumerate() {
            let n = samples as f32;
            let mut summed = Vec::with_capacity(pixels as usize * 12);
            let mut light = Vec::with_capacity(pixels as usize * 4);
            for i in 0..pixels {
                let a = area_of(i);
                // One sample's spread for the average of `n` to be that unsure.
                // Only the first pixel of the fourth tile is unsettled.
                // Its neighbour above must still close on the first look.
                let noise = if a == 3 && i != width * side { 0.0 } else { unsure[a] };
                let spread = (noise * noise) * (0.5 + 1e-3) * n;
                summed.extend([0.5 * n, 0.5 * n, 0.5 * n, n * (spread + 0.25)]);
                // What the rays met: one colour and one flat face, but the
                // sixth area's colour and the fifth's face change from
                // pixel to pixel.
                let other = (i % 2) as f32;
                let (colour, turn) = (if a == 5 { other } else { 1.0 }, if a == 4 { other } else { 0.0 });
                summed.extend([colour * n, n, n, n]);
                summed.extend([turn * n, n, 0.0, n]);
                // The third area's denoised picture goes up and down by a tenth.
                let shown = if a == 2 && look == 1 { 0.55 } else { 0.5 };
                light.extend([shown, shown, shown, 0.0f32]);
            }
            queue.write_buffer(&sums, 0, bytemuck::cast_slice(&summed));
            queue.write_buffer(&now, 0, bytemuck::cast_slice(&light));
            let mut encoder = device.create_command_encoder(&Default::default());
            settle.look(&device, &queue, &mut encoder, &sums, &areas, &now, size, samples, judge);
            queue.submit([encoder.finish()]);
            let counts = settle.counted(&device).expect("the look's counts");
            let staging = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 48,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_buffer_to_buffer(&areas, 0, &staging, 0, Some(48));
            queue.submit([encoder.finish()]);
            staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("the card");
            let [marks, mut list]: [[u32; 6]; 2] =
                bytemuck::pod_read_unaligned(&staging.slice(..).get_mapped_range().expect("mapped"));
            // Atomic append order is unspecified. Every open tile must
            // appear once and closed tiles must never be dispatched.
            let live = &mut list[..counts[1] as usize];
            live.sort_unstable();
            let expected: Vec<u32> = (0..6).filter(|&i| marks[i as usize] == 0).collect();
            assert_eq!(live, expected.as_slice());
            println!("look {look} at {samples} samples: areas {marks:?}, counted {counts:?}");
            assert_eq!(counts[3], if look == 2 { 2 } else { 3 });
            closed.push((marks, counts[1], counts[2]));
        }
        if let Some(e) = pollster::block_on(scope.pop()) {
            panic!("the judging pass was refused: {e}");
        }
        // (the areas' marks, how many stay open, how many the picture closed)
        assert_eq!(closed[0], ([64, 0, 0, 0, 0, 0], 5, 0));
        assert_eq!(closed[1], ([64, 0, 0, 0, 0, 0], 5, 0));
        assert_eq!(closed[2], ([64, 100, 0, 0, 0, 0], 4, 1));
    }
}
