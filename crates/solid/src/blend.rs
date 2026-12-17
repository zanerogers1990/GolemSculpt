//! Blends a build into a sculpt, rebuilding only the part of the sculpt the shapes change.
//!
//! Rebuilding a whole sculpt on a lattice to add a horn to it would cost every stroke of detail
//! the lattice is too coarse for. Here the sculpt's own triangles stay exactly as they are
//! wherever no shape reaches:
//!
//!  1. The triangles the shapes change are found with the field's own pruning ([`Field::alters`]).
//!  2. The changed surface is built as a patch, from the field of the build over the sculpt
//!     ([`Field::over`]) worked out only round those triangles and the shapes
//!     ([`Field::zoned`]), with cells about as fine as the sculpt is there.
//!  3. A little way past the changed triangles, where patch and sculpt are still the same
//!     surface, both are cut along the same line: the sculpt keeps what is beyond it, the patch
//!     what is within. The line is a distance from the sculpt's triangles that are far from
//!     every change, so it runs smoothly whatever the triangles on either side look like, and
//!     what the sculpt keeps is never a sliver too thin for its own triangles to show, however
//!     many changed places lie close together.
//!  4. The two cut edges, one cell apart, are sewn together with a strip of triangles.
//!  5. Where the patch only rebuilt the sculpt's surface without changing it (the band next to
//!     the seam), it is rounded as the sculpt is shaded: built finer than the sculpt, it would
//!     otherwise show each of the sculpt's flat triangles, a faceted halo round every shape.
//!
//! If the cut edges do not pair up (a sculpt folded thinner than a cell, say) the cut is tried a
//! little further out, and failing that the whole object is rebuilt on a lattice after all, which
//! the result says.

use std::collections::HashMap;
use std::sync::Arc;

use glam::Vec3;
use rayon::prelude::*;
use sculpt_geom::{Aabb, edge_census};
use sculpt_volume::TriangleBvh;

use crate::base::{Base, box_distance};
use crate::field::{FAR, Field};
use crate::lattice::STOPPED;
use crate::mesh::{part_surface, surface_of_with};
use crate::model::Build;

/// A sculpt with a build blended into it.
#[derive(Debug)]
pub struct Blended {
    pub positions: Vec<Vec3>,
    pub indices: Vec<u32>,
    /// For each vertex, which vertex of the sculpt it is, or `u32::MAX` for a new one. The
    /// sculpt's own come first, in the order the sculpt had them.
    pub own: Vec<u32>,
    /// How many of the sculpt's own triangles are in it exactly as they were: the first so many.
    pub kept: usize,
    /// The size of the cells the new surface was built with.
    pub cell: f32,
    /// The whole object had to be rebuilt: nothing of the sculpt is in it as it was.
    pub whole: bool,
}

impl Blended {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// What is said when no shape changes the sculpt anywhere.
pub const UNTOUCHED: &str = "No shape touches it: move a shape so that it overlaps, and blend again.";
/// What is said when the shapes take the whole sculpt away.
pub const NOTHING_LEFT: &str = "Nothing would be left of it: the shapes cut all of it away.";
/// What is said of a sculpt that is not a closed surface.
pub const OPEN: &str = "It has open edges, so its inside cannot be told from its outside. Remesh it first, then blend.";

// All in cells of the patch.
/// How near a triangle something must change for the triangle to count as changed.
const MARGIN: f32 = 1.0;
/// How near the sculpt's surface a vertex of the patch counts as lying on it.
const ON_SCULPT: f32 = 0.5;
/// How far past the changed triangles the cut runs at the least, and how much further each time
/// it is tried again.
const CUT_AT: f32 = 3.0;
const FURTHER: f32 = 1.75;
/// How far the cut runs from the sculpt's triangles that are far from every change: what the
/// sculpt keeps is rounded off by this much (one more each time it is tried again).
const ROUND: f32 = 3.0;
/// A triangle of the sculpt with a side longer than this, where a cut might run, is rebuilt
/// whole: a cut across it would be nowhere near where its corners say.
const LARGE: f32 = 8.0;
/// The width of the strip between the sculpt's cut edge and the patch's.
const GAP: f32 = 1.0;
/// How far past the patch's cut edge the patch is built, so that edge is nowhere near its wall.
const BEYOND: f32 = 2.5;
/// How far outside the shapes, past their joins' reach, the patch is built.
const PAST_PARTS: f32 = 2.5;
/// How near a triangle of the sculpt a vertex of the patch counts as rebuilt from it; how far
/// from any change such a vertex is rounded in full (from none at all a third as far); and how
/// far towards the surface the sculpt's shading suggests it goes.
const ON_FACET: f32 = 0.75;
const UNCHANGED: f32 = 3.0;
const ROUNDING: f32 = 0.75;
/// How near a wall of the zone a vertex of the patch counts as part of that wall, and how deep
/// inside the true surface: no vertex of the true surface is so far from it.
const WALL: f32 = 0.5;
const DEEP: f32 = 2.0;
/// How many times the cut is tried before the whole object is rebuilt.
const TRIES: usize = 3;

/// The new surface is never coarser than the sculpt is where it changes, and at most this many
/// times finer, however fine the shapes ask to be.
const FINER: f32 = 4.0;
/// About the most triangles a patch may come to, and the most cells along its longest side.
const MOST_TRIANGLES: f32 = 4.0e6;
const MOST_CELLS: f32 = 960.0;
/// A cut edge with no partner is simply closed if it is no longer than this many vertices and
/// cells round.
const SMALL_LOOP: usize = 16;
const SMALL_ROUND: f32 = 10.0;

/// Blends `build` into the sculpt whose closed mesh is `positions` and `indices`, in the build's
/// space. `detail` is how many cells across the shapes' longest side the new surface is asked to
/// be made with, as the build's own detail is; it is made as fine as the sculpt is where it
/// changes, or up to four times finer if the shapes ask for that, and never coarser than the
/// whole of it built afresh with that detail would be. `cancel` is asked from several threads;
/// once it says so the work stops with an `Err`.
pub fn blend_into(build: &Build, positions: &[Vec3], indices: &[u32], detail: f32, cancel: &(dyn Fn() -> bool + Sync)) -> Result<Blended, String> {
    let indices = &indices[..indices.len() - indices.len() % 3];
    if indices.len() < 12 || positions.is_empty() {
        return Err("There is no sculpt to blend into.".into());
    }
    if indices.iter().any(|&i| i as usize >= positions.len()) || positions.iter().any(|p| !p.is_finite()) {
        return Err("The sculpt's mesh is damaged. Remesh it first, then blend.".into());
    }
    if !edge_census(positions.len(), indices).is_closed() {
        return Err(OPEN.into());
    }
    let base = Arc::new(Base::new(positions, indices));
    let field = Field::over(build, base.clone());
    if field.piece_count() == 0 {
        return Err("There is nothing to blend in yet: add a shape.".into());
    }
    // No shape comes anywhere near.
    let (pieces, _) = field.piece_boxes();
    if pieces.is_empty() {
        return Err(UNTOUCHED.into());
    }
    let cell = pieces.size().max_element() / detail.max(4.0);
    if !(cell.is_finite() && cell > 0.0) {
        return Err("The detail is not a size that can be built.".into());
    }
    // The cells Done would build sculpt and shapes together with.
    let whole = field.bounds().size().max_element() / detail.max(4.0);
    blend_at(build, &base, &field, positions, indices, cell, whole, cancel)
}

/// [`blend_into`], asked for cells of a size rather than a number of them: `cell` for the
/// shapes, and `whole`, which the cells are never coarser than.
#[allow(clippy::too_many_arguments)]
fn blend_at(build: &Build, base: &Arc<Base>, field: &Field, positions: &[Vec3], indices: &[u32], cell: f32, whole: f32, cancel: &(dyn Fn() -> bool + Sync)) -> Result<Blended, String> {
    let stopped = || -> Result<(), String> { if cancel() { Err(STOPPED.into()) } else { Ok(()) } };
    let mut changed = changed_triangles(field, positions, indices, cell * MARGIN, cancel);
    stopped()?;
    if !changed.iter().any(|&c| c) {
        return Err(UNTOUCHED.into());
    }
    // As fine as the sculpt is where it changes, finer if the shapes ask (but not without
    // end); a sculpt of a few great triangles is no reason to build the shapes coarsely, so
    // never coarser than the whole built afresh would be; and no finer than the patch can
    // afford.
    let (edge, area) = size_of(positions, indices, &changed);
    let (pieces, piece_area) = field.piece_boxes();
    let fine = cell.clamp(edge / FINER, edge).min(whole.max(cell));
    let reach = field.reach();
    let furthest = CUT_AT + FURTHER * (TRIES - 1) as f32 + ROUND + (TRIES - 1) as f32;
    // The seam is laid out in steps the sculpt's own triangles can show: the cells, unless
    // those are finer than a quarter of its triangles.
    let step_of = |h: f32| h.max(edge / FINER);
    // The coarsest the cells must be for a patch of `changed`, whose area is `area`, with the
    // seam round it.
    let needs = |h: f32, changed: &[bool], area: f32| {
        let step = step_of(h);
        let most_out = (furthest + LARGE) * step + (BEYOND + PAST_PARTS) * h + reach;
        let extent = Aabb::union(near_box(positions, indices, changed), pieces).expanded(most_out).size().max_element();
        let ringed = (area.sqrt() + (2.0 * furthest + LARGE) * step).powi(2);
        (2.0 * (ringed.max(area * 2.0) + piece_area) / MOST_TRIANGLES).sqrt().max(extent / MOST_CELLS)
    };
    let h = fine.max(needs(fine, &changed, area));
    if (h - cell).abs() > cell * 0.01 {
        // What counts as changed is measured in the cells the patch is really made with.
        changed = changed_triangles(field, positions, indices, h * MARGIN, cancel);
        stopped()?;
        if !changed.iter().any(|&c| c) {
            return Err(UNTOUCHED.into());
        }
    }
    // Triangles too large to cut cleanly, where a cut might run, are rebuilt whole; if that is
    // a great deal more to build, the cells grow to afford it.
    let mut h = h;
    if take_large(positions, indices, &mut changed, LARGE * step_of(h), furthest * step_of(h)) {
        let (_, area) = size_of(positions, indices, &changed);
        h = h.max(needs(h, &changed, area));
    }
    let step = step_of(h);
    stopped()?;
    let near: Vec<u32> = indices.chunks_exact(3).zip(&changed).filter(|(_, c)| **c).flat_map(|(t, _)| t.iter().copied()).collect();
    let near = Arc::new(TriangleBvh::build(positions, &near));
    let normals = vertex_normals(positions, indices);

    for attempt in 0..TRIES {
        if let Some(mut blended) = locally(build, base, positions, indices, &normals, &near, h, step, attempt, cancel)? {
            // With none of its own triangles left it is rebuilt whole, whichever way.
            blended.whole = blended.kept == 0;
            return Ok(blended);
        }
        stopped()?;
    }
    // The whole of it, then, no finer than a lattice over all of it can be.
    let cell = h.max(field.bounds().size().max_element() / MOST_CELLS);
    let surface = surface_of_with(field, cell, cancel)?;
    let own = vec![u32::MAX; surface.positions.len()];
    Ok(Blended { positions: surface.positions, indices: surface.indices, own, kept: 0, cell, whole: true })
}

/// Which triangles of the sculpt the build changes something within `margin` of.
fn changed_triangles(field: &Field, positions: &[Vec3], indices: &[u32], margin: f32, cancel: &(dyn Fn() -> bool + Sync)) -> Vec<bool> {
    let count = indices.len() / 3;
    // A triangle as a ball: its middle, and how far its corners are from it.
    let ball = |t: usize| {
        let [a, b, c] = [0, 1, 2].map(|k| positions[indices[t * 3 + k] as usize]);
        let middle = (a + b + c) / 3.0;
        (middle, middle.distance(a).max(middle.distance(b)).max(middle.distance(c)))
    };
    let mut changed = vec![false; count];
    let reaches = field.changed_box();
    let all = Aabb::of(positions);
    let region = match reaches {
        Some(reaches) => Aabb::new(reaches.min.max(all.min), reaches.max.min(all.max)),
        None => all,
    };
    if region.is_empty() {
        return changed;
    }
    // The triangles sorted into boxes, so the pieces a box of them needs are found once.
    const SIDE: usize = 24;
    let region = region.expanded(margin);
    let size = (region.size().max_element() / SIDE as f32).max(1e-20);
    let dims = [0, 1, 2].map(|a| ((region.size()[a] / size).ceil() as usize).clamp(1, SIDE));
    let mut boxes: Vec<Vec<u32>> = vec![Vec::new(); dims[0] * dims[1] * dims[2]];
    for t in 0..count {
        let (middle, radius) = ball(t);
        if reaches.is_some_and(|reaches| box_distance(middle, &reaches) > radius + margin) {
            continue;
        }
        let at = [0, 1, 2].map(|a| (((middle[a] - region.min[a]) / size) as usize).min(dims[a] - 1));
        boxes[at[0] + dims[0] * (at[1] + dims[1] * at[2])].push(t as u32);
    }
    let everything = field.every_part();
    let found: Vec<Vec<u32>> = boxes
        .par_iter()
        .enumerate()
        .map(|(index, list)| {
            if list.is_empty() || cancel() {
                return Vec::new();
            }
            let at = [index % dims[0], index / dims[0] % dims[1], index / (dims[0] * dims[1])];
            let centre = region.min + Vec3::from_array(at.map(|a| a as f32 + 0.5)) * size;
            let radius = list.iter().map(|&t| ball(t as usize)).map(|(middle, radius)| centre.distance(middle) + radius).fold(0.0f32, f32::max);
            let needed = field.prune(&everything, FAR, centre, (radius + margin) * 1.001);
            if field.only_base(&needed.ops) {
                return Vec::new();
            }
            let touched = |&t: &u32| {
                let (middle, radius) = ball(t as usize);
                field.alters_from(&needed.ops, needed.start, middle, radius + margin)
            };
            list.iter().copied().filter(touched).collect()
        })
        .collect();
    for t in found.into_iter().flatten() {
        changed[t as usize] = true;
    }
    changed
}

/// The usual length of an edge of the changed triangles, and their area.
fn size_of(positions: &[Vec3], indices: &[u32], changed: &[bool]) -> (f32, f32) {
    let (mut lengths, mut area) = (Vec::new(), 0.0f64);
    for (t, _) in indices.chunks_exact(3).zip(changed).filter(|(_, c)| **c) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| positions[i as usize]);
        lengths.push((a.distance(b) + b.distance(c) + c.distance(a)) / 3.0);
        area += (b - a).cross(c - a).length() as f64 * 0.5;
    }
    let middle = lengths.len() / 2;
    let (_, edge, _) = lengths.select_nth_unstable_by(middle, f32::total_cmp);
    (*edge, area as f32)
}

