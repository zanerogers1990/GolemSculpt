//! The left panel while the tool is up: the shape tiles, mirror, radial copies, snapping, edge sizes,
//! detail and Done; the selected shape's settings (how it joins, its own edges, its depth when it
//! presses into the surface, its repeat); and the list of shapes. Every change is a step of the
//! tool's own Ctrl+Z (a slider drag is one step).

use egui::{Align2, Color32, Rect, Sense, Stroke, pos2, vec2};
use glam::Vec3;
use sculpt_geom::units::{self, LengthUnit};
use sculpt_solid::model::{MAX_RADIAL, MAX_REPEAT, MAX_SIDES, MIN_SIDES};
use sculpt_solid::{Join, Kind, Mode, Piece, RepeatKind};
use sculpt_toolkit::theme::{self, ACCENT, ButtonStyle};
use sculpt_toolkit::{Ctx, Placement, SnapSteps};

use crate::shapes::{MAX_DETAIL, MIN_DETAIL, has_round};
use crate::tool::ShapesTool;

/// A sea green, apart from the Lathe's amber, the Tube's blue and the hands' flesh tone.
pub const ACCENT_SHAPES: Color32 = Color32::from_rgb(110, 196, 170);
/// What a cutter's and an overlap's marks are painted in, as their ghosts are; a raise's in green.
const CUT_INK: Color32 = Color32::from_rgb(232, 112, 104);
const OVERLAP_INK: Color32 = Color32::from_rgb(112, 160, 240);
const RAISE_INK: Color32 = Color32::from_rgb(120, 204, 132);
/// The wall a hollow shape gets when Hollow is switched on: a fifth of its thinnest half size.
const DEFAULT_WALL: f32 = 0.2;
/// Tiles across a row.
const TILES_ACROSS: usize = 4;

const SHORTCUTS: &[(&str, &str)] = &[
    ("Tile, then click", "Place a shape (drag to size)"),
    ("Click a shape", "Pick it"),
    ("Drag a shape", "Move it"),
    ("Gizmo", "Move, turn, size"),
    ("S", "Set the picked shape down on the surface"),
    ("Delete", "Delete the picked shape"),
    ("C", "Copy the picked shape"),
    ("Ctrl while dragging", "Snap the other way for that drag"),
    ("Enter", "Done"),
    ("Ctrl+Z / Ctrl+Shift+Z", "Undo / redo a change"),
    ("Drag background", "Orbit"),
];

/// Move steps offered for snapping, in millimetres or inches by the unit in use (as on the Transform
/// card).
const MM_STEPS: [(f32, &str); 4] = [(0.5, "0.5 mm"), (1.0, "1 mm"), (5.0, "5 mm"), (10.0, "10 mm")];
const INCH_STEPS: [(f32, &str); 4] = [(1.0 / 16.0, "1/16\""), (1.0 / 8.0, "1/8\""), (1.0 / 4.0, "1/4\""), (1.0, "1\"")];

/// The icon each tile shows.
pub fn icon_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Ball => "prim_sphere",
        Kind::Box => "prim_cube",
        Kind::Cylinder => "prim_cylinder",
        Kind::Cone => "prim_cone",
        Kind::Capsule => "prim_capsule",
        Kind::Ring => "shape_ring",
        Kind::Wedge => "prim_wedge",
        Kind::Prism => "shape_prism",
        Kind::Tube => "shape_tube",
        Kind::Slot => "shape_slot",
        Kind::Outline => "shape_outline",
        Kind::Turned => "shape_turned",
        Kind::Sculpt => "tool_sculpt",
    }
}

fn tile_tip(kind: Kind) -> &'static str {
    match kind {
        Kind::Ball => "A ball. Click this, then click in the view where it goes; drag to size it.",
        Kind::Box => "A box. Click this, then click in the view where it goes; drag to size it.",
        Kind::Cylinder => "A cylinder. Click this, then click in the view where it goes; drag to size it.",
        Kind::Cone => "A cone. Click this, then click in the view where it goes; drag to size it.",
        Kind::Capsule => "A capsule: a cylinder with round ends. Click this, then click in the view where it goes; drag to size it.",
        Kind::Ring => "A ring. Click this, then click in the view where it goes; drag to size it.",
        Kind::Wedge => "A wedge: a ramp, for armour edges, blades and braces. Click this, then click in the view where it goes; drag to size it.",
        Kind::Prism => "A prism with flat sides (six to start with; choose how many): nuts, bolt heads, gems. Click this, then click in the view where it goes.",
        Kind::Tube => "A pipe, open at both ends: barrels, sleeves, rings with flat sides. Click this, then click in the view where it goes.",
        Kind::Slot => "A long slot with round ends: set it to Cut for vents and rails. Click this, then click in the view where it goes.",
        Kind::Outline => "A flat shape you draw, standing up as tall as you size it: brackets, plates, emblems. Click this, then click in the view where it goes; draw its outline in Selected Shape.",
        Kind::Turned => "A shape turned round its middle, as on a lathe, from a side profile you draw: knobs, bolts, vases, domes. Click this, then click in the view where it goes; draw its profile in Selected Shape.",
        Kind::Sculpt => "A sculpted object's own shape, from Use a Sculpt.",
    }
}

fn mode_tip(mode: Mode) -> &'static str {
    match mode {
        Mode::Add => "Joins the shapes above it.",
        Mode::Cut => "Is taken out of the shapes above it.",
        Mode::Overlap => "Keeps only where it and the shapes above it overlap.",
        Mode::Raise => "Lifts the surface inside this shape by the Depth, following its curve: a raised plate or panel.",
        Mode::Inset => "Sinks the surface inside this shape by the Depth, following its curve: a recessed panel.",
        Mode::Groove => "Cuts a thin groove where this shape's outline crosses the surface: a panel line. Set its Width and Depth.",
    }
}

