//! Pairs that move together: drag the gizmo on "Right Hand" and "Left Hand"
//! goes with it, as its mirror image across the world's X = 0 plane.
//!
//! This is what the Hand & Foot tool's Pair makes: two objects, the left a
//! mirror of the right. They are found by name (a "Left" in one name and a
//! "Right" in the other, the rest the same), so it works for a pair made
//! long ago and loaded from a file, and for any figure whose parts are named
//! that way. What the twin does is what the dragged one does, reflected: it
//! moves by the reflected move, turns by the reflected turn and is resized
//! by the same ratios. So a pair that started as exact mirror images stays
//! so, and one that was posed apart keeps its pose, moving the mirrored way.
//!
//! Holding Alt as the handle is pressed moves the one object alone.

use glam::{Quat, Vec3};

use crate::gizmo::Placement;
use crate::scene::Scene;

/// An object that goes along with one being dragged.
pub(super) struct Twin {
    /// The twin's object.
    pub id: u64,
    /// Which of the dragged objects it follows: its place in the drag's list.
    pub follows: usize,
    /// Where the dragged object stood at the press.
    from: Placement,
    /// Where the twin stood at the press.
    start: Placement,
}

/// `name` with its "Left" made "Right" or the other way, in lower case: the
/// name its twin goes by. `None` if the name has neither word.
fn twin_name(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    let mut out = String::with_capacity(lower.len() + 1);
    let mut swapped = false;
    let mut word = String::new();
    let mut flush = |word: &mut String, out: &mut String, swapped: &mut bool| {
        if !*swapped && (word == "left" || word == "right") {
            out.push_str(if word == "left" { "right" } else { "left" });
            *swapped = true;
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in lower.chars() {
        if c.is_alphanumeric() {
            word.push(c);
        } else {
            flush(&mut word, &mut out, &mut swapped);
            out.push(c);
        }
    }
    flush(&mut word, &mut out, &mut swapped);
    swapped.then_some(out)
}

/// The objects that go along with the dragged `ids`: for each, the visible
/// object with the name of its twin, unless that is dragged already.
pub(super) fn twins_of(scene: &Scene, ids: &[u64]) -> Vec<Twin> {
    let mut twins: Vec<Twin> = Vec::new();
    for (follows, &id) in ids.iter().enumerate() {
        let Some(object) = scene.get(id) else { continue };
        let Some(name) = twin_name(&object.name) else { continue };
        let found = scene
            .objects
            .iter()
            .find(|o| o.visible && o.id != id && !ids.contains(&o.id) && !twins.iter().any(|t| t.id == o.id) && o.name.to_lowercase() == name);
        if let Some(twin) = found {
            twins.push(Twin { id: twin.id, follows, from: Placement::of(object), start: Placement::of(twin) });
        }
    }
    twins
}

/// A rotation reflected across the X = 0 plane.
fn mirrored(q: Quat) -> Quat {
    Quat::from_xyzw(q.x, -q.y, -q.z, q.w)
}

fn ratio(now: f32, was: f32) -> f32 {
    if was.abs() < 1e-9 { 1.0 } else { now / was }
}

/// Where a twin goes when the object it follows has been dragged to `now`.
fn follow(twin: &Twin, now: Placement) -> Placement {
    let moved = now.position - twin.from.position;
    let turned = now.rotation * twin.from.rotation.inverse();
    Placement {
        position: twin.start.position + Vec3::new(-moved.x, moved.y, moved.z),
        rotation: (mirrored(turned) * twin.start.rotation).normalize(),
        scale: twin.start.scale
            * Vec3::new(ratio(now.scale.x, twin.from.scale.x), ratio(now.scale.y, twin.from.scale.y), ratio(now.scale.z, twin.from.scale.z)),
    }
}

/// Puts each twin where the drag, now at `placements` (one per dragged
/// object), takes it.
pub(super) fn move_twins(scene: &mut Scene, twins: &[Twin], placements: &[Placement]) {
    for twin in twins {
        let Some(&now) = placements.get(twin.follows) else { continue };
        let to = follow(twin, now);
        if let Some(object) = scene.get_mut(twin.id) {
            to.apply(object);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Mesh;
    use crate::mesh::primitives::{self, Primitive};

    fn pair() -> (Scene, u64, u64) {
        let mut slot: Mesh = primitives::build(Primitive::Sphere, 500, 0.5);
        let mut scene = Scene::new("Right Hand");
        let right = scene.active_id();
        let left = scene.add("Left Hand", primitives::build(Primitive::Sphere, 500, 0.5), &mut slot);
        scene.get_mut(right).unwrap().position = Vec3::new(2.0, 1.0, 0.5);
        scene.get_mut(left).unwrap().position = Vec3::new(-2.0, 1.0, 0.5);
        (scene, right, left)
    }

    #[test]
    fn names_swap_left_and_right() {
        assert_eq!(twin_name("Right Hand").as_deref(), Some("left hand"));
        assert_eq!(twin_name("left_foot.001").as_deref(), Some("right_foot.001"));
        assert_eq!(twin_name("Hand"), None);
        assert_eq!(twin_name("Leftover"), None);
    }

    #[test]
    fn the_twin_is_found_by_name_and_not_when_it_is_dragged_too() {
        let (scene, right, left) = pair();
        let twins = twins_of(&scene, &[right]);
        assert_eq!(twins.iter().map(|t| t.id).collect::<Vec<_>>(), vec![left]);
        assert!(twins_of(&scene, &[right, left]).is_empty());
    }

    #[test]
    fn a_move_turn_and_resize_are_repeated_as_the_mirror_image() {
        let (mut scene, right, left) = pair();
        let twins = twins_of(&scene, &[right]);
        let from = Placement::of(scene.get(right).unwrap());
        let now = Placement {
            position: from.position + Vec3::new(1.0, 0.5, -0.25),
            rotation: Quat::from_rotation_y(0.7) * Quat::from_rotation_x(0.3),
            scale: Vec3::new(1.5, 1.0, 2.0),
        };
        move_twins(&mut scene, &twins, &[now]);
        let twin = Placement::of(scene.get(left).unwrap());
        let wanted = crate::gizmo::Placement {
            position: Vec3::new(-now.position.x, now.position.y, now.position.z),
            rotation: mirrored(now.rotation),
            scale: now.scale,
        };
        assert!((twin.position - wanted.position).length() < 1e-5);
        assert!(twin.rotation.angle_between(wanted.rotation) < 1e-5);
        assert!((twin.scale - wanted.scale).length() < 1e-5);
    }

    #[test]
    fn a_pair_posed_apart_keeps_its_pose() {
        let (mut scene, right, left) = pair();
        scene.get_mut(left).unwrap().position = Vec3::new(-3.0, 0.0, 0.0);
        let twins = twins_of(&scene, &[right]);
        let mut now = Placement::of(scene.get(right).unwrap());
        now.position += Vec3::new(0.5, 0.0, 1.0);
        move_twins(&mut scene, &twins, &[now]);
        assert!((scene.get(left).unwrap().position - Vec3::new(-3.5, 0.0, 1.0)).length() < 1e-5);
    }
}
