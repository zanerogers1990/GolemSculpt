//! The build being edited: whose it is, its shapes, which one is selected, and the tool's own undo
//! history of it (Ctrl+Z while the tool is up), one step per gesture.

use sculpt_solid::Piece;
use sculpt_toolkit::ObjectId;

use crate::shapes::Shapes;

/// Changes closer together than this are one undo step: a slider drag is one step.
const COALESCE_SECONDS: f64 = 0.6;
const MAX_UNDO: usize = 200;

/// What a build becomes when it is finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// It changes this object's mesh.
    Object(ObjectId),
    /// It makes a new object. The number tells one new build from the next.
    New(u64),
}

/// The part of the build Ctrl+Z steps through.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub shapes: Shapes,
    pub selected: Option<usize>,
    /// Every shape picked, the selected one first (see [`Session::group`]).
    pub group: Vec<usize>,
    /// The group of shapes picked as a whole, if one was (see [`Session::picked_group`]).
    pub whole: Option<u32>,
}

pub struct Session {
    pub target: Target,
    pub shapes: Shapes,
    /// The shapes the object's mesh shows, when the tool knows: `None` for a new build, a mesh that has
    /// been sculpted since, or edits a file says are not built yet.
    pub base: Option<Shapes>,
    /// The object has been sculpted (or otherwise changed) since its shapes were built.
    pub sculpted: bool,
    /// The shapes as they were taken up, so a sculpted object is rebuilt only once a shape changes.
    pub taken: Shapes,
    pub selected: Option<usize>,
    /// Other shapes picked along with `selected` (Shift+click), without it. They belong to the pick
    /// they were made with (`also_for`): once `selected` is changed another way, they no longer
    /// count, so nothing that picks a shape needs to know about them.
    also: Vec<usize>,
    also_for: Option<usize>,
    /// A group of shapes (`sculpt_solid::Group`) picked as a whole, and the pick it was made with:
    /// like `also`, it no longer counts once `selected` is changed another way.
    whole: Option<u32>,
    whole_for: Option<usize>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// When the build last changed, so a slider drag is one step and builds draft previews.
    pub changed_at: f64,
    /// Where a gizmo drag began.
    pub gizmo_before: Option<Snapshot>,
}

impl Session {
    /// A new, empty build that will make a new object.
    pub fn new_build(token: u64, like: &Shapes) -> Session {
        let shapes = Shapes { detail: like.detail, fixed_edges: like.fixed_edges, ..Shapes::default() };
        Session::with(Target::New(token), shapes, None, false)
    }

    /// A build of these shapes that will make a new object.
    pub fn new_build_of(token: u64, shapes: Shapes) -> Session {
        Session::with(Target::New(token), shapes, None, false)
    }

    /// The shapes of an object, as the tool remembers them.
    pub fn of_object(object: ObjectId, shapes: Shapes, base: Option<Shapes>, sculpted: bool) -> Session {
        Session::with(Target::Object(object), shapes, base, sculpted)
    }

    fn with(target: Target, shapes: Shapes, base: Option<Shapes>, sculpted: bool) -> Session {
        Session {
            target,
            taken: shapes.clone(),
            shapes,
            base,
            sculpted,
            selected: None,
            also: Vec::new(),
            also_for: None,
            whole: None,
            whole_for: None,
            undo: Vec::new(),
            redo: Vec::new(),
            changed_at: f64::NEG_INFINITY,
            gizmo_before: None,
        }
    }

    pub fn object(&self) -> Option<ObjectId> {
        match self.target {
            Target::Object(id) => Some(id),
            Target::New(_) => None,
        }
    }

