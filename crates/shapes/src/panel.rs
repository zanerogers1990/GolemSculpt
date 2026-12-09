//! The left panel while the tool is up: the shape tiles, mirror and detail, Done; the selected
//! shape's settings; and the list of shapes. Every change is a step of the tool's own Ctrl+Z (a slider
//! drag is one step).

use egui::{Align2, Color32, Rect, Sense, Stroke, pos2, vec2};
use glam::Vec3;
use sculpt_geom::units;
use sculpt_solid::{Join, Kind, Mode, Piece};
use sculpt_toolkit::theme::{self, ACCENT, ButtonStyle};
use sculpt_toolkit::{Ctx, Placement};

use crate::shapes::{MAX_DETAIL, MIN_DETAIL, has_round};
use crate::tool::ShapesTool;

/// A sea green, apart from the Lathe's amber, the Tube's blue and the hands' flesh tone.
pub const ACCENT_SHAPES: Color32 = Color32::from_rgb(110, 196, 170);
/// What a cutter's and an overlap's marks are painted in, as their ghosts are.
const CUT_INK: Color32 = Color32::from_rgb(232, 112, 104);
const OVERLAP_INK: Color32 = Color32::from_rgb(112, 160, 240);
/// The wall a hollow shape gets when Hollow is switched on: a fifth of its thinnest half size.
const DEFAULT_WALL: f32 = 0.2;

const SHORTCUTS: &[(&str, &str)] = &[
    ("Tile, then click", "Place a shape (drag to size)"),
    ("Click a shape", "Pick it"),
    ("Drag a shape", "Move it"),
    ("Gizmo", "Move, turn, size"),
    ("Delete", "Delete the picked shape"),
    ("C", "Copy the picked shape"),
    ("Enter", "Done"),
    ("Ctrl+Z / Ctrl+Shift+Z", "Undo / redo a change"),
    ("Drag background", "Orbit"),
];

