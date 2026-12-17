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
fn a_lasso_form_follows_the_trace_and_its_mirror_moves_and_turns_with_it() {
    let (mut bench, mut tool) = bench();
    let origin = Vec3::new(2.0, 0.0, 0.5);
    let mut reference = cube(0.5);
    reference.positions.iter_mut().for_each(|p| *p += origin);
    bench.open(vec![("Torso", reference)]);
    bench.env.view = sculpt_toolkit::View::orthographic(origin + Vec3::Z * 5.0, origin, 2.0, Vec2::new(800.0, 600.0));
    bench.frame(&mut tool);
    ok(bench.command(&mut tool, "settings", &args([("mirror_x", true.into()), ("detail", 100.0f32.into())])));

    // An L-shaped shoulder. Its upper-right notch must remain open, and the
    // reflected side must have the notch on the opposite side.
    let path = [[0.6, -0.35], [1.4, -0.35], [1.4, 0.0], [0.95, 0.0], [0.95, 0.5], [0.6, 0.5]];
    let path = path.map(|[x, y]| bench.px(origin + Vec3::new(x, y, 0.0)));
    tool.armed = Some(Kind::Lasso);
    assert!(bench.press(&mut tool, path[0], Button::Left));
    for &point in &path[1..] {
        bench.drag_to(&mut tool, point);
    }
    assert_eq!(tool.shapes().len(), 0);
    bench.release(&mut tool);
    bench.frame(&mut tool);
    assert_eq!(tool.selected(), Some(0));
    assert_eq!(tool.shapes().names[0], "Lasso Form 1");
    assert!((tool.space.offset - origin).length() < 1e-5);
    let piece = tool.shapes().build.pieces[0];
    let field = tool.shapes().build.field();
    for sign in [-1.0, 1.0] {
        assert!(field.distance(Vec3::new(sign * 0.8, 0.25, 0.0)) < 0.0);
        assert!(field.distance(Vec3::new(sign * 1.2, 0.25, 0.0)) > 0.0);
    }
    assert!(bench.send(&mut tool, sculpt_toolkit::Event::Undo));
    assert!(tool.shapes().is_empty());
    assert!(bench.send(&mut tool, sculpt_toolkit::Event::Redo));
    bench.frame(&mut tool);

    let grabbed = origin + Vec3::new(-0.8, 0.25, 0.0);
    bench.drag(&mut tool, bench.px(grabbed), bench.px(grabbed + Vec3::X * 0.2));
    bench.frame(&mut tool);
    let moved = tool.shapes().build.pieces[0];
    assert!((moved.position.x - (piece.position.x - 0.2)).abs() < 1e-4);

    // Adjust the dedicated Depth slider in the panel, before turning the form.
    let ui = egui::Context::default();
    sculpt_toolkit::theme::install(&ui);
    let mut panel = |events| {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 1600.0));
        ui.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            bench.call(|cx| tool.panel(ui, cx));
        })
    };
    let mut output = panel(Vec::new());
    output.textures_delta.clear();
    let label = output.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.text() == "Depth" => Some(text.pos),
        _ => None,
    }).expect("Depth is visible in the panel");
    let point = label + egui::vec2(130.0, 25.0);
    let button = |pressed| egui::Event::PointerButton { pos: point, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    panel(vec![egui::Event::PointerMoved(point), button(true)]).drop_without_applying_deltas();
    panel(vec![button(false)]).drop_without_applying_deltas();
    let deepened = tool.shapes().build.pieces[0];
    assert!(deepened.half.y > piece.half.y * 2.0);
    assert_eq!((deepened.half.x, deepened.half.z, deepened.position), (piece.half.x, piece.half.z, moved.position));

    bench.frame(&mut tool);
    let mut target = tool.gizmo().unwrap().placement;
    target.rotation = Quat::from_rotation_z(0.4) * target.rotation;
    assert!(bench.gizmo(&mut tool, target));
    let build = &tool.shapes().build;
    let [drawn, twin]: [sculpt_solid::Piece; 2] = build.instances(&build.pieces[0]).try_into().unwrap();
    assert!((drawn.half.y - deepened.half.y).abs() < 1e-5);
    let point = drawn.rotation * Vec3::X;
    let reflected = twin.rotation * Vec3::NEG_X;
    assert!(point.y > 0.0 && (reflected - point * Vec3::new(-1.0, 1.0, 1.0)).length() < 1e-5);

    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    let object = bench.doc.active_info().unwrap().id;
    let mesh = mesh_of(&mut bench, object);
    assert!(sculpt_geom::EdgeCensus::of(&mesh).is_closed());
    let saved = tool.save_object(object).unwrap();
    let restored = crate::saved::from_saved(&saved).unwrap();
    crate::saved::tests::assert_same(&restored.shapes, tool.remembered(object).unwrap());
}

