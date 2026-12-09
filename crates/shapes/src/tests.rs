//! The whole tool on the toolkit's bench: placing, picking, the gizmo, the settings, both histories,
//! building into objects, coming back to them, sculpting since, files, every command and the demo.

use glam::{Quat, Vec2, Vec3};
use sculpt_geom::TriMesh;
use sculpt_solid::{Join, Kind, Mode};
use sculpt_toolkit::testing::{Bench, cube};
use sculpt_toolkit::{Arrival, Button, Command, Key, MeshData, ObjectId, Placement, Saved, Scene, Tool};

use crate::tool::ShapesTool;

const CENTRE: Vec2 = Vec2::new(400.0, 300.0);

fn bench() -> (Bench, ShapesTool) {
    let mut bench = Bench::new();
    let mut tool = ShapesTool::new();
    bench.enter(&mut tool);
    bench.frame(&mut tool);
    (bench, tool)
}

/// Places a shape of `kind` with a click (or a drag to `to`) at `at`, as a tile and the pointer do.
fn place(bench: &mut Bench, tool: &mut ShapesTool, kind: Kind, at: Vec2, to: Option<Vec2>) {
    tool.armed = Some(kind);
    bench.hover(at);
    bench.frame(tool);
    match to {
        Some(to) => bench.drag(tool, at, to),
        None => bench.click(tool, at, Button::Left),
    }
    bench.frame(tool);
}

/// Frames until every build has landed.
fn settle(bench: &mut Bench, tool: &mut ShapesTool) {
    for _ in 0..2000 {
        bench.frame(tool);
        if !tool.is_building() {
            bench.frame(tool);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the build never landed");
}

fn ok(result: Option<Result<String, String>>) -> String {
    match result {
        Some(Ok(text)) => text,
        other => panic!("the command failed: {other:?}"),
    }
}

fn args<const N: usize>(fields: [(&str, Saved); N]) -> Saved {
    Saved::fields(fields)
}

/// A ball at the origin built into an object, the tool put away. The object.
fn made_ball(bench: &mut Bench, tool: &mut ShapesTool) -> ObjectId {
    ok(bench.command(tool, "add", &args([("kind", "Ball".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("size", 1.0f32.into())])));
    ok(bench.command(tool, "settings", &args([("detail", 100.0f32.into())])));
    bench.leave(tool);
    settle(bench, tool);
    bench.doc.active_info().expect("the object was made").id
}

fn mesh_of(bench: &mut Bench, object: ObjectId) -> TriMesh {
    bench.call(|cx| {
        let view = cx.scene().mesh(object).expect("a mesh");
        TriMesh::new(view.positions.to_vec(), view.indices.to_vec())
    })
}

/// Sculpts the object, as a brush would: its mesh changes, as one scene step.
fn sculpt(bench: &mut Bench, object: ObjectId) {
    let mut mesh = mesh_of(bench, object);
    mesh.positions.iter_mut().for_each(|p| *p *= 1.05);
    bench.call(|cx| cx.commit("Brush", vec![Command::Replace { object, mesh: MeshData::from(mesh) }]));
}

#[test]
fn a_tile_and_a_click_place_a_shape_at_a_default_size() {
    let (mut bench, mut tool) = bench();
    place(&mut bench, &mut tool, Kind::Ball, CENTRE, None);
    let piece = tool.shapes().build.pieces[0];
    assert_eq!(tool.shapes().names[0], "Ball 1");
    assert!((tool.space.to_world(piece.position)).length() < 1e-3, "in an empty scene it goes on the plane through the middle");
    assert!((piece.half.x - 0.4).abs() < 1e-3, "sized from the scene: {:?}", piece.half);
    assert_eq!(tool.selected(), Some(0));
    assert!(tool.armed.is_none(), "the tile lets go once the shape is placed");
    assert!(tool.can_undo(false));
    assert_eq!(bench.doc.undo_steps(), 0, "nothing reaches the scene while the tool is up");
}

#[test]
fn a_drag_sizes_the_shape_and_the_next_one_lands_on_the_surface() {
    let (mut bench, mut tool) = bench();
    let edge = bench.px(Vec3::new(1.0, 0.0, 0.0));
    place(&mut bench, &mut tool, Kind::Ball, CENTRE, Some(edge));
    let half = tool.shapes().build.pieces[0].half;
    assert!((half.x - 1.0).abs() < 0.05, "dragged one unit out: {half:?}");
    place(&mut bench, &mut tool, Kind::Box, CENTRE, None);
    let world = tool.space.to_world(tool.shapes().build.pieces[1].position);
    assert!((world.z - 1.0).abs() < 0.05, "on the ball's front: {world:?}");
    assert!(tool.shapes().build.pieces[1].half.max_element() < 0.5, "a third or so of the build");
    assert_eq!(tool.shapes().build.pieces[1].mode, Mode::Add);
}

#[test]
fn a_shape_is_picked_by_clicking_it_and_let_go_by_clicking_nothing() {
    let (mut bench, mut tool) = bench();
    place(&mut bench, &mut tool, Kind::Ball, CENTRE, None);
    let corner = Vec2::new(30.0, 30.0);
    bench.click(&mut tool, corner, Button::Left);
    assert_eq!(tool.selected(), None);
    bench.click(&mut tool, CENTRE, Button::Left);
    assert_eq!(tool.selected(), Some(0));
    // A cutter cannot be seen in the build, but its ghost can be clicked.
    ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("position", Saved::numbers(&[1.5, 0.0, 0.0])), ("size", 0.6f32.into()), ("mode", "Cut".into())])));
    bench.click(&mut tool, corner, Button::Left);
    bench.click(&mut tool, bench.px(Vec3::new(1.5, 0.0, 0.0)), Button::Left);
    assert_eq!(tool.selected(), Some(1));
}

