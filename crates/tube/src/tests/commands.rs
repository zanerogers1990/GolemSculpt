//! What an agent can do with the three tools by command alone: draw, set, merge, edit.

use glam::Vec3;
use sculpt_toolkit::testing::Bench;
use sculpt_toolkit::{Saved, Scene, Tool};

use super::tool::{on_sphere, status};
use crate::testing::{assert_closed, icosphere, shells};
use crate::{Kind, TubeTool};

fn world(points: &[Vec3]) -> Saved {
    Saved::List(points.iter().map(|p| Saved::numbers(&[p.x, p.y, p.z])).collect())
}

fn args<const N: usize>(fields: [(&str, Saved); N]) -> Saved {
    Saved::fields(fields)
}

fn run(bench: &mut Bench, tool: &mut TubeTool, name: &str, with: &Saved) -> Result<String, String> {
    bench.command(tool, name, with).unwrap_or_else(|| panic!("the tool has no command {name}"))
}

fn up(tool: TubeTool) -> (Bench, TubeTool) {
    let mut bench = Bench::new();
    bench.add("Body", icosphere(4, 0.5, Vec3::ZERO));
    let mut tool = tool;
    bench.enter(&mut tool);
    (bench, tool)
}

fn along() -> Saved {
    let start = on_sphere(0.3, 0.1);
    args([("world_points", world(&[start, Vec3::new(0.6, 0.45, start.z), Vec3::new(1.0, 0.5, start.z)]))])
}

#[test]
fn every_command_a_tool_lists_is_one_it_answers_and_none_it_does_not() {
    for tool in [TubeTool::default(), TubeTool::muscle(), TubeTool::strap()] {
        let (mut bench, mut tool) = up(tool);
        let offered = tool.commands();
        assert!(offered.len() >= 11, "{}", tool.info().id);
        for command in offered {
            // Each is answered (an error with words is an answer; no answer is `None`).
            assert!(bench.command(&mut tool, command.name, &Saved::Null).is_some(), "{}.{}", tool.info().id, command.name);
            assert!(command.about.ends_with('.'), "{}.{}", tool.info().id, command.name);
        }
        assert!(bench.command(&mut tool, "no_such_command", &Saved::Null).is_none());
    }
    // The wrap line is the Strap tool's alone.
    let (mut bench, mut tube) = up(TubeTool::default());
    assert!(bench.command(&mut tube, "wrap", &Saved::Null).is_none());
}

#[test]
fn a_tube_is_drawn_by_command_as_the_stroke_would_and_is_listed() {
    let (mut bench, mut tool) = up(TubeTool::default());
    let said = run(&mut bench, &mut tool, "draw", &along()).unwrap();
    assert!(said.contains("shape 0"), "{said}");
    assert_eq!(tool.tube_count(), 1);
    assert_eq!(tool.mergeable_count(), 1);
    let start = on_sphere(0.3, 0.1);
    assert!(tool.points(0)[0].position.distance(start) < 0.02, "{:?}", tool.points(0)[0].position);
    assert!(status(&bench).starts_with("Tube drawn on Body"), "{}", status(&bench));
    let list = run(&mut bench, &mut tool, "list", &Saved::Null).unwrap();
    assert!(list.contains("\"shape\": 0") && list.contains("\"on\": \"Body\"") && list.contains("\"selected\": true"), "{list}");
    // Words for a path that cannot be drawn, and nothing drawn.
    let off = args([("points", Saved::List(vec![Saved::numbers(&[0.02, 0.02]), Saved::numbers(&[0.2, 0.1])]))]);
    let wrong = run(&mut bench, &mut tool, "draw", &off).unwrap_err();
    assert!(wrong.contains("start on the model"), "{wrong}");
    assert_eq!(tool.tube_count(), 1);
    assert!(run(&mut bench, &mut tool, "draw", &Saved::Null).unwrap_err().contains("world_points or points"));
    // In mid-air it need not start on the model.
    let free = args([
        ("points", Saved::List(vec![Saved::numbers(&[0.02, 0.02]), Saved::numbers(&[0.2, 0.1]), Saved::numbers(&[0.3, 0.3])])),
        ("mid_air", true.into()),
    ]);
    run(&mut bench, &mut tool, "draw", &free).unwrap();
    assert_eq!(tool.tube_count(), 2);
}

