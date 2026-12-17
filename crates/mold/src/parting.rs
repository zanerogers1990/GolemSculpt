//! Auto-fitted parting surface heightfield `H(r, e)` with parallel BVH undercut scoring.
//!
//! Each column `(r, e)` chooses the split height `u` that minimizes trapped surface area
//! (faces blocked looking up or down along the pull axis). Empty cells outside the model's
//! footprint are diffused smoothly from known cells, then box-smoothed so the seam prints
//! and releases cleanly.

use glam::Vec3;
use rayon::prelude::*;
use sculpt_geom::TriMesh;
use sculpt_geom::units::from_millimetres as mm;

use crate::frame::{BlockBounds, MoldFrame, axis_label, block_bounds, compute_pads};
use crate::raycast::RayBvh;
use crate::settings::{MoldSettings, PullMode};

/// Axes whose both-ways undercut floor is within this of the best count as tied on real undercuts.
const FLOOR_TIE: f32 = 0.01;
/// Extra blocked fraction the thinnest pull axis may have and still win over a long-axis pull.
const THIN_PULL_MARGIN: f32 = 0.10;
/// Smart Mold uses a flat plane when it traps no more than this over the curved fit.
const FLAT_PREFER_TOL: f32 = 0.005;

/// Fitted parting surface represented as a regular heightfield grid in `frame`.
#[derive(Clone, Debug)]
pub struct PartingSurface {
    pub frame: MoldFrame,
    pub rs: Vec<f32>,
    pub es: Vec<f32>,
    /// Row-major `nr * ne` heights `H[i * ne + j]` in frame U coordinates.
    pub heights: Vec<f32>,
    pub is_flat: bool,
    /// Peak-to-trough vertical wave height of the parting surface, in scene units.
    pub wave_amplitude: f32,
    pub blocked_frac: f32,
    pub both_ways_frac: f32,
    pub fitted_cells: usize,
}

impl PartingSurface {
    pub fn nr(&self) -> usize {
        self.rs.len()
    }

    pub fn ne(&self) -> usize {
        self.es.len()
    }

    #[inline]
    pub fn get(&self, i: usize, j: usize) -> f32 {
        self.heights[i * self.es.len() + j]
    }

    /// Bilinear sample of the parting height `u` at frame coordinates `(r, e)`.
    pub fn height_at(&self, r: f32, e: f32) -> f32 {
        sample_height(&self.rs, &self.es, &self.heights, r, e)
    }

    /// Point on the parting surface in world space at frame `(r, e)`.
    pub fn world_at(&self, r: f32, e: f32) -> Vec3 {
        self.frame.to_world(Vec3::new(r, self.height_at(r, e), e))
    }

    /// Snap a world point onto the parting surface along the pull axis.
    pub fn drape_point(&self, world: Vec3) -> Vec3 {
        let f = self.frame.to_frame(world);
        self.world_at(f.x, f.z)
    }

    /// Densify a world-space polyline and drape every vertex onto the parting surface.
    pub fn drape_polyline(&self, points: &[Vec3], step: f32) -> Vec<Vec3> {
        if points.is_empty() {
            return Vec::new();
        }
        let step = step.max(1e-3);
        let mut dense = vec![points[0]];
        for pair in points.windows(2) {
            let len = (pair[1] - pair[0]).length();
            let n = ((len / step).round() as usize).max(1);
            for k in 1..=n {
                dense.push(pair[0].lerp(pair[1], k as f32 / n as f32));
            }
        }
        dense.into_iter().map(|p| self.drape_point(p)).collect()
    }

    /// Build a flat parting surface at the middle of `model_min..model_max` plus `split_offset_mm`.
    pub fn flat(frame: MoldFrame, bounds: BlockBounds, model_min_u: f32, model_max_u: f32, offset_mm: f32, nr: usize, ne: usize) -> Self {
        let nr = nr.clamp(4, 200);
        let ne = ne.clamp(4, 200);
        let rs = linspace(bounds.r0, bounds.r1, nr);
        let es = linspace(bounds.e0, bounds.e1, ne);
        let mid = 0.5 * (model_min_u + model_max_u) + mm(offset_mm);
        Self {
            frame,
            rs,
            es,
            heights: vec![mid; nr * ne],
            is_flat: true,
            wave_amplitude: 0.0,
            blocked_frac: 0.0,
            both_ways_frac: 0.0,
            fitted_cells: 0,
        }
    }

