//! A build's field sampled only where its surface can be, read by surface extraction directly.
//!
//! The lattice is cut into bricks, found by halving it like an octree. At each box only the
//! pieces that can matter there are kept ([`Field::prune`]), and the field is asked once at its
//! centre: since the field changes no faster than [`Field::lipschitz`] times the distance, a value
//! further from zero than that times the box's reach shows the surface cannot pass through the box,
//! and the whole box takes that sign without another sample. So the work follows the surface's
//! area, not the lattice's volume, and each sample near the surface is asked of the few pieces
//! close to it rather than all of them.
//!
//! The bricks left are sampled in full, and where the sign changes along a lattice edge the
//! crossing is found on the field itself (regula falsi), with the normal from the field's slope
//! there, once per edge. Extraction places each vertex on the planes those normals describe, so a
//! box keeps its edges and corners and a crisp cut keeps its rim, where crossings read off a line
//! between two samples would round them.

use glam::Vec3;
use rayon::prelude::*;
use sculpt_volume::sdf::MIN_MAGNITUDE;
use sculpt_volume::topology::{self, EDGE_A};
use sculpt_volume::{CellSource, Grid, Hermite};

use crate::field::{FAR, Field};

/// Samples along each side of a brick. A power of two that divides 64, so a brick's row of bits
/// never straddles two words of a lattice row.
const BRICK: usize = 4;

/// What a brick is in [`Sampled::map`] when it is not one of the sampled ones.
const OUTSIDE: u32 = u32::MAX;
const INSIDE: u32 = u32::MAX - 1;

pub(crate) const STOPPED: &str = "The build was stopped before it finished.";

/// The field sampled brick by brick, ready to be extracted.
pub(crate) struct Sampled<'a> {
    field: &'a Field,
    grid: Grid,
    /// Bricks along each axis.
    bricks: [usize; 3],
    /// For each brick, x fastest: [`OUTSIDE`], [`INSIDE`], or which of `leaves` it is.
    map: Vec<u32>,
    leaves: Vec<Leaf>,
    /// The step the field's slope is read over.
    step: f32,
    /// How near zero the field must read on a crossing to stop looking for it.
    tolerance: f32,
}

/// A brick the surface may pass through, sampled in full.
struct Leaf {
    /// Its first sample.
    origin: [usize; 3],
    /// The pieces its neighbourhood needs, and the value they start from.
    ops: Vec<u32>,
    start: f32,
    /// The field at each of its samples, x fastest; [`FAR`] past the lattice's end.
    values: Vec<f32>,
    /// Inside bits, a row of `BRICK` for each (y, z).
    bits: [u8; BRICK * BRICK],
    /// Where the surface crosses the edges leaving its samples upwards, in order of `key`.
    crossings: Vec<Crossing>,
}

#[derive(Clone, Copy, Debug)]
struct Crossing {
    /// The sample within the brick times three, plus the edge's axis.
    key: u16,
    t: f32,
    normal: Vec3,
}

/// A box of the octree still to be looked at.
struct Node {
    lo: [usize; 3],
    /// Samples along each side.
    size: usize,
    ops: Vec<u32>,
    start: f32,
}

enum Visit {
    Nothing,
    /// The box at `lo` of `size` samples, wholly inside or wholly outside.
    Uniform([usize; 3], usize, bool),
    Split(Vec<Node>),
    Leaf(Leaf),
}

/// The coordinate of sample `i` along `axis`, for any `i`, even one before the lattice starts.
#[inline]
fn coord(grid: &Grid, axis: usize, i: i64) -> f32 {
    ((grid.lo[axis] as i64 + i) as f32 + 0.5) * grid.cell
}

#[inline]
fn local_index(x: usize, y: usize, z: usize) -> usize {
    x + BRICK * (y + BRICK * z)
}

