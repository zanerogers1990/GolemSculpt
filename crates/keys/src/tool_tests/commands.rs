//! What an agent can do with the Keys tool by command alone, on the ball cut in two across
//! z = -0.1: choose the pieces, set the key by name, add, move, turn and remove joints by world
//! position, and build them in.

use glam::Vec3;
use sculpt_geom::units::from_millimetres as mm;
use sculpt_toolkit::testing::Bench;
use sculpt_toolkit::{Saved, Tool};

use super::{cut_ball, mesh, up_on_a_cut_ball};
use crate::input::ViewSide;
use crate::pair::Showing;
use crate::profile::KeyShape;
use crate::testing::closed_error;
use crate::tool::Keys;

fn args<const N: usize>(fields: [(&str, Saved); N]) -> Saved {
    Saved::fields(fields)
}

fn p(x: f32, y: f32, z: f32) -> Saved {
    Saved::numbers(&[x, y, z])
}

fn run(bench: &mut Bench, tool: &mut Keys, name: &str, with: &Saved) -> Result<String, String> {
    bench.command(tool, name, with).unwrap_or_else(|| panic!("the tool has no command {name}"))
}

fn keys(tool: &Keys) -> &[crate::planner::PlannedKey] {
    &tool.pair.as_ref().unwrap().plan.joints[0].keys
}

/// Where key `k` of the first cut face stands, in the world.
fn key_world(tool: &Keys, k: usize) -> Vec3 {
    let jp = &tool.pair.as_ref().unwrap().plan.joints[0];
    jp.frame(&jp.keys[k]).origin
}

#[test]
fn every_command_listed_is_answered_and_none_other() {
    let (mut bench, mut tool, _, _) = up_on_a_cut_ball();
    for command in tool.commands() {
        assert!(command.about.ends_with('.'), "{}", command.name);
        assert!(bench.command(&mut tool, command.name, &Saved::Null).is_some(), "{}", command.name);
    }
    assert!(bench.command(&mut tool, "no_such_command", &Saved::Null).is_none());
}

#[test]
fn the_joints_are_listed_with_their_places_in_the_world() {
    let (mut bench, mut tool, _, _) = up_on_a_cut_ball();
    let list = run(&mut bench, &mut tool, "list", &Saved::Null).unwrap();
    assert!(list.contains("\"first\": \"Far\"") && list.contains("\"second\": \"Near\"") && list.contains("\"state\": \"planned\""), "{list}");
    assert!(list.contains("\"will_build\": 2") && list.contains("\"pegs_on\": \"Far\""), "{list}");
    // The cut face is the disc at z = -0.1, pulling apart along z.
    let Some(start) = list.find("\"centre\": [") else { panic!("{list}") };
    let centre: Vec<f32> = list[start + 11..].split(']').next().unwrap().split(',').map(|n| n.trim().parse().unwrap()).collect();
    assert!((centre[2] + 0.1).abs() < 1e-3, "{centre:?}");
    assert!(list.contains("\"pull_apart\": [0, 0, 1]") || list.contains("\"pull_apart\": [0, 0, -1]"), "{list}");
}

