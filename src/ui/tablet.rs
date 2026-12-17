//! Tablet Mode: the interface laid out for fingers and a pen, with no
//! keyboard, the way the sculpting apps made for tablets lay theirs out
//! (Nomad Sculpt above all; ZBrush for iPad's modifier buttons too).
//!
//! - Down the left, for the hand that is not holding the pen: tall Size and
//!   Strength sliders (drag up or down anywhere on one), then the buttons
//!   that stand in for the keys held while sculpting (Smooth for Shift,
//!   Sub / Erase for Ctrl, Mask for M), then Undo and Redo.
//! - Down the right, under the view gizmo: the brushes pinned to the wheel,
//!   big enough to tap, and All Brushes for the rest.
//! - Along the top: Menu (both panels, everything the desktop layout has),
//!   Scene (the Scene panel alone: the objects, Look, File), Tools, Save,
//!   Mirror, Mesh (levels, Remesh, Dyntopo), View (turn to a side, Frame,
//!   the look, the size of the interface) and Desktop (back to the desktop
//!   layout). On a narrow screen (a tablet held upright) they go in two rows.
//! - Under them, while a tool other than the brushes is up: Shift and Ctrl,
//!   which hold or latch as Smooth and Sub do, for what a tool does with a
//!   key held. While the Scene panel is up: Add to Selection, Local View,
//!   Hide Others and Show All.
//! - While mask painting, a row of the mask's actions along the bottom, Box
//!   (a drag masks a box, as Shift and a drag do) first.
//! - While a text box is being typed in, a keyboard along the bottom.
//!
//! With a tool up, the pen held still on the view for half a second is a
//! right-click there (deletes a point, cancels a ruler), and a ring fills
//! under it while it waits. A finger tapped twice on empty space frames the
//! model.
//!
//! The panels are put away while sculpting; a tool other than the brushes
//! (Transform, SSpheres, a hosted tool) brings the left one back, since its
//! settings live there. The modifier buttons latch: tap once and every
//! stroke works that way until tapped again. Held down with a finger while
//! the pen draws, Smooth and Sub work only for as long as they are held,
//! as the keys do. Those two buttons and the keyboard's keys are not egui's
//! to press: a finger resting on an egui button would make the pen's stroke
//! a press on the interface too, and a tap on a key would take the focus
//! from the text box. So each frame this file lists where they are
//! ([`Claim`], `UiState::tablet_claims`), and the app takes a press there
//! before egui sees it (`app/tablet.rs`).

use egui::{Align2, Color32, Id, Order, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};

use super::panels::{GIZMO_SIZE, LEFT_WIDTH, MARGIN, RIGHT_WIDTH};
use super::theme::{self, ACCENT, ButtonStyle};
use super::{UiState, tip};
use crate::doc::{Action, Doc, Tool};
use crate::sculpt::Brush;

/// What Tablet Mode keeps: whether it is on (kept in the settings file) and
/// the state of its buttons (not kept).
#[derive(Clone, Copy, Debug, Default)]
pub struct Tablet {
    pub on: bool,
    /// Smooth latched: strokes smooth, as with Shift held.
    pub smooth: bool,
    /// Sub latched: strokes work the other way, as with Ctrl held (a mask
    /// is rubbed out).
    pub invert: bool,
    /// Smooth and Sub held down by a finger this moment (app/tablet.rs).
    pub held_smooth: bool,
    pub held_invert: bool,
    /// Menu: both panels are up.
    pub menu: bool,
    /// Scene: the Scene panel (right) is up on its own.
    pub scene: bool,
    pub popup: Popup,
    /// The keyboard's Shift: the next letter is a capital.
    pub caps: bool,
    /// The keyboard up with no text box, for a screenshot run (`--demo-ui tablet=keyboard`).
    pub keyboard_demo: bool,
    /// The tool that was up when the Tools window opened: it closes as soon
    /// as another is picked.
    tools_when_opened: Option<(Tool, Option<usize>)>,
    /// Shift and Ctrl for a tool other than the brushes: latched, or held
    /// down by a finger this moment (app/tablet.rs).
    pub shift: bool,
    pub ctrl: bool,
    pub held_shift: bool,
    pub held_ctrl: bool,
    /// Box, while mask painting: a drag masks a box, as Shift and a drag do.
    pub box_mask: bool,
    /// Add to Selection: a tap on an object (or its row) adds it, as Ctrl
    /// and a click do.
    pub add_select: bool,
    /// A button that asks the app for what only it can do, for the next frame.
    pub ask: Option<Ask>,
    /// The pen held still with a tool up: where, in points, and how far to
    /// a right-click (0 to 1).
    pub hold: Option<(egui::Pos2, f32)>,
    /// The screen is too narrow for both panels (a tablet held upright):
    /// one at a time. Found as the bars are drawn.
    pub narrow: bool,
    /// Where the bars along the top end, downward, in points: windows open
    /// under them.
    below: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Popup {
    #[default]
    None,
    Brushes,
    Tools,
    /// The brush's settings: the desktop layout's Brush tab.
    Brush,
    /// The Mesh tab, with levels, Remesh and Dyntopo first.
    Mesh,
    /// The Symmetry card.
    Mirror,
    /// Turn to a side, Frame, the size of the interface, and the Look tab.
    View,
}

/// What a Tablet Mode button asks of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Only the selected objects shown, the camera left where it is; again to come back (/).
    LocalView,
    /// Hide every object but the selected ones (Shift+H).
    HideOthers,
    /// Show every object (Alt+H).
    ShowAll,
}

impl Tablet {
    /// Whether the left and the right panel are up. On a narrow screen the
    /// Scene panel, asked for, puts the left one away, and Menu brings up
    /// the left one alone.
    pub fn panels(&self, tool: Tool) -> (bool, bool) {
        let left = self.menu || tool != Tool::Sculpt;
        if self.narrow {
            return (left && !self.scene, self.scene);
        }
        (left, self.menu || self.scene)
    }

    /// Strokes smooth: Smooth latched or held.
    pub fn smoothing(&self) -> bool {
        self.smooth || self.held_smooth
    }

    /// Strokes work the other way: Sub latched or held.
    pub fn inverting(&self) -> bool {
        self.invert || self.held_invert
    }

