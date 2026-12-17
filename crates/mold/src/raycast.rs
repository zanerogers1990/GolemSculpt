//! Fast thread-safe BVH raycaster and flat-array mesh statistics / cleanup.
//!
//! Built once per mesh and queried across all Rayon threads without heap allocation
//! per ray. Also provides watertightness, signed volume, connected-component crumb
//! removal, and seam-preserving Taubin cavity smoothing.

use glam::Vec3;
use rayon::prelude::*;
use sculpt_geom::{Aabb, TriMesh};

const LEAF_SIZE: usize = 8;

#[derive(Clone, Copy)]
struct Node {
    min: Vec3,
    max: Vec3,
    first: u32,
    count: u32,
}

/// Ray hit result.
#[derive(Clone, Copy, Debug)]
pub struct RayHit {
    pub t: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub triangle: u32,
}

/// Flat bounding-volume hierarchy optimized for parallel ray queries.
#[derive(Default)]
pub struct RayBvh {
    nodes: Vec<Node>,
    tris: Vec<[Vec3; 3]>,
    tri_ids: Vec<u32>,
}

impl RayBvh {
    pub fn build(positions: &[Vec3], indices: &[u32]) -> Self {
        let tri_count = indices.len() / 3;
        if tri_count == 0 {
            return Self::default();
        }
        let mut items: Vec<(u32, [Vec3; 3], Vec3, Aabb)> = (0..tri_count)
            .into_par_iter()
            .map(|t| {
                let a = positions[indices[3 * t] as usize];
                let b = positions[indices[3 * t + 1] as usize];
                let c = positions[indices[3 * t + 2] as usize];
                let mut bb = Aabb::EMPTY;
                bb.grow(a);
                bb.grow(b);
                bb.grow(c);
                let cen = (a + b + c) * (1.0 / 3.0);
                (t as u32, [a, b, c], cen, bb)
            })
            .collect();

        let mut nodes = Vec::with_capacity(tri_count);
        let mut tris = Vec::with_capacity(tri_count);
        let mut tri_ids = Vec::with_capacity(tri_count);
        build_node(&mut items, &mut nodes, &mut tris, &mut tri_ids);
        Self { nodes, tris, tri_ids }
    }

    pub fn from_mesh(mesh: &TriMesh) -> Self {
        Self::build(&mesh.positions, &mesh.indices)
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Nearest hit along `origin + t * dir` for `0 < t <= max_t`.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<RayHit> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv = Vec3::new(safe_inv(dir.x), safe_inv(dir.y), safe_inv(dir.z));
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        stack[0] = 0;

        let mut best_t = max_t;
        let mut best_tri = u32::MAX;
        let mut best_n = Vec3::ZERO;

        while sp > 0 {
            sp -= 1;
            let ni = stack[sp] as usize;
            let node = self.nodes[ni];
            if !slab_hit(origin, inv, node.min, node.max, best_t) {
                continue;
            }
            if node.count > 0 {
                let start = node.first as usize;
                let end = start + node.count as usize;
                for slot in start..end {
                    let [a, b, c] = self.tris[slot];
                    if let Some(t) = ray_triangle(origin, dir, a, b, c, best_t) {
                        best_t = t;
                        best_tri = self.tri_ids[slot];
                        best_n = (b - a).cross(c - a).normalize_or_zero();
                    }
                }
            } else {
                let left = (ni + 1) as u32;
                let right = node.first;
                if sp + 2 <= stack.len() {
                    stack[sp] = right;
                    stack[sp + 1] = left;
                    sp += 2;
                }
            }
        }

        if best_tri == u32::MAX {
            None
        } else {
            Some(RayHit {
                t: best_t,
                point: origin + dir * best_t,
                normal: best_n,
                triangle: best_tri,
            })
        }
    }

    /// Fast boolean test: does the ray hit any triangle within `max_t`?
    pub fn any_hit(&self, origin: Vec3, dir: Vec3, max_t: f32) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let inv = Vec3::new(safe_inv(dir.x), safe_inv(dir.y), safe_inv(dir.z));
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        stack[0] = 0;

        while sp > 0 {
            sp -= 1;
            let ni = stack[sp] as usize;
            let node = self.nodes[ni];
            if !slab_hit(origin, inv, node.min, node.max, max_t) {
                continue;
            }
            if node.count > 0 {
                let start = node.first as usize;
                let end = start + node.count as usize;
                for slot in start..end {
                    let [a, b, c] = self.tris[slot];
                    if ray_triangle(origin, dir, a, b, c, max_t).is_some() {
                        return true;
                    }
                }
            } else {
                let left = (ni + 1) as u32;
                let right = node.first;
                if sp + 2 <= stack.len() {
                    stack[sp] = right;
                    stack[sp + 1] = left;
                    sp += 2;
                }
            }
        }
        false
    }

    /// Odd-even ray parity test for inside/outside.
    pub fn parity_inside(&self, p: Vec3) -> bool {
        let dir = Vec3::new(0.2673, 0.5345, 0.8018).normalize();
        let mut o = p;
        let mut hits = 0u32;
        for _ in 0..256 {
            let Some(h) = self.raycast(o, dir, f32::INFINITY) else {
                break;
            };
            hits += 1;
            o = h.point + dir * 1e-4;
        }
        hits % 2 == 1
    }
}

