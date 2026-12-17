//! The pull handles: a dot in the middle of each side of the picked shape. Dragging one moves that
//! side along the shape's own axis and leaves the opposite side where it is, so a box is made
//! longer one way without being moved back afterwards.
//!
//! The gizmo sizes a shape about its middle; this is the other half of sizing, the one hard
//! surface work wants most ("this plate, 5 mm longer at this end"). The dots lie on the gizmo's own
//! lines, so while the pointer is on one the gizmo steps aside: the dot is what a press takes.

use glam::{Vec2, Vec3};
use sculpt_geom::units;
use sculpt_solid::Piece;
use sculpt_solid::model::MIN_HALF;
use sculpt_toolkit::draw::{Label, Run};
use sculpt_toolkit::{Color32, Ctx, Draw};

use crate::gestures::Gesture;
use crate::panel::ACCENT_SHAPES;
use crate::tool::ShapesTool;

/// How near (pixels) the pointer must be to a dot to be on it.
const GRAB: f32 = 11.0;
/// A dot nearer the shape's middle than this (pixels) is not offered: the shape is too small on
/// screen to tell its sides apart, and the gizmo's own middle is there.
const TOO_NEAR: f32 = 16.0;
/// A side whose way out is within about 14 degrees of the line of sight is not offered: a drag
/// along it is all depth.
const END_ON: f32 = 0.97;
/// A side that faces away by more than this is on the far side of the shape: drawn faintly.
const FAR_SIDE: f32 = 0.2;

const DOT: Color32 = Color32::from_rgb(244, 244, 248);
const DOT_FAR: Color32 = Color32::from_rgba_premultiplied(120, 120, 124, 130);
const DOT_EDGE: Color32 = Color32::from_rgb(18, 20, 26);
const LABEL_BACKGROUND: Color32 = Color32::from_rgba_premultiplied(16, 18, 24, 230);
const AXIS_INK: [Color32; 3] = [Color32::from_rgb(255, 110, 110), Color32::from_rgb(120, 230, 120), Color32::from_rgb(120, 165, 255)];

/// One side of a shape: one of its own axes, and which way along it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Side {
    pub axis: usize,
    pub positive: bool,
}

impl Side {
    pub const ALL: [Side; 6] = [
        Side { axis: 0, positive: true },
        Side { axis: 0, positive: false },
        Side { axis: 1, positive: true },
        Side { axis: 1, positive: false },
        Side { axis: 2, positive: true },
        Side { axis: 2, positive: false },
    ];

    /// "+X", "-Y"...: as the panel names the shape's axes.
    pub fn name(self) -> &'static str {
        match (self.axis, self.positive) {
            (0, true) => "+X",
            (0, false) => "-X",
            (1, true) => "+Y",
            (1, false) => "-Y",
            (2, true) => "+Z",
            _ => "-Z",
        }
    }

    /// A side from its name, however it is cased or spaced ("+x", "- Z", "x" for +X).
    pub fn parse(text: &str) -> Option<Side> {
        let text: String = text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_uppercase();
        let (positive, letter) = match text.strip_prefix('-') {
            Some(rest) => (false, rest),
            None => (true, text.strip_prefix('+').unwrap_or(&text)),
        };
        let axis = match letter {
            "X" => 0,
            "Y" => 1,
            "Z" => 2,
            _ => return None,
        };
        Some(Side { axis, positive })
    }

    /// The way out of the side, along the shape's own axes.
    pub fn out(self) -> Vec3 {
        let mut out = Vec3::ZERO;
        out[self.axis] = if self.positive { 1.0 } else { -1.0 };
        out
    }

    pub fn opposite(self) -> Side {
        Side { axis: self.axis, positive: !self.positive }
    }
}

/// The middle of a side of `piece`, in the build's space.
pub fn side_middle(piece: &Piece, side: Side) -> Vec3 {
    piece.position + piece.rotation * (side.out() * piece.half[side.axis])
}

/// `piece` with `side` moved out by `by` (the build's units; negative moves it in) and the opposite
/// side left exactly where it is. A side cannot be pushed through the one opposite.
pub fn pulled(piece: &Piece, side: Side, by: f32) -> Piece {
    if !by.is_finite() {
        return *piece;
    }
    let was = piece.half[side.axis];
    let half = (was + by * 0.5).max(MIN_HALF);
    let mut out = *piece;
    out.half[side.axis] = half;
    out.position = piece.position + piece.rotation * (side.out() * (half - was));
    out.sane()
}