/// Samples `field` on `grid` where its surface can be. `cancel` is asked now and then; when it
/// says so the work stops with [`STOPPED`].
pub(crate) fn sample<'a>(field: &'a Field, grid: &Grid, cancel: &(dyn Fn() -> bool + Sync)) -> Result<Sampled<'a>, String> {
    let n = grid.n;
    let bricks = n.map(|n| n.div_ceil(BRICK));
    let mut size = BRICK;
    while size < n.into_iter().max().unwrap_or(1) {
        size *= 2;
    }
    let step = grid.cell / 64.0;
    let mut frontier = vec![Node { lo: [0; 3], size, ops: field.every_part(), start: FAR }];
    let (mut uniform, mut leaves) = (Vec::new(), Vec::new());
    while !frontier.is_empty() {
        if cancel() {
            return Err(STOPPED.into());
        }
        let visits: Vec<Visit> = frontier.into_par_iter().map(|node| visit(field, grid, step, node, cancel)).collect();
        frontier = Vec::new();
        for visit in visits {
            match visit {
                Visit::Nothing => {}
                Visit::Uniform(lo, size, inside) => uniform.push((lo, size, inside)),
                Visit::Split(children) => frontier.extend(children),
                Visit::Leaf(leaf) => leaves.push(leaf),
            }
        }
    }
    if cancel() {
        return Err(STOPPED.into());
    }

    let mut map = vec![OUTSIDE; bricks[0] * bricks[1] * bricks[2]];
    for (lo, size, _) in uniform.into_iter().filter(|(_, _, inside)| *inside) {
        let from = lo.map(|l| l / BRICK);
        let to = [0, 1, 2].map(|a| ((lo[a] + size) / BRICK).clamp(0, bricks[a]));
        for bz in from[2]..to[2] {
            for by in from[1]..to[1] {
                let row = bricks[0] * (by + bricks[1] * bz);
                map[row + from[0]..row + to[0]].fill(INSIDE);
            }
        }
    }
    for (index, leaf) in leaves.iter().enumerate() {
        let b = leaf.origin.map(|o| o / BRICK);
        map[b[0] + bricks[0] * (b[1] + bricks[1] * b[2])] = index as u32;
    }

    let mut sampled = Sampled { field, grid: *grid, bricks, map, leaves, step, tolerance: grid.cell * 1e-5 };
    let crossings: Vec<Vec<Crossing>> = sampled.leaves.par_iter().map(|leaf| sampled.leaf_crossings(leaf)).collect();
    for (leaf, crossings) in sampled.leaves.iter_mut().zip(crossings) {
        leaf.crossings = crossings;
    }
    if cancel() {
        return Err(STOPPED.into());
    }
    Ok(sampled)
}

/// Looks at one box: drops the pieces it does not need, then settles it as all one sign, splits
/// it, or samples it as a brick.
fn visit(field: &Field, grid: &Grid, step: f32, node: Node, cancel: &(dyn Fn() -> bool + Sync)) -> Visit {
    let n = grid.n;
    if (0..3).any(|a| node.lo[a] >= n[a]) {
        return Visit::Nothing;
    }
    // The samples the box owns and one more on every side, since a sign change on any edge
    // leaving them needs the box sampled; and room for the slope's step round that.
    let low = Vec3::from_array([0, 1, 2].map(|a| coord(grid, a, node.lo[a] as i64 - 1) - 2.0 * step));
    let high = Vec3::from_array([0, 1, 2].map(|a| coord(grid, a, (node.lo[a] + node.size) as i64) + 2.0 * step));
    let centre = (low + high) * 0.5;
    // A hair wider than the box, against rounding in the comparisons that use it.
    let radius = (high - low).length() * 0.5 * 1.001 + grid.cell * 1e-4;
    let pruned = field.prune(&node.ops, node.start, centre, radius);
    if pruned.centre.abs() >= field.lipschitz() * radius {
        return Visit::Uniform(node.lo, node.size, pruned.centre < 0.0);
    }
    if node.size > BRICK {
        let half = node.size / 2;
        let children = (0..8)
            .map(|c| [0, 1, 2].map(|a| node.lo[a] + (c >> a & 1) * half))
            .filter(|lo| (0..3).all(|a| lo[a] < n[a]))
            .map(|lo| Node { lo, size: half, ops: pruned.ops.clone(), start: pruned.start })
            .collect();
        return Visit::Split(children);
    }
    if cancel() {
        return Visit::Nothing;
    }
    Visit::Leaf(sample_brick(field, grid, node.lo, pruned.ops, pruned.start))
}

/// Every sample of the brick at `origin`, and its inside bits. Samples on the lattice's border
/// are made outside, as extraction requires.
fn sample_brick(field: &Field, grid: &Grid, origin: [usize; 3], ops: Vec<u32>, start: f32) -> Leaf {
    let n = grid.n;
    let mut values = vec![FAR; BRICK * BRICK * BRICK];
    let mut bits = [0u8; BRICK * BRICK];
    for z in 0..BRICK {
        let k = origin[2] + z;
        for y in 0..BRICK {
            let j = origin[1] + y;
            if j >= n[1] || k >= n[2] {
                continue;
            }
            for x in (0..BRICK).take_while(|x| origin[0] + x < n[0]) {
                let i = origin[0] + x;
                let v = field.evaluate(&ops, start, grid.position(i, j, k));
                let border = i == 0 || j == 0 || k == 0 || i + 1 == n[0] || j + 1 == n[1] || k + 1 == n[2];
                // An inside value of exactly zero would read as outside.
                let v = if border {
                    v.abs().max(MIN_MAGNITUDE)
                } else if v <= 0.0 {
                    v.min(-MIN_MAGNITUDE)
                } else {
                    v
                };
                values[local_index(x, y, z)] = v;
                bits[y + BRICK * z] |= ((v < 0.0) as u8) << x;
            }
        }
    }
    Leaf { origin, ops, start, values, bits, crossings: Vec::new() }
}

