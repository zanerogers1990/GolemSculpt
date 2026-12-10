//! Path Traced renders (Phase 5 of docs/renderer-plan.md): Render Picture's
//! light traced the way Cycles traces it, on a graphics card with ray
//! queries (ray.rs says which cards). Nothing here runs while sculpting.
//!
//! **What is traced.** For each sample, a compute pass (path.wgsl) sends a
//! ray from the camera through every pixel. At each surface it meets, it
//! adds the light that reaches that point straight from each light, then
//! bounces on in a direction the surface scatters light into, up to
//! `MOST_BOUNCES` times. Its picture goes where the raster pass's sample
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

/// The most times a path bounces before it ends; most end sooner (they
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

/// The pass's shader: the surface shader's inputs and finishes, then
/// path.wgsl, with the ray query extensions enabled ahead of them all.
pub fn shader_source() -> String {
    let mut out = String::from("enable wgpu_ray_query;\nenable wgpu_ray_query_vertex_return;\n");
    out.push_str(include_str!("shader.wgsl"));
    out.push_str(include_str!("sculpt_pbr.wgsl"));
    out.push_str(include_str!("path.wgsl"));
    out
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
    /// samples are summed for the denoiser.
    pub more: [f32; 4],
}

/// The pass's settings for a sample: `view_proj` the view as the sample
/// draws it (moved a fraction of a pixel), `sample` its number,
/// `transparent` no backdrop, `denoise` the samples summed for the denoiser.
pub fn params(view_proj: &[[f32; 4]; 4], sample: u32, transparent: bool, denoise: bool) -> PathParams {
    // Inverted in double precision: with the near plane close the matrix is
    // far from even, and in single precision the rays it gives wander.
    let unproject = glam::Mat4::from_cols_array_2d(view_proj).as_dmat4().inverse().as_mat4();
    PathParams {
        unproject: unproject.to_cols_array_2d(),
        params: [sample as f32, MOST_BOUNCES as f32, if transparent { 1.0 } else { 0.0 }, REACH],
        more: [CLAMP_INDIRECT, if denoise { 1.0 } else { 0.0 }, 0.0, 0.0],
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

const SHARED: [(u32, Shared); 7] = [
    (0, Shared::Uniform),
    (4, Shared::Uniform),
    (5, Shared::Texture(wgpu::TextureViewDimension::Cube)),
    (6, Shared::Sampler),
    (11, Shared::Texture(wgpu::TextureViewDimension::D2)),
    (12, Shared::Sampler),
    (13, Shared::Texture(wgpu::TextureViewDimension::D2)),
];

pub struct Inputs<'a> {
    pub globals: &'a wgpu::Buffer,
    pub look: &'a wgpu::Buffer,
    pub env: &'a wgpu::TextureView,
    pub env_sampler: &'a wgpu::Sampler,
    pub hdri: &'a wgpu::TextureView,
    pub hdri_sampler: &'a wgpu::Sampler,
    pub dfg: &'a wgpu::TextureView,
}

/// Every traced mesh's normals, curvature and faces one after another, and
/// where each object's mesh starts among them; what they were made from.
struct Pool {
    normals: wgpu::Buffer,
    curv: wgpu::Buffer,
    corners: wgpu::Buffer,
    objects: wgpu::Buffer,
    /// Room, in vertices, corners and objects.
    room: (u64, u64, u64),
    /// The renderer's upload count and the meshes of the items, in order.
    made_from: Option<(u64, Vec<u64>)>,
}

/// One object's place in the pool; `ObjectRef` in path.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct ObjectRef {
    vertex_base: u32,
    index_base: u32,
    pad: [u32; 2],
}

/// Which build of the pass a picture needs: its finish and whether the glow
/// is on are fixed in each (`PT_FINISH`, `PT_GLOW` in path.wgsl), so the
/// card's compiler leaves out the code of every other finish. A pass with
/// less to hold runs more pixels side by side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variant {
    pub finish: u32,
    pub glow: bool,
}

impl Variant {
    pub fn of(look: &crate::look::LookUniform) -> Variant {
        Variant { finish: look.matcap_params[2].round().max(0.0) as u32, glow: look.glow.v[2][0] > 0.5 }
    }
}

