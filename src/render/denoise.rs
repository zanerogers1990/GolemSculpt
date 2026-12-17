//! The path tracer's denoiser (stage 2 of Phase 5, docs/renderer-plan.md):
//! once a path-traced picture has all its samples, what noise is left is
//! smoothed away, so a clean picture needs a few hundred samples, not
//! thousands.
//!
//! The path pass (path.wgsl) sums each pixel's light and the square of its
//! brightness over the samples, and averages what the camera's ray first
//! met there: the surface's own colour, its normal and its distance. From
//! those the filter (denoise.wgsl) knows how noisy each pixel still is and
//! which neighbours lie on the same surface, and averages each pixel only
//! with those, only as far as its noise explains the difference. It works
//! on the light divided by the surface's colour, so patterns stay sharp.
//! Five passes, each reading pixels twice as far apart, reach 62 pixels.
//!
//! Its result goes into the scene picture in place of the plain average,
//! ahead of bloom and the tone curve, as refinement's average does.

pub mod temporal;

use bytemuck::{Pod, Zeroable};

use super::{Gpu, HDR_FORMAT};

/// Passes of the filter: pixels 1, 2, 4, 8 and 16 apart.
const PASSES: usize = 5;

/// The fewest samples worth denoising: below this each pixel's own noise is
/// too poorly known to steer the filter.
pub const LEAST_SAMPLES: u32 = 4;

/// The filter's settings for one pass; `Params` in denoise.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Params {
    /// Width, height, the samples summed, how far apart the pixels read are.
    size: [u32; 4],
}

/// One picture size's working buffers.
struct Buffers {
    size: (u32, u32),
    guides: wgpu::Buffer,
    colours: wgpu::Buffer,
    ping: [wgpu::Buffer; 2],
}

pub struct Denoise {
    layout: wgpu::BindGroupLayout,
    prepare: wgpu::ComputePipeline,
    atrous: wgpu::ComputePipeline,
    finish: wgpu::ComputePipeline,
    write_layout: wgpu::BindGroupLayout,
    write: wgpu::RenderPipeline,
    /// The settings of the first pass and of each filter pass after it:
    /// buffers of their own, as every pass goes out in one submission.
    params: Vec<wgpu::Buffer>,
    buffers: Option<Buffers>,
}

/// Bytes a pixel takes in each of the filter's buffers.
const PIXEL: u64 = 16;
/// Bytes a pixel takes in the path pass's sums (path.wgsl's `pt_sums`).
pub const SUMS: u64 = 48;

