//! Undo for My Lights: every change to the lights the user placed is one
//! step of the app's own undo, in order with the strokes and everything else.
//!
//! The Lighting card, the lights' dots in the view and the bridge's commands
//! all change the lights where they are kept, in the look. Nothing they do
//! is recorded as they do it. A watch here looks at the lights once a frame
//! and makes the step itself: it keeps the lighting as the last step left it
//! (`Watch::base`), and when the lights differ from that and the user has
//! let go, the difference becomes a step that keeps the lighting from before
//! (`History::push_lights`, `look::lights::Lighting`). So whatever changes
//! the lights, now or later, is undone without knowing about undo.
//!
//! One step for one thing done:
//! - **A drag** of a dot or a slider is one step from press to release: no
//!   step is made while a button of the pointer is down. A drag that ends
//!   where it began leaves the lights as they were, and makes none.
//! - **A change of numbers alone** (a slider, a dot, a colour, a shape, a
//!   click that aims a light) waits a moment after it is let go (`SETTLE`).
//!   The first tap of a double tap on a slider moves it, and the second puts
//!   it back and opens the box to type a number in: waiting keeps the tap
//!   from being a step of its own.
//! - **A name** is one step, made when the box is left, not at each letter.
//! - **A button** is a step at once.
//! - **A command of the bridge** is a step before it answers.
//!
//! A change that is waiting becomes its step at once when anything else
//! begins, so that the steps stand in the order things were done: a press
//! of the pointer anywhere else (`lights_before_press`), any command
//! (`lights_before`), a call of the bridge, another scene put in place.
//! While a light is still being dragged a command leaves the drag alone, so
//! that it stays one step; Undo and Redo wait for it, as they do for a stroke.
//!
//! A scene that is opened brings its own lights, and they are where the
//! watch starts from again (`lights_rebase`): opening is no change to them.
//!
//! Nothing here runs while a stroke is drawn: the watch leaves at its first
//! line. Otherwise a frame in which nothing changed costs one comparison of
//! at most eight lights, with nothing copied.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use glam::Vec2;

use crate::app::{Drag, Running};
use crate::doc::Action;
use crate::look::lights::Lighting;

/// How long a change of numbers alone waits, once let go, before it is made
/// a step: a little longer than the two taps of a double tap may be apart.
const SETTLE: Duration = Duration::from_millis(350);

/// How near where a change was let go a press on the interface must be, in
/// points, to be perhaps the second tap of a double tap on the same slider.
const NEAR: f32 = 24.0;

struct Watch {
    /// The lighting as the last step left it, or as the scene brought it:
    /// what the next step keeps. None until the first look.
    base: Option<Lighting>,
    /// A change of numbers alone has been let go and waits to be made a
    /// step: since when, and where the pointer was (window pixels).
    waiting: Option<(Instant, Vec2)>,
}

thread_local! {
    /// Kept here and not in `Running`, like the layers' held slider:
    /// nothing else reads it.
    static WATCH: RefCell<Watch> = const { RefCell::new(Watch { base: None, waiting: None }) };
}

/// What the watch finds there is to do.
enum Due {
    Nothing,
    /// Make the step.
    Now,
    /// Look again then.
    At(Instant),
}

impl Running {
    /// Whether a button of the pointer is down: something may be dragged.
    fn lights_pointer_down(&self) -> bool {
        self.input.button.is_some() || self.input.drag != Drag::None || self.egui_ctx.input(|i| i.pointer.any_down())
    }

    /// Once a frame, after the interface has run and before its commands
    /// are carried out: a change to the lights that has been let go becomes
    /// its undo step.
    pub(in crate::app) fn lights_watch(&mut self) {
        // The lights cannot change under a stroke, and a stroke is not held up to look.
        if self.doc.sculptor.is_active() {
            return;
        }
        let look = &self.doc.opts.look;
        let down = self.lights_pointer_down();
        let due = WATCH.with_borrow_mut(|watch| {
            let Some(base) = &mut watch.base else {
                watch.base = Some(Lighting::of(look));
                return Due::Nothing;
            };
            base.keep_up(look);
            if !down {
                // Let go: a dot that was only held has not moved its light.
                base.settle(look);
            }
            if base.is(look) {
                watch.waiting = None;
                return Due::Nothing;
            }
            if down {
                // Still held: the drag is not over.
                watch.waiting = None;
                return Due::Nothing;
            }
            let now = Lighting::of(look);
            // A name being typed is one step when the box is left.
            if base.names_differ(&now) && self.egui_ctx.text_edit_focused() {
                return Due::Nothing;
            }
            if !base.only_numbers_differ(&now) {
                return Due::Now;
            }
            let (since, _) = *watch.waiting.get_or_insert((Instant::now(), self.input.pointer));
            if since.elapsed() >= SETTLE { Due::Now } else { Due::At(since + SETTLE) }
        });
        match due {
            Due::Nothing => {}
            Due::Now => {
                self.lights_step_now();
            }
            // A frame is wanted then, whatever else happens.
            Due::At(when) => self.repaint_at = Some(self.repaint_at.map_or(when, |at| at.min(when))),
        }
    }

