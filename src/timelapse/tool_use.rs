//! Tool use, as the timelapse sees it.
//!
//! The activity gate (activity.rs) opens when the model changes: a stroke, a
//! gizmo drag, a step on the undo history. A tool such as Tube, Hand & Foot or
//! Lathe changes nothing of the model while it is being used. The shape being
//! drawn, posed or turned is a preview the tool shows over the model, and the
//! model only changes at Accept. Left alone, the video would sit still through
//! the whole of the work and then jump when it was over.
//!
//! This is the one place that reads tool use. Every tool shows its work the
//! same way (a list of preview meshes in `sculpt_toolkit::Draw`), so one
//! watch over that list covers all of them, and a tool written tomorrow with
//! no word to the timelapse. A preview that is new, remade or moved is the
//! tool being used: it opens the gate where it is, the way a dab does, and
//! the camera leans toward it. One that sits still is not, so a tool left up
//! while the artist thinks costs the video nothing.
//!
//! Orbiting the view is not tool use. Some tools turn their own guide to face
//! the camera, which moves a preview without anyone having touched it, so a
//! preview that only moved while the camera was moving is ignored. The same
//! reason the gate ignores the pointer: it cannot tell work from looking.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use glam::{Mat4, Vec3};
use sculpt_toolkit::PreviewDraw;

use crate::mesh::bvh::Aabb;

/// A tool did something to what it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    /// The middle of what changed, in the world: where the work is.
    pub at: Vec3,
}

/// What one preview looked like a frame ago.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    mesh: u64,
    version: u64,
    /// The placements, run together into one number.
    places: u64,
}

/// A preview mesh's own bounds, found once per version of it.
type Local = Aabb;

#[derive(Default)]
pub struct Watch {
    last: Vec<Seen>,
    /// Bounds of each mesh at the version last seen; kept only for meshes
    /// still shown.
    bounds: HashMap<(u64, u64), Local>,
    /// The world bounds of everything the tools show now.
    shown: Option<Aabb>,
}

