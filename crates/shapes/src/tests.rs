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
    assert_eq!(names, ["list", "add", "set", "remove", "copy", "select", "group", "set_group", "ungroup", "save_part", "add_part", "add_sculpt", "set_down", "settings", "new", "edit", "done", "undo"]);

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
    ok(bench.command(&mut tool, "settings", &args([("radial_count", 4.0f32.into()), ("fixed_edges", true.into())])));
    ok(bench.command(&mut tool, "add", &args([("kind", "Prism".into()), ("mode", "Groove".into()), ("repeat", 3.0f32.into()), ("repeat_kind", "Circle".into())])));
    ok(bench.command(&mut tool, "add", &args([("kind", "Tube".into()), ("mode", "Raise".into()), ("repeat", 2.0f32.into())])));
    ok(bench.command(&mut tool, "add", &args([("kind", "Turned".into())])));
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
    for what in ["mug", "robot", "cut", "hull", "casing", "groups"] {
        let (mut bench, mut tool) = bench();
        bench.call(|cx| tool.demo(cx, &format!("{what}+made")));
        assert!(bench.framed.is_some());
        assert_eq!(bench.doc.objects().len(), 1, "{what}: {:?}", bench.status);
        assert!(bench.doc.active_info().unwrap().triangles > 1000);
    }
}

#[test]
fn hard_surface_settings_go_through_the_commands_and_set_down_rests_a_shape_on_another() {
    let (mut bench, mut tool) = bench();
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("size", Saved::numbers(&[2.0, 0.2, 2.0]))])));
    ok(bench.command(
        &mut tool,
        "add",
        &args([
            ("kind", "Prism".into()),
            ("position", Saved::numbers(&[0.3, 1.0, 0.2])),
            ("size", Saved::numbers(&[0.3, 0.2, 0.3])),
            ("sides", 6.0f32.into()),
            ("repeat", 4.0f32.into()),
            ("repeat_kind", "Line".into()),
            ("repeat_axis", "X".into()),
            ("repeat_gap", 0.4f32.into()),
        ]),
    ));
    let text = ok(bench.command(&mut tool, "set_down", &args([("shape", 2.0f32.into())])));
    assert!(text.contains("Set shape 2 down"), "{text}");
    let prism = tool.shapes().build.pieces[1];
    assert_eq!((prism.kind, prism.sides, prism.repeat.count, prism.repeat.axis), (Kind::Prism, 6, 4, 0));
    let bottom = tool.space.to_world(prism.position).y - 0.1;
    assert!((bottom - 0.1).abs() < 0.01, "the prism's bottom rests on the plate's top: {bottom}");
    assert!((tool.space.length_to_world(prism.repeat.spacing) - 0.4).abs() < 1e-3);

    ok(bench.command(
        &mut tool,
        "add",
        &args([("kind", "Slot".into()), ("mode", "Groove".into()), ("depth", 0.05f32.into()), ("width", 0.02f32.into()), ("position", Saved::numbers(&[0.0, 0.1, 0.0]))]),
    ));
    let groove = tool.shapes().build.pieces[2];
    assert_eq!(groove.mode, Mode::Groove);
    assert!((tool.space.length_to_world(groove.depth) - 0.05).abs() < 1e-3);
    assert!(bench.command(&mut tool, "add", &args([("kind", "Slot".into()), ("mode", "Bevel".into())])).unwrap().is_err());

    // Fixed edges turn blend into a length and keep the look; radial copies are a build setting.
    let blend_before = tool.shapes().build.pieces[1].blend_length();
    ok(bench.command(&mut tool, "settings", &args([("fixed_edges", true.into()), ("radial_count", 6.0f32.into()), ("radial_axis", "Y".into())])));
    let shapes = tool.shapes();
    assert!(shapes.fixed_edges && shapes.build.pieces.iter().all(|p| p.fixed));
    assert!((shapes.build.pieces[1].blend_length() - blend_before).abs() < 1e-4);
    assert_eq!((shapes.build.radial.count, shapes.build.radial.axis), (6, 1));
    ok(bench.command(&mut tool, "undo", &Saved::Null));
    assert!(!tool.shapes().fixed_edges, "one undo step");

    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    assert_eq!(bench.doc.objects().len(), 1);
}

#[test]
fn s_sets_the_picked_shape_down() {
    let (mut bench, mut tool) = bench();
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("size", Saved::numbers(&[2.0, 0.2, 2.0]))])));
    ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("position", Saved::numbers(&[0.0, 0.8, 0.0])), ("size", 0.4f32.into())])));
    bench.key(&mut tool, Key::S);
    let y = tool.space.to_world(tool.shapes().build.pieces[1].position).y;
    assert!((y - 0.3).abs() < 0.01, "the ball rests on the plate: {y}");
}

