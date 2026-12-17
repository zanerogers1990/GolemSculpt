//! Lights the user places: My Lights on the Lighting card (ui/lights.rs).
//!
//! A preset's rig is five lights the app chose. Here the list is the user's:
//! up to [`MOST`] lights, each with where it stands round the model, its
//! colour, its brightness and its size. They go into the same uniform the
//! presets' lights do ([`Look::own_uniform`]), so every way of drawing shows
//! them without knowing whose they are: the viewport, a ray traced picture, a
//! path traced one. The preset picked stays as what is round them: its light
//! from the sky and the ground, how dark its shadows get, what the model
//! reflects.
//!
//! Where a light stands is two angles, round the model and up, in axes that
//! are the world's own (the light stays where it was put while the view
//! turns) or the camera's (Follow Camera: it turns with the view). Going
//! from a preset to these, and switching Follow Camera, work the angles out
//! again from where each light is at that moment, so nothing on screen moves.

use bytemuck::Zeroable;
use glam::Vec3;

use super::{clamp01, linear, softbox, Frame, Look, LookUniform, Rgb, ShadowFit, MAX_BRIGHTNESS, MAX_LIGHTS, SOFTBOX_DISTANCE};

// The lighting as an undo step keeps it.
mod lighting;
pub use lighting::Lighting;

/// The most lights there can be: what the shaders have room for.
pub const MOST: usize = MAX_LIGHTS;
/// The top of a light's Brightness slider (a preset's key is about 1.5).
pub const BRIGHTEST: f32 = 5.0;
/// Distance from a local panel to its target, in scene radii.
pub const NEAREST: f32 = 0.05;
pub const FARTHEST: f32 = 3.0;
/// A light's size, in degrees across as seen from the model: from next to
/// nothing (a point: crisp shadows) to most of the sky on its side.
pub const SMALLEST: f32 = 0.1;
pub const BIGGEST: f32 = 150.0;
/// The top of Light From Around (1 is the preset's own).
pub const AROUND_MOST: f32 = 2.0;
/// How many times longer than wide a strip light is, picked as a shape.
const STRIP: f32 = 8.0;
/// Half the angle a softbox's narrow side covers, in radians, under which it
/// is too small to be anything but a point (as `uniform` has a preset's).
const SOFTBOX_SMALLEST: f32 = 0.002;

/// What the lights of a preset are called when they become the user's.
const PRESET_NAMES: [&str; 5] = ["Key", "Fill", "Rim", "Kicker", "Top"];

/// (right, up, forward): the axes lights are placed in, or the camera's.
pub type Axes = (Vec3, Vec3, Vec3);

/// One light the user placed.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct OwnLight {
    pub name: String,
    /// Off, it gives no light but keeps its place and settings.
    pub on: bool,
    /// Where it stands round the model, in degrees: 0 in front (where the
    /// front view looks from), 90 to the right, 180 behind, -90 to the left.
    /// With Follow Camera, round the view instead: 0 from the camera.
    pub around: f32,
    /// How high it stands, in degrees: 0 level with the model, 90 straight
    /// overhead, below 0 from underneath.
    pub height: f32,
    /// Its colour (sRGB).
    pub colour: Rgb,
    /// How strong it is: 1 about a preset's key light.
    pub brightness: f32,
    /// How big it looks from the model, in degrees across and up. Small
    /// gives crisp shadows and tight highlights, big soft ones; long and
    /// thin is a strip light.
    pub wide: f32,
    pub tall: f32,
    /// A panel aimed at a particular spot. Studio lights keep their old placement.
    pub local: bool,
    pub spotlight: bool,
    /// Full opening angle in degrees and fraction of the radius to soften.
    pub cone_angle: f32,
    pub feather: f32,
    /// Artistic multiplier on scattering in the air only.
    pub beam: f32,
    pub distance: f32,
    /// Offset from the scene centre in units of its bounding sphere radius.
    pub target: [f32; 3],
}

impl Default for OwnLight {
    fn default() -> Self {
        OwnLight {
            name: "Light".into(),
            on: true,
            around: -35.0,
            height: 35.0,
            colour: [1.0, 1.0, 1.0],
            brightness: 1.0,
            wide: 10.0,
            tall: 10.0,
            local: false,
            spotlight: false,
            cone_angle: 32.0,
            feather: 0.35,
            beam: 1.0,
            distance: 1.0,
            target: [0.0; 3],
        }
    }
}

/// A light's shape, as the card offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Square,
    /// A strip standing up.
    Tall,
    /// A strip lying down.
    Wide,
}

impl Shape {
    pub const ALL: [Shape; 3] = [Shape::Square, Shape::Tall, Shape::Wide];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Square => "Square",
            Shape::Tall => "Tall Strip",
            Shape::Wide => "Wide Strip",
        }
    }

    /// The word the commands use.
    pub fn key(self) -> &'static str {
        match self {
            Shape::Square => "square",
            Shape::Tall => "tall",
            Shape::Wide => "wide",
        }
    }
}

impl OwnLight {
    /// Its size as the one slider shows it: its longer side, in degrees.
    pub fn size(&self) -> f32 {
        self.wide.max(self.tall)
    }

    /// Makes its longer side `size` degrees, keeping its shape.
    pub fn set_size(&mut self, size: f32) {
        let size = if size.is_finite() { size.clamp(SMALLEST, BIGGEST) } else { 10.0 };
        let now = self.size();
        if now.is_finite() && now > 1e-6 {
            let k = size / now;
            self.wide = (self.wide * k).clamp(SMALLEST / STRIP, BIGGEST);
            self.tall = (self.tall * k).clamp(SMALLEST / STRIP, BIGGEST);
        } else {
            (self.wide, self.tall) = (size, size);
        }
    }

    pub fn shape(&self) -> Shape {
        if self.tall > self.wide * 1.5 {
            Shape::Tall
        } else if self.wide > self.tall * 1.5 {
            Shape::Wide
        } else {
            Shape::Square
        }
    }

    /// Gives it `shape` at the size it has.
    pub fn set_shape(&mut self, shape: Shape) {
        let size = self.size().clamp(SMALLEST, BIGGEST);
        (self.wide, self.tall) = match shape {
            Shape::Square => (size, size),
            Shape::Tall => (size / STRIP, size),
            Shape::Wide => (size, size / STRIP),
        };
    }

