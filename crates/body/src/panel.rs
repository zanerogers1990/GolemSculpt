use egui::{Color32, Sense, Stroke, Ui, vec2};
use sculpt_toolkit::Ctx;
use sculpt_toolkit::theme::{self, ACCENT, ButtonStyle};

use crate::BodyTool;
use crate::face::{Ear, Nose};
use crate::horn::{self, Horn, Profile, SIDES};
use crate::settings::{ArmPose, LegPose, Part, Settings, Side};

const CARD: Color32 = Color32::from_rgb(237, 170, 102);

impl BodyTool {
    pub(crate) fn show_panel(&mut self, ui: &mut Ui, cx: &mut Ctx) {
        let before = self.settings;
        let part = before.part;
        theme::category_as(ui, "Body Builder", "Blockout", CARD, part.name(), true, |ui| {
            ui.add_enabled_ui(self.build.is_none(), |ui| {
                for row in [&Part::ALL[..3], &Part::ALL[3..]] {
                    ui.horizontal(|ui| {
                        let width = theme::row_width(ui, row.len(), 6.0);
                        for &part in row {
                            let style = ButtonStyle { active: (part == self.settings.part).then_some(ACCENT()), ..Default::default() };
                            if theme::button(ui, width, part.name(), style).clicked() {
                                self.settings.part = part;
                            }
                        }
                    });
                }
                let style = ButtonStyle { active: Some(ACCENT()), badge: "Enter", ..Default::default() };
                let create = theme::button(ui, ui.available_width(), "Create Mesh", style);
                if theme::tip(create, cx.tips, "Add the blockout to the scene as sculptable geometry and return to Brush.").clicked() {
                    self.create(cx);
                }
                ui.horizontal(|ui| {
                    let width = theme::row_width(ui, 2, 6.0);
                    if theme::button(ui, width, "Frame Preview", ButtonStyle::default()).clicked() {
                        self.frame_preview(cx);
                    }
                    if theme::button(ui, width, "Reset Sliders", ButtonStyle::default()).clicked() {
                        self.settings = Settings {
                            part: self.settings.part,
                            face_placement: self.settings.face_placement,
                            ..Settings::default()
                        };
                    }
                });
                if self.settings.part.has_head() || self.settings.part.has_torso() {
                    ui.horizontal_wrapped(|ui| {
                        if self.settings.part.has_head() {
                            theme::checkbox(ui, &mut self.settings.head_horns, "Add Horns", ACCENT());
                        }
                        if self.settings.part.has_torso() {
                            theme::checkbox(ui, &mut self.settings.waist_strap, "Add Waist Strap", ACCENT());
                        }
                    });
                }
                if self.settings.part.has_head() {
                    ui.horizontal_wrapped(|ui| {
                        theme::checkbox(ui, &mut self.settings.head_ears, "Add Ears", ACCENT());
                        theme::checkbox(ui, &mut self.settings.head_nose, "Add Nose", ACCENT());
                    });
                }
                if self.settings.part.is_face_shape() {
                    theme::hint(ui, "Click a surface to place the shape, then create the mesh.");
                    let bounds = cx.scene().bounds(cx.scene().active());
                    if !bounds.is_empty() && theme::button(ui, ui.available_width(), "Frame Target", ButtonStyle::default()).clicked() {
                        cx.frame_view(bounds);
                    }
                }
            });
            if let Some((_, job)) = &self.build {
                theme::line(ui, &job.progress(), theme::OK);
                if theme::button(ui, ui.available_width(), "Cancel Build", ButtonStyle::default()).clicked() {
                    self.build = None;
                    cx.status("Blockout build cancelled.", true);
                }
            } else if let Some(error) = &self.preview_error {
                theme::line(ui, error, theme::ERROR);
            }
            if sculpt_toolkit::floating::is_floating(ui.ctx(), "Body Builder")
                && theme::button(ui, ui.available_width(), "Back to Brush", ButtonStyle::default()).clicked()
            {
                cx.finish();
            }
        });

        let s = &mut self.settings;
        let part = s.part;
        ui.add_enabled_ui(self.build.is_none(), |ui| {
            if part == Part::Ear || part.has_head() && s.head_ears {
                theme::category(ui, "Ear Shape", CARD, "", true, |ui| {
                    if part == Part::Ear {
                        ui.horizontal(|ui| {
                            let width = theme::row_width(ui, 2, 6.0);
                            for side in Side::ALL {
                                let style = ButtonStyle { active: (s.ear_side == side).then_some(ACCENT()), ..Default::default() };
                                if theme::button(ui, width, side.name(), style).clicked() {
                                    s.ear_side = side;
                                }
                            }
                        });
                        proportion(ui, "Overall Size", &mut s.face_scale, 0.3, 3.5);
                    }
                    ear_sliders(ui, &mut s.ear);
                });
            }
            if part == Part::Nose || part.has_head() && s.head_nose {
                theme::category(ui, "Nose Shape", CARD, "", true, |ui| {
                    if part == Part::Nose {
                        proportion(ui, "Overall Size", &mut s.face_scale, 0.3, 3.5);
                    }
                    nose_sliders(ui, &mut s.nose);
                });
            }
            if part.has_legs() {
                let summary = if s.mirror_pose { "Mirrored" } else { self.pose_side.name() };
                theme::category(ui, "Pose", CARD, summary, false, |ui| {
                    let mut mirrored = s.mirror_pose;
                    theme::checkbox(ui, &mut mirrored, "Mirror Pose", ACCENT());
                    s.set_mirror_pose(self.pose_side, mirrored);
                    if !mirrored {
                        ui.horizontal(|ui| {
                            let width = theme::row_width(ui, 2, 6.0);
                            for side in Side::ALL {
                                let style = ButtonStyle { active: (self.pose_side == side).then_some(ACCENT()), ..Default::default() };
                                if theme::button(ui, width, side.name(), style).clicked() {
                                    self.pose_side = side;
                                }
                            }
                        });
                    }
                    let mut pose = s.pose(self.pose_side);
                    if part == Part::FullBody {
                        theme::slider(ui, "Arm Spread", &mut pose.arm.spread, ArmPose::SPREAD, degrees);
                        theme::slider(ui, "Arm Forward", &mut pose.arm.forward, ArmPose::FORWARD, degrees);
                        theme::slider(ui, "Elbow Bend", &mut pose.arm.elbow, ArmPose::ELBOW, degrees);
                    }
                    theme::slider(ui, "Leg Spread", &mut pose.leg.spread, LegPose::SPREAD, degrees);
                    theme::slider(ui, "Leg Forward", &mut pose.leg.forward, LegPose::FORWARD, degrees);
                    theme::slider(ui, "Knee Bend", &mut pose.leg.knee, LegPose::KNEE, degrees);
                    let turn = theme::slider(ui, "Ankle Turn", &mut pose.leg.ankle, LegPose::ANKLE, degrees);
                    self.show_ankle_guides |= turn.changed();
                    theme::tip(turn, cx.tips, "Positive angles turn the ankle outward. Use the guide arrows to line up a foot later.");
                    theme::checkbox(ui, &mut self.show_ankle_guides, "Ankle Guides", ACCENT());
                    s.set_pose(self.pose_side, pose);
                });
            }
            if part.is_figure() {
                let title = match part {
                    Part::Head => "Head Proportions",
                    Part::Legs => "Leg Proportions",
                    _ => "Proportions",
                };
                theme::category(ui, title, CARD, "", true, |ui| {
                    if part.has_torso() || part.has_legs() {
                        ui.horizontal(|ui| {
                            let width = theme::row_width(ui, 3, 6.0);
                            for (label, build) in [("Lean", -1.0), ("Neutral", 0.0), ("Heavy", 1.0)] {
                                if theme::button(ui, width, label, ButtonStyle::default()).clicked() {
                                    s.shoulders = 1.0 + build * 0.23;
                                    s.waist = 1.0 + build * 0.21;
                                    s.hips = 1.0 + build * 0.15;
                                    s.depth = 1.0 + build * 0.19;
                                    s.arm_thickness = 1.0 + build * 0.24;
                                    s.leg_thickness = 1.0 + build * 0.19;
                                }
                            }
                        });
                    }
                    proportion(ui, "Overall Size", &mut s.scale, 0.4, 2.0);
                    if part.has_torso() {
                        proportion(ui, "Torso Length", &mut s.torso_length, 0.75, 1.35);
                        proportion(ui, "Shoulder Width", &mut s.shoulders, 0.76, 1.40);
                        proportion(ui, "Waist Width", &mut s.waist, 0.73, 1.35);
                        proportion(ui, "Torso Depth", &mut s.depth, 0.74, 1.38);
                    }
                    if part.has_torso() || part.has_legs() {
                        proportion(ui, "Hip Width", &mut s.hips, 0.76, 1.39);
                    }
                    if part == Part::Head {
                        head_proportions(ui, s);
                    }
                    if part == Part::Legs {
                        leg_proportions(ui, s);
                    }
                });
            }
            if part == Part::FullBody {
                theme::category(ui, "Arms", CARD, "", false, |ui| {
                    proportion(ui, "Arm Length", &mut s.arm_length, 0.70, 1.35);
                    proportion(ui, "Arm Thickness", &mut s.arm_thickness, 0.72, 1.40);
                });
                theme::category(ui, "Legs", CARD, "", false, |ui| leg_proportions(ui, s));
                theme::category(ui, "Head & Neck", CARD, "", false, |ui| head_proportions(ui, s));
            }
            if part.has_torso() && s.waist_strap {
                theme::category(ui, "Waist Strap", CARD, "", true, |ui| {
                    proportion(ui, "Strap Width", &mut s.strap_width, 0.52, 1.60);
                });
            }
            if part == Part::Horn || part.has_head() && s.head_horns {
                theme::category(ui, "Horn Profile", CARD, "", true, |ui| {
                    horn_panel(ui, &mut s.horn, &mut self.profile_point);
                });
            }
        });
        self.edited(before, cx, ui.input(|i| i.pointer.any_down()));
    }
}