#[test]
fn drawn_shapes_take_a_preset_or_corners_and_refuse_nonsense() {
    let (mut bench, mut tool) = bench();
    ok(bench.command(&mut tool, "add", &args([("kind", "Turned".into()), ("outline_preset", "bolt".into())])));
    let bolt = tool.shapes().build.pieces[0];
    assert_eq!(bolt.outline, sculpt_solid::Outline::from_corners(sculpt_solid::model::outline_presets(true)[1].1));
    let corners = Saved::List(vec![Saved::numbers(&[-1.0, -1.0]), Saved::numbers(&[1.0, -1.0]), Saved::numbers(&[0.0, 1.0])]);
    let text = ok(bench.command(&mut tool, "add", &args([("kind", "Outline".into()), ("outline", corners)])));
    assert!(text.contains("outline"), "{text}");
    assert_eq!(tool.shapes().build.pieces[1].outline.points().len(), 3);
    // A turned profile is kept right of its axis.
    let crossing = Saved::numbers(&[-0.5, -1.0, 0.5, -1.0, 0.5, 1.0]);
    ok(bench.command(&mut tool, "set", &args([("shape", 1.0f32.into()), ("outline", crossing)])));
    assert!(tool.shapes().build.pieces[0].outline.points().iter().all(|p| p.x >= 0.0));
    assert!(bench.command(&mut tool, "add", &args([("kind", "Outline".into()), ("outline", Saved::numbers(&[0.0, 0.0, 1.0]))])).unwrap().is_err());
    assert!(bench.command(&mut tool, "add", &args([("kind", "Outline".into()), ("outline_preset", "Teapot".into())])).unwrap().is_err());
    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    assert_eq!(bench.doc.objects().len(), 1);
}

#[test]
fn a_build_saved_as_a_part_goes_into_another_build_at_its_size() {
    let library = std::env::temp_dir().join(format!("sculpt-library-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&library);
    let (mut bench, mut tool) = bench();
    bench.env.library = Some(Box::leak(library.clone().into_boxed_path()));
    bench.enter(&mut tool);
    assert!(bench.command(&mut tool, "save_part", &args([("part_name", "Nut".into())])).unwrap().is_err(), "nothing to save yet");
    ok(bench.command(&mut tool, "add", &args([("kind", "Prism".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("size", Saved::numbers(&[0.2, 0.1, 0.2]))])));
    ok(bench.command(&mut tool, "add", &args([("kind", "Cylinder".into()), ("mode", "Cut".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("size", Saved::numbers(&[0.1, 0.2, 0.1]))])));
    let text = ok(bench.command(&mut tool, "save_part", &args([("part_name", "Hex Nut".into())])));
    assert!(text.contains("Hex Nut"), "{text}");
    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);

    ok(bench.command(&mut tool, "new", &Saved::Null));
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("position", Saved::numbers(&[5.0, 0.0, 0.0])), ("size", 1.0f32.into())])));
    let text = ok(bench.command(&mut tool, "add_part", &args([("part_name", "hex nut".into()), ("position", Saved::numbers(&[5.0, 0.5, 0.0]))])));
    assert!(text.contains("shapes 2 to 3"), "{text}");
    let shapes = tool.shapes();
    assert_eq!(shapes.names[1..], ["Prism 1".to_owned(), "Cylinder 1".to_owned()]);
    assert_eq!(shapes.build.pieces[2].mode, Mode::Cut);
    let nut = shapes.build.pieces[1];
    let world = tool.space.piece_to_world(&nut);
    assert!((world.position - Vec3::new(5.0, 0.55, 0.0)).length() < 1e-3, "its bottom on the box's top: {:?}", world.position);
    assert!((world.scale - Vec3::new(0.2, 0.1, 0.2)).length() < 1e-3, "the size it was saved at: {:?}", world.scale);
    ok(bench.command(&mut tool, "undo", &Saved::Null));
    assert_eq!(tool.shapes().len(), 1, "one step");
    assert!(bench.command(&mut tool, "add_part", &args([("part_name", "Teapot".into())])).unwrap().is_err());
    let _ = std::fs::remove_dir_all(&library);
}

