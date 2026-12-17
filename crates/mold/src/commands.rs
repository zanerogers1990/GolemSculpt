//! Complete MCP command surface for Mold Maker (`mold.*`).
//!
//! Exposed automatically through the `sculpt` MCP server's `list_commands` and `run`
//! via `Tool::commands` and `Tool::command`. Long-running operations execute synchronously
//! when invoked by an agent so the next MCP call immediately sees the updated scene.

use std::path::Path;

use glam::Vec3;
use sculpt_toolkit::commands::{CommandInfo, Setting};
use sculpt_toolkit::{Args, Ctx, Saved};

use crate::audit::run_selftest;
use crate::builder::{build_mold, resolve_layout};
use crate::channels::{Channel, ChannelKind, append_meshes, place_click_channel};
use crate::inserts::{InsertHalf, PartRole};
use crate::parting::fit_parting;
use crate::registration::build_dowel_fit_test_coupon;
use crate::routing::{RouteGoal, RouteGrid};
use crate::settings::{
    Axis, BlockSide, FeedInlet, MoldHalf, MoldPreset, PinStyle, PullMode, SectionMode, SprueEnd, VentStyle,
};
use crate::spec::MoldSpec;
use crate::tool::{MoldTool, TaggedPart};

const SETTINGS_ARGS: &[Setting] = &[
    Setting::text("mold_name", "Base name for generated mold sections (e.g. 'Craw4in')."),
    Setting::choice("pull_mode", &["auto", "view", "fixed"], "How the pull direction is chosen."),
    Setting::choice("axis", &["X", "Y", "Z"], "Pull axis when pull_mode is 'fixed'."),
    Setting::flag("use_surface", "Use fitted parting surface (true) or flat plane (false)."),
    Setting::flag("adaptive_curve", "Fit a detail-adaptive wavy parting surface that hugs the model's silhouette and fine features (default true)."),
    Setting::number("detail_strength", "How tightly the adaptive parting surface follows fine silhouette details (0..1, default 0.75)."),
    Setting::number("split_offset_mm", "Flat split offset from model centre, in mm."),
    Setting::number("res_r", "Parting surface grid resolution along length (4..200)."),
    Setting::number("res_e", "Parting surface grid resolution across width (4..200)."),
    Setting::number("smooth_passes", "Smoothing passes over the fitted parting surface."),
    Setting::flag("use_size", "Use explicit outer mold dimensions (size_l_mm / size_w_mm / size_h_mm)."),
    Setting::number("size_l_mm", "Explicit outer mold length in mm."),
    Setting::number("size_w_mm", "Explicit outer mold width in mm."),
    Setting::number("size_h_mm", "Explicit total closed mold height in mm."),
    Setting::number("padding_mm", "Side padding around the model in mm."),
    Setting::number("wall_mm", "Floor / roof thickness behind the model in mm."),
    Setting::number("wall_a_mm", "Override thickness behind Half A in mm (0 = use wall_mm)."),
    Setting::number("wall_b_mm", "Override thickness behind Half B in mm (0 = use wall_mm)."),
    Setting::number("trim_start_mm", "Trim off the -R end of the block in mm."),
    Setting::number("trim_end_mm", "Trim off the +R end of the block in mm."),
    Setting::number("cell_size_mm", "Final boolean lattice cell size in mm (0.10-0.30 crisp, 0.5+ fast)."),
    Setting::number("preview_cell_size_mm", "Live preview cell size in mm."),
    Setting::flag("polish", "Apply seam-preserving Taubin cavity polish after cutting."),
    Setting::flag("pins", "Enable registration keys / knobs / steel dowels."),
    Setting::choice("pin_style", &["pyramid", "printed", "dowel"], "Registration style."),
    Setting::number("key_base_mm", "Pyramid key base width in mm."),
    Setting::number("key_top_mm", "Pyramid key flat top width in mm."),
    Setting::number("key_h_mm", "Pyramid key height in mm."),
    Setting::number("key_clr_mm", "Pyramid socket fit clearance per side in mm."),
    Setting::number("dowel_d_mm", "Steel dowel pin diameter in mm (6.35 = 1/4 in)."),
    Setting::number("dowel_len_mm", "Steel dowel pin length in mm (19.05 = 3/4 in)."),
    Setting::number("dowel_press_mm", "Half A press-fit hole diameter offset in mm."),
    Setting::number("dowel_slip_mm", "Half B slip-fit hole diameter offset in mm."),
    Setting::flag("sprue", "Enable automatic pour sprue."),
    Setting::choice("sprue_end", &["max", "min"], "Which end along length receives the automatic sprue / feed."),
    Setting::number("sprue_d_mm", "Sprue throat diameter in mm."),
    Setting::number("sprue_funnel_r_mm", "Sprue outer funnel radius in mm."),
    Setting::flag("vent_far", "Enable automatic vent at far end."),
    Setting::flag("vent_sides", "Enable automatic side vents."),
    Setting::number("vent_d_mm", "Vent diameter in mm."),
    Setting::choice("vent_style", &["round", "slot", "square"], "Vent cross-section style."),
    Setting::choice("vent_half", &["A", "B"], "Which half receives one-sided slot/square vents."),
    Setting::number("slot_width_mm", "Plastisol flat-slot vent width in mm."),
    Setting::number("land_depth_mm", "Plastisol flat-slot shallow land depth in mm."),
    Setting::number("land_len_mm", "Plastisol flat-slot land length in mm."),
    Setting::number("relief_depth_mm", "Plastisol flat-slot relief depth in mm."),
    Setting::flag("feed", "Enable multi-cavity array feed system (nozzle, flow channel, gates)."),
    Setting::number("nozzle_mm", "Injector nozzle diameter in mm (19.05 = 3/4 in)."),
    Setting::number("flow_d_mm", "Flow channel diameter in mm (0 = auto)."),
    Setting::number("gate_d_mm", "Gate diameter into each cavity in mm."),
    Setting::number("gate_len_mm", "Gate length between cavity tips and flow channel in mm."),
    Setting::choice("feed_inlet", &["end", "side_pos", "side_neg"], "Where the injector nozzle enters."),
    Setting::number("explode_mm", "Open gap between built mold sections in mm."),
    Setting::flag("live_preview", "Toggle live preview shell overlay."),
    Setting::flag("fit_check", "Check mold size against printer build volume."),
    Setting::flag("fit_stop", "Abort generate if mold exceeds printer build volume."),
];

