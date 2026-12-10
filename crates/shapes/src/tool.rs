//! The Shape Builder tool as the app hosts it: an object built from simple shapes that add, cut and
//! blend, which stays editable after it is made.
//!
//! The scene only ever holds an ordinary mesh; the tool holds the shapes. While the tool is up it
//! edits one build (`session.rs`) with its own Ctrl+Z, and shows it as a live preview: a quick one at
//! once, then, left alone a moment, the object exactly as it will be made (`look.rs`). Putting the
//! tool away, by any route, builds the shapes into the object off the interface thread and commits one
//! scene step (`bake.rs`); a preview that is already the object is simply handed over. The tool remembers which meshes it built from which shapes (`memory.rs`), so
//! the scene's own undo and redo give back the shapes that go with the mesh they give back, and a
//! mesh that has been sculpted since is noticed and not overwritten until a shape is changed.
//!
//! | Input | Action |
//! | --- | --- |
//! | A shape tile, then click | Place that shape on the surface under the pointer; drag to size it |
//! | Click a shape | Pick it: the gizmo moves, turns and sizes it. A shape of a group picks its whole group; a second click picks the shape itself |
//! | Shift+click a shape | Pick it along with the ones picked |
//! | Drag a shape | Move it (or its whole group), on the plane facing you |
//! | Click empty space | Let go of the picked shape |
//! | G | Make a group of the picked shapes: they act on each other first, then join the rest as one |
//! | Shift+G | Take the picked group apart |
//! | Delete | Delete the picked shape, or the picked group |
//! | C | Copy the picked shape, or the picked group |
//! | Enter | Done: make the object and put the tool away |
//! | Esc | Let go of a tile; else put the tool away (the object is made all the same) |
//! | Ctrl+Z / Ctrl+Shift+Z | Undo / redo a change of shapes |

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;
use sculpt_geom::Aabb;
use sculpt_solid::Kind;
use sculpt_toolkit::{
    Arrival, Button, CommandInfo, Ctx, Draw, Event, GizmoTarget, Info, Key, Loss, ObjectId, Placement, Saved, Style, Tool,
};

use crate::bake::Baking;
use crate::gestures::Gesture;
use crate::look::{CLAY, Look};
use crate::memory::{Memory, sign};
use crate::panel::Fields;
use crate::saved::{Kept, from_saved, to_saved};
use crate::session::{Session, Target};
use crate::shapes::{Shapes, Space};

/// How long a message stays in the panel before the hint comes back.
const NOTE_SECONDS: f64 = 6.0;

pub struct ShapesTool {
    pub(crate) session: Session,
    /// Every object made here, with its shapes and the meshes they were built into.
    pub(crate) memory: BTreeMap<ObjectId, Memory>,
    /// Builds on their way into objects.
    pub(crate) jobs: Vec<Baking>,
    /// Objects a file says hold edits their mesh does not show: built on the next frame.
    pub(crate) rebuild: BTreeSet<ObjectId>,
    /// Objects whose origin moved, to sign their moved mesh on the next frame.
    resign: BTreeSet<ObjectId>,
    pub(crate) next_token: u64,
    /// The shape a tile has armed: the next press places it.
    pub(crate) armed: Option<Kind>,
    pub(crate) gesture: Gesture,
    pub(crate) look: Look,
    /// Where the build being edited stands in the world, this frame.
    pub(crate) space: Space,
    pub(crate) gizmo_target: Option<GizmoTarget>,
    /// The scene's selected object as last seen, to notice the user picking another.
    pub(crate) last_active: Option<ObjectId>,
    pub(crate) fields: Fields,
    /// What the panel says for a few seconds instead of the hint: the words, good news or not, until.
    pub(crate) note: Option<(String, bool, f64)>,
    /// Where the armed shape would go, under the pointer: its centre in the build, its radius and its
    /// turn there.
    pub(crate) placing_at: Option<(Vec3, f32, glam::Quat)>,
    /// A new shape placed on a surface stands up from it (its own Y along the surface's normal).
    pub(crate) align: bool,
    /// The saved part armed in the Parts card: the next press puts it there.
    pub(crate) armed_part: Option<String>,
    /// The saved parts, by name, as last read from their folder.
    pub(crate) parts: Vec<String>,
    /// What the Parts card's name box holds.
    pub(crate) part_name: String,
    /// The part whose Delete was pressed once: a second press deletes it.
    pub(crate) deleting_part: Option<String>,
    /// An object on its way to being a shape (Use a Sculpt).
    pub(crate) readying: Option<crate::sculpts::Readying>,
    /// The hint the status line was last given, so it is told again only when it changes: it keeps
    /// up with the build whoever changed it, a hand or an agent.
    told: String,
}

