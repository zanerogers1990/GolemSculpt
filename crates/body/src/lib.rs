//! Figure, horn, and face blockouts. The preview and the final mesh use the same proportions.

mod face;
mod figure;
mod horn;
mod panel;
mod settings;
#[cfg(test)]
mod tests;

use egui::Color32;
use glam::{Mat3, Mat4, Quat, Vec3};
use sculpt_geom::{Aabb, TriMesh};
use sculpt_toolkit::commands::Setting;
use sculpt_toolkit::{
    Args, Arrival, Button, Command, CommandInfo, Ctx, Draw, Event, Info, Job, Key, Loss, MeshData, NewObject, ObjectId,
    Placement, Preview, Saved, Style, Tool,
};

use figure::Figure;
use horn::{Profile, SIDES};
use settings::{ArmPose, LegPose, Part, Settings, Side};

const CLAY: Color32 = Color32::from_rgb(196, 187, 178);
const FITTINGS: Color32 = Color32::from_rgb(145, 114, 88);
const FACE_CLAY: Color32 = Color32::from_rgb(186, 157, 139);
const PREVIEW_DETAIL: f32 = 125.0;
const BUILD_DETAIL: f32 = 246.0;
const SETTINGS: &[Setting] = &[
    Setting::choice("part", &Part::NAMES, "Which blockout to make."),
    Setting::number("leg_length", "Length of the legs, as a multiple of the starting length."),
    Setting::number("head_width", "Width of the head, as a multiple of the starting width."),
    Setting::number("neck_length", "Length of the neck, as a multiple of the starting length."),
    Setting::number("neck_width", "Width of the neck, as a multiple of the starting width."),
    Setting::flag("mirror_pose", "Set the same pose on both sides."),
    Setting::choice("side", &Side::NAMES, "Which side to edit. Defaults to Right. In a mirrored pose both sides move together."),
    Setting::number("arm_spread", "Raise the arm outward by this many degrees."),
    Setting::number("arm_forward", "Angle the upper arm forward or backward, in degrees."),
    Setting::number("elbow_bend", "Bend the elbow by this many degrees."),
    Setting::number("leg_spread", "Angle the leg outward by this many degrees."),
    Setting::number("leg_forward", "Angle the upper leg forward or backward, in degrees."),
    Setting::number("knee_bend", "Bend the knee by this many degrees."),
    Setting::number("ankle_turn", "Turn the ankle outward for positive angles or inward for negative angles, in degrees."),
    Setting::flag("waist_strap", "Add a separate strap round the waist."),
    Setting::flag("head_horns", "Add a mirrored pair of horns to the head."),
    Setting::flag("head_ears", "Add a mirrored pair of ears to the head."),
    Setting::flag("head_nose", "Add a nose to the head."),
    Setting::choice("ear_side", &Side::NAMES, "Which ear to make in standalone Ear mode."),
    Setting::number("face_scale", "Overall size of a standalone ear or nose, as a multiple of the default."),
    Setting::number("ear_height", "Ear height as a multiple of the default height."),
    Setting::number("ear_width", "Ear width as a multiple of the default width."),
    Setting::number("ear_thickness", "Ear depth as a multiple of the default depth."),
    Setting::number("ear_point", "Amount to extend and sharpen the ear tip, from 0 to 1."),
    Setting::number("ear_tilt", "Angle of the ear silhouette, in degrees."),
    Setting::number("nose_length", "Nose length as a multiple of the default length."),
    Setting::number("nose_width", "Nose width as a multiple of the default width."),
    Setting::number("nose_projection", "How far the nose projects, as a multiple of the default."),
    Setting::number("nose_bridge", "Bridge width as a multiple of the default bridge width."),
    Setting::choice("horn_profile", &Profile::NAMES, "Cross-section preset."),
    Setting::list("profile_radii", "24 radial values around the horn, starting to the right. Each is between 0.25 and 1.45."),
    Setting::number("horn_length", "Horn length, 0.12 to 0.85."),
    Setting::number("horn_bend", "How far the horn curves, in degrees from -35 to 150."),
];
const COMMANDS: &[CommandInfo] = &[
    CommandInfo::new("settings", "Read or change the character, horn, and face blockout settings.", SETTINGS),
    CommandInfo::new("create", "Build the current blockout as sculptable geometry and open Brush.", &[]),
];

