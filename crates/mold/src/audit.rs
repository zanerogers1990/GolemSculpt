//! Mold audit: printer build-volume fit check, resin & casting cost estimate,
//! channel exit/wall audit, and built-in geometry self-tests.

use glam::Vec3;
use sculpt_geom::TriMesh;
use sculpt_geom::units::{from_millimetres as mm, to_millimetres as to_mm};
use sculpt_volume::TriangleBvh;
use serde::{Deserialize, Serialize};

use crate::builder::{BuiltSection, MoldInput, build_mold};
use crate::channels::{Channel, ChannelKind};
use crate::frame::{BlockBounds, MoldFrame};
use crate::multisection::extrude_half_from_surface;
use crate::parting::PartingSurface;
use crate::raycast::{RayBvh, mesh_stats};
use crate::registration::build_registration;
use crate::settings::{CostConfig, MoldSettings, PinStyle, PrinterProfile, SectionMode, VentStyle};

const ML_PER_GAL: f32 = 3785.41;

/// Printer build-volume fit check result.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PrinterFit {
    pub fits: bool,
    pub printer_name: String,
    pub usable_mm: [f32; 3],
    pub mold_mm: [f32; 3],
    pub rotated_xy: bool,
    pub summary: String,
}

/// Check whether a mold of size `[length, width, height]` mm fits on `printer`.
/// Each half is printed flat, so its Z height is roughly half the total closed mold height.
pub fn check_printer_fit(printer: &PrinterProfile, mold_mm: [f32; 3]) -> PrinterFit {
    let ux = (printer.bed_x_mm - 2.0 * printer.edge_margin_mm).max(1.0);
    let uy = (printer.bed_y_mm - 2.0 * printer.edge_margin_mm).max(1.0);
    let uz = (printer.bed_z_mm - printer.support_clear_mm).max(1.0);
    let half_h = 0.5 * mold_mm[2];

    let fit_normal = mold_mm[0] <= ux && mold_mm[1] <= uy && half_h <= uz;
    let fit_rot = mold_mm[1] <= ux && mold_mm[0] <= uy && half_h <= uz;
    let fits = fit_normal || fit_rot;
    let rotated_xy = !fit_normal && fit_rot;

    let summary = if fits {
        format!(
            "Fits {} ({:.0}x{:.0} mm half on {:.0}x{:.0} mm bed{})",
            printer.name,
            mold_mm[0],
            mold_mm[1],
            ux,
            uy,
            if rotated_xy { ", rotated 90°" } else { "" }
        )
    } else {
        format!(
            "TOO BIG for {} ({:.0}x{:.0}x{:.0} mm half vs usable {:.0}x{:.0}x{:.0} mm)",
            printer.name, mold_mm[0], mold_mm[1], half_h, ux, uy, uz
        )
    };

    PrinterFit {
        fits,
        printer_name: printer.name.clone(),
        usable_mm: [ux, uy, uz],
        mold_mm,
        rotated_xy,
        summary,
    }
}

/// Material and cost estimate for a built mold.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CostEstimate {
    pub resin_ml: f32,
    pub resin_g_with_waste: f32,
    pub resin_cost_usd: f32,
    pub cast_baits_ml: f32,
    pub cast_runner_ml: f32,
    pub cast_shot_ml: f32,
    pub cost_per_shot_usd: f32,
    pub cost_per_part_usd: f32,
    pub shots_per_gallon: usize,
    pub summary: String,
}

/// Note: 1 scene unit = 10 mm = 1 cm, so 1 scene unit^3 = 1 cm^3 = 1 mL!
pub fn compute_cost(
    cfg: &CostConfig,
    mold_vol_ml: f64,
    cavity_vol_ml: f64,
    runner_vol_ml: f64,
    cavities: usize,
) -> CostEstimate {
    let resin_ml = mold_vol_ml as f32;
    let resin_g = resin_ml * cfg.resin_density_g_ml * (1.0 + cfg.resin_waste_frac);
    let resin_cost_usd = (resin_g / 1000.0) / cfg.resin_pack_kg.max(0.01) * cfg.resin_price_usd;

    let baits_ml = cavity_vol_ml as f32;
    let runner_ml = runner_vol_ml as f32;
    let shot_ml = baits_ml + runner_ml;
    let per_ml = cfg.cast_price_usd_per_gal / ML_PER_GAL;
    let cost_per_shot_usd = shot_ml * per_ml;
    let cost_per_part_usd = if cavities > 0 {
        (baits_ml / cavities as f32) * per_ml
    } else {
        0.0
    };
    let shots_per_gallon = if shot_ml > 0.01 {
        (ML_PER_GAL / shot_ml) as usize
    } else {
        0
    };

    let summary = format!(
        "Resin: {:.0} mL ({:.0} g, ${:.2}) | {}: {:.1} mL/shot (${:.2}/shot, ~{} shots/gal)",
        resin_ml, resin_g, resin_cost_usd, cfg.cast_material_name, shot_ml, cost_per_shot_usd, shots_per_gallon
    );

    CostEstimate {
        resin_ml,
        resin_g_with_waste: resin_g,
        resin_cost_usd,
        cast_baits_ml: baits_ml,
        cast_runner_ml: runner_ml,
        cast_shot_ml: shot_ml,
        cost_per_shot_usd,
        cost_per_part_usd,
        shots_per_gallon,
        summary,
    }
}