fn near_box(positions: &[Vec3], indices: &[u32], changed: &[bool]) -> Aabb {
    let mut all = Aabb::EMPTY;
    for (t, _) in indices.chunks_exact(3).zip(changed).filter(|(_, c)| **c) {
        t.iter().for_each(|&i| all.grow(positions[i as usize]));
    }
    all
}

/// The triangles too large to be cut cleanly that stand where a cut might run, taken as changed
/// as well: they are rebuilt whole. `changed` grows; true if it did.
fn take_large(positions: &[Vec3], indices: &[u32], changed: &mut [bool], large: f32, within: f32) -> bool {
    let longest = |t: &[u32]| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| positions[i as usize]);
        a.distance(b).max(b.distance(c)).max(c.distance(a))
    };
    let candidates: Vec<u32> = (0..indices.len() as u32 / 3).filter(|&t| !changed[t as usize] && longest(&indices[t as usize * 3..t as usize * 3 + 3]) > large).collect();
    if candidates.is_empty() {
        return false;
    }
    let mut left = candidates;
    let mut grew = false;
    // What is taken brings the cut nearer to others: round and round until none is left near.
    for _ in 0..12 {
        let near: Vec<u32> = indices.chunks_exact(3).zip(changed.iter()).filter(|(_, c)| **c).flat_map(|(t, _)| t.iter().copied()).collect();
        let near = TriangleBvh::build(positions, &near);
        let (taken, rest): (Vec<u32>, Vec<u32>) =
            left.par_iter().partition(|&&t| indices[t as usize * 3..t as usize * 3 + 3].iter().any(|&v| near.closest_within(positions[v as usize], within).is_some()));
        if taken.is_empty() {
            break;
        }
        taken.iter().for_each(|&t| changed[t as usize] = true);
        grew = true;
        left = rest;
    }
    grew
}

