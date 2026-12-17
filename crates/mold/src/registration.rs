//! Registration features between mold halves:
//! - Pyramid keys (square flat-topped pyramids on Half A + clearance sockets in Half B)
//! - Printed knobs (tapered frustum pins on Half A + clearance sockets in Half B)
//! - Steel dowel bores (press-fit bore + knock-out vent in Half A, slip-fit bore + chamfer in Half B)
//! - Clear-spot corner search avoiding channels & cavities + Dowel Fit Test 5-step coupon.

use std::f32::consts::TAU;

use glam::Vec3;
use sculpt_geom::TriMesh;
use sculpt_geom::units::{from_millimetres as mm, to_millimetres as to_mm};
use sculpt_volume::TriangleBvh;

use crate::channels::{append_meshes, frustum_mesh};
use crate::frame::{BlockBounds, MoldFrame};
use crate::parting::PartingSurface;
use crate::settings::{MoldSettings, PinStyle};

const DOWEL_SEGS: usize = 48;
const DOWEL_VENT_MM: f32 = 1.5;
const DOWEL_MIN_WALL_MM: f32 = 1.5;
const PIN_EDGE_WALL_MM: f32 = 3.0;
const FIT_TEST_STEPS: [f32; 5] = [-0.10, -0.05, 0.0, 0.05, 0.10];

/// Computed steel dowel dimensions in mm.
#[derive(Clone, Copy, Debug)]
pub struct DowelDims {
    pub press_d_mm: f32,
    pub slip_d_mm: f32,
    pub press_depth_mm: f32,
    pub stand_mm: f32,
    pub slip_depth_mm: f32,
    pub mouth_r_mm: f32,
}

pub fn dowel_dims(s: &MoldSettings) -> DowelDims {
    let d = s.dowel_d_mm;
    let press_depth = s.dowel_press_depth_mm.min(s.dowel_len_mm);
    let stand = (s.dowel_len_mm - press_depth).max(0.0);
    let press_d = d + s.dowel_press_mm;
    let slip_d = d + s.dowel_slip_mm;
    DowelDims {
        press_d_mm: press_d,
        slip_d_mm: slip_d,
        press_depth_mm: press_depth,
        stand_mm: stand,
        slip_depth_mm: stand + s.dowel_gap_mm,
        mouth_r_mm: 0.5 * press_d.max(slip_d) + s.dowel_chamfer_mm,
    }
}

/// Output of registration generation: meshes for Half A and Half B + diagnostics.
pub struct RegistrationResult {
    /// For Pyramid/Printed: UNION onto Half A. For Dowel: SUBTRACT from Half A.
    pub half_a_mesh: TriMesh,
    /// Always SUBTRACT from Half B.
    pub half_b_mesh: TriMesh,
    pub half_a_is_subtract: bool,
    pub spots_re: Vec<(f32, f32)>,
    pub pins_moved: usize,
    pub pins_stuck: usize,
    pub summary: String,
    pub warnings: Vec<String>,
}