    /// Shift for a tool: latched or held.
    pub fn shifting(&self) -> bool {
        self.shift || self.held_shift
    }

    /// Ctrl for a tool: latched or held.
    pub fn ctrling(&self) -> bool {
        self.ctrl || self.held_ctrl
    }

    /// Back to the desktop layout, every latch let go.
    pub fn leave(&mut self) {
        *self = Tablet::default();
    }
}

/// A place on the screen the app takes presses at before egui (see the top
/// of this file).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    Smooth,
    Invert,
    /// Shift and Ctrl, for a tool other than the brushes.
    Shift,
    Ctrl,
    Key(Key),
}

/// A key of the on-screen keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    /// Enter: takes what was typed.
    Done,
    Shift,
    Space,
    /// Escape: puts the text box away.
    Hide,
}

/// The colour the Smooth button lights in: the cursor's for smoothing.
const SMOOTH: Color32 = super::overlay_colors::SMOOTH;
/// A button of the columns and of the top bar, in points: well over the
/// 44 a fingertip needs.
const BUTTON: Vec2 = vec2(76.0, 52.0);
const TOP_BUTTON: Vec2 = vec2(76.0, 44.0);
const GAP: f32 = 6.0;
/// The inside margin of the plates the bars sit on.
const PAD: f32 = 6.0;
/// A brush's tile on the right, and in the All Brushes window.
const BRUSH_TILE: Vec2 = vec2(76.0, 60.0);
const GRID_TILE: Vec2 = vec2(88.0, 66.0);

/// Where the view gizmo goes while the brushes are down the right: beside
/// them, at the top, so the brushes have the whole height.
pub fn gizmo_origin(screen: Rect) -> egui::Pos2 {
    let column = BRUSH_TILE.x + 2.0 * PAD;
    pos2(screen.right() - MARGIN - column - 14.0 - GIZMO_SIZE.x, screen.top() + 14.0)
}

/// Draws Tablet Mode's bars over the view. `folded` says which panels are
/// down this frame (see [`Tablet::panels`]).
pub fn show(ctx: &egui::Context, doc: &mut Doc, state: &mut UiState, folded: [bool; 2], actions: &mut Vec<Action>) {
    state.tablet_claims.clear();
    doc.opts.tablet.narrow = ctx.content_rect().width() < LEFT_WIDTH + RIGHT_WIDTH + 420.0;
    let left_panel = !folded[0];
    let mut below = top_bar(ctx, doc, state, folded, actions);
    if let Some(strip) = strip(ctx, doc, state, left_panel, below) {
        below = strip;
    }
    doc.opts.tablet.below = below;
    if !left_panel {
        left_column(ctx, doc, state, below, actions);
    }
    if folded[1] {
        brush_column(ctx, doc, state, actions);
    }
    if doc.sculptor.settings.mask_mode && doc.tool == Tool::Sculpt {
        mask_row(ctx, doc, actions);
    }
    match doc.opts.tablet.popup {
        Popup::None => {}
        Popup::Brushes => brushes_window(ctx, doc, state, actions),
        Popup::Tools => tools_window(ctx, doc, state, actions),
        Popup::Brush => page_window(ctx, doc, state, actions, "Brush Settings", super::brush_page),
        Popup::Mesh => mesh_window(ctx, doc, state, actions),
        Popup::Mirror => page_window(ctx, doc, state, actions, "Mirror", |ui, doc, _, actions| super::symmetry::card(ui, doc, actions)),
        Popup::View => view_window(ctx, doc, state, actions),
    }
    if let Some((at, done)) = doc.opts.tablet.hold {
        hold_ring(ctx, at, done);
    }
    if ctx.text_edit_focused() || doc.opts.tablet.keyboard_demo {
        keyboard(ctx, doc, state);
    }
}

/// The ring that fills under the pen held still with a tool up: full, it is
/// a right-click.
fn hold_ring(ctx: &egui::Context, at: egui::Pos2, done: f32) {
    let painter = ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::new("tablet_hold")));
    let r = 22.0;
    painter.circle_stroke(at, r, Stroke::new(5.0, Color32::from_black_alpha(120)));
    let steps = 40;
    let points: Vec<egui::Pos2> = (0..=steps)
        .map(|k| {
            let a = -std::f32::consts::FRAC_PI_2 + done.clamp(0.0, 1.0) * std::f32::consts::TAU * k as f32 / steps as f32;
            at + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    painter.add(egui::Shape::line(points, Stroke::new(3.0, ACCENT())));
}

/// A plate in the panels' colour with `body` on it, at `at` (its corner
/// given by `pivot`).
fn plate(ctx: &egui::Context, id: &str, at: egui::Pos2, pivot: Align2, body: impl FnOnce(&mut egui::Ui)) -> Rect {
    egui::Area::new(Id::new(id))
        .order(Order::Middle)
        .fade_in(false)
        .pivot(pivot)
        .fixed_pos(at)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::PANEL())
                .corner_radius(12.0)
                .stroke(theme::hairline())
                .inner_margin(egui::Margin::same(PAD as i8))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(GAP);
                    body(ui)
                });
        })
        .response
        .rect
}

/// A big tile: icon over a word. Dimmed and deaf when `enabled` is false.
fn big(ui: &mut egui::Ui, size: Vec2, icon: Option<egui::TextureId>, word: &str, lit: Option<Color32>, enabled: bool) -> egui::Response {
    ui.scope(|ui| {
        if !enabled {
            ui.disable();
            ui.multiply_opacity(0.4);
        }
        theme::tile(ui, size, icon, word, "", lit)
    })
    .inner
}

/// The buttons along the top, in order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Top {
    Menu,
    Scene,
    Tools,
    Save,
    Mirror,
    Mesh,
    View,
    Desktop,
}

const TOP: [Top; 8] = [Top::Menu, Top::Scene, Top::Tools, Top::Save, Top::Mirror, Top::Mesh, Top::View, Top::Desktop];

/// Opens `popup`, or puts it away if it is up; the panels go away for it.
fn toggle(t: &mut Tablet, popup: Popup) {
    t.popup = if t.popup == popup { Popup::None } else { popup };
    if t.popup != Popup::None {
        (t.menu, t.scene) = (false, false);
    }
}

