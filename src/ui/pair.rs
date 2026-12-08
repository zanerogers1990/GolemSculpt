//! Move Pairs on the Transform card: a switch for whether dragging a
//! "Right" part brings its "Left" twin along as the mirror image
//! (app/pair_move.rs). Alt held as a handle is pressed turns it the other
//! way for that drag.

use super::theme::{self, ACCENT, ButtonStyle};
use super::tip;
use crate::doc::Doc;

pub fn row(ui: &mut egui::Ui, doc: &mut Doc) {
    let style = ButtonStyle { active: doc.opts.pair_move.then_some(ACCENT()), ..Default::default() };
    let help = "While this is on, dragging an object named \"Right\" something moves its \"Left\" twin along as the mirror \
                image across the middle, and the other way round. A pair of hands from Hand & Foot is named that way. \
                Holding Alt while you press a handle switches it the other way for that drag.";
    if tip(theme::button(ui, ui.available_width(), "Move Pairs Together", style), doc.opts.tooltips, help).clicked() {
        doc.opts.pair_move = !doc.opts.pair_move;
    }
}