#[test]
fn dragging_a_shape_moves_it_as_one_step() {
    let (mut bench, mut tool) = bench();
    place(&mut bench, &mut tool, Kind::Ball, CENTRE, None);
    let before = tool.session.snapshot();
    bench.drag(&mut tool, CENTRE, bench.px(Vec3::new(0.5, 0.0, 0.0)));
    let x = tool.space.to_world(tool.shapes().build.pieces[0].position).x;
    assert!(x > 0.3, "moved right: {x}");
    assert!(bench.undo(&mut tool));
    assert_eq!(tool.session.snapshot().shapes, before.shapes);
}

#[test]
fn the_gizmo_moves_turns_and_sizes_the_selected_shape_as_one_step() {
    let (mut bench, mut tool) = bench();
    place(&mut bench, &mut tool, Kind::Box, CENTRE, None);
    let target = tool.gizmo().expect("the picked shape has the gizmo");
    assert!((target.placement.scale - Vec3::splat(0.8)).length() < 1e-3, "the gizmo shows whole sizes");
    let to = Placement { position: Vec3::new(1.0, 0.5, 0.0), rotation: Quat::from_rotation_y(0.5), scale: Vec3::new(2.0, 1.0, 0.5) };
    assert!(bench.gizmo(&mut tool, to));
    let piece = tool.shapes().build.pieces[0];
    assert!(piece.position.distance(Vec3::new(1.0, 0.5, 0.0)) < 1e-4);
    assert!((piece.half - Vec3::new(1.0, 0.5, 0.25)).length() < 1e-4, "{:?}", piece.half);
    assert!(piece.rotation.angle_between(Quat::from_rotation_y(0.5)) < 1e-4);
    assert!(bench.undo(&mut tool), "one step for the drag");
    assert!(tool.shapes().build.pieces[0].position.length() < 1e-4);
    assert!(bench.undo(&mut tool), "then the placing");
    assert!(tool.shapes().is_empty());
}

#[test]
fn delete_and_c_take_away_and_copy_the_picked_shape() {
    let (mut bench, mut tool) = bench();
    place(&mut bench, &mut tool, Kind::Cone, CENTRE, None);
    assert!(bench.key(&mut tool, Key::C));
    assert_eq!(tool.shapes().len(), 2);
    assert_eq!(tool.shapes().names[1], "Cone 2");
    assert_eq!(tool.selected(), Some(1));
    assert!(tool.shapes().build.pieces[1].position.x > 0.1, "a little to one side");
    assert!(bench.key(&mut tool, Key::Delete));
    assert_eq!(tool.shapes().len(), 1);
    assert!(!bench.key(&mut tool, Key::Delete), "nothing is picked now");
    assert!(bench.undo(&mut tool) && tool.shapes().len() == 2);
}