    /// Resample this parting surface onto a new footprint `(r0..r1, e0..e1)` while keeping its shape.
    pub fn resampled(&self, r0: f32, r1: f32, e0: f32, e1: f32) -> Self {
        if (self.rs[0] - r0).abs() < 1e-5
            && (*self.rs.last().unwrap() - r1).abs() < 1e-5
            && (self.es[0] - e0).abs() < 1e-5
            && (*self.es.last().unwrap() - e1).abs() < 1e-5
        {
            return self.clone();
        }
        let nr = self.rs.len();
        let ne = self.es.len();
        let rs = linspace(r0, r1, nr);
        let es = linspace(e0, e1, ne);
        let mut heights = vec![0.0f32; nr * ne];
        for i in 0..nr {
            for j in 0..ne {
                heights[i * ne + j] = self.height_at(rs[i], es[j]);
            }
        }
        Self {
            frame: self.frame,
            rs,
            es,
            heights,
            is_flat: self.is_flat,
            wave_amplitude: self.wave_amplitude,
            blocked_frac: self.blocked_frac,
            both_ways_frac: self.both_ways_frac,
            fitted_cells: self.fitted_cells,
        }
    }

    /// Apply `passes` of box smoothing to the heightfield in place.
    pub fn smooth(&mut self, passes: usize) {
        smooth_field(&mut self.heights, self.rs.len(), self.es.len(), passes);
    }

    /// Clamp heights so they stay safely inside `(u_bot + margin_a, u_top - margin_b)`.
    pub fn clamp_to_block(&mut self, u_bot: f32, u_top: f32, wall_a: f32, wall_b: f32) -> bool {
        let lo = u_bot + 0.2 * wall_a;
        let hi = u_top - 0.2 * wall_b;
        let mut clipped = false;
        for h in &mut self.heights {
            let c = h.clamp(lo, hi);
            if (c - *h).abs() > 1e-6 {
                clipped = true;
                *h = c;
            }
        }
        clipped
    }

    /// Convert the grid to a wireframe/preview triangle mesh in world space.
    pub fn to_preview_mesh(&self) -> TriMesh {
        let nr = self.rs.len();
        let ne = self.es.len();
        let mut pos = Vec::with_capacity(nr * ne);
        for i in 0..nr {
            for j in 0..ne {
                pos.push(self.frame.to_world(Vec3::new(self.rs[i], self.get(i, j), self.es[j])));
            }
        }
        let mut idx = Vec::with_capacity((nr - 1) * (ne - 1) * 6);
        for i in 0..(nr - 1) {
            for j in 0..(ne - 1) {
                let a = (i * ne + j) as u32;
                let b = ((i + 1) * ne + j) as u32;
                let c = ((i + 1) * ne + j + 1) as u32;
                let d = (i * ne + j + 1) as u32;
                idx.extend_from_slice(&[a, b, c, a, c, d]);
            }
        }
        TriMesh::new(pos, idx)
    }
}

/// Bilinear heightfield lookup.
pub fn sample_height(rs: &[f32], es: &[f32], heights: &[f32], r: f32, e: f32) -> f32 {
    let nr = rs.len();
    let ne = es.len();
    if nr < 2 || ne < 2 {
        return heights.first().copied().unwrap_or(0.0);
    }
    let i = rs.partition_point(|&v| v < r).saturating_sub(1).clamp(0, nr - 2);
    let j = es.partition_point(|&v| v < e).saturating_sub(1).clamp(0, ne - 2);
    let dr = (rs[i + 1] - rs[i]).max(1e-9);
    let de = (es[j + 1] - es[j]).max(1e-9);
    let tr = ((r - rs[i]) / dr).clamp(0.0, 1.0);
    let te = ((e - es[j]) / de).clamp(0.0, 1.0);
    let h00 = heights[i * ne + j];
    let h10 = heights[(i + 1) * ne + j];
    let h01 = heights[i * ne + j + 1];
    let h11 = heights[(i + 1) * ne + j + 1];
    let a = h00 * (1.0 - tr) + h10 * tr;
    let b = h01 * (1.0 - tr) + h11 * tr;
    a * (1.0 - te) + b * te
}