    /// Its narrow side, in degrees: how wide the disc is that stands for it
    /// where no rectangle is drawn (the viewport's shadow, a light that is
    /// not a softbox). A strip's shadow is as crisp as its narrow side.
    fn narrow(&self) -> f32 {
        self.wide.min(self.tall).clamp(0.0, BIGGEST)
    }

    /// Whether it is drawn as a softbox (a rectangle with a place of its
    /// own) and not a direction: Softbox Lights is on, and it is big enough
    /// to be more than a point.
    pub fn is_softbox(&self, softboxes: bool) -> bool {
        self.local || self.spotlight || (softboxes && self.narrow().to_radians() * 0.5 >= SOFTBOX_SMALLEST)
    }

    /// Every number brought into its range, so a file written by hand (or a
    /// number that is not one) cannot break the picture.
    fn tidied(&self) -> OwnLight {
        let number = |v: f32, or: f32| if v.is_finite() { v } else { or };
        OwnLight {
            name: self.name.clone(),
            on: self.on,
            around: number(self.around, 0.0),
            height: number(self.height, 0.0).clamp(-90.0, 90.0),
            colour: self.colour.map(|c| clamp01(number(c, 1.0))),
            brightness: number(self.brightness, 1.0).clamp(0.0, BRIGHTEST),
            wide: number(self.wide, 10.0).clamp(0.0, BIGGEST),
            tall: number(self.tall, 10.0).clamp(0.0, BIGGEST),
            local: self.local,
            spotlight: self.spotlight,
            cone_angle: number(self.cone_angle, 32.0).clamp(3.0, 150.0),
            feather: clamp01(number(self.feather, 0.35)),
            beam: number(self.beam, 1.0).clamp(0.0, 8.0),
            distance: number(self.distance, 1.0).clamp(NEAREST, FARTHEST),
            target: self.target.map(|x| number(x, 0.0).clamp(-1.0, 1.0)),
        }
    }
}

/// What a click on the model is waiting to do for the picked light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// Put the light where it shines straight onto the spot clicked.
    Spot,
    /// Put the light where its shine shows at the spot clicked, from this view.
    Highlight,
}

/// The user's own lights, and whether they are the ones in use.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct OwnLights {
    /// The user's lights light the model, not the preset's.
    pub on: bool,
    pub lights: Vec<OwnLight>,
    /// The lights turn with the view. Off (as they start), they stay where
    /// they were put round the model.
    pub follow_camera: bool,
    /// Light From Around: how much of the preset's soft light from the sky
    /// and the ground there is, and of what the model reflects of them. 1 as
    /// the preset has it, 0 none: only the lights light the model.
    pub around: f32,
    /// The light whose shadow the viewport draws (it has one shadow map;
    /// ray traced and path traced pictures draw every light's): its place
    /// in the list. While that one is off, the first light that is on.
    pub shadow: usize,
    /// The light the card is showing the settings of.
    #[serde(skip)]
    pub picked: usize,
    /// The light last removed and where it was in the list, so it can be put back.
    #[serde(skip)]
    pub removed: Option<(usize, OwnLight)>,
    /// A click on the model is waiting to aim the picked light.
    #[serde(skip)]
    pub aiming: Option<Aim>,
    /// The camera's forward and up as last seen (`Look::track_camera`).
    #[serde(skip)]
    pub seen: Option<(Vec3, Vec3)>,
    /// The card drew the lights' own rows this frame: their markers show in
    /// the view (ui/lights.rs sets it, the app clears it before each frame).
    #[serde(skip)]
    pub card_open: bool,
    /// The markers are left out of this frame (a screenshot is being taken).
    #[serde(skip)]
    pub hide_markers: bool,
    /// The markers are out of the way of a brush: from the moment a stroke
    /// is drawn on the model until the pointer is back over the card's rows.
    #[serde(skip)]
    pub dots_away: bool,
}

impl Default for OwnLights {
    fn default() -> Self {
        OwnLights {
            on: false,
            lights: Vec::new(),
            follow_camera: false,
            around: 1.0,
            shadow: 0,
            picked: 0,
            removed: None,
            aiming: None,
            seen: None,
            card_open: false,
            hide_markers: false,
            dots_away: false,
        }
    }
}

impl OwnLights {
    /// Whether light `at` gives any light.
    fn gives_light(&self, at: usize) -> bool {
        self.lights.get(at).is_some_and(|l| l.on && l.brightness.is_finite() && l.brightness > 0.0)
    }

    /// The lights that give light, at most [`MOST`], in the list's order but
    /// for the one that casts the viewport's shadow, which goes first: the
    /// shadow map is drawn for the first.
    pub fn lit(&self) -> Vec<OwnLight> {
        let caster = self.shadow_caster();
        let others = (0..self.lights.len()).filter(|&i| Some(i) != caster && self.gives_light(i));
        caster.into_iter().chain(others).take(MOST).map(|i| self.lights[i].tidied()).collect()
    }

    /// The place in the list of the light that casts the viewport's shadow:
    /// the one chosen (`shadow`), or while that gives no light the first
    /// that does. None when no light is on.
    pub fn shadow_caster(&self) -> Option<usize> {
        if self.gives_light(self.shadow) {
            return Some(self.shadow);
        }
        (0..self.lights.len()).find(|&i| self.gives_light(i))
    }

    /// The light called `name` (any case) or numbered `name` from 1.
    pub fn find(&self, name: &str) -> Option<usize> {
        let wanted = name.trim();
        if let Ok(n) = wanted.parse::<usize>() {
            return (n >= 1 && n <= self.lights.len()).then(|| n - 1);
        }
        self.lights.iter().position(|l| l.name.trim().eq_ignore_ascii_case(wanted))
    }

    /// A name no light has yet: "Light 4".
    pub fn free_name(&self) -> String {
        (1..).map(|n| format!("Light {n}")).find(|name| self.find(name).is_none()).unwrap_or_default()
    }

    /// Takes light `at` out of the list, keeping it to be put back.
    pub fn remove(&mut self, at: usize) -> Option<OwnLight> {
        if at >= self.lights.len() {
            return None;
        }
        let light = self.lights.remove(at);
        self.removed = Some((at, light.clone()));
        self.picked = self.picked.min(self.lights.len().saturating_sub(1));
        // The light whose shadow the viewport draws is still that light; with it gone, the first.
        self.shadow = match self.shadow {
            chosen if chosen == at => 0,
            chosen if chosen > at => chosen - 1,
            chosen => chosen,
        };
        Some(light)
    }

