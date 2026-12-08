//! What an agent can do with the Lathe tool by command alone: give an outline as numbers, set the
//! panel's sliders and switches by name, edit points, move the lathe and Create.

use std::collections::HashMap;

use glam::Vec3;
use sculpt_toolkit::testing::{Bench, cube};
use sculpt_toolkit::{Saved, Scene, Tool};

use super::{Lathe, mesh_of};

fn pairs(points: &[[f32; 2]]) -> Saved {
    Saved::List(points.iter().map(|p| Saved::numbers(p)).collect())
}

fn args<const N: usize>(fields: [(&str, Saved); N]) -> Saved {
    Saved::fields(fields)
}

fn run(bench: &mut Bench, tool: &mut Lathe, name: &str, with: &Saved) -> Result<String, String> {
    bench.command(tool, name, with).unwrap_or_else(|| panic!("the tool has no command {name}"))
}

fn up() -> (Bench, Lathe) {
    let mut bench = Bench::new();
    bench.add("Cube", cube(0.5));
    let mut tool = Lathe::new();
    bench.enter(&mut tool);
    (bench, tool)
}

/// A vase as a turner would draw it: a flat foot, a full belly, a neck, a lip, and closed across the
/// top so it is one solid. Radius 0.5 at its widest, 1.5 tall.
const VASE: [[f32; 2]; 8] = [[0.0, 0.0], [0.4, 0.0], [0.45, 0.3], [0.5, 0.6], [0.3, 1.0], [0.25, 1.3], [0.35, 1.5], [0.0, 1.5]];

#[test]
fn every_command_listed_is_answered_and_none_other() {
    let (mut bench, mut tool) = up();
    let offered = tool.commands();
    assert!(offered.len() >= 10);
    for command in offered {
        assert!(command.about.ends_with('.'), "{}", command.name);
        // `create` and `done` would put the tool away; they are tried below.
        if command.name != "create" && command.name != "done" {
            assert!(bench.command(&mut tool, command.name, &Saved::Null).is_some(), "{}", command.name);
        }
    }
    assert!(bench.command(&mut tool, "no_such_command", &Saved::Null).is_none());
}

