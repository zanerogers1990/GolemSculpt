//! Fast parallel obstacle-avoiding A* channel routing, tip detection, Auto Vents, and Comb Vents.
//!
//! Operates on a 2D grid over the parting surface `(R, E)`, with obstacle distances computed
//! in parallel via `sculpt_volume::TriangleBvh` + `rayon`. Found paths are string-pulled,
//! corner-filleted, and draped onto the parting surface.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use glam::{Vec2, Vec3};
use rayon::prelude::*;
use sculpt_geom::TriMesh;
use sculpt_geom::units::{from_millimetres as mm, to_millimetres as to_mm};
use sculpt_volume::TriangleBvh;

use crate::channels::{Channel, ChannelKind};
use crate::frame::BlockBounds;
use crate::parting::PartingSurface;
use crate::settings::{BlockSide, MoldSettings};

/// A detected last-to-fill tip on a model (leg, claw, or tail tip).
#[derive(Clone, Debug)]
pub struct VentTip {
    pub tip_world: Vec3,
    pub start_world: Vec3,
    pub geo_mm: f32,
}

/// Result of routing a single channel.
#[derive(Clone, Debug)]
pub struct RouteResult {
    pub ok: bool,
    pub reason: String,
    pub world_points: Vec<Vec3>,
    pub frame_points: Vec<Vec2>,
    pub length_mm: f32,
    pub cells_visited: usize,
}

/// Goal for a route: either a block edge or a specific world point.
#[derive(Clone, Copy, Debug)]
pub enum RouteGoal {
    Edge(BlockSide),
    Point(Vec3),
}

/// Find last-to-fill tips on `mesh` by running Dijkstra geodesic distance from `gate_world`
/// over the mesh edges, then keeping prominent local maxima spaced at least `min_sep_mm` apart.
pub fn find_vent_points(
    mesh: &TriMesh,
    parting: &PartingSurface,
    gate_world: Vec3,
    min_sep_mm: f32,
    prominence_mm: f32,
    inset_mm: f32,
) -> Vec<VentTip> {
    let nv = mesh.positions.len();
    if nv == 0 || mesh.indices.len() < 3 {
        return Vec::new();
    }

    // Build adjacency list with edge lengths.
    let mut adj: Vec<Vec<(u32, f32)>> = vec![Vec::new(); nv];
    for tri in mesh.indices.chunks_exact(3) {
        let edges = [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])];
        for (a, b) in edges {
            let d = (mesh.positions[a as usize] - mesh.positions[b as usize]).length();
            adj[a as usize].push((b, d));
            adj[b as usize].push((a, d));
        }
    }

    // Seed Dijkstra at the vertex closest to `gate_world`.
    let seed = mesh
        .positions
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            a.distance_squared(gate_world)
                .partial_cmp(&b.distance_squared(gate_world))
                .unwrap_or(Ordering::Equal)
        })
        .map(|(i, _)| i)
        .unwrap_or(0);

    #[derive(Clone, Copy)]
    struct State {
        d: f32,
        v: usize,
    }
    impl PartialEq for State {
        fn eq(&self, other: &Self) -> bool {
            self.d == other.d
        }
    }
    impl Eq for State {}
    impl PartialOrd for State {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Ord for State {
        fn cmp(&self, other: &Self) -> Ordering {
            other.d.partial_cmp(&self.d).unwrap_or(Ordering::Equal)
        }
    }

    let mut dist = vec![f32::INFINITY; nv];
    let mut parent = vec![usize::MAX; nv];
    dist[seed] = 0.0;
    let mut heap = BinaryHeap::new();
    heap.push(State { d: 0.0, v: seed });

    while let Some(State { d, v }) = heap.pop() {
        if d > dist[v] {
            continue;
        }
        for &(nb, w) in &adj[v] {
            let nd = d + w;
            if nd < dist[nb as usize] {
                dist[nb as usize] = nd;
                parent[nb as usize] = v;
                heap.push(State { d: nd, v: nb as usize });
            }
        }
    }

    // Local maxima: vertices whose geodesic distance exceeds all their 1-ring neighbors.
    let min_prom = mm(prominence_mm);
    let mut cands: Vec<usize> = (0..nv)
        .filter(|&v| {
            let dv = dist[v];
            dv.is_finite() && dv > min_prom && adj[v].iter().all(|&(nb, _)| dv >= dist[nb as usize])
        })
        .collect();
    cands.sort_unstable_by(|&a, &b| dist[b].partial_cmp(&dist[a]).unwrap_or(Ordering::Equal));

    let min_sep_sq = mm(min_sep_mm).powi(2);
    let inset = mm(inset_mm);
    let mut chosen: Vec<VentTip> = Vec::new();

    for v in cands {
        let tip_w = mesh.positions[v];
        if chosen.iter().any(|c| c.tip_world.distance_squared(tip_w) < min_sep_sq) {
            continue;
        }
        // Walk back along Dijkstra parent chain by `inset` to place the vent start cleanly inside the tip.
        let mut cur = v;
        let mut walked = 0.0f32;
        while parent[cur] != usize::MAX && walked < inset {
            let p = parent[cur];
            walked += (mesh.positions[cur] - mesh.positions[p]).length();
            cur = p;
        }
        let start_w = parting.drape_point(mesh.positions[cur]);
        chosen.push(VentTip {
            tip_world: tip_w,
            start_world: start_w,
            geo_mm: to_mm(dist[v]),
        });
        if chosen.len() >= 24 {
            break;
        }
    }
    chosen.sort_by(|a, b| a.geo_mm.partial_cmp(&b.geo_mm).unwrap_or(Ordering::Equal));
    chosen
}

