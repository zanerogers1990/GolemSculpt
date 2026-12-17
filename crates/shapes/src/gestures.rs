//! The pointer, the keys and the gizmo while the tool is up, and the edits they share with the panel
//! and the agent's commands: placing a shape, picking one, moving it, copying and deleting it, and
//! putting shapes in a group and taking them out.

use glam::{Quat, Vec2, Vec3};
use sculpt_solid::field::piece_raycast;
use sculpt_solid::{Kind, Piece};
use sculpt_toolkit::{Ctx, GizmoPhase, Placement};

use crate::lasso::Lasso;
use crate::pull::Side;
use crate::session::Snapshot;
use crate::shapes::new_piece;
use sculpt_solid::Build;
use crate::tool::{ShapesTool, reference_size, scene_bounds};

/// How far (pixels) a press that places a shape must be dragged before the drag sizes it.
const SIZE_SLOP: f32 = 6.0;

/// A drag the tool took.
#[derive(Default)]
pub enum Gesture {
    #[default]
    None,
    Drawing(Lasso),
    /// A shape was just placed with its centre at `centre` (in the world); the drag sizes it.
    Placing { index: usize, centre: Vec3, press: Vec2, before: Snapshot, sized: bool },
    /// A shape is being moved: the pointer grabbed it at `grab` on the plane facing the camera through
    /// its centre, which was at `from`. `drill` is the shape pressed on when its group was picked
    /// whole already: let go without a drag, that shape alone is picked.
    Moving { grab: Vec3, from: Vec3, before: Snapshot, press: Vec2, drill: Option<usize>, mirror_side: Vec3 },
    /// A side of shape `index` is being pulled by its dot (`pull.rs`): the shape as it `was`, and
    /// how far out along the side's line the press landed.
    Pulling { index: usize, side: Side, was: Piece, grab: f32, before: Snapshot },
}

impl Gesture {
    pub fn is_dragging(&self) -> bool {
        !matches!(self, Gesture::None)
    }
}