type Parts = Vec<(&'static str, TriMesh)>;

struct Built {
    parts: Vec<(&'static str, MeshData)>,
    bounds: Aabb,
    triangles: usize,
}

#[derive(Default)]
struct BodyTool {
    settings: Settings,
    last_built: Settings,
    origin: Option<Vec3>,
    shown: Vec<(&'static str, Preview)>,
    shown_settings: Option<Settings>,
    preview: Option<(Settings, Job<Parts>)>,
    build: Option<(Settings, Job<Built>)>,
    preview_error: Option<String>,
    undo: Vec<Settings>,
    redo: Vec<Settings>,
    edited_at: Option<f64>,
    profile_point: Option<usize>,
    pose_side: Side,
    show_ankle_guides: bool,
}

pub fn tool() -> Box<dyn Tool> {
    Box::new(BodyTool::default())
}

fn horns(settings: Settings, figure: &Figure) -> Parts {
    if !(settings.part.has_head() && settings.head_horns) {
        return Vec::new();
    }
    let right = settings.horn.mesh(figure.crown, settings.head_size);
    let mut left = right.clone();
    left.transform(&Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)));
    vec![("Left Horn", left), ("Right Horn", right)]
}

fn geometry(s: Settings, detail: f32, cancelled: &(impl Fn() -> bool + Sync)) -> Result<Parts, String> {
    if s.part == Part::Horn {
        return Ok(vec![("Horn", s.horn.mesh(Vec3::ZERO, 1.0))]);
    }
    if s.part.is_face_shape() {
        if cancelled() {
            return Err("Cancelled.".into());
        }
        return Ok(vec![face::standalone(s).mesh(detail)?]);
    }
    let figure = Figure::new(s);
    let mut parts = vec![(s.part.name(), figure.mesh(detail, cancelled)?)];
    if s.part.has_torso() && s.waist_strap {
        parts.push(("Waist Strap", figure.belt(s.strap_width)));
    }
    parts.extend(horns(s, &figure));
    for feature in face::attached(s, &figure) {
        if cancelled() {
            return Err("Cancelled.".into());
        }
        parts.push(feature.mesh(detail)?);
    }
    for (_, mesh) in &mut parts {
        mesh.positions.iter_mut().for_each(|p| *p *= s.scale);
    }
    Ok(parts)
}

impl BodyTool {
    fn local_bounds(&self) -> Aabb {
        let s = self.settings;
        if s.part == Part::Horn {
            return s.horn.mesh(Vec3::ZERO, 1.0).bounds();
        }
        if s.part.is_face_shape() {
            return face::standalone(s).bounds();
        }
        let figure = Figure::new(s);
        let mut bounds = horns(s, &figure).iter().fold(figure.bounds, |bounds, (_, mesh)| Aabb::union(bounds, mesh.bounds()));
        for feature in face::attached(s, &figure) {
            bounds = Aabb::union(bounds, feature.bounds());
        }
        bounds.min *= s.scale;
        bounds.max *= s.scale;
        bounds
    }

    fn place(&mut self, cx: &mut Ctx) {
        if self.origin.is_some() {
            return;
        }
        let bounds = self.local_bounds();
        let scene = Self::scene_bounds(cx);
        let at = if scene.is_empty() {
            Vec3::ZERO
        } else {
            Vec3::new(scene.max.x + 0.15 - bounds.min.x, scene.min.y - bounds.min.y, scene.center().z)
        };
        self.origin = Some(at);
        cx.frame_view(Aabb::new(bounds.min + at, bounds.max + at));
    }

    fn frame_preview(&self, cx: &mut Ctx) {
        cx.frame_view(face::transformed_bounds(self.local_bounds(), self.placement_for(self.settings).matrix()));
    }

    fn scene_bounds(cx: &Ctx) -> Aabb {
        cx.scene().objects().into_iter().fold(Aabb::EMPTY, |bounds, id| {
            if cx.scene().info(id).is_some_and(|object| object.visible) {
                Aabb::union(bounds, cx.scene().bounds(id))
            } else {
                bounds
            }
        })
    }

    fn placement_for(&self, s: Settings) -> Placement {
        s.face_placement.filter(|_| s.part.is_face_shape())
            .unwrap_or_else(|| Placement::at(self.origin.unwrap_or_default()))
    }

    fn seat_face_shape(&mut self, cx: &mut Ctx) -> bool {
        if !self.settings.part.is_face_shape() || self.build.is_some() {
            return false;
        }
        let Some(hit) = cx.pick(cx.pointer) else { return false };
        let forward = hit.normal.normalize_or_zero();
        if forward == Vec3::ZERO {
            return false;
        }
        let up = if forward.y.abs() > 0.98 { Vec3::Z } else { Vec3::Y };
        let right = up.cross(forward).normalize();
        let rotation = Quat::from_mat3(&Mat3::from_cols(right, forward.cross(right), forward));
        let before = self.settings;
        self.settings.face_placement = Some(Placement { rotation, ..Placement::at(hit.position) });
        self.edited(before, cx, false);
        true
    }

    fn draw_ankle_guides(&self, s: Settings, cx: &Ctx, draw: &mut Draw) {
        let at = self.origin.unwrap_or_default();
        let color = sculpt_toolkit::theme::ACCENT();
        for (ankle, direction) in figure::ankle_guides(s) {
            let start = at + ankle * s.scale;
            let tip = start + direction * (0.145 * s.scale);
            let back = tip - direction * (0.035 * s.scale);
            let across = Vec3::Y.cross(direction) * (0.022 * s.scale);
            draw.overlay.line_3d(&cx.view, start, tip, 2.0, color);
            draw.overlay.polyline_3d(&cx.view, &[back + across, tip, back - across], 2.0, color);
        }
    }

    fn edited(&mut self, before: Settings, cx: &mut Ctx, continuous: bool) {
        if self.settings.part != before.part {
            self.settings.face_placement = None;
        }
        if before == self.settings {
            return;
        }
        if !continuous || self.edited_at.is_none_or(|time| cx.time - time >= 0.55) {
            self.undo.push(before);
            if self.undo.len() > 64 {
                self.undo.remove(0);
            }
        }
        self.edited_at = continuous.then_some(cx.time);
        self.redo.clear();
        self.preview_error = None;
        if self.settings.part != before.part || self.settings.head_horns != before.head_horns {
            self.frame_preview(cx);
        }
        cx.repaint();
    }

    fn step(&mut self, cx: &mut Ctx, redo: bool) -> bool {
        if self.build.is_some() {
            return true;
        }
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some(settings) = from.pop() else { return false };
        let old = std::mem::replace(&mut self.settings, settings);
        to.push(old);
        self.edited_at = None;
        self.preview_error = None;
        if old.part != settings.part || old.head_horns != settings.head_horns {
            self.frame_preview(cx);
        }
        cx.repaint();
        true
    }

    fn refresh_preview(&mut self, cx: &mut Ctx) {
        if let Some((settings, result)) = self.preview.as_mut().and_then(|(s, job)| job.poll().map(|r| (*s, r))) {
            self.preview = None;
            if settings == self.settings {
                match result {
                    Ok(parts) => {
                        self.shown = parts.into_iter().map(|(name, mesh)| (name, Preview::from_mesh(mesh))).collect();
                        self.shown_settings = Some(settings);
                    }
                    Err(error) => self.preview_error = Some(error),
                }
            }
        }
        if self.preview.is_none() && self.shown_settings != Some(self.settings) && self.preview_error.is_none() {
            let settings = self.settings;
            let job = cx.spawn("Blockout preview", move |job| geometry(settings, PREVIEW_DETAIL, &|| job.cancelled()));
            self.preview = Some((settings, job));
        }
    }

    fn create(&mut self, cx: &mut Ctx) {
        if self.build.is_some() {
            return;
        }
        self.place(cx);
        self.preview = None;
        let settings = self.settings;
        self.build = Some((settings, cx.spawn("Create Blockout", move |job| {
            job.progress("Shaping");
            let geometry = geometry(settings, BUILD_DETAIL, &|| job.cancelled())?;
            job.progress("Preparing to sculpt");
            let mut bounds = Aabb::EMPTY;
            let mut triangles = 0;
            let mut parts = Vec::new();
            for (name, mesh) in geometry {
                if job.cancelled() {
                    return Err("Cancelled.".to_owned());
                }
                bounds = Aabb::union(bounds, mesh.bounds());
                triangles += mesh.triangle_count();
                parts.push((name, job.bake(mesh, None)));
            }
            Ok(Built { parts, bounds, triangles })
        })));
    }

    fn land(&mut self, cx: &mut Ctx, settings: Settings, built: Built) -> Result<String, String> {
        let placement = self.placement_for(settings);
        let commands = built.parts.into_iter().enumerate().map(|(index, (name, mesh))| {
            let object = NewObject::new(name, mesh).placed(placement);
            Command::Add(if index == 0 { object } else { object.unselected() })
        }).collect();
        let receipt = cx.commit("Create Blockout", commands);
        if receipt.added.is_empty() {
            return Err("The blockout could not be added to the scene.".into());
        }
        if settings.part.is_figure() || settings.part == Part::Nose {
            cx.set_mirror([settings.symmetrical(), false, false]);
        }
        let text = format!(
            "Created {} ({} tris). Undo removes the blockout.",
            settings.part.name(),
            sculpt_toolkit::theme::count(built.triangles),
        );
        cx.status(&text, true);
        if cx.active && settings.face_placement.is_none() {
            cx.frame_view(face::transformed_bounds(built.bounds, placement.matrix()));
        }
        self.settings.face_placement = None;
        self.last_built = self.settings;
        self.origin = None;
        self.undo.clear();
        self.redo.clear();
        self.edited_at = None;
        cx.finish();
        Ok(text)
    }
}

impl Tool for BodyTool {
    fn info(&self) -> Info {
        Info {
            id: "body",
            name: "Body Builder",
            icon: "tool_sspheres",
            tip: "Block out a character or make adjustable horns, ears, and noses.",
            hotkey: None,
        }
    }

    fn enter(&mut self, cx: &mut Ctx) {
        self.place(cx);
        cx.status("Choose what to build and adjust its proportions.", true);
    }

    fn leave(&mut self, _cx: &mut Ctx) {
        self.preview = None;
        self.profile_point = None;
    }

    fn frame(&mut self, cx: &mut Ctx, draw: &mut Draw) {
        if let Some((settings, result)) = self.build.as_mut().and_then(|(s, job)| job.poll().map(|r| (*s, r))) {
            self.build = None;
            if let Err(error) = result.and_then(|built| self.land(cx, settings, built)) {
                cx.status(error, false);
            } else {
                return;
            }
        }
        if !cx.active {
            return;
        }
        if self.build.is_none() {
            self.refresh_preview(cx);
        }
        if let Some(shown) = self.shown_settings.filter(|s| s.part == self.settings.part) {
            let matrix = self.placement_for(self.settings).matrix();
            for (index, (name, preview)) in self.shown.iter().enumerate() {
                let color = match (index, *name) {
                    (0, _) => CLAY,
                    (_, "Left Ear" | "Right Ear" | "Nose") => FACE_CLAY,
                    _ => FITTINGS,
                };
                draw.instances(preview, Style::solid(color), &[matrix]);
            }
            if shown.part.has_legs() && self.show_ankle_guides {
                self.draw_ankle_guides(shown, cx, draw);
            }
        }
    }

    fn panel(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        self.show_panel(ui, cx);
    }

    fn input(&mut self, cx: &mut Ctx, event: Event) -> bool {
        match event {
            Event::KeyDown(Key::Enter) => {
                self.create(cx);
                true
            }
            Event::KeyDown(Key::Escape) if self.build.is_some() => {
                self.build = None;
                cx.status("Blockout build cancelled.", true);
                true
            }
            Event::Click(Button::Left) => self.seat_face_shape(cx),
            Event::Undo => self.step(cx, false),
            Event::Redo => self.step(cx, true),
            _ => false,
        }
    }

    fn can_undo(&self, redo: bool) -> bool {
        self.build.is_none() && if redo { !self.redo.is_empty() } else { !self.undo.is_empty() }
    }

    fn scaffold_at_risk(&self, loss: Loss) -> Option<String> {
        (loss == Loss::Closing && self.last_built != self.settings).then(|| "an adjustable blockout (Create Mesh first)".into())
    }

    fn load_objects(&mut self, _objects: Vec<(ObjectId, Saved)>, arrival: Arrival) {
        if arrival == Arrival::Replaced {
            self.origin = None;
            self.settings.face_placement = None;
            self.build = None;
            self.preview = None;
            self.undo.clear();
            self.redo.clear();
            self.edited_at = None;
        }
    }

    fn commands(&self) -> &'static [CommandInfo] {
        COMMANDS
    }

    fn command(&mut self, cx: &mut Ctx, name: &str, args: &Saved) -> Option<Result<String, String>> {
        match name {
            "settings" => Some(self.configure(cx, Args(args))),
            "create" => {
                self.create(cx);
                let (settings, job) = self.build.take()?;
                Some(job.wait().and_then(|built| self.land(cx, settings, built)))
            }
            _ => None,
        }
    }
}

