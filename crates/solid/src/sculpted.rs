//! A sculpted object used as a shape: its signed distance sampled once onto a lattice in its own
//! frame, so it adds, cuts and blends like any simple shape and costs one lookup to read.
//!
//! The mesh is brought down to [`MAX_TRIANGLES`] first (what the lattice can show anyway), centred
//! on its box, and kept, so a file can carry it and build the lattice again. A piece names its
//! sculpt by [`Sculpted::key`], a hash of that mesh; the [`Build`](crate::Build) keeps the sculpts
//! its pieces use alive, and a register of every live one lets a piece be read on its own (a ghost,
//! a pick) without its build at hand.
//!
//! Between samples the distance is trilinear, which can change up to √3 times as fast as distance
//! does: [`RATE`]. Further than [`REACH`] of the longest side from the surface it reads as no
//! further than that, which changes nothing a join or a cut can see and keeps the sampling quick.

use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use glam::Vec3;
use sculpt_geom::Aabb;
use sculpt_volume::{Grid, TriangleBvh};

/// Most triangles a sculpt keeps.
pub const MAX_TRIANGLES: usize = 60_000;
/// Samples across the sculpt's longest side.
const SAMPLES: f32 = 112.0;
/// Furthest from its surface a sculpt's distance reads, as a share of its longest side.
const REACH: f32 = 0.25;
/// How much faster than distance a sculpt's sampled distance can change.
pub const RATE: f32 = 1.732_050_8;

pub struct Sculpted {
    key: u64,
    /// The mesh, centred on its box.
    positions: Vec<Vec3>,
    indices: Vec<u32>,
    /// Half the size of its box.
    half: Vec3,
    /// Where sample (0, 0, 0) is, and the step between samples.
    origin: Vec3,
    cell: f32,
    n: [usize; 3],
    values: Vec<f32>,
}

impl fmt::Debug for Sculpted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sculpted({:016x}, {} triangles)", self.key, self.indices.len() / 3)
    }
}

impl PartialEq for Sculpted {
    fn eq(&self, other: &Sculpted) -> bool {
        self.key == other.key
    }
}

fn register() -> &'static Mutex<HashMap<u64, Weak<Sculpted>>> {
    static REGISTER: OnceLock<Mutex<HashMap<u64, Weak<Sculpted>>>> = OnceLock::new();
    REGISTER.get_or_init(Default::default)
}

/// The live sculpt with this key, if anything still holds it.
pub fn find(key: u64) -> Option<Arc<Sculpted>> {
    register().lock().ok()?.get(&key)?.upgrade()
}

impl Sculpted {
    /// A sculpt from a mesh, anywhere and any size: the middle of its box becomes the shape's
    /// middle (`centre` answers where that was). Slow for a big mesh (it is brought down to
    /// [`MAX_TRIANGLES`] first): make it off the interface thread.
    pub fn from_mesh(positions: &[Vec3], indices: &[u32]) -> Result<(Arc<Sculpted>, Vec3), String> {
        if indices.len() < 12 || indices.len() % 3 != 0 || indices.iter().any(|&i| i as usize >= positions.len()) {
            return Err("That object has no solid to use as a shape.".into());
        }
        if positions.iter().any(|p| !p.is_finite()) {
            return Err("That object has broken points: try Remesh on it first.".into());
        }
        let small;
        let (positions, indices) = if indices.len() / 3 > MAX_TRIANGLES {
            small = sculpt_geom::decimate(positions, indices, None, &[], MAX_TRIANGLES, &mut |_| true).ok_or("That object could not be brought down to a shape's size.")?;
            (&small.positions[..], &small.indices[..])
        } else {
            (positions, indices)
        };
        let bounds = Aabb::of(positions);
        let centre = (bounds.min + bounds.max) * 0.5;
        let centred: Vec<Vec3> = positions.iter().map(|&p| p - centre).collect();
        Ok((Sculpted::build(centred, indices.to_vec())?, centre))
    }

    /// The sculpt a file kept (its mesh as [`Sculpted::bytes`] wrote it).
    pub fn from_bytes(bytes: &[u8]) -> Result<Arc<Sculpted>, String> {
        let bad = || "A sculpt shape in this file is damaged.".to_owned();
        let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(bad);
        let (vertices, corners) = (word(0)? as usize, word(4)? as usize);
        if vertices > 4 * MAX_TRIANGLES || corners > 3 * MAX_TRIANGLES || bytes.len() != 8 + vertices * 12 + corners * 4 {
            return Err(bad());
        }
        let positions: Vec<Vec3> = (0..vertices)
            .map(|v| {
                let at = 8 + v * 12;
                Ok(Vec3::new(f32::from_bits(word(at)?), f32::from_bits(word(at + 4)?), f32::from_bits(word(at + 8)?)))
            })
            .collect::<Result<_, String>>()?;
        let indices: Vec<u32> = (0..corners).map(|i| word(8 + vertices * 12 + i * 4)).collect::<Result<_, String>>()?;
        if indices.len() < 12 || indices.len() % 3 != 0 || indices.iter().any(|&i| i as usize >= vertices) || positions.iter().any(|p| !p.is_finite()) {
            return Err(bad());
        }
        Sculpted::build(positions, indices)
    }