/// How far along the line through `from` towards `along` (a unit vector) the point nearest a ray
/// is. `None` when the line and the ray run the same way: every point is as near as another.
fn along_line(from: Vec3, along: Vec3, origin: Vec3, dir: Vec3) -> Option<f32> {
    let b = along.dot(dir);
    let across = 1.0 - b * b;
    if !(across > 1e-4) {
        return None;
    }
    let w = from - origin;
    let t = (b * dir.dot(w) - along.dot(w)) / across;
    t.is_finite().then_some(t)
}

/// A dot on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dot {
    pub side: Side,
    pub at: Vec2,
    /// On the far side of the shape, seen through it.
    pub far: bool,
}

impl ShapesTool {
    /// The shape that has pull handles: the one picked, when it is picked on its own (a whole
    /// group, or several shapes, are sized together by the gizmo).
    pub(crate) fn pull_index(&self) -> Option<usize> {
        if self.session.picked_group().is_some() || self.session.group().len() != 1 {
            return None;
        }
        // A shape of a bent group is not seen where its sides are kept: the gizmo sizes it.
        self.session.selected.filter(|&index| index < self.session.shapes.build.pieces.len() && crate::bend::warp_of(&self.session.shapes, index).is_none())
    }

    /// The dots of the picked shape, where they are on screen now.
    pub(crate) fn pull_dots(&self, cx: &Ctx) -> Vec<Dot> {
        let Some(piece) = self.pull_index().map(|index| self.session.shapes.build.pieces[index]) else { return Vec::new() };
        let centre = self.space.to_world(piece.position);
        let Some(centre_px) = cx.view.project(centre) else { return Vec::new() };
        let sight = cx.view.ray(centre_px).dir;
        Side::ALL
            .iter()
            .filter_map(|&side| {
                let world = self.space.to_world(side_middle(&piece, side));
                let out = (world - centre).try_normalize()?;
                let facing = out.dot(sight);
                if facing.abs() > END_ON {
                    return None;
                }
                let at = cx.view.project(world)?;
                if at.distance(centre_px) < TOO_NEAR || !cx.view.contains(at) {
                    return None;
                }
                Some(Dot { side, at, far: facing > FAR_SIDE })
            })
            .collect()
    }

    /// The dot under a pixel: the nearest within reach, a near side before a far one.
    pub(crate) fn pull_dot_at(&self, cx: &Ctx, px: Vec2) -> Option<Side> {
        self.pull_dots(cx)
            .into_iter()
            .filter(|dot| dot.at.distance(px) <= GRAB)
            .min_by(|a, b| (a.far, a.at.distance(px)).partial_cmp(&(b.far, b.at.distance(px))).unwrap_or(std::cmp::Ordering::Equal))
            .map(|dot| dot.side)
    }

    /// Follows the pointer: which dot it is on, if any. While it is on one the gizmo is put away
    /// (see `refresh_gizmo`), so the press that follows is the dot's.
    ///
    /// The app says the pointer is not free (`hovering`) while it rests on a handle of the gizmo,
    /// which is just where a dot often is: both lie on the shape's own axes. So a pointer that is
    /// not free still lights a dot, unless the tool knows why it is not: a drag of its own, a drag
    /// it passed on (the camera turning: `passed_press`), or Alt held to move the camera.
    pub(crate) fn refresh_pull_hover(&mut self, cx: &Ctx) {
        if cx.hovering {
            self.passed_press = false;
        }
        let busy = cx.clean_view
            || self.gesture.is_dragging()
            || self.session.gizmo_before.is_some()
            || self.armed.is_some()
            || self.armed_part.is_some()
            || cx.mods.alt
            || (!cx.hovering && self.passed_press)
            || !cx.view.contains(cx.pointer);
        self.pull_hover = if busy { None } else { self.pull_dot_at(cx, cx.pointer) };
    }

    /// Whether the dots have the pointer: on one, or dragging one.
    pub(crate) fn pull_has_pointer(&self) -> bool {
        self.pull_hover.is_some() || matches!(self.gesture, Gesture::Pulling { .. })
    }