impl Default for ShapesTool {
    fn default() -> ShapesTool {
        ShapesTool::new()
    }
}

/// The tool, ready to register with the app.
pub fn tool() -> Box<dyn Tool> {
    Box::new(ShapesTool::new())
}

/// The size of the scene's main object (the first in the list), which a first shape is sized from.
pub(crate) fn reference_size(cx: &Ctx) -> f32 {
    let scene = cx.scene();
    let Some(&main) = scene.objects().first() else { return 1.0 };
    let bounds = scene.bounds(main);
    if bounds.is_empty() {
        return 1.0;
    }
    let half = bounds.size() * 0.5;
    ((half.x + half.y + half.z) / 3.0 * 2.0).clamp(0.05, 20.0)
}

/// The box round everything visible in the scene.
pub(crate) fn scene_bounds(cx: &Ctx) -> Aabb {
    let scene = cx.scene();
    scene
        .objects()
        .into_iter()
        .filter(|&id| scene.info(id).is_some_and(|info| info.visible))
        .map(|id| scene.bounds(id))
        .filter(|bounds| !bounds.is_empty())
        .fold(Aabb::EMPTY, Aabb::union)
}

impl ShapesTool {
    pub fn new() -> ShapesTool {
        ShapesTool {
            session: Session::new_build(0, &Shapes::default()),
            memory: BTreeMap::new(),
            jobs: Vec::new(),
            rebuild: BTreeSet::new(),
            resign: BTreeSet::new(),
            next_token: 1,
            armed: None,
            gesture: Gesture::None,
            look: Look::default(),
            space: Space::IDENTITY,
            gizmo_target: None,
            last_active: None,
            fields: Fields::default(),
            note: None,
            placing_at: None,
            align: true,
            armed_part: None,
            parts: Vec::new(),
            part_name: String::new(),
            deleting_part: None,
            readying: None,
            told: String::new(),
        }
    }

    /// The shapes being edited.
    pub fn shapes(&self) -> &Shapes {
        &self.session.shapes
    }

    /// The object being edited, or `None` for a new build that is not an object yet.
    pub fn editing(&self) -> Option<ObjectId> {
        self.session.object()
    }

    pub fn selected(&self) -> Option<usize> {
        self.session.selected
    }

    /// Whether the object being edited has been sculpted since its shapes were built.
    pub fn is_sculpted(&self) -> bool {
        self.session.sculpted
    }

