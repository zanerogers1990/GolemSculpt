//! `--demo-tool shapes:<what>`: a build set up to look at, through the agent's own commands (which
//! run what the panel and the viewport run). `mug` is a hollow cup with its top cut open and a ring
//! for a handle; `robot` a blockout mirrored left to right, soft joins and a chamfered head; `cut` a
//! box with crisp cuts; `hull` a hard-surface panel: fixed edge sizes, a raised plate held down by a
//! circle of hex bolts, a panel line round a row of vent slots, a pipe, a wedge fin, a raised arrow
//! drawn as an outline and a knob turned from a profile; `groups` a plate with a pocket cut into it
//! that leaves an island standing (a group that cuts) and a row of slotted bolts, each cut only by
//! its own slot (a group repeated); `fillet` the three joins side by side at one width, a boss
//! standing on a plate and a pocket cut into it for each: soft, a fillet and a chamfer; `arcs` the
//! shapes an arc and a taper make, in a row on a base: a curved plate, a cut wheel, a handle, a
//! tapered block, post, gem and funnel; `pipes` the Pipe at work on a block: a bent pipe run, a
//! hollow elbow, a handle, a cable that snakes and a horn that tapers to a point; `stamps` words and
//! a picture at work on a plate: a name raised, a line sunk in, and a cog from a picture file
//! standing on it; `blend` shapes standing on the scene's main object, which is first roughed
//! up as a sculpt is, ready to be blended into it: horns, eye sockets, a nose, a raised brow and a
//! name pressed in (`blend+in` blends them in as the panel's button does); `bend` whole groups bent,
//! twisted and tapered: a plate with its lettering and rivets curved into an arc, a strap with a
//! name on it closed into a ring, a square bar twisted, a rod repeated round a circle twisted
//! into a rope and a horn drawn out to a point. Add `+made` to finish
//! it into an object, as Done does, and `+away` as well to put the tool away after.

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