pub static COMMANDS: &[CommandInfo] = &[
    CommandInfo::new(
        "settings",
        "Read or update any Mold Maker setting (all dimensions in millimetres). Pass no args to read all settings as JSON.",
        SETTINGS_ARGS,
    ),
    CommandInfo::new(
        "preset",
        "Apply a workflow preset (soft_plastic_bait, lead_pour, candle, silicone_2part, multi_section_3part), or omit name to list presets.",
        &[Setting::choice(
            "name",
            &["soft_plastic_bait", "lead_pour", "candle", "silicone_2part", "multi_section_3part"],
            "Preset name to apply.",
        )],
    ),
    CommandInfo::new(
        "smart_mold",
        "One-shot setup: pick the best pull direction, fit the parting surface (preferring flat when equivalent), enable pins, and report undercut % & printer fit.",
        &[Setting::flag("quick", "Use a lower-resolution draft fit for instant feedback.")],
    ),
    CommandInfo::new(
        "fit_parting",
        "Fit, smooth, or clear the parting surface on the target model(s). Returns pull axis, blocked %, hard-limit %, and per-axis scores.",
        &[
            Setting::choice("action", &["fit", "smooth", "clear"], "Action to perform (default: fit)."),
            Setting::flag("quick", "Fast draft resolution fit."),
            Setting::flag("prefer_flat", "Use a flat plane when it traps no more than the curved fit."),
            Setting::number("passes", "Smoothing passes when action is 'smooth' (default 3)."),
        ],
    ),
    CommandInfo::new(
        "check_undercuts",
        "Evaluate undercut % and both-ways hard-limit % for the current parting surface.",
        &[],
    ),
    CommandInfo::new(
        "sections",
        "Configure multi-sectional mold mode (two_part, radial_n_part, side_pull_core) for complex objects like candles, figurines, or side-pull cores.",
        &[
            Setting::choice("mode", &["two_part", "radial_n_part", "side_pull_core"], "Section decomposition mode."),
            Setting::number("count", "Number of radial sections (2..8) when mode is radial_n_part."),
            Setting::number("angle_offset_deg", "Start angle offset in degrees for radial sections."),
            Setting::flag("both_ends", "Create sliding cores on both +R and -R ends in side_pull_core mode."),
            Setting::number("core_depth_mm", "Depth of each side-pull core block in mm."),
        ],
    ),
    CommandInfo::new(
        "array",
        "Manage multi-cavity gang molds: create linked copies arranged side-by-side, set target object names, or clear array mode.",
        &[
            Setting::choice("action", &["create", "set_targets", "clear", "list"], "Array action (default: list)."),
            Setting::number("copies", "Number of cavities when action is 'create' (2..32)."),
            Setting::number("gap_mm", "Gap between cavities in mm (default 8)."),
            Setting::list("objects", "List of scene object names when action is 'set_targets'."),
        ],
    ),
    CommandInfo::new(
        "channel",
        "Add, list, edit, or remove custom sprues, runners, and vents. Pass action='place' with a world point to auto-route straight to the block edge, or action='add_polyline' with world_points.",
        &[
            Setting::choice("action", &["list", "place", "add_polyline", "remove", "clear"], "Channel action (default: list)."),
            Setting::choice("kind", &["vent", "runner", "sprue"], "Channel kind."),
            Setting::text("name", "Channel name (optional for add, required for remove)."),
            Setting::list("at", "World point [x, y, z] on the model for action='place'."),
            Setting::list("world_points", "Explicit polyline [[x, y, z], ...] for action='add_polyline'."),
            Setting::number("d_start_mm", "Start diameter in mm."),
            Setting::number("d_end_mm", "End diameter in mm."),
        ],
    ),
    CommandInfo::new(
        "auto_vents",
        "Automatically find last-to-fill tips (claws, legs, tails) and A*-route consolidated collector vents to the far block edge.",
        &[
            Setting::number("diameter_mm", "Vent diameter in mm (default from settings)."),
            Setting::number("clearance_mm", "Minimum clearance from model/other channels in mm (default 0.8)."),
            Setting::number("min_sep_mm", "Minimum spacing between detected tips in mm (default 4.0)."),
            Setting::number("prominence_mm", "Minimum geodesic prominence for a tip in mm (default 2.0)."),
            Setting::flag("consolidate", "Consolidate branches into collector rails (default true)."),
        ],
    ),
    CommandInfo::new(
        "comb_vents",
        "Generate trunk-and-stub (or herringbone) Comb Vents along each side of the model(s) plus straight tail/claw vents.",
        &[
            Setting::number("lane_clear_mm", "Trunk clearance outside widest part of model in mm (default 2.0)."),
            Setting::number("straight_frac", "Centre-line fraction for straight-out vents (0..1, default 0.6)."),
            Setting::number("stub_d_mm", "Stub diameter in mm."),
            Setting::number("trunk_d_mm", "Trunk diameter in mm."),
            Setting::number("stub_slant_deg", "Stub slant angle toward exit in degrees (0 = straight, 45 = herringbone)."),
            Setting::number("min_sep_mm", "Minimum tip spacing in mm (default 4.0)."),
            Setting::number("prominence_mm", "Minimum tip prominence in mm (default 2.0)."),
        ],
    ),
    CommandInfo::new(
        "route_channel",
        "Route an obstacle-avoiding channel on the parting surface using 8-connected A* from start [x, y, z] to a block edge (R+, R-, E+, E-, auto) or target point [x, y, z].",
        &[
            Setting::choice("kind", &["vent", "runner", "sprue"], "Channel kind (default vent)."),
            Setting::list("start", "Start world point [x, y, z]. Required."),
            Setting::choice("edge", &["R+", "R-", "E+", "E-", "auto"], "Target block edge."),
            Setting::list("end", "Target world point [x, y, z] (overrides edge)."),
            Setting::number("diameter_mm", "Channel diameter in mm (default 1.0)."),
            Setting::number("clearance_mm", "Clearance from obstacles in mm (default 0.8)."),
        ],
    ),
    CommandInfo::new(
        "part",
        "Tag a scene object as cut, add, insert, pin, or clear its tag.",
        &[
            Setting::text("object", "Scene object name (default: active object)."),
            Setting::choice("role", &["cut", "add", "insert", "pin", "clear"], "Mold role."),
            Setting::choice("insert_half", &["auto", "A", "B"], "Home half for insert role."),
            Setting::number("tip_frac", "Draft tip thickness fraction for insert (0.02..1.0)."),
            Setting::flag("tip_up", "Draft tip points up (+U) when true."),
        ],
    ),
    CommandInfo::new(
        "hook_wedge",
        "Auto-detect a sculpted hook-slot groove along the lure's centre line and create a draft-tapered HookSlotWedge insert.",
        &[
            Setting::choice("half", &["A", "B"], "Which half the hook slot opens toward (default A)."),
            Setting::number("thick_mm", "Base thickness of the wedge in mm (default 1.2)."),
            Setting::number("tip_frac", "Tip thickness fraction of base (default 0.5)."),
            Setting::number("anchor_mm", "Anchor depth into the mold half in mm (default 1.0)."),
        ],
    ),
    CommandInfo::new(
        "generate",
        "Build all mold halves/sections in parallel, commit them to the scene as one undo step, and return full structured diagnostics JSON (size, cavity %, watertightness, printer fit, cost estimate).",
        &[],
    ),
    CommandInfo::new(
        "audit",
        "Audit the last generated mold: watertightness, shells, channel exit open/blocked status, thin walls, printer fit, and cost estimate.",
        &[],
    ),
    CommandInfo::new(
        "dowel_fit_test",
        "Generate the 5-step steel dowel fit-test calibration coupon (press & slip holes in 0.05 mm steps) and add it to the scene.",
        &[],
    ),
    CommandInfo::new(
        "spec",
        "Export or import a reproducible .moldspec.json file (settings + channels).",
        &[
            Setting::choice("action", &["export", "import"], "Export or import spec."),
            Setting::text("path", "File path for the .moldspec.json file. Required."),
        ],
    ),
    CommandInfo::new(
        "selftest",
        "Run fast built-in geometry invariant checks (watertight halves, flat backs, pyramid keys, dowel bores, flat-slot vents, 2-part & radial 3-part builds) without touching the scene.",
        &[],
    ),
];