#[test]
fn escape_lets_go_of_a_tile_and_enter_is_done() {
    let (mut bench, mut tool) = bench();
    tool.armed = Some(Kind::Ring);
    assert!(bench.key(&mut tool, Key::Escape));
    assert!(tool.armed.is_none());
    assert!(!bench.key(&mut tool, Key::Escape), "then Escape puts the tool away as usual");
    assert!(bench.key(&mut tool, Key::Enter) && bench.finished);
}

#[test]
fn slider_ticks_are_one_step_and_buttons_one_each() {
    let (mut bench, mut tool) = bench();
    place(&mut bench, &mut tool, Kind::Box, CENTRE, None);
    for (i, t) in [10.0, 10.1, 10.2].into_iter().enumerate() {
        let before = tool.session.snapshot();
        tool.session.shapes.build.pieces[0].blend = 0.5 + i as f32 * 0.1;
        tool.session.changed(before, t, false);
    }
    ok(bench.command(&mut tool, "set", &args([("mode", "Cut".into())])));
    ok(bench.command(&mut tool, "set", &args([("join", "Chamfer".into()), ("round", 0.4f32.into()), ("hollow", 0.3f32.into())])));
    let piece = tool.shapes().build.pieces[0];
    assert_eq!((piece.mode, piece.join), (Mode::Cut, Join::Chamfer));
    assert!((piece.round - 0.4).abs() < 1e-6 && (piece.hollow - 0.3).abs() < 1e-6);
    assert!(bench.undo(&mut tool) && bench.undo(&mut tool));
    assert_eq!(tool.shapes().build.pieces[0].mode, Mode::Add);
    assert!((tool.shapes().build.pieces[0].blend - 0.7).abs() < 1e-6);
    assert!(bench.undo(&mut tool));
    assert!((tool.shapes().build.pieces[0].blend - sculpt_solid::Piece::new(Kind::Box).blend).abs() < 1e-6, "the slider drag went back in one step");
    assert!(bench.redo(&mut tool));
}

#[test]
fn leaving_builds_the_shapes_into_one_new_object_in_one_scene_step() {
    let (mut bench, mut tool) = bench();
    let object = made_ball(&mut bench, &mut tool);
    assert_eq!(bench.doc.undo_steps(), 1);
    let info = bench.doc.active_info().unwrap();
    assert_eq!(info.name, "Shapes");
    assert!(info.triangles > 500);
    assert!(tool.remembered(object).is_some());
    let bounds = bench.call(|cx| cx.scene().bounds(object));
    assert!((bounds.size().x - 1.0).abs() < 0.05, "a ball one unit across: {:?}", bounds.size());
    // Putting the tool away again with nothing changed makes nothing more.
    bench.enter(&mut tool);
    assert_eq!(tool.editing(), Some(object));
    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    assert_eq!(bench.doc.undo_steps(), 1);
}

#[test]
fn an_empty_build_makes_nothing() {
    let (mut bench, mut tool) = bench();
    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    assert!(bench.doc.objects().is_empty());
    assert!(tool.scaffold_at_risk(sculpt_toolkit::Loss::Closing).is_none());
}

#[test]
fn coming_back_edits_the_same_object_and_replaces_its_mesh() {
    let (mut bench, mut tool) = bench();
    let object = made_ball(&mut bench, &mut tool);
    bench.enter(&mut tool);
    bench.frame(&mut tool);
    assert_eq!(tool.editing(), Some(object));
    assert_eq!(tool.shapes().len(), 1);
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("position", Saved::numbers(&[1.0, 0.0, 0.0])), ("size", 1.0f32.into())])));
    let draw = bench.frame(&mut tool);
    assert!(draw.hidden().contains(&object), "the preview stands in for the stale object");
    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    assert_eq!(bench.doc.objects().len(), 1, "the same object, not a new one");
    assert_eq!(bench.doc.undo_steps(), 2);
    let bounds = bench.call(|cx| cx.scene().bounds(object));
    assert!(bounds.max.x > 1.4, "the box is in it: {:?}", bounds.max);
}