/// Shapes standing on the scene's main object, to blend into it; `blend_in` does so.
fn blend_demo(tool: &mut ShapesTool, cx: &mut Ctx, blend_in: bool) {
    let Some(main) = cx.scene().objects().first().copied() else { return };
    // Roughed up as a sculpt is: broad lumps, and fine wrinkles that only its own triangles can
    // keep.
    let rough = cx.scene().mesh(main).map(|mesh| {
        let bounds = Aabb::of(mesh.positions);
        let (middle, r) = (bounds.center(), (bounds.size().max_element() * 0.5).max(1e-6));
        let positions: Vec<Vec3> = mesh
            .positions
            .iter()
            .zip(mesh.normals)
            .map(|(&p, &n)| {
                let d = (p - middle) / r;
                let lumps = (d.x * 5.0 + 0.7).sin() * (d.y * 4.0 - 0.7).cos() * 0.05 + (d.z * 7.0 + 1.4).sin() * 0.03;
                let wrinkles = (d.x * 70.0).sin() * (d.y * 70.0 + 0.7).sin() * (d.z * 70.0).cos() * 0.006;
                p + n * (lumps + wrinkles) * r
            })
            .collect();
        sculpt_geom::TriMesh::new(positions, mesh.indices.to_vec())
    });
    if let Some(rough) = rough {
        cx.commit("Rough Up", vec![sculpt_toolkit::Command::Replace { object: main, mesh: rough.into() }]);
    }
    let bounds = cx.scene().bounds(main);
    let (c, r) = (bounds.center(), bounds.size().max_element() * 0.5);
    let at = |x: f32, y: f32, z: f32| v(c.x + x * r, c.y + y * r, c.z + z * r);
    let size = |x: f32, y: f32, z: f32| v(x * r, y * r, z * r);
    let len = |x: f32| Saved::from(x * r);
    let shape = |kind: &str, position: Saved, sized: Saved, extra: Vec<(&str, Saved)>| {
        let mut fields = vec![("kind".to_owned(), Saved::from(kind)), ("position".to_owned(), position), ("size".to_owned(), sized)];
        fields.extend(extra.into_iter().map(|(k, v)| (k.to_owned(), v)));
        Saved::Fields(fields)
    };
    tool.demo_command(cx, "settings", Saved::fields([("fixed_edges", true.into()), ("detail", 400.0.into())]));
    for (side, name) in [(-1.0f32, "Left Horn"), (1.0, "Right Horn")] {
        let extra = vec![("rotation", v(0.0, 0.0, -24.0 * side)), ("blend", len(0.09)), ("join", "Fillet".into()), ("shape_name", name.into())];
        tool.demo_command(cx, "add", shape("Cone", at(0.42 * side, 0.98, 0.0), size(0.3, 0.7, 0.3), extra));
    }
    for (side, name) in [(-1.0f32, "Left Eye"), (1.0, "Right Eye")] {
        let extra = vec![("mode", "Cut".into()), ("blend", len(0.03)), ("shape_name", name.into())];
        tool.demo_command(cx, "add", shape("Ball", at(0.34 * side, 0.2, 0.9), size(0.26, 0.26, 0.26), extra));
    }
    tool.demo_command(cx, "add", shape("Capsule", at(0.0, -0.08, 1.0), size(0.16, 0.34, 0.16), vec![("blend", len(0.07)), ("shape_name", "Nose".into())]));
    let brow = vec![("mode", "Raise".into()), ("depth", len(0.035)), ("round", len(0.04)), ("blend", len(0.012)), ("join", "Fillet".into()), ("shape_name", "Brow".into())];
    tool.demo_command(cx, "add", shape("Box", at(0.0, 0.52, 0.72), size(1.1, 0.13, 0.6), brow));
    // A name pressed in under the nose, lying on the surface there: tipped forward to face the
    // way the surface does.
    let name = vec![("text", Saved::from("GOLEM")), ("rotation", v(123.0, 0.0, 0.0)), ("mode", "Inset".into()), ("depth", len(0.025)), ("blend", len(0.0)), ("shape_name", "Name".into())];
    // Thick, so that the surface is inside it all along the word: an inset goes its depth under
    // the surface wherever the shape is, and the surface curves away under the ends.
    tool.demo_command(cx, "add", shape("Stamp", at(0.0, -0.55, 0.83), size(0.5, 0.5, 0.13), name));
    tool.demo_command(cx, "select", Saved::fields([("shape", Saved::from(0))]));
    cx.frame_view(Aabb::union(tool.world_bounds(), bounds));
    if blend_in {
        if let Err(e) = tool.blend_now(cx, main) {
            cx.status(e, false);
        }
        cx.frame_view(cx.scene().bounds(main));
    } else {
        // A picture of the shapes shows them as they will be, whenever the picture is taken.
        let shapes = &tool.session.shapes;
        tool.look.settle(&shapes.build, shapes.detail);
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
    if words.contains(&"blend") {
        blend_demo(tool, cx, words.contains(&"in"));
        return;
    }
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
    } else if words.contains(&"bend") {
        let len = |x: f32| Saved::from(x * s);
        let these = |range: std::ops::RangeInclusive<i32>| Saved::List(range.map(Saved::from).collect());
        tool.demo_command(cx, "settings", Saved::fields([("fixed_edges", true.into()), ("detail", 420.0.into())]));
        // A plate made flat, with a name raised on it and a row of rivets along each edge, then
        // curved as one piece.
        tool.demo_command(cx, "add", shape("Box", at(0.0, 0.5, 0.0), size(1.5, 0.06, 0.5), vec![("round", len(0.012)), ("blend", len(0.0)), ("shape_name", "Plate".into())]));
        tool.demo_command(
            cx,
            "add",
            shape("Stamp", at(0.0, 0.53, 0.0), len(0.95), vec![("text", "GOLEM".into()), ("mode", "Raise".into()), ("depth", len(0.022)), ("blend", len(0.005)), ("join", "Fillet".into())]),
        );
        for z in [-0.2f32, 0.2] {
            let rivets = vec![("round", len(0.012)), ("blend", len(0.004)), ("repeat", 9.0.into()), ("repeat_kind", "Line".into()), ("repeat_axis", "X".into()), ("repeat_gap", len(0.165)), ("shape_name", "Rivets".into())];
            tool.demo_command(cx, "add", shape("Cylinder", at(-0.66, 0.535, z), size(0.05, 0.03, 0.05), rivets));
        }
        tool.demo_command(cx, "group", Saved::fields([("shapes", these(1..=4)), ("group_name", "Curved Plate".into()), ("blend", len(0.0)), ("bend", (-150.0).into())]));
        // A strap standing on edge with a name on its face, closed into a ring.
        tool.demo_command(cx, "add", shape("Box", at(0.0, -0.32, 0.3), size(1.7, 0.2, 0.05), vec![("round", len(0.0)), ("blend", len(0.0)), ("shape_name", "Strap".into())]));
        let name = vec![("text", Saved::from("HAND MADE * ")), ("rotation", v(90.0, 0.0, 0.0)), ("mode", "Raise".into()), ("depth", len(0.014)), ("blend", len(0.0))];
        tool.demo_command(cx, "add", shape("Stamp", at(0.0, -0.32, 0.325), len(1.6), name));
        tool.demo_command(cx, "group", Saved::fields([("shapes", these(5..=6)), ("group_name", "Ring".into()), ("blend", len(0.0)), ("bend", (-360.0).into())]));
        // A square bar, twisted.
        tool.demo_command(cx, "add", shape("Box", at(-1.05, 0.2, 0.0), size(0.13, 1.0, 0.13), vec![("round", len(0.008)), ("blend", len(0.0)), ("shape_name", "Bar".into())]));
        tool.demo_command(cx, "group", Saved::fields([("shapes", these(7..=7)), ("group_name", "Twisted Bar".into()), ("blend", len(0.0)), ("twist", 360.0.into())]));
        // A rod repeated round a circle, three strands side by side, twisted into a rope.
        let strand = vec![
            ("round", len(0.02)),
            ("blend", len(0.006)),
            ("repeat", 3.0.into()),
            ("repeat_kind", "Circle".into()),
            ("repeat_axis", "Y".into()),
            ("repeat_around", at(-0.8, 0.2, 0.0)),
            ("shape_name", "Strands".into()),
        ];
        tool.demo_command(cx, "add", shape("Cylinder", at(-0.758, 0.2, 0.0), size(0.085, 1.0, 0.085), strand));
        tool.demo_command(cx, "group", Saved::fields([("shapes", these(8..=8)), ("group_name", "Rope".into()), ("blend", len(0.0)), ("twist", 900.0.into())]));
        // A six-sided bar drawn out to a point, twisted and curled: a horn.
        tool.demo_command(cx, "add", shape("Prism", at(1.1, 0.2, 0.0), size(0.3, 1.0, 0.3), vec![("sides", 6.0.into()), ("round", len(0.0)), ("blend", len(0.0)), ("shape_name", "Horn".into())]));
        let horn = [("shapes", these(9..=9)), ("group_name", "Horn".into()), ("blend", len(0.0)), ("taper", 0.86.into()), ("twist", 240.0.into()), ("bend", 100.0.into()), ("bend_along", "Y".into()), ("bend_toward", "X".into())];
        tool.demo_command(cx, "group", Saved::fields(horn));
        // The plate picked whole: its card has Bend, Twist and Taper.
        tool.demo_command(cx, "select", Saved::fields([("group", "Curved Plate".into())]));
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
    } else if words.contains(&"fillet") {
        let len = |x: f32| Saved::from(x * s);
        tool.demo_command(cx, "settings", Saved::fields([("fixed_edges", true.into())]));
        tool.demo_command(cx, "add", shape("Box", at(0.0, 0.0, 0.0), size(1.5, 0.2, 0.8), vec![("round", len(0.0)), ("blend", len(0.0)), ("shape_name", "Plate".into())]));
        for (n, join) in ["Soft", "Fillet", "Chamfer"].into_iter().enumerate() {
            let x = (n as f32 - 1.0) * 0.48;
            let named = |what: &str| Saved::from(format!("{join} {what}").as_str());
            tool.demo_command(
                cx,
                "add",
                shape("Cylinder", at(x, 0.2, -0.16), size(0.26, 0.4, 0.26), vec![("round", len(0.0)), ("blend", len(0.07)), ("join", join.into()), ("shape_name", named("Boss"))]),
            );
            tool.demo_command(
                cx,
                "add",
                shape("Box", at(x, 0.1, 0.2), size(0.26, 0.16, 0.2), vec![("mode", "Cut".into()), ("round", len(0.0)), ("blend", len(0.04)), ("join", join.into()), ("shape_name", named("Pocket"))]),
            );
        }
        // The fillet's boss picked, so the panel shows its join.
        selected_last = Some(4);
    } else if words.contains(&"arcs") {
        let len = |x: f32| Saved::from(x * s);
        tool.demo_command(cx, "settings", Saved::fields([("fixed_edges", true.into()), ("detail", 400.0.into())]));
        tool.demo_command(cx, "add", shape("Box", at(0.0, 0.0, 0.0), size(2.4, 0.12, 0.7), vec![("round", len(0.02)), ("blend", len(0.0)), ("shape_name", "Base".into())]));
        // Each stands on the base, `height` tall, the `n`th along it.
        let stand = |n: usize, height: f32| at(-0.99 + n as f32 * 0.33, 0.06 + height * 0.5, 0.0);
        let plain = |name: &str| vec![("round", len(0.008)), ("blend", len(0.015)), ("join", "Fillet".into()), ("shape_name", name.into())];
        let with = |name: &str, more: Vec<(&'static str, Saved)>| plain(name).into_iter().chain(more).collect::<Vec<_>>();
        // A tube cut down to part of its turn is a curved plate.
        tool.demo_command(cx, "add", shape("Tube", stand(0, 0.36), size(0.3, 0.36, 0.3), with("Curved Plate", vec![("hollow", 0.16.into()), ("arc", 150.0.into())])));
        tool.demo_command(cx, "add", shape("Cylinder", stand(1, 0.16), size(0.27, 0.16, 0.27), with("Cut Wheel", vec![("arc", 270.0.into())])));
        // Half a ring, stood up: a handle. Its front, the half that is kept, is turned to point up.
        tool.demo_command(
            cx,
            "add",
            shape("Ring", at(-0.99 + 2.0 * 0.33, 0.06, 0.0), size(0.26, 0.05, 0.26), with("Handle", vec![("arc", 180.0.into()), ("rotation", v(-90.0, 0.0, 0.0))])),
        );
        tool.demo_command(cx, "add", shape("Box", stand(3, 0.3), size(0.25, 0.3, 0.25), with("Tapered Block", vec![("taper", 0.5.into())])));
        tool.demo_command(cx, "add", shape("Cylinder", stand(4, 0.34), size(0.25, 0.34, 0.25), with("Tapered Post", vec![("taper", 0.4.into())])));
        tool.demo_command(cx, "add", shape("Prism", stand(5, 0.24), size(0.27, 0.24, 0.27), with("Gem", vec![("sides", 6.0.into()), ("taper", 0.7.into())])));
        tool.demo_command(cx, "add", shape("Tube", stand(6, 0.3), size(0.28, 0.3, 0.28), with("Funnel", vec![("hollow", 0.14.into()), ("taper", 0.6.into())])));
        // The curved plate picked: a Tube has both sliders.
        selected_last = Some(2);
    } else if words.contains(&"pipes") {
        let len = |x: f32| Saved::from(x * s);
        let path = |points: &[[f32; 2]]| Saved::List(points.iter().map(|p| Saved::numbers(p)).collect());
        tool.demo_command(cx, "settings", Saved::fields([("fixed_edges", true.into()), ("detail", 400.0.into())]));
        tool.demo_command(cx, "add", shape("Box", at(0.0, 0.0, 0.0), size(1.6, 0.5, 1.0), vec![("round", len(0.03)), ("blend", len(0.0)), ("shape_name", "Block".into())]));
        let bar = |name: &str, more: Vec<(&'static str, Saved)>| {
            vec![("blend", len(0.02)), ("join", "Fillet".into()), ("shape_name", name.into())].into_iter().chain(more).collect::<Vec<_>>()
        };
        // Lying on the block's top: a run of pipe with two bends, from one edge to another.
        tool.demo_command(
            cx,
            "add",
            shape("Pipe", at(-0.25, 0.29, 0.0), size(0.9, 0.09, 0.7), bar("Pipe Run", vec![("outline", path(&[[-1.0, 1.0], [-1.0, -0.2], [0.3, -0.2], [0.3, -1.0], [1.0, -1.0]])), ("round", len(0.1))])),
        );
        // A hollow elbow coming up out of the top: stood on its edge, its open end facing out.
        tool.demo_command(
            cx,
            "add",
            shape(
                "Pipe",
                at(0.5, 0.42, 0.25),
                size(0.44, 0.13, 0.44),
                bar("Open Elbow", vec![("outline_preset", "Elbow".into()), ("round", len(0.12)), ("hollow", 0.3.into()), ("rotation", v(90.0, 0.0, 0.0))]),
            ),
        );
        // A handle on the front: a U stood out from the face.
        tool.demo_command(
            cx,
            "add",
            shape("Pipe", at(-0.35, 0.0, 0.58), size(0.5, 0.05, 0.22), bar("Handle", vec![("outline_preset", "U Bend".into()), ("round", len(0.06)), ("rotation", v(0.0, 0.0, 0.0))])),
        );
        // A cable snaking along the front edge of the top, and a horn on the end that comes to a point.
        tool.demo_command(
            cx,
            "add",
            shape("Pipe", at(0.3, 0.27, -0.36), size(0.9, 0.035, 0.2), bar("Cable", vec![("outline_preset", "Zigzag".into()), ("round", len(0.2))])),
        );
        tool.demo_command(
            cx,
            "add",
            shape(
                "Pipe",
                at(-0.95, 0.05, 0.0),
                size(0.5, 0.14, 0.5),
                bar("Horn", vec![("outline", path(&[[1.0, 0.0], [0.2, 0.0], [-0.6, 0.5], [-1.0, 1.0]])), ("round", len(0.25)), ("taper", 1.0.into()), ("rotation", v(-90.0, 0.0, 0.0))]),
            ),
        );
        // The pipe run picked: its path is on the board in the panel.
        selected_last = Some(2);
    } else if words.contains(&"stamps") {
        let len = |x: f32| Saved::from(x * s);
        tool.demo_command(cx, "settings", Saved::fields([("fixed_edges", true.into()), ("detail", 400.0.into())]));
        tool.demo_command(cx, "add", shape("Box", at(0.0, 0.0, 0.0), size(1.6, 0.12, 1.0), vec![("round", len(0.02)), ("blend", len(0.0)), ("shape_name", "Plate".into())]));
        // A name raised from the plate, and a line sunk into it: each as long as its one size, and
        // as tall for that as its words are.
        tool.demo_command(
            cx,
            "add",
            shape("Stamp", at(0.0, 0.06, -0.17), len(1.25), vec![("text", "GOLEM".into()), ("mode", "Raise".into()), ("depth", len(0.03)), ("blend", len(0.006)), ("join", "Fillet".into())]),
        );
        let mut line = vec![("text", Saved::from("HAND MADE")), ("mode", "Inset".into()), ("depth", len(0.015)), ("blend", len(0.0))];
        if crate::stamps::fonts().contains(&"Serif") {
            line.push(("font", "Serif".into()));
        }
        tool.demo_command(cx, "add", shape("Stamp", at(-0.27, 0.06, 0.28), len(0.85), line));
        // A cog from a picture file, standing on the plate: drawn here, dark on white, and read back
        // as any picture is.
        let file = std::env::temp_dir().join("sculpt-demo-cog.png");
        let cog = image::GrayImage::from_fn(260, 260, |x, y| {
            // Soft-edged, as a drawing program saves a picture: each dot as dark as it is cog.
            let inked = (0..16).filter(|sample| {
                let (x, y) = (x as f32 + (sample % 4) as f32 * 0.25 - 129.375, y as f32 + (sample / 4) as f32 * 0.25 - 129.375);
                let tooth = (y.atan2(x) * 9.0 / std::f32::consts::TAU).rem_euclid(1.0) < 0.5;
                let r = x.hypot(y);
                r > 36.0 && r < if tooth { 112.0 } else { 90.0 }
            });
            image::Luma([235 - (inked.count() * 215 / 16) as u8])
        });
        if cog.save(&file).is_ok() {
            if let Some(path) = file.to_str() {
                tool.demo_command(
                    cx,
                    "add",
                    shape("Stamp", at(0.52, 0.075, 0.25), len(0.36), vec![("picture", path.into()), ("round", len(0.008)), ("blend", len(0.01)), ("join", "Fillet".into()), ("shape_name", "Cog".into())]),
                );
            }
            let _ = std::fs::remove_file(&file);
        }
        // The name picked: its words and fonts are in the panel.
        selected_last = Some(2);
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
