//! Sprues, runners, vents (round, plastisol flat slot, square), and multi-cavity array feed systems.
//!
//! All channel geometry is generated directly as watertight `TriMesh` solids in world space.
//! Because `sculpt-volume::boolean_with` treats overlapping closed shells in one mesh as their
//! union, all channels can be appended together and subtracted in a single fast parallel pass.

use std::f32::consts::TAU;

use glam::Vec3;
use sculpt_geom::TriMesh;
use sculpt_geom::units::{from_millimetres as mm, to_millimetres as to_mm};
use serde::{Deserialize, Serialize};

use crate::frame::BlockBounds;
use crate::parting::PartingSurface;
use crate::settings::{BlockSide, FeedInlet, MoldHalf, MoldSettings, VentStyle};

const FLOW_OVERRUN: f32 = 1.2;
const SPRUE_SETBACK_MM: f32 = 3.0;
const SPRUE_MIN_DEPTH_MM: f32 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChannelKind {
    Sprue,
    Runner,
    Vent,
}

impl ChannelKind {
    pub fn label(self) -> &'static str {
        match self {
            ChannelKind::Sprue => "Sprue",
            ChannelKind::Runner => "Runner",
            ChannelKind::Vent => "Vent",
        }
    }

    pub fn parse(s: &str) -> Option<ChannelKind> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sprue" | "pour" => Some(ChannelKind::Sprue),
            "runner" | "gate" => Some(ChannelKind::Runner),
            "vent" => Some(ChannelKind::Vent),
            _ => None,
        }
    }
}

/// One editable channel (one or more polylines, e.g. a comb vent has a trunk + stubs).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Channel {
    pub name: String,
    pub kind: ChannelKind,
    /// One or more world-space polylines.
    #[serde(with = "serde_polylines")]
    pub polylines: Vec<Vec<Vec3>>,
    /// Diameter at start of each polyline, in mm.
    pub d_start_mm: f32,
    /// Diameter at end of each polyline, in mm.
    pub d_end_mm: f32,
    /// Optional per-polyline diameter multiplier (used by comb vents where stubs are narrower than trunks).
    pub branch_scale: Vec<f32>,
    /// Mirror across model X/Y/Z axes around model center.
    pub mirror: [bool; 3],
    /// Distance from polyline start where the shallow plastisol slot land begins (mm).
    pub land_start_mm: f32,
}

impl Channel {
    pub fn simple(name: String, kind: ChannelKind, pts: Vec<Vec3>, d_start_mm: f32, d_end_mm: f32) -> Self {
        Self {
            name,
            kind,
            polylines: vec![pts],
            d_start_mm,
            d_end_mm,
            branch_scale: vec![1.0],
            mirror: [false; 3],
            land_start_mm: 1.0,
        }
    }

