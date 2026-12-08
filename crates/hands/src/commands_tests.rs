//! What an agent can do with the Hand & Foot tool by command alone: set every slider, pose, curl one
//! finger, place it exactly, and accept it, down to a pair of hands made one at a time.

use glam::Vec3;
use sculpt_geom::{Aabb, EdgeCensus};
use sculpt_toolkit::testing::{Bench, cube};
use sculpt_toolkit::{ObjectId, Saved, Scene, Tool};

use crate::tool::{HandTool, Kind, Side};
use crate::{HandPose, HandShape};

fn up() -> (Bench, HandTool) {
    let mut bench = Bench::new();
    bench.add("Body", cube(0.5));
    let mut tool = HandTool::new();
    bench.enter(&mut tool);
    (bench, tool)
}

fn run<const N: usize>(bench: &mut Bench, tool: &mut HandTool, name: &str, fields: [(&str, Saved); N]) -> Result<String, String> {
    bench.command(tool, name, &Saved::fields(fields)).unwrap_or_else(|| panic!("the tool has no command {name}"))
}

/// An object's mesh in the world, as a box.
fn world_box(bench: &Bench, id: ObjectId) -> Aabb {
    let info = bench.doc.info(id).unwrap();
    let mut mesh = bench.doc.mesh(id).unwrap().to_tri_mesh();
    mesh.transform(&info.matrix());
    mesh.bounds()
}

#[test]
fn every_command_listed_is_answered_and_no_other() {
    let (mut bench, mut tool) = up();
    let offered = tool.commands();
    assert_eq!(offered.len(), 8);
    for command in offered {
        assert!(command.about.ends_with('.'), "{}", command.name);
        // An empty call is answered, with words or a reading; accept would make an object, so not that one.
        if command.name != "accept" {
            assert!(bench.command(&mut tool, command.name, &Saved::Null).is_some(), "{}", command.name);
        }
    }
    assert!(bench.command(&mut tool, "no_such_command", &Saved::Null).is_none());
}

#[test]
fn every_slider_is_set_by_name_in_one_step_and_read_back() {
    let (mut bench, mut tool) = up();
    let read = run(&mut bench, &mut tool, "settings", []).unwrap();
    assert!(read.contains("\"kind\": \"Hand\"") && read.contains("\"fingers\": 4") && read.contains("\"side\": \"Right\""), "{read}");
    let said = run(&mut bench, &mut tool, "settings", [
        ("fingers", 3.into()),
        ("thumb", false.into()),
        ("finger_length", 1.2.into()),
        ("finger_thickness", 1.5.into()),
        ("taper", 0.6.into()),
        ("spread", 0.5.into()),
        ("curl", 0.4.into()),
        ("knuckles", 0.7.into()),
        ("claws", 0.3.into()),
        ("thumb_length", 1.1.into()),
        ("thumb_angle", 0.8.into()),
        ("thumb_curl", 0.2.into()),
        ("palm_width", 1.3.into()),
        ("palm_length", 0.9.into()),
        ("palm_thickness", 1.4.into()),
        ("wrist_length", 0.6.into()),
        ("softness", 0.9.into()),
        ("detail", 150.into()),
    ])
    .unwrap();
    let h = tool.setup().hand;
    assert_eq!((h.fingers, h.thumb), (3, false));
    assert_eq!((h.finger_length, h.finger_thickness, h.taper, h.spread), (1.2, 1.5, 0.6, 0.5));
    assert_eq!((h.knuckles, h.claws, h.thumb_length, h.thumb_angle, h.thumb_curl), (0.7, 0.3, 1.1, 0.8, [0.2; 3]));
    assert_eq!((h.palm_width, h.palm_length, h.palm_thickness, h.wrist, h.softness), (1.3, 0.9, 1.4, 0.6, 0.9));
    assert_eq!(&h.curl[..3], &[[0.4; 3]; 3], "Curl sets the fingers there are");
    assert_eq!(h.curl[3], [0.0; 3]);
    assert_eq!(tool.detail(), 150.0);
    assert!(said.contains("\"wrist_length\": 0.6") && said.contains("\"curl_names\": [\"Index\", \"Middle\", \"Little\"]"), "{said}");
    // One step of the tool's own takes the whole call back.
    assert!(bench.undo(&mut tool));
    assert_eq!(tool.setup().hand, HandShape::default());
    assert!(!tool.can_undo(false));

    // Out of range is brought in as the slider would; a foot's setting on a hand is refused, and nothing set.
    run(&mut bench, &mut tool, "settings", [("finger_length", 9.0.into()), ("fingers", 40.into())]).unwrap();
    assert_eq!((tool.setup().hand.finger_length, tool.setup().hand.fingers), (1.8, 6));
    let wrong = run(&mut bench, &mut tool, "settings", [("arch", 0.2.into()), ("taper", 0.1.into())]).unwrap_err();
    assert!(wrong.contains("arch is a foot's setting") && wrong.contains("kind Foot"), "{wrong}");
    assert_ne!(tool.setup().hand.taper, 0.1);
    assert!(run(&mut bench, &mut tool, "settings", [("side", "Middle".into())]).unwrap_err().contains("Right, Left or Pair"));
}