fn build_node(
    items: &mut [(u32, [Vec3; 3], Vec3, Aabb)],
    nodes: &mut Vec<Node>,
    tris: &mut Vec<[Vec3; 3]>,
    tri_ids: &mut Vec<u32>,
) -> u32 {
    let mut bb = Aabb::EMPTY;
    let mut cb = Aabb::EMPTY;
    for (_, _, c, b) in items.iter() {
        bb = Aabb::union(bb, *b);
        cb.grow(*c);
    }
    let idx = nodes.len() as u32;
    if items.len() <= LEAF_SIZE {
        let first = tris.len() as u32;
        for (id, tri, _, _) in items.iter() {
            tris.push(*tri);
            tri_ids.push(*id);
        }
        nodes.push(Node { min: bb.min, max: bb.max, first, count: items.len() as u32 });
        return idx;
    }

    let ext = cb.max - cb.min;
    let axis = if ext.x >= ext.y && ext.x >= ext.z {
        0
    } else if ext.y >= ext.z {
        1
    } else {
        2
    };
    let mid = items.len() / 2;
    items.select_nth_unstable_by(mid, |a, b| {
        a.2[axis].partial_cmp(&b.2[axis]).unwrap_or(std::cmp::Ordering::Equal)
    });

    nodes.push(Node { min: bb.min, max: bb.max, first: 0, count: 0 });
    let (left_slice, right_slice) = items.split_at_mut(mid);
    let _left = build_node(left_slice, nodes, tris, tri_ids);
    let right = build_node(right_slice, nodes, tris, tri_ids);
    nodes[idx as usize].first = right;
    idx
}

#[inline]
fn safe_inv(v: f32) -> f32 {
    if v.abs() < 1e-12 { 1e12_f32.copysign(v) } else { 1.0 / v }
}

#[inline]
fn slab_hit(o: Vec3, inv: Vec3, min: Vec3, max: Vec3, max_t: f32) -> bool {
    let t0 = (min - o) * inv;
    let t1 = (max - o) * inv;
    let tmin = t0.min(t1).max_element().max(0.0);
    let tmax = t0.max(t1).min_element().min(max_t);
    tmin <= tmax
}

#[inline]
fn ray_triangle(o: Vec3, d: Vec3, a: Vec3, b: Vec3, c: Vec3, max_t: f32) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let h = d.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv_det = 1.0 / det;
    let s = o - a;
    let u = inv_det * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = inv_det * d.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = inv_det * e2.dot(q);
    if t > 1e-6 && t < max_t { Some(t) } else { None }
}

/// Summary statistics of a triangle mesh.
#[derive(Clone, Copy, Debug, Default)]
pub struct MeshStats {
    pub volume: f64,
    pub bad_edges: usize,
    pub triangles: usize,
    pub vertices: usize,
    pub shells: usize,
}

/// Fast parallel volume, manifoldness, and shell count.
pub fn mesh_stats(mesh: &TriMesh) -> MeshStats {
    let nv = mesh.positions.len();
    let nt = mesh.indices.len() / 3;
    if nv == 0 || nt == 0 {
        return MeshStats::default();
    }

    let vol6: f64 = (0..nt)
        .into_par_iter()
        .map(|t| {
            let a = mesh.positions[mesh.indices[3 * t] as usize].as_dvec3();
            let b = mesh.positions[mesh.indices[3 * t + 1] as usize].as_dvec3();
            let c = mesh.positions[mesh.indices[3 * t + 2] as usize].as_dvec3();
            a.dot(b.cross(c))
        })
        .sum();

    let census = sculpt_geom::edge_census(nv, &mesh.indices);
    let bad_edges = census.open + census.crowded;
    let shells = count_shells(nv, &mesh.indices);

    MeshStats {
        volume: vol6.abs() / 6.0,
        bad_edges,
        triangles: nt,
        vertices: nv,
        shells,
    }
}

/// Connected-component labels per vertex via union-find.
pub fn vertex_components(nv: usize, indices: &[u32]) -> Vec<u32> {
    let mut parent: Vec<u32> = (0..nv as u32).collect();
    fn find(p: &mut [u32], mut x: u32) -> u32 {
        while p[x as usize] != x {
            p[x as usize] = p[p[x as usize] as usize];
            x = p[x as usize];
        }
        x
    }
    fn union(p: &mut [u32], a: u32, b: u32) {
        let ra = find(p, a);
        let rb = find(p, b);
        if ra != rb {
            if ra < rb {
                p[rb as usize] = ra;
            } else {
                p[ra as usize] = rb;
            }
        }
    }
    for tri in indices.chunks_exact(3) {
        union(&mut parent, tri[0], tri[1]);
        union(&mut parent, tri[1], tri[2]);
    }
    for i in 0..nv {
        parent[i] = find(&mut parent, i as u32);
    }
    parent
}