#[test]
fn an_empty_or_cancelled_lasso_creates_no_form() {
    let (mut bench, mut tool) = bench();
    tool.armed = Some(Kind::Lasso);
    bench.click(&mut tool, CENTRE, Button::Left);
    assert!(tool.shapes().is_empty());
    assert_eq!(tool.armed, Some(Kind::Lasso));
    assert!(bench.press(&mut tool, CENTRE, Button::Left));
    bench.drag_to(&mut tool, CENTRE + Vec2::X * 80.0);
    bench.drag_to(&mut tool, CENTRE + Vec2::Y * 80.0);
    assert!(bench.send(&mut tool, sculpt_toolkit::Event::KeyDown(Key::Escape)));
    bench.release(&mut tool);
    assert!(tool.shapes().is_empty());
    assert!(!tool.can_undo(false));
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
    assert_eq!(
        names,
        ["list", "add", "set", "remove", "copy", "select", "group", "pull", "set_group", "ungroup", "save_part", "add_part", "add_sculpt", "blend_into", "set_down", "settings", "new", "edit", "done", "undo"]
    );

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
    for what in ["mug", "robot", "cut", "hull", "casing", "groups", "fillet", "arcs", "pipes", "stamps"] {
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
    assert_eq!(bolt.outline, sculpt_solid::Outline::from_corners(sculpt_solid::model::outline_presets(sculpt_solid::model::Drawing::Profile)[1].1));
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

/// A boss standing on a plate, its foot joined with a fillet: with edge sizes fixed, the blend is
/// the fillet's radius in the scene's units, which a soft join of the same blend is not.
#[test]
fn a_fillets_blend_is_its_radius() {
    let (mut bench, mut tool) = bench();
    let k = 0.2f32;
    ok(bench.command(&mut tool, "settings", &args([("fixed_edges", true.into())])));
    let shape = |kind: &str, at: [f32; 3], size: [f32; 3], blend: f32| {
        args([("kind", kind.into()), ("position", Saved::numbers(&at)), ("size", Saved::numbers(&size)), ("blend", blend.into()), ("round", 0.0f32.into())])
    };
    // The plate's top is y = 0.2; the boss's wall is 0.5 from its axis and goes down into the plate.
    ok(bench.command(&mut tool, "add", &shape("Box", [0.0, 0.0, 0.0], [4.0, 0.4, 4.0], 0.0)));
    ok(bench.command(&mut tool, "add", &shape("Cylinder", [0.0, 0.5, 0.0], [1.0, 1.0, 1.0], k)));
    // Whatever its capitals.
    ok(bench.command(&mut tool, "set", &args([("shape", 2.into()), ("join", "fillet".into())])));
    assert_eq!(tool.shapes().build.pieces[1].join, Join::Fillet);
    let list = ok(bench.command(&mut tool, "list", &Saved::Null));
    assert!(list.contains("\"join\": \"Fillet\""), "{list}");

    // Looking along z: the foot is the corner (0.5, 0.2), and the fillet the quarter circle of
    // radius `k` about the point `k` out from the wall and `k` up from the plate.
    let centre = Vec3::new(0.5 + k, 0.2 + k, 0.0);
    for degrees in [200.0f32, 225.0, 250.0] {
        let out = Vec3::new(degrees.to_radians().cos(), degrees.to_radians().sin(), 0.0);
        assert!(solid_at(&tool, centre + out * (k + 0.004)), "{degrees}: the fillet fills out to its radius");
        assert!(!solid_at(&tool, centre + out * (k - 0.004)), "{degrees}: and no further");
    }
    // A soft join of the same blend leaves the faces along the same two lines and fills less.
    let between = Vec3::new(0.5 + 0.27 * k, 0.2 + 0.27 * k, 0.0);
    assert!(solid_at(&tool, between));
    ok(bench.command(&mut tool, "set", &args([("shape", 2.into()), ("join", "Soft".into())])));
    assert!(!solid_at(&tool, between));
    assert!(!solid_at(&tool, Vec3::new(0.5 + k, 0.203, 0.0)) && !solid_at(&tool, Vec3::new(0.503, 0.2 + k, 0.0)));

    // A group's join with the rest is one of the same three.
    ok(bench.command(&mut tool, "group", &args([("shapes", Saved::List(vec![2.into()])), ("join", "Fillet".into()), ("blend", k.into())])));
    let id = tool.shapes().build.pieces[1].group;
    assert_eq!(tool.shapes().build.group(id).map(|group| group.join), Some(Join::Fillet));
    match bench.command(&mut tool, "set", &args([("shape", 2.into()), ("join", "Wavy".into())])) {
        Some(Err(why)) => assert_eq!(why, "join is Soft, Fillet or Chamfer."),
        other => panic!("a join there is none of was taken: {other:?}"),
    }
}

// ---------------------------------------------------------------------------- pull handles

/// A box 1 by 0.6 by 0.4 in the middle of the world, picked, with the pointer away from it.
fn picked_box(bench: &mut Bench, tool: &mut ShapesTool) {
    ok(bench.command(tool, "add", &args([("kind", "Box".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("size", Saved::numbers(&[1.0, 0.6, 0.4]))])));
    bench.hover(CENTRE + Vec2::new(0.0, 250.0));
    bench.frame(tool);
}

/// Presses the dot at `from` (a point of the world) and drags it to `to`.
fn pull(bench: &mut Bench, tool: &mut ShapesTool, from: Vec3, to: Vec3) {
    bench.hover(bench.px(from));
    bench.frame(tool);
    assert!(bench.press(tool, bench.px(from), Button::Left), "the dot takes the press");
    bench.drag_to(tool, bench.px((from + to) * 0.5));
    bench.drag_to(tool, bench.px(to));
    bench.frame(tool);
    bench.release(tool);
    bench.frame(tool);
}

fn world_side(tool: &ShapesTool, index: usize, side: &str) -> Vec3 {
    let piece = tool.shapes().build.pieces[index];
    tool.space.to_world(crate::pull::side_middle(&piece, crate::pull::Side::parse(side).unwrap()))
}

#[test]
fn dragging_a_dot_on_a_side_pulls_that_side_alone_as_one_step() {
    let (mut bench, mut tool) = bench();
    picked_box(&mut bench, &mut tool);
    let before = tool.session.snapshot();
    assert!(tool.gizmo().is_some(), "away from the dots the gizmo is the shape's");
    let dot = Vec3::new(0.5, 0.0, 0.0);
    bench.hover(bench.px(dot));
    bench.frame(&mut tool);
    assert!(tool.gizmo().is_none(), "the gizmo steps aside while the pointer is on a dot");
    assert!(bench.press(&mut tool, bench.px(dot), Button::Left));
    bench.drag_to(&mut tool, bench.px(Vec3::new(0.9, 0.0, 0.0)));
    bench.frame(&mut tool);
    assert!(tool.gizmo().is_none(), "nor is it there while a side is in hand");
    bench.release(&mut tool);
    bench.hover(CENTRE + Vec2::new(0.0, 250.0));
    bench.frame(&mut tool);
    assert!(tool.gizmo().is_some(), "and it is back afterwards");
    assert!(world_side(&tool, 0, "+X").distance(Vec3::new(0.9, 0.0, 0.0)) < 2e-3, "the side went with the pointer: {:?}", world_side(&tool, 0, "+X"));
    assert!(world_side(&tool, 0, "-X").distance(Vec3::new(-0.5, 0.0, 0.0)) < 1e-4, "the opposite side stayed");
    let piece = tool.shapes().build.pieces[0];
    assert!((piece.half.y - 0.3).abs() < 1e-6 && (piece.half.z - 0.2).abs() < 1e-6, "nothing else changed");
    assert!(bench.undo(&mut tool), "one step for the pull");
    assert_eq!(tool.session.snapshot().shapes, before.shapes);
    assert!(!bench.undo(&mut tool) || tool.shapes().is_empty(), "and no second one");
}

#[test]
fn a_dot_under_a_handle_of_the_gizmo_still_gets_the_pointer() {
    let (mut bench, mut tool) = bench();
    picked_box(&mut bench, &mut tool);
    let dot = bench.px(Vec3::new(0.5, 0.0, 0.0));
    // The app says the pointer is not free while it rests on one of the gizmo's handles, and the
    // dots lie on the gizmo's lines.
    bench.env.hovering = false;
    bench.hover(dot);
    bench.frame(&mut tool);
    assert!(tool.gizmo().is_none(), "the dot has the pointer, and the gizmo steps aside");
    // With the gizmo gone the pointer is free again, and the dot keeps it.
    bench.env.hovering = true;
    bench.frame(&mut tool);
    assert!(tool.gizmo().is_none());
    // The camera being turned is another reason the pointer is not free: no dot lights up then.
    bench.hover(CENTRE + Vec2::new(0.0, 250.0));
    bench.frame(&mut tool);
    assert!(tool.gizmo().is_some());
    assert!(!bench.press(&mut tool, CENTRE + Vec2::new(0.0, 250.0), Button::Left), "a press on nothing is the camera's");
    bench.env.hovering = false;
    bench.drag_to(&mut tool, dot);
    bench.frame(&mut tool);
    assert!(tool.gizmo().is_some(), "the pointer crossed a dot while the camera turned");
    bench.release(&mut tool);
    bench.env.hovering = true;
    bench.frame(&mut tool);
    assert!(tool.gizmo().is_none(), "let go on the dot, the dot has it");
    // Alt moves the camera too.
    bench.env.mods.alt = true;
    bench.frame(&mut tool);
    assert!(tool.gizmo().is_some());
}

#[test]
fn a_press_on_a_dot_let_go_without_a_drag_is_no_step() {
    let (mut bench, mut tool) = bench();
    picked_box(&mut bench, &mut tool);
    let before = tool.session.snapshot();
    let steps = tool.session.can_undo(false);
    bench.click(&mut tool, bench.px(Vec3::new(0.0, 0.3, 0.0)), Button::Left);
    bench.frame(&mut tool);
    assert_eq!(tool.session.snapshot().shapes, before.shapes);
    assert_eq!(tool.session.selected, Some(0), "the shape is still picked");
    assert_eq!(tool.session.can_undo(false), steps);
    assert!(bench.undo(&mut tool));
    assert!(tool.shapes().is_empty(), "the step before it is the box being added");
}

#[test]
fn a_pull_goes_along_the_shapes_own_axis_and_pushes_in_as_well() {
    let (mut bench, mut tool) = bench();
    picked_box(&mut bench, &mut tool);
    ok(bench.command(&mut tool, "set", &args([("rotation", Saved::numbers(&[0.0, 0.0, 30.0]))])));
    bench.frame(&mut tool);
    let piece = tool.shapes().build.pieces[0];
    let up = piece.rotation * Vec3::Y;
    assert!(up.x < -0.4, "the box leans: {up:?}");
    let (top, bottom) = (world_side(&tool, 0, "+Y"), world_side(&tool, 0, "-Y"));
    // The pointer strays off the line: only how far along it counts.
    let stray = (piece.rotation * Vec3::X) * 0.12;
    pull(&mut bench, &mut tool, top, top + up * 0.25 + stray);
    let went = (world_side(&tool, 0, "+Y") - top).dot(up);
    assert!((went - 0.25).abs() < 0.01, "out along its own Y: {went}");
    assert!((world_side(&tool, 0, "+Y") - top).cross(up).length() < 1e-4, "and nowhere else");
    assert!(world_side(&tool, 0, "-Y").distance(bottom) < 1e-4);
    // Pushed in from the other end: that end moves, the top stays.
    let top = world_side(&tool, 0, "+Y");
    pull(&mut bench, &mut tool, bottom, bottom + up * 0.2);
    assert!(((world_side(&tool, 0, "-Y") - bottom).dot(up) - 0.2).abs() < 0.01);
    assert!(world_side(&tool, 0, "+Y").distance(top) < 1e-4);
    assert!((tool.shapes().build.pieces[0].half.y * 2.0 - 0.65).abs() < 0.02);
}

#[test]
fn a_pull_with_snapping_on_sizes_the_shape_in_whole_steps() {
    let (mut bench, mut tool) = bench();
    picked_box(&mut bench, &mut tool);
    bench.env.snap.on = true;
    bench.env.snap.step = 0.25;
    pull(&mut bench, &mut tool, Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.83, 0.0, 0.0));
    let piece = tool.shapes().build.pieces[0];
    assert!((piece.half.x * 2.0 - 1.25).abs() < 1e-4, "1.33 across goes to 1.25: {}", piece.half.x * 2.0);
    assert!(world_side(&tool, 0, "-X").distance(Vec3::new(-0.5, 0.0, 0.0)) < 1e-4, "still from the side that stays");
    // Ctrl turns snapping the other way for the drag, as on the gizmo.
    bench.env.mods.ctrl = true;
    pull(&mut bench, &mut tool, Vec3::new(0.75, 0.0, 0.0), Vec3::new(0.83, 0.0, 0.0));
    assert!((tool.shapes().build.pieces[0].half.x * 2.0 - 1.33).abs() < 5e-3);
    // Pushed nearly flat, it keeps one step of size.
    bench.env.mods.ctrl = false;
    pull(&mut bench, &mut tool, Vec3::new(0.83, 0.0, 0.0), Vec3::new(-0.45, 0.0, 0.0));
    assert!((tool.shapes().build.pieces[0].half.x * 2.0 - 0.25).abs() < 1e-4);
}

#[test]
fn only_a_shape_picked_on_its_own_has_dots_and_no_side_that_points_at_the_eye() {
    use sculpt_toolkit::Shape;
    let (mut bench, mut tool) = bench();
    picked_box(&mut bench, &mut tool);
    let sides = |bench: &mut Bench, tool: &ShapesTool| -> Vec<&'static str> { bench.call(|cx| tool.pull_dots(cx)).iter().map(|dot| dot.side.name()).collect() };
    assert_eq!(sides(&mut bench, &tool), ["+X", "-X", "+Y", "-Y"], "the camera looks straight down the box's Z");
    let dots = |draw: &sculpt_toolkit::Draw| draw.overlay.shapes.iter().filter(|shape| matches!(shape, Shape::Dot { square: false, .. })).count();
    let labels = |draw: &sculpt_toolkit::Draw| draw.overlay.shapes.iter().filter(|shape| matches!(shape, Shape::Label(_))).count();
    let draw = bench.frame(&mut tool);
    assert_eq!((dots(&draw), labels(&draw)), (4, 0));
    // On a dot: its size is written beside it.
    bench.hover(bench.px(Vec3::new(0.0, 0.3, 0.0)));
    bench.frame(&mut tool);
    let draw = bench.frame(&mut tool);
    assert_eq!((dots(&draw), labels(&draw)), (4, 1));
    let text: String = draw.overlay.shapes.iter().filter_map(|shape| if let Shape::Label(label) = shape { Some(label.runs.iter().map(|run| run.text.as_str()).collect::<String>()) } else { None }).collect();
    assert!(text.starts_with("Y "), "{text}");
    assert!(bench.status.as_ref().is_some_and(|(text, _)| text.contains("opposite side stays")), "{:?}", bench.status);
    // Hide-the-panels view shows no handles and takes no pull.
    bench.env.clean_view = true;
    let draw = bench.frame(&mut tool);
    assert_eq!(dots(&draw), 0);
    assert!(tool.gizmo().is_some());
    bench.env.clean_view = false;
    bench.hover(CENTRE + Vec2::new(0.0, 250.0));
    bench.frame(&mut tool);
    // Two shapes picked, or a whole group: the gizmo sizes them together, there are no dots.
    ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("position", Saved::numbers(&[1.2, 0.0, 0.0])), ("size", 0.5f32.into())])));
    bench.frame(&mut tool);
    assert_eq!(sides(&mut bench, &tool).len(), 4, "the ball that was just added");
    ok(bench.command(&mut tool, "select", &args([("shape", 1.into()), ("also", Saved::List(vec![2.into()]))])));
    assert_eq!(tool.session.group().len(), 2);
    bench.frame(&mut tool);
    assert!(sides(&mut bench, &tool).is_empty());
    ok(bench.command(&mut tool, "group", &args([])));
    bench.frame(&mut tool);
    assert!(tool.session.picked_group().is_some());
    assert!(sides(&mut bench, &tool).is_empty());
    assert!(!bench.press(&mut tool, bench.px(Vec3::new(0.0, 0.3, 0.0)), Button::Left) || !matches!(tool.gesture, crate::gestures::Gesture::Pulling { .. }));
    bench.release(&mut tool);
    // With a tile armed a press places the shape, dot or no dot.
    tool.session.pick_one(Some(0));
    bench.frame(&mut tool);
    tool.armed = Some(Kind::Cone);
    bench.hover(bench.px(Vec3::new(0.5, 0.0, 0.0)));
    bench.frame(&mut tool);
    assert!(tool.gizmo().is_some(), "the pointer is placing, not on the dot");
    bench.click(&mut tool, bench.px(Vec3::new(0.5, 0.0, 0.0)), Button::Left);
    assert_eq!(tool.shapes().len(), 3);
}

