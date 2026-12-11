//! `--demo-ui lights`: the dots of My Lights worked the way a pen works
//! them, through the routines the window's own pointer events go to, a line
//! printed per check, and the app closed. Run it on a scene with a model in
//! the middle of the view, the real pointer off the window.
//!
//! It floats the Lighting card (a floating card is always open), switches to
//! My Lights, then: drags a dot and checks its light followed, on over the
//! ring's edge to the back of the model; taps another dot; arms Light This
//! Spot and clicks the model; draws a stroke, which puts the dots away, and
//! comes back to the card, which brings them back; and looks that the dots
//! go when the card is closed, with a matcap, and with the presets.
//!
//! Then undo (app/lights/undo.rs), with the keys the way the window's key
//! events go: a dot dragged and Ctrl+Z, which puts its light back to the last
//! bit, and Redo; Ctrl+Z while a dot is still held, which waits; a dot
//! dragged away and back, which is no step; the Brightness slider dragged,
//! which is one step, a moment after it is let go; a double tap on it, which
//! is none; Add Light; a name typed; and undo with the card closed and with
//! the presets lighting the model.

use std::cell::RefCell;
use std::time::Duration;

use egui::{Order, Pos2, pos2, vec2};
use glam::{Vec2, Vec3};
use sculpt_toolkit::floating;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, ModifiersState};

use crate::app::{Drag, Running};
use crate::look::lights::{self, Aim, Lighting};
use crate::ui::tabs;

/// What the play notes in one step to compare with in a later one.
#[derive(Default)]
struct Kept {
    /// The steps there were to undo and to redo.
    steps: (usize, usize),
    /// How many of the steps to undo were of the lights.
    of_lights: usize,
    /// The lights before a change, after it, and while a dot was held.
    before: Option<Lighting>,
    after: Option<Lighting>,
    held: Option<Lighting>,
    /// Where a dot was, and how many lights there were.
    dot: Option<Pos2>,
    count: usize,
    /// Whether the scene had unsaved work.
    unsaved: bool,
    /// Whether the two taps on the slider were a double tap.
    double_tap: bool,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
}

impl Running {
    /// Where the dot of the user's light `i` is showing, if it is.
    fn ui_demo_dot(&self, i: usize) -> Option<Pos2> {
        self.ui_demo_area(("my_light_dot", i), Order::Middle).map(|rect| rect.center())
    }

    /// A place in the view with the model under it and no interface over it:
    /// the first of a few tried round the middle.
    fn ui_demo_on_model(&self) -> Option<Pos2> {
        let ppp = self.egui_ctx.pixels_per_point();
        let middle = self.egui_ctx.content_rect().center();
        let offsets = [(0.0, 0.0), (0.0, 40.0), (0.0, -40.0), (50.0, 20.0), (-50.0, 20.0), (30.0, 70.0), (-30.0, 70.0), (0.0, 100.0)];
        offsets.into_iter().map(|(x, y)| middle + vec2(x, y)).find(|at| {
            let clear = self.egui_ctx.layer_id_at(*at).is_none_or(|layer| layer.order == Order::Background);
            clear && self.pick(Vec2::new(at.x, at.y) * ppp).is_some()
        })
    }

    /// Ctrl and `code` pressed and let go, with Shift too if `shift`, the way
    /// the window's key events go (app.rs, `KeyboardInput`): to the app,
    /// unless a box is being typed in.
    fn ui_demo_ctrl(&mut self, event_loop: &ActiveEventLoop, code: KeyCode, shift: bool) {
        if self.egui_ctx.egui_wants_keyboard_input() {
            return println!("     (a box has the keyboard: the key was not sent to the app)");
        }
        self.input.mods = if shift { ModifiersState::CONTROL | ModifiersState::SHIFT } else { ModifiersState::CONTROL };
        self.key_pressed(event_loop, code);
        self.key_released(code);
        self.input.mods = ModifiersState::empty();
    }