    /// Whether the shapes differ from what the object's mesh was built from, so that putting the tool
    /// away must build them. Nothing is built from a build with nothing solid in it.
    pub fn needs_bake(&self) -> bool {
        if !self.shapes.build.has_solid() {
            return false;
        }
        match (self.target, &self.base) {
            (Target::New(_), _) => true,
            (Target::Object(_), Some(base)) => !base.same_geometry(&self.shapes),
            // A sculpted object keeps its sculpting until a shape is actually changed.
            (Target::Object(_), None) if self.sculpted => !self.taken.same_geometry(&self.shapes),
            (Target::Object(_), None) => true,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot { shapes: self.shapes.clone(), selected: self.selected, group: self.group(), whole: self.picked_group() }
    }

    /// Every shape picked: the selected one first, then those Shift+click added, in list order.
    /// Empty when nothing is selected.
    pub fn group(&self) -> Vec<usize> {
        let len = self.shapes.len();
        let Some(first) = self.selected.filter(|&i| i < len) else { return Vec::new() };
        let mut group = vec![first];
        if self.also_for == Some(first) {
            group.extend(self.also.iter().copied().filter(|&i| i < len && i != first));
        }
        group
    }

    /// Picks these shapes, the first the selected one.
    pub fn set_group(&mut self, group: &[usize]) {
        let len = self.shapes.len();
        let mut picked: Vec<usize> = Vec::new();
        for &i in group {
            if i < len && !picked.contains(&i) {
                picked.push(i);
            }
        }
        self.selected = picked.first().copied();
        self.also = picked.iter().skip(1).copied().collect();
        self.also.sort_unstable();
        self.also_for = self.selected;
        self.whole = None;
    }

    /// The group of shapes that is picked as a whole, if one is: its row in the list was clicked,
    /// or one of its shapes in the view. Every shape of it is picked then, and nothing else.
    pub fn picked_group(&self) -> Option<u32> {
        let id = self.whole.filter(|_| self.whole_for == self.selected)?;
        let mut picked = self.group();
        picked.sort_unstable();
        (!picked.is_empty() && picked == self.shapes.members(id)).then_some(id)
    }

    /// Picks a group of shapes as a whole: every shape of it, the first the selected one.
    pub fn pick_group(&mut self, id: u32) {
        let members = self.shapes.members(id);
        self.set_group(&members);
        self.whole = (!members.is_empty()).then_some(id);
        self.whole_for = self.selected;
    }

    /// Picks one shape on its own, even when it is all there is of its group; `None` picks nothing.
    pub fn pick_one(&mut self, index: Option<usize>) {
        self.selected = index.filter(|&i| i < self.shapes.len());
        self.also.clear();
        self.also_for = self.selected;
        self.whole = None;
    }

    /// Adds a shape to what is picked, or takes it out (Shift+click). With nothing picked it becomes
    /// the selected one; taking the selected one out makes the next picked one selected.
    pub fn toggle(&mut self, index: usize) {
        let mut group = self.group();
        match group.iter().position(|&i| i == index) {
            Some(at) => {
                group.remove(at);
            }
            None => group.push(index),
        }
        self.set_group(&group);
    }

    pub fn selected_piece(&self) -> Option<&Piece> {
        self.shapes.build.pieces.get(self.selected?)
    }

    /// Records the build as it was before a change, as an undo step. Changes in quick succession (a
    /// slider being dragged) make one step; `fresh` starts a new one regardless (a button, a gesture).
    pub fn changed(&mut self, before: Snapshot, now: f64, fresh: bool) {
        if self.selected.is_some_and(|i| i >= self.shapes.len()) {
            self.selected = None;
        }
        if before.shapes == self.shapes {
            return;
        }
        if fresh || now - self.changed_at > COALESCE_SECONDS || self.undo.is_empty() {
            self.undo.push(before);
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        // After a fresh step the next slider tick starts a step of its own.
        self.changed_at = if fresh { now - COALESCE_SECONDS * 2.0 } else { now };
    }

    /// Changes the build as one undo step of its own.
    pub fn edit(&mut self, now: f64, change: impl FnOnce(&mut Shapes, &mut Option<usize>)) {
        let before = self.snapshot();
        change(&mut self.shapes, &mut self.selected);
        self.changed(before, now, true);
    }

    /// Steps the history back, or forward with `redo`. False if there is no step.
    pub fn step(&mut self, redo: bool, now: f64) -> bool {
        let now_was = self.snapshot();
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some(snapshot) = from.pop() else { return false };
        to.push(now_was);
        self.shapes = snapshot.shapes;
        self.set_group(&snapshot.group);
        if snapshot.group.is_empty() {
            self.selected = snapshot.selected.filter(|&i| i < self.shapes.len());
        }
        self.whole = snapshot.whole;
        self.whole_for = self.selected;
        self.changed_at = now - COALESCE_SECONDS * 2.0;
        true
    }

    pub fn can_undo(&self, redo: bool) -> bool {
        if redo { !self.redo.is_empty() } else { !self.undo.is_empty() }
    }

    /// Ends the history: its steps no longer apply (a file replaced the scene).
    pub fn forget_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.gizmo_before = None;
    }

    /// Whether the build changed a moment ago: a slider or a drag still moving.
    pub fn moving(&self, now: f64) -> bool {
        now - self.changed_at < 0.25
    }
}

#[cfg(test)]
mod tests {
    use sculpt_solid::Kind;