    /// Puts the light last removed back where it was, if there is room.
    pub fn put_back(&mut self) -> Result<usize, String> {
        if self.lights.len() >= MOST {
            return Err(FULL.into());
        }
        let Some((at, light)) = self.removed.take() else { return Err("No light was removed.".into()) };
        let at = at.min(self.lights.len());
        self.lights.insert(at, light);
        if self.shadow >= at && self.lights.len() > 1 {
            self.shadow += 1;
        }
        self.picked = at;
        Ok(at)
    }
}

/// What the card and the commands say when the list is full.
pub const FULL: &str = "Eight lights is the most. Remove one to add another.";

/// The direction toward a light standing `around` degrees round and `height`
/// degrees up, in `axes`.
pub fn direction(around: f32, height: f32, axes: Axes) -> Vec3 {
    let (right, up, forward) = axes;
    let (se, ce) = height.to_radians().sin_cos();
    let (sa, ca) = around.to_radians().sin_cos();
    (right * (ce * sa) + up * se - forward * (ce * ca)).normalize()
}

/// The other way: how far round and how high the direction `toward` is in
/// `axes`, in degrees (round from -180 to 180, up from -90 to 90).
pub fn angles(toward: Vec3, axes: Axes) -> (f32, f32) {
    let (right, up, forward) = axes;
    let d = toward.normalize_or(Vec3::Y);
    let (x, y, z) = (d.dot(right), d.dot(up), -d.dot(forward));
    let height = y.clamp(-1.0, 1.0).asin().to_degrees();
    // Straight up or down, round is anywhere: in front.
    let around = if x.abs() + z.abs() < 1e-6 { 0.0 } else { x.atan2(z).to_degrees() };
    (around, height)
}

fn scene_sphere((min, max): (Vec3, Vec3)) -> (Vec3, f32) {
    if min.is_finite() && max.is_finite() {
        ((min + max) * 0.5, ((max - min).length() * 0.5).max(1e-3))
    } else {
        (Vec3::ZERO, 1.0)
    }
}

/// The direction a light must stand in, from the middle of the scene, to lie
/// along `toward` as seen from `point`. A light far away lies the same way
/// from everywhere: `toward` itself. A softbox (`boxed`) has a place of its
/// own, studio-far from the middle of the scene (whose box is `scene`): it
/// must stand where the line from the point meets the sphere softboxes
/// stand on.
pub fn seen_along(point: Vec3, toward: Vec3, scene: (Vec3, Vec3), boxed: bool) -> Vec3 {
    let toward = toward.normalize_or(Vec3::Y);
    let (min, max) = scene;
    if !boxed || !min.is_finite() || !max.is_finite() || !point.is_finite() {
        return toward;
    }
    let centre = (min + max) * 0.5;
    let distance = ((max - min).length() * 0.5).max(1e-3) * SOFTBOX_DISTANCE;
    // Along the line, where it is `distance` from the middle.
    let from = point - centre;
    let along = from.dot(toward);
    let inside = along * along - (from.length_squared() - distance * distance);
    if inside <= 0.0 {
        return toward;
    }
    (from + toward * (inside.sqrt() - along)).normalize_or(toward)
}

/// `axes` turned by `rotation` degrees about their own vertical: forward
/// swings toward right, as the rig's Rotation has it.
fn turned(axes: Axes, rotation: f32) -> Axes {
    let (right, up, forward) = axes;
    let (s, c) = rotation.to_radians().sin_cos();
    (right * c - forward * s, up, forward * c + right * s)
}

impl Look {
    /// The camera's axes as last seen, or a level front view before any
    /// frame was drawn.
    pub fn camera_seen(&self) -> Axes {
        match self.own.seen {
            Some((forward, up)) if forward.is_finite() && up.is_finite() && forward.cross(up).length_squared() > 1e-6 => {
                (forward.cross(up).normalize(), up, forward)
            }
            _ => (Vec3::X, Vec3::Y, Vec3::NEG_Z),
        }
    }

    /// The axes the user's lights are placed in, with the camera's as
    /// `camera`: the camera's own with Follow Camera, the world's without
    /// (in front is where the front view looks from), turned by Rotation.
    pub fn own_axes(&self, camera: Axes) -> Axes {
        let axes = if self.own.follow_camera { camera } else { (Vec3::X, Vec3::Y, Vec3::NEG_Z) };
        turned(axes, self.rotation)
    }

    /// The axes a preset's lights are placed in (`rig_frame`, from the
    /// camera's axes alone).
    fn preset_axes(&self, camera: Axes) -> Axes {
        let axes = if self.follow_camera {
            camera
        } else {
            let forward = self.world_forward;
            (forward.cross(Vec3::Y).normalize_or(Vec3::X), Vec3::Y, forward)
        };
        turned(axes, self.rotation)
    }

    /// The preset's lights as they stand now, as lights of the user's: each
    /// from the same direction, the same colour, strength and size.
    fn preset_lights(&self) -> Vec<OwnLight> {
        let camera = self.camera_seen();
        let (from, to) = (self.preset_axes(camera), self.own_axes(camera));
        let preset = self.preset();
        let size = self.shadow_softness.clamp(0.0, 4.0);
        let count = if self.five_point { 5 } else { 3 };
        (0..count)
            .map(|i| {
                let spec = &preset.lights[i];
                let (around, height) = angles(direction(spec.azimuth, spec.elevation, from), to);
                // As big as it is drawn: its softbox, or with softboxes off
                // the size every light of the preset has.
                let (wide, tall) =
                    if self.softboxes { softbox(preset, i) } else { (preset.light_size, preset.light_size) };
                OwnLight {
                    name: PRESET_NAMES[i].into(),
                    on: true,
                    around,
                    height,
                    colour: spec.color,
                    brightness: spec.intensity,
                    wide: (wide * size).clamp(0.0, BIGGEST),
                    tall: (tall * size).clamp(0.0, BIGGEST),
                    ..OwnLight::default()
                }
            })
            .collect()
    }

    /// Makes the user's lights a copy of the preset's as they stand now.
    pub fn copy_preset_lights(&mut self) {
        self.own.lights = self.preset_lights();
        self.own.around = 1.0;
        // The key, as with the preset.
        self.own.shadow = 0;
        self.own.picked = 0;
        self.own.removed = None;
        self.own.aiming = None;
    }

    /// Switches between the preset's lights and the user's. The first time,
    /// the user's start as the preset's, so nothing on screen changes.
    pub fn use_own_lights(&mut self, on: bool) {
        if on && self.own.lights.is_empty() && self.own.removed.is_none() {
            self.copy_preset_lights();
        }
        self.own.on = on;
        if !on {
            self.own.aiming = None;
        }
    }