    /// Build watertight solid mesh(es) for this channel (including mirror copies around `mirror_center`).
    pub fn to_mesh(&self, s: &MoldSettings, parting: &PartingSurface, mirror_center: Vec3) -> TriMesh {
        let mut meshes = Vec::new();
        for (bi, pts) in self.polylines.iter().enumerate() {
            if pts.len() < 2 {
                continue;
            }
            let scale = self.branch_scale.get(bi).copied().unwrap_or(1.0);
            let d_a = self.d_start_mm * scale;
            let d_b = self.d_end_mm * scale;

            let base = if self.kind == ChannelKind::Vent && s.vent_style == VentStyle::Slot {
                sweep_flat_slot(
                    pts,
                    parting,
                    mm(s.slot_width_mm),
                    mm(s.land_depth_mm),
                    mm(s.relief_depth_mm),
                    mm(self.land_start_mm + s.land_len_mm),
                    mm(0.02),
                    s.vent_half,
                )
            } else if self.kind == ChannelKind::Vent && s.vent_style == VentStyle::Square {
                sweep_square_vent(pts, parting, mm(d_a), mm(0.02), s.vent_half)
            } else {
                let segs = match self.kind {
                    ChannelKind::Sprue => 24,
                    ChannelKind::Runner => 16,
                    ChannelKind::Vent => 16,
                };
                let radii: Vec<f32> = (0..pts.len())
                    .map(|i| {
                        let t = i as f32 / (pts.len() - 1).max(1) as f32;
                        mm(0.5 * (d_a + (d_b - d_a) * t))
                    })
                    .collect();
                sweep_round_tube(pts, &radii, segs)
            };

            if !base.is_empty() {
                meshes.push(base);
            }
        }

        let mut combined = append_meshes(&meshes);
        if self.mirror.iter().any(|&m| m) && !combined.is_empty() {
            let mut mirrored = vec![combined.clone()];
            for mask in 1u8..8 {
                let fx = (mask & 1) != 0;
                let fy = (mask & 2) != 0;
                let fz = (mask & 4) != 0;
                if (fx && !self.mirror[0]) || (fy && !self.mirror[1]) || (fz && !self.mirror[2]) {
                    continue;
                }
                let mut copy = combined.clone();
                let odd = (fx as u8 + fy as u8 + fz as u8) % 2 == 1;
                for p in &mut copy.positions {
                    let mut d = *p - mirror_center;
                    if fx { d.x = -d.x; }
                    if fy { d.y = -d.y; }
                    if fz { d.z = -d.z; }
                    *p = mirror_center + d;
                }
                if odd {
                    for tri in copy.indices.chunks_exact_mut(3) {
                        tri.swap(1, 2);
                    }
                }
                mirrored.push(copy);
            }
            combined = append_meshes(&mirrored);
        }
        combined
    }
}

/// Append multiple triangle meshes into one `TriMesh` (no welding needed; `sculpt-volume` unions overlapping shells).
pub fn append_meshes(meshes: &[TriMesh]) -> TriMesh {
    let total_v: usize = meshes.iter().map(|m| m.positions.len()).sum();
    let total_i: usize = meshes.iter().map(|m| m.indices.len()).sum();
    let mut positions = Vec::with_capacity(total_v);
    let mut indices = Vec::with_capacity(total_i);
    for m in meshes {
        if m.positions.is_empty() || m.indices.is_empty() {
            continue;
        }
        let off = positions.len() as u32;
        positions.extend_from_slice(&m.positions);
        indices.extend(m.indices.iter().map(|&i| i + off));
    }
    TriMesh::new(positions, indices)
}