fn place_hash(transforms: &[Mat4]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for m in transforms {
        for v in m.to_cols_array() {
            v.to_bits().hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn mesh_bounds(draw: &PreviewDraw) -> Local {
    let mut bounds = Aabb::EMPTY;
    for p in &draw.mesh.data().positions {
        bounds.grow(*p);
    }
    bounds
}

/// `bounds` carried through `m`, as the box round its eight corners.
fn moved(bounds: &Aabb, m: &Mat4) -> Aabb {
    let mut out = Aabb::EMPTY;
    for i in 0..8 {
        let corner = Vec3::new(
            if i & 1 == 0 { bounds.min.x } else { bounds.max.x },
            if i & 2 == 0 { bounds.min.y } else { bounds.max.y },
            if i & 4 == 0 { bounds.min.z } else { bounds.max.z },
        );
        out.grow(m.transform_point3(corner));
    }
    out
}

impl Watch {
    /// One frame of the tools' previews, `camera_moved` saying whether the
    /// view turned, moved or zoomed since the last. Gives back what changed,
    /// if anything did that counts.
    pub fn step(&mut self, draws: &[PreviewDraw], camera_moved: bool) -> Option<Change> {
        let now: Vec<Seen> = draws
            .iter()
            .map(|d| Seen { mesh: d.mesh.id(), version: d.mesh.version(), places: place_hash(&d.transforms) })
            .collect();

        let mut shown = Aabb::EMPTY;
        let mut touched = Aabb::EMPTY;
        let mut kept: HashMap<(u64, u64), Local> = HashMap::new();
        for (index, draw) in draws.iter().enumerate() {
            let seen = now[index];
            let local = *kept
                .entry((seen.mesh, seen.version))
                .or_insert_with(|| self.bounds.get(&(seen.mesh, seen.version)).copied().unwrap_or_else(|| mesh_bounds(draw)));
            if local.is_empty() {
                continue;
            }
            let Some(first) = draw.transforms.first() else { continue };
            let here = moved(&local, first);
            shown = Aabb::union(shown, here);

            let before = self.last.get(index);
            let reshaped = before.is_none_or(|b| (b.mesh, b.version) != (seen.mesh, seen.version));
            let placed = before.is_none_or(|b| b.places != seen.places);
            if reshaped || (placed && !camera_moved) {
                touched = Aabb::union(touched, here);
            }
        }
        self.bounds = kept;
        self.last = now;
        self.shown = (!shown.is_empty()).then_some(shown);
        (!touched.is_empty()).then(|| Change { at: touched.center() })
    }

    /// The box round everything the tools show, in the world: the subject of
    /// a shot when the work is a preview that is not in the scene yet.
    pub fn bounds(&self) -> Option<Aabb> {
        self.shown
    }

    /// Forgets what was shown, so the next preview counts as new: a tool put
    /// away and brought up again starts from nothing.
    pub fn clear(&mut self) {
        *self = Watch::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sculpt_geom::TriMesh;
    use sculpt_toolkit::{Preview, Style};

    fn triangle(at: Vec3) -> TriMesh {
        TriMesh::new(vec![at, at + Vec3::X, at + Vec3::Y], vec![0, 1, 2])
    }

    fn draw(preview: &Preview, at: Vec3) -> PreviewDraw {
        PreviewDraw {
            mesh: preview.clone(),
            style: Style::solid(sculpt_toolkit::Color32::WHITE),
            transforms: vec![Mat4::from_translation(at)],
        }
    }

    #[test]
    fn a_new_preview_is_tool_use_where_it_is() {
        let mut watch = Watch::default();
        let preview = Preview::from_mesh(triangle(Vec3::new(10.0, 0.0, 0.0)));
        let change = watch.step(&[draw(&preview, Vec3::ZERO)], false).expect("a preview came up");
        assert!((change.at - Vec3::new(10.5, 0.5, 0.0)).length() < 1e-5, "{:?}", change.at);
        let bounds = watch.bounds().unwrap();
        assert_eq!((bounds.min, bounds.max), (Vec3::new(10.0, 0.0, 0.0), Vec3::new(11.0, 1.0, 0.0)));
    }

    #[test]
    fn a_preview_that_sits_still_is_not() {
        let mut watch = Watch::default();
        let preview = Preview::from_mesh(triangle(Vec3::ZERO));
        assert!(watch.step(&[draw(&preview, Vec3::ZERO)], false).is_some());
        for _ in 0..5 {
            assert_eq!(watch.step(&[draw(&preview, Vec3::ZERO)], false), None);
        }
    }

    #[test]
    fn a_remade_preview_is_tool_use() {
        let mut watch = Watch::default();
        let mut preview = Preview::from_mesh(triangle(Vec3::ZERO));
        watch.step(&[draw(&preview, Vec3::ZERO)], false);
        preview.set(triangle(Vec3::new(0.0, 5.0, 0.0)));
        // Even while the view is turning: a new shape is not the camera's doing.
        let change = watch.step(&[draw(&preview, Vec3::ZERO)], true).expect("the tube grew");
        assert!(change.at.y > 5.0);
    }

    #[test]
    fn a_preview_moved_by_hand_counts_but_one_moved_by_the_camera_does_not() {
        let mut watch = Watch::default();
        let preview = Preview::from_mesh(triangle(Vec3::ZERO));
        watch.step(&[draw(&preview, Vec3::ZERO)], false);
        // The hand is dragged along.
        let change = watch.step(&[draw(&preview, Vec3::new(3.0, 0.0, 0.0))], false);
        assert_eq!(change.map(|c| c.at.x > 3.0), Some(true));
        // A guide that turns to face an orbiting camera.
        assert_eq!(watch.step(&[draw(&preview, Vec3::new(3.0, 1.0, 0.0))], true), None);
        // And the next still frame is quiet, not a late report of that move.
        assert_eq!(watch.step(&[draw(&preview, Vec3::new(3.0, 1.0, 0.0))], false), None);
    }

    #[test]
    fn only_what_changed_says_where_the_work_is() {
        let mut watch = Watch::default();
        let model = Preview::from_mesh(triangle(Vec3::ZERO));
        let mut tube = Preview::from_mesh(triangle(Vec3::new(0.0, 0.0, 20.0)));
        watch.step(&[draw(&model, Vec3::ZERO), draw(&tube, Vec3::ZERO)], false);
        tube.set(triangle(Vec3::new(0.0, 0.0, 30.0)));
        let change = watch.step(&[draw(&model, Vec3::ZERO), draw(&tube, Vec3::ZERO)], false).unwrap();
        assert!(change.at.z > 29.0, "{:?}", change.at);
        // The box round everything still takes in both.
        let bounds = watch.bounds().unwrap();
        assert!(bounds.min.z <= 0.0 && bounds.max.z >= 30.0);
    }

    #[test]
    fn nothing_shown_is_nothing_and_a_tool_brought_up_again_starts_afresh() {
        let mut watch = Watch::default();
        assert_eq!(watch.step(&[], false), None);
        assert!(watch.bounds().is_none());
        let preview = Preview::from_mesh(triangle(Vec3::ZERO));
        assert!(watch.step(&[draw(&preview, Vec3::ZERO)], false).is_some());
        // Put away: the previews go.
        assert_eq!(watch.step(&[], false), None);
        assert!(watch.bounds().is_none());
        // Brought up with the same preview: it is shown again, which is use.
        assert!(watch.step(&[draw(&preview, Vec3::ZERO)], false).is_some());
        watch.clear();
        assert!(watch.step(&[draw(&preview, Vec3::ZERO)], false).is_some());
    }
}
