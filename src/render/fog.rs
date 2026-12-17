//! The fog's amounts along a line, and its preview in the viewport.
//!
//! fog.wgsl works out how much fog there is along a straight line, exactly,
//! for the path tracer's ground mist (Mist Height) and for the preview; the
//! functions here are its twin on the processor (the tests check them against
//! the fog added up in small steps, and the shader's precision far out).
//!
//! The preview (`FogView`, fog_view.wgsl) is one pass over the drawn scene,
//! before the post effects, while the Look has fog and the shading is lit:
//! each pixel is dimmed by the fog in front of it and the light the fog sends
//! toward the eye is added. It is not built until fog is first shown, and
//! with no fog it is not drawn at all, so the viewport is then exactly as it
//! was. The matcap never gets it: that is baked lighting, for sculpting.

use glam::{Mat4, Vec3};

use super::Gpu;
use crate::look::{LookUniform, MAX_LIGHTS};

/// Where the background is, for the preview: as far as the path tracer's
/// rays go.
const FAR: f32 = 1.0e6;

// ---- the amounts (fog.wgsl's twin) ---------------------------------------------

/// The logarithm of erfc(x) (`fog_lerfc`).
pub fn lerfc(x: f32) -> f32 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let r = t.ln() - z * z - 1.265_512_2
        + t * (1.000_023_7
            + t * (0.374_091_96
                + t * (0.096_784_18
                    + t * (-0.186_288_06
                        + t * (0.278_868_07 + t * (-1.135_204 + t * (1.488_515_9 + t * (-0.822_152_2 + t * 0.170_872_77))))))));
    if x >= 0.0 { r } else { (2.0 - r.exp()).ln() }
}

/// The x of at least 0 whose erfc's logarithm is `l` (`fog_lerfc_inv`).
pub fn lerfc_inv(l: f32) -> f32 {
    let goal = l.min(0.0);
    let mut x = if goal > -36.0 {
        let e = goal.exp();
        let mut w = -(goal + (2.0 - e).ln());
        let p = if w < 5.0 {
            w -= 2.5;
            [
                3.432_739_4e-7,
                -3.523_387_7e-6,
                -4.391_506_5e-6,
                0.000_218_580_87,
                -0.001_253_725,
                -0.004_177_681_6,
                0.246_640_73,
                1.501_409_4,
            ]
            .iter()
            .fold(2.810_226_4e-8, |p, c| c + p * w)
        } else {
            w = w.sqrt() - 3.0;
            [
                0.000_100_950_56,
                0.001_349_343_2,
                -0.003_673_428_4,
                0.005_739_507_7,
                -0.007_622_461,
                0.009_438_870_5,
                1.001_674_1,
                2.832_976_8,
            ]
            .iter()
            .fold(-0.000_200_214_26, |p, c| c + p * w)
        };
        p * (1.0 - e)
    } else {
        (-goal - 0.5 * (std::f32::consts::PI * -goal).ln()).max(0.0).sqrt()
    };
    for _ in 0..2 {
        let le = lerfc(x);
        let slope = -1.128_379_2 * (-x * x - le).exp();
        x = (x - (le - goal) / slope.min(-1e-12)).max(0.0);
    }
    x
}

/// The fog's shape as the look uniform has it: density at the middle and
/// spread (`fog`), the middle and the mist's k (`at`), the mist's level.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub fog: [f32; 4],
    pub at: [f32; 4],
    pub level: f32,
}

impl Shape {
    pub fn of(look: &LookUniform) -> Shape {
        Shape { fog: look.fog, at: look.fog_at, level: look.fog_color[3] }
    }
}

/// The bell along a line in one part (`FogSeg`).
#[derive(Clone, Copy, Debug)]
struct Seg {
    middle: f32,
    scale: f32,
    log_amount: f32,
}

fn seg(o: Vec3, d: Vec3, k: f32, shape: &Shape) -> Seg {
    let s = shape.fog[1];
    let c = Vec3::new(shape.at[0], shape.at[1], shape.at[2]) - o;
    let m0 = c.dot(d);
    let off = (c.dot(c) - m0 * m0).max(0.0);
    let q = k * s * s * d.y;
    Seg {
        middle: m0 - q,
        scale: s * std::f32::consts::SQRT_2,
        log_amount: shape.fog[0].max(1e-30).ln() + (s * 1.253_314_1).ln() + (q * q - 2.0 * m0 * q - off) / (2.0 * s * s)
            - k * (o.y - shape.level),
    }
}