/// Area-weighted surface samples with up/down ray visibility and pull-axis normal component.
pub struct SurfaceSamples {
    pub frame_pts: Vec<Vec3>,
    pub normal_u: Vec<f32>,
    pub hit_up: Vec<bool>,
    pub hit_dn: Vec<bool>,
    pub model_min: Vec3,
    pub model_max: Vec3,
}

/// Result of fitting a parting surface (including per-axis comparison when in Auto mode).
#[derive(Clone, Debug)]
pub struct FitReport {
    pub surface: PartingSurface,
    pub axis_label: String,
    pub flat_blocked_frac: f32,
    pub wave_amplitude_mm: f32,
    pub axes_tried: Vec<(String, f32)>,
    pub warnings: Vec<String>,
    pub seconds: f32,
}

/// Sample the mesh surface deterministically (area-weighted) and raycast +/-pull in parallel.
pub fn sample_hits(mesh: &TriMesh, bvh: &RayBvh, frame: MoldFrame, n_samples: usize) -> SurfaceSamples {
    let nt = mesh.indices.len() / 3;
    let mut model_min = Vec3::splat(f32::INFINITY);
    let mut model_max = Vec3::splat(f32::NEG_INFINITY);
    for &p in &mesh.positions {
        let f = frame.to_frame(p);
        model_min = model_min.min(f);
        model_max = model_max.max(f);
    }
    if nt == 0 {
        return SurfaceSamples {
            frame_pts: Vec::new(),
            normal_u: Vec::new(),
            hit_up: Vec::new(),
            hit_dn: Vec::new(),
            model_min: Vec3::ZERO,
            model_max: Vec3::ZERO,
        };
    }

    // Compute per-face centers, normals, and areas in parallel.
    let faces: Vec<(Vec3, Vec3, f32)> = (0..nt)
        .into_par_iter()
        .map(|t| {
            let a = mesh.positions[mesh.indices[3 * t] as usize];
            let b = mesh.positions[mesh.indices[3 * t + 1] as usize];
            let c = mesh.positions[mesh.indices[3 * t + 2] as usize];
            let cross = (b - a).cross(c - a);
            let area = 0.5 * cross.length();
            let n = cross.normalize_or_zero();
            ((a + b + c) * (1.0 / 3.0), n, area)
        })
        .collect();

    let total_area: f64 = faces.iter().map(|f| f.2 as f64).sum();
    let count = n_samples.clamp(500, 200_000).min(nt.max(500));

    // Stratified deterministic sampling by cumulative area (repeatable regardless of thread count).
    let mut picked = Vec::with_capacity(count);
    if total_area > 1e-12 {
        let step = total_area / count as f64;
        let mut acc = 0.0f64;
        let mut target = 0.5 * step;
        for (idx, &(_, _, a)) in faces.iter().enumerate() {
            acc += a as f64;
            while target <= acc && picked.len() < count {
                picked.push(idx);
                target += step;
            }
        }
    }
    while picked.len() < count {
        picked.push(picked.len() % nt);
    }

    let eps = 1e-4 * (model_max - model_min).max_element().max(1e-3);
    let up = frame.u;

    let results: Vec<(Vec3, f32, bool, bool)> = picked
        .par_iter()
        .map(|&fi| {
            let (cen, nor, _) = faces[fi];
            let o = cen + nor * eps;
            let hu = bvh.any_hit(o, up, f32::INFINITY);
            let hd = bvh.any_hit(o, -up, f32::INFINITY);
            (frame.to_frame(cen), nor.dot(up), hu, hd)
        })
        .collect();

    let mut frame_pts = Vec::with_capacity(results.len());
    let mut normal_u = Vec::with_capacity(results.len());
    let mut hit_up = Vec::with_capacity(results.len());
    let mut hit_dn = Vec::with_capacity(results.len());
    for (pt, nu, hu, hd) in results {
        frame_pts.push(pt);
        normal_u.push(nu);
        hit_up.push(hu);
        hit_dn.push(hd);
    }

    SurfaceSamples { frame_pts, normal_u, hit_up, hit_dn, model_min, model_max }
}

