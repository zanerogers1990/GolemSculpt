//! Steps of the lights: a change to the lights the user placed (My Lights
//! on the Lighting card) is a step of the same history as a stroke, so that
//! Undo and Redo take the two in the order they were made.
//!
//! Such a step keeps the lighting as it was on its other side
//! (`look::lights::Lighting`) and nothing of the model: no mesh, no object
//! list, no file. It is recorded by [`History::push_lights`] and stepped by
//! [`History::step_lights`], which change the step's lighting and the look's
//! for each other. The routines of the model's steps (`push`, `undo`, `redo`,
//! `step_scene`) never see one.
//!
//! What it shares with the other steps is its place in the order: it ends
//! Redo like any new step, it has a name, it is one of the steps the caps
//! count (a few hundred bytes, so it is let go exactly as a small stroke in
//! its place would be, and the user is told of steps let go exactly as
//! then), and it is listed.
//!
//! What it leaves alone, because it is not the model changing:
//! - `edits`, which the app reads as "the model has been edited since": a
//!   rebuild at work in the background is thrown away when it moves, and the
//!   question about unsaved work goes by it.
//! - The model's steps as the app counts them to tell whether the scene is
//!   what its file holds ([`History::model_steps`]). The look is not unsaved
//!   work (README, "Changing only the look... does not count"), so those are
//!   counted without the lights' steps, and a step of the model that leaves
//!   because a step of the lights was recorded (the end of Redo, the caps)
//!   stays in the count: the model is the same as before it.
//! - The timelapse's cue (`push` gives it: the model changed).
//! - The count of strokes a mesh has had.

use super::{Edit, History, Next, Step};
use crate::look::lights::Lighting;
use crate::look::Look;

/// What the history keeps count of for the lights' steps.
#[derive(Default)]
pub(super) struct Count {
    /// How many of the steps to undo, and of those to redo, are steps of
    /// the lights.
    steps: (usize, usize),
    /// How many steps of the lights have been recorded. With `edits` it is
    /// how many steps of any kind have been: what `trim` goes by to tell the
    /// user once, not at every step, that old steps were let go.
    pub(super) recorded: u64,
    /// Steps of the model, to undo and to redo, that left when a step of
    /// the lights was recorded and are still counted in `model_steps`, and
    /// what `edits` was then: they are counted until the model is next
    /// edited, after which nothing is compared with what was before.
    let_go: (u64, usize, usize),
}

fn of_lights(step: &Step) -> bool {
    matches!(step.edit, Edit::Lights(_))
}

impl History {
    /// Records a change to the lights. `previous` is the lighting before
    /// it, as a step keeps it (`Lighting::step_to`), and `name` what the
    /// change is called ("Move Light"): it is the change's own, whatever
    /// command the app is in the middle of naming steps for.
    pub fn push_lights(&mut self, previous: Lighting, name: String) {
        let model = self.model_steps();
        let ended = std::mem::take(&mut self.redo);
        let edit = Edit::Lights(Box::new(previous));
        self.undo.push_back(Step { edit, mesh: self.target, file: None, seen: None, joined: false, name });
        self.lights.steps = (self.lights.steps.0 + 1, 0);
        self.lights.recorded += 1;
        self.gone(&ended);
        self.trim();
        // The model is as it was: so is the count of its steps, whichever of them have just left.
        let (back, forward) = self.model_in_history();
        self.lights.let_go = (self.edits, model.0.saturating_sub(back), model.1.saturating_sub(forward));
    }

    /// Steps a change to the lights back (`undo`) or forward: the step's
    /// lighting and `look`'s change places. Does nothing unless that is the
    /// next step.
    pub fn step_lights(&mut self, undo: bool, look: &mut Look) -> bool {
        let next = if undo { self.next_undo() } else { self.next_redo() };
        if next != Some(Next::Lights) {
            return false;
        }
        let Some(mut step) = (if undo { self.undo.pop_back() } else { self.redo.pop() }) else { return false };
        if let Edit::Lights(kept) = &mut step.edit {
            kept.swap(look);
        }
        let (back, forward) = self.lights.steps;
        if undo {
            self.redo.push(step);
            self.lights.steps = (back - 1, forward + 1);
        } else {
            self.undo.push_back(step);
            self.lights.steps = (back + 1, forward - 1);
        }
        true
    }

    /// How many of the steps to undo, and of those to redo, are steps of
    /// the lights.
    pub fn lights_steps(&self) -> (usize, usize) {
        self.lights.steps
    }

    /// The steps of the model that undo and redo hold: every step but those
    /// of the lights.
    fn model_in_history(&self) -> (usize, usize) {
        let (back, forward) = self.lights.steps;
        (self.undo.len().saturating_sub(back), self.redo.len().saturating_sub(forward))
    }

    /// The steps of the model to undo and to redo, as the app counts them
    /// to tell one state of the model from another: with `edits` it is what
    /// tells whether the scene is what its file holds (`Mark`,
    /// app/unsaved.rs), and whether the model is still the one a job was
    /// started on. It is `steps` without the steps of the lights, and
    /// nothing done to the lights moves it: a step of the model that left
    /// because a step of the lights was recorded is still counted. Only for
    /// comparing: it is not how many presses of Undo there are.
    pub fn model_steps(&self) -> (usize, usize) {
        let (back, forward) = self.model_in_history();
        match self.lights.let_go {
            (at, more_back, more_forward) if at == self.edits => (back + more_back, forward + more_forward),
            _ => (back, forward),
        }
    }

    /// Call with steps that have just left the history (from `gone`): the
    /// steps of the lights are counted again if one of them went.
    pub(super) fn lights_gone(&mut self, steps: &[Step]) {
        if steps.iter().any(of_lights) {
            let count = |steps: &mut dyn Iterator<Item = &Step>| steps.filter(|step| of_lights(step)).count();
            self.lights.steps = (count(&mut self.undo.iter()), count(&mut self.redo.iter()));
        }
    }
}
