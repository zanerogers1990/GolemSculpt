//! My Lights (look/lights.rs) where they need the model: a light aimed by a
//! click on it. The Lighting card arms the click (Light This Spot, Put the
//! Shine Here) and the next press on the view is taken here, before any
//! brush or tool sees it; the commands do the same from a position on
//! screen or a point of the model (app/bridge/lights.rs).

use glam::{Vec2, Vec3};

use super::{Drag, Running};
use crate::look::lights::{self, Aim};

// Undo for the lights: each change to them is one undo step.
mod undo;

impl Running {
    /// Start of a frame, before the interface is built: whether the dots of
    /// My Lights show in it (ui/lights.rs).
    pub(super) fn lights_frame(&mut self) {
        let asked = self.capture.as_ref().map(|shot| shot.light_dots);
        let own = &mut self.doc.opts.look.own;
        own.hide_markers = asked == Some(false);
        if asked == Some(true) {
            own.dots_away = false;
        } else if self.doc.sculptor.is_active() {
            own.dots_away = true;
        }
    }

    /// Whether a left press on the view is the click the Lighting card is
    /// waiting for, and not for the brush or tool.
    pub(super) fn light_aim_takes_press(&self) -> bool {
        let own = &self.doc.opts.look.own;
        own.on && own.aiming.is_some() && own.picked < own.lights.len()
    }

    /// The press [`Self::light_aim_takes_press`] claimed. Nothing follows the
    /// pointer afterwards: the click is the whole of it. A click that misses
    /// the model leaves the card waiting.
    pub(super) fn light_aim_pressed(&mut self) -> Drag {
        let own = &mut self.doc.opts.look.own;
        let at = own.picked;
        if let Some(aim) = own.aiming.take() {
            match self.aim_light_on_screen(at, aim, self.input.pointer) {
                Ok(said) => self.status(said, true),
                Err(why) => {
                    self.doc.opts.look.own.aiming = Some(aim);
                    self.status(why, false);
                }
            }
        }
        self.redraw = true;
        Drag::Ui
    }

    /// Aims the user's light `at` by the point of the model under `px`
    /// (window pixels). What was done, in words, or why nothing was.
    pub(super) fn aim_light_on_screen(&mut self, at: usize, aim: Aim, px: Vec2) -> Result<String, String> {
        self.sync_view();
        let (origin, dir) = self.view.ray(px);
        let Some(hit) = self.doc.scene.pick(origin, dir, &self.doc.mesh) else {
            return Err("That is not on the model: click the model where the light should fall.".into());
        };
        // The surface as seen: its normal toward the eye.
        let normal = if hit.normal.dot(dir) > 0.0 { -hit.normal } else { hit.normal };
        let toward = match aim {
            Aim::Spot => normal,
            // Where a mirror there would show the light: the view turned about the normal.
            Aim::Highlight => (dir - normal * (2.0 * dir.dot(normal))).normalize_or(normal),
        };
        self.stand_light(at, hit.pos, toward)?;
        let name = &self.doc.opts.look.own.lights[at].name;
        Ok(match aim {
            Aim::Spot => format!("{name} now shines straight onto that spot."),
            Aim::Highlight => format!("{name} now puts its shine on that spot, seen from here."),
        })
    }

    /// Aims the user's light `at` to shine straight onto `point` of the
    /// model, given in the world: onto the surface there, facing the way it
    /// faces. A point that is not on the surface is lit from the side of the
    /// model it lies on.
    pub(super) fn aim_light_at_point(&mut self, at: usize, point: Vec3) -> Result<String, String> {
        let bounds = self.doc.scene.bounds(&self.doc.mesh);
        if bounds.is_empty() {
            return Err("There is nothing in the scene to aim a light at.".into());
        }
        let middle = (bounds.min + bounds.max) * 0.5;
        let reach = (bounds.max - bounds.min).length().max(1e-4);
        let out = (point - middle).normalize_or(Vec3::Y);
        // The surface at the point, found from outside along the line through it.
        let found = self.doc.scene.pick(point + out * reach * 2.0, -out, &self.doc.mesh);
        let toward = match found {
            Some(hit) if hit.pos.distance(point) < reach * 0.05 => {
                if hit.normal.dot(out) < 0.0 { -hit.normal } else { hit.normal }
            }
            _ => out,
        };
        self.stand_light(at, point, toward)?;
        Ok(format!("{} now shines straight onto that point.", self.doc.opts.look.own.lights[at].name))
    }

    /// Stands the user's light `at` where, from `point`, it lies along `toward`.
    fn stand_light(&mut self, at: usize, point: Vec3, toward: Vec3) -> Result<(), String> {
        let bounds = self.doc.scene.bounds(&self.doc.mesh);
        let look = &mut self.doc.opts.look;
        let Some(light) = look.own.lights.get(at) else { return Err("There is no such light.".into()) };
        let boxed = light.is_softbox(look.softboxes);
        let from = lights::seen_along(point, toward, (bounds.min, bounds.max), boxed);
        look.aim_own_light(at, from);
        self.redraw = true;
        Ok(())
    }
}
