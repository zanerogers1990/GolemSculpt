//! `--demo-tool shapes:<what>`: a build set up to look at, through the agent's own commands (which
//! run what the panel and the viewport run). `mug` is a hollow cup with its top cut open and a ring
//! for a handle; `robot` a blockout mirrored left to right, soft joins and a chamfered head; `cut` a
//! box with crisp cuts; `hull` a hard-surface panel: fixed edge sizes, a raised plate held down by a
//! circle of hex bolts, a panel line round a row of vent slots, a pipe, a wedge fin, a raised arrow
//! drawn as an outline and a knob turned from a profile; `groups` a plate with a pocket cut into it
//! that leaves an island standing (a group that cuts) and a row of slotted bolts, each cut only by
//! its own slot (a group repeated). Add `+made` to
//! finish it into an object, as Done does, and `+away` as well to put the tool away after.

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
    } else if words.contains(&"casing") {
        // A shelled casing: one rounded block made hollow, a window cut into it to show the wall,
        // two bosses picked together.
        let len = |x: f32| Saved::from(x * s);
        tool.demo_command(cx, "settings", Saved::fields([("fixed_edges", true.into())]));
        tool.demo_command(cx, "add", shape("Box", at(0.0, 0.0, 0.0), size(1.2, 0.7, 0.9), vec![("round", len(0.12)), ("blend", len(0.0)), ("shape_name", "Casing".into())]));
        tool.demo_command(cx, "add", shape("Cylinder", at(-0.35, 0.4, 0.0), size(0.2, 0.2, 0.2), vec![("blend", len(0.04)), ("shape_name", "Boss".into())]));
        tool.demo_command(cx, "add", shape("Cylinder", at(0.35, 0.4, 0.0), size(0.2, 0.2, 0.2), vec![("blend", len(0.04)), ("shape_name", "Boss".into())]));
        tool.demo_command(
            cx,
            "add",
            shape("Box", at(0.2, 0.0, 0.45), size(0.5, 0.3, 0.3), vec![("mode", "Cut".into()), ("round", len(0.04)), ("blend", len(0.0)), ("shape_name", "Window".into())]),
        );
        tool.demo_command(cx, "settings", Saved::fields([("shell", len(0.05))]));
        tool.demo_command(cx, "select", Saved::fields([("shape", 2.into()), ("also", Saved::List(vec![3.into()]))]));
    } else if words.contains(&"groups") {
        let len = |x: f32| Saved::from(x * s);
        let these = |a: i32, b: i32| Saved::List(vec![a.into(), b.into()]);
        tool.demo_command(cx, "settings", Saved::fields([("fixed_edges", true.into())]));
        tool.demo_command(cx, "add", shape("Box", at(0.0, 0.0, 0.0), size(1.4, 0.24, 0.9), vec![("round", len(0.03)), ("blend", len(0.0)), ("shape_name", "Plate".into())]));
        // A pocket that leaves an island: the box and the cylinder cut out of it make one shape,
        // which the group then cuts out of the plate.
        tool.demo_command(cx, "add", shape("Box", at(-0.3, 0.09, -0.12), size(0.6, 0.12, 0.42), vec![("round", len(0.04)), ("blend", len(0.0)), ("shape_name", "Pocket".into())]));
        tool.demo_command(cx, "add", shape("Cylinder", at(-0.3, 0.09, -0.12), size(0.18, 0.2, 0.18), vec![("mode", "Cut".into()), ("blend", len(0.0)), ("shape_name", "Island".into())]));
        tool.demo_command(cx, "group", Saved::fields([("shapes", these(2, 3)), ("group_name", "Pocket with Island".into()), ("mode", "Cut".into()), ("blend", len(0.0))]));
        // A row of bolts, each with its own slot: the slot is wider than the bolt, and cuts only it.
        tool.demo_command(cx, "add", shape("Cylinder", at(-0.45, 0.15, 0.3), size(0.16, 0.08, 0.16), vec![("round", len(0.01)), ("blend", len(0.006)), ("shape_name", "Bolt".into())]));
        tool.demo_command(cx, "add", shape("Box", at(-0.45, 0.185, 0.3), size(0.22, 0.04, 0.028), vec![("mode", "Cut".into()), ("blend", len(0.0)), ("shape_name", "Slot".into())]));
        tool.demo_command(
            cx,
            "group",
            Saved::fields([
                ("shapes", these(4, 5)),
                ("group_name", "Slotted Bolt".into()),
                ("repeat", 4.into()),
                ("repeat_kind", "Line".into()),
                ("repeat_axis", "X".into()),
                ("repeat_gap", len(0.3)),
            ]),
        );
    } else if words.contains(&"hull") {
        let len = |x: f32| Saved::from(x * s);
        tool.demo_command(cx, "settings", Saved::fields([("fixed_edges", true.into())]));
        tool.demo_command(cx, "add", shape("Box", at(0.0, 0.0, 0.0), size(1.2, 0.4, 0.9), vec![("round", len(0.04)), ("blend", len(0.0)), ("shape_name", "Hull".into())]));
        tool.demo_command(
            cx,
            "add",
            shape("Box", at(-0.27, 0.2, 0.0), size(0.46, 0.3, 0.6), vec![("mode", "Raise".into()), ("depth", len(0.035)), ("blend", len(0.01)), ("shape_name", "Plate".into())]),
        );
        tool.demo_command(
            cx,
            "add",
            shape(
                "Prism",
                at(-0.08, 0.255, 0.0),
                size(0.06, 0.04, 0.06),
                vec![
                    ("sides", 6.0.into()),
                    ("blend", len(0.004)),
                    ("repeat", 6.0.into()),
                    ("repeat_kind", "Circle".into()),
                    ("repeat_axis", "Y".into()),
                    ("repeat_around", at(-0.27, 0.0, 0.0)),
                    ("shape_name", "Bolt".into()),
                ],
            ),
        );
        tool.demo_command(
            cx,
            "add",
            shape("Box", at(0.3, 0.2, 0.0), size(0.42, 0.3, 0.6), vec![("mode", "Groove".into()), ("depth", len(0.02)), ("width", len(0.012)), ("shape_name", "Panel Line".into())]),
        );
        tool.demo_command(
            cx,
            "add",
            shape(
                "Slot",
                at(0.3, 0.2, -0.165),
                size(0.26, 0.1, 0.045),
                vec![
                    ("mode", "Cut".into()),
                    ("blend", len(0.004)),
                    ("repeat", 4.0.into()),
                    ("repeat_axis", "Z".into()),
                    ("repeat_gap", len(0.11)),
                    ("shape_name", "Vent".into()),
                ],
            ),
        );
        tool.demo_command(
            cx,
            "add",
            shape("Tube", at(0.0, 0.0, 0.55), size(0.22, 0.3, 0.22), vec![("rotation", v(90.0, 0.0, 0.0)), ("hollow", 0.35.into()), ("blend", len(0.015)), ("shape_name", "Pipe".into())]),
        );
        tool.demo_command(
            cx,
            "add",
            shape("Wedge", at(-0.45, 0.35, -0.3), size(0.08, 0.3, 0.3), vec![("blend", len(0.02)), ("round", len(0.005)), ("shape_name", "Fin".into())]),
        );
        tool.demo_command(
            cx,
            "add",
            shape(
                "Outline",
                at(-0.32, 0.0, 0.45),
                size(0.3, 0.1, 0.18),
                vec![("rotation", v(90.0, 0.0, 0.0)), ("mode", "Raise".into()), ("depth", len(0.02)), ("outline_preset", "Arrow".into()), ("shape_name", "Emblem".into())],
            ),
        );
        tool.demo_command(
            cx,
            "add",
            shape("Turned", at(0.42, 0.27, 0.36), size(0.1, 0.14, 0.1), vec![("outline_preset", "Knob".into()), ("blend", len(0.006)), ("shape_name", "Knob".into())]),
        );
        // The knob: its profile is on the drawing board in the panel.
        selected_last = Some(9);
    }
    if let Some(n) = selected_last {
        tool.demo_command(cx, "select", Saved::fields([("shape", Saved::from(n as i32))]));
    }
    let shown = tool.world_bounds();
    cx.frame_view(Aabb::union(shown, scene));
    if !words.contains(&"made") {
        // A picture of the build shows it as it will be made, whenever the picture is taken.
        let shapes = &tool.session.shapes;
        tool.look.settle(&shapes.build, shapes.detail);
    }
    if words.contains(&"made") {
        let result = tool.finish_and_wait(cx);
        if let Err(e) = result {
            cx.status(e, false);
        }
        if words.contains(&"away") {
            // Put away, so the made object is seen as it is, without ghosts or the gizmo.
            cx.frame_view(tool.world_bounds());
            cx.finish();
        } else {
            // The tool stays up on the made object, so the screenshot shows its panel.
            tool.refresh_space(cx);
        }
    }
}