/// The blend at one try, or `None` if the cut edges of sculpt and patch do not pair up.
///
/// The sculpt keeps the triangles that are far from everything that changes, every corner of
/// them, and what lies within `round` of those: so what it keeps is nowhere thinner than its own
/// triangles, and comes nowhere to a point, however the changed places lie. The patch has the
/// rest. Both are measured from those same far triangles, half the gap to either side of
/// `round`, so the two cut edges run side by side. The patch is built with cells of `h`; the
/// seam is laid out in steps of `step`.
#[allow(clippy::too_many_arguments)]
fn locally(
    build: &Build,
    base: &Arc<Base>,
    positions: &[Vec3],
    indices: &[u32],
    normals: &[Vec3],
    near: &Arc<TriangleBvh>,
    h: f32,
    step: f32,
    attempt: usize,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Option<Blended>, String> {
    let gap = GAP * step;
    let round = (ROUND + attempt as f32) * step;
    let far_at = (CUT_AT + FURTHER * attempt as f32) * step + round;
    let large = LARGE * step;
    // Past this far from what changes, all the sculpt there is far.
    let surely = far_at + 2.0 * round + large;
    let search = surely + 2.0 * round + large;
    // How far each vertex of the sculpt is from what changes, as far as anyone needs to know it.
    let off: Vec<f32> = positions.par_iter().map(|&p| near.closest_within(p, search).map_or(search, |nearest| nearest.distance())).collect();
    let is_far: Vec<bool> = indices.par_chunks_exact(3).map(|t| t.iter().all(|&v| off[v as usize] >= far_at)).collect();
    let mut on_far = vec![false; positions.len()];
    // How far past `far_at` the triangles that are not far reach: the patch must cover them.
    let mut spill = 0.0f32;
    for (t, &far) in indices.chunks_exact(3).zip(&is_far) {
        for &v in t {
            if far {
                on_far[v as usize] = true;
            } else {
                spill = spill.max(off[v as usize] - far_at);
            }
        }
    }
    // The far triangles any point that needs to can be near.
    let band: Vec<u32> = indices
        .par_chunks_exact(3)
        .zip(&is_far)
        .filter(|(t, far)| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| positions[i as usize]);
            let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
            let least = off[t[0] as usize].min(off[t[1] as usize]).min(off[t[2] as usize]);
            **far && least - longest < surely + 2.0 * round
        })
        .flat_map_iter(|(t, _)| t.iter().copied())
        .collect();
    let far = TriangleBvh::build(positions, &band);
    // How far `p`, which is `off` from what changes, is from the far triangles: up to `most`.
    let from_far = |p: Vec3, off: f32, most: f32| {
        let tree = if off < surely { &far } else { base.tree() };
        tree.closest_within(p, most).map_or(most, |nearest| nearest.distance())
    };
    if cancel() {
        return Err(STOPPED.into());
    }

    // The sculpt keeps what is within `round` of its far triangles, less half the gap. Its
    // triangles are cut where their sides say, so each corner knows how far it truly is.
    let side: Vec<f32> = (0..positions.len()).into_par_iter().map(|v| round - gap * 0.5 - if on_far[v] { 0.0 } else { from_far(positions[v], off[v], search) }).collect();
    let sculpt_vertices = positions.len();
    let mut out: Vec<Vec3> = positions.to_vec();
    let sculpt = cut(&mut out, indices, &side, 0, gap * 0.2);
    if cancel() {
        return Err(STOPPED.into());
    }

    // The patch keeps what is further than that from them, by half the gap again; and whatever
    // nearer is no part of the sculpt's old surface nor of the zone's wall: a shape that hangs
    // just over the sculpt without touching it.
    let plain = Field::over(build, base.clone());
    let part_reach = plain.reach() + PAST_PARTS * h;
    let field = Field::over(build, base.clone()).zoned(near.clone(), far_at + spill + BEYOND * h, part_reach);
    let patch = part_surface(&field, h, cancel)?;
    let mut indices_out = sculpt.indices;
    let mut rim = Vec::new();
    let patch_from = out.len();
    if let Some(patch) = patch {
        let further = |p: Vec3| from_far(p, near.closest_within(p, search).map_or(search, |nearest| nearest.distance()), 2.0 * round) - (round + gap * 0.5);
        let side = patch_sides(&patch.positions, &patch.indices, &field, &plain, base, &further, h);
        if cancel() {
            return Err(STOPPED.into());
        }
        let first = out.len() as u32;
        out.extend_from_slice(&patch.positions);
        let kept = cut(&mut out, &patch.indices, &side, first, gap * 0.2);
        indices_out.extend(kept.indices);
        rim = kept.rim;
    }
    let (Some(ours), Some(theirs)) = (loops(&sculpt.rim), loops(&rim)) else { return Ok(None) };
    let new_from = sculpt.whole * 3;
    if !sew(&mut out, &mut indices_out, &ours, &theirs, step) {
        return Ok(None);
    }
    if cancel() {
        return Err(STOPPED.into());
    }
    // Everything new is wound one way, and the whole is closed.
    if !wound_once(&indices_out[new_from..]) || !edge_census(out.len(), &indices_out).is_closed() {
        return Ok(None);
    }
    if indices_out.is_empty() {
        return Err(NOTHING_LEFT.into());
    }
    // What the patch rebuilt of the sculpt's surface without changing it is rounded as the
    // sculpt is shaded; less and less towards where a shape changes something.
    let rounded: Vec<Vec3> = out[patch_from..]
        .par_iter()
        .map(|&p| {
            let Some(nearest) = base.tree().closest_within(p, ON_FACET * h) else { return p };
            let sure = (1..=3).filter(|&third| !plain.alters(p, UNCHANGED * h * third as f32 / 3.0)).count() as f32 / 3.0;
            if sure == 0.0 {
                return p;
            }
            p + as_shaded(positions, indices, normals, nearest.triangle, nearest.point) * sure
        })
        .collect();
    out[patch_from..].copy_from_slice(&rounded);
    let (positions, indices, mut own) = packed(out, indices_out);
    own.iter_mut().filter(|v| **v as usize >= sculpt_vertices).for_each(|v| *v = u32::MAX);
    Ok(Some(Blended { positions, indices, own, kept: sculpt.whole, cell: h, whole: false }))
}

/// The normal the sculpt is shaded with at each vertex: its triangles' own, weighed by their area.
fn vertex_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for t in indices.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| positions[i as usize]);
        let normal = (b - a).cross(c - a);
        t.iter().for_each(|&i| normals[i as usize] += normal);
    }
    normals.iter_mut().for_each(|n| *n = n.normalize_or_zero());
    normals
}

/// How far the point `q` of triangle `t` of the sculpt is from where the surface looks to be
/// there, shaded smoothly as it is: the step to it. The surface is taken to pass through each
/// corner square to that corner's normal, and `q` goes [`ROUNDING`] of the way to where its
/// three corners between them say. A triangle at a crease, whose corners' normals are well off
/// its own, is a crease and stays flat.
fn as_shaded(positions: &[Vec3], indices: &[u32], normals: &[Vec3], t: u32, q: Vec3) -> Vec3 {
    let corners = [0, 1, 2].map(|k| indices[t as usize * 3 + k] as usize);
    let [a, b, c] = corners.map(|i| positions[i]);
    let [na, nb, nc] = corners.map(|i| normals[i]);
    let flat = (b - a).cross(c - a);
    let twice = flat.length();
    if twice < 1e-30 {
        return Vec3::ZERO;
    }
    let flat = flat / twice;
    // Smooth to 15 degrees between a corner's normal and the triangle's own, not at all from 30.
    let least = na.dot(flat).min(nb.dot(flat)).min(nc.dot(flat));
    let smooth = ((least - 0.866) / (0.966 - 0.866)).clamp(0.0, 1.0);
    if smooth == 0.0 {
        return Vec3::ZERO;
    }
    // How much of each corner there is in `q`.
    let wa = ((b - q).cross(c - q).dot(flat) / twice).clamp(0.0, 1.0);
    let wb = ((c - q).cross(a - q).dot(flat) / twice).clamp(0.0, 1.0);
    let wc = (1.0 - wa - wb).clamp(0.0, 1.0);
    let onto = |corner: Vec3, normal: Vec3| normal * (corner - q).dot(normal);
    (onto(a, na) * wa + onto(b, nb) * wb + onto(c, nc) * wc) * (ROUNDING * smooth)
}

/// For each vertex of the patch, how far it is on the side that is kept (positive) of the patch's
/// cut edge. `further` is how much further than the cut a point is from the sculpt's far
/// triangles; `plain` is the field with no zone, whose surface is the true one.
fn patch_sides(positions: &[Vec3], indices: &[u32], field: &Field, plain: &Field, base: &Base, further: &(dyn Fn(Vec3) -> f32 + Sync), h: f32) -> Vec<f32> {
    let mut side: Vec<f32> = positions.par_iter().map(|&p| further(p)).collect();
    // A wall of the zone: on it, or deep inside the true surface, where only a wall can be.
    let wall: Vec<bool> = positions.par_iter().map(|&p| field.zone_distance(p).is_some_and(|z| z > -WALL * h) || plain.distance(p) < -DEEP * h).collect();
    // The vertices gathered into the pieces of surface they make, kept ones and others apart.
    let mut group: Vec<u32> = (0..positions.len() as u32).collect();
    fn top(group: &mut [u32], mut v: u32) -> u32 {
        while group[v as usize] != v {
            group[v as usize] = group[group[v as usize] as usize];
            v = group[v as usize];
        }
        v
    }
    for t in indices.chunks_exact(3) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if (side[a as usize] > 0.0) == (side[b as usize] > 0.0) {
                let (a, b) = (top(&mut group, a), top(&mut group, b));
                group[a.max(b) as usize] = a.min(b);
            }
        }
    }
    // A kept piece with any of the zone's wall in it is all wall, and goes. A piece that is not
    // kept stays so if it has any wall in it or any of the sculpt's old surface; any other is
    // new surface that only hangs near the sculpt, and is kept after all.
    let on_sculpt: Vec<bool> = positions.par_iter().zip(&side).map(|(&p, &s)| s <= 0.0 && base.tree().closest_within(p, ON_SCULPT * h).is_some()).collect();
    let (mut walled, mut touching) = (vec![false; positions.len()], vec![false; positions.len()]);
    for v in 0..positions.len() as u32 {
        let piece = top(&mut group, v) as usize;
        walled[piece] |= wall[v as usize];
        touching[piece] |= on_sculpt[v as usize];
    }
    for v in 0..positions.len() as u32 {
        let piece = top(&mut group, v) as usize;
        if side[v as usize] > 0.0 {
            if walled[piece] {
                side[v as usize] = -h;
            }
        } else if !walled[piece] && !touching[piece] {
            side[v as usize] = h;
        }
    }
    side
}

