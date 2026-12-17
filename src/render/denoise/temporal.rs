//! History lives for one recording only. Both denoisers leave their linear
//! colour in the same buffer, with the built-in filter's geometry guides.
use super::{Denoise, Gpu, PIXEL};
use crate::camera::View;

pub struct Temporal {
    pipeline: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    color: wgpu::Buffer,
    guides: wgpu::Buffer,
    size: (u32, u32),
    previous: Option<(View, u64)>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Motion {
    inverse: [[f32; 4]; 4],
    previous: [[f32; 4]; 4],
    old_inverse: [[f32; 4]; 4],
    frame: [f32; 4],
}

impl Temporal {
    pub fn new(gpu: &Gpu, size: (u32, u32)) -> Option<Self> {
        let device = &gpu.device;
        if !Denoise::fits(device, size) {
            return None;
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("turntable reprojection"),
            source: wgpu::ShaderSource::Wgsl(include_str!("temporal.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("turntable reprojection"),
            layout: None,
            module: &module,
            entry_point: Some("stabilize"),
            compilation_options: Default::default(),
            cache: None,
        });
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let bytes = u64::from(size.0) * u64::from(size.1) * PIXEL;
        Some(Self {
            pipeline,
            params: buffer("motion", std::mem::size_of::<Motion>() as u64, wgpu::BufferUsages::UNIFORM),
            color: buffer("previous light", bytes, wgpu::BufferUsages::STORAGE),
            guides: buffer("previous surface", bytes, wgpu::BufferUsages::STORAGE),
            previous: None,
            size,
        })
    }

    pub fn reset(&mut self) {
        self.previous = None;
    }
}

impl Denoise {
    pub(crate) fn stabilize(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        history: &mut Temporal,
        view: View,
        uploads: u64,
    ) -> bool {
        let Some(buffers) = self.buffers.as_ref().filter(|b| b.size == history.size) else {
            history.reset();
            return false;
        };
        let old = history.previous.replace((view, uploads));
        let color = self.finished().unwrap();
        let bytes = history.color.size();
        let reuse = old.filter(|(old, stamp)| {
            *stamp == uploads
                && old.forward.dot(view.forward) > 0.96
                && old.ortho_half_height.is_some() == view.ortho_half_height.is_some()
        });
        if let Some((prev, _)) = reuse {
            let motion = Motion {
                inverse: view.view_proj.as_dmat4().inverse().as_mat4().to_cols_array_2d(),
                previous: prev.view_proj.to_cols_array_2d(),
                old_inverse: prev.view_proj.as_dmat4().inverse().as_mat4().to_cols_array_2d(),
                frame: [
                    view.size.x,
                    view.size.y,
                    u32::from(view.ortho_half_height.is_some()) as f32,
                    view.world_per_pixel(1.0),
                ],
            };
            gpu.queue.write_buffer(&history.params, 0, bytemuck::bytes_of(&motion));
            let scratch = &buffers.ping[super::PASSES % 2];
            fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
                wgpu::BindGroupEntry {
                    binding,
                    resource: buffer.as_entire_binding(),
                }
            }
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("turntable reprojection"),
                layout: &history.pipeline.get_bind_group_layout(0),
                entries: &[
                    entry(0, &history.params),
                    entry(1, color),
                    entry(2, &buffers.guides),
                    entry(3, &history.color),
                    entry(4, &history.guides),
                    entry(5, scratch),
                    entry(6, &buffers.colours),
                ],
            });
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&history.pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(history.size.0.div_ceil(8), history.size.1.div_ceil(8), 1);
            }
            encoder.copy_buffer_to_buffer(scratch, 0, color, 0, Some(bytes));
            self.write_out(&gpu.device, encoder, target);
        }
        encoder.copy_buffer_to_buffer(color, 0, &history.color, 0, Some(bytes));
        encoder.copy_buffer_to_buffer(&buffers.guides, 0, &history.guides, 0, Some(bytes));
        reuse.is_some()
    }
}
