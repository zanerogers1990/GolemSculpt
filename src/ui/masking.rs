//! The Masking card's part for masks made from the surface's shape: Mask
//! Recesses, Mask Peaks and their Amount (`sculpt/cavity.rs`); and what is
//! done to the whole mask (Invert, Clear and the rest), which the Masking
//! card and the Brush tab's Mask Settings card both offer.

use egui::{Id, Ui};

use super::theme::{self, ButtonStyle};
use crate::doc::{Action, MaskOp};
use crate::sculpt::cavity::{DEFAULT_AMOUNT, Shape};

/// What is done to the whole mask at a press: the button's name, what it
/// does and its tip. One list, so both cards that offer them say the same.
pub const OPS: [(&str, MaskOp, &str); 6] = [
    ("Invert", MaskOp::Invert, "What is masked becomes free and what is free becomes masked. One undo step."),
    ("Clear", MaskOp::Clear, "Takes the whole mask away. One undo step."),
    ("Grow", MaskOp::Grow, "Spreads the mask out by one ring of points. One undo step."),
    ("Shrink", MaskOp::Shrink, "Draws the mask in by one ring of points. One undo step."),
    ("Blur", MaskOp::Blur, "Softens the mask's edge; press again for softer. One undo step."),
    ("Sharpen", MaskOp::Sharpen, "Makes a soft mask edge crisper; press again for crisper. One undo step."),
];

/// The six buttons of [`OPS`], three to a row, for the Mask Settings card:
/// so the mask can be inverted or cleared while painting it, without going
/// to the Mesh tab.
pub fn actions(ui: &mut Ui, tips: bool, actions: &mut Vec<Action>) {
    for row in OPS.chunks(3) {
        ui.horizontal(|ui| {
            let w = theme::row_width(ui, 3, ui.spacing().item_spacing.x);
            for &(label, op, help) in row {
                if theme::tip(theme::button(ui, w, label, ButtonStyle::default()), tips, help).clicked() {
                    actions.push(Action::Mask(op));
                }
            }
        });
    }
}

/// The mask gestures while mask painting (`app/mask_gestures.rs`), in one
/// "How it works" line: they are quick, but nothing on screen shows them.
pub fn gestures_note(ui: &mut Ui) {
    theme::about(ui, GESTURES);
}

const GESTURES: &str = "Shift and drag draws a box that masks what it covers, front and back; with the right button \
                        (the pen's barrel button) the box unmasks. A Shift box over empty space, or a Shift tap there, \
                        clears the mask. A double tap on empty space inverts the mask. With something masked, a tap on \
                        the model softens the mask's edge, more with each tap, and an Alt tap hardens it again.";

/// The two buttons and the slider. Amount is the card's own to keep between
/// frames: it is how much the next press takes, not a setting of the model.
pub fn by_shape(ui: &mut Ui, tips: bool, actions: &mut Vec<Action>) {
    theme::heading(ui, "From the Surface");
    let id = Id::new("mask_by_shape_amount");
    let mut amount = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(DEFAULT_AMOUNT);
    ui.horizontal(|ui| {
        let w = theme::row_width(ui, 2, 6.0);
        let buttons = [
            (
                "Mask Recesses",
                Shape::Recesses,
                "Mask what lies in creases and pits, in place of the mask there is. Then Invert, and the brushes \
                 work only in the wrinkles.",
            ),
            (
                "Mask Peaks",
                Shape::Peaks,
                "Mask what stands proud: ridges, bumps and edges, in place of the mask there is. Then Invert, and \
                 the brushes work only on the high spots.",
            ),
        ];
        for (label, shape, help) in buttons {
            if theme::tip(theme::button(ui, w, label, ButtonStyle::default()), tips, help).clicked() {
                actions.push(Action::MaskShape(shape, amount));
            }
        }
    });
    let slider = theme::slider(ui, "Amount", &mut amount, 0.0..=1.0, |v| format!("{:.0}%", v * 100.0));
    let help = "How much of the surface the two buttons take: low for only the sharpest creases or ridges, high for \
                anything that lies low or stands up at all. Press a button again to see the new amount.";
    if theme::tip(slider, tips, help).changed() {
        ui.data_mut(|d| d.insert_temp(id, amount));
    }
}