    /// Whether a build is on its way into an object.
    pub fn is_building(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// The shapes the tool remembers for an object.
    pub fn remembered(&self, object: ObjectId) -> Option<&Shapes> {
        self.memory.get(&object).map(|m| &m.shapes)
    }

    /// Says what happened: in the panel for a few seconds, and in the status line.
    pub(crate) fn say(&mut self, cx: &mut Ctx, text: impl Into<String>, ok: bool) {
        let text = text.into();
        self.note = Some((text.clone(), ok, cx.time + NOTE_SECONDS));
        self.told.clear();
        cx.status(text, ok);
    }

    /// Where a build for `target` stands in the world: an object's own place, or the world's middle
    /// for a new one.
    pub(crate) fn space_of(&self, cx: &Ctx, target: Target, offset: Vec3) -> Space {
        let placement = match target {
            Target::Object(id) => cx.scene().info(id).map_or(Placement::IDENTITY, |info| info.placement),
            Target::New(_) => Placement::IDENTITY,
        };
        Space { placement, offset }
    }

    pub(crate) fn refresh_space(&mut self, cx: &Ctx) {
        self.space = self.space_of(cx, self.session.target, self.session.shapes.offset);
    }

    /// The name of what is being edited, for the panel and the agent.
    pub(crate) fn editing_name(&self, cx: &Ctx) -> Option<String> {
        let object = self.session.object()?;
        cx.scene().info(object).map(|info| info.name.to_owned())
    }

    // ------------------------------------------------------------------------- memory

    /// Looks at an object's mesh against what the tool built: a mesh the tool built (the scene's undo
    /// or redo gave it back) brings its shapes back. Returns whether the mesh is one the tool knows.
    fn look_at(&mut self, cx: &Ctx, object: ObjectId) -> Option<bool> {
        let view = cx.scene().mesh(object)?;
        let signature = sign(&view);
        let memory = self.memory.get_mut(&object)?;
        memory.seen = Some(view.id);
        let known = memory.take_up(signature) || (!memory.pending && memory.built == Some(signature));
        memory.clean = known;
        Some(known)
    }

    /// Objects whose origin moved while their mesh was the tool's own: the moved mesh is signed and
    /// kept as built from the shapes, which moved with it.
    fn sign_moved(&mut self, cx: &mut Ctx) {
        for object in std::mem::take(&mut self.resign) {
            let Some(view) = cx.scene().mesh(object) else { continue };
            let (signature, id) = (sign(&view), view.id);
            let Some(memory) = self.memory.get_mut(&object) else { continue };
            let shapes = memory.shapes.clone();
            memory.record(signature, shapes.clone());
            memory.seen = Some(id);
            if self.session.target == Target::Object(object) && !self.session.sculpted {
                self.session.base = Some(shapes);
            }
        }
    }

    /// Every remembered object whose mesh was replaced since it was last looked at is looked at again,
    /// so the shapes the file keeps for it are the ones that go with its mesh.
    fn follow_meshes(&mut self, cx: &mut Ctx) {
        let changed: Vec<ObjectId> = self
            .memory
            .iter()
            .filter(|(id, memory)| cx.scene().info(**id).is_some_and(|info| Some(info.mesh) != memory.seen))
            .map(|(id, _)| *id)
            .collect();
        for object in changed {
            let known = self.look_at(cx, object);
            if self.session.target == Target::Object(object) {
                self.after_scene_step(cx, object, known == Some(true));
            }
        }
    }

    /// The object being edited was given another mesh by the scene (undo, redo): take up the shapes
    /// that go with it, or note that it is not one the tool built.
    fn after_scene_step(&mut self, cx: &mut Ctx, object: ObjectId, known: bool) {
        let Some(memory) = self.memory.get(&object) else { return };
        if self.session.needs_bake() && self.session.can_undo(false) {
            // Edits not built yet stay; only what the mesh shows is noted.
            self.session.base = known.then(|| memory.shapes.clone());
            self.session.sculpted = !known;
            return;
        }
        let selected = self.session.selected;
        self.session = Session::of_object(object, memory.shapes.clone(), known.then(|| memory.shapes.clone()), !known);
        self.session.selected = selected.filter(|&i| i < self.session.shapes.len());
        self.look.invalidate();
        if known {
            cx.repaint();
        }
    }

    /// A session on an object's shapes as the tool remembers them, looked at against its mesh now.
    fn session_of(&mut self, cx: &Ctx, object: ObjectId) -> Session {
        let known = self.look_at(cx, object) == Some(true);
        let memory = &self.memory[&object];
        let pending = memory.pending;
        let base = (known && !pending).then(|| memory.shapes.clone());
        Session::of_object(object, memory.shapes.clone(), base, !known && !pending)
    }

    /// Writes the session's shapes into what the tool remembers of its object.
    pub(crate) fn stash(&mut self) {
        let Target::Object(object) = self.session.target else { return };
        let pending = self.session.needs_bake();
        if let Some(memory) = self.memory.get_mut(&object) {
            memory.shapes = self.session.shapes.clone();
            memory.pending |= pending;
        }
    }

    // ------------------------------------------------------------------------- sessions

    /// Ends the session: its shapes are built if they need to be. Gestures end where they are.
    pub(crate) fn close_session(&mut self, cx: &mut Ctx) {
        self.end_gesture(cx);
        self.armed = None;
        self.armed_part = None;
        // A sculpt still being made ready belongs to this build: it is dropped with it.
        self.readying = None;
        if self.session.needs_bake() {
            self.bake_session(cx, false);
        }
        self.stash();
    }

    /// Starts a new, empty build, building the one before first if it needs it.
    pub fn start_new(&mut self, cx: &mut Ctx) {
        self.close_session(cx);
        let token = self.next_token;
        self.next_token += 1;
        self.session = Session::new_build(token, &self.session.shapes);
        self.look.invalidate();
        self.refresh_space(cx);
    }

    /// Edits an object's shapes, building the build before first if it needs it. False if the tool
    /// remembers no shapes for it.
    pub fn edit_object(&mut self, cx: &mut Ctx, object: ObjectId) -> bool {
        if !self.memory.contains_key(&object) || !cx.scene().exists(object) {
            return false;
        }
        if self.session.target == Target::Object(object) {
            return true;
        }
        self.close_session(cx);
        self.session = self.session_of(cx, object);
        self.look.invalidate();
        self.refresh_space(cx);
        true
    }

    /// Forgets the shapes of the object being edited: as far as the tool is concerned it is plain clay
    /// from now on. A new build starts.
    pub fn forget_shapes(&mut self, cx: &mut Ctx) {
        let Some(object) = self.session.object() else { return };
        self.memory.remove(&object);
        self.jobs.retain(|b| b.target != Target::Object(object));
        let token = self.next_token;
        self.next_token += 1;
        self.session = Session::new_build(token, &self.session.shapes);
        self.look.invalidate();
        let name = cx.scene().info(object).map(|info| info.name.to_owned()).unwrap_or_default();
        self.say(cx, format!("{name} is plain clay now. Pick a shape to start a new object."), true);
    }

    /// Picks up where the scene is: the selected object's shapes if it has any, or the build that is
    /// still on its way into an object, or a new, empty build.
    fn pick_up(&mut self, cx: &mut Ctx) {
        let active = cx.scene().active();
        self.last_active = Some(active);
        if self.memory.contains_key(&active) && cx.scene().exists(active) {
            let fresh = self.session_of(cx, active);
            // The same object, as it was left: the session goes on, its history with it.
            let same = self.session.target == Target::Object(active)
                && fresh.base == self.session.base
                && fresh.sculpted == self.session.sculpted
                && fresh.shapes == self.session.shapes;
            if !same {
                self.session = fresh;
                self.look.invalidate();
            }
            return;
        }
        // A new build goes on (it may be on its way into its object still); anything else starts a
        // new, empty one.
        if !matches!(self.session.target, Target::New(_)) {
            let token = self.next_token;
            self.next_token += 1;
            self.session = Session::new_build(token, &self.session.shapes);
            self.look.invalidate();
        }
    }

    /// While the tool is up: the object being edited may have gone (undone away, deleted), or the
    /// user may have picked another object that has shapes, which is then the one edited.
    fn follow_selection(&mut self, cx: &mut Ctx) {
        if let Target::Object(object) = self.session.target {
            if !cx.scene().exists(object) {
                let token = self.next_token;
                self.next_token += 1;
                self.session = Session::new_build(token, &self.session.shapes);
                self.look.invalidate();
            }
        }
        let active = cx.scene().active();
        if self.last_active == Some(active) {
            return;
        }
        self.last_active = Some(active);
        if self.memory.contains_key(&active) && self.session.target != Target::Object(active) && cx.scene().exists(active) {
            self.edit_object(cx, active);
        }
    }

    // ------------------------------------------------------------------------- drawing

    /// The preview of the build being edited, its ghosts, and the shape a tile is about to place.
    fn draw_session(&mut self, cx: &mut Ctx, draw: &mut Draw) {
        let moving = self.session.moving(cx.time) || self.gesture.is_dragging();
        let building = self.jobs.iter().any(|b| b.target == self.session.target);
        let stands_in = self.session.needs_bake() || building || (self.session.object().is_none() && !self.session.shapes.is_empty());
        let matrix = self.space.matrix();
        if stands_in {
            let before = self.look.preview.version();
            self.look.refresh(&self.session.shapes.build, self.session.shapes.detail, moving);
            if self.look.preview.version() != before {
                // The panel says what the view shows: it is drawn again now that this has changed.
                cx.repaint();
            }
            draw.instances(&self.look.preview, Style::solid(CLAY).in_picture(), &[matrix]);
            if let Some(object) = self.session.object() {
                draw.hide(object);
            }
        } else {
            // The object itself shows these shapes: there is nothing to preview.
            self.look.stop();
        }
        if !cx.clean_view {
            self.look.draw_ghosts(draw, &self.session.shapes.build, &self.session.group(), matrix);
            if let (Some(kind), Some((centre, radius, turn))) = (self.armed, self.placing_at) {
                self.look.draw_placing(draw, kind, centre, radius, turn, matrix);
            }
        }
        // A preview on its way is taken in on a later frame.
        if moving || self.look.busy() {
            cx.repaint();
        }
    }

    /// Builds on their way, while the tool is away: the preview stands in for the stale object until
    /// the build lands.
    fn draw_jobs(&self, cx: &Ctx, draw: &mut Draw) {
        for baking in &self.jobs {
            if cx.active && baking.target == self.session.target {
                continue;
            }
            let space = self.space_of(cx, baking.target, baking.shapes.offset);
            draw.instances(&baking.preview, Style::solid(CLAY).in_picture(), &[space.matrix()]);
            if let Target::Object(object) = baking.target {
                draw.hide(object);
            }
        }
    }

    /// The gizmo's target: the selected shape, where it stands in the world.
    fn refresh_gizmo(&mut self) {
        self.gizmo_target = self.session.selected_piece().map(|piece| {
            let placement = self.space.piece_to_world(piece);
            GizmoTarget::body(placement, placement.scale.min_element() * 0.3)
        });
    }
}

impl Tool for ShapesTool {
    fn info(&self) -> Info {
        Info {
            id: "shapes",
            name: "Shape Builder",
            icon: "tool_shapes",
            tip: "Build an object from simple shapes that add, cut and blend. It stays editable: come back and change any shape.",
            hotkey: None,
        }
    }