#[test]
fn another_object_gets_a_new_build_and_new_object_starts_one() {
    let (mut bench, mut tool) = bench();
    let made = made_ball(&mut bench, &mut tool);
    let other = bench.add("Clay", cube(0.5));
    bench.enter(&mut tool);
    assert_eq!(tool.editing(), None, "a plain object: a new build");
    assert!(tool.shapes().is_empty());
    bench.leave(&mut tool);
    bench.select(&[made]);
    bench.enter(&mut tool);
    assert_eq!(tool.editing(), Some(made));
    bench.call(|cx| tool.start_new(cx));
    assert_eq!(tool.editing(), None);
    assert!(tool.shapes().is_empty());
    let _ = other;
}

#[test]
fn the_scenes_undo_gives_back_the_older_mesh_and_with_it_the_older_shapes() {
    let (mut bench, mut tool) = bench();
    let object = made_ball(&mut bench, &mut tool);
    let first = tool.remembered(object).unwrap().clone();
    bench.enter(&mut tool);
    ok(bench.command(&mut tool, "set", &args([("shape", 1.into()), ("size", 1.6f32.into())])));
    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    assert_ne!(tool.remembered(object), Some(&first));
    assert!(bench.undo_scene());
    bench.frame(&mut tool);
    assert_eq!(tool.remembered(object), Some(&first), "the older mesh brings back its shapes");
    bench.enter(&mut tool);
    assert!(!tool.is_sculpted());
    assert_eq!(tool.shapes(), &first);
    bench.leave(&mut tool);
    assert!(bench.redo_scene());
    bench.frame(&mut tool);
    assert!((tool.remembered(object).unwrap().build.pieces[0].half.x - 0.8).abs() < 1e-4, "and redo the newer ones");
}

#[test]
fn a_sculpted_object_is_not_rebuilt_until_a_shape_changes() {
    let (mut bench, mut tool) = bench();
    let object = made_ball(&mut bench, &mut tool);
    sculpt(&mut bench, object);
    bench.frame(&mut tool);
    let sculpted = mesh_of(&mut bench, object);
    bench.enter(&mut tool);
    assert!(tool.is_sculpted(), "the warning card shows");
    let draw = bench.frame(&mut tool);
    assert!(!draw.hidden().contains(&object), "the sculpted object is shown, not the preview");
    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    assert_eq!(bench.doc.undo_steps(), 2, "putting the tool away did not overwrite the sculpting");
    assert_eq!(mesh_of(&mut bench, object).positions, sculpted.positions);
    bench.enter(&mut tool);
    assert!(tool.is_sculpted());
    ok(bench.command(&mut tool, "set", &args([("shape", 1.into()), ("blend", 0.5f32.into())])));
    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    assert_eq!(bench.doc.undo_steps(), 3, "a changed shape rebuilds it");
    bench.enter(&mut tool);
    assert!(!tool.is_sculpted());
}

#[test]
fn forget_shapes_makes_it_plain_clay() {
    let (mut bench, mut tool) = bench();
    let object = made_ball(&mut bench, &mut tool);
    bench.enter(&mut tool);
    bench.call(|cx| tool.forget_shapes(cx));
    assert!(tool.remembered(object).is_none());
    assert_eq!(tool.editing(), None);
    assert!(tool.save_object(object).is_none());
}

