//! The detail volume: a small block of ready-made surface detail that the
//! finishes read instead of working noise out pixel by pixel (`detail` and
//! `detail_taps` in sculpt_pbr.wgsl). It is a 3D texture that repeats in
//! every direction, with smaller, blurrier copies of itself (mips), so a
//! finish reads it as fine as a pixel is and no finer: detail too small to
//! draw fades to its average instead of shimmering.
//!
//! One read gives four kinds of detail at once, each 0..1:
//!
//! - **r, clouds**: five octaves of gradient noise, pulled about so the
//!   shapes are not blobs. Broad drifts down to fine fray: what breaks a
//!   patch's edge up, and what a smudge or a stain looks like.
//! - **g, bumps**: two octaves of smooth gradient noise, average 0.5. Soft
//!   enough to be a height: grain, orange peel, a cast surface.
//! - **b, cells**: how far it is to the nearest of a scatter of points, 0 at
//!   a point and 1 far from any: pits, pores and blooms of corrosion.
//! - **a, scratches**: thin flat sheets at every angle. Where a surface cuts
//!   through one there is a fine straight line across it: 0 none, up to 1 for
//!   a deep one.
//!
//! A value-noise bump costs the shader thirty-two hashes; here it is four
//! reads, and each read carries all four channels.
//!
//! The volume is worked out on the processor, on a thread of its own from
//! the moment the renderer starts, so the app does not wait for it; the first
//! frame that reads it does, if it has not come yet (`Volume::settle`).

use std::sync::mpsc;

use glam::{IVec3, Vec3};
use rayon::prelude::*;

use super::Gpu;

/// Texels along each side.
pub const SIDE: usize = 128;

/// The lattice cells across the volume for the clouds' broadest octave, the
/// bumps' two octaves, the cells and the scratches.
const CLOUD_CELLS: i32 = 4;
const CLOUD_OCTAVES: usize = 5;
const BUMP_CELLS: [i32; 2] = [8, 16];
const PIT_CELLS: i32 = 10;
const SCRATCH_CELLS: i32 = 6;

fn hash(c: IVec3, seed: u32) -> u32 {
    let mut x = (c.x as u32).wrapping_mul(0x8da6_b343)
        ^ (c.y as u32).wrapping_mul(0xd816_3841)
        ^ (c.z as u32).wrapping_mul(0xcb1a_b31f)
        ^ seed.wrapping_mul(0x9e37_79b9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / 16_777_216.0
}

/// Three numbers 0..1 for a lattice cell.
fn scatter(cell: IVec3, seed: u32) -> Vec3 {
    Vec3::new(unit(hash(cell, seed)), unit(hash(cell, seed ^ 0x51ed_270b)), unit(hash(cell, seed ^ 0xa3c5_9ac3)))
}

/// Something worked out once for each cell of a lattice that repeats every
/// `period` cells, looked up by a cell anywhere.
struct Lattice<T> {
    period: i32,
    cells: Vec<T>,
}

impl<T> Lattice<T> {
    fn new(period: i32, of: impl Fn(IVec3) -> T) -> Lattice<T> {
        let mut cells = Vec::with_capacity((period * period * period) as usize);
        for z in 0..period {
            for y in 0..period {
                for x in 0..period {
                    cells.push(of(IVec3::new(x, y, z)));
                }
            }
        }
        Lattice { period, cells }
    }

    fn at(&self, cell: IVec3) -> &T {
        let c = cell.rem_euclid(IVec3::splat(self.period));
        &self.cells[((c.z * self.period + c.y) * self.period + c.x) as usize]
    }
}

/// Perlin's twelve edge directions.
const WAYS: [Vec3; 12] = [
    Vec3::new(1.0, 1.0, 0.0),
    Vec3::new(-1.0, 1.0, 0.0),
    Vec3::new(1.0, -1.0, 0.0),
    Vec3::new(-1.0, -1.0, 0.0),
    Vec3::new(1.0, 0.0, 1.0),
    Vec3::new(-1.0, 0.0, 1.0),
    Vec3::new(1.0, 0.0, -1.0),
    Vec3::new(-1.0, 0.0, -1.0),
    Vec3::new(0.0, 1.0, 1.0),
    Vec3::new(0.0, -1.0, 1.0),
    Vec3::new(0.0, 1.0, -1.0),
    Vec3::new(0.0, -1.0, -1.0),
];

/// A lattice of directions for gradient noise that repeats every `period` cells.
fn ways(period: i32, seed: u32) -> Lattice<Vec3> {
    Lattice::new(period, |cell| WAYS[(hash(cell, seed) % 12) as usize])
}

/// Gradient noise (Perlin's), about -1..1, at `p` in the lattice's cells.
fn gradient_noise(p: Vec3, ways: &Lattice<Vec3>) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let i = cell.as_ivec3();
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let corner = |dx: i32, dy: i32, dz: i32| {
        let d = IVec3::new(dx, dy, dz);
        ways.at(i + d).dot(f - d.as_vec3())
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), u.x);
    let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), u.x);
    let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), u.x);
    let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), u.x);
    lerp(lerp(x00, x10, u.y), lerp(x01, x11, u.y), u.z)
}