#[test]
fn a_vase_given_as_numbers_is_turned_into_a_closed_object_of_its_size() {
    let (mut bench, mut tool) = up();
    run(&mut bench, &mut tool, "place", &args([("at", Saved::numbers(&[3.0, 0.0, 0.0]))])).unwrap();
    let said = run(&mut bench, &mut tool, "profile", &args([("profile", pairs(&VASE)), ("corners", Saved::List(vec![1.into(), 6.into()]))])).unwrap();
    assert!(said.contains("\"closed_loop\": false") && said.contains("\"corners\": [1, 6]"), "{said}");
    assert_eq!(tool.profile().len(), 8);
    assert!((tool.radius() - 0.5).abs() < 1e-5 && (tool.height() - 1.5).abs() < 1e-5);
    let read = run(&mut bench, &mut tool, "settings", &args([("density", 96.into())])).unwrap();
    assert!(read.contains("\"density\": 96") && read.contains("\"closed_solid\": true") && read.contains("\"problem\": null"), "{read}");

    let made = run(&mut bench, &mut tool, "create", &Saved::Null).unwrap();
    assert!(made.starts_with("Created Lathe") && made.contains("closed solid"), "{made}");
    assert!(bench.finished, "the tool is put away, as Create does");
    assert_eq!(bench.doc.objects().len(), 2);
    let id = tool.created().expect("the object is there when create answers");
    assert_eq!(bench.doc.undo_steps(), 1, "one step of the scene");

    // Closed: every edge between exactly two triangles, and wound outward.
    let mesh = mesh_of(&bench, id);
    let mut uses: HashMap<(u32, u32), usize> = HashMap::new();
    for t in mesh.indices.chunks_exact(3) {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *uses.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    assert!(uses.values().all(|&n| n == 2), "every edge has two triangles");
    assert!(mesh.signed_volume() > 0.0);
    // Its size: 0.5 radius at the widest (the curve rounds through, so a hair over), 1.5 tall.
    let bounds = bench.doc.bounds(id);
    let size = bounds.size();
    assert!((size.y - 1.5).abs() < 1e-3, "{size}");
    assert!((size.x * 0.5 - 0.5).abs() < 0.02 && (size.z * 0.5 - 0.5).abs() < 0.02, "{size}");
    // Standing where the lathe was put: its base on the floor at x = 3.
    assert!((bounds.min.y - 0.0).abs() < 1e-3 && (bounds.center().x - 3.0).abs() < 1e-3, "{bounds:?}");
    assert!(made.contains("wide"), "{made}");
}

#[test]
fn the_settings_are_read_and_set_by_name() {
    let (mut bench, mut tool) = up();
    let read = run(&mut bench, &mut tool, "settings", &Saved::Null).unwrap();
    for name in ["density", "radius", "height", "scale", "closed_loop", "cap_ends", "even_triangles", "radial_on_create", "collapse_on_drop"] {
        assert!(read.contains(&format!("\"{name}\"")), "{name}: {read}");
    }
    let set = args([
        ("radius", 0.8.into()),
        ("height", 2.0.into()),
        ("cap_ends", false.into()),
        ("even_triangles", false.into()),
        ("radial_on_create", true.into()),
        ("collapse_on_drop", false.into()),
        ("density", 70.into()),
    ]);
    let after = run(&mut bench, &mut tool, "settings", &set).unwrap();
    assert!((tool.radius() - 0.8).abs() < 1e-4 && (tool.height() - 2.0).abs() < 1e-4, "{after}");
    assert!(!tool.settings().cap_ends && !tool.settings().even_triangles && tool.radial_on_create() && !tool.collapse_on_drop);
    assert_eq!(tool.settings().radial_segments, 72, "rounded as the slider rounds");
    // The vase's open top is not capped now: not a closed solid.
    assert!(after.contains("\"closed_solid\": false"), "{after}");
    // Scale is clamped as the slider is; a size of nothing is refused.
    run(&mut bench, &mut tool, "settings", &args([("scale", 50.0.into())])).unwrap();
    assert_eq!(tool.plane().scale, 5.0);
    assert!(run(&mut bench, &mut tool, "settings", &args([("radius", 0.0.into())])).unwrap_err().contains("more than zero"));
    // The stretches were steps of the outline's history.
    run(&mut bench, &mut tool, "undo", &Saved::Null).unwrap();
    assert!((tool.plane().scale - 1.0).abs() < 1e-6);
}

#[test]
fn presets_points_and_loops_by_command() {
    let (mut bench, mut tool) = up();
    run(&mut bench, &mut tool, "preset", &args([("name", "bowl".into())])).unwrap();
    assert_eq!(tool.profile().len(), 9);
    assert!(run(&mut bench, &mut tool, "preset", &args([("name", "Teapot".into())])).unwrap_err().contains("Vase, Bowl"));

    run(&mut bench, &mut tool, "clear", &Saved::Null).unwrap();
    assert!(tool.profile().is_empty());
    assert!(run(&mut bench, &mut tool, "create", &Saved::Null).unwrap_err().contains("Nothing was made"));
    for p in [[0.0, 0.0], [0.3, 0.2], [0.0, 0.6]] {
        run(&mut bench, &mut tool, "add_point", &args([("at", Saved::numbers(&p))])).unwrap();
    }
    assert_eq!(tool.profile().len(), 3);
    run(&mut bench, &mut tool, "add_point", &args([("at", Saved::numbers(&[0.35, 0.4])), ("index", 2.into())])).unwrap();
    assert!((tool.profile()[2].position.y - 0.4).abs() < 1e-6);
    let moved = run(&mut bench, &mut tool, "move_point", &args([("point", 1.into()), ("to", Saved::numbers(&[0.4, 0.15]))])).unwrap();
    assert!(moved.contains("[0.4, 0.15]"), "{moved}");
    run(&mut bench, &mut tool, "corner", &args([("point", 1.into())])).unwrap();
    assert!(tool.profile()[1].sharp);
    run(&mut bench, &mut tool, "corner", &args([("point", 1.into()), ("corner", false.into())])).unwrap();
    assert!(!tool.profile()[1].sharp);
    assert!(run(&mut bench, &mut tool, "delete_point", &args([("point", 9.into())])).unwrap_err().contains("not there"));
    assert!(run(&mut bench, &mut tool, "move_point", &args([("to", Saved::numbers(&[0.1, 0.1]))])).unwrap_err().contains("point is needed"));
    assert!(run(&mut bench, &mut tool, "add_point", &args([("at", Saved::numbers(&[-1.0, 0.1]))])).unwrap_err().contains("0 or more"));
    run(&mut bench, &mut tool, "delete_point", &args([("point", 3.into())])).unwrap();
    assert_eq!(tool.profile().len(), 3);
    run(&mut bench, &mut tool, "undo", &Saved::Null).unwrap();
    assert_eq!(tool.profile().len(), 4);
    run(&mut bench, &mut tool, "undo", &args([("redo", true.into())])).unwrap();
    assert_eq!(tool.profile().len(), 3);

    // A ring: a closed loop clear of the axis.
    let ring = [[0.3, 0.0], [0.5, 0.0], [0.5, 0.2], [0.3, 0.2]];
    let said = run(&mut bench, &mut tool, "profile", &args([("profile", pairs(&ring)), ("closed_loop", true.into())])).unwrap();
    assert!(said.contains("\"closed_loop\": true"), "{said}");
    assert!(run(&mut bench, &mut tool, "profile", &args([("profile", pairs(&ring[..2])), ("closed_loop", true.into())])).unwrap_err().contains("at least 3"));
    assert!(run(&mut bench, &mut tool, "profile", &args([("profile", pairs(&ring)), ("corners", Saved::List(vec![7.into()]))])).unwrap_err().contains("corner 7"));
    run(&mut bench, &mut tool, "settings", &args([("closed_loop", false.into())])).unwrap();
    assert!(!tool.profile().closed_loop());
}

#[test]
fn place_moves_the_lathe_and_done_puts_it_away() {
    let (mut bench, mut tool) = up();
    run(&mut bench, &mut tool, "place", &args([("at", Saved::numbers(&[1.0, 2.0, -1.0]))])).unwrap();
    assert_eq!(tool.plane().root, Vec3::new(1.0, 2.0, -1.0));
    run(&mut bench, &mut tool, "place", &args([("view_centre", true.into())])).unwrap();
    assert_ne!(tool.plane().root, Vec3::new(1.0, 2.0, -1.0));
    assert!(run(&mut bench, &mut tool, "place", &Saved::Null).unwrap_err().contains("at is needed"));
    run(&mut bench, &mut tool, "done", &Saved::Null).unwrap();
    assert!(bench.finished);
}