    /// Follow Camera for the user's lights. Each light stays where it is at
    /// this moment; from here on it turns with the view, or stays put.
    pub fn set_own_follow(&mut self, follow: bool) {
        if self.own.follow_camera == follow {
            return;
        }
        let camera = self.camera_seen();
        let from = self.own_axes(camera);
        self.own.follow_camera = follow;
        let to = self.own_axes(camera);
        for light in &mut self.own.lights {
            (light.around, light.height) = angles(direction(light.around, light.height, from), to);
        }
    }

    /// The world direction toward the user's light `at`, as the view shows it now.
    pub fn own_direction(&self, at: usize) -> Option<Vec3> {
        let light = self.own.lights.get(at)?;
        Some(direction(light.around, light.height, self.own_axes(self.camera_seen())))
    }

    /// Stands the user's light `at` in the world direction `toward`.
    pub fn aim_own_light(&mut self, at: usize, toward: Vec3) {
        let axes = self.own_axes(self.camera_seen());
        if let Some(light) = self.own.lights.get_mut(at) {
            (light.around, light.height) = angles(toward, axes);
        }
    }

    /// A local panel moves around the selected spot. A studio panel stays
    /// on its sphere and is placed where the line through that spot meets it.
    pub fn aim_from_spot(&mut self, at: usize, point: Vec3, toward: Vec3, scene: (Vec3, Vec3)) {
        let Some(light) = self.own.lights.get_mut(at) else { return };
        let from = if light.local || light.spotlight {
            let (centre, radius) = scene_sphere(scene);
            light.target = ((point - centre) / radius).clamp(Vec3::NEG_ONE, Vec3::ONE).to_array();
            toward
        } else {
            seen_along(point, toward, scene, light.is_softbox(self.softboxes))
        };
        self.aim_own_light(at, from);
    }

    /// One more light, where it can be seen to do something: from the upper
    /// right or left of the view, wherever no light stands yet. Its place in
    /// the list, or why not.
    pub fn add_own_light(&mut self) -> Result<usize, String> {
        if self.own.lights.len() >= MOST {
            return Err(FULL.into());
        }
        let camera = self.camera_seen();
        let axes = self.own_axes(camera);
        let taken: Vec<Vec3> = self.own.lights.iter().map(|l| direction(l.around, l.height, axes)).collect();
        // Places to try, round the view and up: the first with nothing within 25 degrees.
        const PLACES: [(f32, f32); 8] =
            [(40.0, 30.0), (-40.0, 30.0), (0.0, 60.0), (80.0, 15.0), (-80.0, 15.0), (140.0, 35.0), (-140.0, 35.0), (0.0, -30.0)];
        let free = |place: &&(f32, f32)| {
            let d = direction(place.0, place.1, camera);
            taken.iter().all(|t| t.dot(d) < 25f32.to_radians().cos())
        };
        let place = PLACES.iter().find(free).unwrap_or(&PLACES[0]);
        let (around, height) = angles(direction(place.0, place.1, camera), axes);
        let light = OwnLight { name: self.own.free_name(), around, height, ..OwnLight::default() };
        self.own.lights.push(light);
        self.own.picked = self.own.lights.len() - 1;
        Ok(self.own.picked)
    }

    /// A copy of the user's light `at`, a little way round from it.
    pub fn copy_own_light(&mut self, at: usize) -> Result<usize, String> {
        if self.own.lights.len() >= MOST {
            return Err(FULL.into());
        }
        let Some(mut light) = self.own.lights.get(at).cloned() else { return Err("There is no such light.".into()) };
        light.name = self.own.free_name();
        light.around = wrap_degrees(light.around + 30.0);
        self.own.lights.insert(at + 1, light);
        if self.own.shadow > at {
            self.own.shadow += 1;
        }
        self.own.picked = at + 1;
        Ok(at + 1)
    }

    /// The user's lights in use, `count` of them (eight at most): the
    /// preset's as they stand, with more added or the last ones left out.
    /// For a scripted look (`apply_spec`'s `mylights`): timings and pictures.
    pub fn own_lights_of(&mut self, count: usize) {
        self.copy_preset_lights();
        self.own.on = true;
        self.own.lights.truncate(count);
        while self.own.lights.len() < count.min(MOST) && self.add_own_light().is_ok() {}
    }