/// The icon each tile shows.
pub fn icon_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Ball => "prim_sphere",
        Kind::Box => "prim_cube",
        Kind::Cylinder => "prim_cylinder",
        Kind::Cone => "prim_cone",
        Kind::Capsule => "prim_capsule",
        Kind::Ring => "shape_ring",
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
            let width = theme::row_width(ui, 3, gap);
            for row in Kind::ALL.chunks(3) {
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
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let (caption, _) = ui.allocate_exact_size(vec2(50.0, 28.0), Sense::hover());
                ui.painter().text(caption.left_center(), Align2::LEFT_CENTER, "Mirror", theme::font(12.0), theme::TEXT());
                let width = theme::row_width(ui, 3, gap);
                for axis in 0..3 {
                    let on = self.session.shapes.build.mirror[axis];
                    let style = ButtonStyle { active: on.then_some(ACCENT_SHAPES), ..Default::default() };
                    let r = theme::button(ui, width, ["X", "Y", "Z"][axis], style);
                    let help = ["Every shape gets a twin on the other side of the object's left-right middle.", "Every shape gets a twin on the other side of the object's up-down middle.", "Every shape gets a twin on the other side of the object's front-back middle."][axis];
                    if theme::tip(r, cx.tips, help).clicked() {
                        self.panel_edit(cx, true, |shapes, _| shapes.build.mirror[axis] = !on);
                    }
                }
            });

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

    fn selected_card(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        let Some(index) = self.session.selected else { return };
        let Some(piece) = self.session.shapes.build.pieces.get(index).copied() else { return };
        let name = self.session.shapes.names.get(index).cloned().unwrap_or_default();
        let mut copy = false;
        let mut delete = false;
        theme::category_as(ui, "Selected Shape", "Selected Shape", ACCENT_SHAPES, &name, true, |ui| {
            theme::line(ui, &name, theme::TEXT());
            let gap = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let width = theme::row_width(ui, 3, gap);
                let modes = [
                    (Mode::Add, "bool_union", "Add", "Joins the shapes above it."),
                    (Mode::Cut, "bool_subtract", "Cut", "Is taken out of the shapes above it."),
                    (Mode::Overlap, "bool_intersect", "Overlap", "Keeps only where it and the shapes above it overlap."),
                ];
                for (mode, icon, label, help) in modes {
                    let style = ButtonStyle { icon: cx.icon(icon), active: (piece.mode == mode).then_some(ACCENT_SHAPES), ..Default::default() };
                    let r = theme::button(ui, width, label, style);
                    if theme::tip(r, cx.tips, help).clicked() && piece.mode != mode {
                        self.panel_edit(cx, true, |shapes, _| shapes.build.pieces[index].mode = mode);
                    }
                }
            });

            let mut blend = piece.blend;
            let r = theme::slider(ui, "Blend", &mut blend, 0.0..=1.0, percent);
            if theme::tip(r, cx.tips, "How the shape meets the ones above it: 0 is a crisp edge, more makes a wider, smoother join.").changed() {
                self.panel_edit(cx, false, |shapes, _| shapes.build.pieces[index].blend = blend);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let width = theme::row_width(ui, 2, gap);
                let joins = [(Join::Soft, "Soft", "The join is rounded, like clay pressed together."), (Join::Chamfer, "Chamfer", "The join is a flat bevel, like a machined edge.")];
                for (join, label, help) in joins {
                    let style = ButtonStyle { active: (piece.join == join).then_some(ACCENT_SHAPES), ..Default::default() };
                    let r = theme::button(ui, width, label, style);
                    if theme::tip(r, cx.tips, help).clicked() && piece.join != join {
                        self.panel_edit(cx, true, |shapes, _| shapes.build.pieces[index].join = join);
                    }
                }
            });

            if has_round(piece.kind) {
                let mut round = piece.round;
                let r = theme::slider(ui, "Round", &mut round, 0.0..=1.0, percent);
                if theme::tip(r, cx.tips, "Rounds off the shape's own edges. All the way rounds a box into a pill.").changed() {
                    self.panel_edit(cx, false, |shapes, _| shapes.build.pieces[index].round = round);
                }
            }

            let mut hollow = piece.hollow > 0.0;
            let r = theme::checkbox(ui, &mut hollow, "Hollow", ACCENT_SHAPES);
            if theme::tip(r, cx.tips, "Makes the shape a shell with a wall. The hollow stays closed until another shape cuts into it.").changed() {
                let wall = if hollow { DEFAULT_WALL } else { 0.0 };
                self.panel_edit(cx, true, |shapes, _| shapes.build.pieces[index].hollow = wall);
            }
            if piece.hollow > 0.0 {
                let mut wall = piece.hollow;
                let thinnest = piece.half.min_element();
                let (space, unit) = (self.space, cx.unit);
                let r = theme::slider(ui, "Wall", &mut wall, 0.02..=0.95, move |v| units::format(space.length_to_world(v * thinnest), unit, true));
                if theme::tip(r, cx.tips, "How thick the hollow shape's wall is.").changed() {
                    self.panel_edit(cx, false, |shapes, _| shapes.build.pieces[index].hollow = wall);
                }
            }

            self.size_and_position(ui, cx, index, &piece);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let width = theme::row_width(ui, 2, gap);
                let r = theme::button(ui, width, "Copy", ButtonStyle { badge: "C", ..Default::default() });
                copy = theme::tip(r, cx.tips, "Make a copy of this shape beside it.").clicked();
                let r = theme::button(ui, width, "Delete", ButtonStyle { icon: cx.icon("trash"), badge: "Del", ..Default::default() });
                delete = theme::tip(r, cx.tips, "Delete this shape. Ctrl+Z brings it back.").clicked();
            });
        });
        if copy {
            self.copy_selected(cx, None);
        }
        if delete {
            self.delete_selected(cx);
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
            Show(usize),
            Up(usize),
            Down(usize),
        }
        let mut act = None;
        theme::category(ui, "Shapes", ACCENT_SHAPES, &count.to_string(), true, |ui| {
            theme::line(ui, "Each shape acts on the ones above it.", theme::HINT());
            for index in 0..count {
                let piece = self.session.shapes.build.pieces[index];
                let name = &self.session.shapes.names[index];
                let selected = self.session.selected == Some(index);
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
                };
                if let Some((word, color)) = mark {
                    p.text(pos2(text_at.x + name_width + 8.0, text_at.y), Align2::LEFT_CENTER, word, theme::bold(10.0), color);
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
                    act = Some(Act::Select(index));
                }
            }
        });
        match act {
            Some(Act::Select(index)) => {
                self.session.selected = if self.session.selected == Some(index) { None } else { Some(index) };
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
