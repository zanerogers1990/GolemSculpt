//! Parallel mold builder: extrudes 2-part or N-part sections, applies registration,
//! subtracts cavities and channels in parallel via `sculpt-volume::boolean_with`,
//! handles inserts, cleans crumbs, and computes full build diagnostics.

use glam::Vec3;
use rayon::prelude::*;
use sculpt_geom::TriMesh;
use sculpt_geom::units::{from_millimetres as mm, to_millimetres as to_mm};
use sculpt_volume::{BooleanOp, BooleanSettings, TriangleBvh, boolean_with};
use serde::{Deserialize, Serialize};

use crate::audit::{CostEstimate, PrinterFit, check_printer_fit, compute_cost};
use crate::channels::{Channel, append_meshes, array_feed_channels, auto_single_channels};
use crate::frame::{BlockBounds, MoldFrame, block_bounds, compute_pads};
use crate::inserts::InsertHalf;
use crate::multisection::{
    SectionBlock, build_radial_sections, build_side_pull_sections, extrude_half_from_surface,
};
use crate::parting::{PartingSurface, fit_parting};
use crate::raycast::{MeshStats, drop_crumbs, mesh_stats, taubin_smooth_masked};
use crate::registration::build_registration;
use crate::settings::{MoldSettings, PullMode, SectionMode};

/// All geometry inputs needed to generate a mold (plain data, no app types).
pub struct MoldInput {
    pub base_name: String,
    pub lure_meshes: Vec<TriMesh>,
    pub user_channels: Vec<Channel>,
    pub extra_cuts: Vec<TriMesh>,
    pub extra_adds: Vec<TriMesh>,
    pub inserts: Vec<(TriMesh, InsertHalf)>,
    pub pin_overrides: Vec<Vec3>,
    pub parting_override: Option<PartingSurface>,
    pub view_right_up: Option<(Vec3, Vec3)>,
    pub preview_mode: bool,
}

/// One finished mold half or section.
#[derive(Clone, Debug)]
pub struct BuiltSection {
    pub name: String,
    pub mesh: TriMesh,
    pub pull_dir: Vec3,
    pub stats: MeshStats,
}

/// Structured diagnostics for a mold build (returned to UI and MCP).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildReport {
    pub ok: bool,
    pub seconds: f32,
    pub section_mode: String,
    pub parting_label: String,
    pub mold_size_mm: [f32; 3],
    pub cavity_pct: f32,
    pub sections: Vec<SectionReport>,
    pub pins_summary: String,
    pub pins_moved: usize,
    pub feed_summary: String,
    pub crumbs_removed: usize,
    pub printer_fit: PrinterFit,
    pub cost: CostEstimate,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SectionReport {
    pub name: String,
    pub triangles: usize,
    pub bad_edges: usize,
    pub shells: usize,
    pub volume_ml: f32,
}

/// Resolve the parting surface and block bounds for `lure_meshes` without running booleans.
pub fn resolve_layout(
    s: &MoldSettings,
    lure_meshes: &[TriMesh],
    parting_override: Option<&PartingSurface>,
    view_right_up: Option<(Vec3, Vec3)>,
) -> Result<(PartingSurface, BlockBounds, (f32, f32), (f32, f32), String), String> {
    let combined = append_meshes(lure_meshes);
    if combined.positions.is_empty() {
        return Err("No model geometry to build a mold around.".into());
    }

    let (mut parting, label) = if let Some(surf) = parting_override.filter(|_| s.use_surface) {
        (surf.clone(), format!("fitted surface ({}x{})", surf.nr(), surf.ne()))
    } else if s.use_surface {
        let rep = fit_parting(&combined, s, view_right_up, lure_meshes.len(), true, true)?;
        let lbl = if rep.surface.is_flat {
            format!("flat plane ({})", rep.axis_label)
        } else {
            format!("auto surface ({})", rep.axis_label)
        };
        (rep.surface, lbl)
    } else {
        let mut wmin = Vec3::splat(f32::INFINITY);
        let mut wmax = Vec3::splat(f32::NEG_INFINITY);
        for &p in &combined.positions {
            wmin = wmin.min(p);
            wmax = wmax.max(p);
        }
        let frame = match s.pull_mode {
            PullMode::View => view_right_up
                .map(|(vr, vu)| MoldFrame::from_view(vr, vu, s.snap_axis))
                .unwrap_or_else(|| MoldFrame::for_axis(wmax - wmin, s.axis.index())),
            PullMode::Fixed | PullMode::Auto => MoldFrame::for_axis(wmax - wmin, s.axis.index()),
        };
        let mut fmin = Vec3::splat(f32::INFINITY);
        let mut fmax = Vec3::splat(f32::NEG_INFINITY);
        for &p in &combined.positions {
            let f = frame.to_frame(p);
            fmin = fmin.min(f);
            fmax = fmax.max(f);
        }
        let (pad, wall) = compute_pads(s, fmin, fmax, lure_meshes.len());
        let bnd = block_bounds(s, fmin, fmax, pad, wall);
        let flat = PartingSurface::flat(frame, bnd, fmin.y, fmax.y, s.split_offset_mm, s.res_r, s.res_e);
        (flat, "flat split".into())
    };

    let mut fmin = Vec3::splat(f32::INFINITY);
    let mut fmax = Vec3::splat(f32::NEG_INFINITY);
    for &p in &combined.positions {
        let f = parting.frame.to_frame(p);
        fmin = fmin.min(f);
        fmax = fmax.max(f);
    }
    let (pad, wall) = compute_pads(s, fmin, fmax, lure_meshes.len());
    let bounds = block_bounds(s, fmin, fmax, pad, wall);
    parting = parting.resampled(bounds.r0, bounds.r1, bounds.e0, bounds.e1);
    parting.clamp_to_block(bounds.u_bot, bounds.u_top, wall.0, wall.1);

    Ok((parting, bounds, pad, wall, label))
}

