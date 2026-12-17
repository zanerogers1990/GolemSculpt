//! The left panel while the tool is up: the shape tiles, mirror, radial copies, snapping, edge sizes,
//! detail and Done; the selected shape's settings (how it joins, its own edges, its depth when it
//! presses into the surface, its repeat), or the selected group's (how the group joins the rest, its
//! own copies); and the list of shapes, each group's shapes under its own row. Every change is a
//! step of the tool's own Ctrl+Z (a slider drag is one step).

use egui::{Align2, Color32, Rect, Sense, Stroke, pos2, vec2};
use glam::Vec3;
use sculpt_geom::units::{self, LengthUnit};
use sculpt_solid::model::{Drawing, FULL_ARC, MAX_RADIAL, MAX_REPEAT, MAX_SIDES, MIN_ARC, MIN_HALF, MIN_SIDES};
use sculpt_solid::{Join, Kind, Mode, Piece, Repeat, RepeatKind};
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
/// What the Text and the Picture tiles say of themselves.
const TEXT_TIP: &str = "Words as a shape: a name, a number, a label. Click where they go, then type your own in the panel. Set them to Raise or Inset to letter a surface.";
const PICTURE_TIP: &str = "A picture as a shape: a logo, a symbol, a silhouette. Choose a black-and-white picture file (or one with a see-through background), then click where it goes. Set it to Raise or Inset to mark a surface.";
/// The joins a shape or a group can have, as the panel offers them, and what each says when pointed at.
const JOINS: [(Join, &str, &str); 3] = [
    (Join::Soft, "Soft", "The join is rounded, like clay pressed together."),
    (Join::Fillet, "Fillet", "The join is a true round, like a machined fillet: where the two faces meet square, Blend is its radius."),
    (Join::Chamfer, "Chamfer", "The join is a flat bevel, like a machined edge."),
];
/// A finished preview on its way for longer than this is said to be, in place of the triangle count.
const SAY_FINISHING_SECONDS: f64 = 0.6;