/// A pit: where its middle is in its cell, and one over its size.
#[derive(Clone, Copy)]
struct Pit {
    middle: Vec3,
    tightness: f32,
}

/// A scratch: a round flat sheet about one texel thick, its middle in its
/// cell, the way it faces, how far it reaches and how deep it is.
#[derive(Clone, Copy)]
struct Sheet {
    middle: Vec3,
    facing: Vec3,
    reach: f32,
    depth: f32,
}

/// Everything the detail is made from, worked out once per cell.
struct Recipe {
    push: [Lattice<Vec3>; 3],
    clouds: [Lattice<Vec3>; CLOUD_OCTAVES],
    bumps: [Lattice<Vec3>; 2],
    pits: Lattice<Option<Pit>>,
    sheets: Lattice<[Sheet; 2]>,
}

impl Recipe {
    fn new() -> Recipe {
        Recipe {
            push: [11, 12, 13].map(|seed| ways(CLOUD_CELLS, seed)),
            clouds: std::array::from_fn(|octave| ways(CLOUD_CELLS << octave, 20 + octave as u32)),
            bumps: [ways(BUMP_CELLS[0], 31), ways(BUMP_CELLS[1], 32)],
            // Two cells in five hold no pit, and the pits come in every
            // size, so they gather and thin out as corrosion does and never
            // line up in rows.
            pits: Lattice::new(PIT_CELLS, |cell| {
                let kind = scatter(cell, 43);
                (kind.x >= 0.4).then(|| Pit {
                    middle: scatter(cell, 41),
                    tightness: 1.0 / (0.3 + 0.7 * kind.y * kind.y),
                })
            }),
            // Each cell holds a long deep scratch and a short faint one.
            sheets: Lattice::new(SCRATCH_CELLS, |cell| {
                [(51u32, (0.45, 1.0), (0.45, 1.0)), (61, (0.2, 0.5), (0.2, 0.6))].map(|(seed, reach, depth)| {
                    let b = scatter(cell, seed + 1);
                    let c = scatter(cell, seed + 2);
                    // A direction spread evenly over the sphere.
                    let z = b.x * 2.0 - 1.0;
                    let turn = b.y * std::f32::consts::TAU;
                    let flat = (1.0 - z * z).max(0.0).sqrt();
                    Sheet {
                        middle: scatter(cell, seed),
                        facing: Vec3::new(flat * turn.cos(), flat * turn.sin(), z),
                        reach: reach.0 + (reach.1 - reach.0) * c.x,
                        depth: depth.0 + (depth.1 - depth.0) * c.y,
                    }
                })
            }),
        }
    }

    /// The clouds at `at` (0..1 across the volume), before they are spread
    /// over 0..1: octaves of gradient noise read at a point the same noise
    /// has pushed aside, which pulls round blobs into wisps and tongues.
    fn clouds(&self, at: Vec3) -> f32 {
        let base = CLOUD_CELLS as f32;
        let from = at * base + 0.5;
        let push = Vec3::new(
            gradient_noise(from, &self.push[0]),
            gradient_noise(from, &self.push[1]),
            gradient_noise(from, &self.push[2]),
        );
        // A whole number of repeats still fits: the push itself repeats.
        let p = at + push * (0.35 / base);
        let mut sum = 0.0;
        let mut weight = 1.0;
        for ways in &self.clouds {
            sum += gradient_noise(p * ways.period as f32, ways) * weight;
            weight *= 0.55;
        }
        sum
    }

    fn bumps(&self, at: Vec3) -> f32 {
        gradient_noise(at * BUMP_CELLS[0] as f32, &self.bumps[0]) * 0.65
            + gradient_noise(at * BUMP_CELLS[1] as f32 + 0.37, &self.bumps[1]) * 0.35
    }