/// What is left of a mesh cut along a line.
struct Cut {
    /// The triangles kept whole, then those cut down.
    indices: Vec<u32>,
    /// How many were kept whole.
    whole: usize,
    /// The cut edge, each piece of it running the way the triangle it belongs to is wound.
    rim: Vec<[u32; 2]>,
}

/// Cuts the mesh `indices`, whose vertices are numbered from `first` in `positions`, keeping the
/// side where `side` (one for each of its vertices) is positive. A cut triangle is cut straight
/// across; the new vertices go on the end of `positions`, each at least `least` from both ends of
/// its edge where the edge has room, so no sliver is left beside a vertex the cut just misses.
fn cut(positions: &mut Vec<Vec3>, indices: &[u32], side: &[f32], first: u32, least: f32) -> Cut {
    let mut on_edge: HashMap<(u32, u32), u32> = HashMap::new();
    let mut crossing = |positions: &mut Vec<Vec3>, kept: u32, lost: u32| -> u32 {
        *on_edge.entry((kept, lost)).or_insert_with(|| {
            let (a, b) = (positions[(first + kept) as usize], positions[(first + lost) as usize]);
            let (sa, sb) = (side[kept as usize], side[lost as usize]);
            let end = (least / a.distance(b).max(1e-30)).min(0.15);
            let t = (sa / (sa - sb)).clamp(end, 1.0 - end);
            positions.push(a + (b - a) * t);
            (positions.len() - 1) as u32
        })
    };
    let (mut whole, mut parts, mut rim) = (Vec::new(), Vec::new(), Vec::new());
    for t in indices.chunks_exact(3) {
        let kept = [0, 1, 2].map(|k| side[t[k] as usize] > 0.0);
        match kept.iter().filter(|k| **k).count() {
            3 => whole.extend(t.iter().map(|&v| first + v)),
            1 => {
                let k = kept.iter().position(|k| *k).unwrap();
                let (v0, v1, v2) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                let (c01, c20) = (crossing(positions, v0, v1), crossing(positions, v0, v2));
                parts.extend([first + v0, c01, c20]);
                rim.push([c01, c20]);
            }
            2 => {
                let k = kept.iter().position(|k| !*k).unwrap();
                let (v0, v1, v2) = (t[(k + 1) % 3], t[(k + 2) % 3], t[k]);
                let (c12, c20) = (crossing(positions, v1, v2), crossing(positions, v0, v2));
                let (p0, p1) = (first + v0, first + v1);
                // The four-sided piece, split along its shorter diagonal.
                if positions[p0 as usize].distance_squared(positions[c12 as usize]) <= positions[p1 as usize].distance_squared(positions[c20 as usize]) {
                    parts.extend([p0, p1, c12, p0, c12, c20]);
                } else {
                    parts.extend([p0, p1, c20, p1, c12, c20]);
                }
                rim.push([c12, c20]);
            }
            _ => {}
        }
    }
    let count = whole.len() / 3;
    whole.extend(parts);
    Cut { indices: whole, whole: count, rim }
}

/// The closed loops the pieces of a cut edge make, each a list of vertices in order. `None` if
/// they do not make closed loops that keep clear of each other.
fn loops(rim: &[[u32; 2]]) -> Option<Vec<Vec<u32>>> {
    let mut next: HashMap<u32, u32> = HashMap::with_capacity(rim.len());
    for &[from, to] in rim {
        if next.insert(from, to).is_some() {
            return None;
        }
    }
    let mut all = Vec::new();
    for &[start, _] in rim {
        let Some(mut at) = next.remove(&start) else { continue };
        let mut one = vec![start];
        while at != start {
            one.push(at);
            at = next.remove(&at)?;
        }
        if one.len() < 3 {
            return None;
        }
        all.push(one);
    }
    Some(all)
}

/// Sews each loop of `ours` (the sculpt's cut edge) to the loop of `theirs` (the patch's) that
/// runs beside it, with a strip of triangles; a small loop with no partner is closed with a fan.
/// False if a loop of any size has none, or a strip would not lie flat between its two.
fn sew(positions: &mut Vec<Vec3>, indices: &mut Vec<u32>, ours: &[Vec<u32>], theirs: &[Vec<u32>], h: f32) -> bool {
    // Every vertex of each side's loops, findable by where it is.
    let reach = 6.0 * h;
    let cell_of = |p: Vec3| (p / reach).floor().as_ivec3().to_array();
    let table = |all: &[Vec<u32>], positions: &[Vec3]| {
        let mut cells: HashMap<[i32; 3], Vec<(u32, Vec3)>> = HashMap::new();
        for (which, one) in all.iter().enumerate() {
            for &v in one {
                let p = positions[v as usize];
                cells.entry(cell_of(p)).or_default().push((which as u32, p));
            }
        }
        cells
    };
    let nearest = |cells: &HashMap<[i32; 3], Vec<(u32, Vec3)>>, p: Vec3| {
        let at = cell_of(p);
        let mut best: Option<(u32, f32)> = None;
        for (dx, dy, dz) in (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| (x, y, z)))) {
            for &(which, q) in cells.get(&[at[0] + dx, at[1] + dy, at[2] + dz]).into_iter().flatten() {
                let d = p.distance(q);
                if d <= reach && best.is_none_or(|(_, least)| d < least) {
                    best = Some((which, d));
                }
            }
        }
        best
    };
    // The loop of the other side most of a loop's vertices are nearest to, and how far off it
    // usually is.
    let partner = |one: &[u32], cells: &HashMap<[i32; 3], Vec<(u32, Vec3)>>, others: usize, positions: &[Vec3]| {
        let mut votes = vec![0usize; others];
        let mut gaps = Vec::with_capacity(one.len());
        for &v in one {
            if let Some((which, d)) = nearest(cells, positions[v as usize]) {
                votes[which as usize] += 1;
                gaps.push(d);
            }
        }
        let (best, most) = votes.iter().enumerate().max_by_key(|(_, n)| **n)?;
        if *most * 10 < one.len() * 6 {
            return None;
        }
        gaps.sort_by(f32::total_cmp);
        Some((best, gaps[gaps.len() / 2]))
    };
    let (our_cells, their_cells) = (table(ours, positions), table(theirs, positions));
    let our_partner: Vec<Option<(usize, f32)>> = ours.iter().map(|one| partner(one, &their_cells, theirs.len(), positions)).collect();
    let their_partner: Vec<Option<(usize, f32)>> = theirs.iter().map(|one| partner(one, &our_cells, ours.len(), positions)).collect();

    let small = |one: &[u32], positions: &[Vec3]| {
        let round: f32 = (0..one.len()).map(|i| positions[one[i] as usize].distance(positions[one[(i + 1) % one.len()] as usize])).sum();
        one.len() <= SMALL_LOOP && round <= SMALL_ROUND * h
    };
    let fan = |one: &[u32], positions: &mut Vec<Vec3>, indices: &mut Vec<u32>| {
        let middle = one.iter().map(|&v| positions[v as usize]).sum::<Vec3>() / one.len() as f32;
        positions.push(middle);
        let middle = (positions.len() - 1) as u32;
        for i in 0..one.len() {
            indices.extend([one[(i + 1) % one.len()], one[i], middle]);
        }
    };
    let mut sewn = vec![false; theirs.len()];
    for (i, one) in ours.iter().enumerate() {
        match our_partner[i] {
            Some((j, usual)) if their_partner[j].is_some_and(|(back, _)| back == i) && !sewn[j] => {
                sewn[j] = true;
                if !strip(positions, indices, one, &theirs[j], usual.max(h)) {
                    return false;
                }
            }
            _ if small(one, positions) => fan(one, positions, indices),
            _ => return false,
        }
    }
    for (j, one) in theirs.iter().enumerate() {
        if !sewn[j] {
            if !small(one, positions) {
                return false;
            }
            fan(one, positions, indices);
        }
    }
    true
}

