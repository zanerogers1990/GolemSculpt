//! A trim or split worked from a script rather than a drag: the remote
//! control's `cut` command. The points are viewport pixels, as a drag's
//! would be, and the cut goes through the same snapshot, cutting and landing
//! code the Trim and Split tools use, so it behaves as the drag would.
//!
//! The cut runs on the spot, however big the mesh: a script has no later
//! frame to wait for.

use glam::{Vec2, Vec3};
use sculpt_cut::ScreenRegion;
use sculpt_toolkit::Ctx;

use crate::cut::{self, Cut, Landed, Snapshot};
use crate::screen::straight_back;

/// The shape the points make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outline {
    /// Two opposite corners.
    Box,
    /// A closed loop of three or more points.
    Lasso,
    /// Two points: covers the side the line's left-hand side faces on
    /// screen, as a line dragged left to right covers what is above it.
    Line,
}

/// What to do with what the shape covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Cut it away and close the hole; with `keep_covered`, cut away
    /// everything else instead.
    Trim { keep_covered: bool },
    /// Keep both sides; the covered one becomes a new object.
    Split,
}

/// What a scripted cut did.
pub struct Done {
    pub message: String,
    pub ok: bool,
    /// The object a split made.
    pub piece: Option<sculpt_toolkit::ObjectId>,
}

/// Cuts the selected object with a shape drawn through the camera in `cx`.
pub fn cut_from_script(cx: &mut Ctx, outline: Outline, points: &[Vec2], kind: Kind) -> Result<Done, String> {
    let view = cx.view;
    let points: Vec<Vec2> = points.iter().map(|p| p.clamp(Vec2::ZERO, view.size)).collect();
    let (region, through) = match outline {
        Outline::Box => match points[..] {
            [a, b, ..] => (ScreenRegion::rect(a, b)?, view),
            _ => return Err("A box takes two corner points.".to_owned()),
        },
        Outline::Lasso => {
            if points.len() < 3 {
                return Err("A lasso takes at least three points.".to_owned());
            }
            (ScreenRegion::lasso(&points)?, view)
        }
        Outline::Line => match points[..] {
            [a, b, ..] => (ScreenRegion::half_plane(a, b)?, straight_view(cx, &view)),
            _ => return Err("A line takes two points.".to_owned()),
        },
    };
    let cut = match kind {
        Kind::Trim { keep_covered } => Cut::Trim { remove_covered: !keep_covered },
        Kind::Split => Cut::Split,
    };
    let snapshot = Snapshot::take(cx, &through)?;
    let outcome = cut::run(&snapshot, &region, cut)?.bake(&snapshot, cut::plain);
    let Landed { message, ok, piece } = cut::land(cx, outcome);
    Ok(Done { message, ok, piece })
}

/// A line cuts straight back along the way the camera looks, as a snapping
/// line does in the tool (see `Region::cut_view`).
fn straight_view(cx: &Ctx, view: &sculpt_toolkit::View) -> sculpt_toolkit::View {
    let scene = cx.scene();
    let bounds = scene.bounds(scene.active());
    if bounds.is_empty() {
        return *view;
    }
    let middle: Vec3 = bounds.center();
    let straight = straight_back(view, view.depth_of(middle));
    match (view.project(middle), straight.project(middle)) {
        (Some(seen), Some(through)) if seen.distance(through) <= 1.0 => straight,
        _ => *view,
    }
}