fn seg_depth(seg: Seg, a: f32, b: f32) -> f32 {
    let ua = (a - seg.middle) / seg.scale;
    let ub = (b - seg.middle) / seg.scale;
    if ua >= 0.0 {
        let la = lerfc(ua);
        return (seg.log_amount + la).exp() * (1.0 - (lerfc(ub) - la).exp());
    }
    if ub <= 0.0 {
        let lb = lerfc(-ub);
        return (seg.log_amount + lb).exp() * (1.0 - (lerfc(-ua) - lb).exp());
    }
    seg.log_amount.min(80.0).exp() * (2.0 - lerfc(-ua).exp() - lerfc(ub).exp())
}

fn seg_reach(seg: Seg, a: f32, goal: f32) -> f32 {
    let ua = (a - seg.middle) / seg.scale;
    if ua >= 0.0 {
        let la = lerfc(ua);
        let share = goal * (-(seg.log_amount + la)).exp();
        return seg.middle + seg.scale * lerfc_inv(la + (1.0 - share).max(1e-30).ln());
    }
    let la = lerfc(-ua);
    let to_middle = seg.log_amount.min(80.0).exp() * (1.0 - la.exp());
    if goal < to_middle {
        let share = goal * (-(seg.log_amount + la)).exp();
        return seg.middle - seg.scale * lerfc_inv(la + (1.0 + share).ln());
    }
    let rest = (goal - to_middle) * (-seg.log_amount).exp();
    seg.middle + seg.scale * lerfc_inv((1.0 - rest).max(1e-30).ln())
}

/// Where the line crosses the mist's level, and each part's k (`fog_parts`).
fn parts(o: Vec3, d: Vec3, far: f32, shape: &Shape) -> (f32, f32, f32) {
    let k = shape.at[3];
    let first = if o.y >= shape.level { k } else { 0.0 };
    let second = if o.y >= shape.level { 0.0 } else { k };
    if d.y.abs() > 1e-7 {
        let t = (shape.level - o.y) / d.y;
        if t > 0.0 && t < far {
            return (t, first, second);
        }
    }
    (far, first, first)
}

/// All the fog between `o` and `far` along `d` (`fog_depth`).
pub fn depth(o: Vec3, d: Vec3, far: f32, shape: &Shape) -> f32 {
    let (split, first, second) = parts(o, d, far, shape);
    let mut depth = seg_depth(seg(o, d, first, shape), 0.0, split);
    if split < far {
        depth += seg_depth(seg(o, d, second, shape), split, far);
    }
    depth.max(0.0)
}

/// Where a ray scatters by `u`, below 0 when it gets `far` without
/// (`fog_flight`).
pub fn flight(o: Vec3, d: Vec3, far: f32, u: f32, shape: &Shape) -> f32 {
    let mut goal = -(1.0 - u).max(1e-30).ln();
    let (split, first, second) = parts(o, d, far, shape);
    let one = seg(o, d, first, shape);
    let here = seg_depth(one, 0.0, split);
    if goal < here {
        return seg_reach(one, 0.0, goal).clamp(1e-6, split);
    }
    if split < far {
        goal -= here;
        let two = seg(o, d, second, shape);
        if goal < seg_depth(two, split, far) {
            return seg_reach(two, split, goal).clamp(split, far);
        }
    }
    -1.0
}

/// The fog's density at `p`, as the amounts above add it up.
pub fn density(p: Vec3, shape: &Shape) -> f32 {
    let s = shape.fog[1];
    let c = Vec3::new(shape.at[0], shape.at[1], shape.at[2]);
    let bell = (-(p - c).length_squared() / (2.0 * s * s)).exp();
    shape.fog[0] * bell * (-shape.at[3] * (p.y - shape.level).max(0.0)).exp()
}

// ---- the preview ------------------------------------------------------------------

/// fog_view.wgsl's uniform.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable, PartialEq, Debug)]
pub struct ViewUniform {
    unproject: [[f32; 4]; 4],
    fog: [f32; 4],
    at: [f32; 4],
    color: [f32; 4],
    floor: [f32; 4],
    floor_more: [f32; 4],
    sky: [f32; 4],
    light_dir: [[f32; 4]; MAX_LIGHTS],
    light_given: [[f32; 4]; MAX_LIGHTS],
    light_face: [[f32; 4]; MAX_LIGHTS],
    spot: [[f32; 4]; MAX_LIGHTS],
}