#[test]
fn picked_shapes_move_turn_copy_and_go_together() {
    let (mut bench, mut tool) = bench();
    for x in [0.0f32, 2.0, 5.0] {
        ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("position", Saved::numbers(&[x, 0.0, 0.0])), ("size", 1.0f32.into())])));
    }
    let text = ok(bench.command(&mut tool, "select", &args([("shape", 1.0f32.into()), ("also", Saved::List(vec![2.0f32.into()]))])));
    assert!(text.contains("Picked with it: 2"), "{text}");
    bench.frame(&mut tool);
    // The gizmo sits on the first; turning it a quarter about Y carries the second round with it.
    let to = Placement { position: Vec3::new(0.0, 1.0, 0.0), rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), scale: Vec3::splat(1.0) };
    assert!(bench.gizmo(&mut tool, to));
    let world = |tool: &ShapesTool, i: usize| tool.space.piece_to_world(&tool.shapes().build.pieces[i]);
    assert!(world(&tool, 0).position.distance(Vec3::new(0.0, 1.0, 0.0)) < 1e-3);
    assert!(world(&tool, 1).position.distance(Vec3::new(0.0, 1.0, -2.0)) < 1e-3, "{:?}", world(&tool, 1).position);
    assert!(world(&tool, 1).rotation.angle_between(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)) < 1e-3);
    assert!(world(&tool, 2).position.distance(Vec3::new(5.0, 0.0, 0.0)) < 1e-3, "the third was not picked");
    // C copies both, and the copies are what is picked.
    assert!(bench.key(&mut tool, Key::C));
    assert_eq!(tool.shapes().len(), 5);
    assert_eq!(tool.session.group(), vec![3, 4]);
    // Delete takes both copies, as one step.
    assert!(bench.key(&mut tool, Key::Delete));
    assert_eq!(tool.shapes().len(), 3);
    assert!(bench.undo(&mut tool));
    assert_eq!(tool.shapes().len(), 5);
    assert_eq!(tool.session.group(), vec![3, 4], "undo gives the pick back too");
    // Picking one shape on its own lets go of the others.
    ok(bench.command(&mut tool, "select", &args([("shape", 3.0f32.into())])));
    assert_eq!(tool.session.group(), vec![2]);
}

#[test]
fn a_shift_click_adds_a_shape_to_the_pick_and_takes_it_out_again() {
    let mut session = crate::session::Session::new_build(1, &crate::shapes::Shapes::default());
    for _ in 0..3 {
        session.shapes.push(sculpt_solid::Piece::new(Kind::Box), None);
    }
    session.selected = Some(1);
    session.toggle(2);
    assert_eq!(session.group(), vec![1, 2]);
    session.toggle(1);
    assert_eq!(session.group(), vec![2], "the next picked becomes the selected one");
    session.toggle(0);
    assert_eq!(session.group(), vec![2, 0]);
    session.selected = Some(1);
    assert_eq!(session.group(), vec![1], "choosing another shape plainly drops the others");
}

#[test]
fn another_object_becomes_a_shape_where_it_stands_and_goes_to_a_file() {
    let (mut bench, mut tool) = bench();
    let ball = made_ball(&mut bench, &mut tool);
    let name = bench.doc.active_info().unwrap().name.to_owned();
    bench.enter(&mut tool);
    ok(bench.command(&mut tool, "new", &Saved::Null));
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("position", Saved::numbers(&[3.0, 0.0, 0.0])), ("size", 1.0f32.into())])));
    assert!(bench.command(&mut tool, "add_sculpt", &args([("object", "Nothing".into())])).unwrap().is_err());
    let text = ok(bench.command(&mut tool, "add_sculpt", &args([("object", name.as_str().into())])));
    assert!(text.contains("shape 2"), "{text}");
    let shapes = tool.shapes().clone();
    let piece = shapes.build.pieces[1];
    assert_eq!(piece.kind, Kind::Sculpt);
    let world = tool.space.piece_to_world(&piece);
    assert!(world.position.length() < 0.02, "where the ball stands: {:?}", world.position);
    assert!((world.scale.max_element() - 1.0).abs() < 0.05, "its size: {:?}", world.scale);
    // The ball's own shape: solid in its middle, empty just past its surface.
    let field = sculpt_solid::Field::new(&shapes.build);
    let middle = tool.space.to_build(Vec3::ZERO);
    assert!(field.distance(middle) < 0.0);
    assert!(field.distance(tool.space.to_build(Vec3::new(0.0, 0.6, 0.0))) > 0.0);
    // A file keeps the sculpt with it.
    let kept = crate::saved::Kept { shapes: shapes.clone(), signature: None, pending: false };
    let back = crate::saved::from_saved(&crate::saved::to_saved(&kept)).unwrap();
    assert_eq!(back.shapes.build.pieces[1].sculpt, piece.sculpt);
    assert_eq!(back.shapes.build.sculpts.len(), 1);
    // The object is left as it was, and one undo takes the shape away.
    assert!(bench.doc.objects().contains(&ball));
    ok(bench.command(&mut tool, "undo", &Saved::Null));
    assert_eq!(tool.shapes().len(), 1);
}

#[test]
fn base64_goes_there_and_back() {
    for n in 0..10usize {
        let bytes: Vec<u8> = (0..n as u8).map(|b| b.wrapping_mul(37)).collect();
        assert_eq!(crate::saved::unbase64(&crate::saved::base64(&bytes)), Some(bytes));
    }
    assert_eq!(crate::saved::base64(b"Man"), "TWFu");
    assert!(crate::saved::unbase64("TW=u").is_none());
}

#[test]
fn shell_makes_the_whole_object_hollow_and_zero_makes_it_solid() {
    let (mut bench, mut tool) = bench();
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("size", 1.0f32.into())])));
    assert!(bench.command(&mut tool, "settings", &args([("shell", (-1.0f32).into())])).unwrap().is_err());
    let text = ok(bench.command(&mut tool, "settings", &args([("shell", 0.1f32.into())])));
    assert!(text.contains("shell"), "{text}");
    let field = sculpt_solid::Field::new(&tool.shapes().build);
    assert!(field.distance(tool.space.to_build(Vec3::ZERO)) > 0.0, "hollow");
    ok(bench.command(&mut tool, "settings", &args([("shell", 0.0f32.into())])));
    let field = sculpt_solid::Field::new(&tool.shapes().build);
    assert!(field.distance(tool.space.to_build(Vec3::ZERO)) < 0.0, "solid again");
}