pub fn dispatch(tool: &mut MoldTool, cx: &mut Ctx, name: &str, raw_args: &Saved) -> Option<Result<String, String>> {
    let args = Args(raw_args);
    let res = match name {
        "settings" => cmd_settings(tool, cx, args),
        "preset" => cmd_preset(tool, args),
        "smart_mold" => cmd_smart_mold(tool, cx, args),
        "fit_parting" => cmd_fit_parting(tool, cx, args),
        "check_undercuts" => cmd_check_undercuts(tool, cx),
        "sections" => cmd_sections(tool, args),
        "array" => cmd_array(tool, cx, args),
        "channel" => cmd_channel(tool, cx, args),
        "auto_vents" => cmd_auto_vents(tool, cx, args),
        "comb_vents" => cmd_comb_vents(tool, cx, args),
        "route_channel" => cmd_route_channel(tool, cx, args),
        "part" => cmd_part(tool, cx, args),
        "hook_wedge" => cmd_hook_wedge(tool, cx, args),
        "generate" => cmd_generate(tool, cx),
        "audit" => cmd_audit(tool, cx),
        "dowel_fit_test" => cmd_dowel_fit_test(tool, cx),
        "spec" => cmd_spec(tool, args),
        "selftest" => cmd_selftest(),
        _ => return None,
    };
    Some(res)
}