    /// A press on a dot begins a pull. False if the pointer is on none.
    pub(crate) fn press_pull(&mut self, cx: &mut Ctx) -> bool {
        if cx.clean_view {
            return false;
        }
        let Some(index) = self.pull_index() else { return false };
        let Some(side) = self.pull_dot_at(cx, cx.pointer) else { return false };
        let was = self.session.shapes.build.pieces[index];
        // Where on the side's own line the press landed: the drag is measured from there, so the
        // side does not jump by however far off the dot's middle the press was.
        let Some(grab) = self.pull_reach(cx, &was, side) else { return false };
        self.gesture = Gesture::Pulling { index, side, was, grab, before: self.session.snapshot() };
        self.pull_hover = None;
        true
    }

    /// How far out along `side`'s line (from the side's middle as `piece` has it, the build's units)
    /// the pointer is.
    fn pull_reach(&self, cx: &Ctx, piece: &Piece, side: Side) -> Option<f32> {
        let ray = cx.view.ray(cx.pointer);
        let (origin, dir) = (self.space.to_build(ray.origin), self.space.direction_to_build(ray.dir));
        along_line(side_middle(piece, side), piece.rotation * side.out(), origin, dir)
    }

    /// The pointer moved with a dot held: the side follows it along its line. With snapping on the
    /// shape's whole size along that axis goes in whole steps.
    pub(crate) fn drag_pull(&mut self, cx: &mut Ctx) {
        let Gesture::Pulling { index, side, was, grab, .. } = &self.gesture else { return };
        let (index, side, was, grab) = (*index, *side, *was, *grab);
        let Some(reach) = self.pull_reach(cx, &was, side) else { return };
        let mut moved = pulled(&was, side, reach - grab);
        if cx.snap.active(cx.mods) && cx.snap.step > 0.0 {
            let size = self.space.piece_to_world(&moved).scale[side.axis];
            if size > 1e-9 {
                let wanted = cx.snap.length(size).max(cx.snap.step);
                let half = moved.half[side.axis] * wanted / size;
                moved = pulled(&was, side, (half - was.half[side.axis]) * 2.0);
            }
        }
        if let Some(piece) = self.session.shapes.build.pieces.get_mut(index) {
            *piece = moved;
        }
        self.session.changed_at = cx.time;
    }

    /// Moves a side of shape `index` out by `by` (the scene's units, along the shape's own axis;
    /// negative moves it in) as one undo step: what a drag of its dot does, for the agent's `pull`.
    pub(crate) fn pull_side(&mut self, cx: &Ctx, index: usize, side: Side, by: f32) {
        let Some(piece) = self.session.shapes.build.pieces.get(index).copied() else { return };
        let size = self.space.piece_to_world(&piece).scale[side.axis];
        // The scene's units into the build's, along this axis of this shape.
        let per = if size > 1e-9 { piece.half[side.axis] * 2.0 / size } else { 1.0 };
        self.session.edit(cx.time, |shapes, _| shapes.build.pieces[index] = pulled(&piece, side, by * per));
    }