/// A plate, and on it a bolt with a bore that goes down through both: shapes 1 to 3, all crisp.
fn plate_bolt_and_bore(bench: &mut Bench, tool: &mut ShapesTool) {
    let shape = |kind: &str, name: &str, mode: &str, at: [f32; 3], size: [f32; 3]| {
        args([("kind", kind.into()), ("shape_name", name.into()), ("mode", mode.into()), ("position", Saved::numbers(&at)), ("size", Saved::numbers(&size)), ("blend", 0.0f32.into())])
    };
    ok(bench.command(tool, "add", &shape("Box", "Plate", "Add", [0.0, 0.0, 0.0], [4.0, 0.4, 4.0])));
    ok(bench.command(tool, "add", &shape("Cylinder", "Bolt", "Add", [0.0, 0.4, 0.0], [1.0, 0.4, 1.0])));
    ok(bench.command(tool, "add", &shape("Cylinder", "Bore", "Cut", [0.0, 0.2, 0.0], [0.4, 2.0, 0.4])));
}

/// Whether the build is solid at a point of the world.
fn solid_at(tool: &ShapesTool, world: Vec3) -> bool {
    sculpt_solid::Field::new(&tool.shapes().build).distance(tool.space.to_build(world)) < 0.0
}

fn shapes_2_and_3() -> Saved {
    Saved::List(vec![2.into(), 3.into()])
}

#[test]
fn g_groups_the_picked_shapes_and_shift_g_takes_the_group_apart() {
    let (mut bench, mut tool) = bench();
    plate_bolt_and_bore(&mut bench, &mut tool);
    let (in_plate, in_bolt) = (Vec3::ZERO, Vec3::new(0.0, 0.4, 0.0));
    assert!(!solid_at(&tool, in_plate) && !solid_at(&tool, in_bolt), "loose, the bore goes through both");
    ok(bench.command(&mut tool, "select", &args([("shape", "Bolt".into()), ("also", Saved::List(vec!["Bore".into()]))])));
    assert!(bench.key(&mut tool, Key::G));
    assert_eq!(tool.shapes().group_names, ["Group 1"]);
    let id = tool.session.picked_group().expect("the new group is picked whole");
    assert_eq!(tool.shapes().members(id), [1, 2]);
    assert!(solid_at(&tool, in_plate), "the bore cuts only its group now");
    assert!(!solid_at(&tool, in_bolt));
    assert!(bench.status.as_ref().is_some_and(|(text, good)| *good && text.contains("Group 1")), "{:?}", bench.status);
    // G on a group that is picked already says so and changes nothing.
    assert!(bench.key(&mut tool, Key::G));
    assert!(bench.status.as_ref().is_some_and(|(_, good)| !*good), "{:?}", bench.status);
    assert_eq!(tool.shapes().build.groups.len(), 1);
    // One step, and the pick comes back with it.
    assert!(bench.undo(&mut tool));
    assert!(tool.shapes().build.groups.is_empty() && !solid_at(&tool, in_plate));
    assert_eq!(tool.session.group(), vec![1, 2]);
    assert!(bench.redo(&mut tool));
    assert_eq!(tool.session.picked_group(), Some(id));
    bench.env.mods.shift = true;
    assert!(bench.key(&mut tool, Key::G));
    bench.env.mods.shift = false;
    let shapes = tool.shapes();
    assert!(shapes.build.groups.is_empty() && shapes.group_names.is_empty());
    assert_eq!((shapes.build.pieces[1].mode, shapes.build.pieces[2].mode), (Mode::Add, Mode::Cut));
    assert_eq!(tool.session.group(), vec![1, 2], "its shapes stay picked");
    assert!(!solid_at(&tool, in_plate));
}