fn cmd_settings(tool: &mut MoldTool, cx: &mut Ctx, args: Args) -> Result<String, String> {
    let s = &mut tool.settings;
    if let Some(v) = args.text("mold_name") { s.mold_name = v.to_string(); }
    if let Some(v) = args.text("pull_mode") {
        s.pull_mode = PullMode::parse(v).ok_or_else(|| format!("Unknown pull_mode '{v}'"))?;
    }
    if let Some(v) = args.text("axis") {
        s.axis = Axis::parse(v).ok_or_else(|| format!("Unknown axis '{v}'"))?;
    }
    if let Some(v) = args.flag("use_surface") { s.use_surface = v; }
    if let Some(v) = args.flag("adaptive_curve") { s.adaptive_curve = v; }
    if let Some(v) = args.number("detail_strength") { s.detail_strength = v.clamp(0.0, 1.0); }
    if let Some(v) = args.number("split_offset_mm") { s.split_offset_mm = v; }
    if let Some(v) = args.whole("res_r") { s.res_r = (v as usize).clamp(4, 200); }
    if let Some(v) = args.whole("res_e") { s.res_e = (v as usize).clamp(4, 200); }
    if let Some(v) = args.whole("smooth_passes") { s.smooth_passes = (v as usize).clamp(0, 60); }
    if let Some(v) = args.flag("use_size") { s.use_size = v; }
    if let Some(v) = args.number("size_l_mm") { s.size_l_mm = v.max(0.0); }
    if let Some(v) = args.number("size_w_mm") { s.size_w_mm = v.max(0.0); }
    if let Some(v) = args.number("size_h_mm") { s.size_h_mm = v.max(0.0); }
    if let Some(v) = args.number("padding_mm") { s.padding_mm = v.max(1.0); }
    if let Some(v) = args.number("wall_mm") { s.wall_mm = v.max(1.0); }
    if let Some(v) = args.number("wall_a_mm") { s.wall_a_mm = v.max(0.0); }
    if let Some(v) = args.number("wall_b_mm") { s.wall_b_mm = v.max(0.0); }
    if let Some(v) = args.number("trim_start_mm") { s.trim_start_mm = v.max(0.0); }
    if let Some(v) = args.number("trim_end_mm") { s.trim_end_mm = v.max(0.0); }
    if let Some(v) = args.number("cell_size_mm") { s.cell_size_mm = v.clamp(0.08, 2.0); }
    if let Some(v) = args.number("preview_cell_size_mm") { s.preview_cell_size_mm = v.clamp(0.2, 3.0); }
    if let Some(v) = args.flag("polish") { s.polish = v; }
    if let Some(v) = args.flag("pins") { s.pins = v; }
    if let Some(v) = args.text("pin_style") {
        s.pin_style = PinStyle::parse(v).ok_or_else(|| format!("Unknown pin_style '{v}'"))?;
    }
    if let Some(v) = args.number("key_base_mm") { s.key_base_mm = v.clamp(2.0, 40.0); }
    if let Some(v) = args.number("key_top_mm") { s.key_top_mm = v.clamp(0.5, 40.0); }
    if let Some(v) = args.number("key_h_mm") { s.key_h_mm = v.clamp(0.5, 20.0); }
    if let Some(v) = args.number("key_clr_mm") { s.key_clr_mm = v.clamp(0.0, 1.5); }
    if let Some(v) = args.number("dowel_d_mm") { s.dowel_d_mm = v.clamp(1.0, 30.0); }
    if let Some(v) = args.number("dowel_len_mm") { s.dowel_len_mm = v.clamp(2.0, 150.0); }
    if let Some(v) = args.number("dowel_press_mm") { s.dowel_press_mm = v.clamp(-0.5, 0.5); }
    if let Some(v) = args.number("dowel_slip_mm") { s.dowel_slip_mm = v.clamp(-0.5, 1.0); }
    if let Some(v) = args.flag("sprue") { s.sprue = v; }
    if let Some(v) = args.text("sprue_end") {
        s.sprue_end = SprueEnd::parse(v).ok_or_else(|| format!("Unknown sprue_end '{v}'"))?;
    }
    if let Some(v) = args.number("sprue_d_mm") { s.sprue_d_mm = v.max(1.0); }
    if let Some(v) = args.number("sprue_funnel_r_mm") { s.sprue_funnel_r_mm = v.max(0.5); }
    if let Some(v) = args.flag("vent_far") { s.vent_far = v; }
    if let Some(v) = args.flag("vent_sides") { s.vent_sides = v; }
    if let Some(v) = args.number("vent_d_mm") { s.vent_d_mm = v.max(0.1); }
    if let Some(v) = args.text("vent_style") {
        s.vent_style = VentStyle::parse(v).ok_or_else(|| format!("Unknown vent_style '{v}'"))?;
    }
    if let Some(v) = args.text("vent_half") {
        s.vent_half = MoldHalf::parse(v).ok_or_else(|| format!("Unknown vent_half '{v}'"))?;
    }
    if let Some(v) = args.number("slot_width_mm") { s.slot_width_mm = v.max(0.2); }
    if let Some(v) = args.number("land_depth_mm") { s.land_depth_mm = v.max(0.02); }
    if let Some(v) = args.number("land_len_mm") { s.land_len_mm = v.max(0.0); }
    if let Some(v) = args.number("relief_depth_mm") { s.relief_depth_mm = v.max(0.05); }
    if let Some(v) = args.flag("feed") { s.feed = v; }
    if let Some(v) = args.number("nozzle_mm") { s.nozzle_mm = v.max(1.0); }
    if let Some(v) = args.number("flow_d_mm") { s.flow_d_mm = v.max(0.0); }
    if let Some(v) = args.number("gate_d_mm") { s.gate_d_mm = v.max(0.5); }
    if let Some(v) = args.number("gate_len_mm") { s.gate_len_mm = v.max(0.5); }
    if let Some(v) = args.text("feed_inlet") {
        s.feed_inlet = FeedInlet::parse(v).ok_or_else(|| format!("Unknown feed_inlet '{v}'"))?;
    }
    if let Some(v) = args.flag("live_preview") { s.live_preview = v; }
    if let Some(v) = args.flag("fit_check") { s.fit_check = v; }
    if let Some(v) = args.flag("fit_stop") { s.fit_stop = v; }
    if let Some(v) = args.number("explode_mm") {
        s.explode_mm = v.max(0.0);
        tool.apply_explode(cx);
    }

    serde_json::to_string_pretty(&tool.settings).map_err(|e| e.to_string())
}