/// What the preview of `look`'s fog needs for the view `view_proj`, or None
/// when there is no fog to show.
pub fn view_uniform(look: &LookUniform, view_proj: &[[f32; 4]; 4]) -> Option<ViewUniform> {
    if !(look.fog[3] > 0.5 && look.fog[0] > 0.0) {
        return None;
    }
    let shape = Shape::of(look);
    // Inverted in double precision, as path.rs does for its rays.
    let unproject = Mat4::from_cols_array_2d(view_proj).as_dmat4().inverse().as_mat4();
    // The sky's light on the fog: its average all round (the smoothed sky
    // a path-traced ray leaving the fog sees, `pt_sky`).
    let sky = if look.env_params[0] > 0.5 {
        [look.sh[0][0], look.sh[0][1], look.sh[0][2]]
    } else {
        let side = 0.25 * 16.0 / 17.0;
        std::array::from_fn(|i| {
            let eq = look.ambient_equator[i];
            (eq + (look.ambient_sky[i] - eq) * side + (look.ambient_ground[i] - eq) * side).max(0.0)
        })
    };
    // Where most of the fog the lights reach is: its middle, or for a mist
    // a little over its level.
    let mut lit_at = Vec3::new(shape.at[0], shape.at[1], shape.at[2]);
    if shape.at[3] > 0.0 {
        lit_at.y = lit_at.y.min(shape.level + 0.5 / shape.at[3]);
    }
    let count = (look.light_params[0] as usize).clamp(0, MAX_LIGHTS);
    let mut light_dir = [[0.0; 4]; MAX_LIGHTS];
    let mut light_given = [[0.0; 4]; MAX_LIGHTS];
    let mut light_face = [[0.0; 4]; MAX_LIGHTS];
    for i in 0..count {
        let l = Vec3::from_slice(&look.light_dir[i][..3]).normalize_or_zero();
        let through = (-depth(lit_at, l, FAR, &shape)).exp();
        let c = look.light_color[i];
        if look.light_pos[i][3] > 0.5 {
            // A softbox, as the path tracer has it (`pt_softbox_*`): its
            // radiance times its area, given to a point as the box's face
            // turns toward it and falling off with distance squared.
            let side = Vec3::from_slice(&look.light_side[i][..3]);
            let up = Vec3::from_slice(&look.light_up[i][..3]);
            let mut face = side.cross(up).normalize_or_zero();
            if face.dot(l) > 0.0 {
                face = -face;
            }
            let area = 4.0 * side.length() * up.length();
            let given = look.light_side[i][3] * area * through;
            let p = look.light_pos[i];
            light_dir[i] = [p[0], p[1], p[2], 1.0];
            light_face[i] = [face.x, face.y, face.z, area];
            light_given[i] = [c[0] * given, c[1] * given, c[2] * given, 0.0];
        } else {
            light_dir[i] = [l.x, l.y, l.z, 0.0];
            let given = std::f32::consts::PI * through;
            light_given[i] = [c[0] * given, c[1] * given, c[2] * given, 0.0];
        }
    }
    Some(ViewUniform {
        unproject: unproject.to_cols_array_2d(),
        fog: [look.fog[0], look.fog[1], look.fog[2], FAR],
        at: look.fog_at,
        color: look.fog_color,
        floor: [look.floor[0], look.floor[1], look.floor[2], count as f32],
        floor_more: [look.floor_more[0], look.floor_more[1], 0.0, 0.0],
        sky: [sky[0], sky[1], sky[2], 0.0],
        light_dir,
        light_given,
        light_face,
        spot: look.spot,
    })
}

/// The preview's shader: the amounts, then the pass.
pub fn view_source() -> String {
    let mut out = String::from(include_str!("fog.wgsl"));
    out.push_str(include_str!("fog_view.wgsl"));
    out
}

/// The preview's pass.
pub struct FogView {
    uniform: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl FogView {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> FogView {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fog preview"),
            source: wgpu::ShaderSource::Wgsl(view_source().into()),
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fog preview"),
            size: std::mem::size_of::<ViewUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fog preview"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // The scene's own multisampled depth buffer.
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: true,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fog preview"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fog preview"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_fog_view"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_fog_view"),
                compilation_options: Default::default(),
                // Premultiplied over the scene: what is there is kept as far
                // as the fog lets it through.
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        FogView { uniform, layout, pipeline }
    }

    /// Lays the fog over `scene` (one sample a pixel), drawn with the
    /// multisampled `depth`.
    pub fn draw(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        uniform: &ViewUniform,
    ) {
        gpu.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(uniform));
        let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fog preview"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(depth) },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fog preview"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: scene,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bell of fog round the origin, 2 across, with a mist of `k` laid at
    /// height -1 (k 0: the whole bell).
    fn shape(k: f32) -> Shape {
        Shape { fog: [0.8, 2.0, 0.5, 1.0], at: [0.0, 0.0, 0.0, k], level: -1.0 }
    }

