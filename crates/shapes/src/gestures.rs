//! The pointer, the keys and the gizmo while the tool is up, and the edits they share with the panel
//! and the agent's commands: placing a shape, picking one, moving it, copying and deleting it.

use glam::{Vec2, Vec3};
use sculpt_solid::field::piece_raycast;
use sculpt_solid::{Kind, Mode, Piece};
use sculpt_toolkit::{Ctx, GizmoPhase, Placement};

use crate::session::Snapshot;
use crate::shapes::{new_piece, unit_half};
use crate::tool::{ShapesTool, reference_size, scene_bounds};

/// How far (pixels) a press that places a shape must be dragged before the drag sizes it.
const SIZE_SLOP: f32 = 6.0;

/// A drag the tool took.
#[derive(Default)]
pub enum Gesture {
    #[default]
    None,
    /// A shape was just placed with its centre at `centre` (in the world); the drag sizes it.
    Placing { index: usize, centre: Vec3, press: Vec2, before: Snapshot, sized: bool },
    /// A shape is being moved: the pointer grabbed it at `grab` on the plane facing the camera through
    /// its centre, which was at `from`.
    Moving { index: usize, grab: Vec3, from: Vec3, before: Snapshot },
}

impl Gesture {
    pub fn is_dragging(&self) -> bool {
        !matches!(self, Gesture::None)
    }
}

/// A piece's mirror twins (itself first) across the build's planes, as the field makes them.
pub(crate) fn twins(piece: &Piece, mirror: [bool; 3]) -> Vec<Piece> {
    (0..8u8)
        .map(|mask| [mask & 1 != 0, mask & 2 != 0, mask & 4 != 0])
        .filter(|axes| (0..3).all(|axis| !axes[axis] || mirror[axis]))
        .map(|axes| piece.mirrored(axes))
        .collect()
}

impl ShapesTool {
    /// The shape under a pixel: the build's own surface, or a ghost (a cutter, an overlap, the
    /// selected shape), whichever is nearest.
    pub(crate) fn pick_piece(&self, cx: &Ctx, px: Vec2) -> Option<usize> {
        let ray = cx.view.ray(px);
        let (origin, dir) = (self.space.to_build(ray.origin), self.space.direction_to_build(ray.dir));
        let shapes = &self.session.shapes;
        let mut best: Option<(f32, usize)> = None;
        let mut consider = |index: usize, at: Vec3| {
            let distance = self.space.to_world(at).distance(ray.origin);
            if best.is_none_or(|(nearest, _)| distance < nearest) {
                best = Some((distance, index));
            }
        };
        if shapes.build.has_solid() {
            if let Some(pick) = shapes.build.field().pick(origin, dir) {
                consider(pick.piece, pick.position);
            }
        }
        for (index, piece) in shapes.build.pieces.iter().enumerate() {
            let ghost = (piece.shown && piece.mode != Mode::Add) || self.session.selected == Some(index);
            if !ghost {
                continue;
            }
            for twin in twins(piece, shapes.build.mirror) {
                if let Some(t) = piece_raycast(&twin, origin, dir) {
                    consider(index, origin + dir * t);
                }
            }
        }
        best.map(|(_, index)| index)
    }

    /// Where a shape placed at a pixel goes, in the world: on the build's own surface, else on any
    /// object's, else on a plane facing the camera through the build (or the scene, or the world's
    /// middle). There is always somewhere.
    pub(crate) fn spot(&self, cx: &Ctx, px: Vec2) -> Vec3 {
        let ray = cx.view.ray(px);
        let shapes = &self.session.shapes;
        if shapes.build.has_solid() {
            let (origin, dir) = (self.space.to_build(ray.origin), self.space.direction_to_build(ray.dir));
            if let Some(pick) = shapes.build.field().pick(origin, dir) {
                return self.space.to_world(pick.position);
            }
        }
        // The object being edited is stale while the preview stands in for it: its surface is not one.
        if let Some(hit) = cx.pick(px).filter(|hit| Some(hit.object) != self.session.object()) {
            return hit.position;
        }
        let through = self.middle(cx);
        cx.view.on_facing_plane(px, through).unwrap_or(through)
    }

    /// The middle of the build in the world, or of the scene when the build is empty.
    pub(crate) fn middle(&self, cx: &Ctx) -> Vec3 {
        let build = &self.session.shapes.build;
        if build.has_solid() {
            return self.space.to_world(build.bounds().center());
        }
        let scene = scene_bounds(cx);
        if scene.is_empty() { Vec3::ZERO } else { scene.center() }
    }

