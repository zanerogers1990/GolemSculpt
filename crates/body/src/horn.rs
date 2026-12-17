use std::f32::consts::TAU;

use glam::{Vec2, Vec3};
use sculpt_geom::TriMesh;

pub const SIDES: usize = 24;
const RINGS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Profile {
    Round,
    Square,
    Diamond,
    Grooved,
}

impl Profile {
    pub const ALL: [Self; 4] = [Self::Round, Self::Square, Self::Diamond, Self::Grooved];
    pub const NAMES: [&str; 4] = ["Round", "Square", "Diamond", "Grooved"];

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    pub fn radii(self) -> [f32; SIDES] {
        std::array::from_fn(|side| {
            let a = angle(side);
            match self {
                Self::Round => 1.0,
                Self::Square => 1.0 / a.cos().abs().max(a.sin().abs()),
                Self::Diamond => 1.0 / (a.cos().abs() + a.sin().abs()),
                Self::Grooved => 0.80 + 0.20 * (6.0 * a).cos(),
            }
        })
    }
}

pub fn angle(side: usize) -> f32 {
    TAU * side as f32 / SIDES as f32
}

pub fn direction(side: usize) -> Vec2 {
    let a = angle(side);
    Vec2::new(a.cos(), a.sin())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Horn {
    pub profile: [f32; SIDES],
    pub length: f32,
    pub radius: f32,
    pub bend: f32,
    /// Base width retained at the tip, as a fraction.
    pub tip: f32,
    pub twist: f32,
}

impl Default for Horn {
    fn default() -> Self {
        Self {
            profile: Profile::Round.radii(),
            length: 0.34,
            radius: 0.046,
            bend: 52.0,
            tip: 0.04,
            twist: 0.0,
        }
    }
}

impl Horn {
    pub fn safe_bend(&self) -> f32 {
        let reach = self.radius * self.profile.iter().copied().fold(0.0, f32::max);
        (self.length / (reach * 1.2)).to_degrees()
    }

    /// Parallel frames along a planar arc, with the cross-section rotated
    /// around each tangent as it moves toward the tip.
    pub fn mesh(&self, base: Vec3, size: f32) -> TriMesh {
        let mut positions = Vec::with_capacity((RINGS + 1) * SIDES + 2);
        let limit = self.safe_bend();
        let bend = self.bend.clamp(-limit, limit).to_radians();
        let length = self.length * size;
        let mut tip_center = base;
        for row in 0..=RINGS {
            let t = row as f32 / RINGS as f32;
            let a = bend * t;
            let center = if bend.abs() < 1e-5 {
                base + Vec3::Y * (length * t)
            } else {
                base + Vec3::new(1.0 - a.cos(), a.sin(), 0.0) * (length / bend)
            };
            tip_center = center;
            let x = Vec3::new(a.cos(), -a.sin(), 0.0);
            let twist = self.twist.to_radians() * t;
            let radius = self.radius * size * (1.0 + (self.tip - 1.0) * t);
            for (side, spread) in self.profile.iter().enumerate() {
                let phi = angle(side) + twist;
                positions.push(center + (x * phi.cos() + Vec3::Z * phi.sin()) * (radius * spread));
            }
        }
        let bottom = positions.len() as u32;
        positions.extend([base, tip_center]);
        let top = bottom + 1;
        let ring = |row: usize, side: usize| (row * SIDES + side % SIDES) as u32;
        let mut indices = Vec::with_capacity((RINGS + 1) * SIDES * 6);
        for row in 0..RINGS {
            for side in 0..SIDES {
                let (a, b) = (ring(row, side), ring(row, side + 1));
                let (c, d) = (ring(row + 1, side), ring(row + 1, side + 1));
                indices.extend([a, c, b, b, c, d]);
            }
        }
        for side in 0..SIDES {
            indices.extend([bottom, ring(0, side), ring(0, side + 1)]);
            indices.extend([top, ring(RINGS, side + 1), ring(RINGS, side)]);
        }
        TriMesh::new(positions, indices)
    }
}