/// The buttons along the top: at the left of the screen, or beside the left
/// panel while it is up, in as many rows as the room before the view gizmo
/// takes. Returns where they end, downward.
fn top_bar(ctx: &egui::Context, doc: &mut Doc, state: &UiState, folded: [bool; 2], actions: &mut Vec<Action>) -> f32 {
    let screen = ctx.content_rect();
    let left = screen.left() + MARGIN + if folded[0] { 0.0 } else { LEFT_WIDTH + MARGIN };
    let gizmo = if folded[1] { gizmo_origin(screen) } else { super::panels::gizmo_origin(screen, false) };
    let room = gizmo.x - 12.0 - left - 2.0 * PAD + GAP;
    let per_row = ((room / (TOP_BUTTON.x + GAP)).floor() as usize).clamp(2, TOP.len());
    // Rows as even as they can be: four and four, not seven and one.
    let rows = TOP.len().div_ceil(per_row);
    let per_row = TOP.len().div_ceil(rows);
    let rect = plate(ctx, "tablet_top", pos2(left, screen.top() + MARGIN), Align2::LEFT_TOP, |ui| {
        for row in TOP.chunks(per_row) {
            ui.horizontal(|ui| {
                for &button in row {
                    top_button(ui, button, doc, state, actions);
                }
            });
        }
    });
    rect.bottom()
}

fn top_button(ui: &mut egui::Ui, button: Top, doc: &mut Doc, state: &UiState, actions: &mut Vec<Action>) {
    let tips = doc.opts.tooltips;
    let style = |active: bool, icon: Option<egui::TextureId>| ButtonStyle {
        icon,
        active: active.then_some(ACCENT()),
        height: TOP_BUTTON.y,
        ..Default::default()
    };
    let w = TOP_BUTTON.x;
    let t = &mut doc.opts.tablet;
    match button {
        Top::Menu => {
            let menu = theme::button(ui, w, if t.menu { "Close" } else { "Menu" }, style(t.menu, None));
            if tip(menu, tips, "Bring up both panels: every card the desktop layout has (Mesh, Look, File, Settings...). Tap again to put them away.").clicked() {
                t.menu = !t.menu;
                t.scene = false;
                t.popup = Popup::None;
            }
        }
        Top::Scene => {
            let scene_up = t.scene || t.menu;
            let scene = theme::button(ui, w, "Scene", style(scene_up, None));
            let help = "The Scene panel on its own, at the right: add shapes, pick, show, hide, copy and delete objects, and its Look, File and Settings tabs. Tap again to put it away.";
            if tip(scene, tips, help).clicked() {
                if scene_up {
                    (t.scene, t.menu) = (false, false);
                } else {
                    t.scene = true;
                    doc.opts.tabs.scene = super::tabs::Scene::Objects;
                }
                t.popup = Popup::None;
            }
        }
        Top::Tools => {
            let lit = doc.tool != Tool::Sculpt || t.popup == Popup::Tools;
            let tools = theme::button(ui, w, "Tools", style(lit, state.assets.icon("tool_transform")));
            if tip(tools, tips, "Transform, SSpheres and the other tools. A tool's settings come up on the left; tap a brush to sculpt again.").clicked() {
                toggle(t, Popup::Tools);
                t.tools_when_opened = Some((doc.tool, doc.tools.active(doc.tool)));
            }
        }
        Top::Save => {
            let help = if state.unsaved {
                "Save the scene (lit: there are changes not saved yet). A scene never saved asks where to put it. Save As is on the File tab (Scene)."
            } else {
                "Save the scene. Everything is saved now. Save As is on the File tab (Scene)."
            };
            if tip(theme::button(ui, w, "Save", style(state.unsaved, None)), tips, help).clicked() {
                doc.opts.tablet.popup = Popup::None;
                actions.push(Action::Save);
            }
        }
        Top::Mirror => {
            let mirrored = doc.scene.active_symmetry().mirror.iter().any(|&m| m);
            let mirror = theme::button(ui, w, "Mirror", style(mirrored || t.popup == Popup::Mirror, state.assets.icon("mirror")));
            if tip(mirror, tips, "Symmetry: strokes on one side are mirrored on the other, across X, Y or Z, or repeated round an axis. Lit while any is on.").clicked() {
                toggle(t, Popup::Mirror);
            }
        }
        Top::Mesh => {
            let mesh = theme::button(ui, w, "Mesh", style(t.popup == Popup::Mesh, None));
            if tip(mesh, tips, "Subdivision levels, Remesh, Dyntopo, Decimate, masks and the rest of the Mesh tab.").clicked() {
                toggle(t, Popup::Mesh);
            }
        }
        Top::View => {
            let view = theme::button(ui, w, "View", style(t.popup == Popup::View, None));
            if tip(view, tips, "Turn the view to the front, side or top, frame the model, change how it looks, and make the buttons bigger or smaller.").clicked() {
                toggle(t, Popup::View);
            }
        }
        Top::Desktop => {
            let desktop = theme::button(ui, w, "Desktop", style(false, None));
            if tip(desktop, tips, "Leave Tablet Mode: back to the panels laid out for a mouse and keyboard.").clicked() {
                doc.opts.tablet.leave();
            }
        }
    }
}

