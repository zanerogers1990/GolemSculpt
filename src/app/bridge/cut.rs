//! `cut` through the Claude bridge: trims or splits the active object with a
//! box, lasso or line, as a drag of the Trim or Split tool would, without
//! driving the mouse.
//!
//! The shape is given in the window (fractions 0-1, like `stroke`) or as
//! points in the world that are projected through the camera as it is now.
//! Orthographic top, front and side views (`set_camera`) make the cut as
//! exact as the points are: it goes straight through the model along the way
//! the camera looks.

use glam::{Vec2, Vec3};
use serde_json::Value;
use sculpt_region::{CutKind, CutOutline, cut_from_script};

use super::{flag, key, text};
use crate::app::{Action, Running};

/// Points as a caller wrote them: lists of numbers, `width` of each.
fn points(args: &Value, name: &str, width: usize) -> Result<Option<Vec<Vec<f32>>>, String> {
    let Some(list) = args.get(name).filter(|v| !v.is_null()) else { return Ok(None) };
    let bad = || format!("{name} is a list of [{}] points.", ["x", "y", "z"][..width].join(", "));
    let list = list.as_array().ok_or_else(bad)?;
    list.iter()
        .map(|point| {
            let parts: Option<Vec<f32>> = (0..width).map(|i| Some(point.get(i)?.as_f64()? as f32)).collect();
            parts.filter(|parts| parts.iter().all(|v| v.is_finite())).ok_or_else(bad)
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

impl Running {
    /// `cut`: the active object (or `object`), trimmed or split by a shape.
    pub(super) fn cut_call(&mut self, args: &Value) -> Result<String, String> {
        let kind = match key(text(args, "action").unwrap_or("trim")).as_str() {
            "trim" | "cut" => CutKind::Trim { keep_covered: flag(args, "keep_covered").unwrap_or(false) },
            "split" => CutKind::Split,
            other => return Err(format!("action is \"trim\" or \"split\", not \"{other}\".")),
        };
        let outline = match key(text(args, "shape").unwrap_or("box")).as_str() {
            "box" | "rect" | "rectangle" => CutOutline::Box,
            "lasso" | "polygon" => CutOutline::Lasso,
            "line" => CutOutline::Line,
            other => return Err(format!("shape is \"box\", \"lasso\" or \"line\", not \"{other}\".")),
        };
        let screen = points(args, "points", 2)?;
        let world = points(args, "world_points", 3)?;
        if screen.is_some() == world.is_some() {
            return Err("cut needs either points (window fractions [x, y]) or world_points ([x, y, z]), one of them.".into());
        }
        let id = self.object(args)?;
        if id != self.doc.scene.active_id() {
            self.act(Action::SelectObject(id));
        }
        self.sync_view();
        let view = self.view;
        let at: Vec<Vec2> = match (screen, world) {
            (Some(list), _) => list.iter().map(|p| Vec2::new(p[0], p[1]) * view.size).collect(),
            (_, Some(list)) => {
                let mut at = Vec::new();
                for p in &list {
                    let world = Vec3::new(p[0], p[1], p[2]);
                    at.push(view.project(world).ok_or_else(|| format!("[{}, {}, {}] is behind the camera.", p[0], p[1], p[2]))?);
                }
                at
            }
            _ => unreachable!(),
        };
        let index = self.doc.tools.info_index(if kind == CutKind::Split { "split" } else { "trim" }).ok_or("The cut tools are not loaded.")?;
        let result = self.tools_call(index, None, |_tool, cx| cut_from_script(cx, outline, &at, kind)).ok_or("The cut tool is busy.")?;
        let done = result?;
        if done.ok { Ok(done.message) } else { Err(done.message) }
    }
}