    fn enter(&mut self, cx: &mut Ctx) {
        self.refresh_parts(cx);
        self.pick_up(cx);
        self.refresh_space(cx);
        let hint = self.hint(cx);
        cx.status(hint.clone(), true);
        self.told = hint;
    }

    fn leave(&mut self, cx: &mut Ctx) {
        self.close_session(cx);
        // The preview's mesh is let go of: it can be as large as the object.
        self.look.invalidate();
        self.gizmo_target = None;
        self.placing_at = None;
    }

    fn input(&mut self, cx: &mut Ctx, event: Event) -> bool {
        match event {
            Event::Press(Button::Left) => self.press(cx),
            Event::Drag => {
                self.drag(cx);
                true
            }
            Event::Release => {
                self.release(cx);
                true
            }
            Event::Click(Button::Left) => self.click(cx),
            Event::Gizmo(placement, phase) => {
                self.gizmo_event(cx, placement, phase);
                true
            }
            Event::KeyDown(Key::Delete | Key::Backspace) => self.delete_selected(cx),
            Event::KeyDown(Key::C) => self.copy_selected(cx, None).is_some(),
            Event::KeyDown(Key::G) if !cx.mods.ctrl => {
                let done = if cx.mods.shift { self.ungroup_picked(cx) } else { self.group_selected(cx) };
                match done {
                    Ok(text) => self.say(cx, text, true),
                    Err(e) => self.say(cx, e, false),
                }
                true
            }
            Event::KeyDown(Key::S) if !cx.mods.ctrl => self.sit_selected(cx),
            Event::KeyDown(Key::Enter) => {
                cx.finish();
                true
            }
            Event::KeyDown(Key::Escape) if self.armed.is_some() || self.armed_part.is_some() => {
                self.armed = None;
                self.armed_part = None;
                true
            }
            Event::Undo => self.step(cx, false),
            Event::Redo => self.step(cx, true),
            _ => false,
        }
    }

