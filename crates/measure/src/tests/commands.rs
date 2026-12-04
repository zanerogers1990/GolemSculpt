//! What an agent can do with the Measure tool by command alone: rulers between exact points or
//! snapped to the model, their lengths as numbers, an object's size and resizing it, the unit.

use glam::Vec3;
use sculpt_geom::LengthUnit;
use sculpt_toolkit::{Document, Placement, Saved, Scene, Tool};

use super::bench;
use crate::Measure;

fn args<const N: usize>(fields: [(&str, Saved); N]) -> Saved {
    Saved::fields(fields)
}

fn p(x: f32, y: f32, z: f32) -> Saved {
    Saved::numbers(&[x, y, z])
}

fn run(bench: &mut sculpt_toolkit::testing::Bench, tool: &mut Measure, name: &str, with: &Saved) -> Result<String, String> {
    bench.command(tool, name, with).unwrap_or_else(|| panic!("the tool has no command {name}"))
}

#[test]
fn every_command_listed_is_answered_and_none_other() {
    let (mut bench, mut tool, _) = bench();
    for command in tool.commands() {
        assert!(command.about.ends_with('.'), "{}", command.name);
        assert!(bench.command(&mut tool, command.name, &Saved::Null).is_some(), "{}", command.name);
    }
    assert!(bench.command(&mut tool, "no_such_command", &Saved::Null).is_none());
}

#[test]
fn a_ruler_between_two_world_points_reads_its_length_in_every_unit() {
    let (mut bench, mut tool, _) = bench();
    let said = run(&mut bench, &mut tool, "ruler", &args([("from", p(0.0, 0.0, 0.0)), ("to", p(3.0, 4.0, 0.0))])).unwrap();
    // Five units, at ten millimetres a unit.
    assert!(said.contains("\"length\": 5,") && said.contains("\"length_mm\": 50,") && said.contains("\"text\": \"50.00 mm\""), "{said}");
    assert!(said.contains("\"along_xyz\": [3, 4, 0]") && said.contains("\"selected\": true"), "{said}");
    assert_eq!(tool.rulers().len(), 1);
    assert_eq!(tool.rulers().selected().unwrap().b, Vec3::new(3.0, 4.0, 0.0));
    // In inches, and the unit is the whole app's.
    let set = run(&mut bench, &mut tool, "settings", &args([("unit", "Inches".into())])).unwrap();
    assert!(set.contains("\"unit\": \"Inches\""), "{set}");
    assert_eq!(bench.env.unit, LengthUnit::Inches);
    let list = run(&mut bench, &mut tool, "list", &Saved::Null).unwrap();
    assert!(list.contains("\"text\": \"1.969 in\"") && list.contains("\"unit\": \"in\""), "{list}");
    assert!(run(&mut bench, &mut tool, "settings", &args([("unit", "cubits".into())])).unwrap_err().contains("Millimetres or Inches"));
    assert!(run(&mut bench, &mut tool, "ruler", &args([("from", p(0.0, 0.0, 0.0))])).unwrap_err().contains("both"));
}

#[test]
fn a_ruler_through_the_camera_snaps_to_the_model_as_a_drag_does() {
    let (mut bench, mut tool, _) = bench();
    // The cube's front face is z = 0.5, toward the camera: points on it land where they are.
    let ends = Saved::List(vec![p(-0.4, 0.0, 0.5), p(0.4, 0.0, 0.5)]);
    let said = run(&mut bench, &mut tool, "ruler", &args([("world_points", ends.clone())])).unwrap();
    let ruler = tool.rulers().get(0).unwrap();
    assert!(ruler.a.distance(Vec3::new(-0.4, 0.0, 0.5)) < 1e-3 && ruler.b.distance(Vec3::new(0.4, 0.0, 0.5)) < 1e-3, "{ruler:?}");
    assert!(said.contains("\"text\": \"8.00 mm\""), "{said}");
    // Off the surface they lie on the plane facing the camera through the model's middle.
    run(&mut bench, &mut tool, "ruler", &args([("world_points", ends), ("on_surface", false.into())])).unwrap();
    assert_eq!(tool.rulers().len(), 2);
    assert!(tool.rulers().get(1).unwrap().a.z.abs() < 1e-3);
    // A start off the model lays nothing, and says so.
    let off = Saved::List(vec![Saved::numbers(&[0.02, 0.02]), Saved::numbers(&[0.1, 0.1])]);
    assert!(run(&mut bench, &mut tool, "ruler", &args([("points", off)])).unwrap_err().contains("not on the model"));
    assert_eq!(tool.rulers().len(), 2);
    // Locked to the axis it runs nearest.
    let slant = Saved::List(vec![p(-0.3, -0.1, 0.5), p(0.3, 0.1, 0.5)]);
    run(&mut bench, &mut tool, "ruler", &args([("world_points", slant), ("axis_only", true.into())])).unwrap();
    let locked = tool.rulers().get(2).unwrap();
    assert!((locked.a.y - locked.b.y).abs() < 1e-5 && (locked.length() - 0.6).abs() < 1e-3, "{locked:?}");
}

