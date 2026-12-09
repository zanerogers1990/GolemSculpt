//! `--demo-tool shapes:<what>`: a build set up to look at, through the agent's own commands (which
//! run what the panel and the viewport run). `mug` is a hollow cup with its top cut open and a ring
//! for a handle; `robot` a blockout mirrored left to right, soft joins and a chamfered head; `cut` a
//! box with crisp cuts. Add `+made` to finish it into an object, as Done does.

use glam::Vec3;
use sculpt_geom::Aabb;
use sculpt_toolkit::{Ctx, Saved};

use crate::tool::{ShapesTool, reference_size, scene_bounds};

fn v(x: f32, y: f32, z: f32) -> Saved {
    Saved::numbers(&[x, y, z])
}

impl ShapesTool {
    /// Runs one of the agent's commands for the demo; a refusal is said in the status line.
    fn demo_command(&mut self, cx: &mut Ctx, name: &str, args: Saved) {
        if let Some(Err(e)) = self.run_command(cx, name, &args) {
            cx.status(format!("Demo: {e}"), false);
        }
    }
}

pub(crate) fn demo(tool: &mut ShapesTool, cx: &mut Ctx, what: &str) {
    let words: Vec<&str> = what.split('+').map(str::trim).collect();
    if !tool.shapes().is_empty() || tool.editing().is_some() {
        tool.start_new(cx);
    }
    // Beside the scene, the size of its main object.
    let s = reference_size(cx).max(0.5);
    let scene = scene_bounds(cx);
    let c = if scene.is_empty() { Vec3::ZERO } else { Vec3::new(scene.max.x + s * 1.2, scene.center().y, scene.center().z) };
    let at = |x: f32, y: f32, z: f32| v(c.x + x * s, c.y + y * s, c.z + z * s);
    let size = |x: f32, y: f32, z: f32| v(x * s, y * s, z * s);
    let shape = |kind: &str, position: Saved, sized: Saved, extra: Vec<(&str, Saved)>| {
        let mut fields = vec![("kind".to_owned(), Saved::from(kind)), ("position".to_owned(), position), ("size".to_owned(), sized)];
        fields.extend(extra.into_iter().map(|(k, v)| (k.to_owned(), v)));
        Saved::Fields(fields)
    };
    let mut selected_last = None;
    if words.contains(&"mug") {
        tool.demo_command(cx, "add", shape("Cylinder", at(0.0, 0.0, 0.0), size(0.8, 1.0, 0.8), vec![("round", 0.15.into()), ("hollow", 0.12.into()), ("shape_name", "Cup".into())]));
        tool.demo_command(
            cx,
            "add",
            shape("Ring", at(0.6, 0.0, 0.0), size(0.44, 0.1, 0.44), vec![("rotation", v(90.0, 0.0, 0.0)), ("blend", 0.2.into()), ("shape_name", "Handle".into())]),
        );
        tool.demo_command(
            cx,
            "add",
            shape("Cylinder", at(0.0, 0.45, 0.0), size(0.64, 0.3, 0.64), vec![("mode", "Cut".into()), ("blend", 0.0.into()), ("shape_name", "Opening".into())]),
        );
        selected_last = Some(2);
    } else if words.contains(&"robot") {
        tool.demo_command(cx, "add", shape("Box", at(0.0, 0.0, 0.0), size(0.6, 0.8, 0.4), vec![("round", 0.15.into()), ("shape_name", "Body".into())]));
        tool.demo_command(
            cx,
            "add",
            shape("Box", at(0.0, 0.62, 0.0), size(0.36, 0.3, 0.32), vec![("blend", 0.35.into()), ("join", "Chamfer".into()), ("shape_name", "Head".into())]),
        );
        tool.demo_command(cx, "add", shape("Capsule", at(0.42, 0.05, 0.0), size(0.16, 0.62, 0.16), vec![("rotation", v(0.0, 0.0, 12.0)), ("blend", 0.35.into()), ("shape_name", "Arm".into())]));
        tool.demo_command(cx, "add", shape("Cylinder", at(0.16, -0.62, 0.0), size(0.2, 0.5, 0.2), vec![("round", 0.3.into()), ("blend", 0.3.into()), ("shape_name", "Leg".into())]));
        tool.demo_command(cx, "add", shape("Ball", at(0.08, 0.66, 0.16), size(0.09, 0.09, 0.09), vec![("mode", "Cut".into()), ("blend", 0.0.into()), ("shape_name", "Eye".into())]));
        tool.demo_command(cx, "settings", Saved::fields([("mirror_x", true.into())]));
        selected_last = Some(2);
    } else if words.contains(&"cut") {
        tool.demo_command(cx, "add", shape("Box", at(0.0, 0.0, 0.0), size(1.0, 0.6, 0.8), vec![("round", 0.05.into()), ("blend", 0.0.into()), ("shape_name", "Block".into())]));
        tool.demo_command(cx, "add", shape("Ball", at(0.45, 0.3, 0.0), size(0.6, 0.6, 0.6), vec![("mode", "Cut".into()), ("blend", 0.0.into())]));
        tool.demo_command(
            cx,
            "add",
            shape("Cylinder", at(-0.2, 0.0, 0.0), size(0.3, 1.0, 0.3), vec![("rotation", v(90.0, 0.0, 0.0)), ("mode", "Cut".into()), ("blend", 0.0.into())]),
        );
        selected_last = Some(1);
    }
    if let Some(n) = selected_last {
        tool.demo_command(cx, "select", Saved::fields([("shape", Saved::from(n as i32))]));
    }
    let shown = tool.world_bounds();
    cx.frame_view(Aabb::union(shown, scene));
    if words.contains(&"made") {
        let result = tool.finish_and_wait(cx);
        if let Err(e) = result {
            cx.status(e, false);
        }
        // The tool stays up on the made object, so the screenshot shows its panel.
        tool.refresh_space(cx);
    }
}