#[test]
fn the_pull_command_moves_one_side_by_a_length_or_to_a_size() {
    let (mut bench, mut tool) = bench();
    picked_box(&mut bench, &mut tool);
    let before = tool.session.snapshot();
    let said = ok(bench.command(&mut tool, "pull", &args([("side", "-x".into()), ("by", 0.5f32.into())])));
    assert!(said.contains("Pulled the -X side of shape 1 out by 0.5000") && said.contains("its +X side is where it was"), "{said}");
    assert!(world_side(&tool, 0, "-X").distance(Vec3::new(-1.0, 0.0, 0.0)) < 1e-5);
    assert!(world_side(&tool, 0, "+X").distance(Vec3::new(0.5, 0.0, 0.0)) < 1e-5);
    let said = ok(bench.command(&mut tool, "pull", &args([("shape", 1.into()), ("side", "+Y".into()), ("to", 1.0f32.into())])));
    assert!(said.contains("it is 1.0000 along its Y now"), "{said}");
    assert!(world_side(&tool, 0, "+Y").distance(Vec3::new(-0.25, 0.7, 0.0)) < 1e-5);
    assert!(world_side(&tool, 0, "-Y").distance(Vec3::new(-0.25, -0.3, 0.0)) < 1e-5);
    let said = ok(bench.command(&mut tool, "pull", &args([("side", "+z".into()), ("by", (-0.1f32).into())])));
    assert!(said.contains("in by 0.1000"), "{said}");
    for (bad, why) in [
        (args([("by", 0.5f32.into())]), "side is +X"),
        (args([("side", "top".into()), ("by", 0.5f32.into())]), "side is +X"),
        (args([("side", "+X".into())]), "by is needed"),
        (args([("side", "+X".into()), ("by", 0.5f32.into()), ("to", 2.0f32.into())]), "not both"),
        (args([("side", "+X".into()), ("to", 0.0f32.into())]), "above 0"),
        (args([("shape", 7.into()), ("side", "+X".into()), ("by", 0.5f32.into())]), "There is no shape 7"),
    ] {
        match bench.command(&mut tool, "pull", &bad) {
            Some(Err(said)) => assert!(said.contains(why), "{said}"),
            other => panic!("{why}: {other:?}"),
        }
    }
    for _ in 0..3 {
        assert!(bench.undo(&mut tool), "each pull is a step");
    }
    assert_eq!(tool.session.snapshot().shapes, before.shapes);
}

#[test]
fn a_pull_on_a_scaled_and_turned_object_keeps_the_far_side_in_the_world() {
    let (mut bench, mut tool) = bench();
    let object = made_ball(&mut bench, &mut tool);
    bench.call(|cx| {
        cx.commit("Place", vec![Command::Place { object, placement: Placement { position: Vec3::new(0.2, -0.1, 0.0), rotation: Quat::from_rotation_z(0.4), scale: Vec3::new(1.5, 1.0, 0.75) } }]);
    });
    bench.select(&[object]);
    bench.enter(&mut tool);
    bench.frame(&mut tool);
    tool.session.pick_one(Some(0));
    bench.hover(CENTRE + Vec2::new(0.0, 250.0));
    bench.frame(&mut tool);
    let (near, far) = (world_side(&tool, 0, "+X"), world_side(&tool, 0, "-X"));
    let out = (near - far).normalize();
    pull(&mut bench, &mut tool, near, near + out * 0.3);
    assert!(world_side(&tool, 0, "-X").distance(far) < 1e-4, "the far side has not moved in the world");
    assert!(world_side(&tool, 0, "+X").distance(near + out * 0.3) < 5e-3, "{:?}", world_side(&tool, 0, "+X") - near);
    // The command measures in the scene's units too.
    ok(bench.command(&mut tool, "pull", &args([("side", "+X".into()), ("by", 0.2f32.into())])));
    assert!(world_side(&tool, 0, "+X").distance(near + out * 0.5) < 5e-3);
}

// ---------------------------------------------------------------------------- arc and taper

#[test]
fn an_arc_and_a_taper_go_through_the_commands_the_panel_and_a_file() {
    use sculpt_solid::field::piece_distance;
    let (mut bench, mut tool) = bench();
    let said = ok(bench.command(
        &mut tool,
        "add",
        &args([("kind", "Tube".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("size", Saved::numbers(&[2.0, 1.0, 2.0])), ("hollow", 0.2f32.into()), ("arc", 120.0f32.into())]),
    ));
    assert!(said.contains("\"arc\": 120") && said.contains("\"taper\": 0"), "{said}");
    let plate = tool.shapes().build.pieces[0];
    assert_eq!((plate.arc, plate.taper), (120.0, 0.0));
    // The front of the wall is there, the back is not.
    let at = |piece: &sculpt_solid::Piece, world: Vec3| piece_distance(piece, tool.space.to_build(world));
    assert!(at(&plate, Vec3::new(0.0, 0.0, 0.9)) < 0.0 && at(&plate, Vec3::new(0.0, 0.0, -0.9)) > 0.0);
    // A taper on the same shape; a setting that is left out stays.
    let said = ok(bench.command(&mut tool, "set", &args([("taper", 0.5f32.into())])));
    assert!(said.contains("\"arc\": 120") && said.contains("\"taper\": 0.5"), "{said}");
    // A kind that has no arc keeps none, and takes the taper it can have.
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("arc", 90.0f32.into()), ("taper", 2.0f32.into())])));
    let block = tool.shapes().build.pieces[1];
    assert_eq!((block.arc, block.taper), (360.0, 1.0));
    ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("taper", 0.5f32.into())])));
    assert_eq!(tool.shapes().build.pieces[2].taper, 0.0);
    for bad in [2.0f32, 400.0, f32::NAN] {
        match bench.command(&mut tool, "set", &args([("shape", 1.into()), ("arc", bad.into())])) {
            Some(Err(why)) => assert!(why.contains("arc is in degrees, 5 to 360"), "{why}"),
            other => panic!("an arc of {bad} was taken: {other:?}"),
        }
    }
    // The panel draws their sliders.
    tool.session.pick_one(Some(0));
    let ctx = egui::Context::default();
    sculpt_toolkit::theme::install(&ctx);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        bench.call(|cx| tool.panel(ui, cx));
    });
    let words = format!("{:?}", output.shapes);
    assert!(words.contains("Arc") && words.contains("Taper") && words.contains("120"), "the sliders are in the panel");
    output.textures_delta.clear();
    // Built into an object and read back from a file, they are still there.
    ok(bench.command(&mut tool, "done", &args([])));
    settle(&mut bench, &mut tool);
    let saved = bench.save_tool(&tool);
    let kept = saved.iter().flatten().next().expect("the object has its shapes");
    let back = crate::saved::from_saved(kept).expect("they read back");
    assert_eq!((back.shapes.build.pieces[0].arc, back.shapes.build.pieces[0].taper, back.shapes.build.pieces[1].taper), (120.0, 0.5, 1.0));
}