/// Channel audit report after a mold build.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChannelAudit {
    pub exits_open: usize,
    pub exits_total: usize,
    pub blocked_exits: Vec<String>,
    pub min_wall_mm: Option<f32>,
    pub thin_walls: Vec<String>,
    pub warnings: Vec<String>,
}

/// Probe built mold sections to verify that channel exits reaching the block boundary are open
/// and check minimum wall thickness between channels and cavities.
pub fn audit_channels(
    channels: &[Channel],
    sections: &[BuiltSection],
    lure_mesh: &TriMesh,
    frame: MoldFrame,
    bounds: BlockBounds,
    min_wall_mm: f32,
) -> ChannelAudit {
    let mut out = ChannelAudit::default();
    if channels.is_empty() || sections.is_empty() {
        return out;
    }

    let sec_bvhs: Vec<RayBvh> = sections.iter().map(|s| RayBvh::from_mesh(&s.mesh)).collect();
    let lure_bvh = TriangleBvh::new(lure_mesh);
    let tol = mm(0.8);

    for ch in channels {
        let r_ch = mm(0.5 * ch.d_start_mm.max(ch.d_end_mm));
        for pts in &ch.polylines {
            if pts.len() < 2 {
                continue;
            }
            for &end in &[pts[0], *pts.last().unwrap()] {
                let f = frame.to_frame(end);
                let dists = [
                    (f.x - bounds.r0, -frame.r, bounds.r0, 0),
                    (bounds.r1 - f.x, frame.r, bounds.r1, 0),
                    (f.z - bounds.e0, -frame.e, bounds.e0, 2),
                    (bounds.e1 - f.z, frame.e, bounds.e1, 2),
                ];
                let nearest = dists
                    .iter()
                    .min_by(|a, b| a.0.abs().partial_cmp(&b.0.abs()).unwrap_or(std::cmp::Ordering::Equal))
                    .unwrap();
                if nearest.0.abs() <= tol {
                    out.exits_total += 1;
                    let start = end + nearest.1 * mm(2.0);
                    let min_hit = sec_bvhs
                        .iter()
                        .filter_map(|b| b.raycast(start, -nearest.1, mm(10.0)).map(|h| h.t))
                        .fold(f32::INFINITY, f32::min);
                    if min_hit > mm(3.5) {
                        out.exits_open += 1;
                    } else {
                        out.blocked_exits.push(ch.name.clone());
                    }
                }
            }

            // Wall check on interior points (skip first/last point which intentionally enter the cavity/edge).
            if pts.len() > 2 && !lure_bvh.is_empty() {
                for &p in &pts[1..pts.len() - 1] {
                    if lure_bvh.contains(p) {
                        continue;
                    }
                    let wall_mm = to_mm((lure_bvh.distance(p) - r_ch).max(0.0));
                    if wall_mm > 0.05 {
                        out.min_wall_mm = Some(out.min_wall_mm.map_or(wall_mm, |m| m.min(wall_mm)));
                        if wall_mm < min_wall_mm {
                            out.thin_walls.push(format!("{} ({:.2} mm)", ch.name, wall_mm));
                        }
                    }
                }
            }
        }
        if ch.kind == ChannelKind::Vent && out.exits_total == 0 {
            out.warnings.push(format!("Vent '{}' has no exit at the block boundary.", ch.name));
        }
    }

    if !out.blocked_exits.is_empty() {
        out.warnings.push(format!("Blocked channel exits: {}", out.blocked_exits.join(", ")));
    }
    if !out.thin_walls.is_empty() {
        out.warnings.push(format!("Thin channel-to-cavity walls (<{min_wall_mm:.1} mm): {}", out.thin_walls[0]));
    }
    out
}

/// Fast built-in geometry invariant checks (never touches the user's scene).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SelftestReport {
    pub ok: bool,
    pub checks: Vec<(String, bool)>,
    pub failures: Vec<String>,
    pub seconds: f32,
}

