//! What the Claude bridge asks of the rig: spheres placed, moved and sized by
//! position instead of by pointer (`app/bridge/building.rs`). Positions and
//! radii go in and out in the world's units; the rig keeps its own (see
//! `frame.rs`: it follows the object it was started on).
//!
//! Each is one undo step, as the same edit by hand is.

use glam::Vec3;
use serde_json::{Value, json};

use super::{MAX_NODE_RADIUS, MIN_NODE_RADIUS, SSpheres};

impl SSpheres {
    fn sphere_alive(&self, index: usize) -> Result<(), String> {
        if self.rig.is_alive(index) {
            Ok(())
        } else {
            Err(format!("There is no sphere {index}. spheres_list gives the spheres' numbers."))
        }
    }

    /// Adds a sphere at a world position, as a child of `parent` (default: the
    /// selected sphere), or as the first of an empty rig. Gives its number.
    pub fn place_sphere(&mut self, world: Vec3, radius: Option<f32>, parent: Option<usize>) -> Result<usize, String> {
        if !world.is_finite() {
            return Err("position must be three numbers.".into());
        }
        self.end_drag();
        self.commit_edit();
        let parent = parent.or(self.selected.filter(|&s| self.rig.is_alive(s)));
        let radius = match radius {
            Some(r) if r.is_finite() && r > 0.0 => (r / self.frame.scale).clamp(MIN_NODE_RADIUS, MAX_NODE_RADIUS),
            Some(_) => return Err("radius must be a positive number.".into()),
            None => self.next_radius(),
        };
        let position = self.snap_if_symmetric(self.frame.to_rig(world), radius);
        let node = match parent {
            Some(parent) => {
                self.sphere_alive(parent)?;
                self.begin_edit("Place Sphere");
                self.rig.add_child(parent, position, radius)
            }
            None if self.rig.is_empty() => {
                self.begin_edit("Place Sphere");
                Some(self.rig.add_root(position, radius))
            }
            None => {
                return Err("Say which sphere it grows from with parent (a number from spheres_list): a sphere on its own would be a second rig.".into());
            }
        };
        let Some(node) = node else {
            self.cancel_edit();
            return Err("That sphere could not be added.".into());
        };
        self.last_radius = radius;
        self.selected = Some(node);
        self.commit_edit();
        Ok(node)
    }

    /// Moves a sphere to a world position and/or resizes it, taking the
    /// spheres that grow from it along if `branch`.
    pub fn reshape_sphere(
        &mut self,
        index: usize,
        world: Option<Vec3>,
        radius: Option<f32>,
        branch: bool,
    ) -> Result<(), String> {
        self.sphere_alive(index)?;
        if world.is_none() && radius.is_none() {
            return Err("Give a position, a radius or both.".into());
        }
        self.end_drag();
        self.commit_edit();
        self.begin_edit("Move Sphere");
        if let Some(radius) = radius {
            if !(radius.is_finite() && radius > 0.0) {
                self.cancel_edit();
                return Err("radius must be a positive number.".into());
            }
            self.set_node_radius(index, radius / self.frame.scale);
        }
        if let Some(world) = world {
            if !world.is_finite() {
                self.cancel_edit();
                return Err("position must be three numbers.".into());
            }
            let node = &self.rig.nodes()[index];
            let (from, size) = (node.position, node.radius);
            let target = self.snap_if_symmetric(self.frame.to_rig(world), size);
            let mut moved = vec![index];
            if branch {
                moved.clear();
                self.rig.collect_subtree(index, &mut moved);
            }
            let delta = target - from;
            for i in moved {
                let at = self.rig.nodes()[i].position + delta;
                self.rig.set_position(i, at);
            }
        }
        self.selected = Some(index);
        self.commit_edit();
        Ok(())
    }

    /// Deletes a sphere and what grows from it.
    pub fn remove_sphere(&mut self, index: usize) -> Result<(), String> {
        self.sphere_alive(index)?;
        self.end_drag();
        self.commit_edit();
        self.delete_node(index);
        Ok(())
    }

    /// The rig as the bridge lists it, in the world's units.
    pub fn listed(&self) -> Value {
        let spheres: Vec<Value> = self
            .rig
            .nodes()
            .iter()
            .enumerate()
            .filter(|(_, n)| n.alive)
            .map(|(i, n)| {
                let at = self.frame.to_world(n.position);
                let round = |v: f32| (f64::from(v) * 1e4).round() / 1e4;
                json!({
                    "sphere": i,
                    "grows_from": self.rig.parent_of(i),
                    "position": [round(at.x), round(at.y), round(at.z)],
                    "radius": round(n.radius * self.frame.scale),
                    "selected": self.selected == Some(i),
                })
            })
            .collect();
        let settings = &self.settings;
        json!({
            "spheres": spheres,
            "symmetry": self.symmetry,
            "mirror_plane": if self.symmetry { "the rig's own x = 0 plane: only one half is listed, the other is its mirror image" } else { "off" },
            "settings": {
                "density": settings.density, "blend": settings.blend, "smoothing": settings.smoothing,
                "curve": settings.curve, "keep_rig": self.keep_rig, "preview": self.preview,
            },
            "next_radius": self.next_radius() * self.frame.scale,
        })
    }
}