/// The row under the top bar: Shift and Ctrl while a tool other than the
/// brushes is up, and the selection's buttons while the Scene panel is up.
/// Returns where it ends, downward, if it is there.
fn strip(ctx: &egui::Context, doc: &mut Doc, state: &mut UiState, left_panel: bool, below: f32) -> Option<f32> {
    let t = doc.opts.tablet;
    let tools = doc.tool != Tool::Sculpt;
    let scene = t.scene || t.menu;
    if !tools && !scene {
        return None;
    }
    let screen = ctx.content_rect();
    let left = screen.left() + MARGIN + if left_panel { LEFT_WIDTH + MARGIN } else { 0.0 };
    let right_folded = !(t.scene || t.menu) || t.narrow && !t.scene;
    let gizmo = if right_folded { gizmo_origin(screen) } else { super::panels::gizmo_origin(screen, false) };
    // Beside the view gizmo; on a narrow screen under it, the width the
    // panel or the brushes leave.
    let (limit, top) = if t.narrow {
        let side = if right_folded { BRUSH_TILE.x + 2.0 * PAD } else { RIGHT_WIDTH };
        (screen.right() - 2.0 * MARGIN - side, (below + 6.0).max(gizmo.y + 345.0))
    } else {
        (gizmo.x - 12.0, below + 6.0)
    };
    let room = (limit - left - 2.0 * PAD).max(2.0 * TOP_BUTTON.x + GAP);
    let tips = doc.opts.tooltips;
    let mut claims = Vec::new();
    let rect = plate(ctx, "tablet_strip", pos2(left, top), Align2::LEFT_TOP, |ui| {
        ui.set_max_width(room);
        ui.horizontal_wrapped(|ui| {
            let style = |lit: Option<Color32>| ButtonStyle { active: lit, height: TOP_BUTTON.y, ..Default::default() };
            if tools {
                let shift = theme::button(ui, TOP_BUTTON.x, "Shift", style(t.shifting().then_some(theme::KEY)));
                if t.popup == Popup::None {
                    claims.push((shift.rect, Claim::Shift));
                }
                let help = "Works as holding Shift does with this tool (its card says what Shift does: draw straight, extend the end, one sphere only...). Hold it with a finger while the pen works, or tap to keep it on.";
                if tip(shift, tips, help).clicked() {
                    doc.opts.tablet.shift = !t.shift;
                }
                let ctrl = theme::button(ui, TOP_BUTTON.x, "Ctrl", style(t.ctrling().then_some(theme::KEY)));
                if t.popup == Popup::None {
                    claims.push((ctrl.rect, Claim::Ctrl));
                }
                let help = "Works as holding Ctrl does with this tool (draw in mid-air, place a ruler off the surface, remove instead of add...). Hold it with a finger while the pen works, or tap to keep it on.";
                if tip(ctrl, tips, help).clicked() {
                    doc.opts.tablet.ctrl = !t.ctrl;
                }
            }
            if scene {
                if tools {
                    ui.add_space(10.0);
                }
                let add = theme::button(ui, 110.0, "Add to Selection", style(t.add_select.then_some(ACCENT())));
                let help = "While lit, tapping an object (in the view with Transform, or its row in the list) adds it to the selection instead of picking it alone.";
                if tip(add, tips, help).clicked() {
                    doc.opts.tablet.add_select = !t.add_select;
                }
                let asks = [
                    ("Local View", Ask::LocalView, "Show only the selected objects, to work on them alone; tap again to bring the rest back. The view stays where it is."),
                    ("Hide Others", Ask::HideOthers, "Hide every object except the selected ones."),
                    ("Show All", Ask::ShowAll, "Show every object again."),
                ];
                for (label, ask, help) in asks {
                    if tip(theme::button(ui, 96.0, label, style(None)), tips, help).clicked() {
                        doc.opts.tablet.ask = Some(ask);
                    }
                }
            }
        });
    });
    state.tablet_claims.extend(claims);
    Some(rect.bottom())
}

/// Size and Strength, the modifier buttons, Undo and Redo, down the left.
fn left_column(ctx: &egui::Context, doc: &mut Doc, state: &mut UiState, below: f32, actions: &mut Vec<Action>) {
    let screen = ctx.content_rect();
    let top = below + 10.0;
    // Five buttons and a gap under the sliders; the sliders take what is left.
    let buttons = 5.0 * (BUTTON.y + GAP) + 10.0;
    let slider_height = (screen.bottom() - MARGIN - top - 2.0 * PAD - buttons - GAP).clamp(110.0, 300.0);
    let tips = doc.opts.tooltips;
    let viewport_height = screen.height() * ctx.pixels_per_point();
    let mut claims = Vec::new();
    let mut sizing = None;
    plate(ctx, "tablet_left", pos2(screen.left() + MARGIN, top), Align2::LEFT_TOP, |ui| {
        ui.set_width(BUTTON.x);
        let s = &mut doc.sculptor.settings;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = (BUTTON.x - 4.0) * 0.5;
            // Size: equal travel is an equal share bigger or smaller.
            let (min, max) = s.size_range(viewport_height);
            let (low, high) = (min.max(1e-6).ln(), max.max(min * 1.0001).ln());
            let mut t = (s.size().clamp(min, max).ln() - low) / (high - low);
            let shown = super::brush_size::shown(s).trim_end_matches(" px").to_owned();
            let size = vertical_slider(ui, vec2(w, slider_height), "Size", &shown, &mut t);
            if tip(size.clone(), tips, "Brush size: drag up for bigger, down for smaller, anywhere on the bar.").dragged() {
                s.set_size((low + t * (high - low)).exp(), viewport_height);
                sizing = Some(false);
            }
            let strength = &mut s.current_mut().strength;
            let mut t = (*strength - 0.01) / 0.99;
            let shown = format!("{:.0}", *strength * 100.0);
            let bar = vertical_slider(ui, vec2(w, slider_height), "Str", &shown, &mut t);
            if tip(bar.clone(), tips, "How hard the brush works: drag up for stronger, down for gentler, anywhere on the bar.").dragged() {
                *strength = (0.01 + t * 0.99).clamp(0.01, 1.0);
                sizing = Some(true);
            }
        });

        let t = doc.opts.tablet;
        let s = &mut doc.sculptor.settings;
        let mask = s.mask_mode;
        let paints = s.brush == Brush::Paint;
        let smooth = big(ui, BUTTON, state.assets.icon("brush_smooth"), "Smooth", (t.smoothing() && !mask && !paints).then_some(SMOOTH), !mask && !paints);
        // A finger on it is the app's, before egui's (see the top of this file).
        if t.popup == Popup::None && !mask && !paints {
            claims.push((smooth.rect, Claim::Smooth));
        }
        if tip(smooth, tips, "While this is lit every stroke smooths, as holding Shift does. Tap again to sculpt with the brush.").clicked() {
            doc.opts.tablet.smooth = !t.smooth;
        }
        let positive = s.current().positive || !s.brush.has_polarity();
        let (word, icon) = if mask {
            ("Erase", "polarity_sub")
        } else if positive {
            ("Sub", "polarity_sub")
        } else {
            ("Add", "polarity_add")
        };
        let flips = mask || s.brush.has_polarity() || s.brush == Brush::Pinch;
        let invert = big(ui, BUTTON, state.assets.icon(icon), word, (t.inverting() && flips).then_some(theme::SUB), flips);
        if t.popup == Popup::None && flips {
            claims.push((invert.rect, Claim::Invert));
        }
        if tip(invert, tips, "While this is lit every stroke works the other way, as holding Ctrl does: digs in instead of building up, or rubs out the mask.").clicked() {
            doc.opts.tablet.invert = !t.invert;
        }
        let masking = big(ui, BUTTON, state.assets.icon("brush_mask"), "Mask", mask.then_some(theme::MASK), true);
        if tip(masking, tips, "Paint a mask that protects the surface from brushes. Tap again, or pick a brush, to sculpt.").clicked() {
            s.mask_mode = !mask;
        }
        ui.add_space(10.0);
        let undo = big(ui, BUTTON, state.assets.icon("undo"), "Undo", None, doc.can_undo());
        if tip(undo, tips, "Step back. A quick tap with two fingers on the model does it too.").clicked() {
            actions.push(Action::Undo);
        }
        let redo = big(ui, BUTTON, state.assets.icon("redo"), "Redo", None, doc.can_redo());
        if tip(redo, tips, "Step forward again. A quick tap with three fingers does it too.").clicked() {
            actions.push(Action::Redo);
        }
    });
    state.tablet_claims.extend(claims);
    if let Some(strength) = sizing {
        preview_ring(ctx, &doc.sculptor.settings, strength);
    }
}