// ---------------------------------------------------------------------------- pipe

#[test]
fn a_pipe_follows_its_path_through_the_commands_the_panel_and_a_file() {
    use sculpt_solid::field::piece_distance;
    let (mut bench, mut tool) = bench();
    let two = Saved::List(vec![Saved::numbers(&[-1.0, 0.0]), Saved::numbers(&[1.0, 0.0])]);
    let said = ok(bench.command(
        &mut tool,
        "add",
        &args([("kind", "Pipe".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("size", Saved::numbers(&[2.0, 0.2, 1.0])), ("outline", two.clone())]),
    ));
    assert!(said.contains("\"kind\": \"Pipe\""), "{said}");
    let pipe = tool.shapes().build.pieces[0];
    assert_eq!((pipe.kind, pipe.outline.points().len(), pipe.hollow), (Kind::Pipe, 2, 1.0), "a path of two points, and a solid bar to begin with");
    // A bar 0.2 thick along X, in the middle of its box: the rest of the box is empty.
    let space = tool.space.clone();
    let at = |piece: &sculpt_solid::Piece, x: f32, y: f32, z: f32| piece_distance(piece, space.to_build(Vec3::new(x, y, z)));
    assert!(at(&pipe, 0.0, 0.0, 0.0) < 0.0 && at(&pipe, 0.5, 0.08, 0.0) < 0.0 && at(&pipe, 0.5, 0.0, 0.3) > 0.0 && at(&pipe, 0.95, 0.0, 0.0) > 0.0);
    // The panel has its board and its sliders.
    tool.session.pick_one(Some(0));
    let ctx = egui::Context::default();
    sculpt_toolkit::theme::install(&ctx);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        bench.call(|cx| tool.panel(ui, cx));
    });
    let words = format!("{:?}", output.shapes);
    for word in ["Path", "Bends", "Wall", "Solid", "Taper", "S Bend", "start"] {
        assert!(words.contains(word), "the panel says {word}");
    }
    output.textures_delta.clear();
    // A ready-made path, a wall, a taper and a bend, by command.
    let said = ok(bench.command(&mut tool, "set", &args([("outline_preset", "s bend".into()), ("hollow", 0.5f32.into()), ("taper", 0.25f32.into()), ("round", 0.4f32.into())])));
    assert!(said.contains("\"taper\": 0.25") && said.contains("\"hollow\": 0.5"), "{said}");
    let bent = tool.shapes().build.pieces[0];
    assert_eq!((bent.outline.points().len(), bent.round), (4, 0.4));
    // Its start is hollow down the middle now, and open.
    assert!(at(&bent, -0.85, 0.0, 0.4) > 0.0 && at(&bent, -0.85, 0.075, 0.4) < 0.0, "a hole along the path, a wall round it");
    // An outline cannot be two points; a path can.
    ok(bench.command(&mut tool, "add", &args([("kind", "Outline".into())])));
    match bench.command(&mut tool, "set", &args([("outline", two.clone())])) {
        Some(Err(why)) => assert!(why.contains("only a Pipe's path can have 2"), "{why}"),
        other => panic!("an outline of two corners was taken: {other:?}"),
    }
    match bench.command(&mut tool, "add", &args([("kind", "Turned".into()), ("outline", two)])) {
        Some(Err(why)) => assert!(why.contains("only a Pipe's path can have 2"), "{why}"),
        other => panic!("a profile of two corners was taken: {other:?}"),
    }
    // A side of it pulls as any shape's does: its far end stays.
    tool.session.pick_one(Some(0));
    let before = tool.shapes().build.pieces[0];
    ok(bench.command(&mut tool, "pull", &args([("shape", 1.into()), ("side", "+X".into()), ("by", 0.5f32.into())])));
    let after = tool.shapes().build.pieces[0];
    assert!((after.half.x - before.half.x - 0.25).abs() < 1e-5 && (after.position.x - before.position.x - 0.25).abs() < 1e-5);
    // Built into an object and read back from a file, it is the same pipe.
    ok(bench.command(&mut tool, "done", &args([])));
    settle(&mut bench, &mut tool);
    let saved = bench.save_tool(&tool);
    let kept = saved.iter().flatten().next().expect("the object has its shapes");
    let back = crate::saved::from_saved(kept).expect("they read back");
    assert_eq!(back.shapes.build.pieces[0], after.sane());
}

#[test]
fn words_and_a_picture_are_shapes_through_the_tiles_the_commands_the_panel_and_a_file() {
    use crate::stamps::{PLAIN, Source, source};
    use sculpt_solid::field::piece_distance;
    let library = std::env::temp_dir().join(format!("sculpt-stamps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&library);
    std::fs::create_dir_all(&library).unwrap();
    let (mut bench, mut tool) = bench();
    bench.env.library = Some(Box::leak(library.clone().into_boxed_path()));
    // A plate to letter.
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("position", Saved::numbers(&[0.0, 0.0, 0.0])), ("size", Saved::numbers(&[3.0, 0.4, 2.0]))])));
    // Words by command, two units long: as deep for that as the words are tall.
    let said = ok(bench.command(
        &mut tool,
        "add",
        &args([("kind", "stamp".into()), ("text", "GOLEM".into()), ("font", "plain".into()), ("position", Saved::numbers(&[0.0, 0.25, 0.0])), ("size", 2.0f32.into())]),
    ));
    assert!(said.contains("\"kind\": \"Stamp\"") && said.contains("\"text\": \"GOLEM\"") && said.contains("\"font\": \"Plain\""), "{said}");
    let words = tool.shapes().build.pieces[1];
    let stamp = sculpt_solid::stamp::find(words.sculpt).expect("the build keeps its stamp alive");
    assert_eq!(source(&stamp), Some(Source::Text { font: PLAIN.to_owned(), words: "GOLEM".to_owned() }));
    assert_eq!((tool.shapes().names[1].as_str(), tool.shapes().build.stamps.len()), ("GOLEM", 1));
    assert!((words.half.x / words.half.z - stamp.aspect()).abs() < 1e-3 && stamp.aspect() > 2.0);
    // Across its middle there are letters, and gaps between them.
    let space = tool.space.clone();
    let crossings = |piece: &sculpt_solid::Piece| {
        let world = space.piece_to_world(piece);
        let row: Vec<bool> = (0..=400).map(|i| piece_distance(piece, space.to_build(world.position + Vec3::X * world.scale.x * (i as f32 / 400.0 - 0.5))) < 0.0).collect();
        row.windows(2).filter(|w| w[0] != w[1]).count()
    };
    assert!((space.piece_to_world(&words).scale.x - 2.0).abs() < 1e-3);
    assert!(crossings(&words) >= 8, "{} edges across GOLEM", crossings(&words));
    // The panel has the two tiles, and for the words their box and the fonts.
    tool.session.pick_one(Some(1));
    let ctx = egui::Context::default();
    sculpt_toolkit::theme::install(&ctx);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        bench.call(|cx| tool.panel(ui, cx));
    });
    let shown = format!("{:?}", output.shapes);
    for word in ["Text", "Picture", "GOLEM", "Plain"] {
        assert!(shown.contains(word), "the panel says {word}");
    }
    output.textures_delta.clear();
    // Other words: longer, the letters the size they were. The stamp they were is let go.
    let said = ok(bench.command(&mut tool, "set", &args([("shape", 2.into()), ("text", "GOLEM SCULPT".into())])));
    assert!(said.contains("\"text\": \"GOLEM SCULPT\"") && said.contains("\"font\": \"Plain\""), "{said}");
    let longer = tool.shapes().build.pieces[1];
    assert!(longer.half.z == words.half.z && longer.half.x > 1.8 * words.half.x, "{:?} then {:?}", words.half, longer.half);
    assert!(crossings(&longer) > crossings(&words));
    assert_eq!(tool.shapes().build.stamps.len(), 1);
    assert!(bench.undo(&mut tool));
    assert_eq!(tool.shapes().build.pieces[1], words, "one step back are the words it had");
    assert!(sculpt_solid::stamp::find(words.sculpt).is_some());
    // What cannot be: a font there is not, words on a box, a stamp of nothing, words and a picture.
    for (command, given, why) in [
        ("set", args([("shape", 2.into()), ("font", "Wingdongs".into())]), "Plain"),
        ("set", args([("shape", 1.into()), ("text", "No".into())]), "Only a Stamp"),
        ("add", args([("kind", "Stamp".into())]), "its text"),
        ("add", args([("kind", "Stamp".into()), ("text", "A".into()), ("picture", "a.png".into())]), "not both"),
        ("set", args([("shape", 2.into()), ("swap", true.into())]), "picture"),
    ] {
        match bench.command(&mut tool, command, &given) {
            Some(Err(said)) => assert!(said.contains(why), "{said}"),
            other => panic!("{given:?} was taken: {other:?}"),
        }
    }
    // A picture from a file, sunk into the plate: a dark bar on white.
    let path = library.join("Maker Mark.png");
    image::GrayImage::from_fn(200, 120, |x, y| image::Luma([if (40..160).contains(&x) && (40..80).contains(&y) { 0 } else { 255 }])).save(&path).unwrap();
    let said = ok(bench.command(
        &mut tool,
        "add",
        &args([("kind", "Stamp".into()), ("picture", path.to_str().unwrap().into()), ("mode", "Inset".into()), ("position", Saved::numbers(&[0.0, 0.2, 0.6])), ("size", 0.9f32.into())]),
    ));
    assert!(said.contains("\"picture\": \"Maker Mark\"") && said.contains("\"swap\": false") && said.contains("\"mode\": \"Inset\""), "{said}");
    let mark = tool.shapes().build.pieces[2];
    assert_eq!((tool.shapes().names[2].as_str(), tool.shapes().build.stamps.len()), ("Maker Mark", 2));
    assert!((mark.half.x / mark.half.z - 3.0).abs() < 0.2, "a bar three times as long as it is deep: {:?}", mark.half);
    assert_eq!(crossings(&mark), 2, "solid from one end to the other");
    // Swapped inside out there is nothing left of a bar that filled its frame.
    match bench.command(&mut tool, "set", &args([("shape", 3.into()), ("swap", true.into())])) {
        Some(Err(said)) => assert!(said.contains("whole frame"), "{said}"),
        other => panic!("a full frame was swapped: {other:?}"),
    }
    // The Text tile arms words, a click puts them on the plate, and the panel's box is ready to type in.
    bench.call(|cx| tool.tap_text(cx));
    assert_eq!((tool.armed, tool.armed_text()), (Some(Kind::Stamp), Some(true)));
    bench.hover(CENTRE);
    bench.frame(&mut tool);
    bench.click(&mut tool, CENTRE, Button::Left);
    bench.frame(&mut tool);
    let placed = *tool.shapes().build.pieces.last().unwrap();
    assert_eq!((tool.shapes().len(), placed.kind, tool.shapes().names[3].as_str()), (4, Kind::Stamp, "Text"));
    assert!(tool.armed.is_none() && tool.focus_words && tool.shapes().build.stamps.len() == 3);
    let placed_stamp = sculpt_solid::stamp::find(placed.sculpt).unwrap();
    assert!((placed.half.x / placed.half.z - placed_stamp.aspect()).abs() < 1e-3);
    // Typing in the box changes the words as the keys go down.
    tool.typing = (placed.sculpt, "Typed".to_owned());
    let typed = crate::stamps::text_stamp("Typed", PLAIN).unwrap();
    bench.call(|cx| tool.change_stamp(cx, 3, typed.clone(), false));
    assert_eq!(tool.shapes().build.pieces[3].sculpt, typed.key());
    assert!(tool.shapes().build.stamps.len() == 3 && tool.shapes().build.stamps.iter().any(|s| s.key() == typed.key()));
    // Saved as a part and put in again, the words come with their stamp.
    ok(bench.command(&mut tool, "save_part", &args([("part_name", "Lettered".into())])));
    let pieces = tool.shapes().build.pieces.clone();
    // Built into an object and read back from a file, they are the same shapes with their stamps.
    ok(bench.command(&mut tool, "done", &args([])));
    settle(&mut bench, &mut tool);
    let saved = bench.save_tool(&tool);
    let kept = saved.iter().flatten().next().expect("the object has its shapes");
    let back = crate::saved::from_saved(kept).expect("they read back");
    assert_eq!(back.shapes.build.pieces, pieces.iter().map(|p| p.sane()).collect::<Vec<_>>());
    assert_eq!(back.shapes.build.stamps.len(), 3);
    assert_eq!(back.shapes.build.stamps.iter().filter_map(|s| source(s)).filter(|s| matches!(s, Source::Text { .. })).count(), 2);
    // The object it made has letters standing on it: more of it than the plate alone.
    let part = crate::parts::load(&crate::parts::folder(Some(&library)).unwrap(), "Lettered").unwrap();
    assert_eq!((part.pieces.len(), part.stamps.len()), (4, 3));
    assert!(part.pieces.iter().filter(|p| p.kind == Kind::Stamp).all(|p| part.stamps.iter().any(|s| s.key() == p.sculpt)));
    let _ = std::fs::remove_dir_all(&library);
}