fn cmd_preset(tool: &mut MoldTool, args: Args) -> Result<String, String> {
    let Some(name) = args.text("name") else {
        let list: Vec<&str> = MoldPreset::ALL.iter().map(|p| p.label()).collect();
        return serde_json::to_string_pretty(&list).map_err(|e| e.to_string());
    };
    let preset = MoldPreset::parse(name).ok_or_else(|| format!("Unknown preset '{name}'"))?;
    tool.settings.apply_preset(preset);
    Ok(format!("Applied preset '{}'.", preset.label()))
}

fn cmd_smart_mold(tool: &mut MoldTool, cx: &mut Ctx, args: Args) -> Result<String, String> {
    let quick = args.flag("quick").unwrap_or(false);
    tool.settings.pins = true;
    let (_, meshes) = tool.collect_target_meshes(cx)?;
    let combined = append_meshes(&meshes);
    let rep = fit_parting(&combined, &tool.settings, Some((cx.view.right, cx.view.up)), meshes.len(), quick, true)?;
    let out = serde_json::json!({
        "parting": if rep.surface.is_flat { "flat" } else { "adaptive_curved" },
        "wave_amplitude_mm": (rep.wave_amplitude_mm * 100.0).round() / 100.0,
        "pull_axis": rep.axis_label,
        "blocked_pct": (100.0 * rep.surface.blocked_frac * 10.0).round() / 10.0,
        "hard_limit_pct": (100.0 * rep.surface.both_ways_frac * 10.0).round() / 10.0,
        "axes_tried": rep.axes_tried,
        "warnings": rep.warnings,
        "seconds": rep.seconds,
    });
    tool.land_fit(cx, rep);
    Ok(serde_json::to_string_pretty(&out).unwrap())
}

fn cmd_fit_parting(tool: &mut MoldTool, cx: &mut Ctx, args: Args) -> Result<String, String> {
    let action = args.text("action").unwrap_or("fit");
    match action {
        "clear" => {
            tool.parting = None;
            Ok("Cleared parting surface (will use flat split).".into())
        }
        "smooth" => {
            let passes = args.whole("passes").unwrap_or(3).clamp(1, 50) as usize;
            let surf = tool.parting.as_mut().ok_or("No parting surface to smooth.")?;
            surf.smooth(passes);
            Ok(format!("Smoothed parting surface ({passes} passes)."))
        }
        "fit" => {
            let quick = args.flag("quick").unwrap_or(false);
            let prefer_flat = args.flag("prefer_flat").unwrap_or(false);
            let (_, meshes) = tool.collect_target_meshes(cx)?;
            let combined = append_meshes(&meshes);
            let rep = fit_parting(&combined, &tool.settings, Some((cx.view.right, cx.view.up)), meshes.len(), quick, prefer_flat)?;
            let out = serde_json::json!({
                "parting": if rep.surface.is_flat { "flat" } else { "adaptive_curved" },
                "wave_amplitude_mm": (rep.wave_amplitude_mm * 100.0).round() / 100.0,
                "pull_axis": rep.axis_label,
                "blocked_pct": (100.0 * rep.surface.blocked_frac * 10.0).round() / 10.0,
                "flat_blocked_pct": (100.0 * rep.flat_blocked_frac * 10.0).round() / 10.0,
                "hard_limit_pct": (100.0 * rep.surface.both_ways_frac * 10.0).round() / 10.0,
                "fitted_cells": rep.surface.fitted_cells,
                "warnings": rep.warnings,
                "seconds": rep.seconds,
            });
            tool.land_fit(cx, rep);
            Ok(serde_json::to_string_pretty(&out).unwrap())
        }
        other => Err(format!("Unknown action '{other}' (expected fit, smooth, clear).")),
    }
}