/// Build trunk-and-stub **Comb Vents** for one lure:
/// - Side legs get short stubs into one collector trunk per side (`lane_clear_mm` clear of the lure).
/// - Tips near the centre line (`|e - e_mid| < straight_frac * half_width`, e.g. claws/tail) run straight out.
#[allow(clippy::too_many_arguments)]
pub fn build_comb_vents(
    s: &MoldSettings,
    lure_mesh: &TriMesh,
    parting: &PartingSurface,
    bounds: BlockBounds,
    vent_points: &[Vec3],
    lane_clear_mm: f32,
    straight_frac: f32,
    stub_d_mm: f32,
    trunk_d_mm: f32,
    stub_slant_deg: f32,
    name: String,
) -> Result<Channel, String> {
    if vent_points.is_empty() {
        return Err("No vent points provided for Comb Vents.".into());
    }
    let frame = parting.frame;
    let sgn = -s.sprue_end.sign(); // far end away from sprue
    let r_exit = if sgn > 0.0 { bounds.r1 } else { bounds.r0 };
    let r_end = r_exit + sgn * mm(1.2);

    let cl: Vec<Vec3> = lure_mesh.positions.iter().map(|&p| frame.to_frame(p)).collect();
    if cl.is_empty() {
        return Err("Lure mesh is empty.".into());
    }
    let e_min = cl.iter().map(|p| p.z).fold(f32::INFINITY, f32::min);
    let e_max = cl.iter().map(|p| p.z).fold(f32::NEG_INFINITY, f32::max);
    let e_mid = 0.5 * (e_min + e_max);
    let half_w = (0.5 * (e_max - e_min)).max(1e-4);

    let mut pos_legs = Vec::new();
    let mut neg_legs = Vec::new();
    let mut tips = Vec::new();

    for &w in vent_points {
        let f = frame.to_frame(w);
        if (f.z - e_mid).abs() < straight_frac * half_w {
            tips.push((f.x, f.z, w));
        } else if f.z >= e_mid {
            pos_legs.push((f.x, f.z, w));
        } else {
            neg_legs.push((f.x, f.z, w));
        }
    }

    let clear = mm(lane_clear_mm);
    let slant = stub_slant_deg.clamp(0.0, 80.0).to_radians().tan();
    let mut polylines = Vec::new();
    let mut branch_scale = Vec::new();
    let stub_scale = (stub_d_mm / trunk_d_mm.max(0.05)).clamp(0.1, 2.0);

    for (side, entries) in [(1.0f32, &pos_legs), (-1.0f32, &neg_legs)] {
        if entries.is_empty() {
            continue;
        }
        let far_r = if sgn > 0.0 {
            entries.iter().map(|e| e.0).fold(f32::INFINITY, f32::min)
        } else {
            entries.iter().map(|e| e.0).fold(f32::NEG_INFINITY, f32::max)
        };
        let widest = cl
            .iter()
            .filter(|p| (p.x - far_r) * sgn >= -mm(1.0) && (p.z - e_mid) * side > 0.0)
            .map(|p| (p.z - e_mid).abs())
            .fold(0.0f32, f32::max);
        let leg_max = entries.iter().map(|e| (e.1 - e_mid).abs()).fold(0.0f32, f32::max);
        let e_lane = e_mid + side * (widest.max(leg_max) + clear);

        let ends: Vec<(f32, Vec3)> = entries
            .iter()
            .map(|&(r_leg, e_leg, w)| (r_leg + sgn * (e_lane - e_leg).abs() * slant, w))
            .collect();
        let mut top_r = if sgn > 0.0 {
            ends.iter().map(|e| e.0).fold(f32::INFINITY, f32::min)
        } else {
            ends.iter().map(|e| e.0).fold(f32::NEG_INFINITY, f32::max)
        };
        top_r -= sgn * mm(0.5 * trunk_d_mm);

        let trunk_raw = [
            frame.to_world(Vec3::new(top_r, parting.height_at(top_r, e_lane), e_lane)),
            frame.to_world(Vec3::new(r_end, parting.height_at(r_end, e_lane), e_lane)),
        ];
        polylines.push(parting.drape_polyline(&trunk_raw, mm(2.0)));
        branch_scale.push(1.0);

        for (r_stub, w) in ends {
            let end_w = frame.to_world(Vec3::new(r_stub, parting.height_at(r_stub, e_lane), e_lane));
            let mut draped = parting.drape_polyline(&[w, end_w], mm(2.0));
            draped[0] = w;
            polylines.push(draped);
            branch_scale.push(stub_scale);
        }
    }

    for &(_r, e, w) in &tips {
        let end_w = frame.to_world(Vec3::new(r_end, parting.height_at(r_end, e), e));
        let mut draped = parting.drape_polyline(&[w, end_w], mm(2.0));
        draped[0] = w;
        polylines.push(draped);
        branch_scale.push(stub_scale);
    }

    Ok(Channel {
        name,
        kind: ChannelKind::Vent,
        polylines,
        d_start_mm: trunk_d_mm,
        d_end_mm: trunk_d_mm,
        branch_scale,
        mirror: [false; 3],
        land_start_mm: s.inset_mm,
    })
}

