//! What an agent can do with the Array tool by command alone: make an array, give its path in world
//! coordinates, set every control by name, read where the copies are, and make them real, down to a
//! row of rivets.

use glam::Vec3;
use sculpt_toolkit::testing::{Bench, cube};
use sculpt_toolkit::{ObjectId, Saved, Scene, Tool};

use crate::testing::uv_sphere;
use crate::{ArrayKind, ArrayTool};

fn up(name: &str, radius: f32) -> (Bench, ArrayTool, ObjectId) {
    let mut bench = Bench::new();
    let object = bench.add(name, uv_sphere(6, 12, radius));
    let mut tool = ArrayTool::default();
    bench.enter(&mut tool);
    (bench, tool, object)
}

fn run<const N: usize>(bench: &mut Bench, tool: &mut ArrayTool, name: &str, fields: [(&str, Saved); N]) -> Result<String, String> {
    bench.command(tool, name, &Saved::fields(fields)).unwrap_or_else(|| panic!("the tool has no command {name}"))
}

fn world(points: &[[f32; 3]]) -> Saved {
    Saved::List(points.iter().map(|p| Saved::numbers(p)).collect())
}

/// Where each copy is in the world, as the tool lays them out.
fn copy_positions(bench: &Bench, tool: &ArrayTool, object: ObjectId) -> Vec<Vec3> {
    let info = bench.doc.info(object).unwrap();
    let pose = crate::tool::pose_of(info.placement);
    tool.arrays.get(object).unwrap().layout.iter().map(|p| p.apply(&pose).position).collect()
}

#[test]
fn every_command_listed_is_answered_and_no_other() {
    let (mut bench, mut tool, _) = up("Ball", 0.2);
    let offered = tool.commands();
    assert_eq!(offered.len(), 12);
    for command in offered {
        assert!(command.about.ends_with('.'), "{}", command.name);
        assert!(bench.command(&mut tool, command.name, &Saved::Null).is_some(), "{}", command.name);
    }
    assert!(bench.command(&mut tool, "no_such_command", &Saved::Null).is_none());
    // With no array, the words say how to make one.
    assert!(run(&mut bench, &mut tool, "settings", []).unwrap_err().contains("make one first"));
}

/// The job this was built for: a small sphere copied along a line nine times, by commands alone,
/// each copy where it should be, then made into objects of their own.
#[test]
fn a_row_of_rivets_is_laid_by_commands_alone() {
    let (mut bench, mut tool, rivet) = up("Rivet", 0.05);
    let said = run(&mut bench, &mut tool, "path", [("world_path", world(&[[-1.0, 0.2, 0.0], [1.0, 0.2, 0.0]]))]).unwrap();
    assert!(said.contains("along a line of 2 points") && said.contains("\"kind\": \"Line\""), "{said}");
    // The object went to the path's start, as dragging the square start point takes it.
    assert_eq!(bench.doc.info(rivet).unwrap().placement.position, Vec3::new(-1.0, 0.2, 0.0));
    let read = run(&mut bench, &mut tool, "settings", [("count", 9.into()), ("follow", false.into())]).unwrap();
    assert!(read.contains("\"count\": 9") && read.contains("\"path\": [[-1, 0.2, 0], [1, 0.2, 0]]"), "{read}");
    let at = copy_positions(&bench, &tool, rivet);
    assert_eq!(at.len(), 9);
    for (i, p) in at.iter().enumerate() {
        let want = Vec3::new(-1.0 + 0.25 * i as f32, 0.2, 0.0);
        assert!(p.distance(want) < 1e-4, "copy {i} at {p}, not {want}");
    }
    let listed = run(&mut bench, &mut tool, "copies", []).unwrap();
    assert!(listed.contains("\"copy\": 8, \"position\": [1, 0.2, 0]"), "{listed}");

    // Real objects: the eight copies, named after it and where the copies were.
    let said = run(&mut bench, &mut tool, "make_real", [("as", "Separate Objects".into())]).unwrap();
    assert!(said.starts_with("Applied: 9 separate objects"), "{said}");
    let ids = bench.doc.objects();
    assert_eq!(ids.len(), 9);
    for (i, &id) in ids.iter().enumerate().skip(1) {
        let info = bench.doc.info(id).unwrap();
        assert_eq!(info.name, format!("Rivet {}", i + 1));
        assert!(info.placement.position.distance(Vec3::new(-1.0 + 0.25 * i as f32, 0.2, 0.0)) < 1e-4, "{:?}", info.placement);
    }
    assert!(!tool.has_array(rivet));
    assert!(bench.finished, "put away, as by hand");
    // One step of the scene's gives the live array back.
    assert!(bench.undo(&mut tool));
    bench.frame(&mut tool);
    assert_eq!(bench.doc.objects().len(), 1);
    assert!(tool.has_array(rivet));
}