/// The strip of triangles between two loops that run beside each other, `usual` apart: `ours`
/// in the order the triangles on its side are wound, and `theirs` likewise, which is the other
/// way round the strip. Each step takes the shorter way across. False if any way across is far
/// longer than the loops are apart, which is two loops that do not run together after all.
fn strip(positions: &[Vec3], indices: &mut Vec<u32>, ours: &[u32], theirs: &[u32], usual: f32) -> bool {
    let (n, m) = (ours.len(), theirs.len());
    let at = |v: u32| positions[v as usize];
    // Theirs turned to run the way ours does, starting beside our first.
    let from = at(ours[0]);
    let nearest = (0..m).min_by(|&a, &b| from.distance_squared(at(theirs[a])).total_cmp(&from.distance_squared(at(theirs[b])))).unwrap();
    let their = |j: usize| theirs[(nearest + m - j % m) % m];
    let our = |i: usize| ours[i % n];
    let longest = |one: &[u32]| (0..one.len()).map(|i| at(one[i]).distance(at(one[(i + 1) % one.len()]))).fold(0.0f32, f32::max);
    let most = 4.0 * usual + longest(ours) + longest(theirs);
    let (mut i, mut j) = (0, 0);
    let start = indices.len();
    while i < n || j < m {
        let (a, b) = (our(i), their(j));
        let ours_next = j == m || (i < n && at(our(i + 1)).distance_squared(at(b)) <= at(a).distance_squared(at(their(j + 1))));
        let across = if ours_next {
            indices.extend([our(i + 1), a, b]);
            i += 1;
            at(our(i)).distance(at(b))
        } else {
            indices.extend([b, their(j + 1), a]);
            j += 1;
            at(a).distance(at(their(j)))
        };
        if across > most {
            indices.truncate(start);
            return false;
        }
    }
    true
}

/// Whether no side of any triangle is walked the same way twice: all of them are wound alike.
fn wound_once(indices: &[u32]) -> bool {
    let mut seen: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::with_capacity(indices.len());
    indices.chunks_exact(3).all(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])].into_iter().all(|side| side.0 != side.1 && seen.insert(side)))
}