fn cmd_check_undercuts(tool: &mut MoldTool, cx: &mut Ctx) -> Result<String, String> {
    let (_, meshes) = tool.collect_target_meshes(cx)?;
    let combined = append_meshes(&meshes);
    let (parting, _, _, _, label) = resolve_layout(
        &tool.settings,
        &meshes,
        tool.parting.as_ref(),
        Some((cx.view.right, cx.view.up)),
    )?;
    let bvh = crate::raycast::RayBvh::from_mesh(&combined);
    let samples = crate::parting::sample_hits(&combined, &bvh, parting.frame, 20_000);
    let blocked = crate::parting::blocked_fraction(&samples, &parting.rs, &parting.es, &parting.heights);
    let both = crate::parting::both_ways_fraction(&samples);
    let out = serde_json::json!({
        "parting": label,
        "blocked_pct": (100.0 * blocked * 10.0).round() / 10.0,
        "hard_limit_pct": (100.0 * both * 10.0).round() / 10.0,
    });
    Ok(serde_json::to_string_pretty(&out).unwrap())
}

fn cmd_sections(tool: &mut MoldTool, args: Args) -> Result<String, String> {
    if let Some(m) = args.text("mode") {
        tool.settings.section_mode = SectionMode::parse(m).ok_or_else(|| format!("Unknown section mode '{m}'"))?;
    }
    if let Some(n) = args.whole("count") {
        tool.settings.radial_sections = (n as usize).clamp(2, 8);
    }
    if let Some(a) = args.number("angle_offset_deg") {
        tool.settings.radial_angle_offset_deg = a;
    }
    if let Some(b) = args.flag("both_ends") {
        tool.settings.side_pull_both_ends = b;
    }
    if let Some(d) = args.number("core_depth_mm") {
        tool.settings.side_pull_depth_mm = d.max(2.0);
    }
    let out = serde_json::json!({
        "mode": tool.settings.section_mode.label(),
        "radial_sections": tool.settings.radial_sections,
        "radial_angle_offset_deg": tool.settings.radial_angle_offset_deg,
        "side_pull_both_ends": tool.settings.side_pull_both_ends,
        "side_pull_depth_mm": tool.settings.side_pull_depth_mm,
    });
    Ok(serde_json::to_string_pretty(&out).unwrap())
}

fn cmd_array(tool: &mut MoldTool, cx: &mut Ctx, args: Args) -> Result<String, String> {
    let action = args.text("action").unwrap_or("list");
    match action {
        "create" => {
            let copies = args.whole("copies").unwrap_or(tool.settings.array_copies as i32).clamp(2, 32) as usize;
            let gap = args.number("gap_mm").unwrap_or(tool.settings.array_gap_mm);
            tool.build_array_copies(cx, copies, gap)
        }
        "clear" => {
            tool.settings.array_on = false;
            tool.targets.truncate(1);
            Ok("Array mode cleared.".into())
        }
        "set_targets" => {
            let Some(val) = args.get("objects").and_then(|v| v.list()) else {
                return Err("Pass objects: [\"Name1\", \"Name2\", ...].".into());
            };
            let mut ids = Vec::new();
            for item in val {
                let Some(name) = item.text() else { continue };
                if let Some(id) = cx
                    .scene()
                    .objects()
                    .iter()
                    .copied()
                    .find(|&id| cx.scene().info(id).is_some_and(|i| i.name == name))
                {
                    ids.push(id);
                } else {
                    return Err(format!("Scene object '{name}' not found."));
                }
            }
            if ids.is_empty() {
                return Err("No matching scene objects found.".into());
            }
            tool.targets = ids;
            tool.settings.array_on = tool.targets.len() >= 2;
            Ok(format!("Set {} target object(s).", tool.targets.len()))
        }
        "list" => {
            let names: Vec<String> = tool
                .resolve_targets(cx)
                .into_iter()
                .filter_map(|id| cx.scene().info(id).map(|i| i.name.to_string()))
                .collect();
            let out = serde_json::json!({
                "array_on": tool.settings.array_on,
                "targets": names,
                "feed": tool.settings.feed,
            });
            Ok(serde_json::to_string_pretty(&out).unwrap())
        }
        other => Err(format!("Unknown array action '{other}'.")),
    }
}