    /// The user's lights in place of the preset's in `u`, which `uniform`
    /// has filled for the preset already: the lights themselves, the one
    /// shadow map (drawn for the light chosen to cast it), and the preset's
    /// light from around as much as Light From Around says.
    pub(super) fn own_uniform(&self, u: &mut LookUniform, f: &Frame) {
        let brightness = self.brightness.clamp(0.0, MAX_BRIGHTNESS);
        let axes = self.own_axes((f.cam_right, f.cam_up, f.cam_forward));
        let lit = self.own.lit();
        u.light_dir = Zeroable::zeroed();
        u.light_color = Zeroable::zeroed();
        u.light_pos = Zeroable::zeroed();
        u.light_side = Zeroable::zeroed();
        u.light_up = Zeroable::zeroed();
        u.spot = Zeroable::zeroed();
        for (i, light) in lit.iter().enumerate() {
            let d = direction(light.around, light.height, axes);
            let c = linear(light.colour);
            let k = light.brightness * brightness;
            // w: how wide the disc is that stands for it (the tangent of
            // half its narrow side), for the rays of a light far away.
            u.light_dir[i] = [d.x, d.y, d.z, (light.narrow().to_radians() * 0.5).tan()];
            u.light_color[i] = [c[0] * k, c[1] * k, c[2] * k, 0.0];
        }
        // The angular size and brightness refer to the target. Moving a
        // local panel closer makes the falloff steeper around that spot.
        if self.softboxes || lit.iter().any(|l| l.local || l.spotlight) {
            let (centre, radius) = scene_sphere((f.scene_min, f.scene_max));
            for (i, light) in lit.iter().enumerate() {
                if !light.is_softbox(self.softboxes) {
                    continue;
                }
                let (target, distance, kind) = if light.local || light.spotlight {
                    (centre + radius * Vec3::from_array(light.target), radius * light.distance, 2.0)
                } else {
                    (centre, radius * SOFTBOX_DISTANCE, 1.0)
                };
                if light.spotlight {
                    let half = light.cone_angle.to_radians() * 0.5;
                    let outer = half.cos();
                    let inner = (half * (1.0 - light.feather)).cos();
                    u.spot[i] = [outer, inner, light.beam, 1.0];
                }
                // A local light is always a rectangle, even at the smallest size.
                let half_w = (light.wide.to_radians() * 0.5).max(1e-4);
                let half_h = (light.tall.to_radians() * 0.5).max(1e-4);
                let d = Vec3::from_slice(&u.light_dir[i][..3]);
                let right = Vec3::Y.cross(d).normalize_or(Vec3::X);
                let up = d.cross(right);
                let (a, b) = (distance * half_w.tan(), distance * half_h.tan());
                let solid = 4.0 * (a * b / ((a * a + distance * distance) * (b * b + distance * distance)).sqrt()).asin();
                u.light_pos[i] = (target + d * distance).extend(kind).to_array();
                u.light_side[i] = (right * a).extend(std::f32::consts::PI / solid.max(1e-9)).to_array();
                u.light_up[i] = (up * b).extend(distance * distance).to_array();
            }
        }
        u.light_params[0] = lit.len() as f32;
        // The one shadow map, for the first of them (`OwnLights::lit`). With
        // no light on there is no shadow to draw.
        let key = lit.first().map_or(Vec3::Y, |l| direction(l.around, l.height, axes));
        if lit.is_empty() {
            u.light_params[1] = 0.0;
            // Where a shader asks after the first light all the same (the
            // floor a reflection shows, ray.wgsl): one from below, which
            // casts no shadow on it.
            u.light_dir[0] = [0.0, -1.0, 0.0, 0.0];
        }
        let floor = self.floor.on.then_some(f.scene_min.y);
        let fit = ShadowFit::around(key, f.scene_min, f.scene_max, floor);
        u.shadow_view_proj = fit.view_proj().to_cols_array_2d();
        let size = f.shadow_size.max(1) as f32;
        let texel = fit.side / size;
        u.shadow_params = [1.0 / size, 0.1 * texel * 2.5, 0.5 * texel * 2.5, 0.0];
        let light_tan = lit.first().map_or(0.0, |l| (l.narrow().to_radians() * 0.5).tan());
        u.shadow_soft = [fit.side, fit.depth, light_tan, 1.0];

        // Light From Around: the preset's sky, equator and ground, and what
        // the model reflects of them. An HDRI that is on lights from around
        // in their place, with sliders of its own.
        if !self.hdri.active() {
            let around = if self.own.around.is_finite() { self.own.around.clamp(0.0, AROUND_MOST) } else { 1.0 };
            for ambient in [&mut u.ambient_sky, &mut u.ambient_equator, &mut u.ambient_ground] {
                for c in &mut ambient[..3] {
                    *c *= around;
                }
            }
            u.env_params[1] *= around.min(1.0);
        }
    }
}

/// Degrees brought into -180 to 180.
pub fn wrap_degrees(v: f32) -> f32 {
    if !v.is_finite() {
        return 0.0;
    }
    let turned = (v + 180.0).rem_euclid(360.0) - 180.0;
    // 180 stays 180, not -180, so a slider at its end stays there.
    if turned == -180.0 && v > 0.0 { 180.0 } else { turned }
}

#[cfg(test)]
mod tests {
    use super::super::LIGHTING;
    use super::*;

    fn frame(forward: Vec3, up: Vec3) -> Frame {
        Frame {
            cam_right: forward.cross(up).normalize(),
            cam_up: up,
            cam_forward: forward,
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
        }
    }

    /// A camera looking down a little from the front right.
    fn camera() -> (Vec3, Vec3) {
        let forward = Vec3::new(-0.45, -0.35, -0.82).normalize();
        let right = forward.cross(Vec3::Y).normalize();
        (forward, right.cross(forward).normalize())
    }