impl BodyTool {
    fn configure(&mut self, cx: &mut Ctx, args: Args<'_>) -> Result<String, String> {
        let before = self.settings;
        let mut s = before;
        if let Some(profile) = args.get("profile_radii") {
            let radii = profile.array::<SIDES>().ok_or("Give 24 numbers for profile_radii.")?;
            if radii.iter().any(|value| !(0.25..=1.45).contains(value)) {
                return Err("Profile radii must be between 0.25 and 1.45.".into());
            }
            s.horn.profile = radii;
        } else if let Some(name) = args.text("horn_profile") {
            let preset = Profile::ALL.into_iter().find(|preset| preset.name().eq_ignore_ascii_case(name)).ok_or("Unknown horn profile.")?;
            s.horn.profile = preset.radii();
        }
        if let Some(name) = args.text("part") {
            s.part = Part::ALL.into_iter().find(|part| part.name().eq_ignore_ascii_case(name)).ok_or("Unknown blockout part.")?;
        }
        let number = |key, value, min, max| args.number(key).filter(|n| n.is_finite()).map_or(value, |n| n.clamp(min, max));
        s.leg_length = number("leg_length", s.leg_length, 0.70, 1.35);
        s.head_width = number("head_width", s.head_width, 0.70, 1.40);
        s.neck_length = number("neck_length", s.neck_length, 0.65, 1.65);
        s.neck_width = number("neck_width", s.neck_width, 0.68, 1.35);
        s.horn.length = number("horn_length", s.horn.length, 0.12, 0.85);
        s.horn.bend = number("horn_bend", s.horn.bend, -35.0, 150.0);
        s.waist_strap = args.flag("waist_strap").unwrap_or(s.waist_strap);
        s.head_horns = args.flag("head_horns").unwrap_or(s.head_horns);
        s.head_ears = args.flag("head_ears").unwrap_or(s.head_ears);
        s.head_nose = args.flag("head_nose").unwrap_or(s.head_nose);
        if let Some(name) = args.text("ear_side") {
            s.ear_side = Side::ALL.into_iter().find(|side| side.name().eq_ignore_ascii_case(name)).ok_or("Unknown ear side.")?;
        }
        s.face_scale = number("face_scale", s.face_scale, 0.3, 3.5);
        s.ear.height = number("ear_height", s.ear.height, 0.65, 1.70);
        s.ear.width = number("ear_width", s.ear.width, 0.65, 1.65);
        s.ear.thickness = number("ear_thickness", s.ear.thickness, 0.55, 1.60);
        s.ear.point = number("ear_point", s.ear.point, 0.0, 1.0);
        s.ear.tilt = number("ear_tilt", s.ear.tilt, -35.0, 35.0);
        s.nose.length = number("nose_length", s.nose.length, 0.60, 1.60);
        s.nose.width = number("nose_width", s.nose.width, 0.60, 1.65);
        s.nose.projection = number("nose_projection", s.nose.projection, 0.50, 1.85);
        s.nose.bridge = number("nose_bridge", s.nose.bridge, 0.60, 1.60);
        let side = if args.text("side").is_some_and(|side| side.eq_ignore_ascii_case("Left")) { Side::Left } else { Side::Right };
        s.set_mirror_pose(side, args.flag("mirror_pose").unwrap_or(s.mirror_pose));
        let angle = |key, value, range: std::ops::RangeInclusive<f32>| number(key, value, *range.start(), *range.end());
        let mut pose = s.pose(side);
        pose.arm.spread = angle("arm_spread", pose.arm.spread, ArmPose::SPREAD);
        pose.arm.forward = angle("arm_forward", pose.arm.forward, ArmPose::FORWARD);
        pose.arm.elbow = angle("elbow_bend", pose.arm.elbow, ArmPose::ELBOW);
        pose.leg.spread = angle("leg_spread", pose.leg.spread, LegPose::SPREAD);
        pose.leg.forward = angle("leg_forward", pose.leg.forward, LegPose::FORWARD);
        pose.leg.knee = angle("knee_bend", pose.leg.knee, LegPose::KNEE);
        pose.leg.ankle = angle("ankle_turn", pose.leg.ankle, LegPose::ANKLE);
        s.set_pose(side, pose);
        if self.build.is_some() && s != before {
            return Err("Wait for the current blockout to finish.".into());
        }
        self.settings = s;
        self.edited(before, cx, false);
        let face = format!(
            "Ear height {:.2}×, width {:.2}×, thickness {:.2}×, point {:.0}%, and tilt {:.0}°. Nose length {:.2}×, width {:.2}×, projection {:.2}×, and bridge width {:.2}×.",
            s.ear.height, s.ear.width, s.ear.thickness, s.ear.point * 100.0, s.ear.tilt,
            s.nose.length, s.nose.width, s.nose.projection, s.nose.bridge,
        );
        if s.part.is_face_shape() {
            return Ok(format!("{} at {:.2}× overall size. {face}", if s.part == Part::Ear { s.ear_side.name().to_owned() + " Ear" } else { "Nose".into() }, s.face_scale));
        }
        Ok(format!(
            "{}. Leg length {:.2}×. Head width {:.2}×. Neck length {:.2}× and width {:.2}×. Waist strap {}. Head horns {}. Head ears {}. Head nose {}. Horn length {:.2}. Bend {:.0}°. {} pose: arm spread {:.0}°, arm forward {:.0}°, elbow bend {:.0}°, leg spread {:.0}°, leg forward {:.0}°, knee bend {:.0}°, ankle turn {:.0}°. {face}",
            s.part.name(), s.leg_length, s.head_width, s.neck_length, s.neck_width,
            if s.waist_strap { "on" } else { "off" }, if s.head_horns { "on" } else { "off" },
            if s.head_ears { "on" } else { "off" }, if s.head_nose { "on" } else { "off" }, s.horn.length, s.horn.bend,
            if s.mirror_pose { "Mirrored" } else { side.name() }, pose.arm.spread, pose.arm.forward, pose.arm.elbow,
            pose.leg.spread, pose.leg.forward, pose.leg.knee, pose.leg.ankle,
        ))
    }
}
