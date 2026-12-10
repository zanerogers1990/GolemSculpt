//! Puts the vertices along the creases of an extracted surface exactly on them.
//!
//! Extraction places a cell's vertex where the planes of its edge crossings come nearest to
//! meeting. On a straight edge between two flat faces they meet, and the vertex is on the edge.
//! Where one of the faces curves (the bevel round a cone, the wall of a drilled hole) the planes
//! of one cell disagree a little, and the vertex settles a few hundredths of a cell off the flat
//! face: some high, some low, cell by cell. That is far too little to see as shape, but the
//! triangles next to the crease are tilted by it, by degrees, and smooth shading shows the edge
//! as a row of teeth.
//!
//! The field knows better than its crossings. Round each vertex whose triangles show a crease,
//! the field is read a quarter of a cell away along each axis, and each reading gives the face
//! nearest it as a plane. The vertex is moved to where those planes meet: on the crease, or on
//! the corner where three of them do.
//!
//! A mirrored build stays symmetric to the bit: a vertex is worked out once, on the positive
//! side of every mirror plane, and its twins take the reflection of that answer.

use std::collections::HashMap;

use glam::Vec3;
use rayon::prelude::*;
use sculpt_volume::{Surface, qef};

use crate::field::Field;

/// Triangles round a vertex whose normals are less aligned than this (cos 15 degrees) show a
/// crease there.
const CREASED: f32 = 0.966;
/// How far from the vertex the field is read, in cells.
const AWAY: f32 = 0.25;
/// The step the field's slope is read over, in cells.
const STEP: f32 = 0.02;
/// How near the surface a reading's plane must put its foot to be believed, in cells. A reading
/// taken astride a crease mixes two faces, and its plane is neither's: the foot is then off both.
const TRUE_FOOT: f32 = 0.003;
/// The furthest a vertex is moved, in cells. One further than this from where its planes meet was
/// not placed for that crease.
const FURTHEST: f32 = 0.15;
/// The solve's damping (see `sculpt_volume::qef`): next to none, the planes being exact.
const DAMPING: f32 = 0.001;
/// How far round a vertex the field is read at all, in cells: the readings, the steps their
/// slopes are taken over, and the feet of their planes. Only the pieces that matter within this
/// are asked (`Field::prune`), which is what keeps a build of hundreds of pieces quick.
const ROUND: f32 = 1.0;

/// Moves the vertices of `surface` that sit beside a crease of `field` on to it. `cell` is the
/// size of the cells the surface was extracted with. Once `cancel` says so the rest are left
/// where they are: the surface is then only part done, and the caller throws it away.
pub(crate) fn sharpen(surface: &mut Surface, field: &Field, cell: f32, cancel: &(dyn Fn() -> bool + Sync)) {
    let mirror = field.mirror();
    let positions = &surface.positions;
    // The vertices whose triangles do not all face one way.
    let mut facing = vec![Vec3::ZERO; positions.len()];
    let mut creased = vec![false; positions.len()];
    for t in surface.indices.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| positions[i as usize]);
        let Some(normal) = (b - a).cross(c - a).try_normalize() else { continue };
        for &v in t {
            let first = &mut facing[v as usize];
            if *first == Vec3::ZERO {
                *first = normal;
            } else if first.dot(normal) < CREASED {
                creased[v as usize] = true;
            }
        }
    }
    drop(facing);
    // Only the ones on the positive side of every mirror plane are worked out.
    let own_side = |p: Vec3| (0..3).all(|a| !mirror[a] || p[a] >= 0.0);
    let list: Vec<u32> = (0..positions.len() as u32).filter(|&v| creased[v as usize] && own_side(positions[v as usize])).collect();
    if list.is_empty() {
        return;
    }
    let moved: Vec<Option<Vec3>> = list
        .par_iter()
        .map(|&v| {
            if cancel() {
                return None;
            }
            let p = positions[v as usize];
            let mut to = on_crease(field, p, cell)?;
            // A vertex on a mirror plane stays on it.
            for a in (0..3).filter(|&a| mirror[a]) {
                if p[a] == 0.0 {
                    to[a] = 0.0;
                } else if to[a] < 0.0 {
                    return None;
                }
            }
            Some(to)
        })
        .collect();

    if mirror == [false; 3] {
        for (&v, to) in list.iter().zip(moved) {
            if let Some(to) = to {
                surface.positions[v as usize] = to;
            }
        }
        return;
    }
    // Every vertex takes the answer of the one it reflects on to: the one with the same
    // coordinates but for the signs along the mirrored axes.
    let bits = |p: Vec3| [0, 1, 2].map(|a| (if mirror[a] { p[a].abs() } else { p[a] } + 0.0).to_bits());
    let answers: HashMap<[u32; 3], Vec3> =
        list.iter().zip(moved).filter_map(|(&v, to)| Some((bits(positions[v as usize]), to?))).collect();
    if answers.is_empty() {
        return;
    }
    for p in surface.positions.iter_mut() {
        if let Some(&to) = answers.get(&bits(*p)) {
            let side = Vec3::from_array([0, 1, 2].map(|a| if mirror[a] && p[a] < 0.0 { -1.0 } else { 1.0 }));
            *p = to * side;
        }
    }
}

/// Where the faces of the field round `p` meet, if more than one does and it is near `p`.
fn on_crease(field: &Field, p: Vec3, cell: f32) -> Option<Vec3> {
    const WAYS: [Vec3; 6] = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z];
    // Readings at the corners of a tetrahedron give the field's value and slope at its middle.
    const CORNERS: [Vec3; 4] =
        [Vec3::new(1.0, -1.0, -1.0), Vec3::new(-1.0, -1.0, 1.0), Vec3::new(-1.0, 1.0, -1.0), Vec3::new(1.0, 1.0, 1.0)];
    let step = (cell * STEP).max(2.5e-5 * p.abs().max_element());
    let near = field.prune(&field.every_part(), crate::field::FAR, p, cell * ROUND);
    let distance = |q: Vec3| field.evaluate(&near.ops, near.start, q);
    let mut points = [Vec3::ZERO; 6];
    let mut normals = [Vec3::ZERO; 6];
    let mut count = 0;
    for way in WAYS {
        let from = p + way * (cell * AWAY);
        let read = CORNERS.map(|k| distance(from + k * step));
        let value = (read[0] + read[1] + read[2] + read[3]) * 0.25;
        let slope = (CORNERS[0] * read[0] + CORNERS[1] * read[1] + CORNERS[2] * read[2] + CORNERS[3] * read[3]) / (4.0 * step);
        let steepness = slope.length_squared();
        if !(steepness > 0.05) {
            continue;
        }
        // Down the slope to the face, and the plane of the face there.
        let foot = from - slope * (value / steepness);
        if foot.distance(p) > cell * (ROUND * 0.9) || distance(foot).abs() > cell * TRUE_FOOT {
            continue;
        }
        points[count] = (foot - p) / cell + 0.5;
        normals[count] = slope / steepness.sqrt();
        count += 1;
    }
    if count < 2 {
        return None;
    }
    let (local, rank) = qef::solve_damped(&points[..count], &normals[..count], qef::PLANAR_COSINE, DAMPING);
    let to = p + (local - 0.5) * cell;
    (rank >= 2 && to.is_finite() && to.distance(p) <= cell * FURTHEST).then_some(to)
}
