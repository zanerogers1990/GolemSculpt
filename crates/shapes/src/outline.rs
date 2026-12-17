//! The little drawing board in the panel where an Outline shape's outline, a Turned shape's
//! profile or a Pipe's path is drawn: drag a corner to move it, tap an edge to put a corner there,
//! double tap or right-click a corner to take it away; a path is carried on from its nearer end by
//! a tap on an empty spot. Ready-made ones sit on buttons under it.

use egui::{Align2, Color32, Pos2, Sense, Stroke, pos2, vec2};
use glam::Vec2;
use sculpt_solid::model::{Drawing, MAX_POINTS, Outline, outline_presets};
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
/// round, its mirror image faint on the left; a pipe's path is a line that is not closed, its start
/// marked.
pub(crate) fn board(ui: &mut egui::Ui, cx: &Ctx, outline: &Outline, drawing: Drawing) -> Option<Drawn> {
    let (turned, path) = (drawing == Drawing::Profile, drawing == Drawing::Path);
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
        // A path has no edge from its last point back to its first.
        for i in 0..points.len() - path as usize {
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
            if points.len() > drawing.fewest() {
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
    } else if path
        && response.clicked()
        && let Some(at) = response.interact_pointer_pos()
        && near_point(at).is_none()
        && points.len() < MAX_POINTS
    {
        // A tap on an empty spot carries the path on to there, from whichever end is nearer.
        let mut more = points.to_vec();
        let spot = place(to_unit(at));
        if nearer_the_start(points, spot) { more.insert(0, spot) } else { more.push(spot) }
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
        if !path {
            line.push(line[0]);
        }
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
    if held.is_none() && hovered.is_none() && shown.len() < MAX_POINTS {
        if let Some((_, foot)) = pointer.and_then(near_edge) {
            p.circle_stroke(to_screen(foot), 4.5, Stroke::new(1.5, Color32::WHITE));
        } else if path
            && let Some(at) = pointer.filter(|at| inner.expand(6.0).contains(*at))
        {
            // Where a tap would carry the path on to, and from which end.
            let spot = place(to_unit(at));
            let from = if nearer_the_start(&shown, spot) { shown[0] } else { shown[shown.len() - 1] };
            p.add(egui::Shape::dashed_line(&[to_screen(from), to_screen(spot)], Stroke::new(1.5, Color32::from_white_alpha(110)), 5.0, 4.0));
            p.circle_stroke(to_screen(spot), 4.5, Stroke::new(1.5, Color32::WHITE));
        }
    }
    if turned {
        p.text(rect.left_bottom() + vec2(8.0, -4.0), Align2::LEFT_BOTTOM, "turns round the dashed line", theme::font(10.0), theme::HINT());
    }
    if path {
        // Which end the pipe starts at: a taper thins it towards the other.
        let start = to_screen(shown[0]);
        let below = start.y < rect.center().y;
        let (offset, align) = if below { (vec2(0.0, 9.0), Align2::CENTER_TOP) } else { (vec2(0.0, -9.0), Align2::CENTER_BOTTOM) };
        p.text(start + offset, align, "start", theme::font(10.0), theme::HINT());
    }
    let help = match drawing {
        Drawing::Profile => {
            "The shape's profile, turned round the dashed line to make it, as on a lathe. Drag a corner to move it; tap an edge to put a corner there; double tap or right-click a corner to take it away."
        }
        Drawing::Outline => {
            "The shape's outline, seen from above; it stands up as tall as the shape. Drag a corner to move it; tap an edge to put a corner there; double tap or right-click a corner to take it away."
        }
        Drawing::Path => {
            "The path the pipe follows, seen from above. Drag a point to move it; tap the line to put a point there; tap an empty spot to carry the path on from its nearer end; double tap or right-click a point to take it away."
        }
    };
    theme::tip(response, cx.tips, help);

    // The ready-made ones.
    let presets = outline_presets(drawing);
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

/// Whether `spot` is nearer the first point of a path than its last: the end a new point joins.
fn nearer_the_start(points: &[Vec2], spot: Vec2) -> bool {
    match (points.first(), points.last()) {
        (Some(first), Some(last)) => first.distance_squared(spot) < last.distance_squared(spot),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_board_draws_and_a_preset_is_lit() {
        let ctx = egui::Context::default();
        sculpt_toolkit::theme::install(&ctx);
        let mut bench = sculpt_toolkit::testing::Bench::new();
        for drawing in [Drawing::Outline, Drawing::Profile, Drawing::Path] {
            let outline = Outline::from_corners(outline_presets(drawing)[0].1);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                bench.call(|cx| assert!(board(ui, cx, &outline, drawing).is_none()));
            });
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        }
    }

    #[test]
    fn a_new_point_joins_the_nearer_end_of_a_path() {
        let path = [Vec2::new(-1.0, 1.0), Vec2::new(-1.0, -1.0), Vec2::new(1.0, -1.0)];
        assert!(nearer_the_start(&path, Vec2::new(-0.5, 1.0)));
        assert!(!nearer_the_start(&path, Vec2::new(1.0, 0.0)));
        assert!(!nearer_the_start(&[], Vec2::ZERO));
    }
}