/// Where the field `f` crosses zero between `a` (reading `fa`) and `b` (reading `fb`, of the other
/// sign), as a fraction of the way: regula falsi, the Illinois way, which closes in from both ends
/// even where the field bends at a crease.
fn crossing(f: impl Fn(Vec3) -> f32, a: Vec3, b: Vec3, fa: f32, fb: f32, tolerance: f32) -> f32 {
    let (mut t0, mut f0, mut t1, mut f1) = (0.0f32, fa, 1.0f32, fb);
    let mut last_side = 0i8;
    let mut t = 0.5;
    for _ in 0..24 {
        t = (t0 * f1 - t1 * f0) / (f1 - f0);
        if !(t > t0 && t < t1) {
            t = 0.5 * (t0 + t1);
        }
        let ft = f(a.lerp(b, t));
        if ft.abs() <= tolerance || t1 - t0 <= 1e-5 {
            break;
        }
        if (ft <= 0.0) == (f0 <= 0.0) {
            (t0, f0) = (t, ft);
            if last_side == -1 {
                f1 *= 0.5;
            }
            last_side = -1;
        } else {
            (t1, f1) = (t, ft);
            if last_side == 1 {
                f0 *= 0.5;
            }
            last_side = 1;
        }
    }
    t
}

/// Which way is out at `p`: the field's slope over a step of `h`, from the four corners of a
/// tetrahedron round it, which is four readings where a centred difference takes six.
///
/// A crossing a hair from a crease reads both faces' slopes at once and gets a normal that is
/// neither, which pulls the vertex placed from it off the crease. A distance changes at rate 1 on
/// either face, but the average of two such slopes is shorter, so a short slope is read again over
/// a far smaller step, as small as single precision allows at that distance from the origin, and
/// kept if it is the longer.
fn slope(f: impl Fn(Vec3) -> f32, p: Vec3, h: f32) -> Vec3 {
    const CORNERS: [Vec3; 4] =
        [Vec3::new(1.0, -1.0, -1.0), Vec3::new(-1.0, -1.0, 1.0), Vec3::new(-1.0, 1.0, -1.0), Vec3::new(1.0, 1.0, 1.0)];
    let read = |h: f32| {
        let sum = CORNERS.iter().map(|&k| k * f(p + k * h)).sum::<Vec3>();
        (sum, sum.length() / (4.0 * h))
    };
    let floor = 2.5e-5 * p.abs().max_element().max(h);
    let h = h.max(floor);
    let (wide, rate) = read(h);
    let fine_h = (h / 16.0).max(floor);
    if rate > 0.999 || fine_h >= h {
        return wide.normalize_or_zero();
    }
    let (fine, fine_rate) = read(fine_h);
    if fine_rate > rate + 0.01 { fine.normalize_or_zero() } else { wide.normalize_or_zero() }
}