/// Build the complete mold (all halves/sections) in parallel.
pub fn build_mold(
    s: &MoldSettings,
    input: &MoldInput,
) -> Result<(Vec<BuiltSection>, PartingSurface, BlockBounds, BuildReport), String> {
    let t0 = std::time::Instant::now();
    if input.lure_meshes.is_empty() {
        return Err("Select a model before generating a mold.".into());
    }

    let combined_lure = append_meshes(&input.lure_meshes);
    let lure_stats = mesh_stats(&combined_lure);
    let (parting, bounds, pad, _wall, parting_label) = resolve_layout(
        s,
        &input.lure_meshes,
        input.parting_override.as_ref(),
        input.view_right_up,
    )?;

    let mold_size_mm = [to_mm(bounds.length()), to_mm(bounds.width()), to_mm(bounds.height())];
    let printer_fit = check_printer_fit(&s.printer, mold_size_mm);
    if s.fit_check && s.fit_stop && !input.preview_mode && !printer_fit.fits {
        return Err(format!(
            "Mold ({:.1} x {:.1} x {:.1} mm) exceeds printer {} build volume. Disable fit_stop or reduce size.",
            mold_size_mm[0], mold_size_mm[1], mold_size_mm[2], s.printer.name
        ));
    }

    let mut warnings = Vec::new();
    let mirror_center = parting.frame.to_world(bounds.center());

    // Build automatic + user channels.
    let (auto_channels, feed_summary, mut feed_warns) = if s.array_on && s.feed && input.lure_meshes.len() >= 2 {
        array_feed_channels(s, &input.lure_meshes, &parting, bounds)
    } else {
        let (chs, ws) = auto_single_channels(s, &combined_lure.positions, &parting, bounds);
        (chs, String::new(), ws)
    };
    warnings.append(&mut feed_warns);

    let mut channel_meshes: Vec<TriMesh> = auto_channels
        .iter()
        .chain(input.user_channels.iter())
        .map(|ch| ch.to_mesh(s, &parting, mirror_center))
        .filter(|m| !m.is_empty())
        .collect();
    channel_meshes.extend(input.extra_cuts.iter().cloned());

    let all_channels_mesh = append_meshes(&channel_meshes);
    let avoid_bvh = (!all_channels_mesh.is_empty()).then(|| TriangleBvh::new(&all_channels_mesh));

    // Boolean cell size: coarser in preview mode for interactive speed, crisp in final build.
    let cell_mm = if input.preview_mode {
        s.preview_cell_size_mm.clamp(0.25, 2.0)
    } else {
        s.cell_size_mm.clamp(0.08, 1.5)
    };
    let mut bset = BooleanSettings::new(384);
    bset.cell_size = Some(mm(cell_mm));

    // Build section blanks depending on SectionMode.
    let (mut blocks, pins_summary, pins_moved) = match s.section_mode {
        SectionMode::TwoPart => {
            let half_a = extrude_half_from_surface(&parting, bounds.u_bot, false);
            let half_b = extrude_half_from_surface(&parting, bounds.u_top, true);
            let (mut add_a, mut sub_a, mut sub_b, mut p_sum, mut p_mov) =
                (None, None, None, String::new(), 0usize);
            if s.pins {
                let reg = build_registration(
                    s,
                    pad,
                    bounds,
                    &parting,
                    avoid_bvh.as_ref(),
                    &input.pin_overrides,
                );
                warnings.extend(reg.warnings);
                p_sum = reg.summary;
                p_mov = reg.pins_moved;
                if reg.half_a_is_subtract {
                    sub_a = Some(reg.half_a_mesh);
                } else {
                    add_a = Some(reg.half_a_mesh);
                }
                sub_b = Some(reg.half_b_mesh);
            }
            let blocks = vec![
                SectionBlock {
                    suffix: "mold_A".into(),
                    mesh: half_a,
                    pull_dir: -parting.frame.u,
                    add_keys: add_a,
                    sub_keys: sub_a,
                },
                SectionBlock {
                    suffix: "mold_B".into(),
                    mesh: half_b,
                    pull_dir: parting.frame.u,
                    add_keys: None,
                    sub_keys: sub_b,
                },
            ];
            (blocks, p_sum, p_mov)
        }
        SectionMode::RadialNPart => {
            let blocks = build_radial_sections(s, parting.frame, bounds);
            let p_sum = if s.pins {
                format!("Radial mating keys on {} sections", blocks.len())
            } else {
                String::new()
            };
            (blocks, p_sum, 0)
        }
        SectionMode::SidePullCore => {
            let blocks = build_side_pull_sections(s, &parting, bounds);
            (blocks, "Side-pull multi-section".into(), 0)
        }
    };

    // Merge user ADD meshes into the blank blocks (in 2-part mode they're split by the boolean naturally).
    let extra_adds_mesh = append_meshes(&input.extra_adds);

    // Prepare the shared cavity + channels cutter mesh once.
    let shared_cutter = if all_channels_mesh.is_empty() {
        combined_lure.clone()
    } else {
        append_meshes(&[combined_lure.clone(), all_channels_mesh.clone()])
    };

    // Classify inserts into Half A (index 0) vs Half B (index 1).
    let mut inserts_by_sec: Vec<Vec<&TriMesh>> = vec![Vec::new(); blocks.len()];
    if blocks.len() >= 2 {
        for (ins_mesh, want_half) in &input.inserts {
            if ins_mesh.is_empty() {
                continue;
            }
            let is_a = match want_half {
                InsertHalf::A => true,
                InsertHalf::B => false,
                InsertHalf::Auto => {
                    let mean_du: f32 = ins_mesh
                        .positions
                        .iter()
                        .map(|&p| {
                            let f = parting.frame.to_frame(p);
                            f.y - parting.height_at(f.x, f.z)
                        })
                        .sum::<f32>()
                        / ins_mesh.positions.len().max(1) as f32;
                    mean_du < 0.0
                }
            };
            inserts_by_sec[if is_a { 0 } else { 1 }].push(ins_mesh);
        }
    }

    // Measure pre-cavity volumes for cavity % audit.
    let pre_volumes: Vec<f64> = blocks.iter().map(|b| mesh_stats(&b.mesh).volume).collect();
    let base_name = if !s.mold_name.trim().is_empty() {
        s.mold_name.trim().to_string()
    } else if !input.base_name.trim().is_empty() {
        input.base_name.trim().to_string()
    } else {
        "Mold".into()
    };

    // Process every section in parallel!
    let results: Result<Vec<(BuiltSection, usize)>, String> = blocks
        .par_drain(..)
        .enumerate()
        .map(|(sec_idx, blk)| {
            let mut cur = blk.mesh;

            // 1. Union registration keys / user ADD parts onto the blank block.
            let mut to_add = Vec::new();
            if let Some(k) = blk.add_keys.as_ref().filter(|m| !m.is_empty()) {
                to_add.push(k.clone());
            }
            if !extra_adds_mesh.is_empty() {
                to_add.push(extra_adds_mesh.clone());
            }
            if !to_add.is_empty() {
                let add_all = append_meshes(&to_add);
                cur = boolean_with(&cur, &[&add_all], BooleanOp::Union, &bset)?.mesh;
            }

            // 2. Subtract cavity + channels + registration sockets/dowels in ONE pass!
            let mut to_sub = vec![shared_cutter.clone()];
            if let Some(sk) = blk.sub_keys.as_ref().filter(|m| !m.is_empty()) {
                to_sub.push(sk.clone());
            }
            let sub_all = append_meshes(&to_sub);
            cur = boolean_with(&cur, &[&sub_all], BooleanOp::Subtract, &bset)?.mesh;

            // 3. Apply inserts (union home inserts, subtract other sections' inserts).
            if !input.inserts.is_empty() {
                let mine: Vec<TriMesh> = inserts_by_sec[sec_idx].iter().map(|m| (*m).clone()).collect();
                if !mine.is_empty() {
                    let m_all = append_meshes(&mine);
                    cur = boolean_with(&cur, &[&m_all], BooleanOp::Union, &bset)?.mesh;
                }
                let others: Vec<TriMesh> = inserts_by_sec
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| i != sec_idx)
                    .flat_map(|(_, v)| v.iter().map(|m| (*m).clone()))
                    .collect();
                if !others.is_empty() {
                    let o_all = append_meshes(&others);
                    cur = boolean_with(&cur, &[&o_all], BooleanOp::Subtract, &bset)?.mesh;
                }
            }

            // 4. Drop loose crumbs.
            let (mut cur, crumbs) = if s.clean_crumbs_frac > 0.0 && !input.preview_mode {
                drop_crumbs(&cur, s.clean_crumbs_frac)
            } else {
                (cur, 0)
            };

            // 5. Optional seam-preserving Taubin cavity polish.
            if s.polish && !input.preview_mode && s.polish_passes > 0 {
                let lure_bvh = TriangleBvh::new(&combined_lure);
                let tol = mm(0.35);
                let seam_hold = mm(s.polish_seam_mm);
                let mask: Vec<bool> = cur
                    .positions
                    .par_iter()
                    .map(|&p| {
                        if lure_bvh.distance(p) > tol {
                            return false;
                        }
                        let f = parting.frame.to_frame(p);
                        (f.y - parting.height_at(f.x, f.z)).abs() >= seam_hold
                    })
                    .collect();
                taubin_smooth_masked(&mut cur, &mask, s.polish_passes, s.polish_strength, mm(s.polish_clamp_mm));
            }

            let stats = mesh_stats(&cur);
            Ok((
                BuiltSection {
                    name: format!("{base_name}_{}", blk.suffix),
                    mesh: cur,
                    pull_dir: blk.pull_dir,
                    stats,
                },
                crumbs,
            ))
        })
        .collect();

    let built_pairs = results?;
    let mut sections = Vec::with_capacity(built_pairs.len());
    let mut crumbs_removed = 0usize;
    for (sec, cr) in built_pairs {
        crumbs_removed += cr;
        sections.push(sec);
    }

    // Compute cavity volume % and cost estimate.
    let pre_vol_sum: f64 = pre_volumes.iter().sum();
    let post_vol_sum: f64 = sections.iter().map(|s| s.stats.volume).sum();
    let removed_vol = (pre_vol_sum - post_vol_sum).max(0.0);
    let cavity_pct = if lure_stats.volume > 1e-9 {
        (100.0 * removed_vol / lure_stats.volume) as f32
    } else {
        0.0
    };

    let channel_vol = mesh_stats(&all_channels_mesh).volume;
    let cost = compute_cost(
        &s.cost,
        post_vol_sum,
        lure_stats.volume,
        channel_vol,
        input.lure_meshes.len(),
    );

    let mut all_ok = printer_fit.fits || !s.fit_check;
    let mut sec_reports = Vec::with_capacity(sections.len());
    for sec in &sections {
        if sec.stats.bad_edges > 0 || sec.stats.shells != 1 {
            all_ok = false;
        }
        sec_reports.push(SectionReport {
            name: sec.name.clone(),
            triangles: sec.stats.triangles,
            bad_edges: sec.stats.bad_edges,
            shells: sec.stats.shells,
            volume_ml: sec.stats.volume as f32, // 1 scene unit = 1 cm => 1 unit^3 = 1 cm^3 = 1 mL!
        });
    }

    let report = BuildReport {
        ok: all_ok,
        seconds: t0.elapsed().as_secs_f32(),
        section_mode: s.section_mode.label().into(),
        parting_label,
        mold_size_mm,
        cavity_pct,
        sections: sec_reports,
        pins_summary,
        pins_moved,
        feed_summary,
        crumbs_removed,
        printer_fit,
        cost,
        warnings,
    };

    Ok((sections, parting, bounds, report))
}