#[test]
fn a_path_can_keep_the_object_and_a_spacing_keeps_its_gap() {
    let (mut bench, mut tool, ball) = up("Ball", 0.05);
    let path = world(&[[0.5, 0.5, 0.0], [1.5, 0.5, 0.0], [1.5, 1.5, 0.0]]);
    let said = run(&mut bench, &mut tool, "path", [("world_path", path), ("keep_object", true.into())]).unwrap();
    assert!(said.contains("\"kind\": \"Curve\""), "{said}");
    assert_eq!(bench.doc.info(ball).unwrap().placement.position, Vec3::ZERO, "it stays");
    let state = tool.state(ball);
    assert_eq!(state.points, vec![Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0)], "the path starts at it");

    // A gap of its own: neighbours 0.1 apart along the path, whatever the count.
    let read = run(&mut bench, &mut tool, "settings", [("count", 4.into()), ("spacing", 0.1.into())]).unwrap();
    assert!(read.contains("\"spacing\": 0.1"), "{read}");
    let at = copy_positions(&bench, &tool, ball);
    for w in at.windows(2) {
        assert!((w[0].distance(w[1]) - 0.1).abs() < 2e-3, "{at:?}");
    }
    // Back to filling the path, and the curve closed into a loop.
    run(&mut bench, &mut tool, "settings", [("spacing", 0.into()), ("closed", true.into())]).unwrap();
    assert!(tool.state(ball).settings.closed);
    assert_eq!(tool.state(ball).settings.spacing, 0.0);
    // Wrong words, and nothing set.
    assert!(run(&mut bench, &mut tool, "settings", [("sweep", 90.into()), ("count", 7.into())]).unwrap_err().contains("circle's setting"));
    assert_eq!(tool.state(ball).settings.count, 4);
    assert!(run(&mut bench, &mut tool, "path", [("world_path", world(&[[0.0, 0.0, 0.0]]))]).unwrap_err().contains("two points"));
    let three = world(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
    assert!(run(&mut bench, &mut tool, "path", [("world_path", three), ("kind", "Line".into())]).unwrap_err().contains("exactly two"));
}

#[test]
fn every_setting_is_one_step_of_the_tools_own() {
    let (mut bench, mut tool, ball) = up("Ball", 0.1);
    run(&mut bench, &mut tool, "make", [("kind", "line".into())]).unwrap();
    assert_eq!(tool.state(ball).settings.kind, ArrayKind::Line);
    let read = run(&mut bench, &mut tool, "settings", [
        ("count", 7.into()),
        ("end_size", 0.5.into()),
        ("middle_size", 1.5.into()),
        ("follow", false.into()),
        ("space_by_size", false.into()),
        ("collapse_on_drop", false.into()),
    ])
    .unwrap();
    let s = tool.state(ball).settings;
    assert_eq!((s.count, s.end_scale, s.mid_scale, s.follow, s.space_by_size), (7, 0.5, 1.5, false, false));
    assert!(tool.keep_dropped_points);
    assert!(read.contains("\"collapse_on_drop\": false") && read.contains("\"end_size\": 0.5"), "{read}");
    // Out of range comes in as the panel's ranges do.
    run(&mut bench, &mut tool, "settings", [("count", 1000.into()), ("end_size", 99.into())]).unwrap();
    assert_eq!((tool.state(ball).settings.count, tool.state(ball).settings.end_scale), (100, 4.0));
    // Each call was one step.
    run(&mut bench, &mut tool, "undo", []).unwrap();
    assert_eq!(tool.state(ball).settings.count, 7);
    run(&mut bench, &mut tool, "undo", [("redo", true.into())]).unwrap();
    assert_eq!(tool.state(ball).settings.count, 100);
    run(&mut bench, &mut tool, "undo", []).unwrap();
    run(&mut bench, &mut tool, "undo", []).unwrap();
    assert_eq!(tool.state(ball).settings.count, 5);
}

#[test]
fn a_circle_has_its_centre_axis_and_sweep() {
    let (mut bench, mut tool, ball) = up("Ball", 0.1);
    run(&mut bench, &mut tool, "make", [("kind", "Circle".into())]).unwrap();
    let read = run(&mut bench, &mut tool, "settings", [
        ("centre", Saved::numbers(&[0.0, -1.0, 0.0])),
        ("axis", "z".into()),
        ("sweep", 180.into()),
        ("other_way", true.into()),
    ])
    .unwrap();
    let state = tool.state(ball);
    assert_eq!((state.settings.axis, state.settings.sweep), (2, -180.0));
    assert_eq!(state.points[1], Vec3::new(0.0, -1.0, 0.0));
    assert!(read.contains("\"centre\": [0, -1, 0]") && read.contains("\"other_way\": true") && read.contains("\"sweep\": 180"), "{read}");
    // Every copy is as far from the centre as the object is.
    for p in copy_positions(&bench, &tool, ball) {
        assert!((p.distance(Vec3::new(0.0, -1.0, 0.0)) - 1.0).abs() < 1e-4, "{p}");
    }
    assert!(run(&mut bench, &mut tool, "settings", [("spacing", 1.into())]).unwrap_err().contains("a line's or a curve's"));
    assert!(run(&mut bench, &mut tool, "settings", [("axis", "W".into())]).unwrap_err().contains("X, Y or Z"));
}