    use super::*;

    fn session() -> Session {
        let mut session = Session::new_build(1, &Shapes::default());
        session.edit(0.0, |shapes, selected| *selected = Some(shapes.push(Piece::new(Kind::Ball), None)));
        session
    }

    #[test]
    fn an_edit_is_a_step_and_undo_gives_the_selection_back_too() {
        let mut s = session();
        s.edit(1.0, |shapes, selected| *selected = Some(shapes.push(Piece::new(Kind::Box), None)));
        assert_eq!((s.shapes.len(), s.selected), (2, Some(1)));
        assert!(s.step(false, 2.0));
        assert_eq!((s.shapes.len(), s.selected), (1, Some(0)));
        assert!(s.step(true, 3.0));
        assert_eq!(s.shapes.len(), 2);
        assert!(s.step(false, 4.0) && s.step(false, 5.0));
        assert!(!s.step(false, 6.0));
    }

    #[test]
    fn ticks_close_together_are_one_step() {
        let mut s = session();
        for (i, t) in [10.0, 10.1, 10.2, 10.3].into_iter().enumerate() {
            let before = s.snapshot();
            s.shapes.build.pieces[0].blend = 0.1 * (i + 1) as f32;
            s.changed(before, t, false);
        }
        assert!(s.step(false, 11.0));
        assert_eq!(s.shapes.build.pieces[0].blend, Piece::new(Kind::Ball).blend);
        assert!(s.step(false, 12.0), "then the shape's adding");
        assert!(!s.can_undo(false));
    }

    #[test]
    fn a_change_that_changes_nothing_is_no_step() {
        let mut s = session();
        s.forget_history();
        s.edit(1.0, |_, _| {});
        assert!(!s.can_undo(false));
    }

    #[test]
    fn a_sculpted_object_needs_building_only_once_a_shape_changes() {
        let mut shapes = Shapes::default();
        shapes.push(Piece::new(Kind::Ball), None);
        let mut s = Session::of_object(ObjectId(4), shapes.clone(), None, true);
        assert!(!s.needs_bake());
        s.edit(1.0, |shapes, _| shapes.build.pieces[0].blend = 0.9);
        assert!(s.needs_bake());
        let clean = Session::of_object(ObjectId(4), shapes.clone(), Some(shapes), false);
        assert!(!clean.needs_bake());
        assert!(!Session::new_build(2, &Shapes::default()).needs_bake(), "an empty build makes nothing");
    }

    #[test]
    fn a_group_is_picked_whole_until_one_of_its_shapes_is_picked() {
        let mut s = session();
        s.edit(1.0, |shapes, _| {
            shapes.push(Piece::new(Kind::Box), None);
            shapes.push(Piece::new(Kind::Cone), None);
        });
        let id = s.shapes.make_group(&[1, 2], None).unwrap().0;
        s.pick_group(id);
        assert_eq!((s.group(), s.picked_group(), s.selected), (vec![1, 2], Some(id), Some(1)));
        s.pick_one(Some(1));
        assert_eq!((s.group(), s.picked_group()), (vec![1], None), "the same shape, now on its own");
        s.toggle(2);
        assert_eq!((s.group(), s.picked_group()), (vec![1, 2], None), "every shape of it picked one by one is not the group picked whole");
        s.pick_group(id);
        s.selected = Some(0);
        assert_eq!(s.picked_group(), None);
        s.pick_group(99);
        assert_eq!((s.group(), s.picked_group()), (vec![], None), "no such group picks nothing");
    }

    #[test]
    fn undo_gives_back_a_group_that_was_picked_whole() {
        let mut s = session();
        s.edit(1.0, |shapes, _| {
            shapes.push(Piece::new(Kind::Box), None);
        });
        let before = s.snapshot();
        let id = s.shapes.make_group(&[0, 1], None).unwrap().0;
        s.pick_group(id);
        s.changed(before, 2.0, true);
        s.edit(3.0, |shapes, _| shapes.remove_group(id));
        assert!(s.shapes.is_empty() && s.picked_group().is_none());
        assert!(s.step(false, 4.0));
        assert_eq!((s.shapes.len(), s.picked_group()), (2, Some(id)));
        assert!(s.step(false, 5.0));
        assert!(s.shapes.build.groups.is_empty() && s.picked_group().is_none());
        assert!(s.step(true, 6.0));
        assert_eq!(s.shapes.build.groups.len(), 1);
    }
}
