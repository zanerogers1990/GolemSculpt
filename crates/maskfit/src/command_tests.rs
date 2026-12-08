//! What an agent can do with Mask Fit by command alone: check, set, refit.

use sculpt_toolkit::testing::Bench;
use sculpt_toolkit::{Saved, Scene, Tool};

use crate::MaskFit;
use crate::tool_tests::bench;

fn run(bench: &mut Bench, tool: &mut MaskFit, name: &str, with: &Saved) -> Result<String, String> {
    bench.command(tool, name, with).unwrap_or_else(|| panic!("the tool has no command {name}"))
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
fn every_command_listed_is_answered_and_no_other() {
    let (mut bench, mut tool) = bench();
    for command in tool.commands() {
        assert!(command.about.ends_with('.'), "{}", command.name);
        if command.name != "done" {
            assert!(bench.command(&mut tool, command.name, &Saved::Null).is_some(), "{}", command.name);
        }
    }
    assert!(bench.command(&mut tool, "no_such_command", &Saved::Null).is_none());
    run(&mut bench, &mut tool, "done", &Saved::Null).unwrap();
    assert!(bench.finished);
}

#[test]
fn the_check_answers_the_thin_wall_and_the_close_inside_as_numbers() {
    let (mut bench, mut tool) = bench();
    // Defaults: 3 mm gap, 2 mm wall; the shell's wall is 1.5 mm and its inside 1 mm off the face.
    let said = run(&mut bench, &mut tool, "check", &Saved::Null).unwrap();
    assert!(said.contains("\"head\": \"Head\"") && said.contains("\"mask\": \"Mask\""), "{said}");
    assert!((number(&said, "thinnest_wall_mm") - 1.5).abs() < 0.1, "{said}");
    assert!(number(&said, "thin_points") > 0.0 && number(&said, "close_points") > 0.0, "{said}");
    assert!((number(&said, "closest_to_face_mm") - 1.0).abs() < 0.1, "{said}");
    assert_eq!(number(&said, "into_face_points"), 0.0);
    assert!(said.contains("refit") && said.contains("thicken"), "{said}");
    assert!(said.contains("\"thinnest_at\": ["), "{said}");
    // Settings given with the check are set first: at 1 mm both are fine.
    let fine = Saved::fields([("gap_mm", 1.0_f32.into()), ("min_wall_mm", 1.0_f32.into())]);
    let said = run(&mut bench, &mut tool, "check", &fine).unwrap();
    assert_eq!((number(&said, "thin_points"), number(&said, "close_points")), (0.0, 0.0), "{said}");
    assert!(said.contains("at least 1.5 mm everywhere") && said.contains("clear of the face"), "{said}");
    assert_eq!(bench.doc.undo_steps(), 0, "looking changes nothing");
}

#[test]
fn settings_are_read_and_set_by_name_and_kept_in_range() {
    let (mut bench, mut tool) = bench();
    let head = bench.doc.objects()[0];
    let said = run(&mut bench, &mut tool, "settings", &Saved::Null).unwrap();
    assert_eq!(said, format!("{{\"gap_mm\": 3, \"min_wall_mm\": 2, \"head\": \"Head\", \"head_id\": {}}}", head.0));
    // The head by its id, as get_state gives it.
    let by_id = run(&mut bench, &mut tool, "settings", &Saved::fields([("head", (head.0 as f64).into())])).unwrap();
    assert!(by_id.contains("\"head\": \"Head\""), "{by_id}");
    let set = Saved::fields([("gap_mm", 40.0_f32.into()), ("min_wall_mm", 0.8_f32.into()), ("head", "head".into())]);
    let said = run(&mut bench, &mut tool, "settings", &set).unwrap();
    assert!(said.starts_with("{\"gap_mm\": 15, \"min_wall_mm\": 0.8, \"head\": \"Head\""), "{said}");
    assert_eq!(tool.settings().gap_mm, 15.0);
    let wrong = run(&mut bench, &mut tool, "settings", &Saved::fields([("head", "Nobody".into())])).unwrap_err();
    assert!(wrong.contains("\"Head\""), "{wrong}");
    let mask_itself = run(&mut bench, &mut tool, "settings", &Saved::fields([("head", "Mask".into())])).unwrap_err();
    assert!(mask_itself.contains("not the mask itself"), "{mask_itself}");
}

#[test]
fn refit_by_command_is_the_buttons_one_undo_step_and_rechecks() {
    let (mut bench, mut tool) = bench();
    let mask = bench.doc.active();
    let before = bench.doc.mesh(mask).unwrap().positions.to_vec();
    let said = run(&mut bench, &mut tool, "refit", &Saved::fields([("gap_mm", 0.5_f32.into())])).unwrap();
    assert!(said.starts_with("Refitted the inside: ") && said.contains("Check now: {"), "{said}");
    assert!((number(&said, "closest_to_face_mm") - 0.5).abs() < 0.1, "{said}");
    let half = before.len() / 2;
    let after = bench.doc.mesh(mask).unwrap().positions.to_vec();
    assert!(after[..half].iter().all(|p| (p.length() - 10.05).abs() < 0.01));
    assert_eq!(&after[half..], &before[half..], "the outside stays");
    assert_eq!(bench.doc.undo_steps(), 1);
    let (status, ok) = bench.status.clone().unwrap();
    assert!(ok && status.starts_with("Refitted the inside: "), "{status}");
}

#[test]
fn without_a_head_the_commands_say_what_is_needed() {
    let mut bench = Bench::new();
    bench.add("Mask", crate::tool_tests::ball(1.0, false));
    let mut tool = MaskFit::default();
    bench.enter(&mut tool);
    assert!(run(&mut bench, &mut tool, "check", &Saved::Null).unwrap_err().starts_with("Needs the head"));
    assert!(run(&mut bench, &mut tool, "refit", &Saved::Null).unwrap_err().starts_with("Needs the head"));
    assert!(run(&mut bench, &mut tool, "settings", &Saved::fields([("head", "Head".into())])).unwrap_err().contains("no other object"));
    assert_eq!(bench.doc.undo_steps(), 0);
}
