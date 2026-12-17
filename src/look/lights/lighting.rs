//! The lighting as it was: what an undo step of the lights keeps.
//!
//! The lights the user places (`OwnLights`) are changed from the Lighting
//! card, by their dots in the view and by the bridge's commands. Each change
//! is one step of the app's own undo (`history::Edit::Lights`), and what the
//! step keeps is a [`Lighting`]: the lights as they were on its other side.
//! Undo and Redo change the step's lighting and the Look's for each other
//! ([`Lighting::swap`]), so the lights come back to the last bit.
//!
//! What is in it:
//! - The user's lights as a file keeps them (whether they are in use, the
//!   list, Follow Camera, Light From Around, which casts the viewport's
//!   shadow) and the light Put Back would bring back, so that button follows
//!   the list through Undo. Not which light the card is showing, nor a click
//!   it is waiting for: those are the card's.
//! - What is set for all the lights together ([`All`]: Brightness, Rotation,
//!   Shadows, Softbox Lights). These are the Look's own and the presets share
//!   them, and a preset's settings have no undo. So a step keeps them only
//!   when it changed them, which it can only while the user's lights light
//!   the model ([`Lighting::step_to`]); any other step leaves them as they are.
//!
//! - Sun & Sky's own settings (`Look::sky`: whether daylight lights the
//!   model, Time of Day, Sun Direction, Haze, Show the Sky Behind, Add My
//!   Lights). Its Brightness and Shadows are the Look's own, as above, and a
//!   step keeps them when it changed them while the sun lit the model.
//!
//! Another kind of lighting with settings of its own is one more field of
//! [`Lighting`], and a line for it in each of [`Lighting::of`], `put`,
//! `same_own` and [`Lighting::is`] (and in `change`, for what its step is
//! called), as Sun & Sky's are.
//!
//! Numbers are compared by their bits, not as numbers: a number that is not
//! one (from a file written by hand) is then the same as itself, and the
//! watch that makes the steps (app/lights/undo.rs) does not take it for a
//! change at every frame.

use super::super::sky::SkySettings;
use super::super::Look;
use super::OwnLight;

/// What is set for all the lights together: the Look's own, which a
/// preset's lights go by as well.
#[derive(Clone, Copy, Debug)]
pub struct All {
    pub brightness: f32,
    pub rotation: f32,
    pub shadows: bool,
    pub softboxes: bool,
}

impl PartialEq for All {
    fn eq(&self, other: &All) -> bool {
        (self.brightness.to_bits(), self.rotation.to_bits(), self.shadows, self.softboxes)
            == (other.brightness.to_bits(), other.rotation.to_bits(), other.shadows, other.softboxes)
    }
}

impl All {
    fn of(look: &Look) -> All {
        All { brightness: look.brightness, rotation: look.rotation, shadows: look.shadows, softboxes: look.softboxes }
    }
}

/// The lighting as it is, or as an undo step keeps it (see the top of this file).
#[derive(Clone, Debug)]
pub struct Lighting {
    /// The user's lights light the model, not the preset's (`OwnLights::on`).
    pub mine: bool,
    pub lights: Vec<OwnLight>,
    pub follow_camera: bool,
    /// Light From Around (`OwnLights::around`).
    pub around: f32,
    /// The light that casts the viewport's shadow (`OwnLights::shadow`).
    pub shadow: usize,
    /// The light Put Back would bring back, and where.
    pub removed: Option<(usize, OwnLight)>,
    /// Sun & Sky's own settings (`Look::sky`).
    pub sky: SkySettings,
    /// What is set for all the lights. `None` in a step that did not change
    /// it: stepping across that step leaves it as it is.
    pub all: Option<All>,
}

/// How far a colour may move with nobody having changed it. The card's
/// colour button works the colour it shows out again each frame, from hue,
/// saturation and value and back (egui's `color_edit_button_rgb`), which can
/// move a colour by its last bit the first time it is shown. A colour that is
/// picked, or set by a command, moves a thousand times as far.
const DRIFT: f32 = 1e-5;

/// How near where it stood a light may stand, in degrees round the model and
/// up it, and count as not moved ([`Lighting::settle`]). On the ring of dots
/// a hundredth of a degree is a twentieth of a pixel.
const STOOD: f32 = 0.01;

/// A light's numbers, as bits.
fn numbers(light: &OwnLight) -> [u32; 15] {
    let [r, g, b] = light.colour;
    let [x, y, z] = light.target;
    [light.around, light.height, r, g, b, light.brightness, light.wide, light.tall, light.distance, x, y, z,
        light.cone_angle, light.feather, light.beam].map(f32::to_bits)
}

fn same_light(a: &OwnLight, b: &OwnLight) -> bool {
    a.name == b.name && a.on == b.on && a.local == b.local && a.spotlight == b.spotlight && numbers(a) == numbers(b)
}

fn same_list(a: &[OwnLight], b: &[OwnLight]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_light(a, b))
}