fn mode_icon(mode: Mode) -> Option<&'static str> {
    match mode {
        Mode::Add => Some("bool_union"),
        Mode::Cut => Some("bool_subtract"),
        Mode::Overlap => Some("bool_intersect"),
        _ => None,
    }
}

fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

/// The text boxes for the selected shape's size and position, and what they showed last.
#[derive(Default)]
pub struct Fields {
    size: [String; 3],
    position: [String; 3],
}

/// A number typed into a box, in the display unit unless it says otherwise; may be below zero.
fn parse_length(text: &str, unit: units::LengthUnit) -> Option<f32> {
    let text = text.trim();
    match text.strip_prefix('-') {
        Some(rest) => units::parse(rest, unit).map(|v| -v),
        None => units::parse(text, unit),
    }
}

/// A caption and three boxes, X, Y and Z. Returns the axis whose box was finished with a new value.
fn three_boxes(ui: &mut egui::Ui, cx: &Ctx, label: &str, texts: &mut [String; 3], shown: [String; 3], help: &str) -> Option<usize> {
    let mut submitted = None;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(56.0, 22.0), Sense::hover());
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, label, theme::font(12.0), theme::TEXT());
        let width = theme::row_width(ui, 3, 6.0) - 12.0;
        for axis in 0..3 {
            let (mark, _) = ui.allocate_exact_size(vec2(8.0, 22.0), Sense::hover());
            ui.painter().text(mark.center(), Align2::CENTER_CENTER, ["X", "Y", "Z"][axis], theme::bold(10.0), theme::AXIS[axis]);
            let r = theme::text_field(ui, &mut texts[axis], width.max(30.0));
            if r.lost_focus() {
                let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
                if !escaped && texts[axis].trim() != shown[axis] {
                    submitted = Some(axis);
                }
            }
            if !r.has_focus() && submitted != Some(axis) {
                texts[axis].clone_from(&shown[axis]);
            }
            theme::tip(r, cx.tips, help);
        }
    });
    submitted
}