#[test]
fn a_file_keeps_the_shapes_and_a_damaged_one_is_read_leniently() {
    let (mut bench, mut tool) = bench();
    let object = made_ball(&mut bench, &mut tool);
    bench.enter(&mut tool);
    ok(bench.command(&mut tool, "add", &args([("kind", "Ring".into()), ("position", Saved::numbers(&[0.0, 1.0, 0.0])), ("shape_name", "Halo".into())])));
    ok(bench.command(&mut tool, "settings", &args([("mirror_x", true.into())])));
    // Saved while a change is not built yet: the file says so, and opening it builds it.
    let saved = bench.save_tool(&tool);
    let shapes = tool.shapes().clone();
    let mesh = mesh_of(&mut bench, object);
    let ids = bench.open(vec![("Shapes", mesh)]);
    let mut fresh = ShapesTool::new();
    bench.load_tool(&mut fresh, &ids, saved, Arrival::Replaced);
    bench.frame(&mut fresh);
    assert!(fresh.is_building(), "pending edits are built quietly");
    settle(&mut bench, &mut fresh);
    let loaded = fresh.remembered(ids[0]).expect("the shapes came with the file");
    crate::saved::tests::assert_same(loaded, &shapes);
    bench.enter(&mut fresh);
    assert_eq!(fresh.editing(), Some(ids[0]));
    assert!(!fresh.is_sculpted());

    // Damaged: junk is skipped, a half-good set of shapes is kept as far as it goes.
    let junk = vec![Some(Saved::Text("nonsense".into()))];
    let mut other = ShapesTool::new();
    bench.load_tool(&mut other, &ids, junk, Arrival::Added);
    assert!(other.remembered(ids[0]).is_none());
    let half = Saved::fields([("version", 1.into()), ("pieces", Saved::List(vec![Saved::fields([("kind", "Teapot".into())]), Saved::fields([("kind", "Box".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0]))])]))]);
    bench.load_tool(&mut other, &ids, vec![Some(half)], Arrival::Added);
    assert_eq!(other.remembered(ids[0]).map(|s| s.len()), Some(1));
    let _ = tool;
}

#[test]
fn a_new_build_still_being_made_is_scaffold_at_risk() {
    let (mut bench, mut tool) = bench();
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into())])));
    let risk = tool.scaffold_at_risk(sculpt_toolkit::Loss::Closing).expect("an unbuilt object");
    assert!(risk.contains("1 shape"));
    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    assert!(tool.scaffold_at_risk(sculpt_toolkit::Loss::Closing).is_none());
}