/// A ball of radius 1 at the origin, as a sculpt: an object called Head, selected.
fn head(bench: &mut Bench) -> ObjectId {
    let ball = sculpt_solid::Build::new().with(sculpt_solid::Piece::new(Kind::Ball).sized(Vec3::ONE)).mesh(0.06).unwrap();
    bench.add("Head", ball)
}

fn bits(p: Vec3) -> [u32; 3] {
    p.to_array().map(f32::to_bits)
}

/// A horn standing on the head's top and an eye socket cut into its front.
fn horn_and_eye(bench: &mut Bench, tool: &mut ShapesTool) {
    ok(bench.command(tool, "settings", &args([("fixed_edges", true.into()), ("detail", 200.0f32.into())])));
    ok(bench.command(
        tool,
        "add",
        &args([("kind", "Cone".into()), ("position", Saved::numbers(&[0.0, 1.1, 0.0])), ("size", Saved::numbers(&[0.4, 0.8, 0.4])), ("blend", 0.08f32.into()), ("join", "Fillet".into())]),
    ));
    ok(bench.command(
        tool,
        "add",
        &args([("kind", "Ball".into()), ("position", Saved::numbers(&[0.3, 0.2, 0.92])), ("size", 0.3f32.into()), ("mode", "Cut".into()), ("blend", 0.02f32.into())]),
    ));
}

/// Frames until the blend has landed.
fn settle_blend(bench: &mut Bench, tool: &mut ShapesTool) {
    for _ in 0..4000 {
        bench.frame(tool);
        if tool.blending_into().is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the blend never landed");
}

#[test]
fn shapes_blend_into_a_sculpt_which_keeps_the_rest_of_itself() {
    let mut bench = Bench::new();
    let head = head(&mut bench);
    let before = mesh_of(&mut bench, head);
    // Its lower part masked, as a sculptor leaves it.
    let mask: Vec<f32> = before.positions.iter().map(|p| if p.y < -0.5 { 1.0 } else { 0.0 }).collect();
    bench.call(|cx| cx.commit("Mask", vec![Command::Mask { object: head, mask }]));
    let mut tool = ShapesTool::new();
    bench.enter(&mut tool);
    bench.frame(&mut tool);
    assert_eq!(bench.call(|cx| tool.blend_choices(cx)), vec![(head, "Head".to_owned())]);
    assert!(bench.command(&mut tool, "blend_into", &args([("object", "Head".into())])).unwrap().is_err(), "no shape yet");
    horn_and_eye(&mut bench, &mut tool);
    assert!(bench.command(&mut tool, "blend_into", &args([("object", "Nobody".into())])).unwrap().is_err());
    let objects = bench.doc.objects().len();
    let steps = bench.doc.undo_steps();

    let text = ok(bench.command(&mut tool, "blend_into", &args([("object", "Head".into())])));
    assert!(text.contains("Blended 2 shapes into Head") && text.contains("exactly as they were"), "{text}");
    assert_eq!(bench.doc.undo_steps(), steps + 1, "one step of the scene's");
    assert_eq!(bench.doc.objects().len(), objects, "no object is made of the shapes");
    assert_eq!(bench.doc.active_info().unwrap().id, head);
    // The shapes are used up: a new, empty build.
    assert!(tool.shapes().is_empty() && tool.editing().is_none());

    // The head has its horn and its socket, and everything away from them is as it was, to the
    // bit, mask and all.
    let (after, masks) = bench.call(|cx| {
        let view = cx.scene().mesh(head).unwrap();
        (TriMesh::new(view.positions.to_vec(), view.indices.to_vec()), view.mask.to_vec())
    });
    assert!(sculpt_geom::EdgeCensus::of(&after).is_closed());
    assert!(after.positions.iter().any(|p| p.y > 1.45), "the horn stands on it");
    assert!(before.positions.iter().all(|p| p.y < 1.01));
    let there: std::collections::HashMap<[u32; 3], f32> = after.positions.iter().zip(&masks).map(|(p, m)| (bits(*p), *m)).collect();
    let away = |p: &&Vec3| p.y < 0.4 && p.z < 0.3;
    assert!(before.positions.iter().filter(away).count() > before.positions.len() / 3);
    for p in before.positions.iter().filter(away) {
        let mask = there.get(&bits(*p)).unwrap_or_else(|| panic!("the vertex at {p} is gone"));
        assert_eq!(*mask, if p.y < -0.5 { 1.0 } else { 0.0 }, "the mask at {p}");
    }
    assert!(after.triangle_count() > before.triangle_count());
    // Nothing is in the socket: the surface there is the cutter's.
    let socket = Vec3::new(0.3, 0.2, 0.92);
    assert!(after.positions.iter().all(|p| p.distance(socket) > 0.15 - 0.01));
    assert!(before.positions.iter().any(|p| p.distance(socket) < 0.1));

    // Putting the tool away now makes nothing.
    bench.leave(&mut tool);
    settle(&mut bench, &mut tool);
    assert_eq!(bench.doc.objects().len(), objects);
    bench.enter(&mut tool);
    bench.frame(&mut tool);

    // The scene's undo gives the head back as it was, and the shapes with it; its redo takes
    // them again.
    assert!(bench.undo(&mut tool));
    bench.frame(&mut tool);
    assert_eq!(mesh_of(&mut bench, head).positions, before.positions);
    assert_eq!(tool.shapes().len(), 2, "the shapes are back");
    assert!(tool.editing().is_none());
    assert!(bench.redo(&mut tool));
    bench.frame(&mut tool);
    assert_eq!(mesh_of(&mut bench, head).triangle_count(), after.triangle_count());
    assert!(tool.shapes().is_empty(), "and gone again");
    // Undone once more and changed, they blend again.
    assert!(bench.undo(&mut tool));
    bench.frame(&mut tool);
    ok(bench.command(&mut tool, "set", &args([("shape", 1.into()), ("size", Saved::numbers(&[0.4, 1.2, 0.4]))])));
    let text = ok(bench.command(&mut tool, "blend_into", &args([("object", "head".into())])));
    assert!(text.contains("Blended 2 shapes"), "{text}");
    // Taller than it was (the first horn ended at 1.5).
    assert!(mesh_of(&mut bench, head).positions.iter().any(|p| p.y > 1.58));
}

#[test]
fn a_blend_started_from_the_panel_lands_on_a_later_frame() {
    let mut bench = Bench::new();
    let head = head(&mut bench);
    let before = mesh_of(&mut bench, head).triangle_count();
    let mut tool = ShapesTool::new();
    bench.enter(&mut tool);
    bench.frame(&mut tool);
    horn_and_eye(&mut bench, &mut tool);
    bench.call(|cx| tool.start_blend(cx, head)).unwrap();
    assert_eq!(tool.blending_into(), Some("Head"));
    assert!(bench.call(|cx| tool.start_blend(cx, head)).is_err(), "one at a time");
    settle_blend(&mut bench, &mut tool);
    assert!(bench.status.as_ref().is_some_and(|(text, ok)| *ok && text.contains("Blended 2 shapes into Head")), "{:?}", bench.status);
    assert!(mesh_of(&mut bench, head).triangle_count() > before);
    assert!(tool.shapes().is_empty());

    // Shapes changed while they are being blended are not what was asked for: nothing lands.
    assert!(bench.undo(&mut tool));
    bench.frame(&mut tool);
    assert_eq!(tool.shapes().len(), 2);
    bench.call(|cx| tool.start_blend(cx, head)).unwrap();
    ok(bench.command(&mut tool, "set", &args([("shape", 1.into()), ("size", Saved::numbers(&[0.4, 1.2, 0.4]))])));
    settle_blend(&mut bench, &mut tool);
    assert!(bench.status.as_ref().is_some_and(|(text, ok)| !*ok && text.contains("changed while")), "{:?}", bench.status);
    assert_eq!(mesh_of(&mut bench, head).triangle_count(), before);
    assert_eq!(tool.shapes().len(), 2);
}

#[test]
fn what_cannot_be_blended_is_refused_and_nothing_changes() {
    let mut bench = Bench::new();
    let head = head(&mut bench);
    let before = mesh_of(&mut bench, head);
    // A box with a side missing, and an object that is hidden.
    let mut open = cube(0.5);
    open.indices.truncate(open.indices.len() - 3);
    open.positions.iter_mut().for_each(|p| p.x += 3.0);
    let open = bench.add("Open", open);
    let hidden = bench.add("Hidden", cube(0.5));
    bench.call(|cx| cx.commit("Hide", vec![Command::Show { object: hidden, visible: false }, Command::Select { object: head }]));
    let mut tool = ShapesTool::new();
    bench.enter(&mut tool);
    bench.frame(&mut tool);
    // The selected object first; a hidden one is not offered.
    assert_eq!(bench.call(|cx| tool.blend_choices(cx)), vec![(head, "Head".to_owned()), (open, "Open".to_owned())]);
    let steps = bench.doc.undo_steps();

    // A shape that touches nothing.
    ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("position", Saved::numbers(&[0.0, 5.0, 0.0])), ("size", 0.5f32.into())])));
    let error = bench.command(&mut tool, "blend_into", &args([("object", "Head".into())])).unwrap().unwrap_err();
    assert!(error.contains("No shape touches Head"), "{error}");
    // An object that is not closed.
    ok(bench.command(&mut tool, "set", &args([("shape", 1.into()), ("position", Saved::numbers(&[3.0, 0.5, 0.0]))])));
    let error = bench.command(&mut tool, "blend_into", &args([("object", "Open".into())])).unwrap().unwrap_err();
    assert!(error.contains("Open has open edges") && error.contains("Remesh"), "{error}");
    assert_eq!(bench.doc.undo_steps(), steps);
    assert_eq!(mesh_of(&mut bench, head).positions, before.positions);
    assert_eq!(tool.shapes().len(), 1, "the shape is still the tool's");
}

