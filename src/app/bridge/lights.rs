//! The Claude bridge's commands for My Lights: the lights the user places in
//! place of a preset's (look/lights.rs). Everything the Lighting card does
//! with them, without the mouse: `lights` lists them and switches between
//! them and the preset, `add_light`, `change_light` and `remove_light` work
//! on one. The catalogue entries are in `agent/catalogue/lights.rs`.
//!
//! A light is named by its number in the list (from 1) or by its name. A
//! number outside a slider's range is brought into it, as the Look commands
//! do; a light that is not there, a colour that is not one, or a ninth light
//! is turned down in words.

use glam::Vec2;
use serde_json::{Value, json};

use super::{flag, name_setting, num, point, round, text, vec3};
use crate::app::Running;
use crate::app::paint::colour_arg;
use crate::look::lights::{self, Aim, OwnLight, Shape};

/// `name` as a number brought into `low..=high`, if it was given.
fn within(args: &Value, name: &str, low: f32, high: f32) -> Option<f32> {
    num(args, name).filter(|v| v.is_finite()).map(|v| v.clamp(low, high))
}

/// `name` as a place on screen: [x, y], each from 0 to 1.
fn on_screen(args: &Value, name: &str) -> Result<Option<Vec2>, String> {
    let Some(value) = args.get(name).filter(|v| !v.is_null()) else { return Ok(None) };
    let part = |i: usize| value.get(i).and_then(Value::as_f64).map(|v| v as f32).filter(|v| (0.0..=1.0).contains(v));
    match (part(0), part(1), value.as_array().map(Vec::len)) {
        (Some(x), Some(y), Some(2)) => Ok(Some(Vec2::new(x, y))),
        _ => Err(format!("{name} must be a place on screen: [x, y], each from 0 (left, top) to 1 (right, bottom).")),
    }
}

fn shape_named(word: &str) -> Option<Shape> {
    let word = super::key(word);
    Shape::ALL.into_iter().find(|s| s.key() == word || super::key(s.name()) == word)
}

/// What an answer says of the undo step its command made of the lights
/// (app/lights/undo.rs), by the step's name in the History list.
fn step_note(step: &str) -> String {
    format!("One undo step: {step}.")
}

/// `answer` with that note among its notes: for a command that is not one
/// of the lights' own and changed them all the same (`lighting`, with My
/// Lights in use). An answer that has no notes is left as it is.
pub(super) fn with_step_note(answer: String, step: &str) -> String {
    let Ok(Value::Object(mut reply)) = serde_json::from_str::<Value>(&answer) else { return answer };
    let note = Value::String(step_note(step));
    match reply.get_mut("notes") {
        Some(Value::Array(notes)) => notes.push(note),
        Some(notes @ Value::Null) => *notes = Value::Array(vec![note]),
        _ => return answer,
    }
    Value::Object(reply).to_string()
}

impl Running {
    pub(super) fn lights_command(&mut self, name: &str, args: &Value) -> Option<Result<String, String>> {
        Some(match name {
            "lights" => self.lights_call(args),
            "addlight" => self.add_light_call(args),
            "changelight" => self.change_light_call(args),
            "removelight" => self.remove_light_call(args),
            _ => return None,
        })
    }

    /// The user's lights and how they are set, as `lights` and `look_info` report them.
    pub(super) fn lights_state(&self) -> Value {
        let look = &self.doc.opts.look;
        let own = &look.own;
        let caster = own.shadow_caster();
        let list: Vec<Value> = own
            .lights
            .iter()
            .enumerate()
            .map(|(i, light)| {
                let toward = look.own_direction(i).unwrap_or(glam::Vec3::Y);
                let c = light.colour;
                json!({
                    "number": i + 1, "name": light.name, "on": light.on,
                    "around": round(light.around), "height": round(light.height),
                    // Toward the light from the model, in the world, as the view is now.
                    "direction": point(toward),
                    "brightness": round(light.brightness),
                    "colour": [(c[0] * 255.0).round(), (c[1] * 255.0).round(), (c[2] * 255.0).round()],
                    "size": round(light.size()), "shape": light.shape().key(),
                    "wide": round(light.wide), "tall": round(light.tall),
                    "spotlight": light.spotlight, "cone_angle": round(light.cone_angle),
                    "feather": round(light.feather), "beam": round(light.beam),
                    "local": light.local, "distance": round(light.distance), "target_offset": light.target,
                    "casts_viewport_shadow": own.on && caster == Some(i),
                })
            })
            .collect();
        json!({
            "in_use": own.on,
            "follow_camera": own.follow_camera,
            "light_from_around": own.around,
            "most": lights::MOST,
            "lights": list,
        })
    }