/// Find clear corner positions `(r, e)` for the 4 registration pins, sliding along edges if a channel blocks them.
pub fn find_pin_spots(
    s: &MoldSettings,
    pad: (f32, f32),
    bounds: BlockBounds,
    frame: MoldFrame,
    avoid_bvh: Option<&TriangleBvh>,
    overrides_world: &[Vec3],
) -> (Vec<(f32, f32)>, usize, usize) {
    let keep = mm(crate::frame::SIZE_MIN_MM);
    let ra = (pad.0 - mm(s.trim_start_mm)).max(keep);
    let rb = (pad.0 - mm(s.trim_end_mm)).max(keep);
    let pe = pad.1;

    let (pin_r, need) = match s.pin_style {
        PinStyle::Dowel => {
            let pr = mm(dowel_dims(s).mouth_r_mm);
            (pr, pr + mm(1.0))
        }
        PinStyle::Pyramid => {
            let pr = mm(0.5 * s.key_base_mm + s.key_clr_mm);
            (pr, pr * std::f32::consts::SQRT_2 + mm(1.0))
        }
        PinStyle::Printed => {
            let pr = mm(s.pin_radius_mm).min(0.42 * pad.0.min(pad.1));
            (pr, pr + mm(s.pin_clearance_mm) + mm(1.0))
        }
    };

    let ew = pin_r + mm(PIN_EDGE_WALL_MM);
    let oa = (0.5 * ra).max(ew);
    let ob = (0.5 * rb).max(ew);
    let oe = (0.5 * pe).max(ew);

    let corners = [
        (bounds.r0 + oa, bounds.e0 + oe),
        (bounds.r0 + oa, bounds.e1 - oe),
        (bounds.r1 - ob, bounds.e0 + oe),
        (bounds.r1 - ob, bounds.e1 - oe),
    ];

    let mut spots = Vec::with_capacity(4);
    let mut moved = 0usize;
    let mut stuck = 0usize;

    if let Some(bvh) = avoid_bvh.filter(|b| !b.is_empty()) {
        let is_clear = |rc: f32, ec: f32| -> bool {
            for k in 0..9 {
                let u = bounds.u_bot + (bounds.u_top - bounds.u_bot) * (k as f32 / 8.0);
                let q = frame.to_world(Vec3::new(rc, u, ec));
                if bvh.contains(q) || bvh.distance(q) < need {
                    return false;
                }
            }
            true
        };

        let rmid = 0.5 * (bounds.r0 + bounds.r1);
        let emid = 0.5 * (bounds.e0 + bounds.e1);
        let step = (0.5 * pin_r).max(mm(0.5));

        for &(rc, ec) in &corners {
            let mut cands = vec![(0.0f32, rc, ec)];
            let mut t = step;
            while t < (rmid - rc).abs() {
                cands.push((t, rc + t.copysign(rmid - rc), ec));
                t += step;
            }
            let mut t = step;
            while t < (emid - ec).abs() {
                cands.push((t, rc, ec + t.copysign(emid - ec)));
                t += step;
            }
            cands.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

            if let Some(&(_, pr, pe)) = cands.iter().find(|&&(_, pr, pe)| is_clear(pr, pe)) {
                if (pr - rc).abs() > 1e-5 || (pe - ec).abs() > 1e-5 {
                    moved += 1;
                }
                spots.push((pr, pe));
            } else {
                stuck += 1;
                spots.push((rc, ec));
            }
        }
    } else {
        spots.extend_from_slice(&corners);
    }

    // Apply manual pin overrides (each takes over the nearest automatic spot).
    let mut taken = vec![false; spots.len()];
    for &w in overrides_world {
        let f = frame.to_frame(w);
        if let Some((idx, _)) = spots
            .iter()
            .enumerate()
            .filter(|(i, _)| !taken[*i])
            .min_by(|(_, a), (_, b)| {
                let da = (a.0 - f.x).powi(2) + (a.1 - f.z).powi(2);
                let db = (b.0 - f.x).powi(2) + (b.1 - f.z).powi(2);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
        {
            spots[idx] = (f.x, f.z);
            taken[idx] = true;
        }
    }

    (spots, moved, stuck)
}

/// Generate registration meshes (keys/knobs/dowels) for Half A and Half B.
pub fn build_registration(
    s: &MoldSettings,
    pad: (f32, f32),
    bounds: BlockBounds,
    parting: &PartingSurface,
    avoid_bvh: Option<&TriangleBvh>,
    overrides_world: &[Vec3],
) -> RegistrationResult {
    let (spots, pins_moved, pins_stuck) =
        find_pin_spots(s, pad, bounds, parting.frame, avoid_bvh, overrides_world);

    let mut warnings = Vec::new();
    if pins_stuck > 0 {
        warnings.push(format!(
            "{pins_stuck} pin(s) found no clear spot and stayed at the corner - raise Padding."
        ));
    }

    match s.pin_style {
        PinStyle::Pyramid => {
            let (ma, mb, summary, mut w) = build_pyramid_keys(s, &spots, bounds, parting);
            warnings.append(&mut w);
            RegistrationResult {
                half_a_mesh: ma,
                half_b_mesh: mb,
                half_a_is_subtract: false,
                spots_re: spots,
                pins_moved,
                pins_stuck,
                summary,
                warnings,
            }
        }
        PinStyle::Printed => {
            let (ma, mb, summary) = build_printed_knobs(s, pad, &spots, bounds, parting);
            RegistrationResult {
                half_a_mesh: ma,
                half_b_mesh: mb,
                half_a_is_subtract: false,
                spots_re: spots,
                pins_moved,
                pins_stuck,
                summary,
                warnings,
            }
        }
        PinStyle::Dowel => {
            let (ma, mb, summary, mut w) = build_dowel_holes(s, &spots, bounds, parting);
            warnings.append(&mut w);
            RegistrationResult {
                half_a_mesh: ma,
                half_b_mesh: mb,
                half_a_is_subtract: true,
                spots_re: spots,
                pins_moved,
                pins_stuck,
                summary,
                warnings,
            }
        }
    }
}

fn build_pyramid_keys(
    s: &MoldSettings,
    spots: &[(f32, f32)],
    bounds: BlockBounds,
    parting: &PartingSurface,
) -> (TriMesh, TriMesh, String, Vec<String>) {
    let b = mm(0.5 * s.key_base_mm);
    let t = mm(0.5 * s.key_top_mm).min(b);
    let c = mm(s.key_clr_mm);
    let g = mm(s.key_gap_mm);
    let skirt = mm(0.5);

    let mut keys = Vec::with_capacity(spots.len());
    let mut socks = Vec::with_capacity(spots.len());
    let mut short = 0usize;
    let mut min_edge = f32::INFINITY;
    let mut min_h = f32::INFINITY;

    for &(rc, ec) in spots {
        let hc = parting.height_at(rc, ec);
        let f = b + c;
        let mut hmin = hc;
        for dr in [-f, 0.0, f] {
            for de in [-f, 0.0, f] {
                hmin = hmin.min(parting.height_at(rc + dr, ec + de));
            }
        }
        let mut h = mm(s.key_h_mm);
        let room = 0.6 * (bounds.u_top - hc) - g;
        if h > room {
            h = room.max(mm(0.5));
            short += 1;
        }
        min_h = min_h.min(h);
        let slope = (b - t) / h.max(1e-5);
        let low = (hmin - skirt).max(bounds.u_bot + 0.25 * (hc - bounds.u_bot));

        keys.push(square_stack(parting.frame, rc, ec, &[(low, b), (hc, b), (hc + h, t)]));
        let sock_top = (b + c - slope * (h + g)).max(0.1 * b);
        socks.push(square_stack(
            parting.frame,
            rc,
            ec,
            &[(hmin - skirt, b + c), (hc, b + c), (hc + h + g, sock_top)],
        ));
        let edge = (rc - bounds.r0)
            .min(bounds.r1 - rc)
            .min(ec - bounds.e0)
            .min(bounds.e1 - ec)
            - f;
        min_edge = min_edge.min(edge);
    }

    let mut warns = Vec::new();
    if short > 0 {
        warns.push(format!("Half B too thin for full key height at {short} key(s) - shortened."));
    }
    if min_edge.is_finite() && to_mm(min_edge) < DOWEL_MIN_WALL_MM {
        warns.push(format!(
            "Key sockets come within {:.1} mm of block edge - raise Padding.",
            to_mm(min_edge)
        ));
    }
    let summary = format!(
        "Pyramid keys: {} x {:.1} mm base / {:.1} mm top / {:.1} mm tall (+{:.2} mm clearance)",
        spots.len(),
        s.key_base_mm,
        s.key_top_mm,
        if min_h.is_finite() { to_mm(min_h) } else { s.key_h_mm },
        s.key_clr_mm
    );
    (append_meshes(&keys), append_meshes(&socks), summary, warns)
}

fn build_printed_knobs(
    s: &MoldSettings,
    pad: (f32, f32),
    spots: &[(f32, f32)],
    bounds: BlockBounds,
    parting: &PartingSurface,
) -> (TriMesh, TriMesh, String) {
    let hcs: Vec<f32> = spots.iter().map(|&(r, e)| parting.height_at(r, e)).collect();
    let min_lo = hcs.iter().map(|&h| h - bounds.u_bot).fold(f32::INFINITY, f32::min);
    let min_hi = hcs.iter().map(|&h| bounds.u_top - h).fold(f32::INFINITY, f32::min);
    let pin_h = mm(s.pin_height_mm).min(0.6 * min_lo.min(min_hi)).max(mm(0.5));
    let pin_r = mm(s.pin_radius_mm).min(0.42 * pad.0.min(pad.1)).max(mm(0.3));
    let clr = mm(s.pin_clearance_mm);
    let embed = (0.5 * pin_h).min(0.5 * min_lo);

    let mut pins = Vec::with_capacity(spots.len());
    let mut socks = Vec::with_capacity(spots.len());
    for (&(rc, ec), &hc) in spots.iter().zip(&hcs) {
        let mut hmin = hc;
        for dr in [-pin_r, 0.0, pin_r] {
            for de in [-pin_r, 0.0, pin_r] {
                hmin = hmin.min(parting.height_at(rc + dr, ec + de));
            }
        }
        let p0 = parting.frame.to_world(Vec3::new(rc, hmin - embed, ec));
        let p1 = parting.frame.to_world(Vec3::new(rc, hc + pin_h, ec));
        pins.push(frustum_mesh(p0, p1, pin_r, pin_r * 0.75, 24));

        let s0 = parting.frame.to_world(Vec3::new(rc, hmin - 0.05 * pin_h, ec));
        let s1 = parting.frame.to_world(Vec3::new(rc, hc + pin_h + clr, ec));
        socks.push(frustum_mesh(s0, s1, pin_r + clr, pin_r * 0.75 + clr, 24));
    }
    let summary = format!(
        "Printed knobs: {} x {:.1} mm radius, {:.1} mm tall (+{:.2} mm clearance)",
        spots.len(),
        to_mm(pin_r),
        to_mm(pin_h),
        s.pin_clearance_mm
    );
    (append_meshes(&pins), append_meshes(&socks), summary)
}

fn build_dowel_holes(
    s: &MoldSettings,
    spots: &[(f32, f32)],
    bounds: BlockBounds,
    parting: &PartingSurface,
) -> (TriMesh, TriMesh, String, Vec<String>) {
    let dd = dowel_dims(s);
    let ch = mm(s.dowel_chamfer_mm);
    let r_press = mm(0.5 * dd.press_d_mm);
    let r_slip = mm(0.5 * dd.slip_d_mm);
    let r_mouth = mm(dd.mouth_r_mm);
    let r_vent = mm(0.5 * DOWEL_VENT_MM);
    let eps = mm(0.2);
    let thin = mm(0.3);

    let mut bores_a = Vec::with_capacity(spots.len());
    let mut bores_b = Vec::with_capacity(spots.len());
    let mut thru_a = 0usize;
    let mut thru_b = 0usize;
    let mut min_floor_a = f32::INFINITY;
    let mut min_floor_b = f32::INFINITY;
    let mut min_edge = f32::INFINITY;

    for &(rc, ec) in spots {
        let hc = parting.height_at(rc, ec);
        let mut s_lo = hc;
        let mut s_hi = hc;
        for k in 0..12 {
            let a = TAU * (k as f32 / 12.0);
            let h = parting.height_at(rc + r_mouth * a.cos(), ec + r_mouth * a.sin());
            s_lo = s_lo.min(h);
            s_hi = s_hi.max(h);
        }

        let base = parting.frame.to_world(Vec3::new(rc, 0.0, ec));
        let seat = hc - mm(dd.press_depth_mm);
        let prof_a = if seat - bounds.u_bot <= thin {
            thru_a += 1;
            bore_profile(r_press, ch, s_lo, s_hi, bounds.u_bot - eps, eps, None)
        } else {
            min_floor_a = min_floor_a.min(seat - bounds.u_bot);
            let tail = s.dowel_vent.then_some((r_vent, bounds.u_bot - eps));
            bore_profile(r_press, ch, s_lo, s_hi, seat, eps, tail)
        };

        let mut top = hc + mm(dd.slip_depth_mm);
        if s.dowel_through || top >= bounds.u_top - thin {
            if !s.dowel_through {
                thru_b += 1;
            }
            top = bounds.u_top + eps;
        } else {
            min_floor_b = min_floor_b.min(bounds.u_top - top);
        }
        let prof_b = bore_profile(r_slip, ch, s_lo, s_hi, top, eps, None);

        bores_a.push(lathe_solid(base, parting.frame.u, &prof_a, DOWEL_SEGS, true));
        bores_b.push(lathe_solid(base, parting.frame.u, &prof_b, DOWEL_SEGS, true));

        let edge = (rc - bounds.r0)
            .min(bounds.r1 - rc)
            .min(ec - bounds.e0)
            .min(bounds.e1 - ec)
            - r_mouth;
        min_edge = min_edge.min(edge);
    }

    let mut warns = Vec::new();
    if thru_a > 0 {
        warns.push(format!("Half A thinner than dowel press depth at {thru_a} pin(s) - hole breaks out back."));
    } else if min_floor_a.is_finite() && to_mm(min_floor_a) < DOWEL_MIN_WALL_MM {
        warns.push(format!("Only {:.1} mm behind Half A dowel holes - raise Wall.", to_mm(min_floor_a)));
    }
    if thru_b > 0 {
        warns.push(format!("Half B thinner than dowel tip at {thru_b} pin(s) - runs through back."));
    } else if min_floor_b.is_finite() && to_mm(min_floor_b) < DOWEL_MIN_WALL_MM {
        warns.push(format!("Only {:.1} mm behind Half B dowel holes - raise Wall.", to_mm(min_floor_b)));
    }
    if min_edge.is_finite() && to_mm(min_edge) < DOWEL_MIN_WALL_MM {
        warns.push(format!("Dowel holes within {:.1} mm of edge - raise Padding.", to_mm(min_edge)));
    }

    let summary = format!(
        "Dowels: {} x {:.2} x {:.2} mm (A press {:.2} mm, B slip {:.2} mm)",
        spots.len(),
        s.dowel_d_mm,
        s.dowel_len_mm,
        dd.press_d_mm,
        dd.slip_d_mm
    );
    (append_meshes(&bores_a), append_meshes(&bores_b), summary, warns)
}

/// Build the 5-step Dowel Fit Test coupon (Row P = press holes, Row S = slip holes, 0.05 mm steps).
pub fn build_dowel_fit_test_coupon(s: &MoldSettings) -> Result<TriMesh, String> {
    let dd = dowel_dims(s);
    let d = s.dowel_d_mm;
    let ch = s.dowel_chamfer_mm;
    let top_gap = 0.2f32;
    let max_step = FIT_TEST_STEPS[FIT_TEST_STEPS.len() - 1];
    let r_max = 0.5 * (d + s.dowel_press_mm.max(s.dowel_slip_mm) + max_step) + ch;
    let pitch = 2.0 * r_max + 4.0;
    let row_h = 2.0 * r_max + 7.0;
    let x0 = 7.0;
    let width = x0 + FIT_TEST_STEPS.len() as f32 * pitch + 1.0;
    let height = 2.0 * row_h + 2.0;
    let thick = dd.press_depth_mm.max(dd.slip_depth_mm) + 2.5;

    let block = box_mesh(
        Vec3::ZERO,
        Vec3::new(mm(width), mm(height), mm(thick)),
    );

    let mut cutters = Vec::new();
    let rows = [
        (s.dowel_press_mm, dd.press_depth_mm, s.dowel_vent, false),
        (s.dowel_slip_mm, dd.slip_depth_mm, false, s.dowel_through),
    ];
    for (ri, &(cur, depth, vent, through)) in rows.iter().enumerate() {
        let hole_y = 1.0 + ri as f32 * row_h + 5.0 + r_max;
        for (ki, &step) in FIT_TEST_STEPS.iter().enumerate() {
            let x = x0 + (ki as f32 + 0.5) * pitch;
            let r = 0.5 * (d + cur + step);
            let end = if through { -top_gap } else { thick - depth };
            let tail = (vent && !through).then_some((mm(0.5 * DOWEL_VENT_MM), mm(-top_gap)));
            let prof = bore_profile(mm(r), mm(ch), mm(thick), mm(thick), mm(end), mm(top_gap), tail);
            cutters.push(lathe_solid(Vec3::new(mm(x), mm(hole_y), 0.0), Vec3::Z, &prof, DOWEL_SEGS, true));
        }
    }

    let all_cutters = append_meshes(&cutters);
    let mut bset = sculpt_volume::BooleanSettings::new(256);
    bset.cell_size = Some(mm(0.25));
    let res = sculpt_volume::boolean_with(&block, &[&all_cutters], sculpt_volume::BooleanOp::Subtract, &bset)?;
    Ok(res.mesh)
}

/// Square stacked frustum (used for pyramid keys and sockets) in `frame`.
pub fn square_stack(frame: MoldFrame, rc: f32, ec: f32, rings: &[(f32, f32)]) -> TriMesh {
    let mut positions = Vec::with_capacity(rings.len() * 4);
    for &(u, half) in rings {
        for &(sr, se) in &[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            positions.push(frame.to_world(Vec3::new(rc + sr * half, u, ec + se * half)));
        }
    }
    let mut indices = Vec::with_capacity((rings.len() - 1) * 24 + 12);
    // Bottom cap (faces -U)
    indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    // Sides
    for i in 0..(rings.len() - 1) {
        let r0 = (i * 4) as u32;
        let r1 = ((i + 1) * 4) as u32;
        for s in 0..4u32 {
            let ns = (s + 1) % 4;
            indices.extend_from_slice(&[r0 + s, r1 + s, r1 + ns, r0 + s, r1 + ns, r0 + ns]);
        }
    }
    // Top cap (faces +U)
    let top = ((rings.len() - 1) * 4) as u32;
    indices.extend_from_slice(&[top, top + 3, top + 2, top, top + 2, top + 1]);
    TriMesh::new(positions, indices)
}

/// Profile `[(radius, t)]` for a chamfered bore drilled along `axis`.
pub fn bore_profile(
    r: f32,
    ch: f32,
    s_lo: f32,
    s_hi: f32,
    end: f32,
    eps: f32,
    tail: Option<(f32, f32)>,
) -> Vec<(f32, f32)> {
    let down = end < s_lo;
    let sg = if down { -1.0 } else { 1.0 };
    let (start, lip) = if down { (s_hi + eps, s_lo) } else { (s_lo - eps, s_hi) };
    let ch = ch.min(0.5 * (end - lip).abs());
    let mut prof = if ch > 1e-6 {
        vec![(r + ch, start), (r + ch, lip), (r, lip + sg * ch)]
    } else {
        vec![(r, start)]
    };
    prof.push((r, end));
    if let Some((tr, te)) = tail {
        prof.push((tr, end));
        prof.push((tr, te));
    }
    // Ensure increasing t order for outward normals.
    if prof.first().unwrap().1 > prof.last().unwrap().1 {
        prof.reverse();
    }
    prof
}

/// Closed solid of revolution around `base + t * axis` (increasing `t` in `profile`).
pub fn lathe_solid(base: Vec3, axis: Vec3, profile: &[(f32, f32)], segs: usize, true_radius: bool) -> TriMesh {
    let segs = segs.clamp(8, 128);
    if profile.len() < 2 {
        return TriMesh::default();
    }
    let axis = axis.normalize_or_zero();
    let ref_v = if axis.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let u = axis.cross(ref_v).normalize_or_zero();
    let v = axis.cross(u).normalize_or_zero();
    let k = if true_radius { 1.0 / (std::f32::consts::PI / segs as f32).cos() } else { 1.0 };

    let mut positions = Vec::with_capacity(profile.len() * segs + 2);
    for &(r, t) in profile {
        let center = base + axis * t;
        let rk = r.max(1e-5) * k;
        for s in 0..segs {
            let a = TAU * (s as f32 / segs as f32);
            positions.push(center + (u * a.cos() + v * a.sin()) * rk);
        }
    }
    let cap0 = positions.len() as u32;
    positions.push(base + axis * profile[0].1);
    let cap1 = positions.len() as u32;
    positions.push(base + axis * profile.last().unwrap().1);

    let mut indices = Vec::with_capacity((profile.len() - 1) * segs * 6 + segs * 6);
    for i in 0..(profile.len() - 1) {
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
    for s in 0..segs {
        let ns = (s + 1) % segs;
        indices.extend_from_slice(&[cap0, ns as u32, s as u32]);
    }
    let last = ((profile.len() - 1) * segs) as u32;
    for s in 0..segs {
        let ns = (s + 1) % segs;
        indices.extend_from_slice(&[cap1, last + s as u32, last + ns as u32]);
    }
    TriMesh::new(positions, indices)
}

/// Axis-aligned closed box mesh from `min` to `max`.
pub fn box_mesh(min: Vec3, max: Vec3) -> TriMesh {
    let p = [
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, min.y, min.z),
        Vec3::new(max.x, max.y, min.z),
        Vec3::new(min.x, max.y, min.z),
        Vec3::new(min.x, min.y, max.z),
        Vec3::new(max.x, min.y, max.z),
        Vec3::new(max.x, max.y, max.z),
        Vec3::new(min.x, max.y, max.z),
    ];
    let idx = vec![
        0, 2, 1, 0, 3, 2, // -Z
        4, 5, 6, 4, 6, 7, // +Z
        0, 1, 5, 0, 5, 4, // -Y
        2, 3, 7, 2, 7, 6, // +Y
        0, 4, 7, 0, 7, 3, // -X
        1, 2, 6, 1, 6, 5, // +X
    ];
    TriMesh::new(p.to_vec(), idx)
}