    /// How big a new shape is: about a third of the build, or, for the first, sized from the scene.
    /// As a radius (the largest half size), in the build's units.
    pub(crate) fn default_radius(&self, cx: &Ctx) -> f32 {
        let build = &self.session.shapes.build;
        if build.has_solid() {
            return (build.bounds().size().max_element() / 6.0).max(1e-3);
        }
        self.space.length_to_build(reference_size(cx) * 0.4)
    }

    /// Adds a shape as one undo step and selects it: an agent's `add`, and the demo's.
    pub(crate) fn add_piece(&mut self, cx: &Ctx, mut piece: Piece, name: Option<String>) -> usize {
        let before = self.session.snapshot();
        self.centre_on_first(&mut piece);
        let index = self.session.shapes.push(piece, name);
        self.session.selected = Some(index);
        self.session.changed(before, cx.time, true);
        self.armed = None;
        index
    }

    /// The first shape of a new object is where its middle is: the build's origin (and so the planes
    /// it mirrors across) moves there.
    pub(crate) fn centre_on_first(&mut self, piece: &mut Piece) {
        if !self.session.shapes.is_empty() || self.session.object().is_some() {
            return;
        }
        let world = self.space.to_world(piece.position);
        self.session.shapes.offset = world;
        piece.position = Vec3::ZERO;
        self.space.offset = world;
    }

    /// The build's box in the world.
    pub(crate) fn world_bounds(&self) -> sculpt_geom::Aabb {
        let bounds = self.session.shapes.build.bounds();
        if bounds.is_empty() {
            return bounds;
        }
        let corners: Vec<Vec3> = (0..8)
            .map(|i| {
                let pick = |bit: usize, axis: usize| if i & bit != 0 { bounds.max[axis] } else { bounds.min[axis] };
                self.space.to_world(Vec3::new(pick(1, 0), pick(2, 1), pick(4, 2)))
            })
            .collect();
        sculpt_geom::Aabb::of(&corners)
    }

    /// A new piece of `kind`, joining as the selected shape does, centred at `world`, of radius
    /// `radius` (build units).
    pub(crate) fn make_piece(&self, kind: Kind, world: Vec3, radius: f32) -> Piece {
        let mut piece = new_piece(kind, self.session.selected_piece());
        piece.position = self.space.to_build(world);
        piece.half = unit_half(kind) * radius;
        piece
    }

    pub(crate) fn press(&mut self, cx: &mut Ctx) -> bool {
        if self.gesture.is_dragging() {
            return true;
        }
        if let Some(kind) = self.armed {
            let centre = self.spot(cx, cx.pointer);
            let before = self.session.snapshot();
            let mut piece = self.make_piece(kind, centre, self.default_radius(cx));
            self.centre_on_first(&mut piece);
            let index = self.session.shapes.push(piece, None);
            self.session.selected = Some(index);
            self.session.changed_at = cx.time;
            self.armed = None;
            self.placing_at = None;
            self.gesture = Gesture::Placing { index, centre, press: cx.pointer, before, sized: false };
            return true;
        }
        let Some(index) = self.pick_piece(cx, cx.pointer) else { return false };
        self.session.selected = Some(index);
        let from = self.space.to_world(self.session.shapes.build.pieces[index].position);
        let grab = cx.view.on_facing_plane(cx.pointer, from).unwrap_or(from);
        self.gesture = Gesture::Moving { index, grab, from, before: self.session.snapshot() };
        true
    }

    pub(crate) fn drag(&mut self, cx: &mut Ctx) {
        match &mut self.gesture {
            Gesture::None => {}
            Gesture::Placing { index, centre, press, sized, .. } => {
                *sized |= press.distance(cx.pointer) > SIZE_SLOP;
                if !*sized {
                    return;
                }
                let at = cx.view.on_facing_plane(cx.pointer, *centre).unwrap_or(*centre);
                let radius = self.space.length_to_build(at.distance(*centre)).max(1e-3);
                if let Some(piece) = self.session.shapes.build.pieces.get_mut(*index) {
                    piece.half = unit_half(piece.kind) * radius;
                }
                self.session.changed_at = cx.time;
            }
            Gesture::Moving { index, grab, from, .. } => {
                let at = cx.view.on_facing_plane(cx.pointer, *from).unwrap_or(*grab);
                let to = self.space.to_build(*from + (at - *grab));
                if let Some(piece) = self.session.shapes.build.pieces.get_mut(*index) {
                    piece.position = to;
                }
                self.session.changed_at = cx.time;
            }
        }
    }