fn percent(value: f32) -> String {
    format!("{:.0}%", value * 100.0)
}

fn degrees(value: f32) -> String {
    format!("{value:.0}°")
}

fn proportion(ui: &mut Ui, label: &str, value: &mut f32, min: f32, max: f32) {
    theme::slider(ui, label, value, min..=max, percent);
}

fn leg_proportions(ui: &mut Ui, settings: &mut Settings) {
    proportion(ui, "Leg Length", &mut settings.leg_length, 0.70, 1.35);
    proportion(ui, "Leg Thickness", &mut settings.leg_thickness, 0.72, 1.36);
}

fn head_proportions(ui: &mut Ui, settings: &mut Settings) {
    proportion(ui, "Head Size", &mut settings.head_size, 0.73, 1.40);
    proportion(ui, "Head Width", &mut settings.head_width, 0.70, 1.40);
    proportion(ui, "Head Length", &mut settings.head_length, 0.73, 1.34);
    proportion(ui, "Jaw Width", &mut settings.jaw_width, 0.73, 1.40);
    proportion(ui, "Neck Length", &mut settings.neck_length, 0.65, 1.65);
    proportion(ui, "Neck Width", &mut settings.neck_width, 0.68, 1.35);
}

fn ear_sliders(ui: &mut Ui, ear: &mut Ear) {
    proportion(ui, "Ear Height", &mut ear.height, 0.65, 1.70);
    proportion(ui, "Ear Width", &mut ear.width, 0.65, 1.65);
    proportion(ui, "Ear Thickness", &mut ear.thickness, 0.55, 1.60);
    theme::slider(ui, "Pointed Tip", &mut ear.point, 0.0..=1.0, percent);
    theme::slider(ui, "Ear Tilt", &mut ear.tilt, -35.0..=35.0, degrees);
}