#[test]
fn a_click_picks_the_whole_group_and_a_second_click_the_shape() {
    let (mut bench, mut tool) = bench();
    ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("shape_name", "Left".into()), ("position", Saved::numbers(&[-1.5, 0.0, 0.0])), ("size", 1.0f32.into())])));
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("shape_name", "Body".into()), ("position", Saved::numbers(&[1.0, 0.0, 0.0])), ("size", 1.0f32.into())])));
    ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("shape_name", "Knob".into()), ("position", Saved::numbers(&[1.0, 0.7, 0.0])), ("size", 0.6f32.into())])));
    ok(bench.command(&mut tool, "group", &args([("shapes", Saved::List(vec![2.into(), "Knob".into()])), ("repeat", 2.into()), ("repeat_axis", "Z".into()), ("repeat_gap", (-3.0f32).into())])));
    let id = tool.session.picked_group().expect("a new group is picked whole");
    let grouped = tool.shapes().clone();
    bench.click(&mut tool, Vec2::new(30.0, 30.0), Button::Left);
    assert_eq!((tool.selected(), tool.session.picked_group()), (None, None));
    let body = bench.px(Vec3::new(1.0, 0.0, 0.5));
    bench.click(&mut tool, body, Button::Left);
    assert_eq!((tool.session.picked_group(), tool.session.group()), (Some(id), vec![1, 2]), "a shape of a group picks the group");
    bench.click(&mut tool, body, Button::Left);
    assert_eq!((tool.session.picked_group(), tool.session.group()), (None, vec![1]), "clicked again, the shape itself");
    bench.click(&mut tool, bench.px(Vec3::new(-1.5, 0.0, 0.5)), Button::Left);
    assert_eq!(tool.session.group(), vec![0], "a loose shape is picked as ever");
    assert_eq!(*tool.shapes(), grouped, "clicks change nothing");

    // Dragged, the whole group goes, its own copies with it.
    let was = |tool: &ShapesTool| (tool.shapes().build.pieces[1].position, tool.shapes().build.pieces[2].position, tool.shapes().build.group(id).unwrap().repeat.centre);
    let before = was(&tool);
    bench.drag(&mut tool, body, bench.px(Vec3::new(1.0, 0.8, 0.5)));
    let after = was(&tool);
    let by = after.0 - before.0;
    assert!(by.y > 0.5, "moved up: {by:?}");
    assert!((after.1 - before.1 - by).length() < 1e-4 && (after.2 - before.2 - by).length() < 1e-4);
    assert_eq!(tool.session.picked_group(), Some(id));
    assert_eq!(tool.shapes().build.pieces[0], grouped.build.pieces[0], "the loose shape stayed");
    assert!(bench.undo(&mut tool));
    assert_eq!(*tool.shapes(), grouped, "one step");

    // The gizmo sits on the group's first shape and carries the rest.
    ok(bench.command(&mut tool, "select", &args([("group", 1.into())])));
    bench.frame(&mut tool);
    let target = tool.gizmo().expect("a picked group has the gizmo");
    let to = Placement { position: target.placement.position + Vec3::new(0.0, 0.0, 1.0), ..target.placement };
    assert!(bench.gizmo(&mut tool, to));
    let after = was(&tool);
    for (now, then) in [(after.0, before.0), (after.1, before.1), (after.2, before.2)] {
        assert!((now - then - Vec3::Z).length() < 1e-4, "{now:?} from {then:?}");
    }
}

#[test]
fn c_and_delete_copy_and_take_away_a_whole_group() {
    let (mut bench, mut tool) = bench();
    plate_bolt_and_bore(&mut bench, &mut tool);
    ok(bench.command(&mut tool, "group", &args([("shapes", shapes_2_and_3()), ("group_name", "Bored Bolt".into())])));
    let first = tool.session.picked_group().unwrap();
    assert!(bench.key(&mut tool, Key::C));
    let shapes = tool.shapes();
    assert_eq!((shapes.len(), shapes.build.groups.len()), (5, 2));
    let copy = tool.session.picked_group().expect("the copy is picked whole");
    assert_ne!(copy, first);
    assert_eq!((shapes.members(first), shapes.members(copy)), (vec![1, 2], vec![3, 4]));
    assert_eq!(shapes.group_name(copy), "Group 1");
    assert_eq!(shapes.build.pieces[4].mode, Mode::Cut);
    assert!(shapes.build.pieces[3].position.x > shapes.build.pieces[1].position.x + 0.1, "a little to one side");
    assert!(bench.key(&mut tool, Key::Delete));
    assert_eq!((tool.shapes().len(), tool.shapes().build.groups.len()), (3, 1));
    assert_eq!(tool.selected(), None);
    assert!(bench.undo(&mut tool));
    assert_eq!((tool.shapes().len(), tool.session.picked_group()), (5, Some(copy)));
}

#[test]
fn a_shape_placed_while_one_of_a_groups_shapes_is_picked_joins_the_group() {
    let (mut bench, mut tool) = bench();
    plate_bolt_and_bore(&mut bench, &mut tool);
    ok(bench.command(&mut tool, "group", &args([("shapes", shapes_2_and_3())])));
    let id = tool.session.picked_group().unwrap();
    ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("position", Saved::numbers(&[1.5, 0.4, 1.5])), ("size", 0.4f32.into())])));
    assert_eq!(tool.shapes().build.pieces[3].group, 0, "an agent's shape is loose unless it names a group");
    // The bore picked on its own: the user is working in its group.
    ok(bench.command(&mut tool, "select", &args([("shape", "Bore".into())])));
    place(&mut bench, &mut tool, Kind::Cone, CENTRE, None);
    assert_eq!(tool.shapes().names, ["Plate", "Bolt", "Bore", "Cone 1", "Ball 1"]);
    assert_eq!((tool.selected(), tool.shapes().build.pieces[3].group), (Some(3), id));
    assert!(bench.status.as_ref().is_some_and(|(text, _)| text.contains("in Group 1")), "{:?}", bench.status);
    // The whole group picked: the new shape is beside it, not in it.
    ok(bench.command(&mut tool, "select", &args([("group", "Group 1".into())])));
    place(&mut bench, &mut tool, Kind::Box, CENTRE, None);
    assert_eq!((tool.selected(), tool.shapes().build.pieces[5].group), (Some(5), 0));
}

