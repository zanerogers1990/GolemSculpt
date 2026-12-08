//! Snap on the Transform card: a switch, and the steps a gizmo drag moves,
//! turns and resizes in while it is on. Ctrl held during a drag turns
//! snapping the other way for that drag (app/transform.rs). The steps go
//! for every gizmo, a tool's too.

use sculpt_geom::{LengthUnit, units};

use super::theme::{self, ACCENT, ButtonStyle};
use super::tip;
use crate::doc::Doc;
use crate::gizmo::Snap;

/// Move steps offered, in millimetres or in inches by the unit in use.
const MM_STEPS: [(f32, &str); 4] = [(0.5, "0.5 mm"), (1.0, "1 mm"), (5.0, "5 mm"), (10.0, "10 mm")];
const INCH_STEPS: [(f32, &str); 4] = [(1.0 / 16.0, "1/16\""), (1.0 / 8.0, "1/8\""), (1.0 / 4.0, "1/4\""), (1.0, "1\"")];
const TURN_STEPS: [f32; 4] = [5.0, 15.0, 45.0, 90.0];
const SIZE_STEPS: [f32; 4] = [0.05, 0.1, 0.25, 0.5];

/// A move step as world units.
fn world(value: f32, unit: LengthUnit) -> f32 {
    units::from_unit(value, unit)
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= b.abs() * 1e-3
}

pub fn rows(ui: &mut egui::Ui, doc: &mut Doc) {
    let tips = doc.opts.tooltips;
    let unit = doc.tools.unit;
    let mut snap = doc.opts.snap;
    let style = ButtonStyle { active: snap.on.then_some(ACCENT()), ..Default::default() };
    let help = "While this is on, the gizmo moves, turns and resizes in even steps, counted from where the drag began, so \
                you can place things exactly. Pick the steps below. Holding Ctrl while you drag switches snapping the \
                other way for that drag. The amount shows beside the pointer as you drag.";
    if tip(theme::button(ui, ui.available_width(), "Snap", style), tips, help).clicked() {
        snap.on = !snap.on;
    }

    // Picking a step also switches snapping on: that is why it was picked.
    theme::hint(ui, "Move steps");
    let moves = match unit {
        LengthUnit::Inches => INCH_STEPS,
        _ => MM_STEPS,
    };
    step_row(ui, tips, &mut snap, moves.map(|(v, text)| (world(v, unit), text.to_owned())), |s| &mut s.step, "Each move goes this far.");
    theme::hint(ui, "Turn steps");
    let turns = TURN_STEPS.map(|d| (d.to_radians(), format!("{d}°")));
    step_row(ui, tips, &mut snap, turns, |s| &mut s.angle, "Each turn goes round by this many degrees.");
    theme::hint(ui, "Size steps");
    let sizes = SIZE_STEPS.map(|f| (f, format!("{}%", (f * 100.0).round())));
    step_row(ui, tips, &mut snap, sizes, |s| &mut s.size, "Each resize grows or shrinks by this much of the size it had.");
    doc.opts.snap = snap.sanitized();
}

fn step_row(ui: &mut egui::Ui, tips: bool, snap: &mut Snap, steps: [(f32, String); 4], field: fn(&mut Snap) -> &mut f32, help: &str) {
    ui.horizontal(|ui| {
        let w = theme::row_width(ui, steps.len(), 6.0);
        for (value, text) in &steps {
            let chosen = same(*field(snap), *value);
            let style = ButtonStyle { active: (chosen && snap.on).then_some(ACCENT()), ..Default::default() };
            if tip(theme::button(ui, w, text, style), tips, help).clicked() {
                *field(snap) = *value;
                snap.on = true;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_move_steps_are_the_lengths_they_say() {
        assert!(same(world(1.0, LengthUnit::Millimetres), 0.1), "1 mm is a tenth of a unit");
        assert!(same(world(1.0, LengthUnit::Inches), 2.54));
        // The default step is one of those offered, so it shows as picked.
        assert!(MM_STEPS.iter().any(|(mm, _)| same(world(*mm, LengthUnit::Millimetres), Snap::default().step)));
        assert!(TURN_STEPS.iter().any(|d| same(d.to_radians(), Snap::default().angle)));
        assert!(SIZE_STEPS.iter().any(|f| same(*f, Snap::default().size)));
    }
}