fn nose_sliders(ui: &mut Ui, nose: &mut Nose) {
    proportion(ui, "Nose Length", &mut nose.length, 0.60, 1.60);
    proportion(ui, "Nose Width", &mut nose.width, 0.60, 1.65);
    proportion(ui, "Projection", &mut nose.projection, 0.50, 1.85);
    proportion(ui, "Bridge Width", &mut nose.bridge, 0.60, 1.60);
}

fn horn_panel(ui: &mut Ui, horn: &mut Horn, point: &mut Option<usize>) {
    for row in Profile::ALL.chunks(2) {
        ui.horizontal(|ui| {
            let width = theme::row_width(ui, 2, 6.0);
            for &preset in row {
                let radii = preset.radii();
                let style = ButtonStyle { active: (horn.profile == radii).then_some(ACCENT()), ..Default::default() };
                if theme::button(ui, width, preset.name(), style).clicked() {
                    horn.profile = radii;
                }
            }
        });
    }
    theme::hint(ui, "Drag the dots inward or outward to shape the cross-section.");
    profile_editor(ui, &mut horn.profile, point);
    theme::slider(ui, "Length", &mut horn.length, 0.12..=0.85, |v| format!("{v:.2}"));
    theme::slider(ui, "Base Width", &mut horn.radius, 0.018..=0.115, |v| format!("{:.3}", v * 2.0));
    let bend_limit = horn.safe_bend();
    theme::slider(ui, "Bend", &mut horn.bend, (-35.0f32).max(-bend_limit)..=150.0f32.min(bend_limit), degrees);
    theme::slider(ui, "Tip Width", &mut horn.tip, 0.025..=1.0, percent);
    theme::slider(ui, "Twist", &mut horn.twist, -360.0..=360.0, degrees);
}