    /// The mesh, for a file: the vertex and corner counts, the vertices, the corners, little end
    /// first.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + self.positions.len() * 12 + self.indices.len() * 4);
        out.extend_from_slice(&(self.positions.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.indices.len() as u32).to_le_bytes());
        for p in &self.positions {
            for v in p.to_array() {
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
        }
        for i in &self.indices {
            out.extend_from_slice(&i.to_le_bytes());
        }
        out
    }

    fn build(positions: Vec<Vec3>, indices: Vec<u32>) -> Result<Arc<Sculpted>, String> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for p in &positions {
            p.to_array().map(f32::to_bits).hash(&mut hasher);
        }
        indices.hash(&mut hasher);
        let key = hasher.finish().max(1);
        if let Some(live) = find(key) {
            return Ok(live);
        }
        let bounds = Aabb::of(&positions);
        let longest = bounds.size().max_element();
        if !(longest > 0.0 && longest.is_finite()) {
            return Err("That object is too small to use as a shape.".into());
        }
        let half = (bounds.size() * 0.5).max(Vec3::splat(longest * 1e-3));
        let cell = longest / SAMPLES;
        let grid = Grid::covering(&bounds, cell)?;
        // Inside or out from the exact scan; how far from the nearest triangle, up to the reach.
        let signs = sculpt_volume::sdf::sample_mesh(&positions, &indices, &grid)?;
        let bvh = TriangleBvh::build(&positions, &indices);
        let reach = longest * REACH;
        let [nx, ny, _] = grid.n;
        use rayon::prelude::*;
        let values: Vec<f32> = signs
            .par_iter()
            .enumerate()
            .with_min_len(1024)
            .map(|(s, sign)| {
                let p = grid.position(s % nx, s / nx % ny, s / (nx * ny));
                let d = bvh.closest_within(p, reach).map_or(reach, |c| c.distance()).min(reach);
                if *sign < 0.0 { -d } else { d }
            })
            .collect();
        let sculpted = Arc::new(Sculpted { key, positions, indices, half, origin: grid.position(0, 0, 0), cell, n: grid.n, values });
        if let Ok(mut live) = register().lock() {
            live.retain(|_, weak| weak.strong_count() > 0);
            live.insert(key, Arc::downgrade(&sculpted));
        }
        Ok(sculpted)
    }

    pub fn key(&self) -> u64 {
        self.key
    }

    /// Half the size of its box, which is centred on its own origin.
    pub fn half(&self) -> Vec3 {
        self.half
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Signed distance from `p` (in its own frame) to its surface, negative inside: sampled, so true
    /// to within a fraction of a sample near the surface, and never more than [`REACH`] of its
    /// longest side. Outside its lattice, the distance to the lattice is added.
    #[inline]
    pub fn distance(&self, p: Vec3) -> f32 {
        let g = (p - self.origin) / self.cell;
        let top = Vec3::new(self.n[0] as f32 - 1.0, self.n[1] as f32 - 1.0, self.n[2] as f32 - 1.0);
        let c = g.clamp(Vec3::ZERO, top);
        let beyond = (g - c).length() * self.cell;
        let i = c.floor().min(top - Vec3::ONE).max(Vec3::ZERO);
        let t = c - i;
        let (i, j, k) = (i.x as usize, i.y as usize, i.z as usize);
        let (nx, nxy) = (self.n[0], self.n[0] * self.n[1]);
        let at = i + j * nx + k * nxy;
        let v = &self.values;
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let x00 = lerp(v[at], v[at + 1], t.x);
        let x10 = lerp(v[at + nx], v[at + nx + 1], t.x);
        let x01 = lerp(v[at + nxy], v[at + nxy + 1], t.x);
        let x11 = lerp(v[at + nx + nxy], v[at + nx + nxy + 1], t.x);
        lerp(lerp(x00, x10, t.y), lerp(x01, x11, t.y), t.z) + beyond
    }

    /// The mesh, centred: vertices and corners.
    pub fn mesh(&self) -> (&[Vec3], &[u32]) {
        (&self.positions, &self.indices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed box mesh of half sizes `h` round `at`.
    pub(crate) fn box_mesh(h: Vec3, at: Vec3) -> (Vec<Vec3>, Vec<u32>) {
        let positions: Vec<Vec3> = (0..8).map(|c| at + Vec3::new(if c & 1 == 0 { -h.x } else { h.x }, if c & 2 == 0 { -h.y } else { h.y }, if c & 4 == 0 { -h.z } else { h.z })).collect();
        let indices = vec![
            0, 2, 1, 1, 2, 3, // -z
            4, 5, 6, 5, 7, 6, // +z
            0, 1, 4, 1, 5, 4, // -y
            2, 6, 3, 3, 6, 7, // +y
            0, 4, 2, 2, 4, 6, // -x
            1, 3, 5, 3, 7, 5, // +x
        ];
        (positions, indices)
    }

    #[test]
    fn a_box_mesh_reads_as_a_box_and_comes_back_from_its_bytes() {
        let (positions, indices) = box_mesh(Vec3::new(0.5, 0.3, 0.2), Vec3::new(3.0, 1.0, -2.0));
        let (sculpt, centre) = Sculpted::from_mesh(&positions, &indices).unwrap();
        assert!(centre.distance(Vec3::new(3.0, 1.0, -2.0)) < 1e-5);
        assert!((sculpt.half() - Vec3::new(0.5, 0.3, 0.2)).length() < 1e-5);
        let cell = 1.0 / SAMPLES;
        assert!(sculpt.distance(Vec3::ZERO) < -0.15, "inside: {}", sculpt.distance(Vec3::ZERO));
        assert!(sculpt.distance(Vec3::new(0.5, 0.0, 0.0)).abs() < cell, "on its face");
        assert!((sculpt.distance(Vec3::new(0.7, 0.0, 0.0)) - 0.2).abs() < cell, "beside it");
        assert!(sculpt.distance(Vec3::new(9.0, 0.0, 0.0)) > 1.0, "far off its lattice");
        let again = Sculpted::from_bytes(&sculpt.bytes()).unwrap();
        assert!(Arc::ptr_eq(&again, &sculpt), "the same mesh is the same live sculpt");
        assert_eq!(find(sculpt.key()).map(|s| s.key()), Some(sculpt.key()));
        assert!(Sculpted::from_bytes(&sculpt.bytes()[..30]).is_err());
    }

    #[test]
    fn a_sculpt_piece_stretches_turns_and_joins_like_any_shape() {
        use crate::{Build, Field, Kind, Mode, Piece};
        let (positions, indices) = box_mesh(Vec3::new(0.5, 0.5, 0.5), Vec3::ZERO);
        let (sculpt, _) = Sculpted::from_mesh(&positions, &indices).unwrap();
        let mut piece = Piece::new(Kind::Sculpt);
        piece.sculpt = sculpt.key();
        piece.half = Vec3::new(1.0, 0.25, 0.5);
        piece.blend = 0.0;
        let mut hole = Piece::new(Kind::Ball).sized(Vec3::splat(0.2)).at(Vec3::new(1.0, 0.0, 0.0));
        hole.mode = Mode::Cut;
        hole.blend = 0.0;
        let build = Build { pieces: vec![piece, hole], sculpts: vec![sculpt.clone()], ..Build::default() };
        let field = Field::new(&build);
        let cell = 2.0 / SAMPLES;
        assert!(field.distance(Vec3::new(0.0, 0.25, 0.0)).abs() < cell, "its top, squeezed");
        assert!(field.distance(Vec3::new(0.0, 0.0, 0.5)).abs() < cell, "its front");
        assert!(field.distance(Vec3::new(0.9, 0.0, 0.0)) > 0.0, "the cut took its end");
        assert!(field.distance(Vec3::new(0.5, 0.0, 0.0)) < 0.0);
        // Pruning agrees with the whole field.
        let mut seed = 99u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        };
        for _ in 0..300 {
            let c = Vec3::new(next(), next(), next()) * 1.3;
            let r = next().abs() * 0.3;
            let pruned = field.prune(&field.every_part(), crate::field::FAR, c, r);
            let q = c + Vec3::new(next(), next(), next()).normalize_or_zero() * r * 0.9;
            assert!((field.evaluate(&pruned.ops, pruned.start, q) - field.distance(q)).abs() < 1e-4, "at {q}");
        }
        // And it makes a mesh.
        let surface = build.mesh(0.05).unwrap();
        assert!(surface.triangle_count() > 100);
        // Without its sculpt held anywhere, the piece is nothing.
        drop((build, field, sculpt));
        assert!(find(piece.sculpt).is_none());
        assert!(Field::new(&Build::new().with(piece)).distance(Vec3::ZERO) > 1.0);
    }

    #[test]
    fn a_sculpt_changes_no_faster_than_its_rate() {
        let (positions, indices) = box_mesh(Vec3::new(0.5, 0.3, 0.2), Vec3::ZERO);
        let (sculpt, _) = Sculpted::from_mesh(&positions, &indices).unwrap();
        let mut seed = 12345u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        };
        for _ in 0..2000 {
            let a = Vec3::new(next(), next(), next()) * 0.9;
            let b = a + Vec3::new(next(), next(), next()) * 0.05;
            let rate = (sculpt.distance(a) - sculpt.distance(b)).abs() / a.distance(b).max(1e-9);
            assert!(rate <= RATE + 1e-3, "{rate} between {a} and {b}");
        }
    }
}