/// Fraction of sampled model surface trapped by `heights`.
pub fn blocked_fraction(samples: &SurfaceSamples, rs: &[f32], es: &[f32], heights: &[f32]) -> f32 {
    if samples.frame_pts.is_empty() {
        return 0.0;
    }
    let trapped: usize = samples
        .frame_pts
        .par_iter()
        .enumerate()
        .filter(|&(k, p)| {
            let h = sample_height(rs, es, heights, p.x, p.z);
            if p.y > h { samples.hit_up[k] } else { samples.hit_dn[k] }
        })
        .count();
    trapped as f32 / samples.frame_pts.len() as f32
}

/// Fraction of surface trapped in BOTH directions (hard limit for any 2-part mold on this pull axis).
pub fn both_ways_fraction(samples: &SurfaceSamples) -> f32 {
    if samples.hit_up.is_empty() {
        return 0.0;
    }
    let n = samples
        .hit_up
        .iter()
        .zip(&samples.hit_dn)
        .filter(|&(&u, &d)| u && d)
        .count();
    n as f32 / samples.hit_up.len() as f32
}

/// Best split height and silhouette confidence in a single column.
///
/// Minimizes trapped surface first; among tied minimum-cost heights, locks onto the
/// silhouette rim (`|normal · pull| ≈ 0`, the widest point of the cross-section) so the
/// adaptive parting surface rides the true detail contour instead of sagging to the bottom.
fn best_level(col: &mut [(f32, f32, bool, bool)], adaptive: bool) -> (f32, f32) {
    col.sort_unstable_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let up_tot: i32 = col.iter().filter(|x| x.2).count() as i32;
    let mut cum_up = 0i32;
    let mut cum_dn = 0i32;
    let mut best_cost = i32::MAX;
    let mut costs = Vec::with_capacity(col.len());
    for &(_, _, hu, hd) in col.iter() {
        if hu {
            cum_up += 1;
        }
        if hd {
            cum_dn += 1;
        }
        let c = (up_tot - cum_up) + cum_dn;
        best_cost = best_cost.min(c);
        costs.push(c);
    }

    // Collect every sample in the optimal-cost band.
    let mut w_sum = 0.0f32;
    let mut uw_sum = 0.0f32;
    let mut sil_peak = 0.0f32;
    let mut u_lo = f32::INFINITY;
    let mut u_hi = f32::NEG_INFINITY;

    for (&(u, nu, _, _), &c) in col.iter().zip(&costs) {
        if c > best_cost {
            continue;
        }
        u_lo = u_lo.min(u);
        u_hi = u_hi.max(u);
        // Silhouette weight peaks at normal_u == 0 (vertical wall / widest rim).
        let sil = (1.0 - nu.abs().clamp(0.0, 1.0)).powi(2);
        sil_peak = sil_peak.max(sil);
        let w = if adaptive { 0.05 + sil * 4.0 } else { 1.0 };
        w_sum += w;
        uw_sum += u * w;
    }

    let h = if w_sum > 1e-6 {
        uw_sum / w_sum
    } else if u_lo.is_finite() {
        0.5 * (u_lo + u_hi)
    } else {
        col[col.len() / 2].0
    };
    let confidence = if adaptive { (0.25 + 0.75 * sil_peak).clamp(0.0, 1.0) } else { 0.0 };
    (h, confidence)
}