    pub(crate) fn release(&mut self, cx: &mut Ctx) {
        match std::mem::take(&mut self.gesture) {
            Gesture::None => {}
            Gesture::Placing { index, before, .. } => {
                self.session.changed(before, cx.time, true);
                let name = self.session.shapes.names.get(index).cloned().unwrap_or_default();
                self.say(cx, format!("Placed {name}. Use the gizmo to move, turn or size it."), true);
            }
            Gesture::Moving { before, .. } => self.session.changed(before, cx.time, true),
        }
    }

    /// A drag cut short (the tool put away) ends where it is, as one step.
    pub(crate) fn end_gesture(&mut self, cx: &mut Ctx) {
        if self.gesture.is_dragging() {
            self.release(cx);
        }
        if let Some(before) = self.session.gizmo_before.take() {
            self.session.changed(before, cx.time, true);
        }
    }

    /// A drag dropped with no step: the scene it was in has gone.
    pub(crate) fn end_gesture_quietly(&mut self) {
        self.gesture = Gesture::None;
        self.session.gizmo_before = None;
    }

    /// A click on nothing of the tool's: lets go of the selected shape.
    pub(crate) fn click(&mut self, _cx: &mut Ctx) -> bool {
        self.session.selected.take().is_some()
    }

    pub(crate) fn gizmo_event(&mut self, cx: &mut Ctx, placement: Placement, phase: GizmoPhase) {
        if phase == GizmoPhase::Begin {
            self.session.gizmo_before = Some(self.session.snapshot());
        }
        if let Some(index) = self.session.selected.filter(|&i| i < self.session.shapes.len()) {
            let piece = self.session.shapes.build.pieces[index];
            self.session.shapes.build.pieces[index] = self.space.piece_from_world(&piece, placement);
            self.session.changed_at = cx.time;
        }
        if phase == GizmoPhase::End {
            if let Some(before) = self.session.gizmo_before.take() {
                // A press let go without moving changed nothing: no step.
                self.session.changed(before, cx.time, true);
            }
        }
    }

    /// Deletes the selected shape, as one step. False if none is selected.
    pub(crate) fn delete_selected(&mut self, cx: &mut Ctx) -> bool {
        let Some(index) = self.session.selected else { return false };
        let name = self.session.shapes.names.get(index).cloned().unwrap_or_default();
        self.session.edit(cx.time, |shapes, selected| {
            shapes.remove(index);
            *selected = None;
        });
        self.say(cx, format!("Deleted {name}. Ctrl+Z brings it back."), true);
        true
    }

    /// Copies a shape (the selected one), a little to one side or by `offset` (world), as one step, and
    /// selects the copy. Its index, or `None` if there was nothing to copy.
    pub(crate) fn copy_selected(&mut self, cx: &mut Ctx, offset: Option<Vec3>) -> Option<usize> {
        let index = self.session.selected?;
        let piece = *self.session.shapes.build.pieces.get(index)?;
        let world = self.space.piece_to_world(&piece);
        let step = offset.unwrap_or_else(|| cx.view.right * world.scale.max_element() * 0.35);
        let mut copy = piece;
        copy.position = self.space.to_build(world.position + step);
        let mut made = 0;
        self.session.edit(cx.time, |shapes, selected| {
            made = shapes.push(copy, None);
            *selected = Some(made);
        });
        let name = self.session.shapes.names[made].clone();
        self.say(cx, format!("Copied it as {name}."), true);
        Some(made)
    }

    /// Ctrl+Z (or with `redo`, Ctrl+Shift+Z) on the tool's own history.
    pub(crate) fn step(&mut self, cx: &mut Ctx, redo: bool) -> bool {
        if self.gesture.is_dragging() {
            return true;
        }
        let stepped = self.session.step(redo, cx.time);
        if stepped {
            self.armed = None;
        }
        stepped
    }

    /// Where the armed shape would go under the pointer, for its ghost.
    pub(crate) fn refresh_placing(&mut self, cx: &Ctx) {
        self.placing_at = match self.armed {
            Some(_) if cx.hovering && !self.gesture.is_dragging() => {
                let centre = self.space.to_build(self.spot(cx, cx.pointer));
                Some((centre, self.default_radius(cx)))
            }
            _ => None,
        };
    }

    /// The line the panel shows when there is no message.
    pub(crate) fn hint(&self, _cx: &Ctx) -> String {
        if let Some(kind) = self.armed {
            return format!("Click where the {} goes. Drag to size it.", kind.name().to_lowercase());
        }
        if self.session.shapes.is_empty() {
            return "Pick a shape to start a new object.".to_owned();
        }
        if self.session.selected.is_some() {
            return "Use the gizmo to move, turn or size it. Delete removes it, C copies it.".to_owned();
        }
        "Click a shape to pick it, or pick a shape above to add one.".to_owned()
    }
}