#[test]
fn every_command_does_what_it_says() {
    let (mut bench, mut tool) = bench();
    let names: Vec<&str> = tool.commands().iter().map(|c| c.name).collect();
    assert_eq!(names, ["list", "add", "set", "remove", "copy", "select", "settings", "new", "edit", "done", "undo"]);

    assert!(bench.command(&mut tool, "add", &Saved::fields([])).unwrap().is_err(), "kind is needed");
    let text = ok(bench.command(&mut tool, "add", &args([("kind", "box".into())])));
    assert!(text.contains("shape 1"), "{text}");
    let text = ok(bench.command(
        &mut tool,
        "add",
        &args([
            ("kind", "Cylinder".into()),
            ("position", Saved::numbers(&[0.0, 0.5, 0.0])),
            ("size", Saved::numbers(&[0.4, 2.0, 0.4])),
            ("rotation", Saved::numbers(&[90.0, 0.0, 0.0])),
            ("mode", "cut".into()),
            ("blend", 0.0f32.into()),
            ("shape_name", "Bore".into()),
        ]),
    ));
    assert!(text.contains("Bore") && text.contains("shape 2"), "{text}");
    let bore = tool.shapes().build.pieces[1];
    assert_eq!(bore.mode, Mode::Cut);
    assert!((bore.half - Vec3::new(0.2, 1.0, 0.2)).length() < 1e-4);

    let list = ok(bench.command(&mut tool, "list", &Saved::Null));
    assert!(list.contains("\"Bore\"") && list.contains("\"selected\": 2"), "{list}");

    ok(bench.command(&mut tool, "set", &args([("shape", "box 1".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("order", 2.into()), ("shown", false.into())])));
    assert_eq!(tool.shapes().names, ["Bore", "Box 1"]);
    assert!(!tool.shapes().build.pieces[1].shown);
    assert!(bench.command(&mut tool, "set", &args([("shape", 9.into())])).unwrap().is_err());
    assert!(bench.command(&mut tool, "set", &args([("mode", "Glue".into())])).unwrap().is_err());

    let text = ok(bench.command(&mut tool, "copy", &args([("shape", 1.into()), ("offset", Saved::numbers(&[1.0, 0.0, 0.0]))])));
    assert!(text.contains("shape 3"), "{text}");
    assert!((tool.shapes().build.pieces[2].position - tool.shapes().build.pieces[0].position - Vec3::X).length() < 1e-4);

    ok(bench.command(&mut tool, "select", &args([("shape", "none".into())])));
    assert_eq!(tool.selected(), None);
    ok(bench.command(&mut tool, "select", &args([("shape", 3.into())])));
    assert_eq!(tool.selected(), Some(2));
    ok(bench.command(&mut tool, "remove", &Saved::Null));
    assert_eq!(tool.shapes().len(), 2);

    let settings = ok(bench.command(&mut tool, "settings", &args([("mirror_z", true.into()), ("detail", 5000.0f32.into())])));
    assert!(settings.contains("\"mirror_z\": true") && settings.contains("\"detail\": 800"), "{settings}");

    ok(bench.command(&mut tool, "undo", &Saved::Null));
    assert!(!tool.shapes().build.mirror[2]);
    ok(bench.command(&mut tool, "undo", &args([("redo", true.into())])));
    assert!(tool.shapes().build.mirror[2]);

    ok(bench.command(&mut tool, "set", &args([("shape", 2.into()), ("shown", true.into())])));
    ok(bench.command(&mut tool, "settings", &args([("detail", 100.0f32.into())])));
    let done = ok(bench.command(&mut tool, "done", &Saved::Null));
    assert!(done.contains("triangles"), "{done}");
    assert!(bench.finished);
    assert_eq!(bench.doc.undo_steps(), 1);
    let made = bench.doc.active_info().unwrap().name.to_owned();

    bench.enter(&mut tool);
    ok(bench.command(&mut tool, "new", &Saved::Null));
    assert!(tool.shapes().is_empty() && tool.editing().is_none());
    assert!(bench.command(&mut tool, "edit", &args([("object", "Nothing".into())])).unwrap().is_err());
    let text = ok(bench.command(&mut tool, "edit", &args([("object", made.as_str().into())])));
    assert!(text.contains("2 shapes"), "{text}");
    assert!(bench.command(&mut tool, "undo", &Saved::Null).unwrap().is_err(), "a fresh session has no step");
    assert!(bench.command(&mut tool, "fly", &Saved::Null).is_none());
}

#[test]
fn a_shape_placed_by_an_agent_with_no_position_goes_beside_the_scene() {
    let (mut bench, mut tool) = bench();
    bench.add("Clay", cube(0.5));
    bench.enter(&mut tool);
    ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into())])));
    let world = tool.space.to_world(tool.shapes().build.pieces[0].position);
    assert!(world.x > 0.6, "beside the cube, not in it: {world:?}");
    assert!(tool.shapes().offset.distance(world) < 1e-4, "the first shape is the object's middle, where it mirrors");
}

#[test]
fn the_panel_draws_every_card() {
    let (mut bench, mut tool) = bench();
    let object = made_ball(&mut bench, &mut tool);
    sculpt(&mut bench, object);
    bench.enter(&mut tool);
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("hollow", 0.2f32.into()), ("mode", "Cut".into())])));
    tool.session.sculpted = true;
    tool.session.base = None;
    let ctx = egui::Context::default();
    sculpt_toolkit::theme::install(&ctx);
    for _ in 0..2 {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            bench.call(|cx| tool.panel(ui, cx));
        });
        assert!(!output.shapes.is_empty());
        output.textures_delta.clear();
    }
}

#[test]
fn the_demos_build_and_finish() {
    for what in ["mug", "robot", "cut"] {
        let (mut bench, mut tool) = bench();
        bench.call(|cx| tool.demo(cx, &format!("{what}+made")));
        assert!(bench.framed.is_some());
        assert_eq!(bench.doc.objects().len(), 1, "{what}: {:?}", bench.status);
        assert!(bench.doc.active_info().unwrap().triangles > 1000);
    }
}