#[test]
fn the_settings_are_read_and_set_by_name_and_the_tube_follows() {
    let (mut bench, mut tool) = up(TubeTool::default());
    let read = run(&mut bench, &mut tool, "settings", &Saved::Null).unwrap();
    assert!(read.contains("\"radius\"") && read.contains("\"caps\": \"Round\"") && read.contains("\"mirror_x\": false"), "{read}");
    run(&mut bench, &mut tool, "draw", &along()).unwrap();
    let set = args([("radius", 0.1.into()), ("taper", 0.5.into()), ("caps", "flat".into()), ("flip_taper", true.into())]);
    let after = run(&mut bench, &mut tool, "settings", &set).unwrap();
    assert!(after.contains("\"radius\": 0.1") && after.contains("\"caps\": \"Flat\"") && after.contains("\"flip_taper\": true"), "{after}");
    assert!((tool.settings().radius - 0.1).abs() < 1e-6 && (tool.settings().taper - 0.5).abs() < 1e-6);
    // The live tube has them, and they are what the next one starts with.
    assert_eq!(tool.tubes[0].state.settings.radius, 0.1);
    assert_eq!(tool.defaults.radius, 0.1);
    // Out of range is clamped as the slider does; a wrong word is refused.
    run(&mut bench, &mut tool, "settings", &args([("taper", 7.0.into())])).unwrap();
    assert_eq!(tool.settings().taper, 1.0);
    assert!(run(&mut bench, &mut tool, "settings", &args([("caps", "Pointy".into())])).unwrap_err().contains("Round or Flat"));
    // One undo step of the tool's own per settings call.
    assert!(TubeTool::can_undo(&tool));
    // Mirror goes to the object's symmetry, as the buttons do.
    run(&mut bench, &mut tool, "settings", &args([("mirror_x", true.into())])).unwrap();
    assert_eq!(bench.env.mirror, [true, false, false]);
    let again = run(&mut bench, &mut tool, "settings", &Saved::Null).unwrap();
    assert!(again.contains("\"mirror_x\": true"), "{again}");
}

#[test]
fn points_are_edited_by_number() {
    let (mut bench, mut tool) = up(TubeTool::default());
    run(&mut bench, &mut tool, "draw", &along()).unwrap();
    let count = tool.point_count(0);
    assert!(count >= 3);
    run(&mut bench, &mut tool, "point_size", &args([("point", 1.into()), ("size", 2.0.into())])).unwrap();
    assert_eq!(tool.points(0)[1].size, 2.0);
    run(&mut bench, &mut tool, "sharp", &args([("point", 1.into())])).unwrap();
    assert!(tool.points(0)[1].sharp);
    run(&mut bench, &mut tool, "sharp", &args([("point", 1.into()), ("sharp", false.into())])).unwrap();
    assert!(!tool.points(0)[1].sharp);
    assert!(run(&mut bench, &mut tool, "point_size", &args([("point", 40.into()), ("size", 2.0.into())])).unwrap_err().contains("not there"));
    assert!(run(&mut bench, &mut tool, "point_size", &args([("size", 2.0.into())])).unwrap_err().contains("point is needed"));
    run(&mut bench, &mut tool, "delete_point", &args([("point", 1.into())])).unwrap();
    assert_eq!(tool.point_count(0), count - 1);
    // The tool's own history steps these back.
    run(&mut bench, &mut tool, "undo", &Saved::Null).unwrap();
    assert_eq!(tool.point_count(0), count);
    run(&mut bench, &mut tool, "undo", &args([("redo", true.into())])).unwrap();
    assert_eq!(tool.point_count(0), count - 1);
    run(&mut bench, &mut tool, "delete", &Saved::Null).unwrap();
    assert_eq!(tool.tube_count(), 0);
    assert!(run(&mut bench, &mut tool, "delete", &Saved::Null).unwrap_err().contains("no live tubes"));
}

#[test]
fn merge_and_keep_separate_answer_when_done() {
    let (mut bench, mut tool) = up(TubeTool::default());
    assert!(run(&mut bench, &mut tool, "merge", &Saved::Null).unwrap_err().contains("no live tubes"));
    run(&mut bench, &mut tool, "draw", &along()).unwrap();
    let before = bench.doc.mesh(bench.doc.objects()[0]).unwrap().triangle_count();
    let said = run(&mut bench, &mut tool, "merge", &Saved::Null).unwrap();
    assert!(!said.is_empty());
    assert_eq!(tool.tube_count(), 0, "merged tubes are part of the model: {said}");
    assert!(bench.doc.mesh(bench.doc.objects()[0]).unwrap().triangle_count() > before - 1);
    assert_eq!(bench.doc.objects().len(), 1);

    run(&mut bench, &mut tool, "draw", &along()).unwrap();
    run(&mut bench, &mut tool, "keep_separate", &Saved::Null).unwrap();
    assert_eq!(bench.doc.objects().len(), 2, "its own object");
    assert_eq!(tool.tube_count(), 0);
}

