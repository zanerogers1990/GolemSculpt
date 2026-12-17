use sculpt_geom::{adjacency::connected_components, edge_census::EdgeCensus};
use sculpt_toolkit::Scene;
use sculpt_toolkit::testing::Bench;

use super::*;

fn closed(mesh: &TriMesh) {
    assert!(!mesh.is_empty());
    assert!(mesh.positions.iter().all(|p| p.is_finite()));
    let edges = EdgeCensus::of(mesh);
    assert!(edges.is_closed(), "{edges:?}");
    let components = connected_components(mesh.vertex_count(), &mesh.indices);
    if components.count != 1 {
        let mut bounds = vec![Aabb::EMPTY; components.count];
        for (&position, &group) in mesh.positions.iter().zip(&components.vertex_label) {
            if let Some(b) = bounds.get_mut(group as usize) {
                b.grow(position);
            }
        }
        panic!("Expected one connected surface. Parts: {:?}. Bounds: {bounds:?}", components.triangle_counts());
    }
    let signed_volume: f32 = (0..mesh.triangle_count())
        .map(|i| {
            let [a, b, c] = mesh.triangle(i);
            a.dot(b.cross(c))
        })
        .sum();
    assert!(signed_volume > 0.0, "surface must face outward");
}

#[test]
fn each_body_part_builds_a_single_closed_surface() {
    for part in [Part::FullBody, Part::Torso, Part::Legs, Part::Head] {
        let settings = Settings { part, ..Settings::default() };
        let parts = geometry(settings, BUILD_DETAIL, &|| false).unwrap();
        assert_eq!(parts.len(), 1);
        closed(&parts[0].1);
    }
}

#[test]
fn extreme_proportions_keep_the_limbs_attached() {
    for settings in [
        Settings {
            torso_length: 1.35, arm_length: 1.35, arm_thickness: 0.72,
            leg_length: 1.35, leg_thickness: 0.72, neck_length: 1.65, neck_width: 0.68, ..Settings::default()
        },
        Settings {
            shoulders: 0.76, torso_length: 0.75, arm_length: 0.70, arm_thickness: 1.40,
            leg_length: 0.70, leg_thickness: 1.36, head_length: 0.73, head_size: 1.40, ..Settings::default()
        },
    ] {
        closed(&geometry(settings, BUILD_DETAIL, &|| false).unwrap()[0].1);
    }
}

#[test]
fn standalone_head_has_an_adjustable_neck_below_the_jaw() {
    let settings = Settings { part: Part::Head, ..Settings::default() };
    let head = Figure::new(settings).mesh(BUILD_DETAIL, &|| false).unwrap();
    let neck_half_width = head.positions.iter().filter(|p| (p.y - 0.060).abs() < 0.006).map(|p| p.x.abs()).fold(0.0, f32::max);
    assert!(head.bounds().min.y.abs() < 0.005);
    assert!((0.041..0.064).contains(&neck_half_width));
    assert!(head.bounds().max.x > neck_half_width * 1.5);

    let taller = Figure::new(Settings { neck_length: 1.4, ..settings });
    assert!((taller.crown.y - Figure::new(settings).crown.y - 0.143 * 0.4).abs() < 1e-5);
}

#[test]
fn independent_arm_and_leg_poses_build_a_connected_action_pose() {
    let mut settings = Settings::default();
    let mut pose = settings.pose(Side::Right);
    pose.leg.ankle = 45.0;
    settings.set_pose(Side::Right, pose);
    let [(left, left_forward), (right, right_forward)] = figure::ankle_guides(settings);
    assert!(settings.symmetrical());
    assert_eq!(left, right * Vec3::new(-1.0, 1.0, 1.0));
    assert!((left_forward.x + right_forward.x).abs() < 1e-5);
    assert!((right_forward.x - right_forward.z).abs() < 1e-5);

    settings.set_mirror_pose(Side::Right, false);
    pose.arm = ArmPose { spread: 98.0, forward: 10.0, elbow: 72.0 };
    pose.leg = LegPose { spread: 27.0, forward: 48.0, knee: 90.0, ankle: 45.0 };
    settings.set_pose(Side::Right, pose);
    assert!(!settings.symmetrical());
    let [_, (raised, _)] = figure::ankle_guides(settings);
    assert!(raised.y > right.y + 0.18);
    for detail in [PREVIEW_DETAIL, BUILD_DETAIL] {
        closed(&geometry(settings, detail, &|| false).unwrap()[0].1);
    }
}

