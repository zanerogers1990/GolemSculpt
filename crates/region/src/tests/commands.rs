//! What an agent can do with Extract, Mask and Hide by command alone: the same
//! masks, hides and extracts as the drags and buttons.

use sculpt_toolkit::testing::Bench;
use sculpt_toolkit::{Command, Saved, Scene, Tool};

use super::{assert_closed, bench, hidden_count, mask, positions, status, wholly};
use crate::{Extract, Region};

fn run(bench: &mut Bench, tool: &mut dyn Tool, name: &str, with: &Saved) -> Result<String, String> {
    bench.command(tool, name, with).unwrap_or_else(|| panic!("{} has no command {name}", tool.info().id))
}

fn window(points: &[[f32; 2]]) -> Saved {
    Saved::List(points.iter().map(|p| Saved::numbers(p)).collect())
}

fn world(points: &[[f32; 3]]) -> Saved {
    Saved::List(points.iter().map(|p| Saved::numbers(p)).collect())
}

/// The left half of the window, and so of the ball, with its middle seam.
fn left_half() -> Saved {
    Saved::fields([("points", window(&[[0.0, 0.0], [0.504, 1.0]]))])
}

/// The number `field` holds in a JSON answer.
fn number(text: &str, field: &str) -> f32 {
    let key = format!("\"{field}\": ");
    let at = text.find(&key).unwrap_or_else(|| panic!("no {field} in {text}")) + key.len();
    let rest = &text[at..];
    let end = rest.find([',', '}']).unwrap();
    rest[..end].trim().parse().unwrap_or_else(|_| panic!("{field} is not a number in {text}"))
}

#[test]
fn every_command_listed_is_answered_and_trim_and_split_offer_none() {
    fn answers_all(tool: &mut dyn Tool) {
        let mut bench = Bench::new();
        bench.add("Ball", crate::testing::sphere(3, 1.0));
        bench.enter(tool);
        assert!(!tool.commands().is_empty(), "{}", tool.info().id);
        for command in tool.commands() {
            assert!(command.about.ends_with('.'), "{}.{}", tool.info().id, command.name);
            assert!(bench.command(tool, command.name, &Saved::Null).is_some(), "{}.{}", tool.info().id, command.name);
        }
        assert!(bench.command(tool, "no_such_command", &Saved::Null).is_none());
    }
    answers_all(&mut Region::mask());
    answers_all(&mut Region::hide());
    answers_all(&mut Extract::default());
    for mut tool in [Region::trim(), Region::split()] {
        assert!(tool.commands().is_empty(), "the MCP server's cut does these");
        let mut bench = Bench::new();
        assert!(bench.command(&mut tool, "draw", &Saved::Null).is_none());
    }
}

#[test]
fn a_box_by_command_masks_what_the_same_drag_does_and_undoes_in_one_step() {
    let (mut bench, mut tool, ball) = bench(Region::mask());
    let said = run(&mut bench, &mut tool, "draw", &left_half()).unwrap();
    assert!(said.starts_with("Masked "), "{said}");
    let masked = mask(&bench, ball);
    for (p, m) in positions(&bench, ball).iter().zip(&masked) {
        assert_eq!(*m > 0.5, p.x <= 1e-4, "{p}");
    }
    assert_eq!(bench.doc.undo_steps(), 1);
    assert_eq!(status(&bench), (said.as_str(), true), "said on the status line too");

    // Unmask the top of it again, then everything else (Shift's outside).
    let top = Saved::fields([("world_points", world(&[[-3.0, 0.55, 0.0], [3.0, 3.0, 0.0]])), ("unmask", true.into())]);
    run(&mut bench, &mut tool, "draw", &top).unwrap();
    // Through the camera as it is: the near side of the ball reaches a little higher on screen.
    assert!(mask(&bench, ball).iter().zip(positions(&bench, ball)).all(|(m, p)| *m == 0.0 || p.y < 0.8));
    assert!(mask(&bench, ball).iter().zip(positions(&bench, ball)).any(|(m, p)| *m == 1.0 && p.y < 0.0));
    let outside = Saved::fields([("points", window(&[[0.0, 0.0], [0.504, 1.0]])), ("outside", true.into())]);
    run(&mut bench, &mut tool, "draw", &outside).unwrap();
    assert!(mask(&bench, ball).iter().zip(positions(&bench, ball)).all(|(m, p)| *m == 1.0 || p.x <= 1e-4));

    // Invert and clear are the panel's buttons.
    run(&mut bench, &mut tool, "invert_all", &Saved::Null).unwrap();
    assert_eq!(run(&mut bench, &mut tool, "clear_all", &Saved::Null).unwrap(), "Cleared the mask.");
    assert!(mask(&bench, ball).iter().all(|m| *m == 0.0));
    assert_eq!(run(&mut bench, &mut tool, "clear_all", &Saved::Null).unwrap(), "Nothing is masked.");
}