    /// The fog along a line added up in small steps, in double precision.
    fn stepped(o: Vec3, d: Vec3, far: f32, shape: &Shape) -> f64 {
        let steps = 200_000;
        let h = far as f64 / steps as f64;
        (0..steps)
            .map(|i| {
                let t = (i as f64 + 0.5) * h;
                let p = o.as_dvec3() + d.as_dvec3() * t;
                density(p.as_vec3(), shape) as f64 * h
            })
            .sum()
    }

    fn close(got: f32, want: f64, why: &str) {
        let error = (got as f64 - want).abs();
        assert!(error <= 2e-4 * want.abs().max(1e-3), "{why}: {got} against {want}");
    }

    #[test]
    fn lerfc_and_its_inverse_agree_far_out() {
        // Against erfc added up in double precision.
        for x in [0.0f32, 0.3, 1.0, 2.5, 4.0] {
            let want = libm_erfc(x as f64).ln();
            assert!((lerfc(x) as f64 - want).abs() < 2e-6 * want.abs().max(1.0), "lerfc({x})");
        }
        for x in [0.0f32, 1e-3, 0.2, 0.9, 1.7, 3.0, 6.0, 12.0, 30.0, 80.0] {
            let back = lerfc_inv(lerfc(x));
            assert!((back - x).abs() < 2e-4 * x.max(1.0), "{x} came back as {back}");
        }
        // Below 0 erfc goes up to 2.
        assert!((lerfc(-3.0).exp() - (2.0 - libm_erfc(3.0)) as f32).abs() < 1e-6);
    }

    /// erfc(x) for x of at least 0 in double precision, from its integral
    /// 2 / sqrt(pi) * e^(-t^2) from x on, by Simpson's rule.
    fn libm_erfc(x: f64) -> f64 {
        let (steps, reach) = (200_000, 12.0);
        let h = reach / steps as f64;
        let f = |t: f64| (-t * t).exp();
        let mut sum = f(x) + f(x + reach);
        for i in 1..steps {
            sum += f(x + i as f64 * h) * if i % 2 == 1 { 4.0 } else { 2.0 };
        }
        sum * h / 3.0 * 2.0 / std::f64::consts::PI.sqrt()
    }

    #[test]
    fn a_level_line_through_the_mist_is_dimmed_as_its_height_says() {
        // A line that runs level at height h meets the bell as it would with
        // no mist, times exp(-k (h - level)): the closed form for that height.
        let k = 6.0;
        let mist = shape(k);
        let whole = shape(0.0);
        for h in [-0.9f32, -0.5, 0.0, 0.7] {
            let o = Vec3::new(-6.0, h, 0.3);
            let d = Vec3::X;
            let got = depth(o, d, 12.0, &mist);
            let want = depth(o, d, 12.0, &whole) as f64 * (-(k * (h - mist.level)) as f64).exp();
            close(got, want, &format!("level at {h}"));
            close(got, stepped(o, d, 12.0, &mist), &format!("stepped at {h}"));
        }
        // With no mist, the bell's own formula (Stage 2d's): amount times
        // the erfs, with amount = density e^(-off^2 / 2 s^2) s sqrt(pi / 2).
        let o = Vec3::new(-6.0, 0.5, 0.0);
        let (s, rho) = (2.0f64, 0.8f64);
        let erf_all = 2.0 * (1.0 - libm_erfc(6.0 / (s * 2f64.sqrt())));
        let want = rho * (-0.25 / (2.0 * s * s)).exp() * s * (std::f64::consts::PI / 2.0).sqrt() * erf_all;
        close(depth(o, Vec3::X, 12.0, &whole), want, "the bell");
    }

    #[test]
    fn a_line_straight_down_meets_the_mist_thickest_at_the_floor() {
        let mist = shape(8.0);
        let o = Vec3::new(0.2, 3.0, -0.1);
        let down = -Vec3::Y;
        // To the level (the floor), and on past it into the bell below.
        for far in [3.5f32, 4.0, 4.5, 7.0] {
            close(depth(o, down, far, &mist), stepped(o, down, far, &mist), &format!("down to {far}"));
        }
        // Most of it lies in the last stretch over the level.
        let low = depth(o, down, 4.0, &mist) - depth(o, down, 3.75, &mist);
        assert!(low > 0.85 * depth(o, down, 4.0, &mist));
        // And looking up from the floor the same amount.
        let up_from = o + down * 4.0;
        close(depth(up_from, Vec3::Y, 4.0, &mist), depth(o, down, 4.0, &mist) as f64, "the same line the other way");
    }