/// Every copy of a piece the field makes (itself first): its repeats, its group's, its radial copies
/// and its mirror twins.
pub(crate) fn twins(piece: &Piece, build: &Build) -> Vec<Piece> {
    build.instances(piece)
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
            // What cannot be seen in the build: a cutter, a shape of a group that cuts. A hidden
            // shape, or one of a hidden group, is not there to click.
            let ghost = (shapes.build.takes_part(index) && !shapes.build.adds(index)) || self.session.selected == Some(index);
            if !ghost {
                continue;
            }
            // In a bent group it is where it is seen that is clicked: the shape on its own, bent
            // as its group is.
            let group = shapes.build.group_of(piece).filter(|group| group.deform.is_on());
            if let Some((group, bent)) = group.and_then(|group| Some((group, crate::bend::bent(&shapes.build, group)?))) {
                let alone = crate::bend::alone(*piece, shapes.build.mirror, shapes.build.radial, group.repeat, Some(bent));
                if let Some(pick) = alone.field().pick(origin, dir) {
                    consider(index, pick.position);
                }
                continue;
            }
            for twin in twins(piece, &shapes.build) {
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
        self.spot_on(cx, px).0
    }

    /// [`Self::spot`], and the way out of the surface there (in the world) when it is on one.
    pub(crate) fn spot_on(&self, cx: &Ctx, px: Vec2) -> (Vec3, Option<Vec3>) {
        let ray = cx.view.ray(px);
        let shapes = &self.session.shapes;
        if shapes.build.has_solid() {
            let (origin, dir) = (self.space.to_build(ray.origin), self.space.direction_to_build(ray.dir));
            if let Some(pick) = shapes.build.field().pick(origin, dir) {
                let normal = self.space.matrix().inverse().transpose().transform_vector3(pick.normal).try_normalize();
                return (self.space.to_world(pick.position), normal);
            }
        }
        // The object being edited is stale while the preview stands in for it: its surface is not one.
        if let Some(hit) = cx.pick(px).filter(|hit| Some(hit.object) != self.session.object()) {
            return (hit.position, hit.normal.try_normalize());
        }
        let through = self.middle(cx);
        (cx.view.on_facing_plane(px, through).unwrap_or(through), None)
    }

    /// The turn (in the build) a new shape gets on a surface whose way out is `normal` (in the world):
    /// its own Y along the normal, when lining up is on. Upright otherwise.
    pub(crate) fn standing_turn(&self, normal: Option<Vec3>) -> Quat {
        let Some(normal) = normal.filter(|_| self.align) else { return Quat::IDENTITY };
        let up = self.space.direction_to_build(normal);
        // Near enough upright stays exactly upright, so a flat top gives square shapes.
        if up.dot(Vec3::Y) > 0.9995 || !up.is_finite() || up == Vec3::ZERO {
            return Quat::IDENTITY;
        }
        Quat::from_rotation_arc(Vec3::Y, up)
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

    /// Adds a shape as one undo step and selects it: an agent's `add`, and the demo's. Into the
    /// group `into` (after its shapes) when one is given, else at the end of the list.
    pub(crate) fn add_piece(&mut self, cx: &Ctx, mut piece: Piece, name: Option<String>, into: Option<u32>) -> usize {
        let before = self.session.snapshot();
        self.centre_on_first(cx, &mut piece);
        let index = match into {
            Some(id) => self.session.shapes.push_into(id, piece, name),
            None => self.session.shapes.push(piece, name),
        };
        self.session.pick_one(Some(index));
        self.session.changed(before, cx.time, true);
        self.armed = None;
        index
    }

    /// The group a shape placed now goes into: the one the picked shape is in, when that shape is
    /// picked on its own (so the user is working inside that group). None with a whole group picked,
    /// several shapes, or a loose one.
    pub(crate) fn group_for_new(&self) -> Option<u32> {
        if self.session.picked_group().is_some() || self.session.group().len() != 1 {
            return None;
        }
        self.session.selected.and_then(|index| self.session.shapes.group_of(index)).map(|group| group.id)
    }

    /// The first shape of a new object is where its middle is: the build's origin (and so the planes
    /// it mirrors across) moves there.
    pub(crate) fn centre_on_first(&mut self, cx: &Ctx, piece: &mut Piece) {
        if !self.session.shapes.is_empty() || self.session.object().is_some() {
            return;
        }
        let world = self.space.to_world(piece.position);
        let origin = if piece.kind == Kind::Lasso { self.lasso_origin(cx) } else { world };
        self.session.shapes.offset = origin;
        self.space.offset = origin;
        piece.position = self.space.to_build(world);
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
        let mut piece = new_piece(kind, self.session.selected_piece(), radius, self.session.shapes.fixed_edges);
        if let (Kind::Stamp, Some(stamp)) = (kind, &self.armed_stamp) {
            crate::stamps::put_on(&mut piece, stamp, radius);
        }
        piece.position = self.space.to_build(world);
        piece
    }

    pub(crate) fn press(&mut self, cx: &mut Ctx) -> bool {
        if self.gesture.is_dragging() {
            return true;
        }
        // Only words placed by this press hand the keyboard to their box.
        self.focus_words = false;
        if self.armed == Some(Kind::Lasso) {
            self.note = None;
            self.gesture = Gesture::Drawing(Lasso::new(cx, self.lasso_plane(cx)));
            return true;
        }
        if let Some(name) = self.armed_part.take() {
            let (centre, normal) = self.spot_on(cx, cx.pointer);
            match self.place_part(cx, &name, centre, normal) {
                Ok(_) => self.say(cx, format!("Placed the part {name}. Ctrl+Z takes it out again."), true),
                Err(e) => self.say(cx, e, false),
            }
            return true;
        }
        if let Some(kind) = self.armed {
            let (centre, normal) = self.spot_on(cx, cx.pointer);
            let before = self.session.snapshot();
            let into = self.group_for_new();
            let mut piece = self.make_piece(kind, centre, self.default_radius(cx));
            // Words or a picture go in with their stamp, called by the words or the picture's name.
            let stamp = self.armed_stamp.take().filter(|_| kind == Kind::Stamp);
            if kind == Kind::Stamp && stamp.is_none() {
                self.armed = None;
                return true;
            }
            let name = stamp.as_deref().and_then(crate::stamps::stamp_name);
            piece.rotation = self.standing_turn(normal);
            self.centre_on_first(cx, &mut piece);
            // Placed on a bent group it joins, it is kept where the group as made has that spot.
            if let Some(warp) = into.and_then(|id| sculpt_solid::Warp::of_group(&self.session.shapes.build, id)) {
                piece = crate::bend::unseen(&piece, &warp, warp.middle());
            }
            let index = match into {
                Some(id) => self.session.shapes.push_into(id, piece, name),
                None => self.session.shapes.push(piece, name),
            };
            if let Some(stamp) = &stamp {
                crate::stamps::keep(&mut self.session.shapes.build, stamp);
                self.focus_words = matches!(crate::stamps::source(stamp), Some(crate::stamps::Source::Text { .. }));
            }
            self.session.pick_one(Some(index));
            self.session.changed_at = cx.time;
            self.armed = None;
            self.placing_at = None;
            self.gesture = Gesture::Placing { index, centre, press: cx.pointer, before, sized: false };
            return true;
        }
        // A dot on a side of the picked shape pulls that side.
        if self.press_pull(cx) {
            return true;
        }
        let Some(index) = self.pick_piece(cx, cx.pointer) else { return false };
        // Shift adds the shape to what is picked, or takes it out.
        if cx.mods.shift {
            self.session.toggle(index);
            return true;
        }
        // A shape already picked keeps the others with it: they move together. A shape of a group
        // picks its whole group, which then moves as one; pressed again without a drag, the shape
        // itself is picked (see `release`).
        let was_picked = self.session.group().contains(&index);
        let drill = (was_picked && self.session.picked_group().is_some()).then_some(index);
        if !was_picked {
            match self.session.shapes.group_of(index) {
                Some(group) => self.session.pick_group(group.id),
                None => self.session.pick_one(Some(index)),
            }
        }
        // Where the shape is seen, which in a bent group is not where it is kept.
        let piece = self.session.shapes.build.pieces[index];
        let warp = crate::bend::warp_of(&self.session.shapes, index);
        let mirror_side = if warp.is_some() { Vec3::ONE } else { self.lasso_drag_side(cx, &piece) };
        let from = self.space.to_world(warp.map_or(piece.position * mirror_side, |warp| warp.forward(piece.position)));
        let grab = cx.view.on_facing_plane(cx.pointer, from).unwrap_or(from);
        self.gesture = Gesture::Moving { grab, from, before: self.session.snapshot(), press: cx.pointer, drill, mirror_side };
        true
    }

    pub(crate) fn drag(&mut self, cx: &mut Ctx) {
        match &mut self.gesture {
            Gesture::None => {}
            Gesture::Drawing(trace) => trace.sample(cx.pointer),
            Gesture::Pulling { .. } => self.drag_pull(cx),
            Gesture::Placing { index, centre, press, sized, .. } => {
                *sized |= press.distance(cx.pointer) > SIZE_SLOP;
                if !*sized {
                    return;
                }
                let at = cx.view.on_facing_plane(cx.pointer, *centre).unwrap_or(*centre);
                let mut reach = at.distance(*centre);
                // Snapping sizes the whole shape (twice the reach) in move steps.
                if cx.snap.active(cx.mods) {
                    reach = (cx.snap.length(reach * 2.0) * 0.5).max(cx.snap.step * 0.5);
                }
                let radius = self.space.length_to_build(reach).max(1e-3);
                if let Some(piece) = self.session.shapes.build.pieces.get_mut(*index) {
                    piece.half = crate::shapes::unit_half_of(piece.kind, piece.sculpt) * radius;
                }
                self.session.changed_at = cx.time;
            }
            Gesture::Moving { grab, from, before, mirror_side, .. } => {
                let at = cx.view.on_facing_plane(cx.pointer, *from).unwrap_or(*grab);
                let mut by = at - *grab;
                // In whole steps from where it began, as the gizmo snaps.
                if cx.snap.active(cx.mods) {
                    by = cx.snap.offset(by);
                }
                // Every picked shape goes the same way, from where it was when the drag began.
                let space = self.space;
                if *mirror_side != Vec3::ONE {
                    let matrix = space.matrix();
                    by = matrix.transform_vector3(matrix.inverse().transform_vector3(by) * *mirror_side);
                }
                let whole = self.session.picked_group().is_some();
                for i in self.session.group() {
                    // A shape of a bent group, dragged on its own, follows the pointer where it is
                    // seen: along the curve.
                    let warp = if whole { None } else { crate::bend::warp_of(&before.shapes, i) };
                    if let (Some(was), Some(piece)) = (before.shapes.build.pieces.get(i), self.session.shapes.build.pieces.get_mut(i)) {
                        piece.position = match warp {
                            Some(warp) => warp.inverse(space.to_build(space.to_world(warp.forward(was.position)) + by), was.position),
                            None => space.to_build(space.to_world(was.position) + by),
                        };
                        piece.repeat.centre = space.to_build(space.to_world(was.repeat.centre) + by);
                    }
                }
                // A whole group's own copies go with it.
                if let Some(id) = self.session.picked_group() {
                    if let (Some(was), Some(group)) = (before.shapes.build.group(id), self.session.shapes.build.group_mut(id)) {
                        group.repeat.centre = space.to_build(space.to_world(was.repeat.centre) + by);
                    }
                }
                self.session.changed_at = cx.time;
            }
        }
    }

    pub(crate) fn release(&mut self, cx: &mut Ctx) {
        match std::mem::take(&mut self.gesture) {
            Gesture::None => {}
            Gesture::Drawing(trace) => self.finish_lasso(cx, trace),
            Gesture::Placing { index, before, .. } => {
                self.session.changed(before, cx.time, true);
                let name = self.session.shapes.names.get(index).cloned().unwrap_or_default();
                match self.session.shapes.group_of(index) {
                    Some(group) => {
                        let group = self.session.shapes.group_name(group.id).to_owned();
                        self.say(cx, format!("Placed {name} in {group}, the group of the shape that was picked. Use the gizmo to move, turn or size it."), true);
                    }
                    None => self.say(cx, format!("Placed {name}. Use the gizmo to move, turn or size it."), true),
                }
            }
            Gesture::Moving { before, press, drill, .. } => {
                // A click, not a drag, on a shape of the group that was picked already: that shape
                // alone, where it was.
                if let Some(index) = drill.filter(|_| press.distance(cx.pointer) <= SIZE_SLOP) {
                    self.session.shapes = before.shapes;
                    self.session.pick_one(Some(index));
                    return;
                }
                self.session.changed(before, cx.time, true)
            }
            // A press let go without a drag changed nothing: no step.
            Gesture::Pulling { before, .. } => self.session.changed(before, cx.time, true),
        }
    }

    /// A drag cut short (the tool put away) ends where it is, as one step.
    pub(crate) fn end_gesture(&mut self, cx: &mut Ctx) {
        if matches!(self.gesture, Gesture::Drawing(_)) {
            self.gesture = Gesture::None;
        } else if self.gesture.is_dragging() {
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
        let had = self.session.selected.is_some();
        self.session.pick_one(None);
        had
    }

    pub(crate) fn gizmo_event(&mut self, cx: &mut Ctx, placement: Placement, phase: GizmoPhase) {
        if phase == GizmoPhase::Begin {
            self.session.gizmo_before = Some(self.session.snapshot());
        }
        let group = self.session.group();
        if let (Some(&index), Some(before)) = (group.first(), self.session.gizmo_before.as_ref()) {
            let start = &before.shapes.build.pieces;
            if index < start.len() {
                // In a bent group the gizmo stands where the shape is seen (`refresh_gizmo`), and
                // what it does there is taken back to the shapes as they are kept.
                let warp = crate::bend::warp_of(&before.shapes, index);
                let whole = self.session.picked_group();
                let (from, to) = match (&warp, whole) {
                    // The whole group goes as one thing, from where the gizmo stood to where it
                    // stands: its bend goes with it.
                    (Some(warp), Some(_)) => (self.space.piece_to_world(&crate::bend::seen(&start[index], warp, false)), placement),
                    // One shape of it goes to where its seen self was put.
                    (Some(warp), None) => {
                        let put = self.space.piece_from_world(&crate::bend::seen(&start[index], warp, true), placement);
                        (self.space.piece_to_world(&start[index]), self.space.piece_to_world(&crate::bend::unseen(&put, warp, start[index].position)))
                    }
                    (None, _) => (self.space.piece_to_world(&start[index]), placement),
                };
                for &i in &group {
                    let Some(was) = start.get(i) else { continue };
                    let alone = i == index && !(warp.is_some() && whole.is_some());
                    let moved = if alone { self.space.piece_from_world(was, to) } else { self.carried(was, from, to) };
                    self.session.shapes.build.pieces[i] = moved;
                }
                let placement = to;
                // A whole group's own copies are carried with it.
                if let Some(id) = self.session.picked_group() {
                    if let Some(centre) = before.shapes.build.group(id).map(|group| group.repeat.centre) {
                        let to = self.space.to_build(follow(self.space.to_world(centre), from, placement));
                        if let Some(group) = self.session.shapes.build.group_mut(id) {
                            group.repeat.centre = to;
                        }
                    }
                }
                self.session.changed_at = cx.time;
            }
        }
        if phase == GizmoPhase::End {
            if let Some(before) = self.session.gizmo_before.take() {
                // A press let go without moving changed nothing: no step.
                self.session.changed(before, cx.time, true);
            }
        }
    }

    /// Where `piece` (as it was, standing at the world placement it had) goes when the shape it is
    /// picked with goes from `from` to `to` under the gizmo: carried along as if fixed to it, turned
    /// about it, and stretched as it is stretched, along that shape's own axes.
    pub(crate) fn carried(&self, piece: &Piece, from: Placement, to: Placement) -> Piece {
        let world = self.space.piece_to_world(piece);
        let k = to.scale / from.scale.max(Vec3::splat(1e-9));
        let back = from.rotation.inverse();
        let turn = to.rotation * back;
        let follow = |p: Vec3| follow(p, from, to);
        // Each of the piece's own axes, stretched as much as the gizmo stretches it in the picked
        // shape's frame.
        let stretch = Vec3::from_array([Vec3::X, Vec3::Y, Vec3::Z].map(|axis| ((back * (world.rotation * axis)) * k).length()));
        let placed = Placement { position: follow(world.position), rotation: turn * world.rotation, scale: world.scale * stretch };
        let mut moved = self.space.piece_from_world(piece, placed);
        moved.repeat.centre = self.space.to_build(follow(self.space.to_world(piece.repeat.centre)));
        moved
    }

    /// Deletes the picked shapes, as one step. False if none is picked.
    pub(crate) fn delete_selected(&mut self, cx: &mut Ctx) -> bool {
        let mut group = self.session.group();
        let Some(&index) = group.first() else { return false };
        let name = match self.session.picked_group() {
            Some(id) => self.session.shapes.group_name(id).to_owned(),
            None => self.session.shapes.names.get(index).cloned().unwrap_or_default(),
        };
        let count = if self.session.picked_group().is_some() { 1 } else { group.len() };
        group.sort_unstable_by(|a, b| b.cmp(a));
        self.session.edit(cx.time, |shapes, selected| {
            for &i in &group {
                shapes.remove(i);
            }
            *selected = None;
        });
        let what = if count == 1 { name } else { format!("{count} shapes") };
        self.say(cx, format!("Deleted {what}. Ctrl+Z brings it back."), true);
        true
    }

    /// Copies a shape (the selected one), a little to one side or by `offset` (world), as one step, and
    /// selects the copy. Its index, or `None` if there was nothing to copy.
    pub(crate) fn copy_selected(&mut self, cx: &mut Ctx, offset: Option<Vec3>) -> Option<usize> {
        let group = self.session.group();
        let index = *group.first()?;
        let piece = *self.session.shapes.build.pieces.get(index)?;
        if self.session.shapes.len() + group.len() > crate::shapes::MAX_SHAPES {
            self.say(cx, "This object has as many shapes as it may have.", false);
            return None;
        }
        let world = self.space.piece_to_world(&piece);
        let step = offset.unwrap_or_else(|| cx.view.right * world.scale.max_element() * 0.35);
        let space = self.space;
        let copies: Vec<(Piece, String)> = group
            .iter()
            .map(|&i| {
                let mut copy = self.session.shapes.build.pieces[i];
                copy.position = space.to_build(space.to_world(copy.position) + step);
                copy.repeat.centre = space.to_build(space.to_world(copy.repeat.centre) + step);
                (copy, self.session.shapes.names[i].clone())
            })
            .collect();
        let before = self.session.snapshot();
        let whole = self.session.picked_group();
        let shapes = &mut self.session.shapes;
        // A whole group is copied as a group of its own, after everything; a shape of a group is
        // copied into its group.
        let fresh = whole.and_then(|id| shapes.build.group(id).copied()).map(|group| {
            let mut copy = sculpt_solid::Group { id: shapes.build.fresh_group_id(), ..group };
            copy.repeat.centre = space.to_build(space.to_world(copy.repeat.centre) + step);
            (group.id, copy)
        });
        let made: Vec<usize> = copies
            .into_iter()
            .map(|(mut copy, _)| {
                if let Some((from, to)) = fresh {
                    if copy.group == from {
                        copy.group = to.id;
                    }
                }
                shapes.push(copy, None)
            })
            .collect();
        if let Some((_, group)) = fresh {
            let name = shapes.fresh_group_name();
            shapes.build.groups.push(group);
            shapes.group_names.push(name);
        }
        let went = shapes.gather_groups();
        let made: Vec<usize> = made.into_iter().map(|index| went[index]).collect();
        match fresh {
            Some((_, group)) => self.session.pick_group(group.id),
            None => self.session.set_group(&made),
        }
        self.session.changed(before, cx.time, true);
        let first = self.session.selected.unwrap_or(made[0]);
        let text = match fresh {
            Some((_, group)) => format!("Copied the group as {}.", self.session.shapes.group_name(group.id)),
            None if made.len() == 1 => format!("Copied it as {}.", self.session.shapes.names[first]),
            None => format!("Copied the {} shapes.", made.len()),
        };
        self.say(cx, text, true);
        Some(first)
    }

    /// Makes a group of the picked shapes, as one step, and picks it whole: they then act on each
    /// other first, and what they make joins the rest as one shape. Loose shapes picked along with
    /// shapes of one group go into that group. What to say.
    pub(crate) fn group_selected(&mut self, cx: &mut Ctx) -> Result<String, String> {
        let picked = self.session.group();
        if picked.is_empty() {
            return Err("Pick the shapes to group first: click one, then Shift+click the others.".into());
        }
        if let Some(id) = self.session.picked_group() {
            return Err(format!("{} is a group already.", self.session.shapes.group_name(id)));
        }
        let shapes = &self.session.shapes;
        let mut groups: Vec<u32> = picked.iter().filter_map(|&i| shapes.group_of(i)).map(|group| group.id).collect();
        groups.sort_unstable();
        groups.dedup();
        let loose: Vec<usize> = picked.iter().copied().filter(|&i| shapes.group_of(i).is_none()).collect();
        let before = self.session.snapshot();
        let (id, joined) = match (groups.as_slice(), loose.is_empty()) {
            (&[id], false) => {
                // Joining a bent group they stay where they are seen, as near as can be: kept
                // where the group as it was made has that spot.
                if let Some(warp) = sculpt_solid::Warp::of_group(&self.session.shapes.build, id) {
                    for &i in &loose {
                        let piece = &mut self.session.shapes.build.pieces[i];
                        *piece = crate::bend::unseen(piece, &warp, warp.middle());
                    }
                }
                self.session.shapes.add_to_group(id, &loose);
                (id, Some(loose.len()))
            }
            _ => (self.session.shapes.make_group(&picked, None).ok_or("There is nothing picked to group.")?.0, None),
        };
        self.session.pick_group(id);
        let unchanged = before.shapes == self.session.shapes;
        self.session.changed(before, cx.time, true);
        self.armed = None;
        let name = self.session.shapes.group_name(id).to_owned();
        let count = self.session.shapes.members(id).len();
        Ok(match joined {
            _ if unchanged => format!("{name} is a group already: it is picked whole now."),
            Some(n) => format!("Put {n} more shape{} into {name}.", if n == 1 { "" } else { "s" }),
            None if count == 1 => format!("Made {name} of the shape. Pick it in the list, add a shape, and that shape joins the group."),
            None => format!("Made {name} of the {count} shapes: they act on each other first, then join the rest as one."),
        })
    }

    /// Takes a group apart, as one step: the one picked whole, or the one the selected shape is in.
    /// Its shapes stay picked. What to say.
    pub(crate) fn ungroup_picked(&mut self, cx: &mut Ctx) -> Result<String, String> {
        let id = self
            .session
            .picked_group()
            .or_else(|| self.session.selected.and_then(|index| self.session.shapes.group_of(index)).map(|group| group.id))
            .ok_or("Pick a group, or a shape of one, to take apart.")?;
        let name = self.session.shapes.group_name(id).to_owned();
        let bent = self.session.shapes.build.group(id).is_some_and(|group| group.deform.is_on());
        let before = self.session.snapshot();
        let members = self.session.shapes.ungroup(id);
        self.session.set_group(&members);
        self.session.changed(before, cx.time, true);
        Ok(match bent {
            true => format!("Took {name} apart: its shapes are straight again, as they were made, and act on their own. Ctrl+Z puts the group and its bend back."),
            false => format!("Took {name} apart: its shapes act on their own again, each on every shape above it."),
        })
    }

    /// Takes the selected shape out of its group, as one step: it goes just after the group in the
    /// list and acts on its own. What to say.
    pub(crate) fn take_out_selected(&mut self, cx: &mut Ctx) -> Result<String, String> {
        let index = self.session.selected.ok_or("Pick a shape of a group first.")?;
        let group = self.session.shapes.group_of(index).ok_or("That shape is not in a group.")?;
        let (name, of) = (self.session.shapes.names[index].clone(), self.session.shapes.group_name(group.id).to_owned());
        let before = self.session.snapshot();
        // Out of a bent group it stays where it was seen, straight again itself.
        if let Some(warp) = crate::bend::warp_of(&self.session.shapes, index) {
            let piece = &mut self.session.shapes.build.pieces[index];
            *piece = crate::bend::seen(piece, &warp, true);
        }
        let at = self.session.shapes.take_out(index);
        self.session.pick_one(Some(at));
        self.session.changed(before, cx.time, true);
        Ok(format!("Took {name} out of {of}: it acts on every shape above it now."))
    }

    /// Moves a row of the list one place up or down, as one step: the shape at `index`, or with
    /// `whole` its whole group. What is picked stays picked.
    pub(crate) fn move_row(&mut self, cx: &Ctx, index: usize, down: bool, whole: bool) -> bool {
        let before = self.session.snapshot();
        let (picked, whole_pick) = (self.session.group(), self.session.picked_group());
        let Some(went) = self.session.shapes.move_row(index, down, whole) else { return false };
        match whole_pick {
            Some(id) => self.session.pick_group(id),
            None => self.session.set_group(&picked.iter().map(|&i| went[i]).collect::<Vec<_>>()),
        }
        self.session.changed(before, cx.time, true);
        true
    }

    /// Sets the selected shape down on what is under it: moved along its own -Y (its bottom, for a
    /// cylinder, a prism, a wedge...) until its bottom touches the shapes before it in the list, or
    /// any shape when it is first. One step. False if nothing is selected or nothing is below.
    pub(crate) fn sit_selected(&mut self, cx: &mut Ctx) -> bool {
        let Some(index) = self.session.selected else { return false };
        let Some(piece) = self.session.shapes.build.pieces.get(index).copied() else { return false };
        let whole = self.session.picked_group();
        let name = match whole {
            Some(id) => self.session.shapes.group_name(id).to_owned(),
            None => self.session.shapes.names.get(index).cloned().unwrap_or_default(),
        };
        // A whole group goes down as one, on its first shape: the rest of it is not what it lands on.
        let mut under = self.session.shapes.build.clone();
        let is_bent = under.group_of(&piece).is_some_and(|group| group.deform.is_on());
        if let Some(id) = whole {
            let mut at = 0;
            under.pieces.retain(|other| {
                at += 1;
                other.group != id || at - 1 == index
            });
        } else if let Some(group) = under.group_mut(piece.group).filter(|_| is_bent) {
            // A shape of a bent group is set down in the group as it was made, straight: what it
            // rests on there, it rests on once that is bent.
            group.deform = sculpt_solid::Deform::default();
        }
        // A whole group that is bent goes down as it is seen, all of it.
        let to = match whole.filter(|_| is_bent) {
            Some(id) => sit_bent(&self.session.shapes.build, id).map(|by| piece.position + by),
            None => sit_on(&under, index),
        };
        match to {
            Some(to) => {
                // The others picked with it go down with it.
                let by = to - piece.position;
                let group = self.session.group();
                self.session.edit(cx.time, |shapes, _| {
                    for &i in &group {
                        shapes.build.pieces[i].position += by;
                        shapes.build.pieces[i].repeat.centre += by;
                    }
                    if let Some(of) = whole.and_then(|id| shapes.build.group_mut(id)) {
                        of.repeat.centre += by;
                    }
                });
                let moved = self.space.length_to_world(to.distance(piece.position));
                self.say(cx, format!("Set {name} down on the surface below it ({}).", sculpt_geom::units::format(moved, cx.unit, true)), true);
                true
            }
            None => {
                self.say(cx, format!("There is nothing under {name} to set it down on: turn it so its bottom faces the surface."), false);
                false
            }
        }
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
            Some(kind) if kind != Kind::Lasso && cx.hovering && !self.gesture.is_dragging() => {
                let (centre, normal) = self.spot_on(cx, cx.pointer);
                Some((self.space.to_build(centre), self.default_radius(cx), self.standing_turn(normal)))
            }
            _ => None,
        };
    }

    /// The folder the saved parts are kept in, this run.
    pub(crate) fn parts_folder(cx: &Ctx) -> Option<std::path::PathBuf> {
        crate::parts::folder(cx.library)
    }

    /// Reads which parts there are again.
    pub(crate) fn refresh_parts(&mut self, cx: &Ctx) {
        self.parts = Self::parts_folder(cx).map(|f| crate::parts::list(&f)).unwrap_or_default();
    }

    /// Saves every shape of the build as the part `name`. What to say.
    pub(crate) fn save_part(&mut self, cx: &Ctx, name: &str) -> Result<String, String> {
        let folder = Self::parts_folder(cx).ok_or("Parts cannot be saved in this run: it keeps no files.")?;
        let file = crate::parts::file_name(name).ok_or("Give the part a name.")?;
        let shapes = &self.session.shapes;
        let unit = self.space.length_to_world(1.0);
        // The shapes picked, when more than one is (or a whole group), in the list's order;
        // otherwise all of them. A group picked whole is saved as a group, and comes back as one.
        let mut group = self.session.group();
        group.sort_unstable();
        let (build, names) = if group.len() > 1 || self.session.picked_group().is_some() {
            let pieces = group.iter().map(|&i| shapes.build.pieces[i]).collect();
            (sculpt_solid::Build { pieces, ..shapes.build.clone() }, group.iter().map(|&i| shapes.names[i].clone()).collect::<Vec<_>>())
        } else {
            (shapes.build.clone(), shapes.names.clone())
        };
        let part = crate::parts::part_of(&build, &names, &shapes.group_names, unit).ok_or("There are no shapes to save as a part yet.")?;
        let replaced = self.parts.iter().any(|p| p.eq_ignore_ascii_case(&file));
        crate::parts::save(&folder, &file, &part, shapes.fixed_edges)?;
        self.refresh_parts(cx);
        Ok(if replaced { format!("Saved the part {file} over the one before.") } else { format!("Saved the part {file}: pick it in Parts to put it in any build.") })
    }

    /// Puts the saved part `name` into the build, the middle of its bottom at `world`, standing up
    /// from a surface facing `normal`, as one step. The first of its shapes is selected.
    pub(crate) fn place_part(&mut self, cx: &Ctx, name: &str, world: Vec3, normal: Option<Vec3>) -> Result<usize, String> {
        let folder = Self::parts_folder(cx).ok_or("Parts cannot be read in this run.")?;
        let part = crate::parts::load(&folder, name)?;
        if self.session.shapes.len() + part.pieces.len() > crate::shapes::MAX_SHAPES {
            return Err(format!("The part has {} shapes, more than this object has room for.", part.pieces.len()));
        }
        let before = self.session.snapshot();
        let mut anchor = Piece::new(Kind::Ball).at(self.space.to_build(world));
        self.centre_on_first(cx, &mut anchor);
        let scale = part.unit / self.space.length_to_world(1.0).max(1e-12);
        let turn = if crate::parts::repeats(&part) { Quat::IDENTITY } else { self.standing_turn(normal) };
        let first = self.session.shapes.len();
        // The part's groups come in as groups of their own, under ids this build has not used.
        let shapes = &mut self.session.shapes;
        let mut ids: Vec<(u32, u32)> = Vec::new();
        for (group, group_name) in part.groups.iter().zip(&part.group_names) {
            let id = shapes.build.fresh_group_id();
            ids.push((group.id, id));
            let taken = group_name.is_empty() || shapes.find_group(group_name).is_some();
            let group_name = if taken { shapes.fresh_group_name() } else { group_name.clone() };
            shapes.build.groups.push(sculpt_solid::Group { id, ..crate::parts::moved_group(group, turn, anchor.position, scale) });
            shapes.group_names.push(group_name);
        }
        for (piece, piece_name) in part.pieces.iter().zip(&part.names) {
            let mut piece = crate::parts::moved(piece, turn, anchor.position, scale);
            piece.group = ids.iter().find(|(old, _)| *old == piece.group).map_or(0, |(_, new)| *new);
            shapes.push(piece, Some(piece_name.clone()).filter(|n| !n.is_empty()));
        }
        // A group no piece came in for is dropped again, and each group's pieces brought together.
        shapes.tidy_groups();
        for sculpt in &part.sculpts {
            let sculpts = &mut self.session.shapes.build.sculpts;
            if !sculpts.iter().any(|s| s.key() == sculpt.key()) {
                sculpts.push(sculpt.clone());
            }
        }
        for stamp in &part.stamps {
            let stamps = &mut self.session.shapes.build.stamps;
            if !stamps.iter().any(|s| s.key() == stamp.key()) {
                stamps.push(stamp.clone());
            }
        }
        let placed: Vec<usize> = (first..self.session.shapes.len()).collect();
        self.session.set_group(&placed);
        // A part that is one group comes in picked as that group.
        if let [(_, id)] = ids.as_slice() {
            if self.session.shapes.members(*id) == placed {
                self.session.pick_group(*id);
            }
        }
        self.session.changed(before, cx.time, true);
        self.armed = None;
        Ok(first)
    }

    /// The line the panel shows when there is no message.
    pub(crate) fn hint(&self, _cx: &Ctx) -> String {
        if self.armed == Some(Kind::Lasso) {
            return "Draw a silhouette in the viewport, then release to give it depth.".to_owned();
        }
        if let Some(name) = &self.armed_part {
            return format!("Click where the part {name} goes: it stands on the surface there.");
        }
        if let Some(words) = self.armed_text() {
            return if words {
                "Click where the words go: they lie on the surface there. Drag to size them, then type your own in the panel.".to_owned()
            } else {
                "Click where the picture goes: it lies on the surface there. Drag to size it.".to_owned()
            };
        }
        if let Some(kind) = self.armed {
            return format!("Click where the {} goes. Drag to size it.", kind.name().to_lowercase());
        }
        if self.session.shapes.is_empty() {
            return "Pick a shape to start a new object.".to_owned();
        }
        if self.session.picked_group().is_some() {
            return "The whole group is picked: the gizmo moves, turns and sizes it as one. Click one of its shapes again to pick just that shape.".to_owned();
        }
        if self.session.group().len() > 1 {
            return "The gizmo moves them together. G groups them, so they act on each other first: a cutter then cuts only its group.".to_owned();
        }
        if self.pull_has_pointer() {
            return "Drag the dot to pull this side out or push it in. The opposite side stays where it is.".to_owned();
        }
        // A shape of a bent group is handled where it is seen, and has no dots to pull.
        if self.session.selected.is_some_and(|index| crate::bend::warp_of(&self.session.shapes, index).is_some()) {
            return "Its group is bent, and it rides the bend: use the gizmo, or drag it, to move it along the curve. S sets it down on the shape under it, C copies it, Delete removes it.".to_owned();
        }
        if self.session.selected.is_some() {
            return "Use the gizmo to move, turn or size it, or drag a dot on one of its sides to pull that side alone. S sets it down on the surface, C copies it, Delete removes it.".to_owned();
        }
        "Click a shape to pick it, or pick a shape above to add one.".to_owned()
    }
}

/// Where a point in the world goes when the shape the gizmo holds goes from `from` to `to`: carried
/// along as if fixed to it, turned about it and stretched as it is stretched.
fn follow(point: Vec3, from: Placement, to: Placement) -> Vec3 {
    let k = to.scale / from.scale.max(Vec3::splat(1e-9));
    to.position + to.rotation * ((from.rotation.inverse() * (point - from.position)) * k)
}

/// Where piece `index` of `build` stands once set down on the shapes before it in the list (all the
/// others when it is the first): moved along its own -Y until the lowest of its underside touches
/// their surface, or up out of it until it just rests on it. `None` if nothing is under it.
pub(crate) fn sit_on(build: &Build, index: usize) -> Option<Vec3> {
    let piece = build.pieces.get(index)?.sane();
    let mut others = build.clone();
    others.pieces = if index == 0 { build.pieces[1..].to_vec() } else { build.pieces[..index].to_vec() };
    if !others.has_solid() {
        return None;
    }
    let field = others.field();
    let size = field.bounds().size().max_element().max(1e-4);
    let (up, down) = (piece.rotation * Vec3::Y, piece.rotation * Vec3::NEG_Y);
    let h = piece.half;
    // The underside: straight up through the piece from below its box, on a grid across it.
    const ACROSS: usize = 7;
    let mut travel: Option<f32> = None;
    for i in 0..ACROSS {
        for k in 0..ACROSS {
            let at = |n: usize| n as f32 / (ACROSS - 1) as f32 * 2.0 - 1.0;
            let below = piece.position + piece.rotation * Vec3::new(at(i) * h.x * 0.98, -h.y * 1.05 - size * 1e-3, at(k) * h.z * 0.98);
            let Some(t) = piece_raycast(&piece, below, up) else { continue };
            let Some(s) = fall(&field, below + up * t, up, size) else { continue };
            travel = Some(travel.map_or(s, |m: f32| m.min(s)));
        }
    }
    travel.map(|t| piece.position + down * t)
}

/// How far the point `foot` of an underside goes down (against `up`) to meet `field`: below zero
/// when it is inside and has to come up. `None` with nothing under it.
fn fall(field: &sculpt_solid::Field, foot: Vec3, up: Vec3, size: f32) -> Option<f32> {
    if field.distance(foot) >= 0.0 {
        return field.pick(foot, -up).map(|hit| hit.distance);
    }
    // Inside: back out along `up` until outside.
    let mut t = 0.0;
    let mut steps = 0;
    loop {
        let d = field.distance(foot + up * t);
        if d >= 0.0 || steps > 512 {
            break;
        }
        t += (-d / field.lipschitz()).max(size * 1e-5);
        steps += 1;
    }
    Some(-t)
}

/// How far the whole bent group `id` goes, along its first shape's down, to rest on the shapes
/// above it in the list (below it, for the first of the list): the group as it is seen, bend and
/// all, met from below on a grid of lines up through it.
pub(crate) fn sit_bent(build: &Build, id: u32) -> Option<Vec3> {
    let members = build.members(id);
    let first = *members.first()?;
    let lead = build.pieces[first].sane();
    // The group on its own, as the solid it makes, and what it lands on.
    let mut alone = build.clone();
    alone.pieces.retain(|piece| piece.group == id);
    alone.groups.retain(|group| group.id == id);
    for group in &mut alone.groups {
        *group = sculpt_solid::Group { mode: sculpt_solid::Mode::Add, blend: 0.0, shown: true, repeat: Default::default(), ..*group };
    }
    (alone.mirror, alone.radial) = ([false; 3], Default::default());
    let mut others = build.clone();
    match first {
        0 => others.pieces.retain(|piece| piece.group != id),
        _ => others.pieces.truncate(first),
    }
    if !others.has_solid() || !alone.has_solid() {
        return None;
    }
    let (group, field) = (alone.field(), others.field());
    let size = field.bounds().size().max_element().max(1e-4);
    let (x, up, z) = (lead.rotation * Vec3::X, lead.rotation * Vec3::Y, lead.rotation * Vec3::Z);
    // The group's box across its down, and how far down it reaches.
    let bounds = group.bounds();
    let (mut low, mut high, mut bottom) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY), f32::INFINITY);
    for corner in 0..8 {
        let pick = |bit: usize, axis: usize| if corner & bit != 0 { bounds.max[axis] } else { bounds.min[axis] };
        let corner = Vec3::new(pick(1, 0), pick(2, 1), pick(4, 2));
        let across = Vec2::new(corner.dot(x), corner.dot(z));
        (low, high, bottom) = (low.min(across), high.max(across), bottom.min(corner.dot(up)));
    }
    // How far the underside falls on the line up through `across`.
    let fall_at = |across: Vec2| {
        let below = x * across.x + z * across.y + up * (bottom - size * 1e-3);
        fall(&field, group.pick(below, up)?.position, up, size)
    };
    const ACROSS: usize = 9;
    let mut least: Option<(f32, Vec2)> = None;
    let consider = |across: Vec2, least: &mut Option<(f32, Vec2)>| {
        if let Some(s) = fall_at(across).filter(|&s| least.is_none_or(|(least, _)| s < least)) {
            *least = Some((s, across));
        }
    };
    for i in 0..ACROSS {
        for k in 0..ACROSS {
            let share = |n: usize| (n as f32 + 0.5) / ACROSS as f32;
            consider(low + (high - low) * Vec2::new(share(i), share(k)), &mut least);
        }
    }
    // A bent underside is lowest at a spot between the lines, as a rule: closed in on from the
    // lowest line, by halves.
    let mut step = (high - low) / ACROSS as f32 * 0.5;
    for _ in 0..7 {
        let Some((_, middle)) = least else { break };
        for (i, k) in [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.0, 1.0)] {
            consider((middle + step * Vec2::new(i, k)).clamp(low, high), &mut least);
        }
        step *= 0.5;
    }
    least.map(|(t, _)| -up * t)
}