#[test]
fn a_lasso_of_world_points_masks_inside_it_and_a_line_or_too_few_points_is_refused() {
    let (mut bench, mut tool, ball) = bench(Region::mask());
    // A square round the ball's middle, in the world, looked at down the Z axis.
    let square = world(&[[-0.3, -0.3, 0.0], [0.3, -0.3, 0.0], [0.3, 0.3, 0.0], [-0.3, 0.3, 0.0]]);
    let lasso = Saved::fields([("shape", "lasso".into()), ("world_points", square)]);
    run(&mut bench, &mut tool, "draw", &lasso).unwrap();
    let masked: Vec<_> = positions(&bench, ball).into_iter().zip(mask(&bench, ball)).filter(|(_, m)| *m > 0.0).collect();
    assert!(!masked.is_empty());
    assert!(masked.iter().all(|(p, _)| p.x.abs() < 0.35 && p.y.abs() < 0.35), "front and back, inside the square only");
    assert!(masked.iter().any(|(p, _)| p.z > 0.9) && masked.iter().any(|(p, _)| p.z < -0.9));

    let steps = bench.doc.undo_steps();
    let line = Saved::fields([("shape", "line".into()), ("points", window(&[[0.0, 0.5], [1.0, 0.5]]))]);
    assert!(run(&mut bench, &mut tool, "draw", &line).unwrap_err().contains("not a line"));
    let two = Saved::fields([("shape", "lasso".into()), ("points", window(&[[0.0, 0.5], [1.0, 0.5]]))]);
    assert!(run(&mut bench, &mut tool, "draw", &two).unwrap_err().contains("three"));
    assert!(run(&mut bench, &mut tool, "draw", &Saved::Null).unwrap_err().contains("world_points or points"));
    assert_eq!(bench.doc.undo_steps(), steps, "nothing changed");
}

#[test]
fn hide_by_command_hides_shows_and_refuses_to_hide_everything() {
    let (mut bench, mut tool, ball) = bench(Region::hide());
    let said = run(&mut bench, &mut tool, "draw", &left_half()).unwrap();
    assert!(said.starts_with("Hid "), "{said}");
    let left = wholly(&bench, ball, |p| p.x <= 1e-4);
    assert_eq!(hidden_count(&bench, ball), left.iter().filter(|l| **l).count());

    let swapped = run(&mut bench, &mut tool, "invert", &Saved::Null).unwrap();
    assert!(swapped.starts_with("Swapped"), "{swapped}");
    assert_eq!(run(&mut bench, &mut tool, "show_all", &Saved::Null).unwrap(), "Everything is showing again.");
    assert_eq!(hidden_count(&bench, ball), 0);

    let everything = Saved::fields([("points", window(&[[0.0, 0.0], [1.0, 1.0]]))]);
    assert!(run(&mut bench, &mut tool, "draw", &everything).unwrap_err().contains("whole object"));
    assert_eq!(hidden_count(&bench, ball), 0);
}