#[test]
fn a_muscle_has_its_own_settings_and_width_is_the_panels_width() {
    let (mut bench, mut tool) = up(TubeTool::muscle());
    assert_eq!(tool.kind(), Kind::Muscle);
    let set = args([("width", 0.2.into()), ("swell", 0.3.into()), ("belly", 0.4.into()), ("thickness", 0.5.into()), ("depth", 0.2.into())]);
    let read = run(&mut bench, &mut tool, "settings", &set).unwrap();
    assert!((tool.settings().radius - 0.1).abs() < 1e-6, "half the width");
    assert!(read.contains("\"width\": 0.2") && read.contains("\"swell\": 0.3") && read.contains("\"depth\": 0.2"), "{read}");
    // A tube's setting is not a muscle's: it is passed over, not guessed at.
    run(&mut bench, &mut tool, "settings", &args([("radius", 5.0.into()), ("caps", "Flat".into())])).unwrap();
    assert!((tool.settings().radius - 0.1).abs() < 1e-6);
    let start = on_sphere(-0.3, -0.1);
    let path = args([("world_points", world(&[start, on_sphere(0.0, 0.05), on_sphere(0.3, 0.15)]))]);
    run(&mut bench, &mut tool, "draw", &path).unwrap();
    assert_eq!(tool.tube_count(), 1);
    assert_eq!(tool.tubes[0].state.settings.kind, Kind::Muscle);
}

#[test]
fn a_strap_is_laid_round_the_body_from_one_line_by_command() {
    let (mut bench, mut tool) = up(TubeTool::strap());
    let set = args([("width", 0.1.into()), ("thickness", 0.02.into()), ("edges", 0.5.into()), ("tip", "Round".into())]);
    run(&mut bench, &mut tool, "settings", &set).unwrap();
    let line = args([("world_points", world(&[Vec3::new(-0.8, 0.1, 0.0), Vec3::new(0.8, 0.1, 0.0)]))]);
    let said = run(&mut bench, &mut tool, "wrap", &line).unwrap();
    assert!(said.contains("shape 0"), "{said}");
    assert_eq!(tool.tube_count(), 1);
    let live = &tool.tubes[0];
    assert!(live.state.settings.closed && live.state.wrap.is_some());
    // Round the sphere at the line's height, the back too.
    assert!(live.state.points.iter().all(|p| (p.position.length() - 0.5).abs() < 0.01));
    assert!(live.state.points.iter().any(|p| p.position.z < -0.3), "round the back");
    assert!((live.state.settings.radius - 0.05).abs() < 1e-6, "half the width");
    bench.frame(&mut tool);
    // Tilted by a setting it re-lays; as a mesh it is a closed ring.
    run(&mut bench, &mut tool, "settings", &args([("width", 0.2.into())])).unwrap();
    assert!((tool.tubes[0].state.settings.radius - 0.1).abs() < 1e-6);
    // Too short a line, and one that misses the body, are refused with words, and make nothing.
    let short = args([("points", Saved::List(vec![Saved::numbers(&[0.5, 0.5]), Saved::numbers(&[0.5, 0.5])]))]);
    assert!(run(&mut bench, &mut tool, "wrap", &short).unwrap_err().contains("too short"));
    let miss = args([("points", Saved::List(vec![Saved::numbers(&[0.02, 0.02]), Saved::numbers(&[0.2, 0.02])]))]);
    assert!(run(&mut bench, &mut tool, "wrap", &miss).unwrap_err().contains("start on the model"));
    assert_eq!(tool.tube_count(), 1);
    // Keep Separate makes it an object: a closed ring.
    run(&mut bench, &mut tool, "keep_separate", &Saved::Null).unwrap();
    let ids = bench.doc.objects();
    assert_eq!(ids.len(), 2);
    let belt = bench.doc.mesh(ids[1]).unwrap().to_tri_mesh();
    assert_closed(&belt, "the belt as an object");
    assert_eq!(shells(&belt), 1);
}

#[test]
fn a_belt_stroke_that_comes_back_to_its_start_is_closed_by_settings() {
    let (mut bench, mut tool) = up(TubeTool::strap());
    let round: Vec<Vec3> = (0..=6)
        .map(|i| {
            let angle = i as f32 / 6.0 * std::f32::consts::PI;
            on_sphere(0.3 * angle.cos(), 0.3 * angle.sin() - 0.1)
        })
        .collect();
    run(&mut bench, &mut tool, "draw", &args([("world_points", world(&round))])).unwrap();
    assert!(!tool.settings().closed);
    let read = run(&mut bench, &mut tool, "settings", &args([("closed", true.into())])).unwrap();
    assert!(read.contains("\"closed\": true"), "{read}");
    assert!(tool.tubes[0].state.settings.closed);
}
