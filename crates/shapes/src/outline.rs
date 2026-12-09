//! The little drawing board in the panel where an Outline shape's outline, or a Turned shape's
//! profile, is drawn: drag a corner to move it, tap an edge to put a corner there, double tap or
//! right-click a corner to take it away. Ready-made outlines sit on buttons under it.

use egui::{Align2, Color32, Pos2, Sense, Stroke, pos2, vec2};
use glam::Vec2;
use sculpt_solid::model::{MAX_POINTS, Outline, outline_presets};
use sculpt_toolkit::theme::{self, ButtonStyle};
use sculpt_toolkit::Ctx;

use crate::panel::ACCENT_SHAPES;

/// How near, in points on screen, the pointer has to be to a corner or an edge to take it.
const REACH: f32 = 10.0;
/// What a corner snaps to while Snap is on: a twentieth of the board's half width.
const GRID: f32 = 0.1;

/// What the board changed: the new outline, and whether it is a step of its own (a tap, the start
/// of a drag) or goes with the last (the rest of a drag).
pub(crate) struct Drawn {
    pub outline: Outline,
    pub fresh: bool,
}

/// The board for `outline`. A turned shape's profile is drawn right of the dashed line it turns
/// round, its mirror image faint on the left.
pub(crate) fn board(ui: &mut egui::Ui, cx: &Ctx, outline: &Outline, turned: bool) -> Option<Drawn> {
    let side = ui.available_width().min(280.0);
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click_and_drag());
    let inner = rect.shrink(12.0);
    let to_screen = |p: Vec2| pos2(inner.center().x + p.x * inner.width() * 0.5, inner.center().y - p.y * inner.height() * 0.5);
    let to_unit = |p: Pos2| Vec2::new((p.x - inner.center().x) / (inner.width() * 0.5), -(p.y - inner.center().y) / (inner.height() * 0.5));
    let points = outline.points();
    let id = response.id.with("held");
    let mut held: Option<usize> = ui.data(|d| d.get_temp(id)).flatten();

    let pointer = response.hover_pos().or_else(|| response.interact_pointer_pos());
    let near_point = |at: Pos2| -> Option<usize> {
        points.iter().enumerate().map(|(i, p)| (i, to_screen(*p).distance(at))).filter(|(_, d)| *d <= REACH).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    };
    // The edge nearest `at` and the point on it, in the board's units.
    let near_edge = |at: Pos2| -> Option<(usize, Vec2)> {
        let unit = to_unit(at);
        let mut best: Option<(usize, Vec2, f32)> = None;
        for i in 0..points.len() {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            let e = b - a;
            let t = ((unit - a).dot(e) / e.length_squared().max(1e-12)).clamp(0.0, 1.0);
            let foot = a + e * t;
            let d = to_screen(foot).distance(at);
            if d <= REACH && best.is_none_or(|(_, _, bd)| d < bd) {
                best = Some((i, foot, d));
            }
        }
        best.map(|(i, foot, _)| (i, foot))
    };
    let place = |p: Vec2| -> Vec2 {
        let mut p = p.clamp(Vec2::splat(-1.0), Vec2::ONE);
        if cx.snap.on {
            p = (p / GRID).round() * GRID;
        }
        if turned {
            p.x = p.x.max(0.0);
        }
        p
    };

    let mut out = None;
    if response.drag_started() {
        held = response.interact_pointer_pos().and_then(near_point);
        ui.data_mut(|d| d.insert_temp(id, held));
    }
    if response.dragged()
        && let (Some(i), Some(at)) = (held, response.interact_pointer_pos())
    {
        let mut moved: Vec<Vec2> = points.to_vec();
        moved[i] = place(to_unit(at));
        if moved[i] != points[i] {
            out = Some(Drawn { outline: Outline::new(&moved), fresh: response.drag_started() });
        }
    }
    if response.drag_stopped() {
        ui.data_mut(|d| d.insert_temp::<Option<usize>>(id, None));
        held = None;
    }
    let take_away = response.double_clicked() || response.secondary_clicked();
    if let Some(at) = response.interact_pointer_pos().filter(|_| take_away) {
        if let Some(i) = near_point(at) {
            if points.len() > 3 {
                let mut fewer = points.to_vec();
                fewer.remove(i);
                out = Some(Drawn { outline: Outline::new(&fewer), fresh: true });
            }
        }
    } else if response.clicked()
        && let Some(at) = response.interact_pointer_pos()
        && near_point(at).is_none()
        && points.len() < MAX_POINTS
        && let Some((i, foot)) = near_edge(at)
    {
        let mut more = points.to_vec();
        more.insert(i + 1, place(foot));
        out = Some(Drawn { outline: Outline::new(&more), fresh: true });
    }

    // The board: a grid, the axis a turned shape goes round, the outline and its corners.
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 6.0, theme::FIELD());
    let faint = Color32::from_white_alpha(18);
    for k in -10..=10 {
        let t = k as f32 * GRID;
        let width = if k == 0 { 1.5 } else { 1.0 };
        let color = if k == 0 { Color32::from_white_alpha(40) } else { faint };
        p.line_segment([to_screen(Vec2::new(t, -1.0)), to_screen(Vec2::new(t, 1.0))], Stroke::new(width, color));
        p.line_segment([to_screen(Vec2::new(-1.0, t)), to_screen(Vec2::new(1.0, t))], Stroke::new(width, color));
    }
    let shown: Vec<Vec2> = out.as_ref().map_or_else(|| points.to_vec(), |d| d.outline.points().to_vec());
    let ring = |pts: &[Vec2], color: Color32, width: f32| {
        let mut line: Vec<Pos2> = pts.iter().map(|q| to_screen(*q)).collect();
        line.push(line[0]);
        p.add(egui::Shape::line(line, Stroke::new(width, color)));
    };
    if turned {
        let (top, bottom) = (to_screen(Vec2::new(0.0, 1.0)), to_screen(Vec2::new(0.0, -1.0)));
        p.add(egui::Shape::dashed_line(&[top, bottom], Stroke::new(1.5, Color32::from_white_alpha(140)), 6.0, 4.0));
        let mirror: Vec<Vec2> = shown.iter().map(|q| Vec2::new(-q.x, q.y)).collect();
        ring(&mirror, Color32::from_white_alpha(50), 1.5);
    }
    ring(&shown, ACCENT_SHAPES, 2.0);
    let hovered = pointer.and_then(near_point);
    for (i, q) in shown.iter().enumerate() {
        let lit = held == Some(i) || (held.is_none() && hovered == Some(i));
        p.circle(to_screen(*q), if lit { 6.0 } else { 4.5 }, if lit { Color32::WHITE } else { ACCENT_SHAPES }, Stroke::new(1.0, Color32::BLACK));
    }
    if held.is_none() && hovered.is_none()
        && let Some((_, foot)) = pointer.and_then(near_edge)
        && shown.len() < MAX_POINTS
    {
        p.circle_stroke(to_screen(foot), 4.5, Stroke::new(1.5, Color32::WHITE));
    }
    if turned {
        p.text(rect.left_bottom() + vec2(8.0, -4.0), Align2::LEFT_BOTTOM, "turns round the dashed line", theme::font(10.0), theme::HINT());
    }
    let help = if turned {
        "The shape's profile, turned round the dashed line to make it, as on a lathe. Drag a corner to move it; tap an edge to put a corner there; double tap or right-click a corner to take it away."
    } else {
        "The shape's outline, seen from above; it stands up as tall as the shape. Drag a corner to move it; tap an edge to put a corner there; double tap or right-click a corner to take it away."
    };
    theme::tip(response, cx.tips, help);

    // The ready-made ones.
    let presets = outline_presets(turned);
    let gap = 6.0;
    for row in presets.chunks(3) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let width = theme::row_width(ui, 3, gap);
            for (name, corners) in row {
                let made = Outline::from_corners(corners);
                let style = ButtonStyle { active: (made == *outline).then_some(ACCENT_SHAPES), ..Default::default() };
                if theme::tip(theme::button(ui, width, name, style), cx.tips, "Start from this one.").clicked() {
                    out = Some(Drawn { outline: made, fresh: true });
                }
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_board_draws_and_a_preset_is_lit() {
        let ctx = egui::Context::default();
        sculpt_toolkit::theme::install(&ctx);
        let mut bench = sculpt_toolkit::testing::Bench::new();
        for turned in [false, true] {
            let outline = Outline::from_corners(outline_presets(turned)[0].1);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                bench.call(|cx| assert!(board(ui, cx, &outline, turned).is_none()));
            });
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        }
    }
}