/// While the Size or Strength bar is dragged: the brush's ring in the
/// middle of the view, as big as it will be on screen, with the number
/// beside it (and, for Strength, the disc that shows it), as holding S or F
/// shows them under the pointer.
fn preview_ring(ctx: &egui::Context, s: &crate::sculpt::Settings, strength: bool) {
    let ppp = ctx.pixels_per_point();
    let readout = if strength {
        format!("Strength {:.0}%", s.current().strength * 100.0)
    } else {
        format!("Size {}", super::brush_size::shown(s))
    };
    let tint = if s.mask_mode { theme::MASK } else { super::overlay_colors::ADD };
    super::overlay::cursor(
        ctx,
        &super::Cursor {
            visible: true,
            center: ctx.content_rect().center(),
            radius: s.radius_px / ppp,
            tint,
            dashed: false,
            inner: 0.5,
            inner_bold: false,
            strength: strength.then(|| s.current().strength),
            tether: None,
            pivot: None,
            alpha: None,
            readout: Some(readout),
        },
    );
}

/// A tall bar that a drag up or down anywhere on moves (not jumps): a
/// fingertip hides where it lands, so the value goes with the drag. `t` is
/// 0 at the bottom and 1 at the top.
fn vertical_slider(ui: &mut egui::Ui, size: Vec2, label: &str, readout: &str, t: &mut f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::drag());
    if response.dragged() {
        // A little slower than the pointer, for a steady hand.
        *t = (*t - response.drag_delta().y / (rect.height() * 1.25)).clamp(0.0, 1.0);
    }
    let p = ui.painter();
    p.rect_filled(rect, 8.0, theme::FIELD());
    let fill = Rect::from_min_max(pos2(rect.left(), rect.bottom() - rect.height() * *t), rect.max);
    let busy = response.dragged() || response.hovered();
    p.rect_filled(fill, 8.0, if busy { theme::lit(ACCENT()) } else { ACCENT() });
    p.text(rect.center_top() + vec2(0.0, 8.0), Align2::CENTER_TOP, label, theme::bold(11.0), theme::TEXT());
    p.text(rect.center_top() + vec2(0.0, 24.0), Align2::CENTER_TOP, readout, theme::font(11.0), theme::TEXT());
    // Grip lines in the middle, so it reads as a thing to drag.
    for k in [-6.0, 0.0, 6.0] {
        let y = rect.center().y + k;
        p.line_segment([pos2(rect.center().x - 7.0, y), pos2(rect.center().x + 7.0, y)], Stroke::new(1.5, Color32::from_white_alpha(70)));
    }
    if busy {
        p.rect_stroke(rect, 8.0, Stroke::new(1.0, Color32::from_white_alpha(60)), StrokeKind::Inside);
    }
    response
}

/// Takes up brush `index` of the library, and goes back to sculpting if a
/// tool was up.
fn take_brush(doc: &mut Doc, index: usize, actions: &mut Vec<Action>) {
    let (library, s) = (&mut doc.sculptor.library, &mut doc.sculptor.settings);
    library.select(index, s);
    if doc.tool != Tool::Sculpt {
        actions.push(Action::Tool(Tool::Sculpt));
    }
}