    /// How far `at` is from the nearest pit's middle, in cells, each pit
    /// counted as nearer the bigger it is.
    fn cells(&self, at: Vec3) -> f32 {
        let p = at * PIT_CELLS as f32;
        let home = p.floor().as_ivec3();
        let mut nearest = f32::MAX;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let cell = home + IVec3::new(dx, dy, dz);
                    if let Some(pit) = self.pits.at(cell) {
                        let away = (cell.as_vec3() + pit.middle - p).length_squared();
                        nearest = nearest.min(away * pit.tightness * pit.tightness);
                    }
                }
            }
        }
        nearest.sqrt()
    }

    /// The scratches at `at`, in a volume `side` texels across.
    fn scratches(&self, at: Vec3, side: usize) -> f32 {
        let p = at * SCRATCH_CELLS as f32;
        let home = p.floor().as_ivec3();
        // Half a texel, in cells.
        let thin = 0.55 * SCRATCH_CELLS as f32 / side as f32;
        let mut deepest = 0.0f32;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let cell = home + IVec3::new(dx, dy, dz);
                    for sheet in self.sheets.at(cell) {
                        let to = p - (cell.as_vec3() + sheet.middle);
                        let off = to.dot(sheet.facing);
                        if off.abs() > 3.0 * thin {
                            continue;
                        }
                        let along = (to.length_squared() - off * off).max(0.0).sqrt();
                        if along >= sheet.reach {
                            continue;
                        }
                        // Fading out toward its ends, as a scratch trails off.
                        let ends = 1.0 - (along / sheet.reach).powi(4);
                        let line = (-(off / thin) * (off / thin)).exp();
                        deepest = deepest.max(line * ends * sheet.depth);
                    }
                }
            }
        }
        deepest
    }
}

/// The volume at full size, texel by texel (x fastest, then y, then z): the
/// four channels, each 0..1.
pub fn texels(side: usize) -> Vec<[f32; 4]> {
    let recipe = Recipe::new();
    let mut out = vec![[0.0f32; 4]; side * side * side];
    out.par_chunks_mut(side * side).enumerate().for_each(|(z, slab)| {
        for y in 0..side {
            for x in 0..side {
                let at = (Vec3::new(x as f32, y as f32, z as f32) + 0.5) / side as f32;
                slab[y * side + x] =
                    [recipe.clouds(at), recipe.bumps(at), recipe.cells(at), recipe.scratches(at, side)];
            }
        }
    });
    // Clouds and bumps spread to an average of 0.5 with most of 0..1 in use,
    // whatever the noise's own range came out as.
    for (channel, spread) in [(0, 0.21), (1, 0.2)] {
        let n = out.len() as f64;
        let mean = out.par_iter().map(|t| t[channel] as f64).sum::<f64>() / n;
        let var = out.par_iter().map(|t| (t[channel] as f64 - mean).powi(2)).sum::<f64>() / n;
        let scale = spread / var.sqrt().max(1e-9);
        out.par_iter_mut().for_each(|t| {
            t[channel] = (0.5 + (t[channel] as f64 - mean) * scale).clamp(0.0, 1.0) as f32;
        });
    }
    out.par_iter_mut().for_each(|t| t[2] = (t[2] / 1.6).clamp(0.0, 1.0));
    out
}

/// The next size down: each texel the average of the eight it covers.
fn halved(texels: &[[f32; 4]], side: usize) -> Vec<[f32; 4]> {
    let half = side / 2;
    let mut out = vec![[0.0f32; 4]; half * half * half];
    out.par_chunks_mut(half * half).enumerate().for_each(|(z, slab)| {
        for y in 0..half {
            for x in 0..half {
                let mut sum = [0.0f32; 4];
                for corner in 0..8 {
                    let (sx, sy, sz) = (2 * x + (corner & 1), 2 * y + ((corner >> 1) & 1), 2 * z + (corner >> 2));
                    let t = texels[(sz * side + sy) * side + sx];
                    for c in 0..4 {
                        sum[c] += t[c];
                    }
                }
                slab[y * half + x] = sum.map(|v| v / 8.0);
            }
        }
    });
    out
}

/// Every size of the volume, from the full one down to one texel, as the
/// texture holds them (half floats).
fn sizes() -> Vec<Vec<u16>> {
    let mut level = texels(SIDE);
    let mut side = SIDE;
    let mut out = Vec::new();
    loop {
        out.push(level.par_iter().flat_map_iter(|t| t.map(super::env::f32_to_f16)).collect());
        if side == 1 {
            return out;
        }
        level = halved(&level, side);
        side /= 2;
    }
}

/// The volume as the surface shader reads it.
pub struct Volume {
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    /// Read smoothly, between its sizes, and round again past each edge.
    pub sampler: wgpu::Sampler,
    /// Its texels, on their way from the thread working them out; `None`
    /// once they are in the texture.
    coming: Option<mpsc::Receiver<Vec<Vec<u16>>>>,
}