    fn frame(&mut self, cx: &mut Ctx, draw: &mut Draw) {
        // A build started here lands even if the tool was put away meanwhile.
        self.land_jobs(cx);
        self.sign_moved(cx);
        self.follow_meshes(cx);
        self.start_rebuilds(cx);
        self.draw_jobs(cx, draw);
        if !cx.active {
            return;
        }
        self.follow_selection(cx);
        self.refresh_space(cx);
        self.land_sculpt(cx);
        self.refresh_placing(cx);
        self.draw_session(cx, draw);
        self.refresh_gizmo();
        if self.note.as_ref().is_some_and(|(_, _, until)| cx.time > *until) {
            self.note = None;
        }
        if self.note.is_none() {
            let hint = self.hint(cx);
            if hint != self.told {
                cx.status(hint.clone(), true);
                self.told = hint;
            }
        }
    }

    fn panel(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        self.show_panel(ui, cx);
    }

    fn can_undo(&self, redo: bool) -> bool {
        self.session.can_undo(redo)
    }

    fn gizmo(&self) -> Option<GizmoTarget> {
        self.gizmo_target
    }

    fn scaffold_at_risk(&self, _loss: Loss) -> Option<String> {
        let unmade = |shapes: &Shapes| {
            let n = shapes.len();
            Some(if n == 1 { "a Shape Builder object of 1 shape (Done first)".to_owned() } else { format!("a Shape Builder object of {n} shapes (Done first)") })
        };
        if let Some(baking) = self.jobs.iter().find(|b| matches!(b.target, Target::New(_))) {
            return unmade(&baking.shapes);
        }
        if matches!(self.session.target, Target::New(_)) && self.session.needs_bake() {
            return unmade(&self.session.shapes);
        }
        None
    }