    #[test]
    fn slanted_lines_and_low_mists_match_the_fog_added_up() {
        for k in [0.0f32, 0.5, 3.0, 20.0, 60.0] {
            let mist = shape(k);
            for (o, d) in [
                (Vec3::new(-5.0, 2.0, 4.0), Vec3::new(1.0, -0.6, -0.8)),
                (Vec3::new(4.0, -0.95, 1.0), Vec3::new(-1.0, 0.02, 0.1)),
                (Vec3::new(0.0, -3.0, -5.0), Vec3::new(0.1, 0.5, 1.0)),
            ] {
                let d = d.normalize();
                close(depth(o, d, 14.0, &mist), stepped(o, d, 14.0, &mist), &format!("k {k} from {o}"));
            }
        }
    }

    #[test]
    fn where_a_ray_scatters_is_where_the_fog_met_comes_to_its_share() {
        for k in [0.0f32, 2.0, 25.0] {
            let mist = shape(k);
            let o = Vec3::new(-4.0, 1.5, 0.5);
            let d = Vec3::new(1.0, -0.45, 0.0).normalize();
            let far = 12.0;
            let all = depth(o, d, far, &mist);
            for u in [0.01f32, 0.2, 0.5, 0.7, 0.95] {
                let t = flight(o, d, far, u, &mist);
                let goal = -(1.0 - u).ln();
                if goal >= all {
                    assert_eq!(t, -1.0, "k {k}, u {u}: through without scattering");
                    continue;
                }
                assert!(t > 0.0 && t <= far);
                let met = depth(o, d, t, &mist);
                assert!((met - goal).abs() < 2e-3 * goal.max(0.05), "k {k}, u {u}: {met} met against {goal}");
            }
        }
    }

    #[test]
    fn a_very_low_mist_stays_finite() {
        let mist = shape(400.0);
        for d in [Vec3::new(0.3, -1.0, 0.2), Vec3::new(1.0, 0.001, 0.0), Vec3::Y, -Vec3::Y] {
            let d = d.normalize();
            let o = Vec3::new(-2.0, 2.0, 0.0);
            let depth = depth(o, d, 1e6, &mist);
            assert!(depth.is_finite() && depth >= 0.0, "{d}: {depth}");
            let t = flight(o, d, 1e6, 0.5, &mist);
            assert!(t.is_finite());
        }
    }

    #[test]
    fn the_preview_waits_for_fog() {
        let mut look = <LookUniform as bytemuck::Zeroable>::zeroed();
        assert!(view_uniform(&look, &Mat4::IDENTITY.to_cols_array_2d()).is_none());
        look.fog = [0.1, 2.0, 0.5, 1.0];
        look.light_params[0] = 1.0;
        look.light_dir[0] = [0.0, 1.0, 0.0, 0.0];
        look.light_color[0] = [1.0, 1.0, 1.0, 0.0];
        let u = view_uniform(&look, &Mat4::IDENTITY.to_cols_array_2d()).unwrap();
        // The light reaches the fog dimmed by the fog above its middle.
        let given = u.light_given[0][0];
        assert!(given < std::f32::consts::PI && given > 0.5 * std::f32::consts::PI);
    }

    #[test]
    fn shaders_are_valid() {
        crate::render::paint::validate(&view_source()).unwrap();
    }

    /// The preview lights the fog with every light the look can hold (My
    /// Lights has up to eight), and its shader's lists are as long as the
    /// uniform's, or the two would not line up on the card.
    #[test]
    fn the_preview_takes_every_light_the_look_can_hold() {
        let lists = format!("array<vec4<f32>, {MAX_LIGHTS}>");
        assert_eq!(view_source().matches(&lists).count(), 4, "fog_view.wgsl's light lists");

        let mut look = <LookUniform as bytemuck::Zeroable>::zeroed();
        look.fog = [0.1, 2.0, 0.5, 1.0];
        look.light_params[0] = MAX_LIGHTS as f32;
        for i in 0..MAX_LIGHTS {
            look.light_dir[i] = [0.0, 1.0, 0.0, 0.0];
            look.light_color[i] = [1.0, 1.0, 1.0, 0.0];
        }
        let u = view_uniform(&look, &Mat4::IDENTITY.to_cols_array_2d()).unwrap();
        assert_eq!(u.floor[3] as usize, MAX_LIGHTS);
        assert!(u.light_given[MAX_LIGHTS - 1][0] > 0.0);
    }
}