/// The pinned brushes down the right, under the view gizmo, and All Brushes.
fn brush_column(ctx: &egui::Context, doc: &mut Doc, state: &UiState, actions: &mut Vec<Action>) {
    let screen = ctx.content_rect();
    let top = screen.top() + MARGIN;
    let room = screen.bottom() - MARGIN - top - 2.0 * PAD - BUTTON.y - GAP;
    let tips = doc.opts.tooltips;
    let at = pos2(screen.right() - MARGIN, top);
    plate(ctx, "tablet_brushes", at, Align2::RIGHT_TOP, |ui| {
        ui.set_width(BRUSH_TILE.x);
        let pinned: Vec<usize> = super::brushes::wheel_tiles(&doc.sculptor.library).into_iter().flatten().collect();
        let in_hand = doc.sculptor.library.selected(&doc.sculptor.settings);
        let mask = doc.sculptor.settings.mask_mode;
        let sculpting = doc.tool == Tool::Sculpt;
        let mut picked = None;
        let mut unpin = None;
        // A long press takes a brush off the bar; the lift that ends it is no tap.
        let pressed_long = Id::new("tablet_brush_long");
        egui::ScrollArea::vertical().max_height((room - BUTTON.y - GAP).max(BRUSH_TILE.y)).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(GAP);
            for i in pinned {
                let entry = &doc.sculptor.library.entries()[i];
                let lit = (i == in_hand && !mask && sculpting).then_some(ACCENT());
                let name = super::brushes::shortened(&entry.name, 11);
                let r = theme::tile(ui, BRUSH_TILE, state.assets.icon(entry.kernel.icon()), &name, "", lit);
                let help = format!("{}: tap to sculpt with it, tap again for its settings; press and hold to take it off this bar.", entry.name);
                let r = tip(r, tips, &help);
                if r.long_touched() {
                    unpin = Some(i);
                    ui.ctx().data_mut(|d| d.insert_temp(pressed_long, i));
                } else if r.clicked() || r.secondary_clicked() {
                    let long = ui.ctx().data_mut(|d| d.remove_temp::<usize>(pressed_long));
                    if r.secondary_clicked() {
                        unpin = Some(i);
                    } else if long != Some(i) {
                        picked = Some(i);
                    }
                }
            }
        });
        if let Some(i) = unpin {
            doc.sculptor.library.set_pinned(i, false);
        }
        if let Some(i) = picked {
            if i == in_hand && !mask && sculpting {
                toggle(&mut doc.opts.tablet, Popup::Brush);
            } else {
                take_brush(doc, i, actions);
            }
        }
        let open = doc.opts.tablet.popup == Popup::Brush;
        let style = ButtonStyle { active: open.then_some(ACCENT()), height: BUTTON.y, ..Default::default() };
        let settings = theme::button(ui, BRUSH_TILE.x, "Settings", style);
        if tip(settings, tips, "The brush's settings: falloff, alpha, Lazy Mouse, pen pressure and the rest. Tapping the lit brush opens them too.").clicked() {
            toggle(&mut doc.opts.tablet, Popup::Brush);
        }
        let open = doc.opts.tablet.popup == Popup::Brushes;
        let style = ButtonStyle { active: open.then_some(ACCENT()), height: BUTTON.y, ..Default::default() };
        let all = theme::button(ui, BRUSH_TILE.x, "All Brushes", style);
        if tip(all, tips, "Every brush, to pick from or to put on this bar.").clicked() {
            toggle(&mut doc.opts.tablet, Popup::Brushes);
        }
    });
}

/// What is done to the whole mask, along the bottom while mask painting.
fn mask_row(ctx: &egui::Context, doc: &mut Doc, actions: &mut Vec<Action>) {
    let screen = ctx.content_rect();
    let tips = doc.opts.tooltips;
    plate(ctx, "tablet_mask", pos2(screen.center().x, screen.bottom() - MARGIN), Align2::CENTER_BOTTOM, |ui| {
        ui.horizontal(|ui| {
            let boxed = doc.opts.tablet.box_mask;
            let style = ButtonStyle { active: boxed.then_some(theme::MASK), height: TOP_BUTTON.y, ..Default::default() };
            let help = "While lit, a drag masks the box it draws instead of painting, as Shift and a drag do. With Erase lit too, the box unmasks.";
            if tip(theme::button(ui, 74.0, "Box", style), tips, help).clicked() {
                doc.opts.tablet.box_mask = !boxed;
            }
            ui.add_space(8.0);
            for (label, op, help) in super::masking::OPS {
                let style = ButtonStyle { height: TOP_BUTTON.y, ..Default::default() };
                if tip(theme::button(ui, 74.0, label, style), tips, help).clicked() {
                    actions.push(Action::Mask(op));
                }
            }
        });
    });
}

/// A window in the middle of the screen over a dimmed view; a tap on the
/// dim puts it away. Returns false once it should close.
fn window(ctx: &egui::Context, id: &str, title: &str, width: f32, top: f32, body: impl FnOnce(&mut egui::Ui)) -> bool {
    let screen = ctx.content_rect();
    let width = width.min(screen.width() - 60.0);
    let mut open = true;
    let dim = egui::Area::new(Id::new((id, "dim"))).order(Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
        ui.painter().rect_filled(rect, 0.0, Color32::from_black_alpha(110));
        response.clicked()
    });
    if dim.inner {
        open = false;
    }
    let shown = egui::Area::new(Id::new(id))
        .order(Order::Foreground)
        .fade_in(false)
        .pivot(Align2::CENTER_TOP)
        .fixed_pos(pos2(screen.center().x, top + 8.0))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::PANEL())
                .corner_radius(14.0)
                .stroke(theme::hairline())
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.set_max_height(screen.bottom() - top - 30.0);
                    let mut close = false;
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(title).font(theme::bold(18.0)).color(theme::TEXT()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let style = ButtonStyle { height: 40.0, icon: None, ..Default::default() };
                            close = theme::button(ui, 90.0, "Close", style).clicked();
                        });
                    });
                    ui.add_space(6.0);
                    body(ui);
                    close
                })
                .inner
        });
    // The window over its dim, whichever was touched last.
    ctx.move_to_top(shown.response.layer_id);
    open && !shown.inner
}