/// Fit a parting surface for a specific `frame`.
pub fn fit_surface_for_frame(
    mesh: &TriMesh,
    bvh: &RayBvh,
    settings: &MoldSettings,
    frame: MoldFrame,
    array_count: usize,
    quick: bool,
) -> Result<(PartingSurface, SurfaceSamples), String> {
    let n_samples = if quick { settings.fit_samples.min(12_000) } else { settings.fit_samples };
    let samples = sample_hits(mesh, bvh, frame, n_samples);
    if samples.frame_pts.is_empty() {
        return Err("Model has no triangles to fit a parting surface.".into());
    }
    let (pad, wall) = compute_pads(settings, samples.model_min, samples.model_max, array_count);
    let bnd = block_bounds(settings, samples.model_min, samples.model_max, pad, wall);

    let nr = if quick { settings.res_r.clamp(4, 24) } else { settings.res_r.clamp(4, 200) };
    let ne = if quick { settings.res_e.clamp(4, 24) } else { settings.res_e.clamp(4, 200) };
    let rs = linspace(bnd.r0, bnd.r1, nr);
    let es = linspace(bnd.e0, bnd.e1, ne);
    let dr = (bnd.r1 - bnd.r0) / (nr - 1).max(1) as f32;
    let de = (bnd.e1 - bnd.e0) / (ne - 1).max(1) as f32;

    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); nr * ne];
    for (k, p) in samples.frame_pts.iter().enumerate() {
        let ci = (((p.x - bnd.r0) / dr).round() as isize).clamp(0, (nr - 1) as isize) as usize;
        let cj = (((p.z - bnd.e0) / de).round() as isize).clamp(0, (ne - 1) as isize) as usize;
        buckets[ci * ne + cj].push(k);
    }

    let win = settings.pool_radius.clamp(0, 6);
    let min_samples = settings.min_samples.clamp(1, 200);
    let adaptive = settings.adaptive_curve;

    let cell_results: Vec<(f32, f32, bool)> = (0..(nr * ne))
        .into_par_iter()
        .map(|cell| {
            let i = cell / ne;
            let j = cell % ne;
            let i0 = i.saturating_sub(win);
            let i1 = (i + win + 1).min(nr);
            let j0 = j.saturating_sub(win);
            let j1 = (j + win + 1).min(ne);
            let mut col = Vec::new();
            for a in i0..i1 {
                for b in j0..j1 {
                    for &k in &buckets[a * ne + b] {
                        col.push((samples.frame_pts[k].y, samples.normal_u[k], samples.hit_up[k], samples.hit_dn[k]));
                    }
                }
            }
            if col.len() < min_samples {
                (0.0, 0.0, false)
            } else {
                let (h, conf) = best_level(&mut col, adaptive);
                (h, conf, true)
            }
        })
        .collect();

    let mut heights = vec![0.0f32; nr * ne];
    let mut anchors = vec![0.0f32; nr * ne];
    let mut known = vec![false; nr * ne];
    let mut fitted_cells = 0usize;
    for (k, &(h, conf, ok)) in cell_results.iter().enumerate() {
        heights[k] = h;
        anchors[k] = conf;
        known[k] = ok;
        if ok {
            fitted_cells += 1;
        }
    }
    if fitted_cells == 0 {
        return Err("Not enough surface samples to fit the parting surface. Lower grid resolution or min_samples.".into());
    }

    fill_holes(&mut heights, &known, nr, ne);
    if adaptive {
        adaptive_smooth_field(&mut heights, &anchors, &known, nr, ne, settings.smooth_passes, settings.detail_strength);
    } else {
        smooth_field(&mut heights, nr, ne, settings.smooth_passes);
    }

    let lo = bnd.u_bot + 0.3 * wall.0;
    let hi = bnd.u_top - 0.3 * wall.1;
    let mut h_min = f32::INFINITY;
    let mut h_max = f32::NEG_INFINITY;
    for h in &mut heights {
        *h = h.clamp(lo, hi);
        h_min = h_min.min(*h);
        h_max = h_max.max(*h);
    }
    let wave_amplitude = (h_max - h_min).max(0.0);

    let blocked = blocked_fraction(&samples, &rs, &es, &heights);
    let both = both_ways_fraction(&samples);
    let surface = PartingSurface {
        frame,
        rs,
        es,
        heights,
        is_flat: wave_amplitude < mm(0.15),
        wave_amplitude,
        blocked_frac: blocked,
        both_ways_frac: both,
        fitted_cells,
    };
    Ok((surface, samples))
}