#[test]
fn shapes_that_were_an_object_blend_in_and_their_object_goes() {
    let (mut bench, mut tool) = bench();
    let ball = made_ball(&mut bench, &mut tool);
    let block = bench.add("Block", TriMesh::new(cube(0.9).positions.iter().map(|p| *p + Vec3::new(0.9, 0.0, 0.0)).collect(), cube(0.9).indices));
    bench.select(&[ball]);
    bench.enter(&mut tool);
    bench.frame(&mut tool);
    assert_eq!(tool.editing(), Some(ball));
    assert_eq!(bench.call(|cx| tool.blend_choices(cx)), vec![(block, "Block".to_owned())]);
    assert!(bench.call(|cx| tool.start_blend(cx, ball)).is_err(), "not into itself");
    let steps = bench.doc.undo_steps();
    let text = ok(bench.command(&mut tool, "blend_into", &args([("object", "Block".into())])));
    assert!(text.contains("Blended 1 shape into Block"), "{text}");
    assert_eq!(bench.doc.undo_steps(), steps + 1);
    // The ball is part of the block now, and no longer an object of its own.
    assert!(!bench.doc.objects().contains(&ball) && bench.doc.objects().contains(&block));
    let joined = mesh_of(&mut bench, block);
    assert!(sculpt_geom::EdgeCensus::of(&joined).is_closed());
    assert!(joined.positions.iter().any(|p| p.x < -0.4), "the ball's far side");
    assert!(joined.positions.iter().any(|p| p.x > 1.7), "the block's");
    bench.frame(&mut tool);
    assert!(tool.editing().is_none() && tool.shapes().is_empty());
    // One undo of the scene's brings both back, the ball with its shapes.
    assert!(bench.undo(&mut tool));
    bench.frame(&mut tool);
    assert!(bench.doc.objects().contains(&ball));
    assert_eq!(mesh_of(&mut bench, block).triangle_count(), 12);
    assert_eq!(tool.remembered(ball).map(|shapes| shapes.len()), Some(1));
}

#[test]
fn the_blend_demo_sets_shapes_on_the_main_object_and_blends_them_in() {
    let mut bench = Bench::new();
    let head = head(&mut bench);
    let before = mesh_of(&mut bench, head).triangle_count();
    let mut tool = ShapesTool::new();
    bench.enter(&mut tool);
    bench.frame(&mut tool);
    bench.call(|cx| tool.demo(cx, "blend"));
    assert!(tool.shapes().len() >= 6, "{} shapes", tool.shapes().len());
    assert_eq!(mesh_of(&mut bench, head).triangle_count(), before, "only roughed up so far");
    bench.call(|cx| tool.demo(cx, "blend+in"));
    assert!(bench.status.as_ref().is_some_and(|(text, ok)| *ok && text.contains("into Head") && text.contains("exactly as they were")), "{:?}", bench.status);
    assert!(tool.shapes().is_empty());
    let after = mesh_of(&mut bench, head);
    assert!(sculpt_geom::EdgeCensus::of(&after).is_closed());
    assert!(after.triangle_count() > before);
}

#[test]
fn a_sculpt_that_is_moved_turned_and_stretched_takes_the_shapes_where_they_stand() {
    fn volume(mesh: &TriMesh) -> f32 {
        mesh.indices.chunks_exact(3).map(|t| mesh.positions[t[0] as usize].dot(mesh.positions[t[1] as usize].cross(mesh.positions[t[2] as usize])) / 6.0).sum()
    }
    // Stretched unevenly, and the second time seen through a mirror as well.
    for flip in [1.0f32, -1.0] {
        let mut bench = Bench::new();
        let head = head(&mut bench);
        let before = mesh_of(&mut bench, head);
        let placement = Placement { position: Vec3::new(0.3, -0.2, 0.1), rotation: Quat::from_rotation_z(0.4) * Quat::from_rotation_x(-0.3), scale: Vec3::new(1.2 * flip, 0.8, 1.0) };
        bench.call(|cx| cx.commit("Place", vec![Command::Place { object: head, placement }]));
        let matrix = bench.call(|cx| cx.scene().info(head).unwrap().matrix());
        let mut tool = ShapesTool::new();
        bench.enter(&mut tool);
        bench.frame(&mut tool);
        // A knob on the point of the world where the head's own top now is.
        let (top, middle) = (matrix.transform_point3(Vec3::Y), matrix.transform_point3(Vec3::ZERO));
        ok(bench.command(&mut tool, "settings", &args([("fixed_edges", true.into()), ("detail", 200.0f32.into())])));
        ok(bench.command(&mut tool, "add", &args([("kind", "Ball".into()), ("position", Saved::numbers(&top.to_array())), ("size", 0.5f32.into()), ("blend", 0.05f32.into())])));
        let text = ok(bench.command(&mut tool, "blend_into", &args([("object", "Head".into())])));
        assert!(text.contains("exactly as they were"), "{text}");
        let after = mesh_of(&mut bench, head);
        assert!(sculpt_geom::EdgeCensus::of(&after).is_closed());
        // Wound the way it was, and the larger by the knob.
        assert!(volume(&before) > 0.0 && volume(&after) > volume(&before) * 1.005, "{} then {}", volume(&before), volume(&after));
        // Its lower half is there to the bit, in its own space.
        let there: std::collections::HashSet<[u32; 3]> = after.positions.iter().map(|p| bits(*p)).collect();
        assert!(before.positions.iter().filter(|p| p.y < 0.0).all(|p| there.contains(&bits(*p))));
        // And the knob is where it was put: its far end, in the world.
        let end = top + (top - middle).normalize() * 0.25;
        let nearest = after.positions.iter().map(|&p| matrix.transform_point3(p).distance(end)).fold(f32::INFINITY, f32::min);
        assert!(nearest < 0.04, "the knob's end is {nearest} from where it should be (flip {flip})");
    }
}