/// Number of disconnected triangle shells in the mesh.
pub fn count_shells(nv: usize, indices: &[u32]) -> usize {
    if nv == 0 || indices.len() < 3 {
        return 0;
    }
    let labels = vertex_components(nv, indices);
    let mut used = vec![false; nv];
    for &i in indices {
        used[i as usize] = true;
    }
    let mut roots: Vec<u32> = labels
        .iter()
        .enumerate()
        .filter_map(|(i, &r)| used[i].then_some(r))
        .collect();
    roots.sort_unstable();
    roots.dedup();
    roots.len()
}

/// Remove disconnected shells whose bounding-box diagonal is smaller than `frac` of the largest shell.
/// Returns `(cleaned_mesh, shells_removed)`.
pub fn drop_crumbs(mesh: &TriMesh, frac: f32) -> (TriMesh, usize) {
    if frac <= 0.0 || mesh.positions.is_empty() || mesh.indices.len() < 3 {
        return (mesh.clone(), 0);
    }
    let nv = mesh.positions.len();
    let labels = vertex_components(nv, &mesh.indices);
    let mut bounds: std::collections::HashMap<u32, Aabb> = std::collections::HashMap::new();
    for &vi in &mesh.indices {
        let r = labels[vi as usize];
        bounds.entry(r).or_insert(Aabb::EMPTY).grow(mesh.positions[vi as usize]);
    }
    if bounds.len() < 2 {
        return (mesh.clone(), 0);
    }
    let mut max_diag = 0.0f32;
    let mut diags: std::collections::HashMap<u32, f32> = std::collections::HashMap::with_capacity(bounds.len());
    for (r, bb) in &bounds {
        let d = (bb.max - bb.min).length();
        max_diag = max_diag.max(d);
        diags.insert(*r, d);
    }
    let threshold = frac * max_diag;
    let removed = diags.values().filter(|&&d| d < threshold).count();
    if removed == 0 || removed == diags.len() {
        return (mesh.clone(), 0);
    }

    let mut new_indices = Vec::with_capacity(mesh.indices.len());
    for tri in mesh.indices.chunks_exact(3) {
        let r = labels[tri[0] as usize];
        if diags.get(&r).copied().unwrap_or(0.0) >= threshold {
            new_indices.extend_from_slice(tri);
        }
    }
    (compact_mesh(&mesh.positions, &new_indices), removed)
}

/// Compact unreferenced vertices from a triangle mesh.
pub fn compact_mesh(positions: &[Vec3], indices: &[u32]) -> TriMesh {
    let mut remap = vec![u32::MAX; positions.len()];
    let mut out_pos = Vec::new();
    let mut out_idx = Vec::with_capacity(indices.len());
    for &vi in indices {
        let slot = &mut remap[vi as usize];
        if *slot == u32::MAX {
            *slot = out_pos.len() as u32;
            out_pos.push(positions[vi as usize]);
        }
        out_idx.push(*slot);
    }
    TriMesh::new(out_pos, out_idx)
}

/// Taubin lambda/mu smoothing on masked vertices (alternates shrink and expand so the cavity does not deflate).
pub fn taubin_smooth_masked(mesh: &mut TriMesh, mask: &[bool], passes: usize, lambda: f32, clamp_dist: f32) -> f32 {
    let n = mesh.positions.len();
    if n == 0 || passes == 0 || mask.len() != n || !mask.iter().any(|&m| m) {
        return 0.0;
    }
    let mut neighbors: Vec<Vec<u32>> = vec![Vec::new(); n];
    for tri in mesh.indices.chunks_exact(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]];
        neighbors[a as usize].push(b);
        neighbors[a as usize].push(c);
        neighbors[b as usize].push(a);
        neighbors[b as usize].push(c);
        neighbors[c as usize].push(a);
        neighbors[c as usize].push(b);
    }
    for nb in &mut neighbors {
        nb.sort_unstable();
        nb.dedup();
    }

    let orig = mesh.positions.clone();
    let mut cur = mesh.positions.clone();
    let mut next = vec![Vec3::ZERO; n];
    let mu = -1.02 * lambda;

    for _ in 0..passes {
        for &step in &[lambda, mu] {
            next.par_iter_mut().enumerate().for_each(|(i, dst)| {
                if !mask[i] || neighbors[i].is_empty() {
                    *dst = cur[i];
                    return;
                }
                let mut sum = Vec3::ZERO;
                for &j in &neighbors[i] {
                    sum += cur[j as usize];
                }
                let avg = sum / (neighbors[i].len() as f32);
                *dst = cur[i] + (avg - cur[i]) * step;
            });
            std::mem::swap(&mut cur, &mut next);
        }
    }

    let mut max_move = 0.0f32;
    for i in 0..n {
        let mut d = cur[i] - orig[i];
        let len = d.length();
        if clamp_dist > 0.0 && len > clamp_dist {
            d *= clamp_dist / len;
            cur[i] = orig[i] + d;
        }
        max_move = max_move.max((cur[i] - orig[i]).length());
    }
    mesh.positions = cur;
    max_move
}