    fn lights_reply(&mut self, said: Vec<String>) -> Result<String, String> {
        let mut notes = said;
        // What the command changed of the lights is one undo step, made now so that the answer can name it (app/lights/undo.rs).
        if let Some(step) = self.lights_step_now() {
            notes.push(step_note(&step));
        }
        if self.doc.opts.matcap_on {
            notes.push("A matcap carries its own lighting: matcap with on false shows these lights.".into());
        }
        let sky = &self.doc.opts.look.sky;
        if sky.on {
            let beside = if sky.with_my_lights { " (these shine beside the sun: with_my_lights)" } else { "" };
            notes.push(format!("Sun & Sky is lighting the model{beside}: lights with use \"own\" or sun_sky with on false goes back to these."));
        } else if !self.doc.opts.look.own.on {
            notes.push("The preset's lights are lighting the model: lights with use \"own\" switches to these.".into());
        }
        Ok(json!({ "notes": notes, "my_lights": self.lights_state() }).to_string())
    }

    fn lights_call(&mut self, args: &Value) -> Result<String, String> {
        let mut said = Vec::new();
        let look = &mut self.doc.opts.look;
        if flag(args, "copy_preset") == Some(true) {
            look.copy_preset_lights();
            said.push(format!("The lights are now a copy of the {} preset's.", look.preset().name));
        }
        if let Some(word) = text(args, "use") {
            let own = match super::key(word).as_str() {
                "own" | "mine" | "mylights" | "my" => true,
                "preset" | "presets" => false,
                _ => return Err(format!("use is \"preset\" or \"own\", not \"{word}\".")),
            };
            let fresh = own && look.own.lights.is_empty();
            look.use_own_lights(own);
            // As the card's buttons do: Sun & Sky gives way (app/bridge/sky.rs).
            if std::mem::take(&mut look.sky.on) {
                said.push("Sun & Sky is off now.".into());
            }
            if fresh {
                said.push(format!("They start as a copy of the {} preset's lights.", look.preset().name));
            }
        }
        if let Some(follow) = flag(args, "follow_camera") {
            look.set_own_follow(follow);
        }
        if let Some(v) = within(args, "light_from_around", 0.0, lights::AROUND_MOST) {
            look.own.around = v;
        }
        if flag(args, "put_back") == Some(true) {
            let at = look.own.put_back()?;
            said.push(format!("{} is back.", look.own.lights[at].name));
        }
        self.redraw = true;
        self.lights_reply(said)
    }

    /// The light a command names, by `light`: its place in the list.
    fn light_named(&self, args: &Value) -> Result<usize, String> {
        let own = &self.doc.opts.look.own;
        let Some(wanted) = args.get("light").filter(|v| !v.is_null()) else {
            return Err("Say which light: its number in the list (from 1) or its name, as lights gives them.".into());
        };
        let word = match wanted {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string().trim_end_matches(".0").to_owned(),
            _ => return Err("light is a number in the list (from 1) or a name.".into()),
        };
        own.find(&word).ok_or_else(|| {
            let names: Vec<String> = own.lights.iter().enumerate().map(|(i, l)| format!("{} {}", i + 1, l.name)).collect();
            if names.is_empty() {
                "There are no lights of your own yet: lights with use \"own\" starts them from the preset, add_light adds one.".to_owned()
            } else {
                format!("There is no light \"{word}\". They are: {}.", names.join(", "))
            }
        })
    }