const SHORTCUTS: &[(&str, &str)] = &[
    ("Tile, then click", "Place a shape (drag to size)"),
    ("Click a shape", "Pick it, or its group"),
    ("Click it again", "Pick the shape in the group"),
    ("Shift+click", "Pick more than one"),
    ("G", "Group the picked shapes"),
    ("Shift+G", "Take the group apart"),
    ("Drag a shape", "Move it"),
    ("Gizmo", "Move, turn, size"),
    ("Drag a dot on a side", "Pull that side; the other stays"),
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
        Kind::Lasso => "region_lasso_trim",
        Kind::Turned => "shape_turned",
        Kind::Pipe => "shape_pipe",
        Kind::Sculpt => "tool_sculpt",
        Kind::Stamp => "shape_text",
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
        Kind::Tube => "A straight tube, open at both ends: barrels, sleeves, rings with flat sides. Click this, then click in the view where it goes.",
        Kind::Slot => "A long slot with round ends: set it to Cut for vents and rails. Click this, then click in the view where it goes.",
        Kind::Outline => "A flat shape you draw, standing up as tall as you size it: brackets, plates, emblems. Click this, then click in the view where it goes; draw its outline in Selected Shape.",
        Kind::Lasso => "Trace a silhouette in the viewport. Release to make a solid form, then adjust its Depth.",
        Kind::Turned => "A shape turned round its middle, as on a lathe, from a side profile you draw: knobs, bolts, vases, domes. Click this, then click in the view where it goes; draw its profile in Selected Shape.",
        Kind::Pipe => "A round bar that follows a path you draw: pipes, cables, handles, rails, horns. Click this, then click in the view where it goes; draw its path in Selected Shape.",
        Kind::Sculpt => "A sculpted object's own shape, from Use a Sculpt.",
        Kind::Stamp => TEXT_TIP,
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

/// What a mode does when it is a whole group's.
fn group_mode_tip(mode: Mode) -> &'static str {
    match mode {
        Mode::Add => "What the group makes joins the shapes above it.",
        Mode::Cut => "What the group makes is taken out of the shapes above it: a pocket, with whatever the group's own cutters left standing in it.",
        Mode::Overlap => "Keeps only where what the group makes and the shapes above it overlap.",
        Mode::Raise => "Lifts the surface inside what the group makes by the Depth, following its curve.",
        Mode::Inset => "Sinks the surface inside what the group makes by the Depth, following its curve.",
        Mode::Groove => "Cuts a thin groove where the outline of what the group makes crosses the surface. Set its Width and Depth.",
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

/// What a Repeat's sliders set: one shape's copies, or a whole group's.
#[derive(Clone, Copy)]
enum Repeated {
    Piece(usize),
    Group(u32),
}

/// What a mode's mark in the list says, and its ink; nothing for a shape or a group that adds.
fn mode_mark(mode: Mode) -> Option<(&'static str, Color32)> {
    match mode {
        Mode::Add => None,
        Mode::Cut => Some(("Cut", CUT_INK)),
        Mode::Overlap => Some(("Overlap", OVERLAP_INK)),
        Mode::Raise => Some(("Raise", RAISE_INK)),
        Mode::Inset => Some(("Inset", CUT_INK)),
        Mode::Groove => Some(("Groove", CUT_INK)),
    }
}

/// One row of the list: a shape, or a group's own row above its shapes.
struct ListRow<'a> {
    name: &'a str,
    /// A shape's icon. A group has none: its mark is drawn in its place.
    icon: Option<egui::TextureId>,
    /// A group's own row.
    heads_group: bool,
    /// A shape of a group is set in under its group's row.
    in_group: bool,
    shown: bool,
    picked: bool,
    /// Picked only as one of its whole group: marked more quietly than a shape picked itself.
    quiet: bool,
    mode: Mode,
    copies: u8,
    /// Said faintly after the name: how many shapes a group holds.
    note: &'a str,
    can_up: bool,
    can_down: bool,
    /// What the eye and the two arrows say.
    tips: [&'a str; 3],
}

#[derive(Default)]
struct RowClicks {
    row: bool,
    eye: bool,
    up: bool,
    down: bool,
}

fn list_row(ui: &mut egui::Ui, cx: &Ctx, look: ListRow) -> RowClicks {
    let (whole, row) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let rect = if look.in_group { Rect::from_min_max(pos2(whole.left() + 14.0, whole.top()), whole.max) } else { whole };
    let button = |ui: &mut egui::Ui, at: Rect, salt: &str| ui.interact(at, row.id.with(salt), Sense::click());
    let down_at = Rect::from_min_size(pos2(rect.right() - 22.0, rect.top() + 3.0), vec2(20.0, 20.0));
    let up_at = down_at.translate(vec2(-22.0, 0.0));
    let eye_at = up_at.translate(vec2(-24.0, 0.0));
    let eye = button(ui, eye_at, "eye");
    let up = button(ui, up_at, "up");
    let down = button(ui, down_at, "down");
    let gap = ui.spacing().item_spacing.y;
    let p = ui.painter();
    let fill = if look.picked || look.quiet { theme::lit(theme::CONTROL()) } else { theme::FIELD() };
    p.rect_filled(rect, 4.0, fill);
    if look.picked {
        p.rect_stroke(rect, 4.0, Stroke::new(1.0, ACCENT_SHAPES), egui::StrokeKind::Inside);
    } else if row.hovered() {
        p.rect_filled(rect, 4.0, Color32::from_white_alpha(14));
    }
    if look.in_group {
        // A line down the side ties a group's shapes to its row.
        let x = whole.left() + 6.0;
        p.line_segment([pos2(x, whole.top() - gap), pos2(x, whole.bottom())], Stroke::new(2.0, ACCENT_SHAPES.gamma_multiply(0.45)));
    }
    let ink = if look.shown { theme::TEXT() } else { theme::HINT() };
    let mark_at = pos2(rect.left() + 14.0, rect.center().y);
    if let Some(icon) = look.icon {
        let r = Rect::from_center_size(mark_at, vec2(18.0, 18.0));
        p.image(icon, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), if look.shown { Color32::WHITE } else { theme::HINT() });
    } else if look.heads_group {
        // A group's mark: one square behind another.
        let color = if look.shown { ACCENT_SHAPES } else { theme::HINT() };
        p.rect_stroke(Rect::from_center_size(mark_at + vec2(-2.0, -2.0), vec2(10.0, 10.0)), 2.0, Stroke::new(1.5, color), egui::StrokeKind::Inside);
        p.rect_filled(Rect::from_center_size(mark_at + vec2(2.5, 2.5), vec2(9.0, 9.0)), 2.0, color);
    }
    let text_at = pos2(rect.left() + 28.0, rect.center().y);
    let font = if look.heads_group { theme::bold(12.0) } else { theme::font(12.0) };
    let galley = p.layout_no_wrap(look.name.to_owned(), font, ink);
    let name_width = galley.size().x;
    p.galley(pos2(text_at.x, text_at.y - galley.size().y * 0.5), galley, ink);
    let mut after = text_at.x + name_width + 8.0;
    if let Some((word, color)) = mode_mark(look.mode) {
        let r = p.text(pos2(after, text_at.y), Align2::LEFT_CENTER, word, theme::bold(10.0), color);
        after = r.right() + 6.0;
    }
    if look.copies > 1 {
        let r = p.text(pos2(after, text_at.y), Align2::LEFT_CENTER, format!("x{}", look.copies), theme::bold(10.0), theme::HINT());
        after = r.right() + 6.0;
    }
    if !look.note.is_empty() && after + 50.0 < eye_at.left() {
        p.text(pos2(after, text_at.y), Align2::LEFT_CENTER, look.note, theme::font(10.0), theme::HINT());
    }
    let icon = if look.shown { "eye" } else { "eye_off" };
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
    arrow(up_at, true, look.can_up, up.hovered());
    arrow(down_at, false, look.can_down, down.hovered());
    let eye = theme::tip(eye, cx.tips, look.tips[0]);
    let up = theme::tip(up, cx.tips, look.tips[1]);
    let down = theme::tip(down, cx.tips, look.tips[2]);
    let mut clicks = RowClicks::default();
    if eye.clicked() {
        clicks.eye = true;
    } else if up.clicked() && look.can_up {
        clicks.up = true;
    } else if down.clicked() && look.can_down {
        clicks.down = true;
    } else if row.clicked() {
        clicks.row = true;
    }
    clicks
}

/// A caption to the left of a row of equal buttons, one lit; the index of the one clicked.
pub(crate) fn choice_row(ui: &mut egui::Ui, cx: &Ctx, caption: &str, labels: &[&str], lit: Option<usize>, tips: &[&str]) -> Option<usize> {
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
        for group in &mut self.session.shapes.build.groups {
            *group = group.sane();
        }
        self.session.shapes.build.radial = self.session.shapes.build.radial.sane();
    }

    /// Changes a repeat through the panel: a shape's, or a group's.
    fn edit_repeat(&mut self, cx: &Ctx, fresh: bool, of: Repeated, change: impl FnOnce(&mut Repeat)) {
        self.panel_edit(cx, fresh, |shapes, _| {
            let repeat = match of {
                Repeated::Piece(index) => shapes.build.pieces.get_mut(index).map(|piece| &mut piece.repeat),
                Repeated::Group(id) => shapes.build.group_mut(id).map(|group| &mut group.repeat),
            };
            if let Some(repeat) = repeat {
                change(repeat);
            }
        });
    }

    pub(crate) fn show_panel(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        if self.session.sculpted && !self.session.needs_bake() {
            self.warning_card(ui, cx);
        }
        self.main_card(ui, cx);
        self.blend_card(ui, cx);
        if let Some(id) = self.session.picked_group() {
            self.group_card(ui, cx, id);
        } else if self.session.selected_piece().is_some() {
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

            // The tiles: tap one to arm it, tap again to let go. Words and a picture come last.
            #[derive(Clone, Copy)]
            enum Tile {
                Shape(Kind),
                Text,
                Picture,
            }
            let mut tiles: Vec<Tile> = Kind::ALL.into_iter().map(Tile::Shape).collect();
            tiles.push(Tile::Text);
            if crate::stamps::HAS_PICTURES {
                tiles.push(Tile::Picture);
            }
            let stamp_armed = self.armed_text();
            let gap = 6.0;
            let width = theme::row_width(ui, TILES_ACROSS, gap);
            for row in tiles.chunks(TILES_ACROSS) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for &tile in row {
                        let (lit, icon, name, tip) = match tile {
                            Tile::Shape(kind) => (self.armed == Some(kind), icon_name(kind), kind.name(), tile_tip(kind)),
                            Tile::Text => (stamp_armed == Some(true), "shape_text", "Text", TEXT_TIP),
                            Tile::Picture => (stamp_armed == Some(false), "shape_picture", "Picture", PICTURE_TIP),
                        };
                        let r = theme::tile(ui, vec2(width, 50.0), cx.icon(icon), name, "", lit.then_some(ACCENT_SHAPES));
                        if theme::tip(r, cx.tips, tip).clicked() {
                            match tile {
                                Tile::Shape(kind) => self.armed = if lit { None } else { Some(kind) },
                                Tile::Text => self.tap_text(cx),
                                Tile::Picture => self.tap_picture(cx),
                            }
                        }
                    }
                });
            }
            let lasso = Kind::Lasso;
            let lit = self.armed == Some(lasso);
            let style = ButtonStyle { icon: cx.icon(icon_name(lasso)), active: lit.then_some(ACCENT_SHAPES), ..Default::default() };
            if theme::tip(theme::button(ui, ui.available_width(), lasso.name(), style), cx.tips, tile_tip(lasso)).clicked() {
                self.armed = (!lit).then_some(lasso);
                self.armed_part = None;
                self.armed_stamp = None;
                self.note = None;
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

            if self.session.picked_group().is_none()
                && let Some(index) = self.session.selected
                && let Some(piece) = self.session.selected_piece().filter(|piece| piece.kind == lasso).copied()
            {
                let size = self.space.piece_to_world(&piece).scale;
                let world_per_half = size.y / piece.half.y;
                let mut depth = size.y;
                let range = MIN_HALF * world_per_half..=(3.0 * size.x.max(size.z)).max(depth);
                let r = theme::slider(ui, "Depth", &mut depth, range, |v| units::format(v, cx.unit, true));
                if theme::tip(r, cx.tips, "Sets the form's thickness equally on both sides of its outline.").changed() {
                    self.panel_edit(cx, false, |shapes, _| shapes.build.pieces[index].half.y = depth / world_per_half);
                }
            }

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
            if theme::tip(r, cx.tips, "How finely the finished object is made: more detail keeps small shapes and sharp edges, and makes a heavier object. Leave the shapes alone for a moment and the view shows the object at this detail.").changed() {
                self.panel_edit(cx, false, |shapes, _| shapes.detail = detail.round().clamp(MIN_DETAIL, MAX_DETAIL));
            }
            // One line whatever it says, so nothing below it jumps as the preview comes and goes.
            let size = match self.look.triangles(&self.session.shapes.build, self.session.shapes.detail) {
                Some((triangles, true)) => Some(format!("{} triangles, shown as it will be made", theme::count(triangles))),
                // A finished preview that takes a while is worth a word: the view is about to sharpen.
                Some(_) if self.look.finishing().is_some_and(|seconds| seconds > SAY_FINISHING_SECONDS) => Some("Making the full-detail preview...".to_owned()),
                Some((triangles, false)) if triangles > 0 => Some(format!("About {} triangles when done", theme::count(triangles))),
                _ => None,
            };
            if let Some(size) = size {
                theme::line(ui, &size, theme::HINT());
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
                self.panel_edit(cx, true, |shapes, _| shapes.set_fixed_edges(fixed));
            }
        });
    }

    /// Blend into a Sculpt: the shapes made part of another object, which keeps its sculpting.
    fn blend_card(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        /// The most objects offered at once: the selected one is always the first.
        const SHOWN: usize = 5;
        let choices = self.blend_choices(cx);
        let any_shape = self.session.shapes.build.pieces.iter().any(|piece| piece.shown);
        let mut chosen = None;
        theme::category(ui, "Blend into a Sculpt", ACCENT_SHAPES, "", true, |ui| {
            if let Some(name) = self.blending_into() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    theme::line(ui, &format!("Blending into {name}..."), theme::TEXT());
                });
                return;
            }
            theme::hint(ui, "Make the shapes part of an object you have sculpted. They add to it, cut it or press into it where they stand, and the rest of it keeps its sculpting exactly as it is.");
            if choices.is_empty() {
                theme::line(ui, "There is no other object in the scene to blend into.", theme::HINT());
            } else if !any_shape {
                theme::line(ui, "Place a shape on the object first.", theme::HINT());
            }
            for (at, (id, name)) in choices.iter().take(SHOWN).enumerate() {
                let style = ButtonStyle { icon: cx.icon("tool_sculpt"), active: (at == 0 && any_shape).then_some(ACCENT_SHAPES), ..Default::default() };
                let r = theme::button(ui, ui.available_width(), &format!("Blend into {name}"), style);
                let help = "Make the shapes part of this object. Only where they touch it is rebuilt; everywhere else it stays exactly as you sculpted it. Each shape does what its mode says: Add joins on, Cut carves out, Raise, Inset and Groove press into the surface. Ctrl+Z undoes it and gives the shapes back.";
                if theme::tip(r, cx.tips, help).clicked() {
                    chosen = Some((*id, name.clone()));
                }
            }
            if choices.len() > SHOWN {
                theme::line(ui, &format!("And {} more: select the one you want in the object list and it comes first.", choices.len() - SHOWN), theme::HINT());
            }
        });
        if let Some((id, name)) = chosen {
            match self.start_blend(cx, id) {
                Ok(()) => self.say(cx, format!("Blending the shapes into {name}..."), true),
                Err(e) => self.say(cx, e, false),
            }
        }
    }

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
        let mut take_out = false;
        let mut bend = false;
        let unit = cx.unit;
        let length = self.show_length(unit);
        let longest = self.longest(&piece);
        // The group it is in, by name, and whether it is the first shape of it.
        let of = self.session.shapes.group_of(index).map(|of| (self.session.shapes.group_name(of.id).to_owned(), self.session.shapes.members(of.id).first() == Some(&index)));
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
            if let Some((of, first)) = &of {
                let words = if *first && piece.mode != Mode::Add {
                    format!("In {of}, as its first shape: it has nothing to act on yet. Set it to Add, or move it down the group.")
                } else if *first {
                    format!("In {of}, as its first shape: the group's other shapes act on it. How the group joins the rest is the group's setting: click {of} in the list.")
                } else {
                    format!("In {of}: it acts only on the shapes above it in the group. What the group makes then joins the rest as one shape.")
                };
                theme::hint(ui, &words);
                let r = theme::button(ui, ui.available_width(), "Take Out of Group", ButtonStyle::default());
                take_out = theme::tip(r, cx.tips, "Take this shape out of its group. It goes just after the group in the list and acts on every shape above it again.").clicked();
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
                let width = theme::row_width(ui, JOINS.len(), gap);
                for (join, label, help) in JOINS {
                    let style = ButtonStyle { active: (piece.join == join).then_some(ACCENT_SHAPES), ..Default::default() };
                    let r = theme::button(ui, width, label, style);
                    if theme::tip(r, cx.tips, help).clicked() && piece.join != join {
                        self.panel_edit(cx, true, |shapes, _| group.iter().for_each(|&i| shapes.build.pieces[i].join = join));
                    }
                }
            });

            if piece.kind.is_drawn() {
                let drawing = piece.kind.drawing();
                theme::heading(
                    ui,
                    match drawing {
                        Drawing::Outline => "Outline",
                        Drawing::Profile => "Profile",
                        Drawing::Path => "Path",
                    },
                );
                if let Some(drawn) = crate::outline::board(ui, cx, &piece.outline, drawing) {
                    self.panel_edit(cx, drawn.fresh, |shapes, _| shapes.build.pieces[index].outline = drawn.outline);
                }
            }

            if piece.kind == Kind::Stamp {
                self.stamp_rows(ui, cx, index, &piece);
            }

            if piece.kind == Kind::Prism {
                let mut sides = piece.sides as f32;
                let r = theme::slider(ui, "Sides", &mut sides, MIN_SIDES as f32..=MAX_SIDES as f32, |v| format!("{:.0}", v.round()));
                if theme::tip(r, cx.tips, "How many flat sides the prism has: 3 is a triangle, 6 a hex nut, 8 an octagon.").changed() {
                    let n = sides.round().clamp(MIN_SIDES as f32, MAX_SIDES as f32) as u8;
                    self.panel_edit(cx, false, |shapes, _| shapes.build.pieces[index].sides = n);
                }
            }

            if piece.kind.has_arc() {
                let mut arc = piece.arc;
                let r = theme::slider(ui, "Arc", &mut arc, MIN_ARC..=FULL_ARC, |v| if v >= FULL_ARC - 0.5 { "Whole".to_owned() } else { format!("{:.0}\u{b0}", v.round()) });
                let help = "How much of the shape's turn is there, centred on its front. All the way up is the whole shape; half way is the front half. A Tube cut down to an arc is a curved plate.";
                if theme::tip(r, cx.tips, help).changed() {
                    let arc = arc.round().clamp(MIN_ARC, FULL_ARC);
                    self.panel_edit(cx, false, |shapes, _| group.iter().for_each(|&i| if shapes.build.pieces[i].kind.has_arc() { shapes.build.pieces[i].arc = arc }));
                }
            }

            if piece.kind.has_taper() {
                let mut taper = piece.taper;
                let r = theme::slider(ui, "Taper", &mut taper, 0.0..=1.0, percent);
                let help = if piece.kind == Kind::Pipe {
                    "Makes the pipe thinner towards the end of its path. All the way up brings it to a point: a horn, a tail."
                } else {
                    "Makes the top narrower than the bottom. All the way up brings it to a point."
                };
                if theme::tip(r, cx.tips, help).changed() {
                    self.panel_edit(cx, false, |shapes, _| group.iter().for_each(|&i| if shapes.build.pieces[i].kind.has_taper() { shapes.build.pieces[i].taper = taper }));
                }
            }

            if has_round(piece.kind) {
                let mut round = piece.round;
                // A pipe's round is how wide it bends at the corners of its path.
                let bends = piece.kind == Kind::Pipe;
                let label = if bends { "Bends" } else { "Round" };
                let r = if piece.fixed {
                    theme::slider(ui, label, &mut round, 0.0..=piece.round_most(), &length)
                } else {
                    theme::slider(ui, label, &mut round, 0.0..=1.0, percent)
                };
                let help = if bends {
                    "How wide the pipe bends at the corners of its path. All the way down is a sharp corner."
                } else {
                    "Rounds off the shape's own edges. All the way rounds a box into a pill."
                };
                if theme::tip(r, cx.tips, help).changed() {
                    self.panel_edit(cx, false, |shapes, _| group.iter().for_each(|&i| shapes.build.pieces[i].round = round));
                }
            }

            if piece.kind.has_bore() {
                let mut wall = piece.hollow;
                let pipe = piece.kind == Kind::Pipe;
                let radius = if pipe { piece.half.min_element() } else { piece.half.x.min(piece.half.z) };
                let length = self.show_length(unit);
                let r = theme::slider(ui, "Wall", &mut wall, 0.02..=1.0, move |v| if pipe && v >= 0.995 { "Solid".to_owned() } else { length(v * radius) });
                let help = if pipe {
                    "All the way up the pipe is a solid bar. Lower, it is hollow, open at both ends, with a wall this thick."
                } else {
                    "How thick the tube's wall is. All the way is a solid rod."
                };
                if theme::tip(r, cx.tips, help).changed() {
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
            self.repeat_rows(ui, cx, Repeated::Piece(index), piece.repeat, longest);

            // Bending is done to a whole group, even a group of one shape.
            let grouped = piece.group != 0 && group.len() == 1;
            let label = if grouped { "Bend or Twist Its Group" } else { "Bend, Twist or Taper" };
            let help = if grouped {
                "Picks the whole group this shape is in. Its card has Bend, Twist and Taper, which curve, turn and draw out the group as one solid piece."
            } else {
                "Curve it, twist it or draw it out to a point. This puts it in a group of its own (with any other shapes picked) and picks that group, whose card has Bend, Twist and Taper. Lettering can be curved round a ring, a square bar twisted, a plate with its rivets bent."
            };
            let r = theme::button(ui, ui.available_width(), label, ButtonStyle::default());
            bend = theme::tip(r, cx.tips, help).clicked();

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
        if bend {
            match self.bend_selected(cx) {
                Ok(text) => self.say(cx, text, true),
                Err(e) => self.say(cx, e, false),
            }
        }
        if take_out {
            match self.take_out_selected(cx) {
                Ok(text) => self.say(cx, text, true),
                Err(e) => self.say(cx, e, false),
            }
        }
    }

    /// Changes the group `id` through the panel.
    pub(crate) fn edit_group(&mut self, cx: &Ctx, fresh: bool, id: u32, change: impl FnOnce(&mut sculpt_solid::Group)) {
        self.panel_edit(cx, fresh, |shapes, _| {
            if let Some(group) = shapes.build.group_mut(id) {
                change(group);
            }
        });
    }

    /// The group picked whole: how what its shapes make joins the rest of the build, copies of the
    /// whole group, and taking it apart.
    fn group_card(&mut self, ui: &mut egui::Ui, cx: &mut Ctx, id: u32) {
        let Some(group) = self.session.shapes.build.group(id).copied() else { return };
        let name = self.session.shapes.group_name(id).to_owned();
        let members = self.session.shapes.members(id);
        let Some(lead) = members.first().and_then(|&first| self.session.shapes.build.pieces.get(first)).copied() else { return };
        let length = self.show_length(cx.unit);
        let longest = self.longest(&lead);
        let (mut ungroup, mut copy, mut delete, mut sit) = (false, false, false, false);
        theme::category_as(ui, "Selected Shape", "Selected Group", ACCENT_SHAPES, &name, true, |ui| {
            theme::line(ui, &format!("{name}: {} shape{}", members.len(), if members.len() == 1 { "" } else { "s" }), theme::TEXT());
            theme::hint(
                ui,
                "Its shapes act on each other first, so a cutter in it cuts only the group. What they make then joins the shapes above the group as one shape, the way chosen here. To change one of its shapes, click it in the list, or click it again in the view.",
            );
            let gap = 6.0;
            for row in Mode::ALL.chunks(3) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let width = theme::row_width(ui, 3, gap);
                    for &mode in row {
                        let style = ButtonStyle { icon: mode_icon(mode).and_then(|i| cx.icon(i)), active: (group.mode == mode).then_some(ACCENT_SHAPES), ..Default::default() };
                        let r = theme::button(ui, width, mode.name(), style);
                        if theme::tip(r, cx.tips, group_mode_tip(mode)).clicked() && group.mode != mode {
                            self.edit_group(cx, true, id, |group| group.mode = mode);
                        }
                    }
                });
            }
            if group.mode.has_depth() {
                let mut depth = group.depth;
                let r = theme::slider(ui, "Depth", &mut depth, 0.0..=longest * 0.5, &length);
                let help = match group.mode {
                    Mode::Raise => "How far the surface is lifted inside what the group makes.",
                    Mode::Inset => "How far the surface is sunk inside what the group makes.",
                    _ => "How deep the groove is cut.",
                };
                if theme::tip(r, cx.tips, help).changed() {
                    self.edit_group(cx, false, id, |group| group.depth = depth);
                }
                if group.mode == Mode::Groove {
                    let mut width = group.width;
                    let r = theme::slider(ui, "Width", &mut width, 0.0..=longest * 0.25, &length);
                    if theme::tip(r, cx.tips, "How wide the groove is.").changed() {
                        self.edit_group(cx, false, id, |group| group.width = width);
                    }
                }
            }
            let mut blend = group.blend;
            let r = if group.fixed {
                theme::slider(ui, "Blend", &mut blend, 0.0..=longest * 0.5, &length)
            } else {
                theme::slider(ui, "Blend", &mut blend, 0.0..=1.0, percent)
            };
            let help = "How what the group makes meets the shapes above the group: 0 is a crisp edge, more makes a wider, smoother join. The joins between the group's own shapes are theirs.";
            if theme::tip(r, cx.tips, help).changed() {
                self.edit_group(cx, false, id, |group| group.blend = blend);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let width = theme::row_width(ui, JOINS.len(), gap);
                for (join, label, help) in JOINS {
                    let style = ButtonStyle { active: (group.join == join).then_some(ACCENT_SHAPES), ..Default::default() };
                    let r = theme::button(ui, width, label, style);
                    if theme::tip(r, cx.tips, help).clicked() && group.join != join {
                        self.edit_group(cx, true, id, |group| group.join = join);
                    }
                }
            });
            self.repeat_rows(ui, cx, Repeated::Group(id), group.repeat, longest);
            self.bend_rows(ui, cx, id, &group);

            ui.add_space(4.0);
            let r = theme::button(ui, ui.available_width(), "Ungroup", ButtonStyle::default());
            let help = "Take the group apart. Its shapes stay where they are and each acts on every shape above it again; the first of them takes over how the group joined the rest. Ctrl+Z puts the group back.";
            ungroup = theme::tip(r, cx.tips, help).clicked();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let width = theme::row_width(ui, 3, gap);
                let r = theme::button(ui, width, "Set Down", ButtonStyle { badge: "S", ..Default::default() });
                sit = theme::tip(r, cx.tips, "Moves the whole group straight down until the bottom of its first shape rests on the shapes above the group in the list.").clicked();
                let r = theme::button(ui, width, "Copy", ButtonStyle { badge: "C", ..Default::default() });
                copy = theme::tip(r, cx.tips, "Make a copy of the whole group beside it, as a group of its own.").clicked();
                let r = theme::button(ui, width, "Delete", ButtonStyle { icon: cx.icon("trash"), badge: "Del", ..Default::default() });
                delete = theme::tip(r, cx.tips, "Delete the group and every shape in it. Ctrl+Z brings it back.").clicked();
            });
        });
        if ungroup {
            match self.ungroup_picked(cx) {
                Ok(text) => self.say(cx, text, true),
                Err(e) => self.say(cx, e, false),
            }
        }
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

    /// A repeat's rows, for the selected shape or the selected group: how many, in a line or round
    /// a circle, which way, how far apart.
    fn repeat_rows(&mut self, ui: &mut egui::Ui, cx: &mut Ctx, of: Repeated, repeat: Repeat, longest: f32) {
        // The first shape the repeat copies: a circle can go round the shape above that in the list.
        let (index, help) = match of {
            Repeated::Piece(index) => (index, "Copies of this shape, each doing what it does: rivets in a row, bolts round a flange, vent slots. Off is 1."),
            Repeated::Group(id) => (
                self.session.shapes.members(id).first().copied().unwrap_or(0),
                "Copies of the whole group, each doing what the group does: a row of bolts, each with its own slot cut in it. Off is 1.",
            ),
        };
        let mut count = repeat.count as f32;
        let r = theme::slider(ui, "Repeat", &mut count, 1.0..=MAX_REPEAT as f32, |v| if v.round() <= 1.0 { "Off".to_owned() } else { format!("{:.0}", v.round()) });
        if theme::tip(r, cx.tips, help).changed() {
            let n = count.round().clamp(1.0, MAX_REPEAT as f32) as u8;
            self.edit_repeat(cx, false, of, |repeat| repeat.count = n);
        }
        if !repeat.is_on() {
            return;
        }
        let kinds = ["In a Line", "Round a Circle"];
        let tips = ["The copies go in a row, a gap apart.", "The copies go round a circle about one of the object's axes."];
        let lit = RepeatKind::ALL.iter().position(|k| *k == repeat.kind);
        if let Some(i) = choice_row(ui, cx, "", &kinds, lit, &tips) {
            let kind = RepeatKind::ALL[i];
            self.edit_repeat(cx, true, of, |repeat| repeat.kind = kind);
        }
        let (caption, tips) = match repeat.kind {
            RepeatKind::Line => ("Along", ["Along the object's left-right (X) axis.", "Along the object's up-down (Y) axis.", "Along the object's front-back (Z) axis."]),
            RepeatKind::Circle => ("Round", ["Round the object's left-right (X) axis.", "Round the object's up-down (Y) axis.", "Round the object's front-back (Z) axis."]),
        };
        if let Some(axis) = choice_row(ui, cx, caption, &["X", "Y", "Z"], Some(repeat.axis as usize), &tips) {
            self.edit_repeat(cx, true, of, |repeat| repeat.axis = axis as u8);
        }
        match repeat.kind {
            RepeatKind::Line => {
                let mut spacing = repeat.spacing;
                let length = self.show_length(cx.unit);
                let r = theme::slider(ui, "Gap", &mut spacing, -longest..=longest, &length);
                if theme::tip(r, cx.tips, "How far apart the copies are, middle to middle. Below zero they go the other way.").changed() {
                    self.edit_repeat(cx, false, of, |repeat| repeat.spacing = spacing);
                }
            }
            RepeatKind::Circle => {
                let mut span = repeat.span;
                let r = theme::slider(ui, "Spread", &mut span, 1.0..=360.0, |v| format!("{:.0} deg", v.round()));
                if theme::tip(r, cx.tips, "How far round the copies go: 360 is all the way round, evenly; less is an arc with a copy at each end.").changed() {
                    let span = span.round().clamp(1.0, 360.0);
                    self.edit_repeat(cx, false, of, |repeat| repeat.span = span);
                }
                let above = index.checked_sub(1).and_then(|i| self.session.shapes.build.pieces.get(i)).map(|p| p.position);
                let centred_on_above = above.is_some_and(|p| p.distance(repeat.centre) < 1e-5);
                let lit = if repeat.centre == Vec3::ZERO { Some(0) } else if centred_on_above { Some(1) } else { None };
                let tips = ["The circle goes round the object's middle.", "The circle goes round the middle of the shape just above this one in the list: bolts round a flange you made first."];
                if let Some(i) = choice_row(ui, cx, "About", &["Middle", "Shape Above"], lit, &tips) {
                    match (i, above) {
                        (0, _) => self.edit_repeat(cx, true, of, |repeat| repeat.centre = Vec3::ZERO),
                        (_, Some(centre)) => self.edit_repeat(cx, true, of, |repeat| repeat.centre = centre),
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
        // In a bent group the numbers are those of the shape as it was made.
        if crate::bend::warp_of(&self.session.shapes, index).is_some() {
            theme::hint(ui, "Its group is bent: these are the size and place it was made with, before the bend. Move it in the view to put it where you see it.");
        }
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
            /// The row of this shape (or with `true` last, its whole group) one place down, or up.
            Move(usize, bool, bool),
            PickGroup(u32),
            ShowGroup(u32),
            Group,
            Ungroup,
        }
        let mut act = None;
        let picked = self.session.group();
        let whole = self.session.picked_group();
        let rows = self.session.shapes.rows();
        let groups = self.session.shapes.build.groups.len();
        let summary = if groups == 0 { count.to_string() } else { format!("{count} in {groups} group{}", if groups == 1 { "" } else { "s" }) };
        let in_a_group = whole.is_some() || self.session.selected.is_some_and(|index| self.session.shapes.group_of(index).is_some());
        theme::category(ui, "Shapes", ACCENT_SHAPES, &summary, true, |ui| {
            theme::line(ui, "Each shape acts on the ones above it. Shift+click to pick more than one.", theme::HINT());
            for (at, (group, places)) in rows.iter().enumerate() {
                let (first_row, last_row) = (at == 0, at + 1 == rows.len());
                let of = group.and_then(|id| self.session.shapes.build.group(id)).copied();
                if let Some(of) = of {
                    let note = format!("{} shape{}", places.len(), if places.len() == 1 { "" } else { "s" });
                    let clicks = list_row(
                        ui,
                        cx,
                        ListRow {
                            name: self.session.shapes.group_name(of.id),
                            icon: None,
                            heads_group: true,
                            in_group: false,
                            shown: of.shown,
                            picked: whole == Some(of.id),
                            quiet: false,
                            mode: of.mode,
                            copies: of.repeat.count,
                            note: &note,
                            can_up: !first_row,
                            can_down: !last_row,
                            tips: [
                                "Show or hide the whole group. Hidden, none of its shapes takes part in the object.",
                                "Move the whole group up the list.",
                                "Move the whole group down the list: it then acts on more of the shapes.",
                            ],
                        },
                    );
                    if clicks.eye {
                        act = Some(Act::ShowGroup(of.id));
                    } else if clicks.up || clicks.down {
                        act = Some(Act::Move(places.start, clicks.down, true));
                    } else if clicks.row {
                        act = Some(Act::PickGroup(of.id));
                    }
                }
                for index in places.clone() {
                    let piece = self.session.shapes.build.pieces[index];
                    let selected = picked.contains(&index);
                    let (can_up, can_down) = if of.is_some() { (index > places.start, index + 1 < places.end) } else { (!first_row, !last_row) };
                    let tips = if of.is_some() {
                        [
                            "Show or hide this shape. A hidden shape takes no part in the object.",
                            "Move it up its group.",
                            "Move it down its group: it then acts on more of the group's shapes.",
                        ]
                    } else {
                        ["Show or hide this shape. A hidden shape takes no part in the object.", "Move it up the list.", "Move it down the list: it then acts on more of the shapes."]
                    };
                    let clicks = list_row(
                        ui,
                        cx,
                        ListRow {
                            name: &self.session.shapes.names[index],
                            icon: cx.icon(icon_name(piece.kind)),
                            heads_group: false,
                            in_group: of.is_some(),
                            // A shape of a hidden group reads as hidden too.
                            shown: piece.shown && of.is_none_or(|of| of.shown),
                            picked: selected && whole.is_none(),
                            quiet: selected && whole.is_some(),
                            mode: piece.mode,
                            copies: piece.repeat.count,
                            note: "",
                            can_up,
                            can_down,
                            tips,
                        },
                    );
                    if clicks.eye {
                        act = Some(Act::Show(index));
                    } else if clicks.up || clicks.down {
                        act = Some(Act::Move(index, clicks.down, false));
                    } else if clicks.row {
                        act = Some(if ui.input(|i| i.modifiers.shift) { Act::Toggle(index) } else { Act::Select(index) });
                    }
                }
            }
            let gap = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let width = theme::row_width(ui, 2, gap);
                ui.add_enabled_ui(!picked.is_empty() && whole.is_none(), |ui| {
                    let r = theme::button(ui, width, "Group", ButtonStyle { badge: "G", ..Default::default() });
                    let help = "Make a group of the picked shapes (Shift+click picks several). They act on each other first, so a cutter among them cuts only them; what they make then joins the rest as one shape. A bolt with a slot in its head, a pocket with an island left in it. Picked together with shapes of a group, the other shapes join that group.";
                    if theme::tip(r, cx.tips, help).clicked() {
                        act = Some(Act::Group);
                    }
                });
                ui.add_enabled_ui(in_a_group, |ui| {
                    let r = theme::button(ui, width, "Ungroup", ButtonStyle::default());
                    let help = "Take apart the picked group, or the group the picked shape is in. Its shapes stay where they are and each acts on every shape above it again.";
                    if theme::tip(r, cx.tips, help).clicked() {
                        act = Some(Act::Ungroup);
                    }
                });
            });
        });
        match act {
            Some(Act::Select(index)) => {
                // Clicked again, a shape picked on its own is let go; one picked with its whole group
                // becomes the one picked.
                let again = self.session.selected == Some(index) && whole.is_none();
                self.session.pick_one(if again { None } else { Some(index) });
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
            Some(Act::Move(index, down, whole)) => {
                self.move_row(cx, index, down, whole);
            }
            Some(Act::PickGroup(id)) => {
                if whole == Some(id) {
                    self.session.pick_one(None);
                } else {
                    self.session.pick_group(id);
                }
                self.armed = None;
            }
            Some(Act::ShowGroup(id)) => self.panel_edit(cx, true, |shapes, _| {
                if let Some(group) = shapes.build.group_mut(id) {
                    group.shown = !group.shown;
                }
            }),
            Some(Act::Group) => match self.group_selected(cx) {
                Ok(text) => self.say(cx, text, true),
                Err(e) => self.say(cx, e, false),
            },
            Some(Act::Ungroup) => match self.ungroup_picked(cx) {
                Ok(text) => self.say(cx, text, true),
                Err(e) => self.say(cx, e, false),
            },
            None => {}
        }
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