#[test]
fn a_foot_has_its_own_sliders_set_with_its_kind_in_the_same_call() {
    let (mut bench, mut tool) = up();
    let said = run(&mut bench, &mut tool, "settings", [
        ("kind", "foot".into()),
        ("toes", 4.into()),
        ("arch", 0.9.into()),
        ("ankle_bend", (-0.5).into()),
        ("flat_sole", false.into()),
        ("curls", Saved::numbers(&[0.5, -0.3])),
    ])
    .unwrap();
    let f = tool.setup().foot;
    assert_eq!(tool.setup().kind, Kind::Foot);
    assert_eq!((f.toes, f.arch, f.ankle_bend, f.flat_sole), (4, 0.9, -0.5, false));
    assert_eq!(&f.curl[..3], &[0.5, -0.3, 0.0], "a shorter list leaves the rest");
    assert!(said.contains("\"kind\": \"Foot\"") && said.contains("\"toes\": 4") && !said.contains("fingers"), "{said}");
    assert!(run(&mut bench, &mut tool, "settings", [("palm_width", 1.0.into())]).unwrap_err().contains("hand's setting"));
    // The foot's poses and builds, as the panel's buttons.
    run(&mut bench, &mut tool, "pose", [("pose", "toes up".into())]).unwrap();
    assert!(tool.setup().foot.curl[0] < 0.0);
    run(&mut bench, &mut tool, "build", [("build", "Creature".into())]).unwrap();
    assert!(tool.setup().foot.claws > 0.0);
    assert!(run(&mut bench, &mut tool, "pose", [("pose", "Fist".into())]).unwrap_err().contains("not a foot's pose"));
    run(&mut bench, &mut tool, "finger", [("finger", "Big Toe".into()), ("curl", 0.8.into())]).unwrap();
    assert_eq!(tool.setup().foot.curl[0], 0.8);
    run(&mut bench, &mut tool, "reset", []).unwrap();
    assert_eq!(tool.setup().foot, crate::FootShape::default());
}

#[test]
fn poses_builds_and_each_finger_by_name_or_number() {
    let (mut bench, mut tool) = up();
    run(&mut bench, &mut tool, "pose", [("pose", "fist".into())]).unwrap();
    let mut fist = HandShape::default();
    HandPose::Fist.apply(&mut fist);
    assert_eq!(tool.setup().hand, fist);
    run(&mut bench, &mut tool, "build", [("build", "cartoon".into())]).unwrap();
    assert_eq!(tool.setup().hand.fingers, 3);
    assert_eq!(tool.setup().hand.curl, fist.curl, "a build keeps the pose");
    run(&mut bench, &mut tool, "reset", []).unwrap();
    // Each finger: by number, by its panel name, and the thumb.
    run(&mut bench, &mut tool, "finger", [("finger", 0.into()), ("curl", 0.9.into())]).unwrap();
    let said = run(&mut bench, &mut tool, "finger", [("finger", "ring".into()), ("curl", 0.5.into())]).unwrap();
    run(&mut bench, &mut tool, "finger", [("finger", "Thumb".into()), ("curl", 0.6.into())]).unwrap();
    let h = tool.setup().hand;
    assert_eq!((h.curl[0], h.curl[1], h.curl[2], h.thumb_curl), ([0.9; 3], [0.0; 3], [0.5; 3], [0.6; 3]));
    assert!(said.starts_with("Ring curl 0.50.") && said.contains("\"names\": [\"Index\", \"Middle\", \"Ring\", \"Little\"]"), "{said}");
    // Each was one step.
    assert!(bench.undo(&mut tool));
    assert_eq!(tool.setup().hand.thumb_curl, [0.0; 3]);
    // Words for a finger that is not there.
    assert!(run(&mut bench, &mut tool, "finger", [("finger", 7.into()), ("curl", 0.5.into())]).unwrap_err().contains("not there"));
    assert!(run(&mut bench, &mut tool, "finger", [("finger", "pinky".into())]).unwrap_err().contains("Index, Middle, Ring, Little"));
    assert!(run(&mut bench, &mut tool, "pose", [("pose", "Wave".into())]).unwrap_err().contains("Flat, Relaxed"));
}