/// Every brush in the library, big: a tap takes it up; the dot in a tile's
/// corner puts it on the bar down the right (and the wheel), or takes it off.
fn brushes_window(ctx: &egui::Context, doc: &mut Doc, state: &UiState, actions: &mut Vec<Action>) {
    let screen = ctx.content_rect();
    let columns = (((screen.width() - 120.0) / (GRID_TILE.x + GAP)).floor() as usize).clamp(3, 7);
    let width = columns as f32 * (GRID_TILE.x + GAP) - GAP;
    let mut picked = None;
    let mut pin = None;
    let mut mask = false;
    let in_hand = doc.sculptor.library.selected(&doc.sculptor.settings);
    let masking = doc.sculptor.settings.mask_mode;
    let tips = doc.opts.tooltips;
    let top = doc.opts.tablet.below;
    let open = window(ctx, "tablet_brush_window", "Brushes", width, top, |ui| {
        theme::hint(ui, "Tap a brush to sculpt with it. The dot in a tile's corner puts it on the bar at the right (filled: it is there).");
        ui.add_space(4.0);
        egui::ScrollArea::vertical().max_height(screen.bottom() - top - 150.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(GAP);
            let entries = doc.sculptor.library.entries();
            // The mask first, then every brush in the library's order.
            let count = entries.len() + 1;
            for row in (0..count).collect::<Vec<_>>().chunks(columns) {
                ui.horizontal(|ui| {
                    for &n in row {
                        if n == 0 {
                            let r = theme::tile(ui, GRID_TILE, state.assets.icon("brush_mask"), "Mask", "", masking.then_some(theme::MASK));
                            if r.clicked() {
                                mask = true;
                            }
                            continue;
                        }
                        let i = n - 1;
                        let entry = &entries[i];
                        let lit = (i == in_hand && !masking).then_some(ACCENT());
                        let name = super::brushes::shortened(&entry.name, 13);
                        let r = theme::tile(ui, GRID_TILE, state.assets.icon(entry.kernel.icon()), &name, "", lit);
                        // The pin dot, with a generous patch round it to take the tap.
                        let dot = r.rect.right_top() + vec2(-11.0, 11.0);
                        let p = ui.painter();
                        if entry.pinned {
                            p.circle_filled(dot, 5.0, theme::KEY);
                        } else {
                            p.circle_stroke(dot, 5.0, Stroke::new(1.5, Color32::from_white_alpha(140)));
                        }
                        let patch = Rect::from_center_size(dot, Vec2::splat(26.0));
                        let help = if entry.pinned { "on the bar: the dot takes it off" } else { "the dot puts it on the bar" };
                        let r = tip(r, tips, &format!("{} ({help})", entry.name));
                        if r.clicked() {
                            match r.interact_pointer_pos() {
                                Some(at) if patch.contains(at) => pin = Some((i, !entry.pinned)),
                                _ => picked = Some(i),
                            }
                        }
                    }
                });
            }
        });
    });
    if let Some((i, on)) = pin {
        doc.sculptor.library.set_pinned(i, on);
    }
    if mask {
        doc.sculptor.settings.mask_mode = true;
        if doc.tool != Tool::Sculpt {
            actions.push(Action::Tool(Tool::Sculpt));
        }
    }
    if let Some(i) = picked {
        take_brush(doc, i, actions);
    }
    if !open || picked.is_some() || mask {
        doc.opts.tablet.popup = Popup::None;
    }
}

/// Sculpt, Transform and SSpheres, and the hosted tools: the desktop
/// layout's Tools tab, in a window. It closes once a tool is picked.
fn tools_window(ctx: &egui::Context, doc: &mut Doc, state: &UiState, actions: &mut Vec<Action>) {
    let before = actions.len();
    let now = (doc.tool, doc.tools.active(doc.tool));
    let changed = doc.opts.tablet.tools_when_opened.is_some_and(|then| then != now);
    let top = doc.opts.tablet.below;
    let open = window(ctx, "tablet_tool_window", "Tools", LEFT_WIDTH + 60.0, top, |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
        super::spheres::tool_row(ui, doc, state, actions);
        ui.add_space(4.0);
        super::tools::buttons(ui, doc, state);
    });
    if !open || changed || actions.len() > before {
        doc.opts.tablet.popup = Popup::None;
        doc.opts.tablet.tools_when_opened = None;
    }
}

/// A page of the desktop layout's panels (`page`), in a window that scrolls.
fn page_window(
    ctx: &egui::Context,
    doc: &mut Doc,
    state: &mut UiState,
    actions: &mut Vec<Action>,
    title: &str,
    page: impl FnOnce(&mut egui::Ui, &mut Doc, &mut UiState, &mut Vec<Action>),
) {
    let screen = ctx.content_rect();
    let width = (LEFT_WIDTH + 70.0).min(screen.width() - 60.0);
    let top = doc.opts.tablet.below;
    let open = window(ctx, &format!("tablet_page_{title}"), title, width, top, |ui| {
        egui::ScrollArea::vertical().max_height(screen.bottom() - top - 110.0).show(ui, |ui| {
            ui.set_width(width - 12.0);
            page(ui, doc, state, actions);
        });
    });
    if !open {
        doc.opts.tablet.popup = Popup::None;
    }
}

/// Up and down the levels, Remesh and Dyntopo, as big buttons; then the
/// whole Mesh tab.
fn mesh_window(ctx: &egui::Context, doc: &mut Doc, state: &mut UiState, actions: &mut Vec<Action>) {
    page_window(ctx, doc, state, actions, "Mesh", |ui, doc, state, actions| {
        let tips = doc.opts.tooltips;
        let place = doc.mesh.levels.as_ref().map(|l| (l.current(), l.count()));
        let style = |lit: bool| ButtonStyle { active: lit.then_some(ACCENT()), height: BUTTON.y, ..Default::default() };
        ui.horizontal(|ui| {
            let w = theme::row_width(ui, 2, GAP);
            let lower = place.is_some_and(|(level, _)| level > 0);
            ui.add_enabled_ui(lower, |ui| {
                if tip(theme::button(ui, w, "Level Down", style(false)), tips, "Go to the subdivision level below, for the big forms.").clicked() {
                    actions.push(Action::LevelBy(-1));
                }
            });
            let (word, action, help) = match place {
                Some((level, count)) if level + 1 < count => ("Level Up", Action::LevelBy(1), "Go to the subdivision level above, for finer detail."),
                _ => ("Subdivide", Action::Subdivide, "Add a level with four times the triangles and go to it, for finer detail."),
            };
            if tip(theme::button(ui, w, word, style(false)), tips, help).clicked() {
                actions.push(action);
            }
        });
        ui.horizontal(|ui| {
            let w = theme::row_width(ui, 2, GAP);
            let remesh = "Rebuild the surface with even triangles at the Remesh card's resolution (below).";
            if tip(theme::button(ui, w, "Remesh", style(false)), tips, remesh).clicked() {
                actions.push(Action::Remesh);
            }
            let dyntopo = &mut doc.sculptor.dyntopo.enabled;
            let word = if *dyntopo { "Dyntopo On" } else { "Dyntopo Off" };
            let help = "Dyntopo: brushes add triangles where they need more and take them away where they need fewer, as they go. Its settings are in the Remesh card.";
            if tip(theme::button(ui, w, word, style(*dyntopo)), tips, help).clicked() {
                *dyntopo = !*dyntopo;
            }
        });
        ui.add_space(8.0);
        super::mesh_page(ui, doc, state, actions);
    });
}