#[test]
fn extract_settings_are_read_and_set_by_name_in_the_scenes_units() {
    let (mut bench, mut tool, _) = bench(Extract::default());
    let said = run(&mut bench, &mut tool, "settings", &Saved::Null).unwrap();
    // The unit ball: a share of 1 is 1 long.
    assert!(said.starts_with("{\"thickness\": 0.06, "), "{said}");
    assert!(said.contains("\"preview_triangles\": 0") && said.contains("\"problem\": \"Nothing masked - paint a mask first.\""), "{said}");
    let set = Saved::fields([
        ("thickness", 0.2_f32.into()),
        ("offset", (-9.0_f32).into()),
        ("border_smoothing", 50.into()),
        ("edge_falloff", 0.5_f32.into()),
        ("extract_unmasked", true.into()),
    ]);
    let said = run(&mut bench, &mut tool, "settings", &set).unwrap();
    assert!((number(&said, "thickness") - 0.2).abs() < 1e-5, "{said}");
    assert!((number(&said, "offset") + 0.25).abs() < 1e-5, "kept in the slider's range: {said}");
    assert_eq!(number(&said, "border_smoothing"), 20.0);
    assert!(said.contains("\"extract_unmasked\": true"), "{said}");
    // Nothing masked, so extracting the unmasked area takes the whole ball.
    assert!(number(&said, "preview_triangles") > 1000.0, "{said}");
    let both = Saved::fields([("thickness", 0.2_f32.into()), ("thickness_mm", 2.0_f32.into())]);
    assert!(run(&mut bench, &mut tool, "settings", &both).unwrap_err().contains("not both"));
    assert_eq!(bench.doc.undo_steps(), 0, "settings change nothing in the scene");
}

#[test]
fn a_mask_drawn_by_command_is_extracted_by_command_into_one_new_object() {
    let (mut bench, mut masker, ball) = bench(Region::mask());
    // Nothing masked yet: words, and nothing made.
    let mut tool = Extract::default();
    bench.enter(&mut tool);
    assert_eq!(run(&mut bench, &mut tool, "extract", &Saved::Null).unwrap_err(), "Nothing masked - paint a mask first.");
    assert_eq!(bench.doc.objects().len(), 1);

    bench.enter(&mut masker);
    let top = Saved::fields([("world_points", world(&[[-2.0, 0.35, 0.0], [2.0, 2.0, 0.0]]))]);
    run(&mut bench, &mut masker, "draw", &top).unwrap();
    assert!(positions(&bench, ball).iter().zip(mask(&bench, ball)).all(|(p, m)| m == 0.0 || p.y > 0.2));

    bench.enter(&mut tool);
    let said = run(&mut bench, &mut tool, "extract", &Saved::fields([("thickness", 0.1_f32.into())])).unwrap();
    assert!(said.starts_with("Extracted \"Ball Extract\": "), "{said}");
    let objects = bench.doc.objects();
    assert_eq!(objects.len(), 2);
    let made = bench.doc.info(objects[1]).unwrap();
    assert_eq!((made.name, made.active), ("Ball Extract", true));
    assert_closed(&bench, objects[1]);
    let shell = bench.doc.bounds(objects[1]);
    assert!(shell.min.y > 0.1 && shell.max.y > 1.0 && shell.max.y < 1.15, "{shell:?}");
    assert!(bench.finished, "put away, as Accept does");
    assert!(bench.undo(&mut tool));
    assert_eq!(bench.doc.objects(), vec![ball]);
}

#[test]
fn extract_takes_the_mask_as_it_is_at_the_command_not_as_it_was_last_looked_at() {
    let (mut bench, mut tool, ball) = bench(Extract::default());
    // A look with nothing masked, then a mask straight after (well inside the look timer).
    run(&mut bench, &mut tool, "settings", &Saved::Null).unwrap();
    let top: Vec<f32> = positions(&bench, ball).iter().map(|p| if p.y > 0.3 { 1.0 } else { 0.0 }).collect();
    bench.call(|cx| cx.commit("Mask", vec![Command::Mask { object: ball, mask: top }]));
    let said = run(&mut bench, &mut tool, "extract", &Saved::Null).unwrap();
    assert!(said.starts_with("Extracted "), "{said}");
}