#[test]
fn the_settings_are_read_and_set_by_name_and_the_joints_follow() {
    let (mut bench, mut tool, _, _) = up_on_a_cut_ball();
    let read = run(&mut bench, &mut tool, "settings", &Saved::Null).unwrap();
    assert!(read.contains("\"shape\": \"Circle\"") && read.contains("\"size\": 0") && read.contains("\"clearance\": 0.15"), "{read}");
    assert!(read.contains("\"planned_size\": "), "{read}");
    let set = args([
        ("shape", "hexagon".into()),
        ("size", 6.0.into()),
        ("height", 4.0.into()),
        ("clearance", 0.2.into()),
        ("draft", 9.0.into()),
        ("keys_per_cut", 1.into()),
        ("show", "Both".into()),
        ("pegs_on", "Near".into()),
    ]);
    let after = run(&mut bench, &mut tool, "settings", &set).unwrap();
    assert!(after.contains("\"shape\": \"Hexagon\"") && after.contains("\"size\": 6") && after.contains("\"pegs_on\": \"Near\""), "{after}");
    let s = *tool.settings();
    assert_eq!(s.shape, KeyShape::Hexagon);
    assert!((s.size - mm(6.0)).abs() < 1e-6 && (s.clearance - mm(0.2)).abs() < 1e-6 && s.count == 1);
    assert_eq!(s.taper_degrees, 5.0, "clamped as the slider is");
    assert_eq!(tool.view, ViewSide::Both);
    // The joints standing are re-sized at once.
    let jp = &tool.pair.as_ref().unwrap().plan.joints[0];
    assert!((jp.size - mm(6.0)).abs() < 1e-5 && (jp.height - mm(4.0)).abs() < 1e-5);
    assert!(run(&mut bench, &mut tool, "settings", &args([("shape", "Blob".into())])).unwrap_err().contains("Circle, Square"));
    assert!(run(&mut bench, &mut tool, "settings", &args([("pegs_on", "Moon".into())])).unwrap_err().contains("Auto, First"));
    // Reset puts the defaults back.
    run(&mut bench, &mut tool, "settings", &args([("reset", true.into())])).unwrap();
    assert_eq!(tool.settings().shape, KeyShape::Circle);
}

#[test]
fn joints_are_added_moved_turned_and_removed_by_world_position() {
    let (mut bench, mut tool, _, _) = up_on_a_cut_ball();
    run(&mut bench, &mut tool, "settings", &args([("size", 4.0.into())])).unwrap();
    run(&mut bench, &mut tool, "clear", &Saved::Null).unwrap();
    assert_eq!(tool.key_count(), 0);
    let said = run(&mut bench, &mut tool, "add", &args([("at", p(0.3, 0.2, -0.1))])).unwrap();
    assert!(said.contains("joint 0 on cut face 0") && said.contains("It fits"), "{said}");
    assert!(key_world(&tool, 0).distance(Vec3::new(0.3, 0.2, -0.1)) < 1e-3, "{}", key_world(&tool, 0));
    // A point a little off the face is laid onto it.
    run(&mut bench, &mut tool, "add", &args([("at", p(-0.3, -0.2, -0.05))])).unwrap();
    assert!(key_world(&tool, 1).distance(Vec3::new(-0.3, -0.2, -0.1)) < 1e-3, "{}", key_world(&tool, 1));
    assert_eq!(tool.key_count(), 2);
    assert!(tool.drag.is_none(), "nothing left in hand");
    // Off the face, refused in words.
    assert!(run(&mut bench, &mut tool, "add", &args([("at", p(3.0, 0.0, -0.1))])).unwrap_err().contains("not over a cut face"));
    // Through the camera, as a click on the face.
    let at = bench.px(Vec3::new(0.0, -0.5, -0.1));
    let window = Saved::List(vec![Saved::numbers(&[at.x / bench.env.view.size.x, at.y / bench.env.view.size.y])]);
    run(&mut bench, &mut tool, "add", &args([("points", window)])).unwrap();
    assert_eq!(keys(&tool).len(), 3);

    run(&mut bench, &mut tool, "move", &args([("key", 0.into()), ("to", p(0.0, 0.3, -0.1))])).unwrap();
    assert!(key_world(&tool, 0).distance(Vec3::new(0.0, 0.3, -0.1)) < 1e-3, "{}", key_world(&tool, 0));
    // Moved where it does not fit, it is red and says why.
    let out = run(&mut bench, &mut tool, "move", &args([("key", 0.into()), ("to", p(0.97, 0.0, -0.1))])).unwrap();
    assert!(out.contains("will not be built") && !keys(&tool)[0].valid, "{out}");
    run(&mut bench, &mut tool, "undo", &Saved::Null).unwrap();
    assert!(key_world(&tool, 0).distance(Vec3::new(0.0, 0.3, -0.1)) < 1e-3, "back where it was");

    assert!(run(&mut bench, &mut tool, "turn", &args([("key", 1.into())])).unwrap_err().contains("round key"));
    run(&mut bench, &mut tool, "settings", &args([("shape", "Square".into())])).unwrap();
    let turned = run(&mut bench, &mut tool, "turn", &args([("key", 1.into()), ("degrees", 30.0.into())])).unwrap();
    assert!((keys(&tool)[1].angle - 30.0).abs() < 1e-4, "{turned}");

    run(&mut bench, &mut tool, "remove", &args([("key", 2.into())])).unwrap();
    assert_eq!(keys(&tool).len(), 2);
    assert!(run(&mut bench, &mut tool, "remove", &args([("key", 7.into())])).unwrap_err().contains("not there"));
    assert!(run(&mut bench, &mut tool, "remove", &Saved::Null).unwrap_err().contains("key is needed"));
    run(&mut bench, &mut tool, "undo", &Saved::Null).unwrap();
    assert_eq!(keys(&tool).len(), 3);
    run(&mut bench, &mut tool, "undo", &args([("redo", true.into())])).unwrap();
    assert_eq!(keys(&tool).len(), 2);
}