fn cmd_channel(tool: &mut MoldTool, cx: &mut Ctx, args: Args) -> Result<String, String> {
    let action = args.text("action").unwrap_or("list");
    match action {
        "list" => serde_json::to_string_pretty(&tool.channels).map_err(|e| e.to_string()),
        "clear" => {
            tool.push_channel_undo();
            tool.channels.clear();
            Ok("Cleared all custom channels.".into())
        }
        "remove" => {
            let name = args.text("name").ok_or("Specify 'name' of channel to remove.")?;
            let before = tool.channels.len();
            tool.push_channel_undo();
            tool.channels.retain(|c| c.name != name);
            if tool.channels.len() == before {
                return Err(format!("Channel '{name}' not found."));
            }
            Ok(format!("Removed channel '{name}'."))
        }
        "place" => {
            let kind = ChannelKind::parse(args.text("kind").unwrap_or("vent"))
                .ok_or("Unknown channel kind (expected vent, runner, sprue).")?;
            let at = args.point("at").ok_or("Provide at: [x, y, z] in world coordinates.")?;
            let (_, meshes) = tool.collect_target_meshes(cx)?;
            let (parting, bounds, _, _, _) = resolve_layout(
                &tool.settings,
                &meshes,
                tool.parting.as_ref(),
                Some((cx.view.right, cx.view.up)),
            )?;
            let name = args
                .text("name")
                .map(str::to_string)
                .unwrap_or_else(|| tool.next_channel_name(kind));
            let mut ch = place_click_channel(kind, at, &tool.settings, &parting, bounds, name.clone());
            if let Some(da) = args.number("d_start_mm") { ch.d_start_mm = da; }
            if let Some(db) = args.number("d_end_mm") { ch.d_end_mm = db; }
            tool.push_channel_undo();
            tool.channels.push(ch);
            Ok(format!("Placed channel '{name}'."))
        }
        "add_polyline" => {
            let kind = ChannelKind::parse(args.text("kind").unwrap_or("runner"))
                .ok_or("Unknown channel kind.")?;
            let raw = args.list::<3>("world_points")?.ok_or("Provide world_points: [[x, y, z], ...].")?;
            if raw.len() < 2 {
                return Err("world_points needs at least 2 points.".into());
            }
            let pts: Vec<Vec3> = raw.into_iter().map(Vec3::from).collect();
            let d_default = match kind {
                ChannelKind::Sprue => tool.settings.sprue_d_mm,
                ChannelKind::Runner => tool.settings.runner_d_mm,
                ChannelKind::Vent => tool.settings.vent_d_mm,
            };
            let da = args.number("d_start_mm").unwrap_or(d_default);
            let db = args.number("d_end_mm").unwrap_or(da);
            let name = args
                .text("name")
                .map(str::to_string)
                .unwrap_or_else(|| tool.next_channel_name(kind));
            tool.push_channel_undo();
            tool.channels.push(Channel::simple(name.clone(), kind, pts, da, db));
            Ok(format!("Added polyline channel '{name}'."))
        }
        other => Err(format!("Unknown channel action '{other}'.")),
    }
}

fn cmd_auto_vents(tool: &mut MoldTool, cx: &mut Ctx, args: Args) -> Result<String, String> {
    let d = args.number("diameter_mm").unwrap_or(tool.settings.vent_d_mm);
    let clr = args.number("clearance_mm").unwrap_or(0.8);
    let sep = args.number("min_sep_mm").unwrap_or(4.0);
    let prom = args.number("prominence_mm").unwrap_or(2.0);
    let consol = args.flag("consolidate").unwrap_or(true);
    tool.run_auto_vents(cx, d, clr, sep, prom, consol)
}

fn cmd_comb_vents(tool: &mut MoldTool, cx: &mut Ctx, args: Args) -> Result<String, String> {
    let lane = args.number("lane_clear_mm").unwrap_or(2.0);
    let sf = args.number("straight_frac").unwrap_or(0.6);
    let sd = args.number("stub_d_mm").unwrap_or(tool.settings.vent_d_mm);
    let td = args.number("trunk_d_mm").unwrap_or(tool.settings.vent_d_mm);
    let slant = args.number("stub_slant_deg").unwrap_or(0.0);
    let sep = args.number("min_sep_mm").unwrap_or(4.0);
    let prom = args.number("prominence_mm").unwrap_or(2.0);
    tool.run_comb_vents(cx, lane, sf, sd, td, slant, sep, prom)
}

fn cmd_route_channel(tool: &mut MoldTool, cx: &mut Ctx, args: Args) -> Result<String, String> {
    let kind = ChannelKind::parse(args.text("kind").unwrap_or("vent")).ok_or("Unknown channel kind.")?;
    let start = args.point("start").ok_or("Provide start: [x, y, z].")?;
    let goal = if let Some(end) = args.point("end") {
        RouteGoal::Point(end)
    } else {
        let side = BlockSide::parse(args.text("edge").unwrap_or("auto")).ok_or("Unknown edge.")?;
        RouteGoal::Edge(side)
    };
    let d = args.number("diameter_mm").unwrap_or(1.0);
    let clr = args.number("clearance_mm").unwrap_or(0.8);

    let (_, meshes) = tool.collect_target_meshes(cx)?;
    let (parting, bounds, _, _, _) = resolve_layout(
        &tool.settings,
        &meshes,
        tool.parting.as_ref(),
        Some((cx.view.right, cx.view.up)),
    )?;
    let refs: Vec<&sculpt_geom::TriMesh> = meshes.iter().collect();
    let grid = RouteGrid::build(&parting, bounds, &refs, 0.5, 250_000);
    let res = grid.route_one(start, goal, d, clr, 12.0, 1.5, false);
    if !res.ok {
        return Err(res.reason);
    }
    let name = tool.next_channel_name(kind);
    tool.push_channel_undo();
    tool.channels.push(Channel::simple(name.clone(), kind, res.world_points, d, d));
    Ok(format!("Routed '{name}' ({:.1} mm, {} cells visited).", res.length_mm, res.cells_visited))
}

