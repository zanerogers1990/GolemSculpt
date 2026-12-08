//! Colours, type and the hand-painted widgets.
//!
//! They live in `sculpt_toolkit::theme` (crates/toolkit/src/theme.rs), so the
//! tools written against the toolkit paint their panels with exactly what
//! the app's own panels use. This module is that one under its old name:
//! add or change a widget there, and both sides get it.

pub use sculpt_toolkit::theme::*;

/// The toolkit's card, with the one thing only the app can add: whether the
/// card is open is remembered between runs (see `crate::prefs::cards`). The
/// app's own panels get this one, since it has the same name; cards a hosted
/// tool draws straight from the toolkit are not remembered. (Which cards
/// float is remembered for both: that is the toolkit's own doing.)
pub fn category(
    ui: &mut egui::Ui,
    title: &str,
    accent: egui::Color32,
    summary: &str,
    default_open: bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    category_as(ui, title, title, accent, summary, default_open, body);
}

/// A [`category`] whose title changes with what it shows: `key` is the one
/// name it floats under (see `sculpt_toolkit::theme::category_as`).
pub fn category_as(
    ui: &mut egui::Ui,
    key: &str,
    title: &str,
    accent: egui::Color32,
    summary: &str,
    default_open: bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    // A folded panel run for its floating cards alone is not the panel the
    // open and closed states are kept under: leave those for the real one.
    if sculpt_toolkit::floating::hidden(ui) {
        return sculpt_toolkit::theme::category_as(ui, key, title, accent, summary, default_open, body);
    }
    let id = crate::prefs::cards::before(ui, title);
    sculpt_toolkit::theme::category_as(ui, key, title, accent, summary, default_open, body);
    crate::prefs::cards::after(ui, id, title, default_open);
}

/// The toolkit's fold heading, remembered between runs as a card is.
pub fn fold(ui: &mut egui::Ui, title: &str, default_open: bool, open_anyway: bool) -> bool {
    if sculpt_toolkit::floating::hidden(ui) {
        return fold_row(ui, title, default_open, open_anyway);
    }
    let id = crate::prefs::cards::before(ui, title);
    let shown = fold_row(ui, title, default_open, open_anyway);
    crate::prefs::cards::after(ui, id, title, default_open);
    shown
}

/// How tall a fold heading's row is: a tick-box row and a little more.
pub const FOLD_HEIGHT: f32 = 24.0;

/// The toolkit's fold heading as it looks there, but with a row as tall as
/// [`FOLD_HEIGHT`] that answers a press anywhere across the panel: at the
/// toolkit's 16 points a pen kept landing just above or below it. A faint
/// band under the pointer shows how far the row reaches. Whether it is open
/// is kept under the same id the toolkit's uses, so nothing is forgotten.
fn fold_row(ui: &mut egui::Ui, title: &str, default_open: bool, open_anyway: bool) -> bool {
    use egui::{Align2, Sense, Stroke, pos2, vec2};
    let id = ui.make_persistent_id(("category", title));
    let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, default_open));
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), FOLD_HEIGHT), Sense::click());
    if response.clicked() {
        open = !open || open_anyway;
        ui.data_mut(|d| d.insert_persisted(id, open));
    }
    let shown = open || open_anyway;
    let hovered = response.hovered() && ui.is_enabled();
    let p = ui.painter();
    if hovered {
        p.rect_filled(rect, 4.0, egui::Color32::from_white_alpha(10));
    }
    let ink = if hovered { TEXT() } else { HINT() };
    let c = pos2(rect.left() + 5.0, rect.center().y);
    let points = if shown {
        vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)]
    } else {
        vec![c + vec2(-2.0, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.0, 4.0)]
    };
    p.add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
    p.text(pos2(rect.left() + 13.0, rect.center().y), Align2::LEFT_CENTER, title, bold(11.0), ink);
    shown
}