/// The path tracing pass.
pub struct Path {
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    /// The builds made so far, and those the card refused.
    pipelines: Vec<(Variant, wgpu::ComputePipeline)>,
    refused: Vec<Variant>,
    inputs: wgpu::BindGroupLayout,
    own: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    pool: Option<Pool>,
    /// Where the pass writes, at the picture's size.
    out: Option<(wgpu::TextureView, (u32, u32))>,
    /// Copies what the pass wrote into the picture's own target.
    copy: wgpu::RenderPipeline,
    copy_layout: wgpu::BindGroupLayout,
    /// The samples summed for the denoiser (`pt_sums` in path.wgsl), at the
    /// picture's size, and the denoiser.
    sums: Option<(wgpu::Buffer, (u32, u32))>,
    denoise: super::denoise::Denoise,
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
        let copy_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("path copy"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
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
        Some(Path {
            module,
            layout,
            pipelines: Vec::new(),
            refused: Vec::new(),
            inputs,
            own,
            params,
            pool: None,
            out: None,
            copy,
            copy_layout,
            sums: None,
            denoise: super::denoise::Denoise::new(device),
        })
    }

    /// Makes the build of the pass `variant` needs, unless it is made
    /// already: gives back whether the card took it (a picture it refuses
    /// is left to the hybrid pass). The first picture of a finish waits the
    /// moment this takes; the build is kept for the next.
    pub fn ready(&mut self, device: &wgpu::Device, variant: Variant) -> bool {
        if self.pipelines.iter().any(|(v, _)| *v == variant) {
            return true;
        }
        if self.refused.contains(&variant) {
            return false;
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let constants = [("PT_FINISH", variant.finish as f64), ("PT_GLOW", if variant.glow { 1.0 } else { 0.0 })];
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("path tracing"),
            layout: Some(&self.layout),
            module: &self.module,
            entry_point: Some("cs_path"),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &constants,
                // The pass shares no memory between its pixels.
                zero_initialize_workgroup_memory: false,
            },
            cache: None,
        });
        if let Some(e) = pollster::block_on(scope.pop()) {
            log::warn!("the path tracing pass for {variant:?} could not be made: {e}");
            self.refused.push(variant);
            return false;
        }
        self.pipelines.push((variant, pipeline));
        true
    }

    /// Copies the normals, curvature and faces of every mesh among `items`
    /// into the pool, into `encoder` ahead of the pass, unless they are
    /// there already. `uploads` is the renderer's upload count, which moves
    /// whenever any mesh is sent again (and the acceleration structures are
    /// built again with it, so the faces here match theirs). Gives back
    /// whether the pool holds them all; a scene too large for one buffer is
    /// left to the hybrid pass.
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        meshes: &HashMap<u64, MeshBuffers>,
        items: &[DrawItem],
        uploads: u64,
    ) -> bool {
        let wanted: Vec<u64> = items.iter().map(|i| i.mesh).collect();
        if let Some(pool) = &self.pool {
            if pool.made_from.as_ref().is_some_and(|(u, ids)| *u == uploads && *ids == wanted) {
                return true;
            }
        }
        // Where each mesh goes, each once however many objects show it.
        let mut bases: HashMap<u64, (u64, u64)> = HashMap::new();
        let (mut vertices, mut corners) = (0u64, 0u64);
        for id in &wanted {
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
                normals: make("path normals", (room.0 * 12).min(limit)),
                curv: make("path curvature", (room.0 * 4).min(limit)),
                corners: make("path corners", (room.1 * 4).min(limit)),
                objects: make("path objects", room.2 * std::mem::size_of::<ObjectRef>() as u64),
                room,
                made_from: None,
            });
        }
        let pool = self.pool.as_mut().unwrap();
        for (id, &(vertex_base, index_base)) in &bases {
            let mesh = &meshes[id];
            let room = mesh.vertex_room as u64;
            encoder.copy_buffer_to_buffer(&mesh.normals, 0, &pool.normals, vertex_base * 12, Some(room * 12));
            encoder.copy_buffer_to_buffer(&mesh.curv, 0, &pool.curv, vertex_base * 4, Some(room * 4));
            encoder.copy_buffer_to_buffer(&mesh.indices, 0, &pool.corners, index_base * 4, Some(mesh.index_count as u64 * 4));
        }
        let table: Vec<ObjectRef> = wanted
            .iter()
            .map(|id| {
                bases.get(id).map_or(ObjectRef::default(), |&(v, i)| ObjectRef {
                    vertex_base: v as u32,
                    index_base: i as u32,
                    pad: [0; 2],
                })
            })
            .collect();
        gpu.queue.write_buffer(&pool.objects, 0, bytemuck::cast_slice(&table));
        pool.made_from = Some((uploads, wanted));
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
    ) {
        let Some(pool) = &self.pool else { return };
        let Some((_, pipeline)) = self.pipelines.iter().find(|(v, _)| *v == variant) else { return };
        let device = &gpu.device;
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
        gpu.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(params));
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
            ],
        });
        {
            let mut pass =
                encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("path trace"), timestamp_writes: None });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &read, &[]);
            pass.set_bind_group(1, &own, &[]);
            pass.dispatch_workgroups(size.0.div_ceil(8), size.1.div_ceil(8), 1);
        }
        let copy = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("path copy"),
            layout: &self.copy_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(out) }],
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
    ) {
        if let Some((sums, at)) = &self.sums
            && *at == size
        {
            self.denoise.run(gpu, encoder, sums, size, samples, target);
        }
    }

    /// The sums of a picture of `size` (path.wgsl's `pt_sums`: twelve floats
    /// a pixel), read back from the card, for Intel's denoiser (oidn.rs).
    /// Waits for the card.
    pub fn read_sums(&self, gpu: &Gpu, size: (u32, u32)) -> Option<Vec<f32>> {
        let (sums, at) = self.sums.as_ref()?;
        if *at != size || !Self::can_denoise(&gpu.device, size) {
            return None;
        }
        let bytes = size.0 as u64 * size.1 as u64 * super::denoise::SUMS;
        let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("path sums read"),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(sums, 0, &staging, 0, bytes);
        gpu.queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        let (send, mapped) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = send.send(r);
        });
        gpu.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).ok()?;
        mapped.recv().ok()?.ok()?;
        let data = bytemuck::cast_slice::<u8, f32>(&slice.get_mapped_range().ok()?).to_vec();
        staging.unmap();
        Some(data)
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
        self.denoise.release();
    }
}