/// The mesh with the vertices no triangle uses taken out, the rest in the order they were; and
/// which vertex each one was.
fn packed(positions: Vec<Vec3>, mut indices: Vec<u32>) -> (Vec<Vec3>, Vec<u32>, Vec<u32>) {
    let mut used = vec![false; positions.len()];
    indices.iter().for_each(|&i| used[i as usize] = true);
    let mut new = vec![u32::MAX; positions.len()];
    let (mut kept, mut was) = (Vec::with_capacity(positions.len()), Vec::with_capacity(positions.len()));
    for (v, p) in positions.into_iter().enumerate() {
        if used[v] {
            new[v] = kept.len() as u32;
            kept.push(p);
            was.push(v as u32);
        }
    }
    indices.iter_mut().for_each(|i| *i = new[*i as usize]);
    (kept, indices, was)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::model::{Join, Kind, Mode, Piece};

    /// A ball of triangles, every one about the same size: 20 × 4^`times` of them.
    fn ball_mesh(times: u32, radius: f32, centre: Vec3) -> (Vec<Vec3>, Vec<u32>) {
        let t = (1.0 + 5.0f32.sqrt()) / 2.0;
        let mut points: Vec<Vec3> = [
            (-1.0, t, 0.0), (1.0, t, 0.0), (-1.0, -t, 0.0), (1.0, -t, 0.0), (0.0, -1.0, t), (0.0, 1.0, t),
            (0.0, -1.0, -t), (0.0, 1.0, -t), (t, 0.0, -1.0), (t, 0.0, 1.0), (-t, 0.0, -1.0), (-t, 0.0, 1.0),
        ]
        .iter()
        .map(|&(x, y, z)| Vec3::new(x, y, z).normalize())
        .collect();
        let mut faces: Vec<[u32; 3]> = vec![
            [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
            [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
        ];
        for _ in 0..times {
            let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
            let mut middle = |a: u32, b: u32, points: &mut Vec<Vec3>| {
                *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    points.push(((points[a as usize] + points[b as usize]) * 0.5).normalize());
                    (points.len() - 1) as u32
                })
            };
            let mut finer = Vec::with_capacity(faces.len() * 4);
            for [a, b, c] in faces {
                let (ab, bc, ca) = (middle(a, b, &mut points), middle(b, c, &mut points), middle(c, a, &mut points));
                finer.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
            }
            faces = finer;
        }
        (points.iter().map(|p| centre + *p * radius).collect(), faces.into_iter().flatten().collect())
    }

    fn volume(positions: &[Vec3], indices: &[u32]) -> f32 {
        indices.chunks_exact(3).map(|t| positions[t[0] as usize].dot(positions[t[1] as usize].cross(positions[t[2] as usize])) as f64 / 6.0).sum::<f64>() as f32
    }

    /// The blend asked for cells of a size.
    fn try_blend(build: &Build, mesh: &(Vec<Vec3>, Vec<u32>), cell: f32) -> Result<Blended, String> {
        let base = Arc::new(Base::new(&mesh.0, &mesh.1));
        let field = Field::over(build, base.clone());
        blend_at(build, &base, &field, &mesh.0, &mesh.1, cell, f32::INFINITY, &|| false)
    }

    fn blend(build: &Build, mesh: &(Vec<Vec3>, Vec<u32>), cell: f32) -> Blended {
        let blended = try_blend(build, mesh, cell).unwrap();
        assert!(edge_census(blended.positions.len(), &blended.indices).is_closed(), "closed");
        assert!(wound_once(&blended.indices), "wound one way");
        blended
    }

    /// How far the furthest vertex of `blended` is from the surface the build over the sculpt
    /// has, in cells.
    fn furthest_off(build: &Build, mesh: &(Vec<Vec3>, Vec<u32>), blended: &Blended) -> f32 {
        let field = Field::over(build, Arc::new(Base::new(&mesh.0, &mesh.1)));
        blended.positions.iter().map(|&p| field.distance(p).abs()).fold(0.0f32, f32::max) / blended.cell
    }

    fn piece(kind: Kind, half: Vec3, at: Vec3, mode: Mode, join: Join, blend: f32) -> Piece {
        let mut piece = Piece::new(kind).sized(half).at(at);
        (piece.mode, piece.join, piece.blend, piece.round, piece.fixed) = (mode, join, blend, 0.0, true);
        piece
    }

    #[test]
    fn the_sculpt_under_a_build_is_itself_where_no_piece_reaches() {
        let mesh = ball_mesh(4, 1.0, Vec3::ZERO);
        let base = Arc::new(Base::new(&mesh.0, &mesh.1));
        let horn = piece(Kind::Ball, Vec3::splat(0.3), Vec3::new(1.0, 0.0, 0.0), Mode::Add, Join::Soft, 0.2);
        let field = Field::over(&Build::new().with(horn), base.clone());
        assert_eq!(field.piece_count(), 1);
        // Far from the piece the field is the sculpt's own distance, to the bit.
        for p in [Vec3::new(-1.0, 0.2, 0.1), Vec3::new(0.0, 1.3, 0.0), Vec3::new(0.1, -0.2, 0.3)] {
            assert_eq!(field.distance(p), base.distance(p), "at {p}");
        }
        assert!(field.distance(Vec3::new(1.2, 0.0, 0.0)) < 0.0, "inside the horn");
        assert!(!field.alters(Vec3::new(-1.0, 0.0, 0.0), 0.3));
        assert!(!field.alters(Vec3::new(0.0, 1.0, 0.0), 0.2));
        assert!(field.alters(Vec3::new(1.0, 0.0, 0.0), 0.05));
        // The soft join reaches its width past the horn, and no further.
        let at = |angle: f32| Vec3::new(angle.cos(), angle.sin(), 0.0);
        assert!(field.alters(at(0.45), 0.01), "within the join's reach");
        assert!(!field.alters(at(0.6), 0.01), "past it");
        // Pruning agrees with the whole field, and with a zone as without one.
        let near = Arc::new(TriangleBvh::build(&mesh.0, &mesh.1[..300]));
        let zoned = Field::over(&Build::new().with(horn), base).zoned(near, 0.2, 0.1);
        let mut seed = 7u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        };
        for _ in 0..400 {
            let c = Vec3::new(next(), next(), next()) * 1.4;
            let r = next().abs() * 0.3;
            let q = c + Vec3::new(next(), next(), next()).normalize_or_zero() * r * 0.9;
            for field in [&field, &zoned] {
                let pruned = field.prune(&field.every_part(), FAR, c, r);
                let (whole, part) = (field.distance(q), field.evaluate(&pruned.ops, pruned.start, q));
                // Outside the zone only the side is promised.
                if field.zone_distance(q).is_some_and(|z| z > 0.0) || pruned.ops.is_empty() {
                    assert!(whole > 0.0 && part > 0.0, "{whole} and {part} at {q}");
                } else {
                    assert!((whole - part).abs() < 1e-4, "{whole} and {part} at {q}");
                }
            }
        }
    }

    #[test]
    fn a_horn_blended_in_leaves_the_rest_of_the_sculpt_untouched() {
        let mesh = ball_mesh(5, 1.0, Vec3::ZERO);
        let horn = piece(Kind::Ball, Vec3::splat(0.3), Vec3::new(1.05, 0.0, 0.0), Mode::Add, Join::Soft, 0.15);
        let build = Build::new().with(horn);
        let blended = blend(&build, &mesh, 0.05);
        assert!(!blended.whole);
        // As fine as the sculpt, not as coarse as asked.
        assert!(blended.cell < 0.05 && blended.cell > 0.02, "{}", blended.cell);
        let triangles = mesh.1.len() / 3;
        assert!(blended.kept > triangles * 8 / 10 && blended.kept < triangles, "{} of {triangles}", blended.kept);
        // Every vertex of the far half is still there, to the bit, and the kept triangles are
        // the sculpt's own.
        let there: HashSet<[u32; 3]> = blended.positions.iter().map(|p| p.to_array().map(f32::to_bits)).collect();
        assert!(mesh.0.iter().filter(|p| p.x < 0.3).all(|p| there.contains(&p.to_array().map(f32::to_bits))));
        // Each says which vertex of the sculpt it is, the sculpt's own first and in order.
        assert_eq!(blended.own.len(), blended.positions.len());
        let own = blended.own.iter().take_while(|v| **v != u32::MAX).count();
        assert!(own > mesh.0.len() * 8 / 10 && blended.own[own..].iter().all(|v| *v == u32::MAX));
        assert!(blended.own[..own].windows(2).all(|pair| pair[0] < pair[1]));
        assert!((0..own).all(|v| blended.positions[v] == mesh.0[blended.own[v] as usize]));
        let own: HashSet<[[u32; 3]; 3]> = mesh.1.chunks_exact(3).map(|t| [0, 1, 2].map(|k| mesh.0[t[k] as usize].to_array().map(f32::to_bits))).collect();
        let corners = |t: &[u32]| [0, 1, 2].map(|k| blended.positions[t[k] as usize].to_array().map(f32::to_bits));
        assert!(blended.indices[..blended.kept * 3].chunks_exact(3).all(|t| own.contains(&corners(t))));
        // The new surface is the build's over the sculpt: on the horn, and on the soft join.
        let off = furthest_off(&build, &mesh, &blended);
        assert!(off < 0.25, "{off} cells off");
        let sphere = volume(&mesh.0, &mesh.1);
        let grown = volume(&blended.positions, &blended.indices);
        // A cap of the horn (4/3 π 0.3³ = 0.113, about half of it outside) and the join's fillet.
        assert!(grown > sphere + 0.05 && grown < sphere + 0.12, "{sphere} to {grown}");
        assert!(blended.positions.iter().any(|p| p.x > 1.34));
    }

    #[test]
    fn every_way_of_acting_blends_into_a_sculpt() {
        let mesh = ball_mesh(5, 1.0, Vec3::ZERO);
        let sphere = volume(&mesh.0, &mesh.1);
        let at = Vec3::new(0.0, 0.95, 0.0);
        let cases = [
            ("add crisp", Mode::Add, Join::Soft, 0.0, 1),
            ("add fillet", Mode::Add, Join::Fillet, 0.08, 1),
            ("add chamfer", Mode::Add, Join::Chamfer, 0.08, 1),
            ("cut crisp", Mode::Cut, Join::Soft, 0.0, -1),
            ("cut soft", Mode::Cut, Join::Soft, 0.08, -1),
            ("raise", Mode::Raise, Join::Soft, 0.0, 1),
            ("inset", Mode::Inset, Join::Soft, 0.0, -1),
            ("groove", Mode::Groove, Join::Soft, 0.0, -1),
        ];
        for (name, mode, join, width, way) in cases {
            let mut shape = piece(Kind::Box, Vec3::new(0.25, 0.2, 0.25), at, mode, join, width);
            (shape.depth, shape.width) = (0.06, 0.06);
            let build = Build::new().with(shape);
            let blended = blend(&build, &mesh, 0.03);
            assert!(!blended.whole, "{name}");
            assert!(blended.kept > mesh.1.len() / 3 * 7 / 10, "{name}: {}", blended.kept);
            let off = furthest_off(&build, &mesh, &blended);
            let change = volume(&blended.positions, &blended.indices) - sphere;
            // The corners of a step two cells high, lifted off a surface of flat triangles, are
            // the mesher's to place: a handful may sit a fraction of a cell off.
            assert!(off < 0.6, "{name}: {off} cells off");
            let field = Field::over(&build, Arc::new(Base::new(&mesh.0, &mesh.1)));
            let loose = blended.positions.iter().filter(|p| field.distance(**p).abs() > 0.12 * blended.cell).count();
            assert!(loose <= 8, "{name}: {loose} vertices off the surface");
            assert!(change * way as f32 > 0.002, "{name}: {change}");
        }
    }

    #[test]
    fn a_hole_drilled_right_through_is_sewn_at_both_ends() {
        let mesh = ball_mesh(5, 1.0, Vec3::ZERO);
        let drill = piece(Kind::Cylinder, Vec3::new(0.2, 1.5, 0.2), Vec3::ZERO, Mode::Cut, Join::Soft, 0.0);
        let build = Build::new().with(drill);
        let blended = blend(&build, &mesh, 0.03);
        assert!(!blended.whole);
        // A ball with a hole through it: one handle, so vertices - edges + faces is 0.
        let faces = blended.triangle_count();
        let euler = blended.positions.len() as i64 - (faces * 3 / 2) as i64 + faces as i64;
        assert_eq!(euler, 0);
        assert!(furthest_off(&build, &mesh, &blended) < 0.5);
        let gone = volume(&mesh.0, &mesh.1) - volume(&blended.positions, &blended.indices);
        // The drill's own volume within the ball: π 0.2² × about 1.97.
        assert!((gone - 0.2475).abs() < 0.01, "{gone}");
    }

    #[test]
    fn keeping_only_the_overlap_cuts_the_rest_of_the_sculpt_away() {
        let mesh = ball_mesh(5, 1.0, Vec3::ZERO);
        let keep = piece(Kind::Box, Vec3::new(2.0, 0.5, 2.0), Vec3::new(0.0, -0.9, 0.0), Mode::Overlap, Join::Soft, 0.0);
        let build = Build::new().with(keep);
        let blended = blend(&build, &mesh, 0.03);
        assert!(!blended.whole);
        // Everything above y = -0.4 is gone, and what is well below is the sculpt's own.
        assert!(blended.positions.iter().all(|p| p.y < -0.4 + 0.01));
        assert!(blended.kept > 500, "{}", blended.kept);
        assert!(furthest_off(&build, &mesh, &blended) < 0.5);
    }

    #[test]
    fn several_shapes_and_a_group_blend_in_at_once() {
        let mesh = ball_mesh(5, 1.0, Vec3::ZERO);
        let ear = |x: f32| piece(Kind::Cone, Vec3::new(0.15, 0.3, 0.15), Vec3::new(x, 1.0, 0.0), Mode::Add, Join::Soft, 0.05);
        let eye = |x: f32| piece(Kind::Ball, Vec3::splat(0.12), Vec3::new(x, 0.3, 0.92), Mode::Cut, Join::Soft, 0.02);
        let build = Build::new().with(ear(-0.4)).with(ear(0.4)).with(eye(-0.3)).with(eye(0.3));
        let blended = blend(&build, &mesh, 0.03);
        assert!(!blended.whole);
        assert!(furthest_off(&build, &mesh, &blended) < 0.5);
        assert!(blended.positions.iter().any(|p| p.y > 1.25), "the ears stand up");
    }

    #[test]
    fn a_sculpt_coarser_or_finer_than_the_cell_sews_all_the_same() {
        let horn = piece(Kind::Capsule, Vec3::new(0.12, 0.4, 0.12), Vec3::new(0.0, 1.1, 0.0), Mode::Add, Join::Soft, 0.06);
        let build = Build::new().with(horn);
        // Coarse triangles and a patch four times finer, which is as fine as it goes however
        // fine is asked; fine triangles and a patch that may not be coarser than they are.
        for (times, cell, most, least) in [(3, 0.02, 0.045, 0.03), (6, 0.08, 0.025, 0.015)] {
            let mesh = ball_mesh(times, 1.0, Vec3::ZERO);
            let blended = blend(&build, &mesh, cell);
            assert!(!blended.whole, "{times}");
            assert!(blended.kept > mesh.1.len() / 3 * 6 / 10, "{times}: {}", blended.kept);
            assert!(furthest_off(&build, &mesh, &blended) < 0.6, "{times}");
            assert!(blended.cell < most && blended.cell > least, "{times}: {}", blended.cell);
        }
    }

    #[test]
    fn what_cannot_be_blended_says_why() {
        let mesh = ball_mesh(3, 1.0, Vec3::ZERO);
        let far = piece(Kind::Ball, Vec3::splat(0.3), Vec3::new(3.0, 0.0, 0.0), Mode::Add, Join::Soft, 0.1);
        let error = blend_into(&Build::new().with(far), &mesh.0, &mesh.1, 200.0, &|| false).unwrap_err();
        assert_eq!(error, UNTOUCHED);
        // Buried whole inside: nothing of the surface changes either.
        let inside = piece(Kind::Ball, Vec3::splat(0.3), Vec3::ZERO, Mode::Add, Join::Soft, 0.1);
        assert_eq!(blend_into(&Build::new().with(inside), &mesh.0, &mesh.1, 200.0, &|| false).unwrap_err(), UNTOUCHED);
        // A cutter that reaches nothing.
        let cutter = piece(Kind::Box, Vec3::splat(0.3), Vec3::new(0.0, 4.0, 0.0), Mode::Cut, Join::Soft, 0.0);
        assert_eq!(blend_into(&Build::new().with(cutter), &mesh.0, &mesh.1, 200.0, &|| false).unwrap_err(), UNTOUCHED);
        let near = piece(Kind::Ball, Vec3::splat(0.3), Vec3::new(1.0, 0.0, 0.0), Mode::Add, Join::Soft, 0.1);
        let open = &mesh.1[3..];
        assert_eq!(blend_into(&Build::new().with(near), &mesh.0, open, 200.0, &|| false).unwrap_err(), OPEN);
        assert!(blend_into(&Build::new(), &mesh.0, &mesh.1, 200.0, &|| false).is_err());
        // Stopped at once, it says so.
        assert_eq!(blend_into(&Build::new().with(near), &mesh.0, &mesh.1, 200.0, &|| true).unwrap_err(), STOPPED);
        // And one that does blend, asked for by its detail. The shape (0.6 across, 200 cells)
        // asks for cells far finer than a quarter of the sculpt's triangles; so coarse a sculpt
        // gets the cells the whole built afresh would have, and still keeps most of itself.
        let blended = blend_into(&Build::new().with(near), &mesh.0, &mesh.1, 200.0, &|| false).unwrap();
        assert!(blended.cell > 0.01 && blended.cell < 0.016, "{}", blended.cell);
        assert!(!blended.whole && blended.kept > mesh.1.len() / 3 / 2, "{} kept", blended.kept);
        assert!(edge_census(blended.positions.len(), &blended.indices).is_closed() && wound_once(&blended.indices));
        assert!(furthest_off(&Build::new().with(near), &mesh, &blended) < 0.6);
    }

    /// Two changed places at every distance from each other, from one running into the other
    /// to well apart: what the sculpt keeps between them is never too thin a sliver to sew.
    #[test]
    fn shapes_close_together_are_sewn_in_whatever_lies_between_them() {
        for times in [4, 5] {
            let mesh = lumpy(times, 0.9);
            let cell = if times == 4 { 0.02 } else { 0.015 };
            for step in 0..24 {
                let apart = 0.2 + step as f32 * 0.012;
                let dent = |x: f32| piece(Kind::Ball, Vec3::splat(0.1), Vec3::new(x, 0.0, 1.0), Mode::Cut, Join::Soft, 0.0);
                let stud = piece(Kind::Capsule, Vec3::new(0.04, 0.12, 0.04), Vec3::new(0.0, 0.1 + apart * 0.5, 1.0), Mode::Add, Join::Fillet, 0.02);
                let build = Build::new().with(dent(-apart * 0.5)).with(dent(apart * 0.5)).with(stud);
                let blended = blend(&build, &mesh, cell);
                assert!(!blended.whole, "{times} times, {apart} apart");
                assert!(furthest_off(&build, &mesh, &blended) < 0.6, "{times} times, {apart} apart");
            }
        }
    }

    /// A face's worth of shapes on a sculpt whose triangles are four cells long: horns, eye
    /// sockets, a nose and a raised brow, near enough to each other that what is left of the
    /// sculpt between them comes to points and necks. It all sews in at the first try.
    #[test]
    fn a_face_of_shapes_near_each_other_blends_in_without_rebuilding_the_sculpt() {
        for (times, cell) in [(4, 0.0146), (5, 0.0146), (5, 0.008)] {
            let mesh = lumpy(times, 0.4);
            let horn = |side: f32| {
                let mut horn = piece(Kind::Cone, Vec3::new(0.15, 0.35, 0.15), Vec3::new(0.42 * side, 0.98, 0.0), Mode::Add, Join::Fillet, 0.09);
                horn.rotation = glam::Quat::from_rotation_z((-24.0 * side).to_radians());
                horn
            };
            let eye = |side: f32| piece(Kind::Ball, Vec3::splat(0.13), Vec3::new(0.34 * side, 0.2, 0.9), Mode::Cut, Join::Soft, 0.03);
            let nose = piece(Kind::Capsule, Vec3::new(0.08, 0.17, 0.08), Vec3::new(0.0, -0.08, 1.0), Mode::Add, Join::Soft, 0.07);
            let mut brow = piece(Kind::Box, Vec3::new(0.55, 0.065, 0.3), Vec3::new(0.0, 0.52, 0.72), Mode::Raise, Join::Fillet, 0.012);
            (brow.depth, brow.round) = (0.035, 0.04);
            let build = Build::new().with(horn(-1.0)).with(horn(1.0)).with(eye(-1.0)).with(eye(1.0)).with(nose).with(brow);
            let blended = blend(&build, &mesh, cell);
            assert!(!blended.whole, "{times} times, cells of {cell}");
            assert!(blended.kept > mesh.1.len() / 3 / 3, "{times} times, cells of {cell}: {} kept", blended.kept);
            assert!(furthest_off(&build, &mesh, &blended) < 0.6, "{times} times, cells of {cell}");
        }
    }

    /// The band of the sculpt's surface that is rebuilt without being changed, finer than the
    /// sculpt, is rounded as the sculpt is shaded rather than showing its flat triangles; at a
    /// crease it stays as flat and as sharp as it was.
    #[test]
    fn what_is_rebuilt_unchanged_is_as_smooth_as_the_sculpt_is_shaded_and_as_sharp() {
        // A ball of flat triangles, every corner on the true ball: a dent in it, built with
        // cells a quarter of its triangles.
        let mesh = ball_mesh(4, 1.0, Vec3::ZERO);
        let tree = TriangleBvh::build(&mesh.0, &mesh.1);
        let dent = piece(Kind::Ball, Vec3::splat(0.1), Vec3::Z, Mode::Cut, Join::Soft, 0.0);
        let blended = blend(&Build::new().with(dent), &mesh, 0.01);
        assert!(!blended.whole);
        // The new vertices well clear of the dent: how far inside the true ball each is, and how
        // far the flat triangle under it is.
        let (mut flat, mut rounded, mut count) = (0.0f64, 0.0f64, 0);
        for (p, _) in blended.positions.iter().zip(&blended.own).filter(|(p, own)| **own == u32::MAX && p.distance(Vec3::Z) > 0.2) {
            flat += (1.0 - tree.closest(*p).unwrap().point.length()) as f64;
            rounded += (1.0 - p.length()) as f64;
            count += 1;
        }
        assert!(count > 200, "{count} vertices in the band");
        assert!(flat > 0.0 && rounded.abs() < flat * 0.5, "{rounded} for {flat} over {count} vertices");

        // A block with truly sharp edges, sixteen squares to a side: a dent in its top, near
        // enough an edge that what is rebuilt goes round the edge and down the side.
        let mesh = block_mesh(16);
        let centre = Vec3::new(0.39, 0.5, 0.03);
        let dent = piece(Kind::Ball, Vec3::splat(0.05), centre, Mode::Cut, Join::Soft, 0.0);
        let blended = blend(&Build::new().with(dent), &mesh, 0.01);
        assert!(!blended.whole);
        // The new vertices clear of the dent and of the edge itself (where a lattice rounds a
        // little whatever is done here), in the triangles that have corners on the edge: their
        // corners are shaded half way between the two sides, and they are flat all the same.
        let mut sides = [0usize; 2];
        let mut off = 0.0f32;
        for (p, _) in blended.positions.iter().zip(&blended.own).filter(|(p, own)| **own == u32::MAX && p.distance(centre) > 0.1) {
            let mut size = p.abs().to_array();
            size.sort_by(f32::total_cmp);
            if size[1] > 0.445 && size[1] < 0.5 - 1.5 * blended.cell {
                sides[(p.x > 0.4999) as usize] += 1;
                off = off.max((size[2] - 0.5).abs());
            }
        }
        assert!(sides[0] > 20 && sides[1] > 20, "{sides:?} vertices by the edge, on the top and on the side");
        assert!(off < 1e-4, "{off} off the block's flat sides");
    }

    /// A cube one across with truly sharp edges, each side `n` squares by `n`, its edges and
    /// corners shared between the sides (so each is shaded half way between them).
    fn block_mesh(n: u32) -> (Vec<Vec3>, Vec<u32>) {
        let mut ids = std::collections::HashMap::new();
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for axis in 0..3 {
            for side in [-1.0f32, 1.0] {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let mut at = |i: u32, j: u32| -> u32 {
                    let mut p = Vec3::ZERO;
                    p[axis] = side * 0.5;
                    p[u] = i as f32 / n as f32 - 0.5;
                    p[v] = j as f32 / n as f32 - 0.5;
                    let key = (p * (2 * n) as f32).round().as_ivec3().to_array();
                    *ids.entry(key).or_insert_with(|| {
                        positions.push(p);
                        positions.len() as u32 - 1
                    })
                };
                for i in 0..n {
                    for j in 0..n {
                        let [a, b, c, d] = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                        indices.extend(if side > 0.0 { [a, b, c, a, c, d] } else { [a, c, b, a, d, c] });
                    }
                }
            }
        }
        (positions, indices)
    }

    /// A box of twelve triangles: there is nothing of it to keep where a shape goes in, and its
    /// great triangles are no reason to build the shape coarsely.
    #[test]
    fn a_sculpt_of_a_few_great_triangles_is_rebuilt_as_finely_as_the_shapes_ask() {
        let corners: Vec<Vec3> = (0..8).map(|i| Vec3::new(if i & 1 == 0 { -1.0 } else { 1.0 }, if i & 2 == 0 { -1.0 } else { 1.0 }, if i & 4 == 0 { -1.0 } else { 1.0 })).collect();
        let faces: Vec<u32> = vec![0, 2, 1, 1, 2, 3, 4, 5, 6, 5, 7, 6, 0, 1, 4, 1, 5, 4, 2, 6, 3, 3, 6, 7, 0, 4, 2, 2, 4, 6, 1, 3, 5, 3, 7, 5];
        assert!((volume(&corners, &faces) - 8.0).abs() < 1e-4, "the box is wound outwards");
        let knob = piece(Kind::Ball, Vec3::splat(0.5), Vec3::new(0.0, 1.0, 0.0), Mode::Add, Join::Soft, 0.0);
        let build = Build::new().with(knob);
        let blended = blend_into(&build, &corners, &faces, 100.0, &|| false).unwrap();
        assert!(blended.whole && blended.kept == 0);
        assert!(blended.cell < 0.04, "cells of {}", blended.cell);
        assert!(edge_census(blended.positions.len(), &blended.indices).is_closed() && wound_once(&blended.indices));
        // The box and half a ball on top of it.
        let expected = 8.0 + 0.5 * 4.0 / 3.0 * std::f32::consts::PI * 0.125;
        let got = volume(&blended.positions, &blended.indices);
        assert!((got - expected).abs() < expected * 0.01, "{got} for {expected}");
    }

    /// A ball with lumps and fine wrinkles on it, as a sculpt has.
    fn lumpy(times: u32, seed: f32) -> (Vec<Vec3>, Vec<u32>) {
        let (mut positions, indices) = ball_mesh(times, 1.0, Vec3::ZERO);
        for p in &mut positions {
            let d = p.normalize();
            let lumps = (d.x * 5.0 + seed).sin() * (d.y * 4.0 - seed).cos() * 0.08 + (d.z * 7.0 + seed * 2.0).sin() * 0.05;
            let wrinkles = (d.x * 60.0).sin() * (d.y * 60.0 + seed).sin() * (d.z * 60.0).cos() * 0.008;
            *p = d * (1.0 + lumps + wrinkles);
        }
        (positions, indices)
    }

    /// Many shapes of every kind and join thrown at a lumpy sculpt from every side: each blend
    /// comes out closed, and nearly every one without the whole sculpt being rebuilt.
    #[test]
    fn shapes_thrown_at_a_lumpy_sculpt_all_blend() {
        let mesh = lumpy(5, 0.7);
        let mut seed = 2024u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        };
        let kinds = [Kind::Ball, Kind::Box, Kind::Cylinder, Kind::Cone, Kind::Capsule, Kind::Ring];
        let modes = [Mode::Add, Mode::Cut, Mode::Raise, Mode::Inset, Mode::Groove, Mode::Add, Mode::Cut];
        let joins = [Join::Soft, Join::Fillet, Join::Chamfer];
        let (mut whole, mut untouched, runs) = (0, 0, 60);
        for run in 0..runs {
            let mut build = Build::new();
            for _ in 0..1 + run % 3 {
                let at = Vec3::new(next(), next(), next()).normalize() * (1.0 + next() * 0.15);
                let half = Vec3::new(0.08 + next().abs() * 0.25, 0.08 + next().abs() * 0.25, 0.08 + next().abs() * 0.25);
                let pick = |n: usize, r: f32| ((r.abs() * n as f32) as usize).min(n - 1);
                let mut shape = piece(kinds[pick(6, next())], half, at, modes[pick(7, next())], joins[pick(3, next())], next().abs() * 0.1);
                shape.rotation = glam::Quat::from_euler(glam::EulerRot::XYZ, next() * 3.0, next() * 3.0, next() * 3.0);
                (shape.depth, shape.width, shape.round) = (0.03 + next().abs() * 0.05, 0.04 + next().abs() * 0.05, next().abs() * 0.05);
                build = build.with(shape);
            }
            match try_blend(&build, &mesh, 0.04) {
                Ok(blended) => {
                    assert!(edge_census(blended.positions.len(), &blended.indices).is_closed(), "run {run} closed");
                    assert!(wound_once(&blended.indices), "run {run} wound one way");
                    whole += blended.whole as usize;
                    if !blended.whole {
                        assert!(blended.kept > 0, "run {run}");
                        let off = furthest_off(&build, &mesh, &blended);
                        assert!(off < 1.0, "run {run}: {off} cells off");
                    }
                }
                Err(error) => {
                    assert_eq!(error, UNTOUCHED, "run {run}");
                    untouched += 1;
                }
            }
        }
        assert!(whole <= 2, "{whole} of {runs} rebuilt whole");
        assert!(untouched < runs / 2, "{untouched} of {runs} touched nothing");
    }

    /// How long a blend into a large sculpt takes. Run with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn timing_of_a_blend_into_a_large_sculpt() {
        for times in [7, 8] {
            let mesh = lumpy(times, 0.3);
            let horn = piece(Kind::Cone, Vec3::new(0.15, 0.4, 0.15), Vec3::new(0.0, 1.2, 0.0), Mode::Add, Join::Fillet, 0.06);
            let eye = piece(Kind::Ball, Vec3::splat(0.12), Vec3::new(0.3, 0.3, 0.9), Mode::Cut, Join::Soft, 0.02);
            let build = Build::new().with(horn).with(eye);
            let start = std::time::Instant::now();
            let blended = blend_into(&build, &mesh.0, &mesh.1, 400.0, &|| false).unwrap();
            let took = start.elapsed();
            eprintln!(
                "{} triangles: {took:.2?}, {} kept, {} in all, cell {:.4}, whole {}",
                mesh.1.len() / 3,
                blended.kept,
                blended.triangle_count(),
                blended.cell,
                blended.whole
            );
            assert!(edge_census(blended.positions.len(), &blended.indices).is_closed());
        }
    }

    #[test]
    fn shapes_that_take_all_of_the_sculpt_away_are_refused() {
        let mesh = ball_mesh(3, 0.3, Vec3::ZERO);
        let all = piece(Kind::Box, Vec3::splat(0.5), Vec3::ZERO, Mode::Cut, Join::Soft, 0.0);
        assert_eq!(try_blend(&Build::new().with(all), &mesh, 0.04).unwrap_err(), NOTHING_LEFT);
        // Keeping only what is inside a box that holds none of it comes to the same.
        let none = piece(Kind::Box, Vec3::splat(0.5), Vec3::new(3.0, 0.0, 0.0), Mode::Overlap, Join::Soft, 0.0);
        assert_eq!(try_blend(&Build::new().with(none), &mesh, 0.04).unwrap_err(), NOTHING_LEFT);
    }

    #[test]
    fn a_shape_that_swallows_the_sculpt_is_all_there_is() {
        let mesh = ball_mesh(3, 0.3, Vec3::ZERO);
        let all = piece(Kind::Box, Vec3::splat(0.5), Vec3::ZERO, Mode::Add, Join::Soft, 0.0);
        let build = Build::new().with(all);
        let blended = blend(&build, &mesh, 0.04);
        assert_eq!(blended.kept, 0);
        assert!((volume(&blended.positions, &blended.indices) - 1.0).abs() < 0.01);
    }
}