    /// Everything a command can set of light `at`. What was said along the way.
    fn light_settings(&mut self, at: usize, args: &Value, said: &mut Vec<String>) -> Result<(), String> {
        // Checked before anything changes: a bad value changes nothing.
        let colour = match args.get("colour").filter(|v| !v.is_null()) {
            Some(value) => Some(colour_arg(value)?.map(|c| c as f32 / 255.0)),
            None => None,
        };
        let shape = match text(args, "shape") {
            Some(word) => Some(shape_named(word).ok_or_else(|| format!("shape is square, tall or wide, not \"{word}\"."))?),
            None => None,
        };
        let aim_at = on_screen(args, "aim_at")?;
        let highlight_at = on_screen(args, "highlight_at")?;
        let aim_point = vec3(args, "aim_point")?;
        if [aim_at.is_some(), highlight_at.is_some(), aim_point.is_some()].iter().filter(|given| **given).count() > 1 {
            return Err("Give one of aim_at, highlight_at and aim_point: each says where the light stands.".into());
        }
        let rename = name_setting(args).map(str::to_owned);
        if let Some(name) = &rename {
            let taken = self.doc.opts.look.own.find(name).is_some_and(|other| other != at);
            if taken || name.parse::<usize>().is_ok() {
                return Err(format!("A light cannot be called \"{name}\": another has that name, or it is a number."));
            }
        }

        let light: &mut OwnLight = &mut self.doc.opts.look.own.lights[at];
        if let Some(name) = rename {
            light.name = name;
        }
        if let Some(on) = flag(args, "on") {
            light.on = on;
        }
        if let Some(v) = num(args, "around").filter(|v| v.is_finite()) {
            light.around = lights::wrap_degrees(v);
        }
        if let Some(v) = within(args, "height", -90.0, 90.0) {
            light.height = v;
        }
        if let Some(v) = within(args, "brightness", 0.0, lights::BRIGHTEST) {
            light.brightness = v;
        }
        if let Some(c) = colour {
            light.colour = c;
        }
        if let Some(v) = within(args, "size", lights::SMALLEST, lights::BIGGEST) {
            light.set_size(v);
        }
        if let Some(shape) = shape {
            light.set_shape(shape);
        }
        if let Some(v) = within(args, "wide", 0.0, lights::BIGGEST) {
            light.wide = v;
        }
        if let Some(v) = within(args, "tall", 0.0, lights::BIGGEST) {
            light.tall = v;
        }
        if let Some(v) = flag(args, "spotlight") {
            light.spotlight = v;
        }
        if let Some(v) = within(args, "cone_angle", 3.0, 150.0) {
            light.cone_angle = v;
        }
        if let Some(v) = within(args, "feather", 0.0, 1.0) {
            light.feather = v;
        }
        if let Some(v) = within(args, "beam", 0.0, 8.0) {
            light.beam = v;
        }
        if let Some(v) = flag(args, "local") {
            light.local = v;
        }
        if let Some(v) = within(args, "distance", lights::NEAREST, lights::FARTHEST) {
            light.distance = v;
        }
        if flag(args, "center_target") == Some(true) {
            light.target = [0.0; 3];
        }
        // Where it stands by what it lights, last: its size (softbox or not) is settled.
        let size = self.view.size;
        if let Some(at_screen) = aim_at {
            said.push(self.aim_light_on_screen(at, Aim::Spot, at_screen * size)?);
        }
        if let Some(at_screen) = highlight_at {
            said.push(self.aim_light_on_screen(at, Aim::Highlight, at_screen * size)?);
        }
        if let Some(world) = aim_point {
            said.push(self.aim_light_at_point(at, world)?);
        }
        let own = &mut self.doc.opts.look.own;
        if flag(args, "viewport_shadow") == Some(true) {
            own.shadow = at;
        }
        own.picked = at;
        Ok(())
    }

    fn add_light_call(&mut self, args: &Value) -> Result<String, String> {
        let mut said = Vec::new();
        let look = &mut self.doc.opts.look;
        if !look.own.on {
            let fresh = look.own.lights.is_empty();
            look.use_own_lights(true);
            said.push(if fresh {
                format!("Switched to your own lights, which start as a copy of the {} preset's.", look.preset().name)
            } else {
                "Switched to your own lights.".to_owned()
            });
        }
        // Before a setting can fail, so a failed call leaves no stray light...
        let before = look.own.lights.clone();
        let picked = look.own.picked;
        let at = look.add_own_light()?;
        if let Err(why) = self.light_settings(at, args, &mut said) {
            let own = &mut self.doc.opts.look.own;
            own.lights = before;
            own.picked = picked;
            return Err(why);
        }
        self.redraw = true;
        said.push(format!("Added light {}: {}.", at + 1, self.doc.opts.look.own.lights[at].name));
        self.lights_reply(said)
    }

    fn change_light_call(&mut self, args: &Value) -> Result<String, String> {
        let at = self.light_named(args)?;
        let mut said = Vec::new();
        let before = self.doc.opts.look.own.lights[at].clone();
        if let Err(why) = self.light_settings(at, args, &mut said) {
            self.doc.opts.look.own.lights[at] = before;
            return Err(why);
        }
        self.redraw = true;
        self.lights_reply(said)
    }

    fn remove_light_call(&mut self, args: &Value) -> Result<String, String> {
        let at = self.light_named(args)?;
        let gone = self.doc.opts.look.own.remove(at).ok_or("There is no such light.")?;
        self.redraw = true;
        self.lights_reply(vec![format!("Removed {}. undo, or lights with put_back true, brings it back.", gone.name)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The note about the undo step goes among an answer's notes, and an
    /// answer that has none is given back as it came.
    #[test]
    fn the_undo_step_is_noted_in_an_answer_that_has_notes_and_no_other_answer_is_touched() {
        let with = |answer: &str| with_step_note(answer.to_owned(), "Lights Brightness");
        assert_eq!(
            with(r#"{"lighting":{"brightness":1.5},"notes":null}"#),
            r#"{"lighting":{"brightness":1.5},"notes":["One undo step: Lights Brightness."]}"#
        );
        assert_eq!(with(r#"{"notes":["Said."],"x":1}"#), r#"{"notes":["Said.","One undo step: Lights Brightness."],"x":1}"#);
        for plain in ["\"Sphere\" is the active object.", r#"{"x":1}"#, "[1,2]", r#"{"notes":"words"}"#, ""] {
            assert_eq!(with(plain), plain);
        }
    }
}
