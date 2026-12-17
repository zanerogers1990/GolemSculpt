//! Mold Maker left-hand tool panel built with `sculpt_toolkit::theme`.

use egui::Ui;
use sculpt_toolkit::theme::{self, ACCENT, ButtonStyle};
use sculpt_toolkit::{Color32, Ctx};

use crate::channels::ChannelKind;
use crate::settings::{
    Axis, FeedInlet, MoldHalf, MoldPreset, PinStyle, PullMode, SectionMode, SprueEnd, VentStyle,
};
use crate::tool::MoldTool;

const MOLD_COLOR: Color32 = Color32::from_rgb(100, 195, 255);
const GAP: f32 = 6.0;

fn lit(on: bool) -> ButtonStyle<'static> {
    ButtonStyle { active: on.then_some(ACCENT()), ..Default::default() }
}

pub(crate) fn draw_panel(tool: &mut MoldTool, ui: &mut Ui, cx: &mut Ctx) {
    let busy = tool.fit_job.is_some() || tool.build_job.is_some() || tool.dowel_job.is_some();

    // ---- Quick workflow card
    theme::category(ui, "Mold Maker", MOLD_COLOR, tool.settings.preset.label(), true, |ui| {
        // Preset selector row
        ui.horizontal_wrapped(|ui| {
            for preset in MoldPreset::ALL {
                let active = tool.settings.preset == preset;
                if theme::button(ui, 0.0, preset.label(), lit(active)).clicked() {
                    tool.settings.apply_preset(preset);
                    if tool.settings.live_preview {
                        tool.preview_dirty = true;
                    }
                }
            }
        });

        ui.add_space(4.0);
        let w = ui.available_width();
        if ui
            .add_enabled(!busy, |ui: &mut Ui| {
                theme::button(ui, w, "Smart Mold (Auto Fit + Preview)", lit(tool.parting.is_some()))
            })
            .clicked()
        {
            tool.settings.pins = true;
            tool.settings.live_preview = true;
            if let Err(e) = tool.start_fit(cx, false, true) {
                cx.status(&e, false);
            }
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let bw = theme::row_width(ui, 3, GAP);
            for (kind, lbl) in [
                (ChannelKind::Vent, "Vents"),
                (ChannelKind::Runner, "Runners"),
                (ChannelKind::Sprue, "Sprue"),
            ] {
                let on = tool.click_mode == Some(kind);
                if theme::button(ui, bw, lbl, lit(on)).clicked() {
                    tool.click_mode = if on { None } else { Some(kind) };
                    if tool.click_mode.is_some() {
                        cx.status(&format!("Click model to place {lbl}. Right-click or Esc to finish."), true);
                    }
                }
            }
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let bw = theme::row_width(ui, 2, GAP);
            if theme::button(ui, bw, "Auto Vents", Default::default()).clicked() {
                let _ = tool.run_auto_vents(cx, tool.settings.vent_d_mm, 0.8, 4.0, 2.0, true);
            }
            if theme::button(ui, bw, "Comb Vents", Default::default()).clicked() {
                let _ = tool.run_comb_vents(cx, 2.0, 0.6, tool.settings.vent_d_mm, tool.settings.vent_d_mm, 0.0, 4.0, 2.0);
            }
        });

        ui.add_space(4.0);
        if theme::checkbox(ui, &mut tool.settings.live_preview, "Live Preview", ACCENT()).changed()
            && tool.settings.live_preview
        {
            tool.preview_dirty = true;
        }
        if theme::slider(ui, "Open Gap", &mut tool.settings.explode_mm, 0.0..=80.0, |v| {
            format!("{v:.1} mm")
        })
        .changed()
        {
            tool.apply_explode(cx);
        }

        ui.add_space(6.0);
        if ui
            .add_enabled(!busy, |ui: &mut Ui| {
                theme::button(ui, w, "Generate Mold", ButtonStyle { active: Some(ACCENT()), ..Default::default() })
            })
            .clicked()
        {
            if let Err(e) = tool.start_build(cx, false) {
                cx.status(&e, false);
            }
        }

        if !tool.status_lines.is_empty() {
            ui.add_space(4.0);
            for line in &tool.status_lines {
                theme::hint(ui, line);
            }
        }
    });

    // ---- Sections & Parting card
    theme::category(ui, "Sections & Parting", MOLD_COLOR, tool.settings.section_mode.label(), false, |ui| {
        ui.horizontal(|ui| {
            let bw = theme::row_width(ui, 3, GAP);
            for mode in [SectionMode::TwoPart, SectionMode::RadialNPart, SectionMode::SidePullCore] {
                if theme::button(ui, bw, mode.label(), lit(tool.settings.section_mode == mode)).clicked() {
                    tool.settings.section_mode = mode;
                    tool.preview_dirty = true;
                }
            }
        });

        match tool.settings.section_mode {
            SectionMode::RadialNPart => {
                let mut n = tool.settings.radial_sections as f32;
                if theme::slider(ui, "Sections", &mut n, 2.0..=8.0, |v| format!("{:.0}", v.round())).changed() {
                    tool.settings.radial_sections = n.round() as usize;
                    tool.preview_dirty = true;
                }
                if theme::slider(ui, "Angle Offset", &mut tool.settings.radial_angle_offset_deg, 0.0..=180.0, |v| {
                    format!("{v:.0}°")
                })
                .changed()
                {
                    tool.preview_dirty = true;
                }
            }
            SectionMode::SidePullCore => {
                theme::checkbox(ui, &mut tool.settings.side_pull_both_ends, "Core on Both Ends", ACCENT());
                theme::slider(ui, "Core Depth", &mut tool.settings.side_pull_depth_mm, 3.0..=40.0, |v| {
                    format!("{v:.1} mm")
                });
            }
            SectionMode::TwoPart => {}
        }

        ui.horizontal(|ui| {
            let bw = theme::row_width(ui, 3, GAP);
            for pm in [PullMode::Auto, PullMode::View, PullMode::Fixed] {
                if theme::button(ui, bw, pm.label(), lit(tool.settings.pull_mode == pm)).clicked() {
                    tool.settings.pull_mode = pm;
                }
            }
        });
        if tool.settings.pull_mode == PullMode::Fixed {
            ui.horizontal(|ui| {
                let bw = theme::row_width(ui, 3, GAP);
                for ax in [Axis::X, Axis::Y, Axis::Z] {
                    if theme::button(ui, bw, ax.label(), lit(tool.settings.axis == ax)).clicked() {
                        tool.settings.axis = ax;
                    }
                }
            });
        }

        if theme::checkbox(ui, &mut tool.settings.adaptive_curve, "Adaptive Parting Curve", ACCENT()).changed() {
            tool.preview_dirty = true;
        }
        if tool.settings.adaptive_curve {
            let mut pct = tool.settings.detail_strength * 100.0;
            if theme::slider(ui, "Detail Follow", &mut pct, 0.0..=100.0, |v| format!("{v:.0}%")).changed() {
                tool.settings.detail_strength = (pct / 100.0).clamp(0.0, 1.0);
                tool.preview_dirty = true;
            }
        }

        ui.horizontal(|ui| {
            let bw = theme::row_width(ui, 2, GAP);
            if theme::button(ui, bw, "Auto Surface", Default::default()).clicked() {
                let _ = tool.start_fit(cx, false, false);
            }
            if theme::button(ui, bw, "Smooth Surface", Default::default()).clicked() {
                if let Some(surf) = &mut tool.parting {
                    surf.smooth(3);
                    tool.parting_dirty = true;
                    tool.preview_dirty = true;
                }
            }
        });
    });

    // ---- Block & Quality card
    theme::category(ui, "Block & Quality", MOLD_COLOR, &format!("{:.2} mm", tool.settings.cell_size_mm), false, |ui| {
        if theme::slider(ui, "Side Padding", &mut tool.settings.padding_mm, 3.0..=40.0, |v| format!("{v:.1} mm")).changed() {
            tool.preview_dirty = true;
        }
        if theme::slider(ui, "Floor / Roof", &mut tool.settings.wall_mm, 3.0..=40.0, |v| format!("{v:.1} mm")).changed() {
            tool.preview_dirty = true;
        }
        theme::slider(ui, "Final Cell Size", &mut tool.settings.cell_size_mm, 0.10..=1.0, |v| format!("{v:.2} mm"));
        theme::slider(ui, "Preview Cell Size", &mut tool.settings.preview_cell_size_mm, 0.30..=1.5, |v| format!("{v:.2} mm"));
        theme::checkbox(ui, &mut tool.settings.polish, "Polish Cavity (Taubin)", ACCENT());
    });

    // ---- Registration card
    theme::category(ui, "Registration", MOLD_COLOR, tool.settings.pin_style.label(), false, |ui| {
        theme::checkbox(ui, &mut tool.settings.pins, "Enable Registration", ACCENT());
        if tool.settings.pins {
            ui.horizontal(|ui| {
                let bw = theme::row_width(ui, 3, GAP);
                for st in [PinStyle::Pyramid, PinStyle::Printed, PinStyle::Dowel] {
                    if theme::button(ui, bw, st.label(), lit(tool.settings.pin_style == st)).clicked() {
                        tool.settings.pin_style = st;
                        tool.preview_dirty = true;
                    }
                }
            });
            match tool.settings.pin_style {
                PinStyle::Pyramid => {
                    theme::slider(ui, "Key Base", &mut tool.settings.key_base_mm, 3.0..=20.0, |v| format!("{v:.1} mm"));
                    theme::slider(ui, "Key Height", &mut tool.settings.key_h_mm, 1.0..=10.0, |v| format!("{v:.1} mm"));
                    theme::slider(ui, "Clearance", &mut tool.settings.key_clr_mm, 0.05..=0.8, |v| format!("{v:.2} mm"));
                }
                PinStyle::Printed => {
                    theme::slider(ui, "Pin Radius", &mut tool.settings.pin_radius_mm, 1.0..=10.0, |v| format!("{v:.1} mm"));
                    theme::slider(ui, "Pin Height", &mut tool.settings.pin_height_mm, 2.0..=15.0, |v| format!("{v:.1} mm"));
                    theme::slider(ui, "Clearance", &mut tool.settings.pin_clearance_mm, 0.05..=0.8, |v| format!("{v:.2} mm"));
                }
                PinStyle::Dowel => {
                    theme::slider(ui, "Dowel Dia", &mut tool.settings.dowel_d_mm, 2.0..=12.7, |v| format!("{v:.2} mm"));
                    theme::slider(ui, "Press (+mm)", &mut tool.settings.dowel_press_mm, -0.3..=0.3, |v| format!("{v:+.2} mm"));
                    theme::slider(ui, "Slip (+mm)", &mut tool.settings.dowel_slip_mm, -0.2..=0.5, |v| format!("{v:+.2} mm"));
                    theme::checkbox(ui, &mut tool.settings.dowel_vent, "Knock-Out Hole", ACCENT());
                    let w = ui.available_width();
                    if theme::button(ui, w, "Build Dowel Fit Test Coupon", Default::default()).clicked() {
                        tool.start_dowel_fit_test(cx);
                    }
                }
            }
        }
    });

    // ---- Channels & Array Feed card
    theme::category(
        ui,
        "Channels & Array Feed",
        MOLD_COLOR,
        &format!("{} custom", tool.channels.len()),
        false,
        |ui| {
            ui.horizontal(|ui| {
                let bw = theme::row_width(ui, 3, GAP);
                for vs in [VentStyle::Round, VentStyle::Slot, VentStyle::Square] {
                    if theme::button(ui, bw, vs.label(), lit(tool.settings.vent_style == vs)).clicked() {
                        tool.settings.vent_style = vs;
                        tool.preview_dirty = true;
                    }
                }
            });
            theme::checkbox(ui, &mut tool.settings.sprue, "Auto Pour Sprue", ACCENT());
            theme::checkbox(ui, &mut tool.settings.vent_far, "Auto Far Vent", ACCENT());
            theme::slider(ui, "Sprue Dia", &mut tool.settings.sprue_d_mm, 2.0..=25.0, |v| format!("{v:.1} mm"));
            theme::slider(ui, "Vent Dia", &mut tool.settings.vent_d_mm, 0.3..=5.0, |v| format!("{v:.2} mm"));
            if tool.settings.vent_style == VentStyle::Slot {
                theme::slider(ui, "Slot Width", &mut tool.settings.slot_width_mm, 0.5..=8.0, |v| format!("{v:.1} mm"));
                theme::slider(ui, "Land Depth", &mut tool.settings.land_depth_mm, 0.1..=1.0, |v| format!("{v:.2} mm"));
                theme::slider(ui, "Relief Depth", &mut tool.settings.relief_depth_mm, 0.2..=3.0, |v| format!("{v:.2} mm"));
            }
            ui.horizontal(|ui| {
                let bw = theme::row_width(ui, 2, GAP);
                if theme::button(ui, bw, "Sprue +End", lit(tool.settings.sprue_end == SprueEnd::Max)).clicked() {
                    tool.settings.sprue_end = SprueEnd::Max;
                }
                if theme::button(ui, bw, "Sprue -End", lit(tool.settings.sprue_end == SprueEnd::Min)).clicked() {
                    tool.settings.sprue_end = SprueEnd::Min;
                }
            });

            ui.add_space(4.0);
            let mut copies = tool.settings.array_copies as f32;
            if theme::slider(ui, "Array Copies", &mut copies, 2.0..=16.0, |v| format!("{:.0}", v.round())).changed() {
                tool.settings.array_copies = copies.round() as usize;
            }
            theme::slider(ui, "Array Gap", &mut tool.settings.array_gap_mm, 2.0..=30.0, |v| format!("{v:.1} mm"));
            ui.horizontal(|ui| {
                let bw = theme::row_width(ui, 3, GAP);
                for fi in [FeedInlet::End, FeedInlet::SidePos, FeedInlet::SideNeg] {
                    if theme::button(ui, bw, fi.label(), lit(tool.settings.feed_inlet == fi)).clicked() {
                        tool.settings.feed_inlet = fi;
                    }
                }
            });
            let w = ui.available_width();
            if theme::button(ui, w, "Create Multi-Cavity Array", Default::default()).clicked() {
                if let Err(e) = tool.build_array_copies(cx, tool.settings.array_copies, tool.settings.array_gap_mm) {
                    cx.status(&e, false);
                }
            }
            if !tool.channels.is_empty() && theme::button(ui, w, "Clear Custom Channels", Default::default()).clicked() {
                tool.push_channel_undo();
                tool.channels.clear();
                tool.preview_dirty = true;
            }
            if theme::button(ui, w, "Add Hook Slot Wedge", Default::default()).clicked() {
                if let Err(e) = tool.add_hook_wedge(cx, MoldHalf::A, 1.2, 0.5, 1.0) {
                    cx.status(&e, false);
                }
            }
        },
    );
}