    /// A key pressed and let go for the interface: a box being typed in.
    fn ui_demo_typed_key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            let event = egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            self.egui_state.egui_input_mut().events.push(event);
        }
    }

    /// One step of the `lights` play. True once there are no more.
    pub(super) fn ui_demo_lights_step(&mut self, step: u32, event_loop: &ActiveEventLoop, expect: &mut dyn FnMut(&str, bool)) -> bool {
        let mut k = KEPT.take();
        let done = self.ui_demo_lights_step_with(step, event_loop, expect, &mut k);
        KEPT.set(k);
        done
    }

    fn ui_demo_lights_step_with(
        &mut self,
        step: u32,
        event_loop: &ActiveEventLoop,
        expect: &mut dyn FnMut(&str, bool),
        k: &mut Kept,
    ) -> bool {
        let ctx = self.egui_ctx.clone();
        let (middle, radius) = crate::ui::lights_ring(ctx.content_rect(), self.doc.opts.folded);
        let (right, up, forward) = self.doc.opts.look.camera_seen();
        let count = self.doc.opts.look.own.lights.len();
        let toward = |running: &Running, i: usize| running.doc.opts.look.own_direction(i).unwrap_or(Vec3::ZERO);
        let dots = (0..count).filter(|&i| self.ui_demo_dot(i).is_some()).count();
        // A place on the ring's disc, by how far across and down it from the middle.
        let on_ring = |x: f32, y: f32| middle + vec2(x, y) * radius;
        // Undo: the steps there are, how many of those to undo are of the lights, what Undo would take
        // back, and the lights as they are.
        let steps = self.doc.history.steps();
        let of_lights = self.doc.history.lights_steps().0;
        let newest = self.doc.history.next_name(true).map(str::to_owned);
        let lit = Lighting::of(&self.doc.opts.look);
        let picked = self.doc.opts.look.own.picked;
        // A control of the card, where the pen can get at it, and a place `t` of the way along a slider.
        let screen = ctx.content_rect();
        let control = |name: &'static str| crate::ui::lights_place(&ctx, name).filter(|rect| screen.contains(rect.center()));
        let along = |rect: egui::Rect, t: f32| pos2(rect.left() + rect.width() * t, rect.bottom() - 10.0);
        let brightness = control("Brightness");
        match step {
            0 => {
                self.doc.opts.matcap_on = false;
                self.doc.opts.folded = [false; 2];
                self.doc.opts.tabs.scene = tabs::Scene::Look;
                floating::float(&ctx, "Lighting", pos2(middle.x + radius + 24.0, 70.0));
                let look = &mut self.doc.opts.look;
                look.copy_preset_lights();
                look.use_own_lights(true);
                look.set_own_follow(false);
            }
            1 => {
                expect("with My Lights on and the Lighting card showing, every light has a dot in the view", count > 0 && dots == count);
                (k.steps, k.unsaved) = (steps, self.unsaved());
                self.ui_demo.at = self.ui_demo_dot(0);
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, true);
                }
            }
            2 => {
                expect("a press on a dot is not a stroke on the model behind it", self.input.drag == Drag::Ui && !self.doc.sculptor.is_active());
                self.ui_demo_move(on_ring(-0.3, -0.5));
            }
            3 => {
                // Up and to the left of the middle, on the near half of the ball.
                let wanted = right * -0.3 + up * 0.5 - forward * (1.0f32 - 0.34).sqrt();
                expect("a dot dragged over the ring takes its light to that place on the ball", toward(self, 0).dot(wanted) > 0.999);
                let dot = self.ui_demo_dot(0).is_some_and(|at| at.distance(on_ring(-0.3, -0.5)) < 2.0);
                expect("and stays under the pen", dot);
                expect("the dragged light is the picked one", self.doc.opts.look.own.picked == 0);
                self.ui_demo_move(on_ring(1.3, 0.0));
            }
            4 => {
                // Past the edge by 0.3: as far inside it, round the back.
                let wanted = right * 0.7 + forward * (1.0f32 - 0.49).sqrt();
                expect("dragged out past the ring's edge, the light goes round behind the model", toward(self, 0).dot(wanted) > 0.999);
                let dot = self.ui_demo_dot(0).is_some_and(|at| at.distance(on_ring(0.7, 0.0)) < 2.0);
                expect("and its dot shows inside the ring, where the light is", dot);
                self.ui_demo_button(on_ring(1.3, 0.0), false);
            }
            5 => {
                let wanted = right * 0.7 + forward * (1.0f32 - 0.49).sqrt();
                expect("letting go leaves the light where it was dragged", self.input.drag == Drag::None && toward(self, 0).dot(wanted) > 0.999);
                self.ui_demo.at = self.ui_demo_dot(1);
                self.ui_demo.kept = (toward(self, 1).x, toward(self, 1).y);
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, true);
                }
            }
            6 => {
                let one = steps == (k.steps.0 + 1, 0) && newest.as_deref() == Some("Move Light");
                expect("the drag of the dot, from press to release, is one undo step, called Move Light", one);
                expect("and no unsaved work: the scene is as saved as it was", self.unsaved() == k.unsaved);
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, false);
                }
            }
            7 => {
                expect("a tap on another dot picks that light", self.doc.opts.look.own.picked == 1);
                let still = (toward(self, 1).x, toward(self, 1).y) == self.ui_demo.kept;
                expect("and does not move it", still);
                expect("nor add an undo step", steps == (k.steps.0 + 1, 0));
                k.of_lights = of_lights;
                self.doc.opts.look.own.aiming = Some(Aim::Spot);
                self.ui_demo.at = self.ui_demo_on_model();
                expect("there is a place on the model to click", self.ui_demo.at.is_some());
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, true);
                }
            }
            8 => {
                let own = &self.doc.opts.look.own;
                expect("the click Light This Spot was waiting for is used up", own.aiming.is_none());
                let moved = (toward(self, 1).x, toward(self, 1).y) != self.ui_demo.kept;
                expect("and moved the picked light", moved);
                // Onto the spot: the light is on the viewer's side of it.
                expect("to the side of the model the click was on", toward(self, 1).dot(forward) < 0.0);
                expect("without a stroke on the model", self.input.drag == Drag::Ui && !self.doc.sculptor.is_active());
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, false);
                }
            }
            9 => {
                expect("the dots are still there after the click", dots == count);
                // The model again, with nothing armed: a stroke of the brush.
                self.ui_demo.at = self.ui_demo_on_model();
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, true);
                }
            }
            10 => {
                expect("a press on the model with nothing armed is a stroke", self.input.drag == Drag::Sculpt);
                expect("and a stroke puts the dots out of the brush's way", dots == 0);
                expect("the click that lit the spot is one undo step, made before the stroke begins", of_lights == k.of_lights + 1);
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, false);
                }
            }
            11 => {
                expect("they stay away once the pen is up", dots == 0);
                let card = floating::window(&ctx, "Lighting");
                expect("the Lighting card is floating", card.is_some());
                if let Some(card) = card {
                    self.ui_demo_move(pos2(card.center().x, card.top() + 140.0));
                }
            }
            12 => {
                expect("the pointer back over the card's rows brings the dots back", dots == count);
                self.doc.opts.look.own.aiming = Some(Aim::Highlight);
                // Back in its panel, where it starts closed.
                floating::dock(&ctx, "Lighting");
            }
            13 => {
                let closed = crate::ui::theme::category_is_open(&ctx, "Lighting") == Some(false);
                expect("put back in its panel, the Lighting card is closed", closed);
                expect("and with the card closed there are no dots", dots == 0);
                expect("and no click is waited for", self.doc.opts.look.own.aiming.is_none());
                floating::float(&ctx, "Lighting", pos2(middle.x + radius + 24.0, 70.0));
                self.doc.opts.matcap_on = true;
            }
            14 => {
                expect("with a matcap on, which carries its own lighting, there are no dots", dots == 0);
                self.doc.opts.matcap_on = false;
                self.doc.opts.look.use_own_lights(false);
            }
            15 => {
                expect("with the presets lighting the model there are no dots", dots == 0);
                self.doc.opts.look.use_own_lights(true);
            }
            16 => {
                expect("and back on My Lights they are there again, the lights as they were left", dots == count);
                // Undo. A dot is dragged, and then Ctrl+Z.
                (k.steps, k.before, k.dot) = (steps, Some(lit), self.ui_demo_dot(0));
                if let Some(at) = k.dot {
                    self.ui_demo_button(at, true);
                }
            }
            17 => self.ui_demo_move(on_ring(0.2, 0.4)),
            18 => self.ui_demo_button(on_ring(0.2, 0.4), false),
            19 => {
                expect("a dot is dragged once more", Some(&lit) != k.before.as_ref());
                k.after = Some(lit);
                self.ui_demo_ctrl(event_loop, KeyCode::KeyZ, false);
            }
            20 => {
                expect("Ctrl+Z puts its light back where it was, to the last bit", Some(&lit) == k.before.as_ref());
                expect("the whole drag was one step: as many to undo as before it, and one to redo", steps == (k.steps.0, 1));
                expect("called Move Light", self.doc.history.next_name(false) == Some("Move Light"));
                let back = self.ui_demo_dot(0).zip(k.dot).is_some_and(|(now, was)| now.distance(was) < 1.0);
                expect("and its dot is back where it was in the view", back);
                self.ui_demo_ctrl(event_loop, KeyCode::KeyZ, true);
            }
            21 => {
                let again = Some(&lit) == k.after.as_ref() && steps == (k.steps.0 + 1, 0);
                expect("Redo (Ctrl+Shift+Z) moves it again, to the last bit", again);
                // Ctrl+Z in the middle of a drag.
                self.ui_demo.at = self.ui_demo_dot(0);
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, true);
                }
            }
            22 => self.ui_demo_move(on_ring(-0.5, 0.2)),
            23 => {
                k.held = Some(lit);
                self.ui_demo_ctrl(event_loop, KeyCode::KeyZ, false);
            }
            24 => {
                let waited = k.held != k.after && Some(&lit) == k.held.as_ref() && steps == (k.steps.0 + 1, 0);
                expect("Ctrl+Z while a dot is still held waits, as it does during a stroke: nothing is undone", waited);
                self.ui_demo_button(on_ring(-0.5, 0.2), false);
            }
            25 => self.ui_demo_ctrl(event_loop, KeyCode::KeyZ, false),
            26 => {
                let back = Some(&lit) == k.after.as_ref() && steps == (k.steps.0 + 1, 1);
                expect("let go, that drag is a step too, and Ctrl+Z takes it back to where the drag before it left the light", back);
                // A dot dragged away and back to where the pen took hold of it.
                (k.steps, k.dot) = (steps, self.ui_demo_dot(0));
                if let Some(at) = k.dot {
                    self.ui_demo_button(at, true);
                }
            }
            27 => {
                if let Some(at) = k.dot {
                    self.ui_demo_move(at + vec2(34.0, 12.0));
                }
            }
            28 => {
                expect("a dot is dragged a little way", Some(&lit) != k.after.as_ref());
                if let Some(at) = k.dot {
                    self.ui_demo_move(at);
                }
            }
            29 => {
                if let Some(at) = k.dot {
                    self.ui_demo_button(at, false);
                }
            }
            30 => self.lights_let_go_was(Duration::from_secs(1)),
            31 => {
                // The same place to the eye: within a hundredth of a degree.
                let near = |a: f32, b: f32| (a - b).abs() < 0.01;
                let there = k.after.as_ref().is_some_and(|was| {
                    near(was.lights[0].around, lit.lights[0].around) && near(was.lights[0].height, lit.lights[0].height)
                });
                expect("a dot dragged away and back to where it was, then let go, leaves its light where it was", there);
                expect("and adds no step, and Redo is still there", steps == k.steps);
                // A slider: Brightness, of the light whose dot was dragged.
                expect("the Brightness slider of the picked light is on the card", brightness.is_some() && picked == 0);
                (k.steps, k.before) = (steps, Some(lit));
                if let Some(slider) = brightness {
                    self.ui_demo_button(along(slider, 0.2), true);
                }
            }
            32 => {
                if let Some(slider) = brightness {
                    self.ui_demo_move(along(slider, 0.6));
                }
            }
            33 => {
                if let Some(slider) = brightness {
                    self.ui_demo_move(along(slider, 0.8));
                }
            }
            34 => {
                let set = (lit.lights[0].brightness - 0.8 * lights::BRIGHTEST).abs() < 0.4;
                expect("the slider dragged sets the light's brightness", set && Some(&lit) != k.before.as_ref());
                expect("and makes no step while it is held", steps == k.steps);
                if let Some(slider) = brightness {
                    self.ui_demo_button(along(slider, 0.8), false);
                }
            }
            35 => {
                // Let go: it waits a moment, in case the tap was the first of two. (Or the moment has passed.)
                expect("let go, the change waits a moment to be its step", self.lights_waiting() || steps.0 == k.steps.0 + 1);
                k.after = Some(lit);
                self.lights_let_go_was(Duration::from_secs(1));
            }
            36 => {
                let one = steps == (k.steps.0 + 1, 0) && newest.as_deref() == Some("Light Brightness");
                expect("and then the whole drag of the slider is one step, called Light Brightness", one);
                self.ui_demo_ctrl(event_loop, KeyCode::KeyZ, false);
            }
            37 => {
                expect("Ctrl+Z puts the brightness back, to the last bit", Some(&lit) == k.before.as_ref() && steps == (k.steps.0, 1));
                self.ui_demo_ctrl(event_loop, KeyCode::KeyZ, true);
            }
            38 => {
                expect("and Redo sets it again", Some(&lit) == k.after.as_ref() && steps == (k.steps.0 + 1, 0));
                // Two taps on the slider: the first moves it, the second puts it back and opens the box to type in.
                (k.steps, k.before) = (steps, Some(lit));
                if let Some(slider) = brightness {
                    self.ui_demo_button(along(slider, 0.3), true);
                }
            }
            39 | 41 => {
                if let Some(slider) = brightness {
                    self.ui_demo_button(along(slider, 0.3), false);
                }
            }
            40 => {
                expect("the first tap moves the slider", Some(&lit) != k.before.as_ref());
                if let Some(slider) = brightness {
                    self.ui_demo_button(along(slider, 0.3), true);
                }
            }
            42 => {
                // The box is open if the two taps were near enough in time, which a busy machine may not manage.
                k.double_tap = ctx.text_edit_focused();
                if k.double_tap {
                    let none = Some(&lit) == k.before.as_ref() && steps == k.steps;
                    expect("a double tap on a slider opens its box, leaves the lights as they were and adds no step", none);
                } else {
                    println!("     (the two taps were too far apart in time to be a double tap: not checked)");
                }
                self.ui_demo_typed_key(egui::Key::Escape, egui::Modifiers::default());
            }
            43 => {
                // Whatever the taps left is a step by now, or none.
                self.lights_step_now();
                let steps = self.doc.history.steps();
                if k.double_tap {
                    expect("nor once the box is closed", steps == k.steps && !ctx.text_edit_focused());
                }
                // A button: Add Light.
                let add = control("Add Light");
                expect("the Add Light button is on the card", add.is_some());
                (k.steps, k.before, k.count, self.ui_demo.at) = (steps, Some(Lighting::of(&self.doc.opts.look)), count, add.map(|at| at.center()));
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, true);
                }
            }
            44 | 47 => {
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, false);
                }
            }
            45 => {
                let one = count == k.count + 1 && steps == (k.steps.0 + 1, 0) && newest.as_deref() == Some("Add Light");
                expect("Add Light is one step at once, called Add Light", one);
                self.ui_demo_ctrl(event_loop, KeyCode::KeyZ, false);
            }
            46 => {
                expect("Ctrl+Z takes the light away again and leaves the others as they were", Some(&lit) == k.before.as_ref());
                expect("and the card is not left showing a light that is gone", picked < count && count == k.count);
                // A name typed.
                let name = control("Name");
                expect("the Name box of the picked light is on the card", name.is_some());
                (k.steps, self.ui_demo.at) = (steps, name.map(|at| at.center()));
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, true);
                }
            }
            48 => {
                // Select what is there and type over it.
                self.ui_demo_typed_key(egui::Key::A, egui::Modifiers::COMMAND);
                self.egui_state.egui_input_mut().events.push(egui::Event::Text("Rim".to_owned()));
            }
            49 => {
                let typing = ctx.text_edit_focused() && lit.lights[picked].name == "Rim";
                expect("a name is typed in the box", typing);
                expect("and is no step while the box is still being typed in", steps == k.steps);
                self.egui_state.egui_input_mut().events.push(egui::Event::Text(" Two".to_owned()));
            }
            50 => {
                expect("nor at the next letters", steps == k.steps && lit.lights[picked].name == "Rim Two");
                self.ui_demo_typed_key(egui::Key::Enter, egui::Modifiers::default());
            }
            51 => {
                let one = steps == (k.steps.0 + 1, 0) && newest.as_deref() == Some("Rename Light");
                expect("the box left with Enter, the name is one step, called Rename Light", one && !ctx.text_edit_focused());
                self.ui_demo_ctrl(event_loop, KeyCode::KeyZ, false);
            }
            52 => {
                expect("Ctrl+Z gives the light its old name back", Some(&lit) == k.before.as_ref() && steps == (k.steps.0, 1));
                // Back in its panel, where it is closed: undo and redo do not need the card.
                floating::dock(&ctx, "Lighting");
            }
            53 => self.ui_demo_ctrl(event_loop, KeyCode::KeyZ, true),
            54 => {
                let closed = crate::ui::theme::category_is_open(&ctx, "Lighting") == Some(false);
                let again = lit.lights[picked].name == "Rim Two" && steps == (k.steps.0 + 1, 0);
                expect("with the Lighting card closed, Redo brings the name back all the same", closed && again);
                self.ui_demo_ctrl(event_loop, KeyCode::KeyZ, false);
            }
            55 => {
                expect("and Ctrl+Z takes it away again", Some(&lit) == k.before.as_ref());
                // The presets: what the Presets button does.
                k.steps = steps;
                self.doc.opts.look.use_own_lights(false);
            }
            56 => {
                let one = steps == (k.steps.0 + 1, 0) && newest.as_deref() == Some("Use Preset Lights");
                expect("going over to the presets is one step, called Use Preset Lights", one && !lit.mine);
                self.ui_demo_ctrl(event_loop, KeyCode::KeyZ, false);
            }
            _ => {
                expect("and Ctrl+Z with the presets lighting the model brings My Lights back, as they were", Some(&lit) == k.before.as_ref());
                expect("with no click on the model left waited for", self.doc.opts.look.own.aiming.is_none());
                return true;
            }
        }
        false
    }
}