fn cmd_part(tool: &mut MoldTool, cx: &mut Ctx, args: Args) -> Result<String, String> {
    let id = if let Some(name) = args.text("object") {
        cx.scene()
            .objects()
            .iter()
            .copied()
            .find(|&id| cx.scene().info(id).is_some_and(|i| i.name == name))
            .ok_or_else(|| format!("Scene object '{name}' not found."))?
    } else {
        cx.scene().active()
    };
    let role_str = args.text("role").ok_or("Provide role: cut, add, insert, pin, or clear.")?;
    if role_str.eq_ignore_ascii_case("clear") {
        tool.tagged.remove(&id);
        return Ok("Cleared mold role tag.".into());
    }
    let role = PartRole::parse(role_str).ok_or_else(|| format!("Unknown role '{role_str}'."))?;
    let insert_half = match args.text("insert_half").unwrap_or("auto").to_ascii_lowercase().as_str() {
        "a" => InsertHalf::A,
        "b" => InsertHalf::B,
        _ => InsertHalf::Auto,
    };
    let tip_frac = args.number("tip_frac").unwrap_or(1.0).clamp(0.02, 1.0);
    let tip_up = args.flag("tip_up").unwrap_or(true);
    tool.tagged.insert(id, TaggedPart { role, insert_half, tip_frac, tip_up });
    Ok(format!("Tagged object as {:?}.", role))
}

fn cmd_hook_wedge(tool: &mut MoldTool, cx: &mut Ctx, args: Args) -> Result<String, String> {
    let half = MoldHalf::parse(args.text("half").unwrap_or("A")).ok_or("Unknown half (A or B).")?;
    let thick = args.number("thick_mm").unwrap_or(1.2);
    let tip = args.number("tip_frac").unwrap_or(0.5);
    let anchor = args.number("anchor_mm").unwrap_or(1.0);
    tool.add_hook_wedge(cx, half, thick, tip, anchor)
}

fn cmd_generate(tool: &mut MoldTool, cx: &mut Ctx) -> Result<String, String> {
    let input = tool.snapshot_input(cx, false)?;
    let (raw_sections, parting, bounds, report) = build_mold(&tool.settings, &input)?;
    let sections: Vec<(String, sculpt_toolkit::MeshData, Vec3)> = raw_sections
        .iter()
        .map(|s| (s.name.clone(), sculpt_toolkit::MeshData::from(s.mesh.clone()), s.pull_dir))
        .collect();
    let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    tool.land_build(
        cx,
        crate::tool::BuiltOutput {
            sections,
            raw_sections,
            parting,
            bounds,
            report,
            preview_only: false,
        },
    );
    Ok(json)
}

fn cmd_audit(tool: &mut MoldTool, cx: &mut Ctx) -> Result<String, String> {
    let (report, ch_audit) = tool.run_audit(cx)?;
    let out = serde_json::json!({
        "build": report,
        "channels": ch_audit,
    });
    Ok(serde_json::to_string_pretty(&out).unwrap())
}

fn cmd_dowel_fit_test(tool: &mut MoldTool, cx: &mut Ctx) -> Result<String, String> {
    let mesh = build_dowel_fit_test_coupon(&tool.settings)?;
    cx.commit(
        "Dowel Fit Test",
        vec![sculpt_toolkit::Command::Add(sculpt_toolkit::NewObject::new("DowelFitTest", mesh))],
    );
    Ok("Created DowelFitTest coupon in the scene (5 press + 5 slip holes, 0.05 mm steps).".into())
}

fn cmd_spec(tool: &mut MoldTool, args: Args) -> Result<String, String> {
    let action = args.text("action").ok_or("Provide action: export or import.")?;
    let path = Path::new(args.text("path").ok_or("Provide path to .moldspec.json.")?);
    match action {
        "export" => {
            let spec = MoldSpec::new(tool.settings.clone(), tool.channels.clone());
            spec.save_to_file(path)?;
            Ok(format!("Exported mold spec to {}.", path.display()))
        }
        "import" => {
            let spec = MoldSpec::load_from_file(path)?;
            tool.settings = spec.settings;
            tool.channels = spec.channels;
            Ok(format!("Imported mold spec ({} channel(s)) from {}.", tool.channels.len(), path.display()))
        }
        other => Err(format!("Unknown spec action '{other}' (expected export or import).")),
    }
}

fn cmd_selftest() -> Result<String, String> {
    let rep = run_selftest();
    serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())
}