impl Denoise {
    pub fn new(device: &wgpu::Device) -> Denoise {
        let storage = |binding, visibility, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let compute = wgpu::ShaderStages::COMPUTE;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("denoise"),
            entries: &[
                uniform(0, compute),
                storage(1, compute, true),
                storage(2, compute, false),
                storage(3, compute, false),
                storage(4, compute, true),
                storage(5, compute, false),
                storage(6, compute, true),
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("denoise"),
            source: wgpu::ShaderSource::Wgsl(include_str!("denoise.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("denoise"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let (prepare, atrous, finish) = (pipeline("cs_prepare"), pipeline("cs_atrous"), pipeline("cs_finish"));

        let fragment = wgpu::ShaderStages::FRAGMENT;
        let write_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("denoise write"),
            entries: &[storage(0, fragment, true), uniform(1, fragment)],
        });
        let write_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("denoise write"),
            source: wgpu::ShaderSource::Wgsl(WRITE.into()),
        });
        let write = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("denoise write"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("denoise write"),
                bind_group_layouts: &[Some(&write_layout)],
                immediate_size: 0,
            })),
            vertex: wgpu::VertexState {
                module: &write_module,
                entry_point: Some("vs_write"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &write_module,
                entry_point: Some("fs_write"),
                // The colour only: how much of each pixel is the model (alpha)
                // stays as the samples made it.
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let params = (0..=PASSES)
            .map(|_| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("denoise params"),
                    size: std::mem::size_of::<Params>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .collect();
        Denoise { layout, prepare, atrous, finish, write_layout, write, params, buffers: None }
    }

    /// Whether a picture of `size` fits the card's buffers.
    pub fn fits(device: &wgpu::Device, size: (u32, u32)) -> bool {
        let bytes = size.0 as u64 * size.1 as u64 * SUMS;
        bytes <= device.limits().max_storage_buffer_binding_size as u64
    }

    /// Denoises the picture whose sums (path.wgsl's `pt_sums`, `samples` of
    /// them, or as many as `areas` says an area stopped at) are in `sums`,
    /// into `target`'s colour.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        sums: &wgpu::Buffer,
        areas: &wgpu::Buffer,
        size: (u32, u32),
        samples: u32,
        target: &wgpu::TextureView,
        preview: bool,
    ) {
        self.filter(gpu, encoder, sums, areas, size, samples, preview);
        self.write_out(&gpu.device, encoder, target);
    }

    /// `run` without its last step: the denoised light is left in the
    /// filter's own buffer (`finished`) and no picture is written. For Stop
    /// When Clean's looks at the picture as the denoiser has it
    /// (path/settle.rs).
    #[allow(clippy::too_many_arguments)]
    pub fn filter(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        sums: &wgpu::Buffer,
        areas: &wgpu::Buffer,
        size: (u32, u32),
        samples: u32,
        preview: bool,
    ) {
        // Use the three narrowest scales during live refinement. Keep
        // parity so finish reads the same ping buffer on both paths.
        let passes = if preview { PASSES - 2 } else { PASSES };
        let device = &gpu.device;
        self.ensure(device, size);
        let buffers = self.buffers.as_ref().unwrap();
        for (k, params) in self.params.iter().take(passes + 1).enumerate() {
            // The first pass reads its neighbours, the filter's pixels 1, 2, 4 ... apart.
            let apart = if k == 0 { 0 } else { 1 << (k - 1) };
            let p = Params { size: [size.0, size.1, samples, apart] };
            gpu.queue.write_buffer(params, 0, bytemuck::bytes_of(&p));
        }
        let group = |params: &wgpu::Buffer, src: &wgpu::Buffer, dst: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("denoise"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: sums.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: buffers.guides.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: buffers.colours.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: src.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: dst.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: areas.as_entire_binding() },
                ],
            })
        };
        let groups = (size.0.div_ceil(8), size.1.div_ceil(8));
        {
            let mut pass =
                encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("denoise"), timestamp_writes: None });
            pass.set_pipeline(&self.prepare);
            pass.set_bind_group(0, &group(&self.params[0], &buffers.ping[1], &buffers.ping[0]), &[]);
            pass.dispatch_workgroups(groups.0, groups.1, 1);
            pass.set_pipeline(&self.atrous);
            for k in 0..passes {
                let (src, dst) = (&buffers.ping[k % 2], &buffers.ping[(k + 1) % 2]);
                pass.set_bind_group(0, &group(&self.params[k + 1], src, dst), &[]);
                pass.dispatch_workgroups(groups.0, groups.1, 1);
            }
            pass.set_pipeline(&self.finish);
            let (src, dst) = (&buffers.ping[PASSES % 2], &buffers.ping[(PASSES + 1) % 2]);
            pass.set_bind_group(0, &group(&self.params[0], src, dst), &[]);
            pass.dispatch_workgroups(groups.0, groups.1, 1);
        }
    }

    /// The denoised light `filter` left: sixteen bytes a pixel, row by row.
    pub fn finished(&self) -> Option<&wgpu::Buffer> {
        self.buffers.as_ref().map(|b| &b.ping[(PASSES + 1) % 2])
    }

    /// Puts `light` (three floats a pixel, a picture of `size`), denoised
    /// elsewhere (oidn.rs), into `target`'s colour, as `run` does its own.
    pub fn show(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        light: &[f32],
        size: (u32, u32),
        target: &wgpu::TextureView,
    ) {
        let device = &gpu.device;
        self.ensure(device, size);
        let p = Params { size: [size.0, size.1, 1, 0] };
        gpu.queue.write_buffer(&self.params[0], 0, bytemuck::bytes_of(&p));
        let pixels: Vec<[f32; 4]> = light.chunks_exact(3).map(|c| [c[0], c[1], c[2], 0.0]).collect();
        let buffers = self.buffers.as_ref().unwrap();
        gpu.queue.write_buffer(&buffers.ping[(PASSES + 1) % 2], 0, bytemuck::cast_slice(&pixels));
        self.write_out(device, encoder, target);
    }

    /// The working buffers for a picture of `size`.
    fn ensure(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self.buffers.as_ref().is_some_and(|b| b.size == size) {
            return;
        }
        let bytes = size.0 as u64 * size.1 as u64 * PIXEL;
        let buffer = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.max(PIXEL),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        self.buffers = Some(Buffers {
            size,
            guides: buffer("denoise guides"),
            colours: buffer("denoise colours"),
            ping: [buffer("denoise a"), buffer("denoise b")],
        });
    }

    /// The finished light (the last ping buffer) into `target`'s colour,
    /// its alpha (what is model, with no backdrop) left as it is.
    fn write_out(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let buffers = self.buffers.as_ref().unwrap();
        let write = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("denoise write"),
            layout: &self.write_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: buffers.ping[(PASSES + 1) % 2].as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: self.params[0].as_entire_binding() },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("denoise write"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.write);
        pass.set_bind_group(0, &write, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Lets go of the working buffers once a render is done.
    pub fn release(&mut self) {
        self.buffers = None;
    }
}

/// What the filter ended with, into the picture.
const WRITE: &str = r#"
struct Params {
    size: vec4<u32>,
};

@group(0) @binding(0) var<storage, read> finished: array<vec4<f32>>;
@group(0) @binding(1) var<uniform> dn: Params;

@vertex
fn vs_write(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4<f32>(p, 0.0, 1.0);
}

@fragment
fn fs_write(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(finished[u32(pos.y) * dn.size.x + u32(pos.x)].rgb, 1.0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn valid(source: &str) {
        let module = naga::front::wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    }

    #[test]
    fn the_denoise_shaders_are_valid() {
        valid(include_str!("denoise.wgsl"));
        valid(WRITE);
        valid(include_str!("denoise/temporal.wgsl"));
        assert_eq!(std::mem::size_of::<Params>(), 16);
    }
}