#[test]
fn place_is_the_gizmos_step_with_exact_numbers() {
    let (mut bench, mut tool) = up();
    let said = run(&mut bench, &mut tool, "place", [
        ("position", Saved::numbers(&[1.0, 0.5, -0.25])),
        ("turn", Saved::numbers(&[0.0, 90.0, 0.0])),
        ("size", 0.6.into()),
    ])
    .unwrap();
    let at = tool.setup().hand_at;
    assert_eq!(at.position, Vec3::new(1.0, 0.5, -0.25));
    assert_eq!(at.scale, Vec3::splat(0.6));
    assert!((at.rotation * Vec3::X - Vec3::NEG_Z).length() < 1e-5, "turned a quarter about Y");
    assert!(said.contains("\"position\": [1, 0.5, -0.25]") && said.contains("\"size\": 0.6"), "{said}");
    // Mirror reflects it across X = 0.
    run(&mut bench, &mut tool, "place", [("mirror", true.into())]).unwrap();
    assert_eq!(tool.setup().hand_at.position, Vec3::new(-1.0, 0.5, -0.25));
    // Each a step of the tool's own.
    assert!(bench.undo(&mut tool));
    assert_eq!(tool.setup().hand_at.position, Vec3::new(1.0, 0.5, -0.25));
    assert!(run(&mut bench, &mut tool, "place", [("size", (-1.0).into())]).unwrap_err().contains("above 0"));
    assert!(run(&mut bench, &mut tool, "place", [("position", 3.into())]).unwrap_err().contains("[x, y, z]"));
}

/// The job this was built for: a left hand, then a right one, made one at a time by commands alone,
/// each named for its side, posed alike and placed as mirror images of each other.
#[test]
fn a_pair_of_hands_is_made_one_at_a_time_by_commands() {
    let (mut bench, mut tool) = up();
    run(&mut bench, &mut tool, "settings", [("kind", "Hand".into()), ("side", "Left".into()), ("detail", 100.into())]).unwrap();
    run(&mut bench, &mut tool, "pose", [("pose", "Relaxed".into())]).unwrap();
    run(&mut bench, &mut tool, "finger", [("finger", "Index".into()), ("curl", 0.0.into())]).unwrap();
    run(&mut bench, &mut tool, "place", [("position", Saved::numbers(&[0.9, 0.0, 0.0])), ("size", 0.5.into())]).unwrap();
    let said = run(&mut bench, &mut tool, "accept", []).unwrap();
    assert!(said.starts_with("Made a hand"), "{said}");
    assert!(bench.finished, "Accept puts the tool away, as the button does");
    let left = bench.doc.active();
    assert_eq!(bench.doc.info(left).unwrap().name, "Left Hand");

    // The app brings the tool up again for the next command; the settings are kept.
    bench.enter(&mut tool);
    assert_eq!(tool.setup().hand.curl[0], [0.0; 3]);
    run(&mut bench, &mut tool, "settings", [("side", "Right".into())]).unwrap();
    run(&mut bench, &mut tool, "place", [("position", Saved::numbers(&[-0.9, 0.0, 0.0])), ("size", 0.5.into())]).unwrap();
    run(&mut bench, &mut tool, "accept", []).unwrap();
    let right = bench.doc.active();
    assert_ne!(left, right);
    assert_eq!(bench.doc.info(right).unwrap().name, "Right Hand");
    assert_eq!(bench.doc.objects().len(), 3);

    // Mirror images across X = 0: the same box, reflected.
    let (l, r) = (world_box(&bench, left), world_box(&bench, right));
    assert!((l.min.x + r.max.x).abs() < 1e-3 && (l.max.x + r.min.x).abs() < 1e-3, "{l:?} {r:?}");
    assert!((l.min.y - r.min.y).abs() < 1e-3 && (l.max.z - r.max.z).abs() < 1e-3, "{l:?} {r:?}");
    assert!(l.min.x > 0.0 && r.max.x < 0.0, "each on its own side: {l:?} {r:?}");
    for id in [left, right] {
        let mesh = bench.doc.mesh(id).unwrap().to_tri_mesh();
        assert!(EdgeCensus::of(&mesh).is_closed());
        assert!(mesh.signed_volume() > 0.0, "wound outward");
    }
    // Each was one step of the scene's.
    assert!(bench.undo(&mut tool));
    assert_eq!(bench.doc.objects().len(), 2);
}

#[test]
fn a_pair_by_one_accept_is_two_hands() {
    let (mut bench, mut tool) = up();
    run(&mut bench, &mut tool, "settings", [("side", "pair".into()), ("detail", 100.into())]).unwrap();
    assert_eq!(tool.setup().side, Side::Pair);
    let said = run(&mut bench, &mut tool, "accept", []).unwrap();
    assert!(said.starts_with("Made a pair of hands"), "{said}");
    let ids = bench.doc.objects();
    let names: Vec<String> = ids[1..].iter().map(|&id| bench.doc.info(id).unwrap().name.to_string()).collect();
    assert_eq!(names, ["Right Hand", "Left Hand"]);
}