#[test]
fn s_sets_a_whole_group_down_on_what_is_under_it() {
    let (mut bench, mut tool) = bench();
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("size", Saved::numbers(&[2.0, 0.2, 2.0]))])));
    ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("position", Saved::numbers(&[0.0, 1.0, 0.0])), ("size", 0.4f32.into())])));
    ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("position", Saved::numbers(&[0.0, 1.3, 0.0])), ("size", 0.3f32.into())])));
    ok(bench.command(&mut tool, "group", &args([("shapes", shapes_2_and_3())])));
    assert!(bench.key(&mut tool, Key::S));
    let y = |i: usize| tool.space.to_world(tool.shapes().build.pieces[i].position).y;
    assert!((y(1) - 0.3).abs() < 0.01, "the group's first shape rests on the plate: {}", y(1));
    assert!((y(2) - y(1) - 0.3).abs() < 1e-4, "and the rest of the group came down with it");
    assert!(bench.status.as_ref().is_some_and(|(text, good)| *good && text.contains("Group 1")), "{:?}", bench.status);
}

#[test]
fn the_group_commands_do_what_they_say() {
    let (mut bench, mut tool) = bench();
    plate_bolt_and_bore(&mut bench, &mut tool);
    assert!(bench.command(&mut tool, "set_group", &args([("mode", "Cut".into())])).unwrap().is_err(), "no group is picked");
    assert!(bench.command(&mut tool, "ungroup", &Saved::Null).unwrap().is_err());
    assert!(bench.command(&mut tool, "group", &args([("shapes", Saved::List(vec![9.into()]))])).unwrap().is_err());

    let text = ok(bench.command(
        &mut tool,
        "group",
        &args([
            ("shapes", Saved::List(vec!["Bolt".into(), 3.into()])),
            ("group_name", "Fittings".into()),
            ("blend", 0.2f32.into()),
            ("join", "Chamfer".into()),
            ("repeat", 3.into()),
            ("repeat_axis", "X".into()),
            ("repeat_gap", 1.2f32.into()),
        ]),
    ));
    assert!(text.contains("Fittings") && text.contains("2 shapes"), "{text}");
    let id = tool.session.picked_group().expect("picked whole");
    let group = *tool.shapes().build.group(id).unwrap();
    assert_eq!((group.mode, group.join, group.repeat.count, group.repeat.axis), (Mode::Add, Join::Chamfer, 3, 0));
    assert!((group.blend - 0.2).abs() < 1e-6 && (tool.space.length_to_world(group.repeat.spacing) - 1.2).abs() < 1e-4);
    assert!(solid_at(&tool, Vec3::ZERO), "the bore cuts only the bolt");
    assert!(!solid_at(&tool, Vec3::new(1.2, 0.4, 0.0)) && solid_at(&tool, Vec3::new(1.55, 0.4, 0.0)), "each copy of the group is a bolt with its own bore");

    let list = ok(bench.command(&mut tool, "list", &Saved::Null));
    assert!(list.contains("\"groups\"") && list.contains("\"group_name\": \"Fittings\"") && list.contains("\"group\": \"Fittings\""), "{list}");

    // By name, whatever its capitals, or by number.
    ok(bench.command(&mut tool, "set_group", &args([("group", "fittings".into()), ("mode", "Cut".into()), ("shown", false.into()), ("group_name", "Bolts".into())])));
    let group = *tool.shapes().build.group(id).unwrap();
    assert_eq!((group.mode, group.shown, tool.shapes().group_name(id)), (Mode::Cut, false, "Bolts"));
    assert_eq!(tool.session.picked_group(), Some(id), "it stays picked");
    assert!(bench.command(&mut tool, "set_group", &args([("group", 7.into())])).unwrap().is_err());
    assert!(bench.command(&mut tool, "set_group", &args([("group", "Teapots".into())])).unwrap().is_err());
    assert!(bench.command(&mut tool, "set_group", &args([("group", 1.into()), ("mode", "Glue".into())])).unwrap().is_err());
    ok(bench.command(&mut tool, "set_group", &args([("group", 1.into()), ("mode", "Add".into()), ("shown", true.into()), ("repeat", 1.into())])));
    assert!(bench.undo(&mut tool) && tool.shapes().build.group(id).unwrap().mode == Mode::Cut, "one step");
    assert!(bench.redo(&mut tool));

    // A new shape straight into the group; a shape moved in, and out again.
    let text = ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("group", "Bolts".into()), ("position", Saved::numbers(&[0.0, 0.7, 0.0])), ("size", 0.3f32.into())])));
    assert!(text.contains("shape 4"), "{text}");
    assert_eq!(tool.shapes().members(id), [1, 2, 3]);
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("shape_name", "Foot".into()), ("position", Saved::numbers(&[1.5, -0.4, 1.5])), ("size", 0.4f32.into())])));
    ok(bench.command(&mut tool, "set", &args([("shape", "Foot".into()), ("group", 1.into())])));
    assert_eq!((tool.shapes().members(id), tool.selected()), (vec![1, 2, 3, 4], Some(4)));
    ok(bench.command(&mut tool, "set", &args([("shape", "Bolt".into()), ("group", "none".into())])));
    assert_eq!(tool.shapes().names, ["Plate", "Bore", "Ball 1", "Foot", "Bolt"]);
    assert_eq!(tool.shapes().members(id), [1, 2, 3]);

    // Pick, copy and remove a whole group.
    let text = ok(bench.command(&mut tool, "select", &args([("group", "Bolts".into())])));
    assert!(text.contains("Bolts") && tool.session.picked_group() == Some(id), "{text}");
    let text = ok(bench.command(&mut tool, "copy", &args([("group", 1.into()), ("offset", Saved::numbers(&[0.0, 0.0, 1.0]))])));
    assert!(text.contains("Group 1"), "{text}");
    assert_eq!((tool.shapes().len(), tool.shapes().build.groups.len()), (8, 2));
    let copy = tool.session.picked_group().unwrap();
    assert!((tool.shapes().build.pieces[5].position - tool.shapes().build.pieces[1].position - Vec3::Z).length() < 1e-4);
    ok(bench.command(&mut tool, "remove", &args([("group", 2.into())])));
    assert_eq!((tool.shapes().len(), tool.shapes().build.group(copy).is_none()), (5, true));
    let text = ok(bench.command(&mut tool, "ungroup", &args([("group", "Bolts".into())])));
    assert!(tool.shapes().build.groups.is_empty(), "{text}");
    ok(bench.command(&mut tool, "undo", &Saved::Null));
    assert_eq!(tool.shapes().build.groups.len(), 1, "one step");

    // The object keeps the group, and so does a file.
    ok(bench.command(&mut tool, "settings", &args([("detail", 100.0f32.into())])));
    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    let object = bench.doc.active_info().expect("the object was made").id;
    let kept = tool.remembered(object).expect("its shapes are remembered").clone();
    assert_eq!(kept.build.groups.len(), 1);
    let saved = bench.save_tool(&tool);
    let mesh = mesh_of(&mut bench, object);
    let ids = bench.open(vec![("Shapes", mesh)]);
    let mut fresh = ShapesTool::new();
    bench.load_tool(&mut fresh, &ids, saved, Arrival::Replaced);
    crate::saved::tests::assert_same(fresh.remembered(ids[0]).expect("the shapes came with the file"), &kept);
}