const COPY: &str = r#"
@group(0) @binding(0) var traced: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4<f32>(p, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(traced, vec2<i32>(pos.xy), 0);
}
"#;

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

    #[test]
    fn the_path_shader_is_valid() {
        if let Err(why) = validate(&shader_source()) {
            panic!("{why}");
        }
    }

    /// The pass's layout holds exactly what its shader reads of the
    /// renderer's own bindings: a finish that starts reading another
    /// texture would otherwise only fail on the card.
    #[test]
    fn the_layout_holds_what_the_shader_reads() {
        let source = shader_source();
        let module = naga::front::wgsl::parse_str(&source).unwrap();
        let info = validate(&source).unwrap();
        let entry = module.entry_points.iter().position(|e| e.name == "cs_path").expect("cs_path");
        let function = info.get_entry_point(entry);
        let mut read: Vec<u32> = module
            .global_variables
            .iter()
            .filter(|(handle, _)| !function[*handle].is_empty())
            .filter_map(|(_, global)| global.binding.as_ref())
            .filter(|binding| binding.group == 0)
            .map(|binding| binding.binding)
            .collect();
        read.sort_unstable();
        let laid_out: Vec<u32> = SHARED.iter().map(|(binding, _)| *binding).collect();
        assert_eq!(read, laid_out);
    }

    #[test]
    fn params_carry_the_sample_and_the_backdrop() {
        let identity = glam::Mat4::IDENTITY.to_cols_array_2d();
        let p = params(&identity, 7, true, true);
        assert_eq!(p.more[1], 1.0);
        assert_eq!(p.params[0], 7.0);
        assert_eq!(p.params[1], MOST_BOUNCES as f32);
        assert_eq!(p.params[2], 1.0);
        assert_eq!(params(&identity, 0, false, false).params[2], 0.0);
        assert_eq!(std::mem::size_of::<PathParams>(), 96);
        assert_eq!(std::mem::size_of::<ObjectRef>(), 16);
    }

    /// Whether the pass is made on this card: the shader compiles for it and
    /// its layout matches. Needs the card, so it is run by name:
    /// `cargo test --release path::tests -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_pass_is_made_on_a_card_with_ray_queries() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })) else {
            println!("no graphics card");
            return;
        };
        if !adapter.features().contains(super::super::ray::FEATURES) {
            println!("no ray tracing on this card");
            return;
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
        let mut path = Path::new(&device).expect("the path tracing pass was refused");
        // Every finish (resin is 6), with the glow and without.
        for finish in 0..=6 {
            for glow in [false, true] {
                let started = std::time::Instant::now();
                assert!(path.ready(&device, Variant { finish, glow }), "finish {finish}, glow {glow} refused");
                println!("finish {finish}, glow {glow}: made in {:.0?}", started.elapsed());
            }
        }
    }
}