#[test]
fn points_are_moved_and_deleted_by_number_and_point_0_carries_the_object() {
    let (mut bench, mut tool, ball) = up("Ball", 0.05);
    run(&mut bench, &mut tool, "path", [("world_path", world(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]]))]).unwrap();
    run(&mut bench, &mut tool, "move_point", [("point", 2.into()), ("to", Saved::numbers(&[2.0, 1.0, 0.0]))]).unwrap();
    assert_eq!(tool.state(ball).points[2], Vec3::new(2.0, 1.0, 0.0));
    // The start point moves the object, and the whole array with it, as dragging the square does.
    run(&mut bench, &mut tool, "move_point", [("point", 0.into()), ("to", Saved::numbers(&[0.0, 0.5, 0.0]))]).unwrap();
    assert_eq!(bench.doc.info(ball).unwrap().placement.position, Vec3::new(0.0, 0.5, 0.0));
    let read = run(&mut bench, &mut tool, "settings", []).unwrap();
    assert!(read.contains("\"path\": [[0, 0.5, 0], [1, 0.5, 0], [2, 1.5, 0]]"), "{read}");
    run(&mut bench, &mut tool, "delete_point", [("point", 1.into())]).unwrap();
    assert_eq!(tool.state(ball).points.len(), 2);
    let refused = run(&mut bench, &mut tool, "delete_point", [("point", 1.into())]).unwrap_err();
    assert!(refused.contains("at least an end point"), "{refused}");
    assert!(run(&mut bench, &mut tool, "delete_point", [("point", 0.into())]).unwrap_err().contains("the object itself"));
    assert!(run(&mut bench, &mut tool, "move_point", [("point", 9.into()), ("to", Saved::numbers(&[0.0, 0.0, 0.0]))]).unwrap_err().contains("not there"));
}

#[test]
fn a_curve_is_drawn_through_the_camera_and_one_object_joins_the_copies() {
    let (mut bench, mut tool, ball) = up("Ball", 0.05);
    let arc: Vec<[f32; 3]> = (0..=8).map(|i| {
        let a = i as f32 / 8.0 * std::f32::consts::PI;
        [1.0 - a.cos(), a.sin(), 0.0]
    }).collect();
    let said = run(&mut bench, &mut tool, "draw", [("world_points", world(&arc))]).unwrap();
    assert!(said.contains("along a curve") && said.contains("\"kind\": \"Curve\""), "{said}");
    let state = tool.state(ball);
    assert_eq!(state.points[0], Vec3::ZERO, "it starts on the object");
    assert!(state.points.iter().any(|p| p.y > 0.9), "{:?}", state.points);
    // Too short a stroke is refused, and nothing changes.
    let short = world(&[[0.0, 0.0, 0.0], [0.01, 0.0, 0.0], [0.02, 0.0, 0.0]]);
    assert!(run(&mut bench, &mut tool, "draw", [("world_points", short)]).unwrap_err().contains("Nothing changed"));
    assert_eq!(tool.state(ball), state);

    let count = state.settings.count as usize;
    let triangles = bench.doc.mesh(ball).unwrap().triangle_count();
    let said = run(&mut bench, &mut tool, "make_real", [("as", "one".into())]).unwrap();
    assert!(said.starts_with(&format!("Applied: {count} copies are now one object")), "{said}");
    assert_eq!(bench.doc.mesh(ball).unwrap().triangle_count(), triangles * count);
    assert_eq!(bench.doc.objects().len(), 1);
}

#[test]
fn mirror_copies_back_remove_and_list() {
    let mut bench = Bench::new();
    let block = bench.add("Block", cube(0.1));
    let mut tool = ArrayTool::default();
    bench.enter(&mut tool);
    run(&mut bench, &mut tool, "path", [("world_path", world(&[[0.5, 0.0, 0.0], [0.5, 1.0, 0.0]]))]).unwrap();
    let read = run(&mut bench, &mut tool, "settings", [("mirror_x", true.into())]).unwrap();
    assert!(read.contains("\"mirror_x\": true"), "{read}");
    assert_eq!(bench.call(|cx| tool.mirror_axes(cx)), 1);
    let listed = run(&mut bench, &mut tool, "copies", []).unwrap();
    assert!(listed.contains("\"mirrored_sides\": 2"), "{listed}");
    let all = run(&mut bench, &mut tool, "list", []).unwrap();
    assert!(all.contains("\"object\": \"Block\"") && all.contains("\"kind\": \"Line\""), "{all}");
    assert!(run(&mut bench, &mut tool, "copies_back", []).unwrap_err().contains("already on the path"));
    run(&mut bench, &mut tool, "remove", []).unwrap();
    assert!(!tool.has_array(block));
    assert!(run(&mut bench, &mut tool, "make_real", [("as", "One Object".into())]).unwrap_err().contains("no array"));
    assert!(run(&mut bench, &mut tool, "make_real", []).unwrap_err().contains("One Object or Separate Objects"));
}