/// A caption to the left of a row of equal buttons, one lit; the index of the one clicked.
fn choice_row(ui: &mut egui::Ui, cx: &Ctx, caption: &str, labels: &[&str], lit: Option<usize>, tips: &[&str]) -> Option<usize> {
    let gap = 6.0;
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        if !caption.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(50.0, 28.0), Sense::hover());
            ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, caption, theme::font(12.0), theme::TEXT());
        }
        let width = theme::row_width(ui, labels.len(), gap);
        for (i, label) in labels.iter().enumerate() {
            let style = ButtonStyle { active: (lit == Some(i)).then_some(ACCENT_SHAPES), ..Default::default() };
            let r = theme::button(ui, width, label, style);
            if theme::tip(r, cx.tips, tips.get(i).copied().unwrap_or("")).clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

impl ShapesTool {
    /// Changes the build through the panel. `fresh` makes it a step of its own (a button); otherwise
    /// changes in quick succession are one step (a slider).
    fn panel_edit(&mut self, cx: &Ctx, fresh: bool, change: impl FnOnce(&mut crate::shapes::Shapes, &mut Option<usize>)) {
        let before = self.session.snapshot();
        change(&mut self.session.shapes, &mut self.session.selected);
        self.session.changed(before, cx.time, fresh);
        if self.session.shapes.build.pieces.iter().any(|p| *p != p.sane()) {
            for piece in &mut self.session.shapes.build.pieces {
                *piece = piece.sane();
            }
        }
        self.session.shapes.build.radial = self.session.shapes.build.radial.sane();
    }

    pub(crate) fn show_panel(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        if self.session.sculpted && !self.session.needs_bake() {
            self.warning_card(ui, cx);
        }
        self.main_card(ui, cx);
        if self.session.selected_piece().is_some() {
            self.selected_card(ui, cx);
        }
        if !self.session.shapes.is_empty() {
            self.list_card(ui, cx);
        }
        self.placing_card(ui, cx);
        self.parts_card(ui, cx);
        self.sculpt_card(ui, cx);
        theme::category(ui, "Shape Builder Shortcuts", ACCENT_SHAPES, "", false, |ui| theme::shortcuts(ui, SHORTCUTS));
    }

    fn warning_card(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        let mut forget = false;
        theme::category(ui, "Sculpted Since", theme::ERROR, "", true, |ui| {
            theme::line(
                ui,
                "This object has been sculpted since its shapes were built. Changing a shape rebuilds it from the shapes, and the sculpting is lost (Ctrl+Z brings it back).",
                theme::KEY,
            );
            let r = theme::button(ui, ui.available_width(), "Forget Shapes", ButtonStyle::default());
            forget = theme::tip(r, cx.tips, "Treat this object as plain clay from now on: its shapes are forgotten, and the tool starts a new object.").clicked();
        });
        if forget {
            self.forget_shapes(cx);
        }
    }

    /// A length as the panel shows it: in the world, in the display unit.
    fn show_length(&self, unit: LengthUnit) -> impl Fn(f32) -> String + use<> {
        let space = self.space;
        move |v: f32| units::format(space.length_to_world(v), unit, true)
    }

    /// The longest a depth, a width, a gap or a fixed edge size may be set to on a slider: a third of
    /// the build, or of the piece when the build is empty.
    fn longest(&self, piece: &Piece) -> f32 {
        let bounds = self.session.shapes.build.bounds();
        let size = if bounds.is_empty() { piece.half.max_element() * 2.0 } else { bounds.size().max_element() };
        (size / 3.0).max(piece.half.max_element()).max(1e-3)
    }

    fn main_card(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        let count = self.session.shapes.len();
        let summary = if count == 0 { String::new() } else { format!("{count} shape{}", if count == 1 { "" } else { "s" }) };
        let editing = self.editing_name(cx);
        let mut start_new = false;
        let mut done = false;
        theme::category(ui, "Shape Builder", ACCENT_SHAPES, &summary, true, |ui| {
            let what = match &editing {
                Some(name) => format!("Editing {name}"),
                None => "A new object".to_owned(),
            };
            theme::line(ui, &what, theme::HINT());

            // The tiles: tap one to arm it, tap again to let go.
            let gap = 6.0;
            let width = theme::row_width(ui, TILES_ACROSS, gap);
            for row in Kind::ALL.chunks(TILES_ACROSS) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for &kind in row {
                        let active = (self.armed == Some(kind)).then_some(ACCENT_SHAPES);
                        let r = theme::tile(ui, vec2(width, 50.0), cx.icon(icon_name(kind)), kind.name(), "", active);
                        if theme::tip(r, cx.tips, tile_tip(kind)).clicked() {
                            self.armed = if self.armed == Some(kind) { None } else { Some(kind) };
                        }
                    }
                });
            }
            match &self.note {
                Some((text, ok, _)) => theme::line(ui, text, if *ok { theme::OK } else { theme::ERROR }),
                None => theme::hint(ui, &self.hint(cx)),
            }
            if let Some(error) = &self.look.error {
                theme::line(ui, error, theme::ERROR);
            }

            // Its caption beside it, so the selected shape's settings below stay on screen.
            let mirror = self.session.shapes.build.mirror;
            let lit: Vec<bool> = mirror.to_vec();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let (caption, _) = ui.allocate_exact_size(vec2(50.0, 28.0), Sense::hover());
                ui.painter().text(caption.left_center(), Align2::LEFT_CENTER, "Mirror", theme::font(12.0), theme::TEXT());
                let width = theme::row_width(ui, 3, gap);
                for axis in 0..3 {
                    let style = ButtonStyle { active: lit[axis].then_some(ACCENT_SHAPES), ..Default::default() };
                    let r = theme::button(ui, width, ["X", "Y", "Z"][axis], style);
                    let help = ["Every shape gets a twin on the other side of the object's left-right middle.", "Every shape gets a twin on the other side of the object's up-down middle.", "Every shape gets a twin on the other side of the object's front-back middle."][axis];
                    if theme::tip(r, cx.tips, help).clicked() {
                        self.panel_edit(cx, true, |shapes, _| shapes.build.mirror[axis] = !lit[axis]);
                    }
                }
            });

            // Radial copies: a wheel's spokes, a turbine's blades.
            let radial = self.session.shapes.build.radial;
            let mut copies = radial.count as f32;
            let r = theme::slider(ui, "Radial", &mut copies, 1.0..=MAX_RADIAL as f32, |v| if v.round() <= 1.0 { "Off".to_owned() } else { format!("{:.0}", v.round()) });
            if theme::tip(r, cx.tips, "Every shape is copied this many times round the object's middle, evenly: spokes, blades, the points of a crown. Off is 1.").changed() {
                let n = copies.round().clamp(1.0, MAX_RADIAL as f32) as u8;
                self.panel_edit(cx, false, |shapes, _| shapes.build.radial.count = n);
            }
            if radial.is_on() {
                let tips = ["Round the object's left-right (X) axis.", "Round the object's up-down (Y) axis.", "Round the object's front-back (Z) axis."];
                if let Some(axis) = choice_row(ui, cx, "Round", &["X", "Y", "Z"], Some(radial.axis as usize), &tips) {
                    self.panel_edit(cx, true, |shapes, _| shapes.build.radial.axis = axis as u8);
                }
            }

            // A shell of the whole object: a helmet, a casing, a print that saves resin.
            let bounds = self.session.shapes.build.bounds();
            if !bounds.is_empty() {
                let most = (bounds.size().min_element() * 0.25).max(1e-3);
                let mut wall = self.session.shapes.build.shell.min(most);
                let length = self.show_length(cx.unit);
                let r = theme::slider(ui, "Shell", &mut wall, 0.0..=most, move |v| if v <= 0.0 { "Off".to_owned() } else { length(v) });
                if theme::tip(r, cx.tips, "Makes the whole object hollow, with a wall this thick all round: a helmet, a casing, a light print. A Cut shape opens the shell where it goes. Off is solid.").changed() {
                    let wall = if wall < most * 0.01 { 0.0 } else { wall };
                    self.panel_edit(cx, false, |shapes, _| shapes.build.shell = wall);
                }
            }

            let mut detail = self.session.shapes.detail;
            let r = theme::slider(ui, "Detail", &mut detail, MIN_DETAIL..=MAX_DETAIL, |v| format!("{:.0}", v.round()));
            if theme::tip(r, cx.tips, "How finely the finished object is made: more detail keeps small shapes and sharp edges, and makes a heavier object.").changed() {
                self.panel_edit(cx, false, |shapes, _| shapes.detail = detail.round().clamp(MIN_DETAIL, MAX_DETAIL));
            }
            let estimate = self.look.estimate(self.session.shapes.detail);
            if estimate > 0 {
                theme::line(ui, &format!("About {} triangles when done", theme::count(estimate)), theme::HINT());
            }

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let whole = ui.available_width();
                let wide = ((whole - gap) * 0.58).floor();
                let style = ButtonStyle { active: Some(ACCENT()), height: 40.0, badge: "Enter", ..Default::default() };
                let r = theme::button(ui, wide, "Done", style);
                if theme::tip(r, cx.tips, "Make the shapes into the object and put the tool away. Come back to it any time to change a shape.").clicked() {
                    done = true;
                }
                let r = theme::button(ui, whole - gap - wide, "New Object", ButtonStyle { height: 40.0, ..Default::default() });
                if theme::tip(r, cx.tips, "Finish this object and start another from nothing.").clicked() {
                    start_new = true;
                }
            });
        });
        if start_new {
            self.start_new(cx);
        }
        if done {
            cx.finish();
        }
    }

    /// Snapping, standing new shapes on surfaces, and edge sizes: how exactly things go where they go.
    fn placing_card(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        theme::category(ui, "Placing", ACCENT_SHAPES, if cx.snap.on { "Snap on" } else { "" }, true, |ui| {
            let snap = cx.snap;
            let style = ButtonStyle { active: snap.on.then_some(ACCENT_SHAPES), ..Default::default() };
            let help = "While this is on, dragging a shape moves it in even steps, dragging out a new one sizes it in steps, and the gizmo moves, turns and resizes in steps. Pick the step below. Hold Ctrl while you drag to switch it the other way for that drag. The same Snap as on the Transform card.";
            if theme::tip(theme::button(ui, ui.available_width(), "Snap", style), cx.tips, help).clicked() {
                cx.set_snap(SnapSteps { on: !snap.on, ..snap });
            }
            let steps = if cx.unit == LengthUnit::Inches { INCH_STEPS } else { MM_STEPS };
            let gap = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let width = theme::row_width(ui, 4, gap);
                for (value, label) in steps {
                    let step = units::from_unit(value, cx.unit);
                    let chosen = (snap.step - step).abs() <= step * 1e-3;
                    let style = ButtonStyle { active: (chosen && snap.on).then_some(ACCENT_SHAPES), ..Default::default() };
                    if theme::tip(theme::button(ui, width, label, style), cx.tips, "Each move goes this far; picking a step switches Snap on.").clicked() {
                        cx.set_snap(SnapSteps { on: true, step, ..snap });
                    }
                }
            });
            if snap.on {
                theme::line(ui, &format!("Turns snap by {:.0} degrees; set the turn step on the Transform card.", snap.angle.to_degrees()), theme::HINT());
            }

            let mut align = self.align;
            let r = theme::checkbox(ui, &mut align, "Stand Up From Surface", ACCENT_SHAPES);
            if theme::tip(r, cx.tips, "A new shape placed on a surface stands straight out of it, as a bolt stands out of a plate. Off, every new shape comes in upright.").changed() {
                self.align = align;
            }

            let mut fixed = self.session.shapes.fixed_edges;
            let r = theme::checkbox(ui, &mut fixed, "Fixed Edge Sizes", ACCENT_SHAPES);
            let help = "Blend and Round become real lengths that stay the same however a shape is sized, so every edge of a part matches: good for hard surface. Off, they are a share of each shape's size and grow with it, as clay does.";
            if theme::tip(r, cx.tips, help).changed() {
                self.panel_edit(cx, true, |shapes, _| {
                    shapes.fixed_edges = fixed;
                    for piece in &mut shapes.build.pieces {
                        *piece = piece.with_fixed(fixed);
                    }
                });
            }
        });
    }

    /// Saved parts: the build saved under a name, and the parts saved before, to put in with a click.
    /// Use a Sculpt: another object of the scene as a shape.
    fn sculpt_card(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        let choices = self.sculpt_choices(cx);
        let mut chosen = None;
        theme::category(ui, "Use a Sculpt", ACCENT_SHAPES, "", false, |ui| {
            theme::hint(ui, "Make another object a shape of this one, where it stands: it adds, cuts and blends like any shape (set it to Cut to press a sculpted form in). The object itself stays as it is.");
            if let Some(readying) = &self.readying {
                ui.horizontal(|ui| {
                    ui.spinner();
                    theme::line(ui, &format!("Getting {} ready...", readying.name), theme::TEXT());
                });
                return;
            }
            if choices.is_empty() {
                theme::line(ui, "There is no other object in the scene to use.", theme::HINT());
            }
            for (id, name) in &choices {
                let r = theme::button(ui, ui.available_width(), name, ButtonStyle { icon: cx.icon("tool_sculpt"), ..Default::default() });
                if theme::tip(r, cx.tips, "Make this object a shape here. Very detailed sculpts are simplified to keep the build quick.").clicked() {
                    chosen = Some(*id);
                }
            }
        });
        if let Some(id) = chosen {
            self.start_sculpt(cx, id);
        }
    }

    fn parts_card(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        enum Act {
            Save,
            Arm(String),
            Delete(String),
            Refresh,
        }
        let mut act = None;
        let can_keep = Self::parts_folder(cx).is_some();
        let summary = if self.parts.is_empty() { String::new() } else { self.parts.len().to_string() };
        theme::category(ui, "Parts", ACCENT_SHAPES, &summary, false, |ui| {
            if !can_keep {
                theme::line(ui, "Parts are kept beside the app's settings, and this run keeps no files.", theme::HINT());
                return;
            }
            let gap = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let whole = ui.available_width();
                let r = theme::text_field(ui, &mut self.part_name, (whole * 0.5).floor());
                let r = theme::tip(r, cx.tips, "The name to save the part under.");
                let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let r = theme::button(ui, ui.available_width(), "Save as Part", ButtonStyle::default());
                let help = "Save the shapes here as a part with this name, to put into any build later: a bolt and its washer, a vent panel, a hinge. With several shapes picked (Shift+click), only those are saved. A part of the same name is saved over.";
                if theme::tip(r, cx.tips, help).clicked() || entered {
                    act = Some(Act::Save);
                }
            });
            if self.parts.is_empty() {
                theme::hint(ui, "No parts saved yet. Build something worth using again, name it, and Save as Part.");
            } else {
                theme::line(ui, "Tap a part, then click where it goes.", theme::HINT());
            }
            for name in &self.parts {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let sure = self.deleting_part.as_deref() == Some(name.as_str());
                    let side = if sure { 70.0 } else { 34.0 };
                    let armed = self.armed_part.as_deref() == Some(name.as_str());
                    let style = ButtonStyle { active: armed.then_some(ACCENT_SHAPES), ..Default::default() };
                    let r = theme::button(ui, ui.available_width() - side - gap, name, style);
                    if theme::tip(r, cx.tips, "Click this, then click in the view where the part goes. It stands up from the surface you click on.").clicked() {
                        act = Some(Act::Arm(name.clone()));
                    }
                    let (label, style) = if sure {
                        ("Sure?", ButtonStyle { active: Some(theme::ERROR), ..Default::default() })
                    } else {
                        ("", ButtonStyle { icon: cx.icon("trash"), ..Default::default() })
                    };
                    let r = theme::button(ui, side, label, style);
                    let help = if sure { "Click again to delete this part for good." } else { "Delete this saved part (you are asked once more)." };
                    if theme::tip(r, cx.tips, help).clicked() {
                        act = Some(if sure { Act::Delete(name.clone()) } else { Act::Refresh });
                        if !sure {
                            self.deleting_part = Some(name.clone());
                        }
                    }
                });
            }
        });
        match act {
            Some(Act::Save) => {
                let name = self.part_name.clone();
                match self.save_part(cx, &name) {
                    Ok(text) => self.say(cx, text, true),
                    Err(e) => self.say(cx, e, false),
                }
            }
            Some(Act::Arm(name)) => {
                self.deleting_part = None;
                self.armed = None;
                self.armed_part = if self.armed_part.as_deref() == Some(name.as_str()) { None } else { Some(name) };
            }
            Some(Act::Delete(name)) => {
                self.deleting_part = None;
                if self.armed_part.as_deref() == Some(name.as_str()) {
                    self.armed_part = None;
                }
                let result = Self::parts_folder(cx).ok_or_else(|| "Parts cannot be changed in this run.".to_owned()).and_then(|f| crate::parts::delete(&f, &name));
                match result {
                    Ok(()) => self.say(cx, format!("Deleted the part {name}."), true),
                    Err(e) => self.say(cx, e, false),
                }
                self.refresh_parts(cx);
            }
            Some(Act::Refresh) | None => {}
        }
    }

    fn selected_card(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        let Some(index) = self.session.selected else { return };
        let Some(piece) = self.session.shapes.build.pieces.get(index).copied() else { return };
        let name = self.session.shapes.names.get(index).cloned().unwrap_or_default();
        let mut copy = false;
        let mut delete = false;
        let mut sit = false;
        let unit = cx.unit;
        let length = self.show_length(unit);
        let longest = self.longest(&piece);
        // Everything picked: the join settings go to all of them, the rest to this one.
        let group = self.session.group();
        let summary = if group.len() > 1 { format!("{} shapes", group.len()) } else { name.clone() };
        theme::category_as(ui, "Selected Shape", "Selected Shape", ACCENT_SHAPES, &summary, true, |ui| {
            if group.len() > 1 {
                theme::line(ui, &format!("{name} and {} more picked", group.len() - 1), theme::TEXT());
                theme::hint(
                    ui,
                    &format!("The gizmo moves, turns and sizes them together, and how they join changes for all of them; the shape's own settings below are {name}'s. Shift+click a shape to add or take it out."),
                );
            } else {
                theme::line(ui, &name, theme::TEXT());
            }
            let gap = 6.0;
            for row in Mode::ALL.chunks(3) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let width = theme::row_width(ui, 3, gap);
                    for &mode in row {
                        let style = ButtonStyle { icon: mode_icon(mode).and_then(|i| cx.icon(i)), active: (piece.mode == mode).then_some(ACCENT_SHAPES), ..Default::default() };
                        let r = theme::button(ui, width, mode.name(), style);
                        if theme::tip(r, cx.tips, mode_tip(mode)).clicked() && piece.mode != mode {
                            self.panel_edit(cx, true, |shapes, _| group.iter().for_each(|&i| shapes.build.pieces[i].mode = mode));
                        }
                    }
                });
            }

            if piece.mode.has_depth() {
                let mut depth = piece.depth;
                let r = theme::slider(ui, "Depth", &mut depth, 0.0..=longest * 0.5, &length);
                let help = match piece.mode {
                    Mode::Raise => "How far the surface is lifted inside the shape.",
                    Mode::Inset => "How far the surface is sunk inside the shape.",
                    _ => "How deep the groove is cut.",
                };
                if theme::tip(r, cx.tips, help).changed() {
                    self.panel_edit(cx, false, |shapes, _| group.iter().for_each(|&i| shapes.build.pieces[i].depth = depth));
                }
                if piece.mode == Mode::Groove {
                    let mut width = piece.width;
                    let r = theme::slider(ui, "Width", &mut width, 0.0..=longest * 0.25, &length);
                    if theme::tip(r, cx.tips, "How wide the groove is.").changed() {
                        self.panel_edit(cx, false, |shapes, _| group.iter().for_each(|&i| shapes.build.pieces[i].width = width));
                    }
                }
            }

            // Blend and Round: a share of the shape's size, or real lengths when edges are fixed.
            let mut blend = piece.blend;
            let r = if piece.fixed {
                theme::slider(ui, "Blend", &mut blend, 0.0..=longest * 0.5, &length)
            } else {
                theme::slider(ui, "Blend", &mut blend, 0.0..=1.0, percent)
            };
            if theme::tip(r, cx.tips, "How the shape meets the ones above it: 0 is a crisp edge, more makes a wider, smoother join.").changed() {
                self.panel_edit(cx, false, |shapes, _| group.iter().for_each(|&i| shapes.build.pieces[i].blend = blend));
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let width = theme::row_width(ui, 2, gap);
                let joins = [(Join::Soft, "Soft", "The join is rounded, like clay pressed together."), (Join::Chamfer, "Chamfer", "The join is a flat bevel, like a machined edge.")];
                for (join, label, help) in joins {
                    let style = ButtonStyle { active: (piece.join == join).then_some(ACCENT_SHAPES), ..Default::default() };
                    let r = theme::button(ui, width, label, style);
                    if theme::tip(r, cx.tips, help).clicked() && piece.join != join {
                        self.panel_edit(cx, true, |shapes, _| group.iter().for_each(|&i| shapes.build.pieces[i].join = join));
                    }
                }
            });

            if piece.kind.is_drawn() {
                let turned = piece.kind == Kind::Turned;
                theme::heading(ui, if turned { "Profile" } else { "Outline" });
                if let Some(drawn) = crate::outline::board(ui, cx, &piece.outline, turned) {
                    self.panel_edit(cx, drawn.fresh, |shapes, _| shapes.build.pieces[index].outline = drawn.outline);
                }
            }

            if piece.kind == Kind::Prism {
                let mut sides = piece.sides as f32;
                let r = theme::slider(ui, "Sides", &mut sides, MIN_SIDES as f32..=MAX_SIDES as f32, |v| format!("{:.0}", v.round()));
                if theme::tip(r, cx.tips, "How many flat sides the prism has: 3 is a triangle, 6 a hex nut, 8 an octagon.").changed() {
                    let n = sides.round().clamp(MIN_SIDES as f32, MAX_SIDES as f32) as u8;
                    self.panel_edit(cx, false, |shapes, _| shapes.build.pieces[index].sides = n);
                }
            }

            if has_round(piece.kind) {
                let mut round = piece.round;
                let r = if piece.fixed {
                    theme::slider(ui, "Round", &mut round, 0.0..=piece.half.min_element(), &length)
                } else {
                    theme::slider(ui, "Round", &mut round, 0.0..=1.0, percent)
                };
                if theme::tip(r, cx.tips, "Rounds off the shape's own edges. All the way rounds a box into a pill.").changed() {
                    self.panel_edit(cx, false, |shapes, _| group.iter().for_each(|&i| shapes.build.pieces[i].round = round));
                }
            }

            if piece.kind == Kind::Tube {
                let mut wall = piece.hollow;
                let radius = piece.half.x.min(piece.half.z);
                let length = self.show_length(unit);
                let r = theme::slider(ui, "Wall", &mut wall, 0.02..=1.0, move |v| length(v * radius));
                if theme::tip(r, cx.tips, "How thick the pipe's wall is. All the way is a solid rod.").changed() {
                    self.panel_edit(cx, false, |shapes, _| shapes.build.pieces[index].hollow = wall);
                }
            } else {
                let mut hollow = piece.hollow > 0.0;
                let r = theme::checkbox(ui, &mut hollow, "Hollow", ACCENT_SHAPES);
                if theme::tip(r, cx.tips, "Makes the shape a shell with a wall. The hollow stays closed until another shape cuts into it.").changed() {
                    let wall = if hollow { DEFAULT_WALL } else { 0.0 };
                    self.panel_edit(cx, true, |shapes, _| shapes.build.pieces[index].hollow = wall);
                }
                if piece.hollow > 0.0 {
                    let mut wall = piece.hollow;
                    let thinnest = piece.half.min_element();
                    let length = self.show_length(unit);
                    let r = theme::slider(ui, "Wall", &mut wall, 0.02..=0.95, move |v| length(v * thinnest));
                    if theme::tip(r, cx.tips, "How thick the hollow shape's wall is.").changed() {
                        self.panel_edit(cx, false, |shapes, _| shapes.build.pieces[index].hollow = wall);
                    }
                }
            }

            self.size_and_position(ui, cx, index, &piece);
            self.repeat_rows(ui, cx, index, &piece, longest);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let width = theme::row_width(ui, 3, gap);
                let r = theme::button(ui, width, "Set Down", ButtonStyle { badge: "S", ..Default::default() });
                sit = theme::tip(r, cx.tips, "Moves the shape straight down its own up-down axis until its bottom rests on the shapes above it in the list: a bolt onto a plate, a plate onto a hull.").clicked();
                let r = theme::button(ui, width, "Copy", ButtonStyle { badge: "C", ..Default::default() });
                copy = theme::tip(r, cx.tips, "Make a copy of this shape beside it.").clicked();
                let r = theme::button(ui, width, "Delete", ButtonStyle { icon: cx.icon("trash"), badge: "Del", ..Default::default() });
                delete = theme::tip(r, cx.tips, "Delete this shape. Ctrl+Z brings it back.").clicked();
            });
        });
        if sit {
            self.sit_selected(cx);
        }
        if copy {
            self.copy_selected(cx, None);
        }
        if delete {
            self.delete_selected(cx);
        }
    }

    /// The selected shape's repeat: how many, in a line or round a circle, which way, how far apart.
    fn repeat_rows(&mut self, ui: &mut egui::Ui, cx: &mut Ctx, index: usize, piece: &Piece, longest: f32) {
        let repeat = piece.repeat;
        let mut count = repeat.count as f32;
        let r = theme::slider(ui, "Repeat", &mut count, 1.0..=MAX_REPEAT as f32, |v| if v.round() <= 1.0 { "Off".to_owned() } else { format!("{:.0}", v.round()) });
        if theme::tip(r, cx.tips, "Copies of this shape, each doing what it does: rivets in a row, bolts round a flange, vent slots. Off is 1.").changed() {
            let n = count.round().clamp(1.0, MAX_REPEAT as f32) as u8;
            self.panel_edit(cx, false, |shapes, _| shapes.build.pieces[index].repeat.count = n);
        }
        if !repeat.is_on() {
            return;
        }
        let kinds = ["In a Line", "Round a Circle"];
        let tips = ["The copies go in a row, a gap apart.", "The copies go round a circle about one of the object's axes."];
        let lit = RepeatKind::ALL.iter().position(|k| *k == repeat.kind);
        if let Some(i) = choice_row(ui, cx, "", &kinds, lit, &tips) {
            let kind = RepeatKind::ALL[i];
            self.panel_edit(cx, true, |shapes, _| shapes.build.pieces[index].repeat.kind = kind);
        }
        let (caption, tips) = match repeat.kind {
            RepeatKind::Line => ("Along", ["Along the object's left-right (X) axis.", "Along the object's up-down (Y) axis.", "Along the object's front-back (Z) axis."]),
            RepeatKind::Circle => ("Round", ["Round the object's left-right (X) axis.", "Round the object's up-down (Y) axis.", "Round the object's front-back (Z) axis."]),
        };
        if let Some(axis) = choice_row(ui, cx, caption, &["X", "Y", "Z"], Some(repeat.axis as usize), &tips) {
            self.panel_edit(cx, true, |shapes, _| shapes.build.pieces[index].repeat.axis = axis as u8);
        }
        match repeat.kind {
            RepeatKind::Line => {
                let mut spacing = repeat.spacing;
                let length = self.show_length(cx.unit);
                let r = theme::slider(ui, "Gap", &mut spacing, -longest..=longest, &length);
                if theme::tip(r, cx.tips, "How far apart the copies are, middle to middle. Below zero they go the other way.").changed() {
                    self.panel_edit(cx, false, |shapes, _| shapes.build.pieces[index].repeat.spacing = spacing);
                }
            }
            RepeatKind::Circle => {
                let mut span = repeat.span;
                let r = theme::slider(ui, "Spread", &mut span, 1.0..=360.0, |v| format!("{:.0} deg", v.round()));
                if theme::tip(r, cx.tips, "How far round the copies go: 360 is all the way round, evenly; less is an arc with a copy at each end.").changed() {
                    let span = span.round().clamp(1.0, 360.0);
                    self.panel_edit(cx, false, |shapes, _| shapes.build.pieces[index].repeat.span = span);
                }
                let above = index.checked_sub(1).and_then(|i| self.session.shapes.build.pieces.get(i)).map(|p| p.position);
                let centred_on_above = above.is_some_and(|p| p.distance(repeat.centre) < 1e-5);
                let lit = if repeat.centre == Vec3::ZERO { Some(0) } else if centred_on_above { Some(1) } else { None };
                let tips = ["The circle goes round the object's middle.", "The circle goes round the middle of the shape just above this one in the list: bolts round a flange you made first."];
                if let Some(i) = choice_row(ui, cx, "About", &["Middle", "Shape Above"], lit, &tips) {
                    match (i, above) {
                        (0, _) => self.panel_edit(cx, true, |shapes, _| shapes.build.pieces[index].repeat.centre = Vec3::ZERO),
                        (_, Some(centre)) => self.panel_edit(cx, true, |shapes, _| shapes.build.pieces[index].repeat.centre = centre),
                        _ => self.say(cx, "There is no shape above this one in the list to go round.", false),
                    }
                }
            }
        }
    }

    /// The selected shape's whole size along its own axes, and where its middle is, in the world and the
    /// display unit.
    fn size_and_position(&mut self, ui: &mut egui::Ui, cx: &mut Ctx, index: usize, piece: &Piece) {
        let unit = cx.unit;
        let world = self.space.piece_to_world(piece);
        let show = |v: Vec3| [0, 1, 2].map(|axis| units::format_number(units::to_unit(v[axis], unit), unit));
        let label = format!("Size {}", unit.suffix());
        let help = "The shape's whole size along each of its own axes. Type a size and press Enter: a unit (\"3in\", \"76mm\") overrides the display unit.";
        let sized = three_boxes(ui, cx, &label, &mut self.fields.size, show(world.scale), help);
        let label = format!("Place {}", unit.suffix());
        let help = "Where the shape's middle is. Type a number and press Enter to move it there.";
        let placed = three_boxes(ui, cx, &label, &mut self.fields.position, show(world.position), help);
        let mut wanted = world;
        if let Some(axis) = sized {
            match parse_length(&self.fields.size[axis], unit).filter(|v| *v > 0.0) {
                Some(v) => wanted.scale[axis] = v,
                None => self.say(cx, format!("\"{}\" is not a size - try 50, 50mm or 2in.", self.fields.size[axis].trim()), false),
            }
        }
        if let Some(axis) = placed {
            match parse_length(&self.fields.position[axis], unit) {
                Some(v) => wanted.position[axis] = v,
                None => self.say(cx, format!("\"{}\" is not a place - try 50, -12mm or 2in.", self.fields.position[axis].trim()), false),
            }
        }
        if wanted != world {
            self.place_piece(cx, index, wanted);
        }
    }

    /// Moves, turns and sizes a shape to stand at `world`, as one step.
    pub(crate) fn place_piece(&mut self, cx: &Ctx, index: usize, world: Placement) {
        let space = self.space;
        self.panel_edit(cx, true, |shapes, _| {
            if let Some(piece) = shapes.build.pieces.get_mut(index) {
                *piece = space.piece_from_world(piece, world);
            }
        });
    }

    fn list_card(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        let count = self.session.shapes.len();
        enum Act {
            Select(usize),
            Toggle(usize),
            Show(usize),
            Up(usize),
            Down(usize),
        }
        let mut act = None;
        let picked = self.session.group();
        theme::category(ui, "Shapes", ACCENT_SHAPES, &count.to_string(), true, |ui| {
            theme::line(ui, "Each shape acts on the ones above it. Shift+click to pick more than one.", theme::HINT());
            for index in 0..count {
                let piece = self.session.shapes.build.pieces[index];
                let name = &self.session.shapes.names[index];
                let selected = picked.contains(&index);
                let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                let button = |ui: &mut egui::Ui, at: Rect, salt: &str| ui.interact(at, row.id.with(salt), Sense::click());
                let down_at = Rect::from_min_size(pos2(rect.right() - 22.0, rect.top() + 3.0), vec2(20.0, 20.0));
                let up_at = down_at.translate(vec2(-22.0, 0.0));
                let eye_at = up_at.translate(vec2(-24.0, 0.0));
                let eye = button(ui, eye_at, "eye");
                let up = button(ui, up_at, "up");
                let down = button(ui, down_at, "down");
                let p = ui.painter();
                let fill = if selected { theme::lit(theme::CONTROL()) } else { theme::FIELD() };
                p.rect_filled(rect, 4.0, fill);
                if selected {
                    p.rect_stroke(rect, 4.0, Stroke::new(1.0, ACCENT_SHAPES), egui::StrokeKind::Inside);
                } else if row.hovered() {
                    p.rect_filled(rect, 4.0, Color32::from_white_alpha(14));
                }
                let ink = if piece.shown { theme::TEXT() } else { theme::HINT() };
                if let Some(icon) = cx.icon(icon_name(piece.kind)) {
                    let r = Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(18.0, 18.0));
                    p.image(icon, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), if piece.shown { Color32::WHITE } else { theme::HINT() });
                }
                let text_at = pos2(rect.left() + 28.0, rect.center().y);
                let galley = p.layout_no_wrap(name.clone(), theme::font(12.0), ink);
                let name_width = galley.size().x;
                p.galley(pos2(text_at.x, text_at.y - galley.size().y * 0.5), galley, ink);
                let mark = match piece.mode {
                    Mode::Add => None,
                    Mode::Cut => Some(("Cut", CUT_INK)),
                    Mode::Overlap => Some(("Overlap", OVERLAP_INK)),
                    Mode::Raise => Some(("Raise", RAISE_INK)),
                    Mode::Inset => Some(("Inset", CUT_INK)),
                    Mode::Groove => Some(("Groove", CUT_INK)),
                };
                let mut after = text_at.x + name_width + 8.0;
                if let Some((word, color)) = mark {
                    let r = p.text(pos2(after, text_at.y), Align2::LEFT_CENTER, word, theme::bold(10.0), color);
                    after = r.right() + 6.0;
                }
                if piece.repeat.is_on() {
                    p.text(pos2(after, text_at.y), Align2::LEFT_CENTER, format!("x{}", piece.repeat.count), theme::bold(10.0), theme::HINT());
                }
                let icon = if piece.shown { "eye" } else { "eye_off" };
                if let Some(texture) = cx.icon(icon) {
                    let tint = if eye.hovered() { Color32::WHITE } else { Color32::from_white_alpha(170) };
                    p.image(texture, eye_at.shrink(2.0), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
                }
                let arrow = |at: Rect, pointing_up: bool, live: bool, hovered: bool| {
                    let c = at.center();
                    let (dy, color) = (if pointing_up { -1.0 } else { 1.0 }, if !live { Color32::from_white_alpha(40) } else if hovered { Color32::WHITE } else { Color32::from_white_alpha(170) });
                    let points = vec![pos2(c.x - 5.0, c.y - 3.0 * dy), pos2(c.x + 5.0, c.y - 3.0 * dy), pos2(c.x, c.y + 4.0 * dy)];
                    p.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
                };
                arrow(up_at, true, index > 0, up.hovered());
                arrow(down_at, false, index + 1 < count, down.hovered());
                let eye = theme::tip(eye, cx.tips, "Show or hide this shape. A hidden shape takes no part in the object.");
                let up = theme::tip(up, cx.tips, "Move it up the list.");
                let down = theme::tip(down, cx.tips, "Move it down the list: it then acts on more of the shapes.");
                if eye.clicked() {
                    act = Some(Act::Show(index));
                } else if up.clicked() && index > 0 {
                    act = Some(Act::Up(index));
                } else if down.clicked() && index + 1 < count {
                    act = Some(Act::Down(index));
                } else if row.clicked() {
                    act = Some(if ui.input(|i| i.modifiers.shift) { Act::Toggle(index) } else { Act::Select(index) });
                }
            }
        });
        match act {
            Some(Act::Select(index)) => {
                self.session.selected = if self.session.selected == Some(index) { None } else { Some(index) };
                self.armed = None;
            }
            Some(Act::Toggle(index)) => {
                self.session.toggle(index);
                self.armed = None;
            }
            Some(Act::Show(index)) => self.panel_edit(cx, true, |shapes, _| {
                let piece = &mut shapes.build.pieces[index];
                piece.shown = !piece.shown;
            }),
            Some(Act::Up(index)) => self.move_in_list(cx, index, index - 1),
            Some(Act::Down(index)) => self.move_in_list(cx, index, index + 1),
            None => {}
        }
    }

    /// Moves shape `from` to place `to` in the list as one step; the selection goes with it.
    pub(crate) fn move_in_list(&mut self, cx: &Ctx, from: usize, to: usize) {
        self.panel_edit(cx, true, |shapes, selected| {
            let to = to.min(shapes.len().saturating_sub(1));
            shapes.move_to(from, to);
            *selected = match *selected {
                Some(s) if s == from => Some(to),
                Some(s) if from < s && s <= to => Some(s - 1),
                Some(s) if to <= s && s < from => Some(s + 1),
                other => other,
            };
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_may_be_below_zero_and_carry_a_unit() {
        let mm = units::LengthUnit::Millimetres;
        assert_eq!(parse_length("-10", mm), Some(-1.0));
        assert_eq!(parse_length(" 25.4mm ", mm), Some(2.54));
        assert!(parse_length("fish", mm).is_none());
    }
}