#[test]
fn the_panel_buttons_and_build_by_command() {
    let (mut bench, mut tool, far, near) = up_on_a_cut_ball();
    run(&mut bench, &mut tool, "clear", &Saved::Null).unwrap();
    run(&mut bench, &mut tool, "auto_place", &Saved::Null).unwrap();
    assert_eq!(tool.key_count(), 2);
    let peg_on_a = tool.pair.as_ref().unwrap().plan.joints[0].peg_on_a;
    run(&mut bench, &mut tool, "swap_sides", &Saved::Null).unwrap();
    assert_ne!(tool.pair.as_ref().unwrap().plan.joints[0].peg_on_a, peg_on_a);
    run(&mut bench, &mut tool, "swap_sides", &Saved::Null).unwrap();

    let said = run(&mut bench, &mut tool, "build", &Saved::Null).unwrap();
    assert!(said.contains("2 Circle keys") && said.contains("pegs on Far"), "{said}");
    assert_eq!(tool.pair.as_ref().unwrap().showing, Showing::Keyed);
    assert_eq!(bench.doc.undo_steps(), 1, "one step of the scene");
    assert!(bench.finished);
    for (id, what) in [(far, "the peg half"), (near, "the socket half")] {
        assert_eq!(closed_error(&mesh(&bench, id)), None, "{what}");
    }
    // Built, the joints cannot be edited until the build is undone; the words say how.
    assert!(run(&mut bench, &mut tool, "add", &args([("at", p(0.0, 0.0, -0.1))])).unwrap_err().contains("already have their keys"));
    assert!(run(&mut bench, &mut tool, "build", &Saved::Null).unwrap_err().contains("already have their keys"));
}

#[test]
fn the_pieces_are_chosen_by_name() {
    let mut bench = Bench::new();
    let (far, near) = cut_ball(&mut bench);
    let block = bench.add("Block", sculpt_toolkit::testing::cube(0.2));
    sculpt_toolkit::Document::place(&mut bench.doc, block, sculpt_toolkit::Placement::at(Vec3::new(3.0, 0.0, 0.0)));
    bench.select(&[block]);
    let mut tool = Keys::default();
    bench.enter(&mut tool);
    assert_eq!(tool.objects(), None);
    let said = run(&mut bench, &mut tool, "pair", &args([("objects", Saved::List(vec!["Near".into(), "far".into()]))])).unwrap();
    assert_eq!(tool.objects(), Some((near, far)));
    assert!(said.contains("Near + Far (the two pieces asked for)") && said.contains("\"will_build\": 2"), "{said}");
    let wrong = run(&mut bench, &mut tool, "pair", &args([("objects", Saved::List(vec!["Far".into(), "Block".into()]))])).unwrap_err();
    assert!(wrong.contains("do not touch face to face"), "{wrong}");
    assert!(run(&mut bench, &mut tool, "pair", &args([("objects", Saved::List(vec!["Nobody".into()]))])).unwrap_err().contains("no object called"));
    // Nothing named: as the tool finds them coming up, from the selection.
    bench.select(&[far]);
    run(&mut bench, &mut tool, "pair", &Saved::Null).unwrap();
    assert!(tool.objects().is_some_and(|(a, b)| (a, b) == (far, near) || (a, b) == (near, far)));
}