    /// Makes the undo step of whatever has changed of the lights since the
    /// last one, if anything has, without waiting for it to be let go. What
    /// the step is called.
    pub(in crate::app) fn lights_step_now(&mut self) -> Option<String> {
        let look = &self.doc.opts.look;
        let (kept, name) = WATCH.with_borrow_mut(|watch| {
            watch.waiting = None;
            let Some(base) = &mut watch.base else {
                watch.base = Some(Lighting::of(look));
                return None;
            };
            base.keep_up(look);
            if base.is(look) {
                return None;
            }
            let now = Lighting::of(look);
            let step = base.step_to(&now).map(|kept| {
                let name = kept.change(&now, look);
                (kept, name)
            });
            *base = now;
            step
        })?;
        self.doc.history.push_lights(kept, name.clone());
        // The Undo button and the History list have one more step to show.
        self.redraw = true;
        Some(name)
    }

    /// The lights as they are now are where the next step starts from, and
    /// no step is made of how they came to be so: a scene was put in place,
    /// with its own lights, or Undo has just put them back.
    pub(in crate::app) fn lights_rebase(&mut self) {
        let base = Lighting::of(&self.doc.opts.look);
        WATCH.with_borrow_mut(|watch| *watch = Watch { base: Some(base), waiting: None });
    }

    /// Whether a change to the lights has been let go and waits to be made
    /// its step. (For the interface's self-check, app/ui_demo/lights.rs.)
    pub(in crate::app) fn lights_waiting(&self) -> bool {
        WATCH.with_borrow(|watch| watch.waiting.is_some())
    }

    /// Makes a change that is waiting one that was let go `ago` ago: the
    /// interface's self-check cannot count on how long its frames take.
    pub(in crate::app) fn lights_let_go_was(&mut self, ago: Duration) {
        WATCH.with_borrow_mut(|watch| {
            if let Some((since, _)) = &mut watch.waiting {
                *since = Instant::now().checked_sub(ago).unwrap_or(*since);
            }
        });
    }

    /// Whether the lights are being changed this moment by something the
    /// pointer still holds: a dot or a slider in the middle of its drag.
    fn lights_held(&self) -> bool {
        let look = &self.doc.opts.look;
        let changed = WATCH.with_borrow_mut(|watch| {
            watch.base.as_mut().is_some_and(|base| {
                base.keep_up(look);
                !base.is(look)
            })
        });
        changed && self.lights_pointer_down()
    }

    /// Before any command (`act_now`). A change to the lights that has no
    /// step yet gets it first, so the command's own steps come after it.
    /// While a light is still being dragged nothing is made of the drag so
    /// far: it is one step, made when it is let go, whatever key is pressed
    /// meanwhile. True when the command is not to be carried out: Undo and
    /// Redo during such a drag, which wait for it as they wait for a stroke.
    /// Let go, the drag is a step, and Undo takes it back.
    pub(in crate::app) fn lights_before(&mut self, action: &Action) -> bool {
        if self.lights_held() {
            return matches!(action, Action::Undo | Action::Redo | Action::UndoSteps(_) | Action::RedoSteps(_));
        }
        self.lights_step_now();
        false
    }

    /// A button of the pointer has come down (`pointer_pressed`, before
    /// anything is made of the press): whatever it begins comes after a
    /// change to the lights that was waiting, so that change is made a step
    /// now. Two presses leave it waiting, because they may be part of it: one
    /// on the interface right where a slider was let go a moment ago (the
    /// second tap of a double tap), and one in the box a name is being typed in.
    pub(in crate::app) fn lights_before_press(&mut self, on_interface: bool) {
        if on_interface && (self.lights_second_tap() || self.lights_press_in_name_box()) {
            return;
        }
        self.lights_step_now();
    }

    /// Whether a press now is near where a change of numbers was let go and
    /// is still waiting.
    fn lights_second_tap(&self) -> bool {
        let near = NEAR * self.egui_ctx.pixels_per_point();
        let waiting = WATCH.with_borrow(|watch| watch.waiting);
        waiting.is_some_and(|(since, at)| since.elapsed() < SETTLE && at.distance(self.input.pointer) <= near)
    }

    /// Whether a press now is inside the box that has the keyboard.
    fn lights_press_in_name_box(&self) -> bool {
        let ctx = &self.egui_ctx;
        if !ctx.text_edit_focused() {
            return false;
        }
        let pointer = self.input.pointer / ctx.pixels_per_point();
        let focused = ctx.memory(|memory| memory.focused()).and_then(|id| ctx.read_response(id));
        focused.is_some_and(|field| field.rect.contains(egui::pos2(pointer.x, pointer.y)))
    }

    /// Undo (`undo`) or Redo, when the next step is one of the lights: the
    /// step is taken here, by its own routine, and the lights are as they
    /// were on its other side. False when the next step is of another kind.
    /// No object is touched, so none is flashed; the toast says what came
    /// back, and the view is drawn again with the lights as they now are.
    pub(in crate::app) fn lights_stepped(&mut self, undo: bool) -> bool {
        let doc = &mut self.doc;
        let name = doc.history.next_name(undo).map(str::to_owned);
        if !doc.history.step_lights(undo, &mut doc.opts.look) {
            return false;
        }
        self.lights_rebase();
        self.redraw = true;
        let verb = if undo { "Undo" } else { "Redo" };
        self.toast(name.map_or(verb.to_owned(), |name| format!("{verb} {name}")));
        true
    }
}
