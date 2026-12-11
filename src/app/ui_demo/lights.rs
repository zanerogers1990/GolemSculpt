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

use egui::{Order, Pos2, pos2, vec2};
use glam::{Vec2, Vec3};
use sculpt_toolkit::floating;

use crate::app::{Drag, Running};
use crate::look::lights::Aim;
use crate::ui::tabs;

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

    /// One step of the `lights` play. True once there are no more.
    pub(super) fn ui_demo_lights_step(&mut self, step: u32, expect: &mut dyn FnMut(&str, bool)) -> bool {
        let ctx = self.egui_ctx.clone();
        let (middle, radius) = crate::ui::lights_ring(ctx.content_rect(), self.doc.opts.folded);
        let (right, up, forward) = self.doc.opts.look.camera_seen();
        let count = self.doc.opts.look.own.lights.len();
        let toward = |running: &Running, i: usize| running.doc.opts.look.own_direction(i).unwrap_or(Vec3::ZERO);
        let dots = (0..count).filter(|&i| self.ui_demo_dot(i).is_some()).count();
        // A place on the ring's disc, by how far across and down it from the middle.
        let on_ring = |x: f32, y: f32| middle + vec2(x, y) * radius;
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
                if let Some(at) = self.ui_demo.at {
                    self.ui_demo_button(at, false);
                }
            }
            7 => {
                expect("a tap on another dot picks that light", self.doc.opts.look.own.picked == 1);
                let still = (toward(self, 1).x, toward(self, 1).y) == self.ui_demo.kept;
                expect("and does not move it", still);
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
            _ => {
                expect("and back on My Lights they are there again, the lights as they were left", dots == count);
                return true;
            }
        }
        false
    }
}