// ---------------------------------------------------------------------------- bend

/// A long plate with a post standing at one end of it and a stud on it, as the group Strip:
/// shapes 1 to 3, or with a `floor` under them 2 to 4.
fn strip(bench: &mut Bench, tool: &mut ShapesTool, floor: bool) {
    let shape = |kind: &str, name: &str, at: [f32; 3], size: [f32; 3]| {
        args([("kind", kind.into()), ("shape_name", name.into()), ("position", Saved::numbers(&at)), ("size", Saved::numbers(&size)), ("blend", 0.0f32.into())])
    };
    if floor {
        ok(bench.command(tool, "add", &shape("Box", "Floor", [0.0, -2.0, 0.0], [6.0, 0.2, 3.0])));
    }
    ok(bench.command(tool, "add", &shape("Box", "Plate", [0.0, 0.0, 0.0], [4.0, 0.2, 1.0])));
    ok(bench.command(tool, "add", &shape("Box", "Post", [-1.8, 0.4, 0.0], [0.2, 0.6, 0.2])));
    ok(bench.command(tool, "add", &shape("Cylinder", "Stud", [1.0, 0.2, 0.0], [0.3, 0.2, 0.3])));
    let first = if floor { 2 } else { 1 };
    let shapes = Saved::List((first..first + 3).map(Saved::from).collect());
    ok(bench.command(tool, "group", &args([("shapes", shapes), ("group_name", "Strip".into()), ("blend", 0.0f32.into())])));
}

/// What bends the first group.
fn strip_warp(tool: &ShapesTool) -> sculpt_solid::Warp {
    let id = tool.shapes().build.groups[0].id;
    sculpt_solid::Warp::of_group(&tool.shapes().build, id).expect("the group is bent")
}

/// Where a shape of the first group is seen in the world, turned as the bend turns it.
fn seen(tool: &ShapesTool, index: usize) -> Placement {
    tool.space.piece_to_world(&crate::bend::seen(&tool.shapes().build.pieces[index], &strip_warp(tool), true))
}

#[test]
fn a_group_bends_twists_and_tapers_through_the_commands_the_panel_and_a_file() {
    use sculpt_solid::Deform;
    let (mut bench, mut tool) = bench();
    strip(&mut bench, &mut tool, false);
    let flat = tool.shapes().clone();
    assert!(solid_at(&tool, Vec3::new(1.95, 0.0, 0.0)));
    let said = ok(bench.command(&mut tool, "set_group", &args([("group", "Strip".into()), ("bend", 90.0f32.into())])));
    assert!(said.contains("\"bend\": 90") && said.contains("\"bend_along\": \"X\"") && said.contains("\"bend_toward\": \"Y\""), "{said}");
    assert_eq!(tool.shapes().build.groups[0].deform, Deform { bend: 90.0, ..Deform::default() }, "the axes are left to suit the group");
    // The shapes are kept as they were made; what they make is curled up at its ends, about the
    // middle of the plate, which stays.
    assert_eq!(tool.shapes().build.pieces, flat.build.pieces);
    let warp = strip_warp(&tool);
    assert!((warp.bend() - 90.0).abs() < 1e-3);
    let end = tool.space.to_world(warp.forward(tool.space.to_build(Vec3::new(1.95, 0.0, 0.0))));
    assert!(end.y > 0.5, "{end}");
    // A shape of it says where it is seen, beside where it was made.
    let said = ok(bench.command(&mut tool, "list", &args([])));
    let stud = tool.space.to_world(warp.forward(tool.shapes().build.pieces[2].position));
    assert!((stud - Vec3::new(0.898, 0.379, 0.0)).length() < 2e-3, "{stud}");
    assert!(said.contains("\"position\": [1, 0.2, 0]") && said.contains("\"seen_at\": [0.89") && !said.contains("\"seen_at\": null"), "{said}");
    assert!(solid_at(&tool, end) && !solid_at(&tool, Vec3::new(1.95, 0.0, 0.0)) && solid_at(&tool, Vec3::ZERO));

    // A twist and a taper with it; a setting that is left out stays.
    let more = args([("group", 1.into()), ("twist", 180.0f32.into()), ("taper", (-0.5f32).into()), ("bend_along", "x".into()), ("bend_toward", "Z".into())]);
    let said = ok(bench.command(&mut tool, "set_group", &more));
    assert!(said.contains("\"bend\": 90") && said.contains("\"twist\": 180") && said.contains("\"taper\": -0.5") && said.contains("\"bend_toward\": \"Z\""), "{said}");
    let both = Deform { along: 0, toward: 2, bend: 90.0, twist: 180.0, taper: -0.5 };
    assert_eq!(tool.shapes().build.groups[0].deform, both);
    // Too much is brought into range; nonsense is refused, and nothing changes.
    let far = args([("group", 1.into()), ("bend", 900.0f32.into()), ("twist", (-9000.0f32).into()), ("taper", 5.0f32.into()), ("bend_toward", "Auto".into())]);
    ok(bench.command(&mut tool, "set_group", &far));
    assert_eq!(tool.shapes().build.groups[0].deform, Deform { along: 0, toward: 3, bend: 360.0, twist: -1440.0, taper: 0.9 });
    let before = tool.shapes().clone();
    for bad in [("bend_along", Saved::from("W")), ("bend", "far".into()), ("twist", f32::NAN.into())] {
        let name = bad.0;
        assert!(matches!(bench.command(&mut tool, "set_group", &args([("group", 1.into()), bad])), Some(Err(_))), "{name}");
    }
    assert_eq!(*tool.shapes(), before);
    assert!(bench.undo(&mut tool), "each command is a step");
    assert_eq!(tool.shapes().build.groups[0].deform, both);

    // The panel: a group's card has the rows, and the first change there fixes the axes it found.
    let straight = args([("group", 1.into()), ("bend", 0.0f32.into()), ("twist", 0.0f32.into()), ("taper", 0.0f32.into()), ("bend_along", "Auto".into()), ("bend_toward", "Auto".into())]);
    ok(bench.command(&mut tool, "set_group", &straight));
    assert_eq!((tool.shapes().build.groups[0].deform, &tool.shapes().build.pieces), (Deform::default(), &flat.build.pieces));
    ok(bench.command(&mut tool, "select", &args([("group", 1.into())])));
    let ctx = egui::Context::default();
    sculpt_toolkit::theme::install(&ctx);
    let words = |bench: &mut Bench, tool: &mut ShapesTool| {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| bench.call(|cx| tool.panel(ui, cx)));
        output.textures_delta.clear();
        format!("{:?}", output.shapes)
    };
    let drawn = words(&mut bench, &mut tool);
    assert!(drawn.contains("Bend, Twist, Taper") && drawn.contains("its first shape, Plate") && !drawn.contains("Straighten"), "a straight group has the rows");
    bench.call(|cx| tool.bend_to(cx, false, 1, |deform| deform.bend = 120.0));
    assert_eq!(tool.shapes().build.groups[0].deform, Deform { along: 0, toward: 1, bend: 120.0, twist: 0.0, taper: 0.0 });
    let drawn = words(&mut bench, &mut tool);
    assert!(drawn.contains("Straighten") && drawn.contains("Towards") && drawn.contains("120") && !drawn.contains("too thick"), "bent, it can be straightened");
    // A block as thick as it is long stops short of a ring, and the panel says how far it got.
    ok(bench.command(&mut tool, "add", &args([("kind", "Box".into()), ("position", Saved::numbers(&[0.0, 3.0, 0.0])), ("size", Saved::numbers(&[1.0, 0.8, 0.8]))])));
    let said = ok(bench.command(&mut tool, "group", &args([("shapes", Saved::List(vec![4.into()])), ("group_name", "Block".into()), ("bend", 360.0f32.into())])));
    assert!(said.contains("\"bend\": 360") && said.contains("\"bend_reached\": "), "{said}");
    let block = tool.shapes().build.groups[1].id;
    let reached = sculpt_solid::Warp::of_group(&tool.shapes().build, block).unwrap().bend();
    assert!((60.0..200.0).contains(&reached), "{reached}");
    let drawn = words(&mut bench, &mut tool);
    assert!(drawn.contains("too thick") && drawn.contains(&format!("{reached:.0}")), "the card of the block says where it stopped");

    // Built into an object and read back from a file, the groups are bent as they were.
    ok(bench.command(&mut tool, "done", &args([])));
    settle(&mut bench, &mut tool);
    let object = bench.doc.active_info().expect("the object was made").id;
    let top = mesh_of(&mut bench, object).positions.iter().fold(f32::MIN, |top, p| top.max(p.y));
    assert!(top > 3.0, "the object is the bent build: {top}");
    let saved = bench.save_tool(&tool);
    let kept = saved.iter().flatten().next().expect("the object has its shapes");
    let back = crate::saved::from_saved(kept).expect("they read back");
    assert_eq!(back.shapes.build.groups[0].deform, Deform { along: 0, toward: 1, bend: 120.0, twist: 0.0, taper: 0.0 });
    assert_eq!(back.shapes.build.groups[1].deform, Deform { bend: 360.0, ..Deform::default() });
    // A file from before groups could be bent reads as straight.
    let (old, _) = crate::saved::groups_from_saved(Some(&Saved::List(vec![Saved::fields([("id", 1.into())])])));
    assert_eq!(old[0].deform, Deform::default());
}