/// Shared 2D obstacle distance grid on the parting surface for multi-channel A* routing.
pub struct RouteGrid {
    parting: PartingSurface,
    bounds: BlockBounds,
    r0: f32,
    e0: f32,
    cell: f32,
    nr: usize,
    ne: usize,
    /// Minimum distance from each grid cell (at parting height) to any obstacle surface (0 if inside).
    dist: Vec<f32>,
    /// Distance to previously stamped joinable routes (for collector-rail consolidation).
    join_dist: Vec<f32>,
}

impl RouteGrid {
    pub fn build(
        parting: &PartingSurface,
        bounds: BlockBounds,
        obstacle_meshes: &[&TriMesh],
        cell_mm: f32,
        max_cells: usize,
    ) -> Self {
        let mut cell = mm(cell_mm.max(0.25));
        let (mut nr, mut ne, mut margin);
        loop {
            margin = 4.0 * cell;
            nr = (((bounds.r1 - bounds.r0 + 2.0 * margin) / cell).ceil() as usize) + 1;
            ne = (((bounds.e1 - bounds.e0 + 2.0 * margin) / cell).ceil() as usize) + 1;
            if nr * ne <= max_cells {
                break;
            }
            cell *= 1.25;
        }
        let r0 = bounds.r0 - margin;
        let e0 = bounds.e0 - margin;
        let bvhs: Vec<TriangleBvh> = obstacle_meshes.iter().map(|m| TriangleBvh::new(m)).collect();

        let dist: Vec<f32> = (0..(nr * ne))
            .into_par_iter()
            .map(|k| {
                let i = k / ne;
                let j = k % ne;
                let r = r0 + i as f32 * cell;
                let e = e0 + j as f32 * cell;
                let w = parting.world_at(r, e);
                let mut best = f32::INFINITY;
                for bvh in &bvhs {
                    if bvh.is_empty() {
                        continue;
                    }
                    if bvh.contains(w) {
                        return 0.0;
                    }
                    best = best.min(bvh.distance(w));
                }
                best
            })
            .collect();

        Self {
            parting: parting.clone(),
            bounds,
            r0,
            e0,
            cell,
            nr,
            ne,
            dist,
            join_dist: vec![f32::INFINITY; nr * ne],
        }
    }