fn profile_editor(ui: &mut Ui, radii: &mut [f32; SIDES], selected: &mut Option<usize>) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 128.0), Sense::drag());
    let center = rect.center();
    let base = rect.width().min(rect.height()) * 0.30;
    let pos = |i, radius| {
        let d = horn::direction(i);
        center + vec2(d.x, -d.y) * (radius * base)
    };
    if response.drag_started() {
        if let Some(press) = ui.input(|i| i.pointer.press_origin()) {
            *selected = (0..SIDES)
                .min_by(|&a, &b| pos(a, radii[a]).distance_sq(press).total_cmp(&pos(b, radii[b]).distance_sq(press)))
                .filter(|&i| pos(i, radii[i]).distance(press) < 15.0);
        }
    }
    if let Some(i) = *selected {
        if let Some(pointer) = response.interact_pointer_pos() {
            let direction = horn::direction(i);
            let delta = (pointer - center) / base;
            radii[i] = (delta.x * direction.x - delta.y * direction.y).clamp(0.25, 1.45);
        }
        if response.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
            *selected = None;
        }
    }

    let p = ui.painter();
    p.rect_filled(rect, 6.0, theme::PANEL());
    let grid = Color32::from_white_alpha(30);
    p.circle_stroke(center, base, Stroke::new(1.0, grid));
    p.line_segment([center - vec2(base * 1.45, 0.0), center + vec2(base * 1.45, 0.0)], Stroke::new(1.0, grid));
    p.line_segment([center - vec2(0.0, base * 1.45), center + vec2(0.0, base * 1.45)], Stroke::new(1.0, grid));
    for i in 0..SIDES {
        p.line_segment([pos(i, radii[i]), pos((i + 1) % SIDES, radii[(i + 1) % SIDES])], Stroke::new(1.8, CARD));
        p.circle_filled(pos(i, radii[i]), if *selected == Some(i) { 4.0 } else { 2.6 }, theme::TEXT());
    }
}