#[test]
fn horns_use_all_profiles_and_a_waist_strap_is_a_separate_mesh() {
    for profile in Profile::ALL {
        let mut settings = Settings { part: Part::Horn, ..Settings::default() };
        settings.horn.profile = profile.radii();
        settings.horn.twist = 180.0;
        closed(&geometry(settings, BUILD_DETAIL, &|| false).unwrap()[0].1);
    }
    let settings = Settings { head_horns: true, waist_strap: true, ..Settings::default() };
    let parts = geometry(settings, BUILD_DETAIL, &|| false).unwrap();
    assert_eq!(parts.iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["Full Body", "Waist Strap", "Left Horn", "Right Horn"]);
    parts.iter().for_each(|(_, mesh)| closed(mesh));
}

#[test]
fn creating_a_horn_adds_a_sculptable_object_and_requests_brush_mode() {
    let mut bench = Bench::new();
    let mut tool = BodyTool::default();
    bench.enter(&mut tool);
    let args = Saved::fields([("part", "Horn".into()), ("horn_profile", "Diamond".into())]);
    assert!(bench.command(&mut tool, "settings", &args).unwrap().is_ok());
    assert!(bench.command(&mut tool, "create", &Saved::default()).unwrap().is_ok());
    assert!(bench.finished);
    assert_eq!(bench.doc.active_info().unwrap().name, "Horn");
}

#[test]
fn facial_shapes_are_optional_closed_meshes_seated_on_the_head() {
    for (head_size, head_width, ear_point, nose_projection) in [(0.73, 0.70, 0.0, 0.50), (1.0, 1.0, 0.5, 1.0), (1.40, 1.40, 1.0, 1.85)] {
        let mut s = Settings { part: Part::Head, head_size, head_width, head_ears: true, head_nose: true, ..Settings::default() };
        s.ear.point = ear_point;
        s.nose.projection = nose_projection;
        let figure = Figure::new(s);
        let parts = geometry(s, BUILD_DETAIL, &|| false).unwrap();
        assert_eq!(parts.iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["Head", "Left Ear", "Right Ear", "Nose"]);
        for (name, part) in &parts[1..] {
            closed(part);
            assert!(part.positions.iter().any(|&p| figure.contains_core(p)), "{name} missed the head");
            assert!(part.positions.iter().any(|&p| !figure.contains_core(p)), "{name} is buried");
        }
        assert!((parts[1].1.bounds().min.x + parts[2].1.bounds().max.x).abs() < 1e-5);
    }
}

#[test]
fn standalone_nose_can_be_clicked_onto_an_existing_sculpt_and_built_there() {
    let mut bench = Bench::new();
    let figure = Figure::new(Settings { part: Part::Head, ..Settings::default() });
    let target = bench.add("Sculpt", figure.mesh(PREVIEW_DETAIL, &|| false).unwrap());
    let mut tool = BodyTool::default();
    bench.enter(&mut tool);
    let args = Saved::fields([("part", "Nose".into())]);
    assert!(bench.command(&mut tool, "settings", &args).unwrap().is_ok());
    let px = bench.px(Vec3::new(0.018, 0.22, 0.09));
    let hit = bench.doc.raycast(&bench.env.view.ray(px)).unwrap();
    bench.click(&mut tool, px, Button::Left);
    let seat = tool.settings.face_placement.unwrap();
    assert!(seat.position.distance(hit.position) < 1e-5);
    assert!((seat.rotation * Vec3::Z).dot(hit.normal) > 0.999);
    assert!(bench.command(&mut tool, "create", &Saved::default()).unwrap().is_ok());
    assert_eq!(bench.doc.undo_steps(), 1);
    assert_eq!(bench.doc.info(target).unwrap().name, "Sculpt");
    let nose = bench.doc.active_info().unwrap();
    assert_eq!(nose.name, "Nose");
    assert_eq!(nose.placement, seat);
    assert!(bench.finished);
}