impl Volume {
    /// The texture, empty, with its texels being worked out on a thread of
    /// their own: `settle` puts them in.
    pub fn new(gpu: &Gpu) -> Volume {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("detail volume"),
            size: wgpu::Extent3d { width: SIDE as u32, height: SIDE as u32, depth_or_array_layers: SIDE as u32 },
            mip_level_count: SIDE.trailing_zeros() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("detail volume"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let (send, coming) = mpsc::channel();
        std::thread::spawn(move || {
            // Nobody left to take it if the renderer has gone: no matter.
            let _ = send.send(sizes());
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Volume { texture, view, sampler, coming: Some(coming) }
    }

    /// Puts the texels in the texture once they have come. A frame that
    /// reads the volume says `wait`, and gets them before it is drawn (they
    /// take a fraction of a second from the start, so it seldom waits at
    /// all); any other frame takes them only if they are ready.
    pub fn settle(&mut self, gpu: &Gpu, wait: bool) {
        let Some(coming) = &self.coming else { return };
        let sizes = if wait {
            coming.recv().ok()
        } else {
            match coming.try_recv() {
                Ok(sizes) => Some(sizes),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => None,
            }
        };
        self.coming = None;
        let mut side = SIDE as u32;
        for (mip, texels) in sizes.iter().flatten().enumerate() {
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: mip as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(texels),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(8 * side), rows_per_image: Some(side) },
                wgpu::Extent3d { width: side, height: side, depth_or_array_layers: side },
            );
            side = (side / 2).max(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_detail_repeats_across_the_volume() {
        // One repeat on along any axis is the same place: no seam where the
        // texture wraps.
        let r = Recipe::new();
        for at in [Vec3::new(0.013, 0.42, 0.77), Vec3::new(0.5, 0.999, 0.25), Vec3::new(0.31, 0.07, 0.0)] {
            for step in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::ONE] {
                let (a, b) = (at, at + step);
                assert!((r.clouds(a) - r.clouds(b)).abs() < 2e-3, "clouds {at} {step}");
                assert!((r.bumps(a) - r.bumps(b)).abs() < 2e-3, "bumps {at} {step}");
                assert!((r.cells(a) - r.cells(b)).abs() < 2e-3, "cells {at} {step}");
                assert!((r.scratches(a, SIDE) - r.scratches(b, SIDE)).abs() < 2e-2, "scratches {at} {step}");
            }
        }
    }

    #[test]
    fn the_channels_fill_their_range_about_the_averages_the_shader_counts_on() {
        let side = 32;
        let t = texels(side);
        let mean = |c: usize| t.iter().map(|t| t[c] as f64).sum::<f64>() / t.len() as f64;
        for texel in &t {
            assert!(texel.iter().all(|v| (0.0..=1.0).contains(v)), "{texel:?}");
        }
        assert!((mean(0) - 0.5).abs() < 0.02, "clouds {}", mean(0));
        assert!((mean(1) - 0.5).abs() < 0.02, "bumps {}", mean(1));
        // Cells: some of every distance, the inside of a pit the rarer end.
        assert!((0.35..0.85).contains(&mean(2)), "cells {}", mean(2));
        let pits = t.iter().filter(|t| t[2] < 0.22).count() as f64 / t.len() as f64;
        assert!((0.005..0.2).contains(&pits), "pits {pits}");
        // Scratches: lines, not a wash - a good part of the volume has none.
        // (At this small size a sheet is four times as thick for its length
        // as at full size, where far more of the volume is clear.)
        let scratched = t.iter().filter(|t| t[3] > 0.2).count() as f64 / t.len() as f64;
        assert!((0.005..0.3).contains(&scratched), "scratched {scratched}");
        let clear = t.iter().filter(|t| t[3] < 0.02).count() as f64 / t.len() as f64;
        assert!(clear > 0.3, "clear {clear}");
    }

    #[test]
    fn a_smaller_size_keeps_the_average() {
        let side = 16;
        let t = texels(side);
        let h = halved(&t, side);
        assert_eq!(h.len(), 8 * 8 * 8);
        for c in 0..4 {
            let a = t.iter().map(|t| t[c] as f64).sum::<f64>() / t.len() as f64;
            let b = h.iter().map(|t| t[c] as f64).sum::<f64>() / h.len() as f64;
            assert!((a - b).abs() < 1e-4, "{c}: {a} {b}");
        }
    }

    #[test]
    fn every_size_is_there_down_to_one_texel() {
        let s = sizes();
        assert_eq!(s.len(), SIDE.trailing_zeros() as usize + 1);
        let mut side = SIDE;
        for level in &s {
            assert_eq!(level.len(), side * side * side * 4);
            side = (side / 2).max(1);
        }
    }
}