/// Full parting fit honouring `PullMode` (Auto tries X/Y/Z and keeps the best) and optional `prefer_flat`.
pub fn fit_parting(
    mesh: &TriMesh,
    settings: &MoldSettings,
    view_right_up: Option<(Vec3, Vec3)>,
    array_count: usize,
    quick: bool,
    prefer_flat: bool,
) -> Result<FitReport, String> {
    let t0 = std::time::Instant::now();
    let bvh = RayBvh::from_mesh(mesh);
    if bvh.is_empty() {
        return Err("Model has no triangles.".into());
    }

    let mut world_min = Vec3::splat(f32::INFINITY);
    let mut world_max = Vec3::splat(f32::NEG_INFINITY);
    for &p in &mesh.positions {
        world_min = world_min.min(p);
        world_max = world_max.max(p);
    }
    let ext = world_max - world_min;
    let max_ext = ext.max_element().max(1e-6);

    let mut axes_tried = Vec::new();
    let (mut surface, samples) = match settings.pull_mode {
        PullMode::Auto => {
            let mut candidates = Vec::new();
            for axis_idx in 0..3 {
                let frame = MoldFrame::for_axis(ext, axis_idx);
                if let Ok((surf, samp)) = fit_surface_for_frame(mesh, &bvh, settings, frame, array_count, quick) {
                    let key = surf.blocked_frac + 0.002 * (ext[axis_idx] / max_ext);
                    axes_tried.push((["X", "Y", "Z"][axis_idx].to_string(), surf.blocked_frac));
                    candidates.push((axis_idx, key, surf, samp));
                }
            }
            if candidates.is_empty() {
                return Err("Could not fit a parting surface on any axis.".into());
            }
            let floor_best = candidates
                .iter()
                .map(|c| c.2.both_ways_frac)
                .fold(f32::INFINITY, f32::min);
            let viable: Vec<usize> = candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| c.2.both_ways_frac <= floor_best + FLOOR_TIE)
                .map(|(i, _)| i)
                .collect();
            let best_score = viable
                .iter()
                .map(|&i| candidates[i].2.blocked_frac)
                .fold(f32::INFINITY, f32::min);
            let thin_idx = *viable
                .iter()
                .min_by(|&&a, &&b| {
                    ext[candidates[a].0]
                        .partial_cmp(&ext[candidates[b].0])
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap();
            let pick = if candidates[thin_idx].2.blocked_frac <= best_score + THIN_PULL_MARGIN {
                thin_idx
            } else {
                *viable
                    .iter()
                    .min_by(|&&a, &&b| {
                        candidates[a]
                            .1
                            .partial_cmp(&candidates[b].1)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .unwrap()
            };
            let (_, _, surf, samp) = candidates.swap_remove(pick);
            (surf, samp)
        }
        PullMode::View => {
            let frame = if let Some((vr, vu)) = view_right_up {
                MoldFrame::from_view(vr, vu, settings.snap_axis)
            } else {
                MoldFrame::for_axis(ext, settings.axis.index())
            };
            fit_surface_for_frame(mesh, &bvh, settings, frame, array_count, quick)?
        }
        PullMode::Fixed => {
            let frame = MoldFrame::for_axis(ext, settings.axis.index());
            fit_surface_for_frame(mesh, &bvh, settings, frame, array_count, quick)?
        }
    };

    let mid_u = 0.5 * (samples.model_min.y + samples.model_max.y);
    let flat_heights = vec![mid_u; surface.heights.len()];
    let flat_blocked = blocked_fraction(&samples, &surface.rs, &surface.es, &flat_heights);

    // Only collapse to a flat plane when adaptive_curve is disabled (or the wave is negligible).
    if prefer_flat && !settings.adaptive_curve && flat_blocked <= surface.blocked_frac + FLAT_PREFER_TOL {
        surface.heights = flat_heights;
        surface.blocked_frac = flat_blocked;
        surface.wave_amplitude = 0.0;
        surface.is_flat = true;
    }

    let mut warnings = Vec::new();
    if surface.both_ways_frac > 0.35 {
        warnings.push(
            "Heavy undercuts on this pull axis (>35% trapped both ways). Consider Multi-Section (Radial 3-Part or Side-Pull Core)."
                .into(),
        );
    }

    let axis_lbl = axis_label(surface.frame.u);
    let wave_amplitude_mm = sculpt_geom::units::to_millimetres(surface.wave_amplitude);
    Ok(FitReport {
        surface,
        axis_label: axis_lbl,
        flat_blocked_frac: flat_blocked,
        wave_amplitude_mm,
        axes_tried,
        warnings,
        seconds: t0.elapsed().as_secs_f32(),
    })
}

/// Diffuse known heights into unknown cells using Gauss-Seidel / Jacobi relaxation.
fn fill_holes(heights: &mut [f32], known: &[bool], nr: usize, ne: usize) {
    let mut vals: Vec<f32> = heights
        .iter()
        .zip(known)
        .filter_map(|(&h, &k)| k.then_some(h))
        .collect();
    if vals.is_empty() {
        return;
    }
    vals.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = vals[vals.len() / 2];
    for (h, &k) in heights.iter_mut().zip(known) {
        if !k {
            *h = median;
        }
    }

    let mut next = heights.to_vec();
    let max_iters = nr.max(ne) * 2;
    for _ in 0..max_iters {
        let mut max_diff = 0.0f32;
        for i in 0..nr {
            let i0 = i.saturating_sub(1);
            let i1 = (i + 1).min(nr - 1);
            for j in 0..ne {
                let idx = i * ne + j;
                if known[idx] {
                    next[idx] = heights[idx];
                    continue;
                }
                let j0 = j.saturating_sub(1);
                let j1 = (j + 1).min(ne - 1);
                let avg = 0.25 * (heights[i0 * ne + j] + heights[i1 * ne + j] + heights[i * ne + j0] + heights[i * ne + j1]);
                max_diff = max_diff.max((avg - heights[idx]).abs());
                next[idx] = avg;
            }
        }
        heights.copy_from_slice(&next);
        if max_diff < 1e-5 {
            break;
        }
    }
}

/// Detail-adaptive smoothing: preserves the wavy silhouette contour on model cells
/// proportionally to `detail_strength * anchor[k]`, while smoothly blending empty margin cells.
pub fn adaptive_smooth_field(
    heights: &mut [f32],
    anchors: &[f32],
    known: &[bool],
    nr: usize,
    ne: usize,
    passes: usize,
    detail_strength: f32,
) {
    if passes == 0 || nr < 2 || ne < 2 {
        return;
    }
    let orig = heights.to_vec();
    let strength = detail_strength.clamp(0.0, 1.0);
    let mut next = vec![0.0f32; nr * ne];
    for _ in 0..passes {
        for i in 0..nr {
            let i0 = i.saturating_sub(1);
            let i1 = (i + 1).min(nr - 1);
            for j in 0..ne {
                let idx = i * ne + j;
                let j0 = j.saturating_sub(1);
                let j1 = (j + 1).min(ne - 1);
                let blurred = (heights[i0 * ne + j]
                    + heights[i1 * ne + j]
                    + heights[i * ne + j0]
                    + heights[i * ne + j1]
                    + 4.0 * heights[idx])
                    * 0.125;
                if known[idx] {
                    // Pull silhouette-anchored cells back toward their detail contour so fine waves survive.
                    let hold = (strength * anchors[idx] * 0.65).clamp(0.0, 0.85);
                    next[idx] = blurred * (1.0 - hold) + orig[idx] * hold;
                } else {
                    next[idx] = blurred;
                }
            }
        }
        heights.copy_from_slice(&next);
    }
}

/// Edge-padded 5-point box blur.
pub fn smooth_field(heights: &mut [f32], nr: usize, ne: usize, passes: usize) {
    if passes == 0 || nr < 2 || ne < 2 {
        return;
    }
    let mut next = vec![0.0f32; nr * ne];
    for _ in 0..passes {
        for i in 0..nr {
            let i0 = i.saturating_sub(1);
            let i1 = (i + 1).min(nr - 1);
            for j in 0..ne {
                let j0 = j.saturating_sub(1);
                let j1 = (j + 1).min(ne - 1);
                let c = heights[i * ne + j];
                next[i * ne + j] =
                    (heights[i0 * ne + j] + heights[i1 * ne + j] + heights[i * ne + j0] + heights[i * ne + j1] + 4.0 * c)
                        * 0.125;
            }
        }
        heights.copy_from_slice(&next);
    }
}

pub fn linspace(a: f32, b: f32, n: usize) -> Vec<f32> {
    if n <= 1 {
        return vec![a];
    }
    let denom = (n - 1) as f32;
    (0..n).map(|i| a + (b - a) * (i as f32 / denom)).collect()
}