#[test]
fn rulers_are_selected_moved_and_deleted_by_number() {
    let (mut bench, mut tool, _) = bench();
    for x in [1.0, 2.0] {
        run(&mut bench, &mut tool, "ruler", &args([("from", p(0.0, 0.0, 0.0)), ("to", p(x, 0.0, 0.0))])).unwrap();
    }
    run(&mut bench, &mut tool, "select", &args([("ruler", 0.into())])).unwrap();
    let moved = run(&mut bench, &mut tool, "move_end", &args([("end", 1.into()), ("to", p(0.0, 0.0, 3.0))])).unwrap();
    assert!(moved.contains("\"ruler\": 0") && moved.contains("\"length\": 3,"), "{moved}");
    assert!(run(&mut bench, &mut tool, "move_end", &args([("end", 2.into()), ("to", p(0.0, 0.0, 3.0))])).unwrap_err().contains("0 (the first end)"));
    assert!(run(&mut bench, &mut tool, "select", &args([("ruler", 5.into())])).unwrap_err().contains("0 to 1"));
    run(&mut bench, &mut tool, "delete", &args([("ruler", 1.into())])).unwrap();
    assert_eq!(tool.rulers().len(), 1);
    run(&mut bench, &mut tool, "clear", &Saved::Null).unwrap();
    assert!(tool.rulers().is_empty());
    assert!(run(&mut bench, &mut tool, "delete", &Saved::Null).unwrap_err().contains("no rulers"));
    run(&mut bench, &mut tool, "done", &Saved::Null).unwrap();
    assert!(bench.finished);
}

#[test]
fn an_objects_size_is_read_and_set_as_the_card_does() {
    let (mut bench, mut tool, cube) = bench();
    let read = run(&mut bench, &mut tool, "size", &Saved::Null).unwrap();
    assert!(read.contains("\"object\": \"Cube\"") && read.contains("\"size\": [1, 1, 1]") && read.contains("\"size_mm\": [10, 10, 10]"), "{read}");
    // A width in the display unit, keeping proportions: the whole cube grows, as one undo step.
    let said = run(&mut bench, &mut tool, "size", &args([("width", 20.0.into())])).unwrap();
    assert!(said.contains("width (x) set to 20.00 mm") && said.contains("\"size_mm\": [20, 20, 20]"), "{said}");
    assert_eq!(bench.doc.undo_steps(), 1);
    assert_eq!(bench.doc.info(cube).unwrap().placement.scale, Vec3::splat(2.0));
    // Text with its own unit, one axis only.
    run(&mut bench, &mut tool, "size", &args([("object", "cube".into()), ("height", "1in".into()), ("keep_proportions", false.into())])).unwrap();
    let size = bench.doc.bounds(cube).size();
    assert!((size.y - 2.54).abs() < 1e-3 && (size.x - 2.0).abs() < 1e-4, "{size}");
    // Keeping proportions, two sizes at once cannot both hold.
    assert!(run(&mut bench, &mut tool, "size", &args([("width", 5.0.into()), ("depth", 5.0.into())])).unwrap_err().contains("one of width"));
    assert!(run(&mut bench, &mut tool, "size", &args([("width", "big".into())])).unwrap_err().contains("is a size"));
    assert!(run(&mut bench, &mut tool, "size", &args([("object", "Teapot".into())])).unwrap_err().contains("no object called"));
    // The card's box, by setting.
    let set = run(&mut bench, &mut tool, "settings", &args([("keep_proportions", false.into())])).unwrap();
    assert!(set.contains("\"keep_proportions\": false"), "{set}");
    // A turned object is measured exactly, not by the box of its box.
    bench.doc.place(cube, Placement { rotation: glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_4), ..Placement::IDENTITY });
    let turned = run(&mut bench, &mut tool, "size", &Saved::Null).unwrap();
    assert!(turned.contains("\"size\": [1.41421"), "{turned}");
}