    fn near(a: &[[f32; 4]], b: &[[f32; 4]], within: f32, what: &str) {
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            for k in 0..4 {
                let scale = x[k].abs().max(y[k].abs()).max(1.0);
                assert!((x[k] - y[k]).abs() <= within * scale, "{what}[{i}][{k}]: {} against {}", x[k], y[k]);
            }
        }
    }

    #[test]
    fn angles_and_directions_are_each_other_backwards() {
        let (forward, up) = camera();
        for axes in [(Vec3::X, Vec3::Y, Vec3::NEG_Z), (forward.cross(up).normalize(), up, forward)] {
            for (around, height) in [(0.0, 0.0), (-40.0, 40.0), (150.0, 35.0), (-140.0, 5.0), (90.0, -60.0), (179.0, 80.0)] {
                let (a, h) = angles(direction(around, height, axes), axes);
                assert!((a - around).abs() < 1e-3 && (h - height).abs() < 1e-3, "{around} {height}: {a} {h}");
            }
        }
        // In the world's own axes: in front is +Z, to the right +X, overhead +Y.
        let world = (Vec3::X, Vec3::Y, Vec3::NEG_Z);
        assert!(direction(0.0, 0.0, world).abs_diff_eq(Vec3::Z, 1e-6));
        assert!(direction(90.0, 0.0, world).abs_diff_eq(Vec3::X, 1e-6));
        assert!(direction(0.0, 90.0, world).abs_diff_eq(Vec3::Y, 1e-6));
        assert_eq!(angles(Vec3::Y, world), (0.0, 90.0), "straight up, round is in front");
        assert_eq!((wrap_degrees(190.0), wrap_degrees(-190.0), wrap_degrees(180.0), wrap_degrees(f32::NAN)), (-170.0, 170.0, 180.0, 0.0));
    }

    /// Going from a preset to My Lights changes nothing on screen: every
    /// number the shaders read of the lights is as it was, for every preset,
    /// three lights and five, softboxes on and off, the rig following the
    /// camera or left in the world, turned or not, at any light size.
    #[test]
    fn my_lights_start_as_the_preset_with_nothing_moved() {
        let (forward, up) = camera();
        let f = frame(forward, up);
        for preset in 0..LIGHTING.len() {
            for (five, softboxes, follow, rotation, size) in [
                (false, true, true, 0.0, 1.0),
                (true, true, true, 0.0, 1.0),
                (true, false, true, 35.0, 1.0),
                (true, true, false, -70.0, 1.0),
                (false, false, false, 0.0, 2.5),
                (true, true, true, 120.0, 0.5),
            ] {
                let mut look = Look::default();
                look.lighting = preset;
                look.five_point = five;
                look.softboxes = softboxes;
                look.rotation = rotation;
                look.shadow_softness = size;
                look.floor.on = preset % 2 == 0;
                // Left in the world some other way round than it is seen from now.
                look.track_camera(Vec3::new(0.6, 0.0, -0.8), Vec3::Y);
                look.follow_camera = follow;
                look.track_camera(forward, up);
                let before = look.uniform(&f);
                look.use_own_lights(true);
                assert_eq!(look.own.lights.len(), if five { 5 } else { 3 });
                let after = look.uniform(&f);
                let what = format!("{} five {five} softboxes {softboxes} follow {follow}", LIGHTING[preset].id);
                // The disc of a light far away (w) is read only of a light
                // that is not a softbox.
                let way = |u: &LookUniform| u.light_dir.map(|d| [d[0], d[1], d[2], if softboxes { 0.0 } else { d[3] }]);
                near(&way(&before), &way(&after), 2e-4, &format!("{what}: direction"));
                near(&before.light_color, &after.light_color, 1e-5, &format!("{what}: colour"));
                near(&before.light_pos, &after.light_pos, 2e-4, &format!("{what}: softbox middle"));
                near(&before.light_side, &after.light_side, 5e-4, &format!("{what}: softbox side"));
                near(&before.light_up, &after.light_up, 5e-4, &format!("{what}: softbox height"));
                near(&[before.light_params], &[after.light_params], 0.0, &format!("{what}: count and shadows"));
                near(&before.shadow_view_proj, &after.shadow_view_proj, 5e-4, &format!("{what}: shadow map"));
                near(&[before.shadow_params], &[after.shadow_params], 5e-4, &format!("{what}: shadow bias"));
                // A strip light's key is a touch wider than the size its preset gives the shadow.
                if LIGHTING[preset].boxes.is_none() {
                    near(&[before.shadow_soft], &[after.shadow_soft], 5e-4, &format!("{what}: shadow softness"));
                }
                assert_eq!(before.ambient_sky, after.ambient_sky);
                assert_eq!(before.env_params, after.env_params);
                // And back: the preset is as it was, the user's lights kept.
                look.use_own_lights(false);
                let back = look.uniform(&f);
                assert_eq!(bytemuck::bytes_of(&before), bytemuck::bytes_of(&back), "{what}: the preset again");
                assert_eq!(look.own.lights.len(), if five { 5 } else { 3 });
            }
        }
    }

    #[test]
    fn a_light_stays_put_when_follow_camera_is_switched_and_turns_with_the_view_after() {
        let (forward, up) = camera();
        let mut look = Look::default();
        look.rotation = 20.0;
        look.track_camera(forward, up);
        look.use_own_lights(true);
        let f = frame(forward, up);
        let world = look.uniform(&f).light_dir;
        look.set_own_follow(true);
        assert!(look.own.follow_camera);
        near(&world, &look.uniform(&f).light_dir, 2e-4, "switched on");
        // The view turns: lights that follow turn with it...
        let turned_forward = Vec3::new(0.8, -0.2, -0.56).normalize();
        let turned_up = turned_forward.cross(Vec3::Y).normalize().cross(turned_forward).normalize();
        let g = frame(turned_forward, turned_up);
        let followed = look.uniform(&g).light_dir;
        assert!((Vec3::from_slice(&followed[0][..3]) - Vec3::from_slice(&world[0][..3])).length() > 0.3);
        // ...and switched off there, stay where they are then.
        look.track_camera(turned_forward, turned_up);
        look.set_own_follow(false);
        near(&followed, &look.uniform(&g).light_dir, 2e-4, "switched off");
        near(&followed, &look.uniform(&f).light_dir, 2e-4, "fixed in the world: the same from any view");
    }

    #[test]
    fn lights_that_are_off_or_dark_are_left_out_and_the_shadows_light_goes_first() {
        let mut look = Look::default();
        look.use_own_lights(true);
        let f = frame(Vec3::NEG_Z, Vec3::Y);
        // As it starts, the key casts the viewport's shadow, as with the preset.
        assert_eq!(look.own.shadow_caster(), Some(0));
        look.own.lights[0].on = false;
        look.own.lights[1].brightness = 0.0;
        let u = look.uniform(&f);
        assert_eq!(u.light_params[0], 1.0, "only the rim is lit");
        assert_eq!(look.own.shadow_caster(), Some(2), "the key is off: the first that is on");
        let rim = look.own_direction(2).unwrap();
        assert!(Vec3::from_slice(&u.light_dir[0][..3]).abs_diff_eq(rim, 1e-5));
        assert_eq!(u.light_dir[1], [0.0; 4], "nothing left of the others");
        assert_eq!(u.light_pos[1], [0.0; 4]);
        // The fill chosen to cast it goes first; the others keep their order.
        look.own.lights[0].on = true;
        look.own.lights[1].brightness = 0.3;
        look.own.shadow = 1;
        assert_eq!(look.own.shadow_caster(), Some(1));
        let u = look.uniform(&f);
        assert_eq!(u.light_params[0], 3.0);
        let way = |i: usize| Vec3::from_slice(&u.light_dir[i][..3]);
        assert!(way(0).abs_diff_eq(look.own_direction(1).unwrap(), 1e-5));
        assert!(way(1).abs_diff_eq(look.own_direction(0).unwrap(), 1e-5));
        assert!(way(2).abs_diff_eq(look.own_direction(2).unwrap(), 1e-5));
        // It stays that light when one before it is removed or put back, and
        // goes to the first when it is removed itself.
        look.own.remove(0);
        assert_eq!((look.own.shadow, look.own.lights[look.own.shadow].name.as_str()), (0, "Fill"));
        look.own.put_back().unwrap();
        assert_eq!((look.own.shadow, look.own.lights[look.own.shadow].name.as_str()), (1, "Fill"));
        look.copy_own_light(0).unwrap();
        assert_eq!(look.own.lights[look.own.shadow].name, "Fill");
        look.own.remove(look.own.shadow);
        assert_eq!(look.own.shadow, 0);
        // No light at all: no shadow drawn, and a shadow map that is still a map.
        for light in &mut look.own.lights {
            light.on = false;
        }
        let u = look.uniform(&f);
        assert_eq!((u.light_params[0], u.light_params[1]), (0.0, 0.0));
        assert!(u.shadow_view_proj.iter().flatten().all(|v| v.is_finite()));
        assert_eq!(look.own.shadow_caster(), None);
    }

    #[test]
    fn there_is_room_for_eight_lights_and_no_more() {
        let mut look = Look::default();
        look.use_own_lights(true);
        assert_eq!(look.own.lights.len(), 3);
        for n in 4..=MOST {
            let at = look.add_own_light().unwrap();
            assert_eq!((at, look.own.lights.len(), look.own.picked), (n - 1, n, n - 1));
        }
        assert_eq!(look.add_own_light(), Err(FULL.to_string()));
        assert_eq!(look.copy_own_light(0), Err(FULL.to_string()));
        // Each new one has a name of its own and stands apart from the others.
        let names: std::collections::BTreeSet<&str> = look.own.lights.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names.len(), MOST);
        let dirs: Vec<Vec3> = (0..MOST).map(|i| look.own_direction(i).unwrap()).collect();
        for i in 3..MOST {
            for j in 0..i {
                assert!(dirs[i].dot(dirs[j]) < 0.999, "lights {i} and {j} stand in one place");
            }
        }
        let u = look.uniform(&frame(Vec3::NEG_Z, Vec3::Y));
        assert_eq!(u.light_params[0], MOST as f32);
        assert!(u.light_color.iter().all(|c| c[0] > 0.0));
        // One removed can be put back where it was; a full list has no room for it.
        let gone = look.own.remove(2).unwrap();
        assert_eq!((look.own.lights.len(), gone.name.as_str()), (MOST - 1, "Rim"));
        look.add_own_light().unwrap();
        assert_eq!(look.own.put_back(), Err(FULL.to_string()));
        look.own.remove(MOST - 1);
        look.own.removed = Some((2, gone));
        assert_eq!(look.own.put_back(), Ok(2));
        assert_eq!(look.own.lights[2].name, "Rim");
    }

    #[test]
    fn a_light_is_found_by_its_number_or_its_name() {
        let mut look = Look::default();
        look.use_own_lights(true);
        assert_eq!(look.own.find("1"), Some(0));
        assert_eq!(look.own.find(" rim "), Some(2));
        assert_eq!(look.own.find("0"), None);
        assert_eq!(look.own.find("4"), None);
        assert_eq!(look.own.find("spot"), None);
        assert_eq!(look.own.free_name(), "Light 1");
        look.add_own_light().unwrap();
        assert_eq!(look.own.free_name(), "Light 2");
    }

    #[test]
    fn size_and_shape_change_one_without_the_other() {
        let mut light = OwnLight { wide: 9.0, tall: 75.0, ..OwnLight::default() };
        assert_eq!((light.size(), light.shape()), (75.0, Shape::Tall));
        light.set_size(37.5);
        assert_eq!((light.wide, light.tall, light.shape()), (4.5, 37.5, Shape::Tall));
        light.set_shape(Shape::Wide);
        assert_eq!((light.wide, light.size(), light.shape()), (37.5, 37.5, Shape::Wide));
        light.set_shape(Shape::Square);
        assert_eq!((light.wide, light.tall), (37.5, 37.5));
        light.set_size(1000.0);
        assert_eq!(light.size(), BIGGEST);
        light.set_size(0.0);
        assert_eq!(light.size(), SMALLEST);
        // A strip as small as it goes is still a strip when it grows again.
        light.set_shape(Shape::Tall);
        light.set_size(40.0);
        assert_eq!(light.shape(), Shape::Tall);
    }

    #[test]
    fn a_bigger_light_is_a_bigger_softbox_and_a_wider_disc_and_as_bright() {
        let mut look = Look::default();
        look.use_own_lights(true);
        let f = frame(Vec3::NEG_Z, Vec3::Y);
        let small = look.uniform(&f);
        let thrice = look.own.lights[0].size() * 3.0;
        look.own.lights[0].set_size(thrice);
        let big = look.uniform(&f);
        let side = |u: &LookUniform| Vec3::from_slice(&u.light_side[0][..3]).length();
        assert!(side(&big) > side(&small) * 2.9);
        assert!(big.light_dir[0][3] > small.light_dir[0][3] * 2.9, "the disc of a light far away");
        assert!(big.shadow_soft[2] > small.shadow_soft[2] * 2.9, "the viewport's shadow softens with it");
        assert_eq!(big.light_color[0], small.light_color[0], "its size does not change how much light it gives");
        assert!(big.light_side[0][3] < small.light_side[0][3], "spread over a bigger face, each part of it is dimmer");
        // Next to no size: a direction, not a softbox.
        look.own.lights[0].set_size(0.0);
        assert_eq!(look.uniform(&f).light_pos[0][3], 0.0);
        // Softboxes off: every light a direction, its size kept for the rays.
        look.own.lights[0].set_size(12.0);
        look.softboxes = false;
        let plain = look.uniform(&f);
        assert!(plain.light_pos.iter().all(|p| p[3] == 0.0));
        assert!((plain.light_dir[0][3] - 6f32.to_radians().tan()).abs() < 1e-6);
    }

    #[test]
    fn a_softbox_is_stood_where_the_line_from_the_spot_meets_it() {
        let scene = (Vec3::splat(-1.0), Vec3::splat(1.0));
        let distance = 3f32.sqrt() * SOFTBOX_DISTANCE;
        // A light far away lies the same way from everywhere.
        let toward = Vec3::new(0.3, 0.8, 0.52).normalize();
        assert_eq!(seen_along(Vec3::new(0.9, 0.2, 0.0), toward, scene, false), toward);
        // From the middle of the scene a softbox is along the line too.
        assert!(seen_along(Vec3::ZERO, toward, scene, true).abs_diff_eq(toward, 1e-6));
        // From a spot off to one side, the softbox's middle is on the line from the spot.
        let spot = Vec3::new(0.9, 0.2, -0.3);
        let stands = seen_along(spot, toward, scene, true);
        let to_box = (stands * distance - spot).normalize();
        assert!(to_box.abs_diff_eq(toward, 1e-5), "{to_box} against {toward}");
        assert!(stands.dot(toward) < 0.9999, "not simply the line's own direction");
        // A scene with no size, or numbers that are not: the direction as given.
        assert_eq!(seen_along(spot, toward, (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)), true), toward);
        // A light big enough is a softbox while Softbox Lights is on; a point never is.
        let light = OwnLight::default();
        assert!(light.is_softbox(true) && !light.is_softbox(false));
        assert!(!OwnLight { wide: 0.1, ..light }.is_softbox(true));
    }

    #[test]
    fn light_from_around_scales_the_presets_sky_and_what_the_model_reflects() {
        let mut look = Look::default();
        look.use_own_lights(true);
        let f = frame(Vec3::NEG_Z, Vec3::Y);
        let as_preset = look.uniform(&f);
        look.own.around = 0.0;
        let none = look.uniform(&f);
        assert_eq!((none.ambient_sky, none.ambient_equator, none.ambient_ground), ([0.0; 4], [0.0; 4], [0.0; 4]));
        assert_eq!(none.env_params[1], 0.0);
        assert_eq!(none.light_color, as_preset.light_color, "the lights themselves are as they were");
        look.own.around = 2.0;
        let twice = look.uniform(&f);
        assert!((twice.ambient_sky[0] - as_preset.ambient_sky[0] * 2.0).abs() < 1e-6);
        assert_eq!(twice.env_params[1], as_preset.env_params[1], "reflections no stronger than the preset's");
        // Back with the preset's lights it changes nothing.
        look.use_own_lights(false);
        assert_eq!(look.uniform(&f).ambient_sky, as_preset.ambient_sky);
    }

    #[test]
    fn a_scene_saved_before_there_were_own_lights_opens_with_the_presets() {
        // A Look as an older version wrote it: no `own` at all.
        let mut json = serde_json::to_value(Look::default()).unwrap();
        assert!(json.as_object_mut().unwrap().remove("own").is_some());
        let look: Look = crate::io::read_over(&Look::default(), &json).unwrap();
        assert!(!look.own.on && look.own.lights.is_empty() && look.own.around == 1.0);
        // And one with lights comes back as it was saved, bar what is only the card's.
        let mut look = Look::default();
        look.use_own_lights(true);
        look.add_own_light().unwrap();
        look.own.lights[3].colour = [1.0, 0.5, 0.25];
        look.own.follow_camera = true;
        look.own.around = 0.5;
        look.own.aiming = Some(Aim::Spot);
        let json = serde_json::to_value(&look).unwrap();
        let back: Look = crate::io::read_over(&Look::default(), &json).unwrap();
        assert!(back.own.on && back.own.follow_camera && back.own.around == 0.5);
        assert_eq!(back.own.lights, look.own.lights);
        assert_eq!((back.own.picked, back.own.aiming), (0, None));
        // A light with a setting missing (written by hand) takes the usual one.
        let json = serde_json::json!({ "on": true, "lights": [{ "name": "Lamp", "around": 90.0 }] });
        let own: OwnLights = serde_json::from_value(json).unwrap();
        assert_eq!(own.lights[0], OwnLight { name: "Lamp".into(), around: 90.0, ..OwnLight::default() });
    }

    #[test]
    fn spotlight_tracks_its_target_and_yields_the_first_slot_to_the_sun() {
        let mut opts = crate::doc::Options::default();
        super::super::apply_spec(&mut opts, "mylights=2,spotlight,coneangle=60,feather=0.5,beam=3", 2.0);
        let look = &mut opts.look;
        let f = frame(Vec3::NEG_Z, Vec3::Y);
        look.softboxes = false;
        look.aim_from_spot(0, Vec3::X * 0.3, Vec3::Z, (f.scene_min, f.scene_max));
        assert!(look.own.lights[0].target[0] > 0.0);
        let u = look.uniform(&f);
        assert_eq!(u.light_pos[0][3], 2.0);
        assert_eq!(u.spot[0], [30f32.to_radians().cos(), 15f32.to_radians().cos(), 3.0, 1.0]);
        assert_eq!(u.spot[1], [0.0; 4]);
        look.sky.on = true;
        look.sky.with_my_lights = true;
        let sky = look.uniform(&f);
        assert_eq!(sky.spot[0], [0.0; 4]);
        assert_eq!(sky.spot[1], u.spot[0]);
        look.sky.on = false;
        look.own.lights[0].spotlight = false;
        let back = look.uniform(&f);
        assert_eq!(back.spot[0], [0.0; 4]);
        assert_eq!(back.light_pos[0][3], 0.0);
    }

    #[test]
    fn local_panel_orbits_the_clicked_spot_and_keeps_its_apparent_size() {
        let mut look = Look::default();
        look.use_own_lights(true);
        look.softboxes = false;
        let f = frame(Vec3::NEG_Z, Vec3::Y);
        let bounds = (f.scene_min, f.scene_max);
        let (_, radius) = scene_sphere(bounds);
        let point = Vec3::new(-0.8, 0.4, 0.3);
        let toward = Vec3::new(1.0, 0.3, 1.0).normalize();
        look.own.lights[0].local = true;
        look.own.lights[0].distance = 0.25;
        look.aim_from_spot(0, point, toward, bounds);
        let near = look.uniform(&f);
        assert_eq!(near.light_pos[0][3], 2.0);
        assert_eq!(near.light_pos[1][3], 0.0);
        let centre = Vec3::from_slice(&near.light_pos[0]);
        assert!(centre.abs_diff_eq(point + toward * (0.25 * radius), 1e-5));
        assert!((near.light_up[0][3] - point.distance_squared(centre)).abs() < 1e-5);
        look.own.lights[0].distance = 0.5;
        let far = look.uniform(&f);
        assert!(Vec3::from_slice(&far.light_side[0]).abs_diff_eq(Vec3::from_slice(&near.light_side[0]) * 2.0, 1e-5));
        assert!((far.light_side[0][3] - near.light_side[0][3]).abs() < 1e-4);
        assert_eq!(near.light_color, far.light_color);
        let restored: OwnLight = serde_json::from_str(&serde_json::to_string(&look.own.lights[0]).unwrap()).unwrap();
        assert_eq!(restored, look.own.lights[0]);
        look.sky.on = true;
        look.sky.with_my_lights = true;
        let sky = look.uniform(&f);
        assert_eq!(sky.light_pos[1], far.light_pos[0]);
    }

    #[test]
    fn numbers_that_are_not_numbers_do_not_reach_the_shaders() {
        let mut look = Look::default();
        look.use_own_lights(true);
        look.own.lights[0] = OwnLight {
            around: f32::NAN,
            height: f32::INFINITY,
            brightness: f32::NAN,
            wide: f32::NAN,
            tall: -5.0,
            colour: [f32::NAN, 2.0, -1.0],
            ..OwnLight::default()
        };
        look.own.lights[1].local = true;
        look.own.lights[1].target = [f32::INFINITY, f32::NAN, 999.0];
        look.own.lights[1].distance = f32::NAN;
        look.own.around = f32::NAN;
        let u = look.uniform(&frame(Vec3::NEG_Z, Vec3::Y));
        assert!(bytemuck::cast_slice::<LookUniform, f32>(&[u]).iter().all(|v| v.is_finite()));
    }
}