#[test]
fn a_shape_of_a_bent_group_is_handled_where_it_is_seen() {
    let (mut bench, mut tool) = bench();
    strip(&mut bench, &mut tool, false);
    ok(bench.command(&mut tool, "set_group", &args([("group", 1.into()), ("bend", 120.0f32.into())])));
    // The stud picked on its own: the gizmo is on it where it is seen, turned as the bend turns it.
    ok(bench.command(&mut tool, "select", &args([("shape", 3.into())])));
    bench.frame(&mut tool);
    let target = tool.gizmo().expect("the stud has the gizmo").placement;
    let kept = tool.space.piece_to_world(&tool.shapes().build.pieces[2]);
    assert!(target.position.distance(seen(&tool, 2).position) < 1e-4 && target.position.distance(kept.position) > 0.1, "{target:?}");
    assert!(target.rotation.angle_between(seen(&tool, 2).rotation) < 1e-4 && target.rotation.angle_between(kept.rotation) > 0.2);
    assert!(tool.pull_index().is_none(), "its sides are not where they are kept: no dots to pull");

    // Put somewhere else on the curve by the gizmo, and turned, it is seen where the gizmo put it.
    let before = tool.shapes().clone();
    let spot = strip_warp(&tool).forward(before.build.pieces[2].position + Vec3::new(-0.7, 0.0, 0.2));
    let to = Placement { position: tool.space.to_world(spot), rotation: Quat::from_rotation_y(0.3) * target.rotation, scale: target.scale };
    assert!(bench.gizmo(&mut tool, to));
    let now = seen(&tool, 2);
    assert!(now.position.distance(to.position) < 1e-3 && now.rotation.angle_between(to.rotation) < 1e-3, "{now:?} for {to:?}");
    assert!((now.scale - to.scale).length() < 1e-4);
    assert_eq!(tool.shapes().build.pieces[..2], before.build.pieces[..2], "the others stayed");
    assert!(bench.undo(&mut tool), "one step");
    assert_eq!(*tool.shapes(), before);

    // Dragged in the view on its own, it follows the pointer along the curve.
    let from = seen(&tool, 2).position;
    let goal = tool.space.to_world(strip_warp(&tool).forward(before.build.pieces[2].position + Vec3::new(0.4, 0.0, 0.0)));
    bench.drag(&mut tool, bench.px(from), bench.px(goal));
    assert_eq!(tool.selected(), Some(2));
    assert!(seen(&tool, 2).position.distance(goal) < 0.03, "{} for {goal}", seen(&tool, 2).position);
    assert!(bench.undo(&mut tool));

    // The whole group: the gizmo is on its first shape, standing as the group was made, and
    // carries the group as one thing, bend and all.
    ok(bench.command(&mut tool, "select", &args([("group", 1.into())])));
    bench.frame(&mut tool);
    let target = tool.gizmo().expect("the group has the gizmo").placement;
    let lead = tool.space.piece_to_world(&tool.shapes().build.pieces[0]);
    assert!(target.position.distance(lead.position) < 1e-4 && target.rotation.angle_between(lead.rotation) < 1e-4, "the middle of the first shape stays put in a bend");
    let was: Vec<Vec3> = (0..3).map(|i| seen(&tool, i).position).collect();
    let turn = Quat::from_rotation_z(0.6);
    let to = Placement { position: target.position + Vec3::new(0.3, 0.2, 1.0), rotation: turn * target.rotation, scale: target.scale };
    assert!(bench.gizmo(&mut tool, to));
    for (i, was) in was.iter().enumerate() {
        let (now, rigid) = (seen(&tool, i).position, to.position + turn * (*was - target.position));
        assert!(now.distance(rigid) < 1e-3, "shape {}: {now} for {rigid}", i + 1);
    }
    assert_eq!(tool.shapes().build.groups[0].deform.bend, 120.0);

    // Straight again, a shape of the group has its dots back.
    ok(bench.command(&mut tool, "set_group", &args([("group", 1.into()), ("bend", 0.0f32.into())])));
    ok(bench.command(&mut tool, "select", &args([("shape", 3.into())])));
    assert_eq!(tool.pull_index(), Some(2));
}

#[test]
fn a_bent_group_is_copied_set_down_and_taken_apart_as_it_is_seen() {
    let (mut bench, mut tool) = bench();
    strip(&mut bench, &mut tool, true);
    ok(bench.command(&mut tool, "set_group", &args([("group", 1.into()), ("bend", (-120.0f32).into())])));
    let id = tool.shapes().build.groups[0].id;
    // Bent the other way its ends curl down: the lowest of it is the plate's bottom edge at an end.
    let low = |tool: &ShapesTool| {
        let plate = tool.shapes().build.pieces[1];
        tool.space.to_world(strip_warp(tool).forward(plate.position + Vec3::new(2.0, -0.1, 0.0))).y
    };
    assert!((low(&tool) + 1.005).abs() < 0.01, "{}", low(&tool));

    // S sets the whole of it down as it is seen: the ends come to rest on the floor, long before
    // the plate as it was made would.
    ok(bench.command(&mut tool, "select", &args([("group", 1.into())])));
    let plate = tool.shapes().build.pieces[1].position;
    assert!(bench.key(&mut tool, Key::S));
    assert!((low(&tool) + 1.9).abs() < 0.02, "the ends rest on the floor: {}", low(&tool));
    let went = tool.shapes().build.pieces[1].position - plate;
    assert!((went.y + 0.895).abs() < 0.02 && went.x.abs() + went.z.abs() < 1e-5, "{went}");
    assert!(bench.undo(&mut tool));

    // C copies it, bend and all.
    assert!(bench.key(&mut tool, Key::C));
    let copy = tool.session.picked_group().expect("the copy is picked whole");
    assert_ne!(copy, id);
    assert_eq!(tool.shapes().build.group(copy).unwrap().deform, tool.shapes().build.group(id).unwrap().deform);
    assert!(sculpt_solid::Warp::of_group(&tool.shapes().build, copy).is_some());
    assert!(bench.undo(&mut tool));

    // A click on the stud where it is seen picks its group, and a second click the stud.
    ok(bench.command(&mut tool, "select", &args([("shape", 0.into())])));
    let stud = seen(&tool, 3).position;
    let kept = tool.space.to_world(tool.shapes().build.pieces[3].position);
    assert!(stud.distance(kept) > 0.2);
    bench.click(&mut tool, bench.px(stud + Vec3::new(0.0, 0.0, 0.1)), Button::Left);
    assert_eq!(tool.session.picked_group(), Some(id));
    bench.click(&mut tool, bench.px(stud + Vec3::new(0.0, 0.0, 0.1)), Button::Left);
    assert_eq!((tool.selected(), tool.session.picked_group()), (Some(3), None));

    // Taken out of the group, the stud stays where it was seen, turned as it was.
    let was = seen(&tool, 3);
    ok(bench.call(|cx| Some(tool.take_out_selected(cx))));
    let out = tool.selected().expect("it is still picked");
    let now = tool.space.piece_to_world(&tool.shapes().build.pieces[out]);
    assert_eq!(tool.shapes().build.pieces[out].group, 0);
    assert!(now.position.distance(was.position) < 1e-4 && now.rotation.angle_between(was.rotation) < 1e-4);
    // And put back into it with G, it is seen where it stood.
    ok(bench.command(&mut tool, "select", &args([("shape", "Stud".into()), ("also", Saved::List(vec!["Post".into()]))])));
    ok(bench.call(|cx| Some(tool.group_selected(cx))));
    assert_eq!(tool.session.picked_group(), Some(id));
    let back = tool.shapes().names.iter().position(|name| name == "Stud").unwrap();
    assert_eq!(tool.shapes().build.pieces[back].group, id);
    let again = seen(&tool, back);
    assert!(again.position.distance(was.position) < 1e-3 && again.rotation.angle_between(was.rotation) < 1e-3, "{again:?} for {was:?}");

    // Taken apart, the group's shapes are as they were made, and that is what is said.
    let said = ok(bench.call(|cx| Some(tool.ungroup_picked(cx))));
    assert!(tool.shapes().build.groups.is_empty());
    assert!(said.contains("straight again"), "{said}");
}

#[test]
fn the_bend_demo_bends_a_plate_a_ring_a_bar_a_rope_and_a_horn() {
    let (mut bench, mut tool) = bench();
    bench.call(|cx| crate::demo::demo(&mut tool, cx, "bend"));
    let shapes = tool.shapes();
    let names: Vec<&str> = shapes.build.groups.iter().map(|group| shapes.group_name(group.id)).collect();
    assert_eq!(names, ["Curved Plate", "Ring", "Twisted Bar", "Rope", "Horn"]);
    assert!(shapes.build.groups.iter().all(|group| group.deform.is_on()));
    assert_eq!(tool.session.picked_group(), Some(shapes.build.groups[0].id));
    // Nothing was held back: each bends, twists and tapers as far as it was asked to.
    for group in &shapes.build.groups {
        let warp = sculpt_solid::Warp::of_group(&shapes.build, group.id).expect("it is bent");
        let (asked, name) = (group.deform, shapes.group_name(group.id));
        assert!((warp.bend() - asked.bend).abs() < 0.5 && (warp.twist() - asked.twist).abs() < 0.5 && (warp.taper() - asked.taper).abs() < 0.005, "{name}");
    }
    // It builds, as one closed object.
    ok(bench.command(&mut tool, "settings", &args([("detail", 150.0f32.into())])));
    ok(bench.command(&mut tool, "done", &args([])));
    settle(&mut bench, &mut tool);
    let object = bench.doc.active_info().expect("the object was made").id;
    let mesh = mesh_of(&mut bench, object);
    assert!(mesh.indices.len() > 3000 && sculpt_geom::EdgeCensus::of(&mesh).is_closed(), "{} triangles", mesh.indices.len() / 3);
}