/// Turn the view to a side, frame the model, the size of the interface,
/// then the Look tab.
fn view_window(ctx: &egui::Context, doc: &mut Doc, state: &mut UiState, actions: &mut Vec<Action>) {
    page_window(ctx, doc, state, actions, "View", |ui, doc, state, actions| {
        let tips = doc.opts.tooltips;
        let style = |lit: bool| ButtonStyle { active: lit.then_some(ACCENT()), height: TOP_BUTTON.y, ..Default::default() };
        theme::heading(ui, "Look From");
        let sides = [
            [("Front", 0.0, 0.0), ("Back", 180.0, 0.0), ("Top", 0.0, 90.0)],
            [("Right", -90.0, 0.0), ("Left", 90.0, 0.0), ("Bottom", 0.0, -90.0)],
        ];
        for row in sides {
            ui.horizontal(|ui| {
                let w = theme::row_width(ui, 3, GAP);
                for (label, yaw, pitch) in row {
                    if theme::button(ui, w, label, style(false)).clicked() {
                        actions.push(Action::Snap(yaw, pitch));
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            let w = theme::row_width(ui, 3, GAP);
            let frame = "Fit the model in the view. A double tap with one finger on empty space does it too.";
            if tip(theme::button(ui, w, "Frame", style(false)), tips, frame).clicked() {
                actions.push(Action::Frame);
            }
            if tip(theme::button(ui, w, "Home", style(false)), tips, "Back to the view the app starts with.").clicked() {
                actions.push(Action::HomeView);
            }
            let flat = doc.camera.ortho;
            let help = "Flat: no perspective, so sizes can be compared across the model. Tap again for perspective.";
            if tip(theme::button(ui, w, "Flat", style(flat)), tips, help).clicked() {
                actions.push(Action::ToggleOrtho);
            }
        });
        ui.add_space(6.0);
        theme::heading(ui, "Button Size");
        ui.horizontal(|ui| {
            let w = theme::row_width(ui, 3, GAP);
            let o = &mut doc.opts;
            if theme::button(ui, w, "Smaller", style(false)).clicked() {
                o.ui_scale = ((o.ui_scale * 10.0).round() / 10.0 - 0.1).max(0.75);
            }
            ui.add_sized(vec2(w, TOP_BUTTON.y), egui::Label::new(egui::RichText::new(format!("{:.0}%", o.ui_scale * 100.0)).font(theme::bold(15.0))));
            if theme::button(ui, w, "Bigger", style(false)).clicked() {
                o.ui_scale = ((o.ui_scale * 10.0).round() / 10.0 + 0.1).min(3.0);
            }
        });
        ui.add_space(8.0);
        super::look_page(ui, doc, state, actions);
    });
}

/// The keys, row by row: a key and how many widths of a letter it takes.
fn rows(caps: bool) -> Vec<Vec<(Key, f32)>> {
    let letters = |row: &str| -> Vec<(Key, f32)> {
        row.chars().map(|c| (Key::Char(if caps { c.to_ascii_uppercase() } else { c }), 1.0)).collect()
    };
    let mut top = letters("1234567890");
    top.push((Key::Backspace, 1.6));
    let second = letters("qwertyuiop");
    let mut third = letters("asdfghjkl");
    third.push((Key::Done, 1.6));
    let mut fourth = vec![(Key::Shift, 1.6)];
    fourth.extend(letters("zxcvbnm"));
    fourth.extend([(Key::Char('-'), 1.0), (Key::Char('.'), 1.0)]);
    let bottom = vec![(Key::Char('_'), 1.0), (Key::Space, 6.0), (Key::Hide, 2.0)];
    vec![top, second, third, fourth, bottom]
}

/// What a key says on its face.
fn face(key: Key) -> String {
    match key {
        Key::Char(c) => c.to_string(),
        Key::Backspace => "Delete".into(),
        Key::Done => "Done".into(),
        Key::Shift => "Shift".into(),
        Key::Space => "Space".into(),
        Key::Hide => "Hide".into(),
    }
}

/// A keyboard along the bottom while a text box (a name, a number typed
/// into a slider) has the focus, for a tablet with no keyboard of its own.
/// Its keys are pressed by the app (see the top of this file), which hands
/// egui what they type.
fn keyboard(ctx: &egui::Context, doc: &Doc, state: &mut UiState) {
    let screen = ctx.content_rect();
    let caps = doc.opts.tablet.caps;
    // A letter's key: as wide as eleven and a half fit across, at most 54.
    let unit = ((screen.width() - 60.0) / 11.8).clamp(34.0, 54.0);
    let height = (unit * 0.74).max(38.0);
    // Along the bottom, unless the box being typed in is down there: then
    // along the top, so what is typed can be seen.
    let focused = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)).map(|r| r.rect);
    let low = focused.is_some_and(|rect| rect.center().y > screen.top() + screen.height() * 0.45);
    let (at, pivot) = if low {
        (pos2(screen.center().x, screen.top() + MARGIN), Align2::CENTER_TOP)
    } else {
        (pos2(screen.center().x, screen.bottom() - MARGIN), Align2::CENTER_BOTTOM)
    };
    let mut keys = Vec::new();
    plate(ctx, "tablet_keyboard", at, pivot, |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(5.0);
        for row in rows(caps) {
            ui.horizontal(|ui| {
                for (key, widths) in row {
                    let width = unit * widths + 5.0 * (widths - 1.0).max(0.0);
                    let lit = match key {
                        Key::Shift => caps.then_some(ACCENT()),
                        Key::Done => Some(ACCENT()),
                        _ => None,
                    };
                    let style = ButtonStyle { active: lit, height, ..Default::default() };
                    let r = theme::button(ui, width, &face(key), style);
                    keys.push((r.rect, Claim::Key(key)));
                }
            });
        }
    });
    // The keyboard's own plate in front of anything under it.
    ctx.move_to_top(egui::LayerId::new(Order::Middle, Id::new("tablet_keyboard")));
    state.tablet_claims.extend(keys);
}