pub fn run_selftest() -> SelftestReport {
    let t0 = std::time::Instant::now();
    let mut checks = Vec::new();
    let mut failures = Vec::new();
    let mut check = |name: &str, cond: bool| {
        checks.push((name.to_string(), cond));
        if !cond {
            failures.push(name.to_string());
        }
    };

    // 1. Extruded wavy parting halves have exact flat backs and are watertight.
    let frame = MoldFrame::from_ru(Vec3::new(0.8, 0.6, 0.0), Vec3::Z);
    let bnd = BlockBounds { r0: -2.0, r1: 2.0, e0: -1.5, e1: 1.5, u_bot: -1.0, u_top: 1.0 };
    let mut surf = PartingSurface::flat(frame, bnd, -0.5, 0.5, 0.0, 16, 12);
    let ne = surf.ne();
    for i in 0..surf.nr() {
        for j in 0..ne {
            let r = surf.rs[i];
            let e = surf.es[j];
            surf.heights[i * ne + j] = 0.2 * (r * 2.0).sin() * (e * 2.0).cos();
        }
    }
    let ha = extrude_half_from_surface(&surf, bnd.u_bot, false);
    let hb = extrude_half_from_surface(&surf, bnd.u_top, true);
    let sa = mesh_stats(&ha);
    let sb = mesh_stats(&hb);
    check("extruded wavy halves are watertight (0 bad edges, 1 shell)", sa.bad_edges == 0 && sb.bad_edges == 0 && sa.shells == 1 && sb.shells == 1);

    let flat_a = ha
        .positions
        .iter()
        .map(|&p| frame.to_frame(p).y)
        .filter(|&u| (u - bnd.u_bot).abs() < 0.25)
        .all(|u| (u - bnd.u_bot).abs() < 1e-4);
    let flat_b = hb
        .positions
        .iter()
        .map(|&p| frame.to_frame(p).y)
        .filter(|&u| (u - bnd.u_top).abs() < 0.25)
        .all(|u| (u - bnd.u_top).abs() < 1e-4);
    check("extruded halves have exact flat backs", flat_a && flat_b);

    // 2. Pyramid keys & Steel dowel bores are watertight with 4 shells each.
    let mut s = MoldSettings::default();
    s.pin_style = PinStyle::Pyramid;
    let reg_p = build_registration(&s, (1.5, 1.5), bnd, &surf, None, &[]);
    let sp_a = mesh_stats(&reg_p.half_a_mesh);
    let sp_b = mesh_stats(&reg_p.half_b_mesh);
    check("pyramid keys & sockets: 4 watertight shells each", sp_a.bad_edges == 0 && sp_b.bad_edges == 0 && sp_a.shells == 4 && sp_b.shells == 4);

    s.pin_style = PinStyle::Dowel;
    let reg_d = build_registration(&s, (1.5, 1.5), bnd, &surf, None, &[]);
    let sd_a = mesh_stats(&reg_d.half_a_mesh);
    let sd_b = mesh_stats(&reg_d.half_b_mesh);
    check("steel dowel bores: 4 watertight shells each", sd_a.bad_edges == 0 && sd_b.bad_edges == 0 && sd_a.shells == 4 && sd_b.shells == 4);

    // 3. Flat slot vent mesh is watertight.
    s.vent_style = VentStyle::Slot;
    let ch = Channel::simple(
        "TestSlot".into(),
        ChannelKind::Vent,
        vec![frame.to_world(Vec3::new(0.0, 0.0, 0.0)), frame.to_world(Vec3::new(2.0, 0.0, 0.0))],
        1.0,
        1.0,
    );
    let slot_m = ch.to_mesh(&s, &surf, Vec3::ZERO);
    let ss = mesh_stats(&slot_m);
    check("flat plastisol slot vent is watertight", ss.bad_edges == 0 && ss.shells == 1 && ss.volume > 0.0);

    // 4. End-to-end 2-part mold build on a small box lure succeeds and cuts cavity.
    let mut s2 = MoldSettings::default();
    s2.cell_size_mm = 1.0;
    s2.padding_mm = 8.0;
    s2.wall_mm = 8.0;
    s2.pins = true;
    s2.pin_style = PinStyle::Pyramid;
    s2.fit_check = false;
    let lure = crate::registration::box_mesh(Vec3::new(-1.5, -0.4, -0.5), Vec3::new(1.5, 0.4, 0.5));
    let inp = MoldInput {
        base_name: "SelfTest".into(),
        lure_meshes: vec![lure.clone()],
        user_channels: Vec::new(),
        extra_cuts: Vec::new(),
        extra_adds: Vec::new(),
        inserts: Vec::new(),
        pin_overrides: Vec::new(),
        parting_override: None,
        view_right_up: None,
        preview_mode: false,
    };
    let build_ok = match build_mold(&s2, &inp) {
        Ok((secs, _, _, rep)) => {
            secs.len() == 2 && rep.cavity_pct > 80.0 && secs.iter().all(|x| x.stats.bad_edges == 0 && x.stats.shells == 1)
        }
        Err(_) => false,
    };
    check("end-to-end 2-part mold build produces 2 watertight halves with cavity", build_ok);

    // 5. Radial 3-part multi-section mold build produces 3 watertight sections.
    s2.section_mode = SectionMode::RadialNPart;
    s2.radial_sections = 3;
    let radial_ok = match build_mold(&s2, &inp) {
        Ok((secs, _, _, _)) => {
            secs.len() == 3 && secs.iter().all(|x| x.stats.bad_edges == 0 && x.stats.shells == 1)
        }
        Err(_) => false,
    };
    check("radial 3-part multi-section mold produces 3 watertight sections", radial_ok);

    SelftestReport {
        ok: failures.is_empty(),
        checks,
        failures,
        seconds: t0.elapsed().as_secs_f32(),
    }
}