    /// Draws the picked shape's dots, and what the one under the pointer (or in hand) would do.
    pub(crate) fn draw_pull(&self, cx: &Ctx, draw: &mut Draw) {
        let Some(index) = self.pull_index() else { return };
        let piece = self.session.shapes.build.pieces[index];
        let held = match &self.gesture {
            Gesture::Pulling { side, .. } => Some(*side),
            Gesture::None => None,
            // Another drag is on (the shape is being moved): no dots until it ends.
            _ => return,
        };
        if self.session.gizmo_before.is_some() || self.armed.is_some() || self.armed_part.is_some() {
            return;
        }
        let lit = held.or(self.pull_hover);
        let centre_px = cx.view.project(self.space.to_world(piece.position));
        for dot in self.pull_dots(cx) {
            if Some(dot.side) == lit {
                continue;
            }
            // With one in hand the rest are put away: only that side is moving.
            if held.is_some() {
                continue;
            }
            match dot.far {
                true => draw.overlay.dot(dot.at, 3.5, DOT_FAR, DOT_EDGE),
                false => draw.overlay.dot(dot.at, 4.5, DOT, DOT_EDGE),
            }
        }
        let Some(side) = lit else { return };
        let (from, to) = (self.space.to_world(side_middle(&piece, side.opposite())), self.space.to_world(side_middle(&piece, side)));
        let Some(at) = cx.view.project(to) else { return };
        // The line the side moves along, from the side that stays.
        draw.overlay.line_3d(&cx.view, from, to, if held.is_some() { 2.0 } else { 1.5 }, ACCENT_SHAPES);
        if let Some(stays) = cx.view.project(from) {
            draw.overlay.square(stays, 3.0, DOT_EDGE, ACCENT_SHAPES);
        }
        draw.overlay.dot(at, 6.5, ACCENT_SHAPES, Color32::WHITE);
        // The shape's whole size along that axis, beside the dot and away from the shape.
        let size = self.space.piece_to_world(&piece).scale[side.axis];
        let push = centre_px.and_then(|c| (at - c).try_normalize()).unwrap_or(Vec2::new(0.0, -1.0));
        draw.overlay.label(Label {
            at,
            push,
            gap: 12.0,
            runs: vec![
                Run::new(["X ", "Y ", "Z "][side.axis], AXIS_INK[side.axis]).bold(),
                Run::new(units::format(size, cx.unit, true), Color32::WHITE),
            ],
            background: LABEL_BACKGROUND,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;
    use sculpt_solid::Kind;

    #[test]
    fn a_pulled_side_moves_and_the_opposite_side_stays() {
        let mut piece = Piece::new(Kind::Box);
        piece.position = Vec3::new(1.0, 2.0, 3.0);
        piece.rotation = Quat::from_rotation_z(0.6) * Quat::from_rotation_x(-0.3);
        piece.half = Vec3::new(0.5, 0.2, 0.3);
        for side in Side::ALL {
            for by in [0.4, -0.15, 3.0] {
                let moved = pulled(&piece, side, by);
                let far = side.opposite();
                assert!(side_middle(&moved, far).distance(side_middle(&piece, far)) < 1e-5, "{} by {by}: the far side moved", side.name());
                let went = (side_middle(&moved, side) - side_middle(&piece, side)).dot(piece.rotation * side.out());
                assert!((went - by).abs() < 1e-5, "{} by {by}: went {went}", side.name());
                // Nothing else of it changes.
                let other = (side.axis + 1) % 3;
                assert_eq!((moved.half[other], moved.rotation, moved.kind), (piece.half[other], piece.rotation, piece.kind));
            }
        }
    }

    #[test]
    fn a_side_cannot_be_pushed_through_the_one_opposite() {
        let mut piece = Piece::new(Kind::Cylinder);
        piece.half = Vec3::new(0.5, 0.25, 0.5);
        let side = Side { axis: 1, positive: true };
        let flat = pulled(&piece, side, -9.0);
        assert!(flat.half.y >= MIN_HALF && flat.half.y < 1e-3);
        assert!(side_middle(&flat, side.opposite()).distance(side_middle(&piece, side.opposite())) < 1e-5);
        // A number that is not one changes nothing.
        assert_eq!(pulled(&piece, side, f32::NAN), piece);
    }

    #[test]
    fn sides_are_named_as_the_panel_names_the_axes() {
        for side in Side::ALL {
            assert_eq!(Side::parse(side.name()), Some(side));
            assert_eq!(Side::parse(&side.name().to_lowercase()), Some(side));
        }
        assert_eq!(Side::parse(" - z "), Some(Side { axis: 2, positive: false }));
        assert_eq!(Side::parse("y"), Some(Side { axis: 1, positive: true }));
        assert_eq!(Side::parse("top"), None);
        assert_eq!(Side::parse(""), None);
    }

    #[test]
    fn the_point_of_a_line_nearest_a_ray() {
        // A line along X through the origin, a ray coming down at x = 2.
        let t = along_line(Vec3::ZERO, Vec3::X, Vec3::new(2.0, 5.0, 0.3), Vec3::NEG_Y).unwrap();
        assert!((t - 2.0).abs() < 1e-5);
        // A ray along the line has no nearest point.
        assert_eq!(along_line(Vec3::ZERO, Vec3::X, Vec3::new(0.0, 1.0, 0.0), Vec3::X), None);
    }
}