fn same_removed(a: &Option<(usize, OwnLight)>, b: &Option<(usize, OwnLight)>) -> bool {
    match (a, b) {
        (Some((at, a)), Some((to, b))) => at == to && same_light(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Sun & Sky's switches: what a button changes, not a slider.
fn sky_switches(sky: &SkySettings) -> (bool, bool, bool) {
    (sky.on, sky.behind, sky.with_my_lights)
}

/// Whether Sun & Sky is set the same in both, its numbers compared as bits.
fn same_sky(a: &SkySettings, b: &SkySettings) -> bool {
    sky_switches(a) == sky_switches(b)
        && [a.time, a.direction, a.haze].map(f32::to_bits) == [b.time, b.direction, b.haze].map(f32::to_bits)
}

/// Whether `copy` is `of` as Copy makes one (`Look::copy_own_light`): its
/// own name, a little way round, and the same otherwise.
fn copy_of(of: &OwnLight, copy: &OwnLight) -> bool {
    let round = super::wrap_degrees(of.around + 30.0);
    of.name != copy.name && of.on == copy.on && of.local == copy.local && of.spotlight == copy.spotlight
        && copy.around.to_bits() == round.to_bits() && numbers(of)[1..] == numbers(copy)[1..]
}

/// What a change to one light is called.
fn one_light_change(was: &OwnLight, is: &OwnLight) -> &'static str {
    let (a, b) = (numbers(was), numbers(is));
    let kinds = [
        (was.name != is.name, "Rename Light"),
        (was.on != is.on, if is.on { "Switch Light On" } else { "Switch Light Off" }),
        (was.local != is.local, "Local Light"),
        (was.spotlight != is.spotlight, "Spotlight"),
        (a[12] != b[12], "Cone Angle"),
        (a[13] != b[13], "Feather"),
        (a[14] != b[14], "Fog Beam"),
        (a[..2] != b[..2] || a[9..12] != b[9..12], "Move Light"),
        (a[8] != b[8], "Light Distance"),
        (a[2..5] != b[2..5], "Light Colour"),
        (a[5] != b[5], "Light Brightness"),
        // As long as it was, it is another shape; longer or shorter, another size.
        (a[6..8] != b[6..8], if was.size().to_bits() == is.size().to_bits() { "Light Shape" } else { "Light Size" }),
    ];
    let mut changed = kinds.iter().filter(|(changed, _)| *changed).map(|(_, name)| *name);
    match (changed.next(), changed.next()) {
        (Some(name), None) => name,
        _ => "Change Light",
    }
}

impl PartialEq for Lighting {
    fn eq(&self, other: &Lighting) -> bool {
        self.same_own(other) && self.all == other.all
    }
}

impl Lighting {
    /// The lighting of `look` as it is now.
    pub fn of(look: &Look) -> Lighting {
        let own = &look.own;
        Lighting {
            mine: own.on,
            lights: own.lights.clone(),
            follow_camera: own.follow_camera,
            around: own.around,
            shadow: own.shadow,
            removed: own.removed.clone(),
            sky: look.sky.clone(),
            all: Some(All::of(look)),
        }
    }

    /// Whether this is the lighting of `look` as it is now: what
    /// `*self == Lighting::of(look)` says, without the copy. It is asked
    /// every frame.
    pub fn is(&self, look: &Look) -> bool {
        let own = &look.own;
        self.mine == own.on
            && same_list(&self.lights, &own.lights)
            && self.follow_camera == own.follow_camera
            && self.around.to_bits() == own.around.to_bits()
            && self.shadow == own.shadow
            && same_removed(&self.removed, &own.removed)
            && same_sky(&self.sky, &look.sky)
            && self.all == Some(All::of(look))
    }

    /// Takes on what has moved in `look` without anyone changing the lights,
    /// so that no step is made of it and a later step does not find it
    /// changed. It is asked every frame.
    /// - While a preset lights the model (not the user's lights, nor the
    ///   sun), what is set for all the lights is a preset's setting, and no
    ///   step keeps it.
    /// - A colour that moved by a rounding ([`DRIFT`]).
    pub fn keep_up(&mut self, look: &Look) {
        if !self.mine && !look.own.on && !self.sky.on && !look.sky.on {
            self.all = Some(All::of(look));
        }
        if self.lights.len() == look.own.lights.len() {
            for (kept, light) in self.lights.iter_mut().zip(&look.own.lights) {
                for (was, is) in kept.colour.iter_mut().zip(light.colour) {
                    if (*was - is).abs() <= DRIFT {
                        *was = is;
                    }
                }
            }
        }
    }

    /// Takes on a light that stands within a hair of where it stood
    /// ([`STOOD`]), for when the pointer has let go: a dot that was held and
    /// let go where it was has had its light worked out again from its place
    /// on the screen, which is the same place to the eye and not to the last
    /// bit. No step is made of that. (Not asked while the pointer is down: a
    /// slow drag moves a light less than a hair in a frame.)
    pub fn settle(&mut self, look: &Look) {
        if self.lights.len() != look.own.lights.len() {
            return;
        }
        for (kept, light) in self.lights.iter_mut().zip(&look.own.lights) {
            let (around, height) = (kept.around - light.around, kept.height - light.height);
            let near = |by: f32| by.is_finite() && by.abs() <= STOOD;
            if near(super::wrap_degrees(around)) && around.is_finite() && near(height) {
                (kept.around, kept.height) = (light.around, light.height);
            }
        }
    }

    /// Puts this lighting in place in `look`.
    fn put(&self, look: &mut Look) {
        let own = &mut look.own;
        own.on = self.mine;
        own.lights.clone_from(&self.lights);
        own.follow_camera = self.follow_camera;
        own.around = self.around;
        own.shadow = self.shadow;
        own.removed.clone_from(&self.removed);
        look.sky.clone_from(&self.sky);
        if let Some(all) = self.all {
            (look.brightness, look.rotation, look.shadows, look.softboxes) =
                (all.brightness, all.rotation, all.shadows, all.softboxes);
        }
    }

    /// Whether the user's own lights, and everything set for them alone, are
    /// the same in both, and Sun & Sky's own settings with them.
    fn same_own(&self, other: &Lighting) -> bool {
        self.mine == other.mine
            && same_list(&self.lights, &other.lights)
            && self.follow_camera == other.follow_camera
            && self.around.to_bits() == other.around.to_bits()
            && self.shadow == other.shadow
            && same_removed(&self.removed, &other.removed)
            && same_sky(&self.sky, &other.sky)
    }

    /// What an undo step keeps of this lighting when it has become `now`:
    /// this, with what is set for all the lights only if that changed while
    /// the user's lights, or the sun, lit the model on one side or the other. `None` when
    /// there is no step to make: nothing changed, or only what the presets
    /// share did while a preset lit the model, which is a preset's setting
    /// like its others and has no undo.
    pub fn step_to(&self, now: &Lighting) -> Option<Lighting> {
        let all = (self.mine || now.mine || self.sky.on || now.sky.on) && self.all != now.all;
        if self.same_own(now) && !all {
            return None;
        }
        Some(Lighting { all: self.all.filter(|_| all), ..self.clone() })
    }

    /// Whether going from this lighting to `now` changed numbers only: a
    /// brightness, a size, a place, a colour. No light came or went, none
    /// was switched or renamed, and nothing that is on or off changed. It is
    /// what a slider or a dot can do (app/lights/undo.rs waits a moment
    /// before making a step of such a change: the first tap of a double tap).
    pub fn only_numbers_differ(&self, now: &Lighting) -> bool {
        let named = |light: &OwnLight| (light.name.clone(), light.on, light.local, light.spotlight);
        let switches = |all: &Option<All>| all.map(|all| (all.shadows, all.softboxes));
        self.mine == now.mine
            && self.lights.len() == now.lights.len()
            && self.lights.iter().zip(&now.lights).all(|(a, b)| named(a) == named(b))
            && self.follow_camera == now.follow_camera
            && self.shadow == now.shadow
            && same_removed(&self.removed, &now.removed)
            && sky_switches(&self.sky) == sky_switches(&now.sky)
            && switches(&self.all) == switches(&now.all)
    }

    /// Whether a light's name is not the same in both: a name being typed.
    pub fn names_differ(&self, now: &Lighting) -> bool {
        self.lights.len() != now.lights.len() || self.lights.iter().zip(&now.lights).any(|(a, b)| a.name != b.name)
    }

    /// Changes places with the lighting of `look`: this one goes into the
    /// look, and what the look had is kept here for the way back. What is
    /// set for all the lights changes places only if this step keeps it.
    /// The card then shows the light that came back or changed, never one
    /// that is no longer there, and waits for no click on the model.
    pub fn swap(&mut self, look: &mut Look) {
        let mut here = Lighting::of(look);
        if self.all.is_none() {
            here.all = None;
        }
        self.put(look);
        // The lights that are not as they were just now. One light changed,
        // or a light back in the list: that one. Every light at once (Follow
        // Camera, the switch to a preset) is no one light's change.
        let differs = |i: &usize| here.lights.get(*i).is_none_or(|other| !same_light(&self.lights[*i], other));
        let mut changed = (0..self.lights.len()).filter(differs);
        let first = changed.next();
        let one = first.filter(|_| self.lights.len() != here.lights.len() || changed.next().is_none());
        let own = &mut look.own;
        own.picked = one.unwrap_or(own.picked).min(own.lights.len().saturating_sub(1));
        own.aiming = None;
        *self = here;
    }

    /// The memory a step that keeps this holds: next to nothing.
    pub fn bytes(&self) -> usize {
        let light = |light: &OwnLight| std::mem::size_of::<OwnLight>() + light.name.len();
        let lights: usize = self.lights.iter().chain(self.removed.iter().map(|(_, gone)| gone)).map(light).sum();
        std::mem::size_of::<Lighting>() + lights
    }

    /// What the change from this lighting (as a step keeps it: `step_to`) to
    /// `now` is called in Undo's toast and the History list: "Move Light",
    /// "Add Light", "Light Brightness". `look` is the look `now` was read of.
    pub fn change(&self, now: &Lighting, look: &Look) -> String {
        // Sun & Sky switched on, or off again for the user's lights or a preset's.
        if self.sky.on != now.sky.on {
            return if now.sky.on { "Use Sun & Sky" } else if now.mine { "Use My Lights" } else { "Use Preset Lights" }.to_owned();
        }
        let (was, is) = (&self.lights, &now.lights);
        let list_same = same_list(was, is);
        // The switch between a preset's lights and the user's. The first
        // time, the user's lights are made with it. (A light added over the
        // bridge while a preset is in use switches too: that is Add Light.)
        if self.mine != now.mine && (list_same || was.is_empty() || !now.mine) {
            return if now.mine { "Use My Lights" } else { "Use Preset Lights" }.to_owned();
        }
        let list = (!list_same).then(|| self.list_change(now));
        // Start Again: the lights are the preset's again, whatever they were.
        if list.is_some_and(|list| list != "Put Back Light") && now.removed.is_none() && same_list(is, &look.preset_lights()) {
            return format!("Start Again From {}", look.preset().name);
        }
        let follow = self.follow_camera != now.follow_camera;
        let mut said: Vec<&str> = Vec::new();
        // Follow Camera works every light's angles out again: that is the switch's doing.
        if let Some(list) = list.filter(|_| !(follow && was.len() == is.len())) {
            said.push(list);
        }
        if follow {
            said.push("Lights Follow Camera");
        }
        if self.around.to_bits() != now.around.to_bits() {
            said.push("Light From Around");
        }
        // With the list changed, the light that casts it is the same light at another place.
        if list_same && self.shadow != now.shadow {
            said.push("Viewport Shadow");
        }
        if let (Some(a), Some(b)) = (self.all, now.all) {
            let all = [
                (a.brightness.to_bits() != b.brightness.to_bits(), "Lights Brightness"),
                (a.rotation.to_bits() != b.rotation.to_bits(), "Lights Rotation"),
                (a.shadows != b.shadows, "Shadows"),
                (a.softboxes != b.softboxes, "Softbox Lights"),
            ];
            said.extend(all.iter().filter(|(changed, _)| *changed).map(|(_, name)| *name));
        }
        let sky = [
            (self.sky.time.to_bits() != now.sky.time.to_bits(), "Time of Day"),
            (self.sky.direction.to_bits() != now.sky.direction.to_bits(), "Sun Direction"),
            (self.sky.haze.to_bits() != now.sky.haze.to_bits(), "Haze"),
            (self.sky.behind != now.sky.behind, "Show the Sky Behind"),
            (self.sky.with_my_lights != now.sky.with_my_lights, "Add My Lights"),
        ];
        said.extend(sky.iter().filter(|(changed, _)| *changed).map(|(_, name)| *name));
        match said[..] {
            [one] => one.to_owned(),
            _ => "Change Lights".to_owned(),
        }
    }

    /// What a change to the list of lights is called.
    fn list_change(&self, now: &Lighting) -> &'static str {
        let (was, is) = (&self.lights, &now.lights);
        // Where the two lists part.
        let at = was.iter().zip(is).position(|(a, b)| !same_light(a, b)).unwrap_or(was.len().min(is.len()));
        if is.len() == was.len() + 1 && same_list(&was[at..], &is[at + 1..]) {
            let new = &is[at];
            if now.removed.is_none() && self.removed.as_ref().is_some_and(|(_, gone)| same_light(gone, new)) {
                return "Put Back Light";
            }
            return if at > 0 && copy_of(&is[at - 1], new) { "Copy Light" } else { "Add Light" };
        }
        if was.len() == is.len() + 1 && same_list(&was[at + 1..], &is[at..]) {
            return "Remove Light";
        }
        if was.len() == is.len() && same_list(&was[at + 1..], &is[at + 1..]) {
            return one_light_change(&was[at], &is[at]);
        }
        "Change Lights"
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::super::super::Frame;
    use super::super::{Aim, Shape};
    use super::*;

    /// A look with My Lights on: the Studio preset's three, the view from the front.
    fn lit() -> Look {
        let mut look = Look::default();
        look.track_camera(Vec3::NEG_Z, Vec3::Y);
        look.use_own_lights(true);
        look
    }

    /// Everything the shaders read of `look`, seen from the front.
    fn uniform(look: &Look) -> Vec<u8> {
        let frame = Frame {
            cam_right: Vec3::X,
            cam_up: Vec3::Y,
            cam_forward: Vec3::NEG_Z,
            ortho_half_height: None,
            eye_offset: 0.0,
            orbit: 0.0,
            scene_min: Vec3::new(-1.0, -0.5, -0.7),
            scene_max: Vec3::new(1.0, 1.5, 0.7),
            model_size: 2.0,
            time: 0.0,
            gradient_background: false,
            smoothness: 0.4,
            shadow_size: 2048,
        };
        bytemuck::bytes_of(&look.uniform(&frame)).to_vec()
    }

    /// One change as the app makes a step of it: the step it keeps and its name.
    fn step(look: &mut Look, change: impl FnOnce(&mut Look)) -> (Lighting, String) {
        let before = Lighting::of(look);
        change(look);
        let now = Lighting::of(look);
        let kept = before.step_to(&now).expect("the change is one a step is made for");
        let name = kept.change(&now, look);
        (kept, name)
    }

    fn name_of(look: &mut Look, change: impl FnOnce(&mut Look)) -> String {
        step(look, change).1
    }

    #[test]
    fn a_step_puts_the_lights_back_to_the_last_bit_and_forward_again() {
        let mut look = lit();
        look.add_own_light().unwrap();
        look.own.lights[1].colour = [0.9, 0.5, 0.25];
        look.own.around = 0.3;
        let was = Lighting::of(&look);
        let lit_before = uniform(&look);

        // Every kind of change at once, one of them to a third of a degree.
        let (mut kept, _) = step(&mut look, |look| {
            look.aim_own_light(0, Vec3::new(0.31, 0.77, -0.55));
            look.own.lights[2].set_size(41.3);
            look.own.lights[3].name = "Lamp".into();
            look.own.remove(1);
            look.set_own_follow(true);
            look.own.around = 1.7;
            look.own.shadow = 2;
            look.brightness = 2.25;
            look.softboxes = false;
        });
        let now = Lighting::of(&look);
        let lit_after = uniform(&look);
        assert_ne!(lit_before, lit_after);

        // Undo: the look is what it was, to the bit, and the step keeps the other side.
        kept.swap(&mut look);
        assert_eq!(Lighting::of(&look), was);
        assert_eq!(uniform(&look), lit_before, "what the shaders read is the same to the last bit");
        assert_eq!(kept, now);
        // Redo, and round again.
        for _ in 0..3 {
            kept.swap(&mut look);
            assert_eq!((Lighting::of(&look), uniform(&look)), (now.clone(), lit_after.clone()));
            kept.swap(&mut look);
            assert_eq!((Lighting::of(&look), uniform(&look)), (was.clone(), lit_before.clone()));
        }
    }

    #[test]
    fn what_is_set_for_all_the_lights_is_kept_only_by_a_step_that_changed_it() {
        // A light moved: the step keeps the lights and leaves Brightness alone.
        let mut look = lit();
        let (mut moved, _) = step(&mut look, |look| look.own.lights[0].around = 77.0);
        assert!(moved.all.is_none());
        // Brightness turned up since, under Presets, which is no step...
        look.use_own_lights(false);
        let presets = Lighting::of(&look);
        look.brightness = 2.5;
        look.rotation = 40.0;
        assert_eq!(presets.step_to(&Lighting::of(&look)), None, "a preset's settings have no undo");
        look.use_own_lights(true);
        // ...stays where it was put when the move is undone and redone.
        for _ in 0..2 {
            moved.swap(&mut look);
            assert_eq!((look.brightness, look.rotation), (2.5, 40.0));
            assert!(moved.all.is_none(), "nor does the way back keep it");
        }
        // Changed with the user's lights in use, it is a step, and comes back.
        let (mut dimmed, name) = step(&mut look, |look| look.brightness = 0.5);
        assert_eq!((name.as_str(), dimmed.all.map(|all| all.brightness)), ("Lights Brightness", Some(2.5)));
        let lights = look.own.lights.clone();
        dimmed.swap(&mut look);
        assert_eq!((look.brightness, look.rotation), (2.5, 40.0));
        dimmed.swap(&mut look);
        assert_eq!(look.brightness, 0.5);
        assert_eq!(look.own.lights, lights);
        // The switch to Presets and back with nothing else changed keeps none of it.
        let (to_presets, name) = step(&mut look, |look| look.use_own_lights(false));
        assert_eq!((name.as_str(), to_presets.all), ("Use Preset Lights", None));
    }

    #[test]
    fn nothing_changed_is_no_step_and_a_number_that_is_not_one_is_the_same_as_itself() {
        let mut look = lit();
        let before = Lighting::of(&look);
        assert_eq!(before.step_to(&Lighting::of(&look)), None);
        // What is the card's alone is no change to the lighting.
        look.own.picked = 2;
        look.own.aiming = Some(Aim::Spot);
        look.own.dots_away = true;
        look.track_camera(Vec3::new(0.6, 0.0, -0.8), Vec3::Y);
        assert_eq!(before.step_to(&Lighting::of(&look)), None);
        // A file written by hand: compared as numbers these would differ from themselves.
        look.own.lights[0].brightness = f32::NAN;
        look.own.around = f32::NAN;
        look.rotation = f32::NAN;
        let odd = Lighting::of(&look);
        assert_eq!(odd, Lighting::of(&look));
        assert_eq!(odd.step_to(&Lighting::of(&look)), None);
        assert!(before.step_to(&odd).is_some());
    }

    #[test]
    fn the_lighting_is_told_from_the_look_without_a_copy_as_with_one() {
        let changes: [&dyn Fn(&mut Look); 12] = [
            &|look| look.own.lights[1].height += 0.001,
            &|look| look.own.lights[2].colour[1] = 0.5,
            &|look| look.own.lights[0].name.push('!'),
            &|look| look.own.lights[0].on = false,
            &|look| drop(look.add_own_light()),
            &|look| drop(look.own.remove(2)),
            &|look| look.own.shadow = 1,
            &|look| look.own.around = 0.99,
            &|look| look.own.follow_camera = true,
            &|look| look.use_own_lights(false),
            &|look| look.rotation = 1.0,
            &|look| look.shadows = !look.shadows,
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut look = lit();
            let before = Lighting::of(&look);
            assert!(before.is(&look));
            change(&mut look);
            assert!(!before.is(&look), "change {i}");
            assert!(before != Lighting::of(&look), "change {i}");
            assert!(Lighting::of(&look).is(&look), "change {i}");
        }
    }

    #[test]
    fn a_presets_settings_are_kept_up_with_and_never_become_part_of_a_step() {
        // Brightness and Rotation changed while a preset lights the model...
        let mut look = Look::default();
        look.track_camera(Vec3::NEG_Z, Vec3::Y);
        let mut base = Lighting::of(&look);
        (look.brightness, look.rotation, look.softboxes) = (1.6, 25.0, !look.softboxes);
        assert!(!base.is(&look));
        base.keep_up(&look);
        assert!(base.is(&look));
        // ...are not in the step the switch to the user's lights makes.
        look.use_own_lights(true);
        let kept = base.step_to(&Lighting::of(&look)).unwrap();
        assert_eq!(kept.all, None);
        // With the user's lights in use they are a change like any other, and stay one.
        let mut base = Lighting::of(&look);
        look.brightness = 0.7;
        base.keep_up(&look);
        assert!(!base.is(&look));
        assert_eq!(base.step_to(&Lighting::of(&look)).unwrap().all.map(|all| all.brightness), Some(1.6));
    }

    /// The card's colour button moves a colour by its last bit when it first
    /// shows it. That is nobody's change: no step is made of it, and the step
    /// of the next real change keeps the colour as it was shown.
    #[test]
    fn a_colour_that_moved_by_a_rounding_is_kept_up_with_and_a_picked_one_is_a_change() {
        let mut look = lit();
        let mut base = Lighting::of(&look);
        let shown = f32::from_bits(look.own.lights[0].colour[1].to_bits() - 1);
        assert!(shown != look.own.lights[0].colour[1]);
        look.own.lights[0].colour[1] = shown;
        assert!(!base.is(&look));
        base.keep_up(&look);
        assert!(base.is(&look));
        // The next change's step keeps the colour as it was shown, and is called by the change alone.
        look.own.lights[0].brightness = 0.25;
        let now = Lighting::of(&look);
        let kept = base.step_to(&now).unwrap();
        assert_eq!((kept.lights[0].colour[1].to_bits(), kept.change(&now, &look)), (shown.to_bits(), "Light Brightness".to_owned()));
        // The smallest step a colour is picked or set by is far more than a rounding.
        let mut base = Lighting::of(&look);
        look.own.lights[0].colour[1] -= 1.0 / 1024.0;
        base.keep_up(&look);
        assert!(!base.is(&look));
        // With a light more or fewer nothing is taken on: the lists are not the same lights.
        let mut base = Lighting::of(&look);
        look.own.lights[1].colour[0] -= 1e-6;
        look.add_own_light().unwrap();
        base.keep_up(&look);
        assert_eq!(base.lights.len() + 1, look.own.lights.len());
        assert!(base.lights[1].colour[0] != look.own.lights[1].colour[0]);
    }

    /// A dot held and let go where it was: its light is aimed again at the
    /// place it already stood, which comes out the same to the eye and not to
    /// the last bit. That is no step. A light that was moved is one.
    #[test]
    fn a_light_aimed_again_where_it_stood_has_not_moved_and_one_moved_a_little_has() {
        let mut look = lit();
        // Every light, from every side, standing round the model and round the view: what a held dot does to it.
        for turn in 0..12 {
            // A camera looking a little down, from a place round the model.
            let forward = Vec3::new((turn as f32 * 0.7).sin(), -0.2, (turn as f32 * 0.7).cos()).normalize();
            let right = forward.cross(Vec3::Y).normalize();
            look.track_camera(forward, right.cross(forward).normalize());
            look.set_own_follow(turn % 2 == 0);
            let mut base = Lighting::of(&look);
            for i in 0..look.own.lights.len() {
                let toward = look.own_direction(i).unwrap();
                look.aim_own_light(i, toward);
            }
            base.keep_up(&look);
            // Held, nothing is taken on; let go, it is.
            base.settle(&look);
            assert!(base.is(&look), "view {turn}");
        }
        // A tenth of a degree is a move: half a pixel on the ring.
        let mut base = Lighting::of(&look);
        look.own.lights[0].around = super::super::wrap_degrees(look.own.lights[0].around + 0.1);
        base.settle(&look);
        assert!(!base.is(&look));
        let mut base = Lighting::of(&look);
        look.own.lights[0].height += if look.own.lights[0].height > 0.0 { -0.1 } else { 0.1 };
        base.settle(&look);
        assert!(!base.is(&look));
        // Round the back, 180 and -180 are one place.
        look.own.lights[0].around = 180.0;
        let mut base = Lighting::of(&look);
        look.own.lights[0].around = -179.999;
        base.settle(&look);
        assert!(base.is(&look));
        // And a slow drag is not eaten a frame at a time, since nothing is taken on while it is held:
        // what it comes to is compared when it is let go.
        let mut base = Lighting::of(&look);
        let began = look.own.lights[1].height;
        for _ in 0..40 {
            look.own.lights[1].height += 0.004;
            base.keep_up(&look);
        }
        base.settle(&look);
        assert!(!base.is(&look));
        assert_eq!(base.lights[1].height.to_bits(), began.to_bits());
    }

    #[test]
    fn each_change_has_a_plain_name() {
        let mut look = Look::default();
        look.track_camera(Vec3::NEG_Z, Vec3::Y);
        assert_eq!(name_of(&mut look, |look| look.use_own_lights(true)), "Use My Lights");
        assert_eq!(name_of(&mut look, |look| look.use_own_lights(false)), "Use Preset Lights");
        assert_eq!(name_of(&mut look, |look| look.use_own_lights(true)), "Use My Lights");
        assert_eq!(name_of(&mut look, |look| look.aim_own_light(1, Vec3::new(0.3, 0.8, 0.5))), "Move Light");
        assert_eq!(name_of(&mut look, |look| look.own.lights[1].height = 12.0), "Move Light");
        assert_eq!(name_of(&mut look, |look| look.own.lights[1].local = true), "Local Light");
        assert_eq!(name_of(&mut look, |look| look.own.lights[1].spotlight = true), "Spotlight");
        assert_eq!(name_of(&mut look, |look| look.own.lights[1].cone_angle = 18.0), "Cone Angle");
        assert_eq!(name_of(&mut look, |look| look.own.lights[1].feather = 0.5), "Feather");
        assert_eq!(name_of(&mut look, |look| look.own.lights[1].beam = 2.0), "Fog Beam");
        assert_eq!(name_of(&mut look, |look| look.own.lights[1].distance = 0.3), "Light Distance");
        assert_eq!(name_of(&mut look, |look| look.own.lights[1].target[1] = 0.2), "Move Light");
        assert_eq!(name_of(&mut look, |look| look.own.lights[0].brightness = 2.0), "Light Brightness");
        assert_eq!(name_of(&mut look, |look| look.own.lights[0].colour = [1.0, 0.5, 0.2]), "Light Colour");
        assert_eq!(name_of(&mut look, |look| look.own.lights[2].set_size(60.0)), "Light Size");
        assert_eq!(name_of(&mut look, |look| look.own.lights[2].set_shape(Shape::Wide)), "Light Shape");
        assert_eq!(name_of(&mut look, |look| look.own.lights[2].on = false), "Switch Light Off");
        assert_eq!(name_of(&mut look, |look| look.own.lights[2].on = true), "Switch Light On");
        assert_eq!(name_of(&mut look, |look| look.own.lights[2].name = "Hair".into()), "Rename Light");
        let several = |look: &mut Look| (look.own.lights[0].brightness, look.own.lights[0].height) = (0.7, 50.0);
        assert_eq!(name_of(&mut look, several), "Change Light");
        assert_eq!(name_of(&mut look, |look| drop(look.add_own_light())), "Add Light");
        assert_eq!(name_of(&mut look, |look| drop(look.copy_own_light(0))), "Copy Light");
        assert_eq!(name_of(&mut look, |look| drop(look.own.remove(1))), "Remove Light");
        assert_eq!(name_of(&mut look, |look| drop(look.own.put_back())), "Put Back Light");
        assert_eq!(name_of(&mut look, |look| drop(look.own.remove(4))), "Remove Light");
        assert_eq!(name_of(&mut look, |look| look.own.shadow = 2), "Viewport Shadow");
        assert_eq!(name_of(&mut look, |look| look.set_own_follow(true)), "Lights Follow Camera");
        assert_eq!(name_of(&mut look, |look| look.own.around = 0.25), "Light From Around");
        assert_eq!(name_of(&mut look, |look| look.brightness = 1.75), "Lights Brightness");
        assert_eq!(name_of(&mut look, |look| look.rotation = -30.0), "Lights Rotation");
        assert_eq!(name_of(&mut look, |look| look.shadows = !look.shadows), "Shadows");
        assert_eq!(name_of(&mut look, |look| look.softboxes = !look.softboxes), "Softbox Lights");
        assert_eq!(name_of(&mut look, |look| look.copy_preset_lights()), "Start Again From Studio");
        // Several things in one go (a command that set them together).
        let both = |look: &mut Look| (look.own.around, look.brightness) = (1.5, 0.9);
        assert_eq!(name_of(&mut look, both), "Change Lights");
        let two = |look: &mut Look| (look.own.lights[0].on, look.own.lights[1].on) = (false, false);
        assert_eq!(name_of(&mut look, two), "Change Lights");
        // A light added over the bridge while a preset lights the model switches as well.
        look.use_own_lights(false);
        let add = |look: &mut Look| {
            look.use_own_lights(true);
            look.add_own_light().unwrap();
        };
        assert_eq!(name_of(&mut look, add), "Add Light");
    }

    #[test]
    fn the_card_shows_the_light_that_came_back_and_never_one_that_is_gone() {
        // Undo of Add Light with the new light picked: the last of those left.
        let mut look = lit();
        let (mut added, _) = step(&mut look, |look| drop(look.add_own_light()));
        look.own.aiming = Some(Aim::Highlight);
        assert_eq!(look.own.picked, 3);
        added.swap(&mut look);
        assert_eq!((look.own.lights.len(), look.own.picked, look.own.aiming), (3, 2, None));
        // Redo: the light that came back.
        look.own.picked = 0;
        added.swap(&mut look);
        assert_eq!((look.own.lights.len(), look.own.picked), (4, 3));
        // Undo of Remove: the light that came back, and Put Back has gone with the removing.
        look.own.picked = 3;
        let (mut removed, _) = step(&mut look, |look| drop(look.own.remove(1)));
        assert!(look.own.removed.is_some());
        removed.swap(&mut look);
        assert_eq!((look.own.picked, look.own.lights[1].name.as_str(), look.own.removed.is_none()), (1, "Fill", true));
        removed.swap(&mut look);
        assert!(look.own.removed.is_some() && look.own.lights.len() == 3);
        // Undo of a move: the light that moved. Of what is set for all of them: the pick stays.
        let (mut moved, _) = step(&mut look, |look| look.own.lights[0].around = 100.0);
        look.own.picked = 2;
        moved.swap(&mut look);
        assert_eq!(look.own.picked, 0);
        let (mut around, _) = step(&mut look, |look| look.own.around = 0.1);
        look.own.picked = 2;
        around.swap(&mut look);
        assert_eq!(look.own.picked, 2);
        // Back to no lights at all (Undo of the first Use My Lights): nothing to pick.
        let mut look = Look::default();
        let (mut first, _) = step(&mut look, |look| look.use_own_lights(true));
        look.own.picked = 2;
        first.swap(&mut look);
        assert_eq!((look.own.on, look.own.lights.len(), look.own.picked), (false, 0, 0));
    }

    #[test]
    fn a_slider_or_a_dot_changes_numbers_only_and_a_button_more() {
        let mut look = lit();
        let before = Lighting::of(&look);
        let numbers = |change: &dyn Fn(&mut Look)| {
            let mut look = lit();
            change(&mut look);
            before.only_numbers_differ(&Lighting::of(&look))
        };
        assert!(numbers(&|look| look.own.lights[0].brightness = 3.0));
        assert!(numbers(&|look| look.own.lights[0].distance = 0.25));
        assert!(!numbers(&|look| look.own.lights[0].local = true));
        assert!(numbers(&|look| look.aim_own_light(1, Vec3::X)));
        assert!(numbers(&|look| look.own.lights[2].colour = [0.0, 0.0, 1.0]));
        assert!(numbers(&|look| (look.own.around, look.brightness, look.rotation) = (0.2, 0.4, 9.0)));
        assert!(!numbers(&|look| drop(look.add_own_light())));
        assert!(!numbers(&|look| drop(look.own.remove(0))));
        assert!(!numbers(&|look| look.own.lights[0].on = false));
        assert!(!numbers(&|look| look.own.lights[0].name.push('x')));
        assert!(!numbers(&|look| look.own.shadow = 1));
        assert!(!numbers(&|look| look.set_own_follow(true)));
        assert!(!numbers(&|look| look.use_own_lights(false)));
        assert!(!numbers(&|look| look.softboxes = !look.softboxes));
        // And a name being typed is told from everything else.
        look.own.lights[1].name = "Fil".into();
        assert!(before.names_differ(&Lighting::of(&look)));
        look.own.lights[1].name = "Fill".into();
        look.own.lights[1].height = 3.0;
        assert!(!before.names_differ(&Lighting::of(&look)));
    }

    #[test]
    fn a_step_costs_next_to_nothing() {
        let mut look = lit();
        while look.add_own_light().is_ok() {}
        look.own.remove(0);
        let bytes = Lighting::of(&look).bytes();
        assert!(bytes > std::mem::size_of::<Lighting>() && bytes < 2048, "{bytes} bytes for eight lights");
    }

    /// A look the sun lights: Sun & Sky switched on after the user's lights.
    fn sunlit() -> Look {
        let mut look = lit();
        look.sky.on = true;
        look.use_own_lights(false);
        look
    }

    #[test]
    fn sun_and_sky_is_undone_with_the_lights_to_the_last_bit() {
        let mut look = lit();
        let was = Lighting::of(&look);
        let lit_before = uniform(&look);

        // Daylight switched on in place of the user's lights: one step, by its own name.
        let (mut on, name) = step(&mut look, |look| {
            look.sky.on = true;
            look.use_own_lights(false);
        });
        assert_eq!(name, "Use Sun & Sky");
        assert_ne!(uniform(&look), lit_before);
        let daylight = Lighting::of(&look);

        // Its sliders and switches, each a step with a plain name.
        let mut tried = sunlit();
        assert_eq!(name_of(&mut tried, |look| look.sky.time = 16.5), "Time of Day");
        assert_eq!(name_of(&mut tried, |look| look.sky.direction = 120.0), "Sun Direction");
        assert_eq!(name_of(&mut tried, |look| look.sky.haze = 0.8), "Haze");
        assert_eq!(name_of(&mut tried, |look| look.sky.behind = !look.sky.behind), "Show the Sky Behind");
        assert_eq!(name_of(&mut tried, |look| look.sky.with_my_lights = true), "Add My Lights");
        // Its Brightness is the Look's own, kept by the step because the sun lit the model.
        let (bright, name) = step(&mut tried, |look| look.brightness = 1.75);
        assert_eq!(name, "Lights Brightness");
        assert!(bright.all.is_some());

        // A slider changes numbers only (it waits out a double tap); a switch does not.
        let mut slid = sunlit();
        slid.sky.haze = 0.6;
        assert!(daylight.only_numbers_differ(&Lighting::of(&slid)));
        let mut switched = sunlit();
        switched.sky.behind = !switched.sky.behind;
        assert!(!daylight.only_numbers_differ(&Lighting::of(&switched)));
        assert!(daylight.is(&look) && !daylight.is(&slid) && !daylight.is(&switched));

        // A change to the sun, then Undo twice: the sun as it was, then the user's lights again.
        let lit_daylight = uniform(&look);
        let (mut moved, _) = step(&mut look, |look| {
            look.sky.time = 17.25;
            look.sky.direction = -135.0;
        });
        assert_ne!(uniform(&look), lit_daylight);
        moved.swap(&mut look);
        assert_eq!((Lighting::of(&look), uniform(&look)), (daylight.clone(), lit_daylight.clone()));
        on.swap(&mut look);
        assert_eq!((Lighting::of(&look), uniform(&look)), (was, lit_before));
        // Redo brings the daylight back.
        on.swap(&mut look);
        assert_eq!((Lighting::of(&look), uniform(&look)), (daylight, lit_daylight));

        // Switched off for a preset's lights: named for what lights the model now.
        assert_eq!(name_of(&mut look, |look| look.sky.on = false), "Use Preset Lights");
    }
}