#[test]
fn a_group_saved_as_a_part_comes_in_as_a_group() {
    let library = std::env::temp_dir().join(format!("sculpt-library-groups-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&library);
    let (mut bench, mut tool) = bench();
    bench.env.library = Some(Box::leak(library.clone().into_boxed_path()));
    bench.enter(&mut tool);
    plate_bolt_and_bore(&mut bench, &mut tool);
    ok(bench.command(&mut tool, "group", &args([("shapes", shapes_2_and_3()), ("group_name", "Bored Bolt".into())])));
    let text = ok(bench.command(&mut tool, "save_part", &args([("part_name", "Bored Bolt".into())])));
    assert!(text.contains("Bored Bolt"), "{text}");
    ok(bench.command(&mut tool, "add_part", &args([("part_name", "Bored Bolt".into()), ("position", Saved::numbers(&[1.5, 0.2, 1.5]))])));
    let shapes = tool.shapes();
    assert_eq!((shapes.len(), shapes.build.groups.len()), (5, 2), "only the picked group was saved, and it came in as a group");
    let copy = tool.session.picked_group().expect("the part is picked whole");
    assert_eq!(shapes.members(copy), [3, 4]);
    assert!(solid_at(&tool, Vec3::new(1.5, 0.0, 1.5)), "its bore cuts only the part, not the plate it stands on");
    assert!(!solid_at(&tool, Vec3::new(1.5, 0.4, 1.5)) && solid_at(&tool, Vec3::new(1.85, 0.4, 1.5)));
    ok(bench.command(&mut tool, "undo", &Saved::Null));
    assert_eq!((tool.shapes().len(), tool.shapes().build.groups.len()), (3, 1), "one step");
    let _ = std::fs::remove_dir_all(&library);
}

#[test]
fn the_panel_draws_a_group_and_its_shapes() {
    fn draw(bench: &mut Bench, tool: &mut ShapesTool, ctx: &egui::Context) {
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                bench.call(|cx| tool.panel(ui, cx));
            });
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        }
    }
    let (mut bench, mut tool) = bench();
    plate_bolt_and_bore(&mut bench, &mut tool);
    ok(bench.command(&mut tool, "group", &args([("shapes", shapes_2_and_3()), ("mode", "Groove".into()), ("repeat", 3.into()), ("repeat_kind", "Circle".into())])));
    let ctx = egui::Context::default();
    sculpt_toolkit::theme::install(&ctx);
    // The group picked whole, then its first shape, then another of its shapes, then a hidden group.
    draw(&mut bench, &mut tool, &ctx);
    for shape in [2, 3] {
        ok(bench.command(&mut tool, "select", &args([("shape", shape.into())])));
        draw(&mut bench, &mut tool, &ctx);
    }
    ok(bench.command(&mut tool, "set_group", &args([("group", 1.into()), ("shown", false.into()), ("mode", "Add".into())])));
    ok(bench.command(&mut tool, "settings", &args([("fixed_edges", true.into())])));
    ok(bench.command(&mut tool, "select", &args([("group", 1.into())])));
    draw(&mut bench, &mut tool, &ctx);
}