/// Closed capped round tube swept along `pts` with per-point `radii` (parallel-transported frame).
pub fn sweep_round_tube(pts: &[Vec3], radii: &[f32], segs: usize) -> TriMesh {
    let segs = segs.clamp(6, 64);
    if pts.len() < 2 || pts.len() != radii.len() {
        return TriMesh::default();
    }

    // Remove consecutive duplicate points.
    let mut clean_p = vec![pts[0]];
    let mut clean_r = vec![radii[0].max(1e-4)];
    for i in 1..pts.len() {
        if (pts[i] - *clean_p.last().unwrap()).length_squared() > 1e-10 {
            clean_p.push(pts[i]);
            clean_r.push(radii[i].max(1e-4));
        }
    }
    if clean_p.len() < 2 {
        return TriMesh::default();
    }

    let n = clean_p.len();
    let mut tangents = Vec::with_capacity(n);
    for i in 0..n {
        let t = if i == 0 {
            (clean_p[1] - clean_p[0]).normalize_or_zero()
        } else if i == n - 1 {
            (clean_p[n - 1] - clean_p[n - 2]).normalize_or_zero()
        } else {
            ((clean_p[i] - clean_p[i - 1]).normalize_or_zero() + (clean_p[i + 1] - clean_p[i]).normalize_or_zero())
                .normalize_or_zero()
        };
        tangents.push(if t.length_squared() > 1e-8 { t } else { Vec3::X });
    }

    // Parallel transport normal frame along polyline to avoid twisting.
    let mut normal = any_perp(tangents[0]);
    let mut positions = Vec::with_capacity(n * segs + 2);
    for i in 0..n {
        let t = tangents[i];
        if i > 0 {
            normal = (normal - t * normal.dot(t)).normalize_or_zero();
            if normal.length_squared() < 1e-6 {
                normal = any_perp(t);
            }
        }
        let binormal = t.cross(normal).normalize_or_zero();
        let r = clean_r[i];
        for s in 0..segs {
            let a = TAU * (s as f32 / segs as f32);
            let dir = normal * a.cos() + binormal * a.sin();
            positions.push(clean_p[i] + dir * r);
        }
    }

    let cap0 = positions.len() as u32;
    positions.push(clean_p[0]);
    let cap1 = positions.len() as u32;
    positions.push(clean_p[n - 1]);

    let mut indices = Vec::with_capacity((n - 1) * segs * 6 + segs * 6);
    for i in 0..(n - 1) {
        let r0 = (i * segs) as u32;
        let r1 = ((i + 1) * segs) as u32;
        for s in 0..segs {
            let ns = (s + 1) % segs;
            let a = r0 + s as u32;
            let b = r0 + ns as u32;
            let c = r1 + ns as u32;
            let d = r1 + s as u32;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    // Start cap (faces -tangent)
    for s in 0..segs {
        let ns = (s + 1) % segs;
        indices.extend_from_slice(&[cap0, ns as u32, s as u32]);
    }
    // End cap (faces +tangent)
    let last = ((n - 1) * segs) as u32;
    for s in 0..segs {
        let ns = (s + 1) % segs;
        indices.extend_from_slice(&[cap1, last + s as u32, last + ns as u32]);
    }

    TriMesh::new(positions, indices)
}

/// Closed flat rectangular plastisol vent slot draped onto `parting`:
/// shallow (`land_depth`) for the first `land_end` along the curve, deeper (`relief_depth`) after.
#[allow(clippy::too_many_arguments)]
pub fn sweep_flat_slot(
    pts: &[Vec3],
    parting: &PartingSurface,
    width: f32,
    land_depth: f32,
    relief_depth: f32,
    land_end: f32,
    below: f32,
    half: MoldHalf,
) -> TriMesh {
    let draped = parting.drape_polyline(pts, mm(0.5));
    if draped.len() < 2 {
        return TriMesh::default();
    }
    let u_dir = match half {
        MoldHalf::A => -parting.frame.u,
        MoldHalf::B => parting.frame.u,
    };
    let hw = 0.5 * width.max(1e-4);

    let mut dist = 0.0f32;
    let mut rings: Vec<[Vec3; 4]> = Vec::with_capacity(draped.len());
    for i in 0..draped.len() {
        if i > 0 {
            dist += (draped[i] - draped[i - 1]).length();
        }
        let tan = if i == 0 {
            (draped[1] - draped[0]).normalize_or_zero()
        } else if i == draped.len() - 1 {
            (draped[i] - draped[i - 1]).normalize_or_zero()
        } else {
            (draped[i + 1] - draped[i - 1]).normalize_or_zero()
        };
        let side = u_dir.cross(tan).normalize_or_zero();
        let side = if side.length_squared() > 1e-6 { side } else { parting.frame.e };
        let depth = if dist < land_end { land_depth } else { relief_depth };
        let p = draped[i];
        let bot = p - u_dir * below;
        let top = p + u_dir * depth;
        rings.push([bot - side * hw, bot + side * hw, top + side * hw, top - side * hw]);
    }
    loft_quad_rings(&rings)
}

/// Closed square vent cut full depth into one half, draped on `parting`.
pub fn sweep_square_vent(
    pts: &[Vec3],
    parting: &PartingSurface,
    side_size: f32,
    below: f32,
    half: MoldHalf,
) -> TriMesh {
    sweep_flat_slot(pts, parting, side_size, side_size, side_size, 0.0, below, half)
}

fn loft_quad_rings(rings: &[[Vec3; 4]]) -> TriMesh {
    if rings.len() < 2 {
        return TriMesh::default();
    }
    let mut positions = Vec::with_capacity(rings.len() * 4);
    for r in rings {
        positions.extend_from_slice(r);
    }
    let mut indices = Vec::with_capacity((rings.len() - 1) * 24 + 12);
    for i in 0..(rings.len() - 1) {
        let r0 = (i * 4) as u32;
        let r1 = ((i + 1) * 4) as u32;
        for s in 0..4u32 {
            let ns = (s + 1) % 4;
            let a = r0 + s;
            let b = r0 + ns;
            let c = r1 + ns;
            let d = r1 + s;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    // Start cap
    indices.extend_from_slice(&[0, 3, 2, 0, 2, 1]);
    // End cap
    let last = ((rings.len() - 1) * 4) as u32;
    indices.extend_from_slice(&[last, last + 1, last + 2, last, last + 2, last + 3]);
    TriMesh::new(positions, indices)
}

/// Simple closed frustum (cylinder / funnel) from `p0` (radius `r0`) to `p1` (radius `r1`).
pub fn frustum_mesh(p0: Vec3, p1: Vec3, r0: f32, r1: f32, segs: usize) -> TriMesh {
    sweep_round_tube(&[p0, p1], &[r0, r1], segs)
}

/// Build automatic single-model sprue + far vent + optional side vents.
pub fn auto_single_channels(
    s: &MoldSettings,
    model_pts_world: &[Vec3],
    parting: &PartingSurface,
    bounds: BlockBounds,
) -> (Vec<Channel>, Vec<String>) {
    let mut out = Vec::new();
    let mut warns = Vec::new();
    if model_pts_world.is_empty() {
        return (out, warns);
    }

    let frame = parting.frame;
    let cl: Vec<Vec3> = model_pts_world.iter().map(|&p| frame.to_frame(p)).collect();
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for &p in &cl {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let ext = (hi - lo).max(Vec3::splat(1e-4));

    let near: Vec<Vec3> = cl
        .iter()
        .copied()
        .filter(|p| (p.y - parting.height_at(p.x, p.z)).abs() <= 0.2 * ext.y)
        .collect();
    let cand = if near.is_empty() { &cl } else { &near };

    let eps = 0.05 * mm(s.padding_mm);
    let inset = mm(s.inset_mm);

    let mut make_ch = |name: &str, kind: ChannelKind, travel_r: bool, sgn: f32, ra_mm: f32, rb_mm: f32| {
        let tip = *cand
            .iter()
            .max_by(|a, b| {
                let va = if travel_r { a.x * sgn } else { a.z * sgn };
                let vb = if travel_r { b.x * sgn } else { b.z * sgn };
                va.partial_cmp(&vb).unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap();
        let slab = 0.06 * if travel_r { ext.x } else { ext.z };
        let tip_coord = if travel_r { tip.x } else { tip.z };
        let mut other_vals: Vec<f32> = cl
            .iter()
            .filter(|p| (if travel_r { p.x } else { p.z }) * sgn >= tip_coord * sgn - slab)
            .map(|p| if travel_r { p.z } else { p.x })
            .collect();
        other_vals.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let other = if other_vals.is_empty() {
            if travel_r { tip.z } else { tip.x }
        } else {
            other_vals[other_vals.len() / 2]
        };

        let (r_c, e_c) = if travel_r { (tip.x, other) } else { (other, tip.z) };
        let u_c = parting.height_at(r_c, e_c);
        let room = (u_c - bounds.u_bot).min(bounds.u_top - u_c).max(1e-4);
        let cap_mm = to_mm(0.85 * room);
        let rb = rb_mm.min(cap_mm);
        let ra = ra_mm.min(rb);
        if kind == ChannelKind::Sprue && ra < ra_mm * 0.999 {
            warns.push(format!(
                "Sprue narrowed to {:.1} mm (wanted {:.1} mm) - increase wall thickness.",
                2.0 * ra,
                2.0 * ra_mm
            ));
        }

        let edge = if travel_r {
            if sgn > 0.0 { bounds.r1 } else { bounds.r0 }
        } else if sgn > 0.0 {
            bounds.e1
        } else {
            bounds.e0
        };
        let t0 = tip_coord - sgn * inset;
        let t1 = edge + sgn * eps;

        let mut pts = Vec::with_capacity(6);
        for k in 0..6 {
            let f = k as f32 / 5.0;
            let t = t0 + (t1 - t0) * f;
            let (rr, ee) = if travel_r { (t, other) } else { (other, t) };
            pts.push(parting.world_at(rr, ee));
        }
        out.push(Channel::simple(name.to_string(), kind, pts, 2.0 * ra, 2.0 * rb));
    };

    let dir_r = s.sprue_end.sign();
    if s.sprue {
        let r_in = 0.5 * s.sprue_d_mm;
        let r_out = s.sprue_funnel_r_mm.max(r_in);
        make_ch("Auto Sprue", ChannelKind::Sprue, true, dir_r, r_in, r_out);
    }
    if s.vent_far {
        let rv = 0.5 * s.vent_d_mm;
        make_ch("Auto Vent Far", ChannelKind::Vent, true, -dir_r, rv, rv);
    }
    if s.vent_sides {
        let rv = 0.5 * s.vent_d_mm;
        make_ch("Auto Vent +E", ChannelKind::Vent, false, 1.0, rv, rv);
        make_ch("Auto Vent -E", ChannelKind::Vent, false, -1.0, rv, rv);
    }
    (out, warns)
}

/// Multi-cavity array feed system: injector nozzle socket, flow channel across heads,
/// gates into each lure, and optional far-end vents.
pub fn array_feed_channels(
    s: &MoldSettings,
    lure_world_meshes: &[TriMesh],
    parting: &PartingSurface,
    bounds: BlockBounds,
) -> (Vec<Channel>, String, Vec<String>) {
    let mut out = Vec::new();
    let mut warns = Vec::new();
    if lure_world_meshes.is_empty() {
        return (out, String::new(), warns);
    }

    let frame = parting.frame;
    let sgn = s.sprue_end.sign();
    let (edge, far_edge) = if sgn > 0.0 { (bounds.r1, bounds.r0) } else { (bounds.r0, bounds.r1) };
    let eps = 0.05 * mm(s.padding_mm);
    let inset = mm(s.inset_mm);

    // Find feed-facing and far-facing tips of every lure in the array.
    let mut tips = Vec::with_capacity(lure_world_meshes.len());
    for mesh in lure_world_meshes {
        if mesh.positions.is_empty() {
            continue;
        }
        let cl: Vec<Vec3> = mesh.positions.iter().map(|&p| frame.to_frame(p)).collect();
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for &p in &cl {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let ext = (hi - lo).max(Vec3::splat(1e-4));
        let near: Vec<Vec3> = cl
            .iter()
            .copied()
            .filter(|p| (p.y - parting.height_at(p.x, p.z)).abs() <= 0.2 * ext.y)
            .collect();
        let cand = if near.is_empty() { &cl } else { &near };

        let find_end = |dir: f32| -> (f32, f32) {
            let tip = *cand
                .iter()
                .max_by(|a, b| (a.x * dir).partial_cmp(&(b.x * dir)).unwrap_or(std::cmp::Ordering::Equal))
                .unwrap();
            let slab = 0.06 * ext.x;
            let mut es: Vec<f32> = cl
                .iter()
                .filter(|p| p.x * dir >= tip.x * dir - slab)
                .map(|p| p.z)
                .collect();
            es.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let e_med = if es.is_empty() { tip.z } else { es[es.len() / 2] };
            (tip.x, e_med)
        };
        tips.push((find_end(sgn), find_end(-sgn)));
    }
    if tips.is_empty() {
        return (out, String::new(), warns);
    }

    let n = tips.len();
    let d_sprue = s.nozzle_mm + s.nozzle_clear_mm;
    let d_flow = if s.flow_d_mm > 0.0 {
        s.flow_d_mm
    } else {
        (s.gate_d_mm * (n as f32).sqrt()).clamp(s.gate_d_mm, d_sprue)
    };
    let d_gate = s.gate_d_mm.min(d_flow);
    let r_flow = mm(0.5 * d_flow);
    let r_sprue = mm(0.5 * d_sprue);

    let lead = tips
        .iter()
        .map(|t| t.0.0 * sgn)
        .fold(f32::NEG_INFINITY, f32::max)
        * sgn;
    let mut line = lead + sgn * (mm(s.gate_len_mm) + r_flow);
    let limit = edge - sgn * 1.2 * r_flow;
    if (line - limit) * sgn > 0.0 {
        line = limit;
        warns.push("Tight room for flow channel - increase Padding or lower Gate length.".into());
    }

    let make_path = |ra: f32, ea: f32, rb: f32, eb: f32, steps: usize, flat: bool| -> Vec<Vec3> {
        let u0 = parting.height_at(ra, ea);
        (0..steps)
            .map(|k| {
                let t = k as f32 / (steps - 1).max(1) as f32;
                let r = ra + (rb - ra) * t;
                let e = ea + (eb - ea) * t;
                let u = if flat { u0 } else { parting.height_at(r, e) };
                frame.to_world(Vec3::new(r, u, e))
            })
            .collect()
    };

    // Gates
    let mut gate_polylines = Vec::with_capacity(n);
    for &((rg, eg), _) in &tips {
        gate_polylines.push(make_path(rg - sgn * inset, eg, line, eg, 6, false));
    }
    out.push(Channel {
        name: "Auto Feed Gates".into(),
        kind: ChannelKind::Runner,
        polylines: gate_polylines,
        d_start_mm: d_gate,
        d_end_mm: d_gate,
        branch_scale: vec![1.0; n],
        mirror: [false; 3],
        land_start_mm: s.inset_mm,
    });

    // Flow channel
    let e_min = tips.iter().map(|t| t.0.1).fold(f32::INFINITY, f32::min);
    let e_max = tips.iter().map(|t| t.0.1).fold(f32::NEG_INFINITY, f32::max);
    let mut f_lo = e_min - FLOW_OVERRUN * r_flow;
    let mut f_hi = e_max + FLOW_OVERRUN * r_flow;

    let mut e_from = 0.5 * (e_min + e_max);
    match s.feed_inlet {
        FeedInlet::End => {}
        FeedInlet::SidePos => {
            e_from = (e_max + r_flow + r_sprue + mm(SPRUE_SETBACK_MM)).min(bounds.e1 - mm(SPRUE_MIN_DEPTH_MM));
            f_hi = f_hi.max(e_from + 0.5 * r_sprue);
        }
        FeedInlet::SideNeg => {
            e_from = (e_min - r_flow - r_sprue - mm(SPRUE_SETBACK_MM)).max(bounds.e0 + mm(SPRUE_MIN_DEPTH_MM));
            f_lo = f_lo.min(e_from - 0.5 * r_sprue);
        }
    }

    if n > 1 {
        let flow_pts = make_path(line, f_lo, line, f_hi, (4 * n).max(8), false);
        out.push(Channel::simple("Auto Flow Channel".into(), ChannelKind::Runner, flow_pts, d_flow, d_flow));
    }

    // Injector socket sprue (flat so its shoulder is square for the nozzle)
    let sprue_pts = match s.feed_inlet {
        FeedInlet::End => make_path(line, e_from, edge + sgn * eps, e_from, 6, true),
        FeedInlet::SidePos => make_path(line, e_from, line, bounds.e1 + eps, 6, true),
        FeedInlet::SideNeg => make_path(line, e_from, line, bounds.e0 - eps, 6, true),
    };
    out.push(Channel::simple("Auto Injector Sprue".into(), ChannelKind::Sprue, sprue_pts, d_sprue, d_sprue));

    // Far-end vents
    if s.vent_far {
        let mut vent_polylines = Vec::with_capacity(n);
        for &(_, (rv, ev)) in &tips {
            vent_polylines.push(make_path(rv + sgn * inset, ev, far_edge - sgn * eps, ev, 6, false));
        }
        out.push(Channel {
            name: "Auto Array Vents".into(),
            kind: ChannelKind::Vent,
            polylines: vent_polylines,
            d_start_mm: s.vent_d_mm,
            d_end_mm: s.vent_d_mm,
            branch_scale: vec![1.0; n],
            mirror: [false; 3],
            land_start_mm: s.inset_mm,
        });
    }

    let summary = format!(
        "Feed: {n} cavities, {d_sprue:.1} mm sprue (nozzle {:.1}), {d_flow:.1} mm flow, {d_gate:.1} mm gates ({})",
        s.nozzle_mm,
        s.feed_inlet.label()
    );
    (out, summary, warns)
}

/// Place a single click-to-place channel from `world_hit` out to the chosen or nearest block edge.
pub fn place_click_channel(
    kind: ChannelKind,
    world_hit: Vec3,
    s: &MoldSettings,
    parting: &PartingSurface,
    bounds: BlockBounds,
    name: String,
) -> Channel {
    let f = parting.frame.to_frame(world_hit);
    let r = f.x;
    let e = f.z;
    let (axis_r, sgn) = resolve_block_side(s.chan_dir, r, e, bounds);
    let inset = mm(s.inset_mm);
    let eps = 0.05 * mm(s.padding_mm);

    let (ra, ea, rb, eb) = if axis_r {
        let edge = if sgn > 0.0 { bounds.r1 } else { bounds.r0 };
        (r - sgn * inset, e, edge + sgn * eps, e)
    } else {
        let edge = if sgn > 0.0 { bounds.e1 } else { bounds.e0 };
        (r, e - sgn * inset, r, edge + sgn * eps)
    };

    let u_hold = parting.height_at(r, e);
    let level = kind == ChannelKind::Vent && s.vent_level;
    let pts: Vec<Vec3> = (0..6)
        .map(|k| {
            let t = k as f32 / 5.0;
            let rr = ra + (rb - ra) * t;
            let ee = ea + (eb - ea) * t;
            let uu = if level { u_hold } else { parting.height_at(rr, ee) };
            parting.frame.to_world(Vec3::new(rr, uu, ee))
        })
        .collect();

    let (d_a, d_b) = match kind {
        ChannelKind::Sprue => (s.sprue_d_mm, (2.0 * s.sprue_funnel_r_mm).max(s.sprue_d_mm)),
        ChannelKind::Runner => (s.runner_d_mm, s.runner_d_mm),
        ChannelKind::Vent => (s.vent_d_mm, s.vent_d_mm),
    };
    let mut ch = Channel::simple(name, kind, pts, d_a, d_b);
    ch.mirror = s.click_mirror;
    ch.land_start_mm = s.inset_mm;
    ch
}

fn resolve_block_side(dir: BlockSide, r: f32, e: f32, bounds: BlockBounds) -> (bool, f32) {
    match dir {
        BlockSide::RPos => (true, 1.0),
        BlockSide::RNeg => (true, -1.0),
        BlockSide::EPos => (false, 1.0),
        BlockSide::ENeg => (false, -1.0),
        BlockSide::Auto => {
            let cands = [
                (bounds.r1 - r, true, 1.0),
                (r - bounds.r0, true, -1.0),
                (bounds.e1 - e, false, 1.0),
                (e - bounds.e0, false, -1.0),
            ];
            let best = cands
                .iter()
                .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
                .unwrap();
            (best.1, best.2)
        }
    }
}

fn any_perp(v: Vec3) -> Vec3 {
    let ref_v = if v.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    v.cross(ref_v).normalize_or_zero()
}

mod serde_polylines {
    use glam::Vec3;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &[Vec<Vec3>], s: S) -> Result<S::Ok, S::Error> {
        let raw: Vec<Vec<[f32; 3]>> = v.iter().map(|pl| pl.iter().map(|p| p.to_array()).collect()).collect();
        raw.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Vec<Vec3>>, D::Error> {
        let raw = Vec::<Vec<[f32; 3]>>::deserialize(d)?;
        Ok(raw
            .into_iter()
            .map(|pl| pl.into_iter().map(Vec3::from_array).collect())
            .collect())
    }
}