    fn cell_of(&self, r: f32, e: f32) -> (usize, usize) {
        let i = (((r - self.r0) / self.cell).round() as isize).clamp(0, (self.nr - 1) as isize) as usize;
        let j = (((e - self.e0) / self.cell).round() as isize).clamp(0, (self.ne - 1) as isize) as usize;
        (i, j)
    }

    fn re_of(&self, i: usize, j: usize) -> Vec2 {
        Vec2::new(self.r0 + i as f32 * self.cell, self.e0 + j as f32 * self.cell)
    }

    /// Stamp a finished route onto the grid as an obstacle (or as a joinable collector rail).
    pub fn stamp(&mut self, pts2d: &[Vec2], radius: f32, joinable: bool, join_thr: f32) {
        if pts2d.len() < 2 {
            return;
        }
        let reach = radius + 6.0 * self.cell;
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for &p in pts2d {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let (i0, j0) = self.cell_of(lo.x - reach, lo.y - reach);
        let (i1, j1) = self.cell_of(hi.x + reach, hi.y + reach);
        for i in i0..=i1 {
            for j in j0..=j1 {
                let k = i * self.ne + j;
                let p = self.re_of(i, j);
                let mut d = f32::INFINITY;
                for seg in pts2d.windows(2) {
                    d = d.min(point_segment_dist_2d(p, seg[0], seg[1]));
                }
                let d_edge = (d - radius).max(0.0);
                if joinable && self.dist[k] >= join_thr {
                    self.join_dist[k] = self.join_dist[k].min(d_edge);
                } else {
                    self.dist[k] = self.dist[k].min(d_edge);
                }
            }
        }
    }

    /// Route one channel from `start_world` to `goal` using 8-connected A* + string-pull + corner fillet.
    pub fn route_one(
        &self,
        start_world: Vec3,
        goal: RouteGoal,
        diameter_mm: f32,
        clearance_mm: f32,
        exit_mm: f32,
        comfort_mm: f32,
        join_routes: bool,
    ) -> RouteResult {
        let r_tube = mm(0.5 * diameter_mm);
        let clear = mm(clearance_mm);
        let thr = r_tube + clear + 0.71 * self.cell;
        let exit_r = mm(exit_mm);
        let comfort = if comfort_mm > 0.0 { thr + mm(comfort_mm) } else { 0.0 };

        let sf = self.parting.frame.to_frame(start_world);
        let (si, sj) = self.cell_of(sf.x, sf.z);
        let s_idx = si * self.ne + sj;
        let n = self.nr * self.ne;

        let mut passable = vec![false; n];
        let mut is_goal = vec![false; n];
        let mut cost = vec![1.0f32; n];

        let target_ij = match goal {
            RouteGoal::Point(w) => {
                let gf = self.parting.frame.to_frame(w);
                Some((self.cell_of(gf.x, gf.z), Vec2::new(gf.x, gf.z)))
            }
            RouteGoal::Edge(_) => None,
        };

        for i in 0..self.nr {
            for j in 0..self.ne {
                let k = i * self.ne + j;
                let p = self.re_of(i, j);
                let in_block = self.bounds.contains_re(p.x, p.y);
                let near_s = (p - Vec2::new(sf.x, sf.z)).length() <= exit_r;
                let near_e = target_ij.is_some_and(|(_, gp)| (p - gp).length() <= exit_r);

                let g_hit = match goal {
                    RouteGoal::Edge(BlockSide::RPos) => p.x > self.bounds.r1 && self.dist[k] >= thr,
                    RouteGoal::Edge(BlockSide::RNeg) => p.x < self.bounds.r0 && self.dist[k] >= thr,
                    RouteGoal::Edge(BlockSide::EPos) => p.y > self.bounds.e1 && self.dist[k] >= thr,
                    RouteGoal::Edge(BlockSide::ENeg) => p.y < self.bounds.e0 && self.dist[k] >= thr,
                    RouteGoal::Edge(BlockSide::Auto) => !in_block && self.dist[k] >= thr,
                    RouteGoal::Point(_) => false,
                };
                if g_hit {
                    is_goal[k] = true;
                }
                let ok = (self.dist[k] >= thr && (in_block || g_hit)) || near_s || near_e;
                passable[k] = ok;
                if join_routes && ok && self.join_dist[k] <= 0.6 * self.cell && self.dist[k] >= thr {
                    is_goal[k] = true;
                }
                if (near_s || near_e) && self.dist[k] < thr {
                    cost[k] = 3.0;
                } else if comfort > thr && self.dist[k] < comfort {
                    let tight = ((comfort - self.dist[k]) / (comfort - thr)).clamp(0.0, 1.0);
                    cost[k] = 1.0 + 2.0 * tight;
                }
            }
        }
        passable[s_idx] = true;
        if let Some(((gi, gj), _)) = target_ij {
            let g_idx = gi * self.ne + gj;
            passable[g_idx] = true;
            is_goal[g_idx] = true;
        }

        let has_join_goal = join_routes && self.join_dist.iter().any(|d| d.is_finite());
        let heur = |i: usize, j: usize| -> f32 {
            if has_join_goal {
                return 0.0;
            }
            match goal {
                RouteGoal::Edge(BlockSide::RPos) => ((self.bounds.r1 - self.r0) / self.cell - i as f32).max(0.0),
                RouteGoal::Edge(BlockSide::RNeg) => (i as f32 - (self.bounds.r0 - self.r0) / self.cell).max(0.0),
                RouteGoal::Edge(BlockSide::EPos) => ((self.bounds.e1 - self.e0) / self.cell - j as f32).max(0.0),
                RouteGoal::Edge(BlockSide::ENeg) => (j as f32 - (self.bounds.e0 - self.e0) / self.cell).max(0.0),
                RouteGoal::Edge(BlockSide::Auto) => 0.0,
                RouteGoal::Point(_) => {
                    let ((gi, gj), _) = target_ij.unwrap();
                    let di = i.abs_diff(gi) as f32;
                    let dj = j.abs_diff(gj) as f32;
                    di.max(dj) + 0.41421356 * di.min(dj)
                }
            }
        };

        let (raw_path, visited) = match self.astar(&passable, &cost, s_idx, &is_goal, heur) {
            Some(res) => res,
            None => {
                return RouteResult {
                    ok: false,
                    reason: "No clear route found within clearance.".into(),
                    world_points: Vec::new(),
                    frame_points: Vec::new(),
                    length_mm: 0.0,
                    cells_visited: 0,
                };
            }
        };

        let raw_2d: Vec<Vec2> = raw_path.iter().map(|&k| self.re_of(k / self.ne, k % self.ne)).collect();
        let pulled = self.pull_string(&passable, &raw_2d);
        let fillet_r = (2.0 * r_tube).max(mm(1.0));
        let smoothed = self.round_corners(&passable, &pulled, fillet_r);

        let mut world_pts: Vec<Vec3> = smoothed.iter().map(|p| self.parting.world_at(p.x, p.y)).collect();
        if let Some(first) = world_pts.first_mut() {
            *first = start_world;
        }
        let world_pts = self.parting.drape_polyline(&world_pts, mm(1.5));
        let len: f32 = world_pts.windows(2).map(|w| (w[1] - w[0]).length()).sum();

        RouteResult {
            ok: true,
            reason: String::new(),
            world_points: world_pts,
            frame_points: smoothed,
            length_mm: to_mm(len),
            cells_visited: visited,
        }
    }

    fn astar<F: Fn(usize, usize) -> f32>(
        &self,
        passable: &[bool],
        cost: &[f32],
        start: usize,
        is_goal: &[bool],
        heur: F,
    ) -> Option<(Vec<usize>, usize)> {
        #[derive(Clone, Copy)]
        struct Entry {
            f: f32,
            g: f32,
            k: usize,
        }
        impl PartialEq for Entry {
            fn eq(&self, other: &Self) -> bool {
                self.f == other.f
            }
        }
        impl Eq for Entry {}
        impl PartialOrd for Entry {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }
        impl Ord for Entry {
            fn cmp(&self, other: &Self) -> Ordering {
                other.f.partial_cmp(&self.f).unwrap_or(Ordering::Equal)
            }
        }

        let n = self.nr * self.ne;
        let mut g_score = vec![f32::INFINITY; n];
        let mut parent = vec![usize::MAX; n];
        let mut closed = vec![false; n];
        g_score[start] = 0.0;

        let mut heap = BinaryHeap::new();
        heap.push(Entry { f: heur(start / self.ne, start % self.ne), g: 0.0, k: start });

        const DIRS: [(isize, isize, f32); 8] = [
            (1, 0, 1.0),
            (-1, 0, 1.0),
            (0, 1, 1.0),
            (0, -1, 1.0),
            (1, 1, 1.41421356),
            (1, -1, 1.41421356),
            (-1, 1, 1.41421356),
            (-1, -1, 1.41421356),
        ];

        let mut visited = 0usize;
        while let Some(Entry { g, k, .. }) = heap.pop() {
            if closed[k] {
                continue;
            }
            closed[k] = true;
            visited += 1;
            if is_goal[k] {
                let mut path = Vec::new();
                let mut cur = k;
                while cur != usize::MAX {
                    path.push(cur);
                    cur = parent[cur];
                }
                path.reverse();
                return Some((path, visited));
            }
            let i = (k / self.ne) as isize;
            let j = (k % self.ne) as isize;
            for (di, dj, step_len) in DIRS {
                let ni = i + di;
                let nj = j + dj;
                if ni < 0 || nj < 0 || ni >= self.nr as isize || nj >= self.ne as isize {
                    continue;
                }
                let nk = ni as usize * self.ne + nj as usize;
                if closed[nk] || !passable[nk] {
                    continue;
                }
                if di != 0
                    && dj != 0
                    && (!passable[i as usize * self.ne + nj as usize]
                        || !passable[ni as usize * self.ne + j as usize])
                {
                    continue;
                }
                let ng = g + step_len * cost[nk];
                if ng < g_score[nk] {
                    g_score[nk] = ng;
                    parent[nk] = k;
                    heap.push(Entry { f: ng + heur(ni as usize, nj as usize), g: ng, k: nk });
                }
            }
        }
        None
    }

    fn line_clear(&self, passable: &[bool], a: Vec2, b: Vec2) -> bool {
        let d = (b - a).length();
        let steps = ((d / (0.25 * self.cell)) as usize + 2).max(2);
        for s in 0..=steps {
            let p = a.lerp(b, s as f32 / steps as f32);
            let (i, j) = self.cell_of(p.x, p.y);
            if !passable[i * self.ne + j] {
                return false;
            }
        }
        true
    }

    fn pull_string(&self, passable: &[bool], pts: &[Vec2]) -> Vec<Vec2> {
        if pts.len() <= 2 {
            return pts.to_vec();
        }
        let mut out = vec![pts[0]];
        let mut i = 0;
        while i < pts.len() - 1 {
            let mut j = pts.len() - 1;
            while j > i + 1 && !self.line_clear(passable, pts[i], pts[j]) {
                j -= 1;
            }
            out.push(pts[j]);
            i = j;
        }
        out
    }

    fn round_corners(&self, passable: &[bool], pts: &[Vec2], radius: f32) -> Vec<Vec2> {
        if pts.len() < 3 || radius <= 0.0 {
            return pts.to_vec();
        }
        let mut out = vec![pts[0]];
        for w in pts.windows(3) {
            let a = *out.last().unwrap();
            let b = w[1];
            let c = w[2];
            let ab = a - b;
            let cb = c - b;
            let la = ab.length();
            let lc = cb.length();
            let d = radius.min(0.45 * la).min(0.45 * lc);
            if d < 0.5 * self.cell || la < 1e-6 || lc < 1e-6 {
                out.push(b);
                continue;
            }
            let p1 = b + ab / la * d;
            let p2 = b + cb / lc * d;
            let mut arc = Vec::with_capacity(6);
            let mut ok = true;
            for k in 0..6 {
                let t = k as f32 / 5.0;
                let omt = 1.0 - t;
                let q = p1 * (omt * omt) + b * (2.0 * omt * t) + p2 * (t * t);
                let (i, j) = self.cell_of(q.x, q.y);
                if !passable[i * self.ne + j] {
                    ok = false;
                    break;
                }
                arc.push(q);
            }
            if ok {
                out.extend(arc);
            } else {
                out.push(b);
            }
        }
        out.push(*pts.last().unwrap());
        out
    }
}

/// Auto-vent a model: detect last-to-fill tips and route consolidated collector vents to the far edge.
#[allow(clippy::too_many_arguments)]
pub fn auto_vents(
    s: &MoldSettings,
    lure_mesh: &TriMesh,
    parting: &PartingSurface,
    bounds: BlockBounds,
    gate_world: Vec3,
    diameter_mm: f32,
    clearance_mm: f32,
    min_sep_mm: f32,
    prominence_mm: f32,
    consolidate: bool,
    name: String,
) -> (Option<Channel>, Vec<RouteResult>) {
    let tips = find_vent_points(lure_mesh, parting, gate_world, min_sep_mm, prominence_mm, s.inset_mm);
    if tips.is_empty() {
        return (None, Vec::new());
    }
    let far_side = if s.sprue_end.sign() > 0.0 { BlockSide::RNeg } else { BlockSide::RPos };
    let mut grid = RouteGrid::build(parting, bounds, &[lure_mesh], 0.5, 250_000);

    // Farthest tips first when consolidating so the longest route lays the collector rail.
    let mut order: Vec<usize> = (0..tips.len()).collect();
    if consolidate {
        order.sort_by(|&a, &b| tips[b].geo_mm.partial_cmp(&tips[a].geo_mm).unwrap_or(Ordering::Equal));
    }

    let r_tube = mm(0.5 * diameter_mm);
    let join_thr = r_tube + mm(clearance_mm) + mm(1.5);
    let mut results = vec![
        RouteResult {
            ok: false,
            reason: String::new(),
            world_points: Vec::new(),
            frame_points: Vec::new(),
            length_mm: 0.0,
            cells_visited: 0,
        };
        tips.len()
    ];

    for idx in order {
        let res = grid.route_one(
            tips[idx].start_world,
            RouteGoal::Edge(far_side),
            diameter_mm,
            clearance_mm,
            12.0,
            if consolidate { 2.5 } else { 0.0 },
            consolidate,
        );
        if res.ok {
            grid.stamp(&res.frame_points, r_tube, consolidate, join_thr);
        }
        results[idx] = res;
    }

    let polylines: Vec<Vec<Vec3>> = results
        .iter()
        .filter(|r| r.ok && r.world_points.len() >= 2)
        .map(|r| r.world_points.clone())
        .collect();
    let ch = if polylines.is_empty() {
        None
    } else {
        let n = polylines.len();
        Some(Channel {
            name,
            kind: ChannelKind::Vent,
            polylines,
            d_start_mm: diameter_mm,
            d_end_mm: diameter_mm,
            branch_scale: vec![1.0; n],
            mirror: [false; 3],
            land_start_mm: s.inset_mm,
        })
    };
    (ch, results)
}

fn point_segment_dist_2d(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let l2 = ab.length_squared();
    if l2 < 1e-12 {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}