    fn save_object(&self, object: ObjectId) -> Option<Saved> {
        let memory = self.memory.get(&object)?;
        let editing = self.session.target == Target::Object(object);
        let shapes = if editing { &self.session.shapes } else { &memory.shapes };
        let pending = memory.pending || (editing && self.session.needs_bake());
        Some(to_saved(&Kept { shapes: shapes.clone(), signature: memory.built, pending }))
    }

    fn load_objects(&mut self, objects: Vec<(ObjectId, Saved)>, arrival: Arrival) {
        if arrival == Arrival::Replaced {
            self.session.forget_history();
            self.end_gesture_quietly();
        }
        for (object, saved) in objects {
            let Some(kept) = from_saved(&saved) else { continue };
            let mut memory = Memory { shapes: kept.shapes.clone(), built: kept.signature, pending: kept.pending, known: Vec::new(), seen: None, clean: false };
            if let (Some(signature), false) = (kept.signature, kept.pending) {
                memory.known.push((signature, kept.shapes));
            }
            if kept.pending {
                self.rebuild.insert(object);
            }
            self.memory.insert(object, memory);
        }
    }

    fn origin_moved(&mut self, object: ObjectId, from: Placement, to: Placement) {
        // The mesh slid the other way inside the object, so the shapes slide with it.
        let fix = |v: f32| if v.is_finite() && v.abs() > 1e-6 { v } else { 1.0 };
        let scale = Vec3::new(fix(to.scale.x), fix(to.scale.y), fix(to.scale.z));
        let shift = to.rotation.inverse() * (to.position - from.position) / scale;
        if !shift.is_finite() {
            return;
        }
        let Some(memory) = self.memory.get_mut(&object) else { return };
        memory.shapes.offset -= shift;
        if memory.clean && !memory.pending {
            // The moved mesh is still the shapes' own: signed on the next frame. (The scene's undo of
            // the move gives back the old mesh, which the table knows with the old offset.)
            self.resign.insert(object);
        }
        if self.session.target == Target::Object(object) {
            self.session.shapes.offset -= shift;
            self.session.taken.offset -= shift;
            if let Some(base) = &mut self.session.base {
                base.offset -= shift;
            }
        }
    }

    fn commands(&self) -> &'static [CommandInfo] {
        &crate::commands::COMMANDS
    }

    fn command(&mut self, cx: &mut Ctx, name: &str, args: &Saved) -> Option<Result<String, String>> {
        self.run_command(cx, name, args)
    }

    fn demo(&mut self, cx: &mut Ctx, what: &str) {
        crate::demo::demo(self, cx, what);
    }
}