impl Sampled<'_> {
    /// Whether any sample is inside.
    pub(crate) fn has_inside(&self) -> bool {
        self.map.contains(&INSIDE) || self.leaves.iter().any(|leaf| leaf.bits.iter().any(|&b| b != 0))
    }

    #[inline]
    fn brick(&self, at: [usize; 3]) -> u32 {
        let b = at.map(|a| a / BRICK);
        self.map[b[0] + self.bricks[0] * (b[1] + self.bricks[1] * b[2])]
    }

    #[inline]
    fn leaf_of(&self, at: [usize; 3]) -> Option<&Leaf> {
        let brick = self.brick(at);
        (brick < INSIDE).then(|| &self.leaves[brick as usize])
    }

    /// The stored value of the sample at `at`, or [`FAR`] of the right sign in a brick that was
    /// never sampled.
    fn value(&self, at: [usize; 3]) -> f32 {
        match self.brick(at) {
            OUTSIDE => FAR,
            INSIDE => -FAR,
            leaf => self.leaves[leaf as usize].values[local_index(at[0] % BRICK, at[1] % BRICK, at[2] % BRICK)],
        }
    }

    /// The crossings on the edges leaving `leaf`'s samples upwards.
    fn leaf_crossings(&self, leaf: &Leaf) -> Vec<Crossing> {
        let (grid, n) = (&self.grid, self.grid.n);
        let f = |p: Vec3| self.field.evaluate(&leaf.ops, leaf.start, p);
        let mut out = Vec::new();
        for z in 0..BRICK {
            for y in 0..BRICK {
                for x in 0..BRICK {
                    let at = [leaf.origin[0] + x, leaf.origin[1] + y, leaf.origin[2] + z];
                    if (0..3).any(|a| at[a] >= n[a]) {
                        continue;
                    }
                    let local = local_index(x, y, z);
                    let v = leaf.values[local];
                    for axis in 0..3 {
                        let mut up = at;
                        up[axis] += 1;
                        if up[axis] >= n[axis] {
                            continue;
                        }
                        let w = if [x, y, z][axis] + 1 < BRICK { leaf.values[local + [1, BRICK, BRICK * BRICK][axis]] } else { self.value(up) };
                        if (v < 0.0) == (w < 0.0) {
                            continue;
                        }
                        let (a, b) = (grid.position(at[0], at[1], at[2]), grid.position(up[0], up[1], up[2]));
                        let t = crossing(f, a, b, v, w, self.tolerance);
                        let normal = slope(f, a.lerp(b, t), self.step);
                        out.push(Crossing { key: (local * 3 + axis) as u16, t, normal });
                    }
                }
            }
        }
        out
    }

    /// The crossing on the edge from `at` one step up `axis`, found on the whole field. For the
    /// rare edge no brick answers for: one that a sample lying exactly on the surface left
    /// unrecorded, or the far face of a cell a mirror plane passes through, which extraction
    /// replaces with its twin.
    fn crossing_on_demand(&self, at: [usize; 3], axis: usize, lower_inside: bool) -> (f32, Vec3) {
        let mut up = at;
        up[axis] += 1;
        let (a, b) = (self.grid.position(at[0], at[1], at[2]), self.grid.position(up[0], up[1], up[2]));
        let f = |p: Vec3| self.field.distance(p);
        let signed = |v: f32, inside: bool| if inside { v.min(-MIN_MAGNITUDE) } else { v.max(MIN_MAGNITUDE) };
        let t = crossing(f, a, b, signed(f(a), lower_inside), signed(f(b), !lower_inside), self.tolerance);
        (t, slope(f, a.lerp(b, t), self.step))
    }
}

impl CellSource for Sampled<'_> {
    fn row(&self, j: usize, k: usize, out: &mut [u64], _scratch: &mut Vec<u64>) -> bool {
        out.fill(0);
        let n = self.grid.n;
        if j == 0 || k == 0 || j + 1 >= n[1] || k + 1 >= n[2] {
            return false;
        }
        let row = self.bricks[0] * (j / BRICK + self.bricks[1] * (k / BRICK));
        let within = j % BRICK + BRICK * (k % BRICK);
        let full = (1u64 << BRICK) - 1;
        let mut any = false;
        for (bx, &brick) in self.map[row..row + self.bricks[0]].iter().enumerate() {
            let bits = match brick {
                OUTSIDE => 0,
                INSIDE => full,
                leaf => self.leaves[leaf as usize].bits[within] as u64,
            };
            let bit = bx * BRICK;
            if bits != 0 && bit / 64 < out.len() {
                out[bit / 64] |= bits << (bit % 64);
                any = true;
            }
        }
        if !any {
            return false;
        }
        // The two ends of the row are on the lattice's border.
        out[0] &= !1;
        let last = n[0] - 1;
        out[last / 64] &= (1u64 << (last % 64)) - 1;
        out[last / 64 + 1..].fill(0);
        out.iter().any(|&w| w != 0)
    }

    fn hermite(&self, cell: [usize; 3], mask: u8, out: &mut Hermite) {
        for e in (0..12).filter(|&e| topology::edge_crosses(mask, e)) {
            let corner = EDGE_A[e];
            let at = [cell[0] + (corner & 1), cell[1] + (corner >> 1 & 1), cell[2] + (corner >> 2 & 1)];
            let axis = e / 4;
            let found = self.leaf_of(at).and_then(|leaf| {
                let key = (local_index(at[0] % BRICK, at[1] % BRICK, at[2] % BRICK) * 3 + axis) as u16;
                leaf.crossings.binary_search_by_key(&key, |c| c.key).ok().map(|i| leaf.crossings[i])
            });
            (out.t[e], out.normal[e]) = match found {
                Some(c) => (c.t, c.normal),
                None => self.crossing_on_demand(at, axis, mask >> corner & 1 != 0),
            };
        }
    }

    fn corner_values(&self, cell: [usize; 3], mask: u8) -> [f32; 8] {
        std::array::from_fn(|c| {
            let at = [cell[0] + (c & 1), cell[1] + (c >> 1 & 1), cell[2] + (c >> 2 & 1)];
            let v = match self.leaf_of(at) {
                Some(_) => self.value(at),
                None => self.field.distance(self.grid.position(at[0], at[1], at[2])),
            };
            if mask >> c & 1 != 0 { v.min(-MIN_MAGNITUDE) } else { v.max(MIN_MAGNITUDE) }
        })
    }
}