/// Frames until the view shows the build as it will be made.
fn finished_preview(bench: &mut Bench, tool: &mut ShapesTool) {
    for _ in 0..4000 {
        bench.frame(tool);
        let shapes = tool.shapes();
        if tool.look.finished(&shapes.build, shapes.detail).is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("the finished preview never came");
}

#[test]
fn left_alone_the_view_shows_the_object_and_done_hands_it_over() {
    let (mut bench, mut tool) = bench();
    plate_bolt_and_bore(&mut bench, &mut tool);
    ok(bench.command(&mut tool, "settings", &args([("detail", 140.0f32.into())])));
    finished_preview(&mut bench, &mut tool);
    let triangles = tool.look.preview.data().indices.len() / 3;
    let list = ok(bench.command(&mut tool, "list", &Saved::Null));
    assert!(list.contains("\"preview\": \"finished\"") && list.contains(&format!("\"triangles\": {triangles}")), "{list}");

    // A change, and the view is a quick draft of it until it has been left alone again.
    ok(bench.command(&mut tool, "set", &args([("shape", 2.into()), ("blend", 0.3f32.into())])));
    bench.frame(&mut tool);
    let list = ok(bench.command(&mut tool, "list", &Saved::Null));
    assert!(list.contains("\"preview\": \"quick\""), "{list}");
    finished_preview(&mut bench, &mut tool);
    let (positions, indices) = (tool.look.preview.data().positions.clone(), tool.look.preview.data().indices.clone());

    // The panel says so, either way.
    let ctx = egui::Context::default();
    sculpt_toolkit::theme::install(&ctx);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| bench.call(|cx| tool.panel(ui, cx)));
    assert!(!output.shapes.is_empty());
    output.textures_delta.clear();

    // Done makes the object of the very mesh that was on screen.
    ok(bench.command(&mut tool, "done", &Saved::Null));
    let object = tool.editing().expect("the object was made");
    let mesh = mesh_of(&mut bench, object);
    assert_eq!(mesh.indices, indices);
    assert_eq!(mesh.positions, positions);
    bench.frame(&mut tool);
    assert!(!tool.look.busy(), "the object shows its shapes: there is nothing to preview");
    bench.leave(&mut tool);
    assert!(tool.look.preview.is_empty(), "put away, the tool lets go of the preview");
}

#[test]
fn done_at_once_and_done_after_the_preview_make_the_same_object() {
    let made = |wait: bool| {
        let (mut bench, mut tool) = bench();
        plate_bolt_and_bore(&mut bench, &mut tool);
        ok(bench.command(&mut tool, "settings", &args([("detail", 140.0f32.into())])));
        if wait {
            finished_preview(&mut bench, &mut tool);
        }
        ok(bench.command(&mut tool, "done", &Saved::Null));
        let object = tool.editing().expect("the object was made");
        mesh_of(&mut bench, object)
    };
    let (at_once, after) = (made(false), made(true));
    assert!(at_once.indices.len() > 3000);
    assert_eq!(at_once.indices, after.indices);
    assert_eq!(at_once.positions, after.positions);
}

/// The mesh a finished preview holds is what the object is made of, put where the build stands in
/// the object: whatever it is, so this one is not the build's at all.
#[test]
fn a_preview_that_is_the_object_is_handed_over_and_not_worked_out_again() {
    let mut shapes = crate::shapes::Shapes::default();
    shapes.push(sculpt_solid::Piece::new(Kind::Ball), None);
    shapes.offset = Vec3::new(3.0, 0.0, 0.0);
    let ready = sculpt_toolkit::Preview::from_mesh(cube(0.5));
    let made = sculpt_toolkit::jobs::Jobs::plain().spawn("Build", move |job| crate::bake::build(&shapes, Some(ready), job)).wait().expect("made");
    assert_eq!(made.triangles, 12);
    let MeshData::Plain { mesh, .. } = made.mesh else { panic!("a plain mesh, on the bench") };
    assert!(mesh.positions.iter().all(|p| (p.x - 3.0).abs() <= 0.5 + 1e-6));
}
