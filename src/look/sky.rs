//! Sun & Sky: daylight with no picture to load, the Lighting card's third
//! way of lighting beside Presets and My Lights (ui/sky.rs).
//!
//! Two parts, so the sun is never counted twice:
//!
//! - the sun is one light far away, the first in the look's light arrays
//!   ([`Look::sky_uniform`]): the plain viewport's one shadow map is drawn
//!   for it, and ray traced and path traced pictures send their shadow rays
//!   to a disc as wide as the sun looks (wider with haze, so its shadows
//!   soften);
//! - the sky is a picture of the surroundings made here on the computer
//!   ([`sky_picture`]), without the sun's disc, which the renderer puts where
//!   a loaded HDRI goes (render/sky.rs): it gives the soft light from round
//!   about, what the model reflects, and the backdrop. The user's own HDRI is
//!   put aside meanwhile, untouched, and comes back when the sky goes off.
//!
//! The sky is Preetham, Shirley and Smits' "A Practical Analytic Model for
//! Daylight" (SIGGRAPH 1999): Perez's five-number spread of brightness and
//! colour over the sky, set by the turbidity (how much haze is in the air)
//! and how high the sun stands, round the brightness and colour straight
//! overhead. The sun's own light is what gets through the air to the model:
//! the paper's Rayleigh and aerosol (Angstrom) losses along the air mass of
//! Kasten and Young, for red, green and blue. Ozone, water vapour and the
//! glow of the sky after sunset are left out.
//!
//! Sun Direction sets which way the sun comes from round the model; Time of
//! Day only how high it stands (from sunrise at 6:00 through midday to
//! sunset at 18:00), so the two never fight. The sky is made once for a time
//! and a haze; turning the sun round only turns the picture.

use bytemuck::Zeroable;
use glam::Vec3;
use rayon::prelude::*;

use super::{Frame, HdriImage, Look, LookUniform, ShadowFit, MAX_BRIGHTNESS, MAX_LIGHTS};

/// Time of Day's range, in hours: sunrise to sunset.
pub const SUNRISE: f32 = 6.0;
pub const SUNSET: f32 = 18.0;
/// How high the sun stands at sunrise and sunset, and at midday, in degrees.
/// Not quite on the horizon at the ends: the model below it would have no
/// light at all, and the sky model is least good there.
pub const LOWEST: f32 = 3.0;
pub const HIGHEST: f32 = 62.0;
/// How wide the sun looks, in degrees across: on a clear day, and the most
/// haze adds (the bright ring round it then softens shadows as a bigger sun would).
const SUN_CLEAR: f32 = 0.53;
const SUN_HAZE_ADDS: f32 = 7.5;
/// Turbidity (how many times hazier than clean dry air) at Haze 0 and 1.
const CLEAREST: f32 = 2.0;
const HAZIEST: f32 = 8.0;

/// The sun's light above the air, in thousands of lux.
const SUN_OUTSIDE: f32 = 128.0;
/// The app's light units in a thousand candela per square metre of sky
/// (the sky model's unit), and per a thousand lux over pi of sun. Set so a
/// clear midday on grey clay comes out about as bright as the Studio preset
/// at Brightness 1 (docs/renderer-plan.md, "Sun & Sky").
const UNITS: f32 = 0.040;
/// How much of the dimming toward sunrise and sunset the exposure makes up
/// for, 0 to 1: as a camera's exposure follows the light part of the way, so
/// a sunrise is darker and warmer than midday but not black.
const MAKE_UP: f32 = 0.5;
/// The light at midday on a clear day (the sun on a surface facing it and
/// the sky on level ground, thousands of lux): less than this is made up for.
const MIDDAY: f32 = 125.0;
/// How much of the light falling on it the ground under the sky reflects,
/// red, green and blue: dry earth and grass, a warm grey.
const GROUND: [f32; 3] = [0.21, 0.19, 0.16];
/// The size of the sky picture: the sky is smooth, and its picture is made
/// afresh while Time of Day or Haze is dragged.
pub const WIDTH: u32 = 512;
pub const HEIGHT: u32 = 256;

/// Sun & Sky as set on the Lighting card, saved with the scene.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SkySettings {
    /// Daylight lights the model, in place of the preset's lights or the
    /// user's own, and the sky stands in for a loaded HDRI.
    pub on: bool,
    /// Time of Day, in hours from 6 (sunrise) to 18 (sunset): how high the
    /// sun stands.
    pub time: f32,
    /// Which way the sun comes from round the model, in degrees, in the
    /// world's own axes as My Lights has them: 0 in front (where the front
    /// view looks from), 90 the right, 180 behind, -90 the left.
    pub direction: f32,
    /// 0 a clear day (crisp shadows, a deep blue sky) to 1 a hazy one (soft
    /// shadows, a pale sky).
    pub haze: f32,
    /// The sky shows behind the model.
    pub behind: bool,
    /// The user's own lights (My Lights) shine beside the sun.
    pub with_my_lights: bool,
}

impl Default for SkySettings {
    fn default() -> Self {
        // Mid-morning, from the front left: the side a studio's key light is on.
        SkySettings { on: false, time: 9.0, direction: -40.0, haze: 0.15, behind: true, with_my_lights: false }
    }
}

/// The sun as the look's first light, and how bright the sky picture is.
#[derive(Clone, Copy, Debug)]
pub struct Daylight {
    /// World direction toward the sun.
    pub toward: Vec3,
    /// How high it stands, in degrees.
    pub height: f32,
    /// Its colour times its strength (linear, the app's light units, at Brightness 1).
    pub colour: [f32; 3],
    /// How wide it looks, in degrees across.
    pub size: f32,
    /// The sky model's units to the sky picture's.
    pub sky_scale: f32,
}

fn number(v: f32, or: f32) -> f32 {
    if v.is_finite() { v } else { or }
}

impl SkySettings {
    /// Every number brought into its range, so a file written by hand (or
    /// a number that is not one) cannot break the picture.
    pub fn tidied(&self) -> SkySettings {
        SkySettings {
            time: number(self.time, 9.0).clamp(SUNRISE, SUNSET),
            direction: super::lights::wrap_degrees(number(self.direction, -40.0)),
            haze: number(self.haze, 0.15).clamp(0.0, 1.0),
            ..self.clone()
        }
    }

    /// How high the sun stands at this Time of Day, in degrees: lowest at
    /// sunrise and sunset, highest at midday.
    pub fn sun_height(&self) -> f32 {
        let t = (self.tidied().time - SUNRISE) / (SUNSET - SUNRISE);
        LOWEST + (HIGHEST - LOWEST) * (std::f32::consts::PI * t).sin()
    }

    /// How wide the sun looks, in degrees across.
    pub fn sun_size(&self) -> f32 {
        SUN_CLEAR + SUN_HAZE_ADDS * self.tidied().haze.powf(1.5)
    }

    fn turbidity(&self) -> f32 {
        CLEAREST + (HAZIEST - CLEAREST) * self.tidied().haze
    }

    /// The world direction toward the sun.
    pub fn toward(&self) -> Vec3 {
        let axes = (Vec3::X, Vec3::Y, Vec3::NEG_Z);
        super::lights::direction(self.tidied().direction, self.sun_height(), axes)
    }

    /// How far the sky picture is turned (the HDRI's turn in the shaders,
    /// radians): the picture has its sun in its middle, which this turns
    /// to where the sun comes from.
    pub fn turn(&self) -> f32 {
        self.tidied().direction.to_radians() - std::f32::consts::FRAC_PI_2
    }

    /// What the sky picture is made from: it is made again only when one changes.
    pub fn picture_key(&self) -> [u32; 2] {
        let s = self.tidied();
        [s.time.to_bits(), s.haze.to_bits()]
    }

    /// The sun's light and the sky's brightness at this time and haze.
    pub fn daylight(&self) -> Daylight {
        let height = self.sun_height();
        let air = Air::new(self.turbidity(), height);
        let sun = air.sun();
        let sky = air.sky_on_ground();
        // The light there is, sun and sky, against a clear midday's.
        let there = luminance(sun) + luminance(sky);
        let follow = (MIDDAY / there.max(1e-3)).powf(MAKE_UP).clamp(1.0, 8.0);
        let scale = UNITS * follow;
        Daylight {
            toward: self.toward(),
            height,
            colour: sun.map(|c| c * scale / std::f32::consts::PI),
            size: self.sun_size(),
            sky_scale: scale,
        }
    }

    /// The time as a clock shows it: "9:30 am".
    pub fn clock(&self) -> String {
        clock(self.tidied().time)
    }
}

/// Hours as a clock shows them: "9:30 am", "12:00 noon", "5:45 pm".
pub fn clock(time: f32) -> String {
    let minutes = (number(time, 12.0).clamp(0.0, 24.0) * 60.0).round() as i32;
    let (h, m) = (minutes / 60, minutes % 60);
    match h {
        12 if m == 0 => "12:00 noon".to_owned(),
        12 => format!("12:{m:02} pm"),
        13.. => format!("{}:{m:02} pm", h - 12),
        _ => format!("{h}:{m:02} am"),
    }
}

/// Which way `degrees` round the model is, in words: "front left".
pub fn side_words(degrees: f32) -> &'static str {
    const WORDS: [&str; 8] = ["front", "front right", "right", "back right", "behind", "back left", "left", "front left"];
    let d = number(degrees, 0.0).rem_euclid(360.0);
    WORDS[((d + 22.5) / 45.0) as usize % 8]
}

fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// CIE xyY to linear sRGB (Rec. 709 primaries, D65).
fn xyy_to_rgb(x: f32, y: f32, big_y: f32) -> [f32; 3] {
    if y <= 1e-6 || !big_y.is_finite() {
        return [0.0; 3];
    }
    let big_x = x / y * big_y;
    let big_z = (1.0 - x - y) / y * big_y;
    [
        (3.2406 * big_x - 1.5372 * big_y - 0.4986 * big_z).max(0.0),
        (-0.9689 * big_x + 1.8758 * big_y + 0.0415 * big_z).max(0.0),
        (0.0557 * big_x - 0.2040 * big_y + 1.0570 * big_z).max(0.0),
    ]
}

/// Perez's spread of the sky's brightness: `cos_theta` how far a direction
/// is from overhead, `gamma` how far from the sun (radians).
fn perez(k: &[f32; 5], cos_theta: f32, gamma: f32) -> f32 {
    let cos_gamma = gamma.cos();
    (1.0 + k[0] * (k[1] / cos_theta.max(0.01)).exp()) * (1.0 + k[2] * (k[3] * gamma).exp() + k[4] * cos_gamma * cos_gamma)
}

/// The air at one turbidity with the sun at one height: Preetham's sky.
struct Air {
    turbidity: f32,
    /// The sun's angle from overhead, radians.
    theta_s: f32,
    /// Perez's numbers for brightness and the two of colour (x, y).
    k: [[f32; 5]; 3],
    /// Overhead: brightness (kcd/m2) and colour (x, y), each over Perez's
    /// value there, so `perez * zenith` is the sky's value.
    zenith: [f32; 3],
}

impl Air {
    fn new(turbidity: f32, sun_height: f32) -> Air {
        let t = turbidity;
        let theta_s = (90.0 - sun_height).to_radians();
        let k = [
            [0.1787 * t - 1.4630, -0.3554 * t + 0.4275, -0.0227 * t + 5.3251, 0.1206 * t - 2.5771, -0.0670 * t + 0.3703],
            [-0.0193 * t - 0.2592, -0.0665 * t + 0.0008, -0.0004 * t + 0.2125, -0.0641 * t - 0.8989, -0.0033 * t + 0.0452],
            [-0.0167 * t - 0.2608, -0.0950 * t + 0.0092, -0.0079 * t + 0.2102, -0.0441 * t - 1.6537, -0.0109 * t + 0.0529],
        ];
        let chi = (4.0 / 9.0 - t / 120.0) * (std::f32::consts::PI - 2.0 * theta_s);
        let big_y = ((4.0453 * t - 4.9710) * chi.tan() - 0.2155 * t + 2.4192).max(0.05);
        let (s1, s2, s3) = (theta_s, theta_s * theta_s, theta_s * theta_s * theta_s);
        let x = t * t * (0.00166 * s3 - 0.00375 * s2 + 0.00209 * s1)
            + t * (-0.02903 * s3 + 0.06377 * s2 - 0.03202 * s1 + 0.00394)
            + (0.11693 * s3 - 0.21196 * s2 + 0.06052 * s1 + 0.25886);
        let y = t * t * (0.00275 * s3 - 0.00610 * s2 + 0.00317 * s1)
            + t * (-0.04214 * s3 + 0.08970 * s2 - 0.04153 * s1 + 0.00516)
            + (0.15346 * s3 - 0.26756 * s2 + 0.06670 * s1 + 0.26688);
        let at_zenith = |k: &[f32; 5]| perez(k, 1.0, theta_s);
        let zenith = [big_y / at_zenith(&k[0]), x / at_zenith(&k[1]), y / at_zenith(&k[2])];
        Air { turbidity: t, theta_s, k, zenith }
    }

    /// The sky's light from `d` (straight up is +y), with the sun along
    /// `sun`: linear red, green and blue in thousands of candela per square
    /// metre. Only above the horizon.
    fn sky(&self, d: Vec3, sun: Vec3) -> [f32; 3] {
        let cos_theta = d.y.max(0.0);
        let gamma = d.dot(sun).clamp(-1.0, 1.0).acos();
        let big_y = self.zenith[0] * perez(&self.k[0], cos_theta, gamma);
        let x = self.zenith[1] * perez(&self.k[1], cos_theta, gamma);
        let y = self.zenith[2] * perez(&self.k[2], cos_theta, gamma);
        xyy_to_rgb(x, y, big_y)
    }

    /// The direction toward the sun as the sky picture has it: in its middle.
    fn sun_in_picture(&self) -> Vec3 {
        let h = std::f32::consts::FRAC_PI_2 - self.theta_s;
        Vec3::new(h.cos(), h.sin(), 0.0)
    }

    /// What of the sun's light gets through the air to the ground, red,
    /// green and blue, as a share of what there is above it: Rayleigh's
    /// scattering by the air and Angstrom's by the haze, along the air mass
    /// (Kasten and Young) the light crosses.
    fn through(&self, theta_s: f32) -> [f32; 3] {
        let degrees = theta_s.to_degrees().min(89.9);
        let mass = 1.0 / (theta_s.cos() + 0.15 * (93.885 - degrees).powf(-1.253));
        let beta = 0.04608 * self.turbidity - 0.04586;
        // Wavelengths standing for red, green and blue, in micrometres.
        [0.65f32, 0.57, 0.475].map(|l| {
            let rayleigh = (-0.008735 * l.powf(-4.08) * mass).exp();
            let haze = (-beta * l.powf(-1.3) * mass).exp();
            rayleigh * haze
        })
    }

    /// The sun's light on a surface facing it, red, green and blue, in
    /// thousands of lux: white for a clear sun straight overhead, dimmer and
    /// warmer lower and in haze.
    fn sun(&self) -> [f32; 3] {
        let here = self.through(self.theta_s);
        let white = Air::new(CLEAREST, 90.0).through(0.0);
        [0, 1, 2].map(|c| SUN_OUTSIDE * luminance(white) * here[c] / white[c])
    }

    /// The light the whole sky gives level ground, red, green and blue, in
    /// thousands of lux, summed over a coarse grid.
    fn sky_on_ground(&self) -> [f32; 3] {
        const ROWS: usize = 12;
        const COLUMNS: usize = 24;
        let sun = self.sun_in_picture();
        let mut sum = [0.0f32; 3];
        for row in 0..ROWS {
            let up = (row as f32 + 0.5) / ROWS as f32 * std::f32::consts::FRAC_PI_2;
            // Each cell's share of the hemisphere times how squarely it falls on the ground.
            let weight = up.sin() * up.cos() * (std::f32::consts::FRAC_PI_2 / ROWS as f32) * (std::f32::consts::TAU / COLUMNS as f32);
            for column in 0..COLUMNS {
                let round = (column as f32 + 0.5) / COLUMNS as f32 * std::f32::consts::TAU;
                let d = Vec3::new(round.cos() * up.cos(), up.sin(), round.sin() * up.cos());
                let l = self.sky(d, sun);
                for c in 0..3 {
                    sum[c] += l[c] * weight;
                }
            }
        }
        sum
    }
}

/// The sky as an environment picture, as `load_hdri` makes one of a file:
/// `WIDTH` by `HEIGHT`, linear, its sun's place in the middle of the picture
/// (without the sun itself, which is a light of its own), the ground below
/// the horizon lit by the sun and the sky. In the app's light units at
/// Brightness 1 (the HDRI's Exposure then carries Brightness).
pub fn sky_picture(sky: &SkySettings) -> HdriImage {
    let height_deg = sky.sun_height();
    let air = Air::new(sky.turbidity(), height_deg);
    let light = sky.daylight();
    let scale = light.sky_scale;
    let sun = air.sun_in_picture();
    let on_ground = air.sky_on_ground();
    let direct = air.sun();
    let up = height_deg.to_radians().sin();
    // The ground: what falls on it from the sun and the sky, reflected evenly.
    let ground: [f32; 3] =
        [0, 1, 2].map(|c| GROUND[c] * (direct[c] * up + on_ground[c]) / std::f32::consts::PI * scale);
    // The horizon a little above level, where the ground starts to take over.
    const BLEND: f32 = 0.05;
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let mut pixels = vec![0.0f32; w * h * 4];
    pixels.par_chunks_mut(w * 4).enumerate().for_each(|(row, line)| {
        let lat = (0.5 - (row as f32 + 0.5) / h as f32) * std::f32::consts::PI;
        for x in 0..w {
            let phi = ((x as f32 + 0.5) / w as f32 - 0.5) * std::f32::consts::TAU;
            let d = Vec3::new(phi.cos() * lat.cos(), lat.sin(), phi.sin() * lat.cos());
            let colour = if lat >= BLEND {
                air.sky(d, sun).map(|c| c * scale)
            } else {
                // Just above the horizon at its lowest, fading into the ground below.
                let level = Vec3::new(phi.cos() * BLEND.cos(), BLEND.sin(), phi.sin() * BLEND.cos());
                let horizon = air.sky(level, sun).map(|c| c * scale);
                let t = ((BLEND - lat) / (2.0 * BLEND)).clamp(0.0, 1.0);
                let t = t * t * (3.0 - 2.0 * t);
                [0, 1, 2].map(|c| horizon[c] + (ground[c] - horizon[c]) * t)
            };
            let px = &mut line[x * 4..x * 4 + 4];
            for c in 0..3 {
                px[c] = if colour[c].is_finite() { colour[c].clamp(0.0, 65000.0) } else { 0.0 };
            }
            px[3] = 1.0;
        }
    });
    HdriImage { width: WIDTH, height: HEIGHT, pixels }
}

/// How dark the sun's shadow gets: all the way, as the sky fills it.
const SUN_SHADOW: f32 = 1.0;

impl Look {
    /// Whether a picture of the surroundings lights the model, as an HDRI
    /// does: the user's own HDRI, or Sun & Sky's sky standing in for it.
    pub fn environment_on(&self) -> bool {
        self.sky.on || self.hdri.active()
    }

    /// How strongly that picture lights the model from round about.
    pub fn environment_ambient(&self) -> f32 {
        if self.sky.on { 1.0 } else { self.hdri.ambient }
    }

    /// Whether its own bright parts are aimed at in Path Traced pictures
    /// (HDRI Casts Shadows). The sky is lit that way always: its bright
    /// glow round the sun then lights from there.
    pub fn environment_shadows(&self) -> bool {
        self.sky.on || self.hdri.shadows
    }

    /// Sun & Sky in place of the lights and the surroundings `uniform` has
    /// filled in already: the sun first (the viewport's shadow map is drawn
    /// for it), the user's own lights after it if asked, and the sky picture
    /// as the HDRI (the renderer puts it in, render/sky.rs).
    pub(super) fn sky_uniform(&self, u: &mut LookUniform, f: &Frame) {
        let sky = self.sky.tidied();
        let day = sky.daylight();
        let brightness = self.brightness.clamp(0.0, MAX_BRIGHTNESS);
        // My Lights beside the sun: as `own_uniform` lays them out, one
        // place further on (the last of eight left out).
        let mut others = 0;
        if sky.with_my_lights && self.own.lit().first().is_some() {
            self.own_uniform(u, f);
            others = (u.light_params[0] as usize).min(MAX_LIGHTS - 1);
            for i in (0..others).rev() {
                u.light_dir[i + 1] = u.light_dir[i];
                u.light_color[i + 1] = u.light_color[i];
                u.light_pos[i + 1] = u.light_pos[i];
                u.light_side[i + 1] = u.light_side[i];
                u.light_up[i + 1] = u.light_up[i];
                u.spot[i + 1] = u.spot[i];
            }
            for i in others + 1..MAX_LIGHTS {
                (u.light_dir[i], u.light_color[i]) = ([0.0; 4], [0.0; 4]);
                (u.light_pos[i], u.light_side[i], u.light_up[i]) = ([0.0; 4], [0.0; 4], [0.0; 4]);
            }
        } else {
            u.light_dir = Zeroable::zeroed();
            u.light_color = Zeroable::zeroed();
            u.light_pos = Zeroable::zeroed();
            u.light_side = Zeroable::zeroed();
            u.light_up = Zeroable::zeroed();
            u.spot = Zeroable::zeroed();
        }
        let d = day.toward;
        let sun_tan = (day.size.to_radians() * 0.5).tan();
        u.light_dir[0] = [d.x, d.y, d.z, sun_tan];
        u.light_color[0] = [day.colour[0] * brightness, day.colour[1] * brightness, day.colour[2] * brightness, 0.0];
        u.spot[0] = [0.0; 4];
        // A light far away: no softbox.
        (u.light_pos[0], u.light_side[0], u.light_up[0]) = ([0.0; 4], [0.0; 4], [0.0; 4]);
        u.light_params[0] = (1 + others) as f32;
        u.light_params[1] = if self.shadows { 1.0 } else { 0.0 };
        u.light_params[2] = SUN_SHADOW;

        // The one shadow map, for the sun.
        let floor = self.floor.on.then_some(f.scene_min.y);
        let fit = ShadowFit::around(d, f.scene_min, f.scene_max, floor);
        u.shadow_view_proj = fit.view_proj().to_cols_array_2d();
        let size = f.shadow_size.max(1) as f32;
        let texel = fit.side / size;
        u.shadow_params = [1.0 / size, 0.1 * texel * 2.5, 0.5 * texel * 2.5, 0.0];
        u.shadow_soft = [fit.side, fit.depth, sun_tan, 1.0];

        // The sky as the surroundings: light from round about and what the
        // model reflects (the nine ambient terms the renderer works out of
        // the picture), and the backdrop if it shows.
        u.env_params[0] = 1.0;
        u.env_params[1] = 1.0;
        let backdrop = if sky.behind {
            2.0
        } else if f.gradient_background {
            1.0
        } else {
            0.0
        };
        u.bg_params[0] = backdrop;
        u.bg_params[1] = sky.turn();
        u.bg_params[2] = brightness;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame {
        Frame {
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
        }
    }

    fn at(time: f32, haze: f32) -> SkySettings {
        SkySettings { on: true, time, haze, ..SkySettings::default() }
    }

    /// The texel of a sky picture in direction `d` of the world, turned as
    /// the shaders turn it (`hdri_uv`).
    fn seen(picture: &HdriImage, d: Vec3, turn: f32) -> [f32; 3] {
        let (s, c) = turn.sin_cos();
        let p = Vec3::new(c * d.x - s * d.z, d.y, s * d.x + c * d.z);
        let u = p.z.atan2(p.x) / std::f32::consts::TAU + 0.5;
        let v = 0.5 - p.y.clamp(-1.0, 1.0).asin() / std::f32::consts::PI;
        let x = ((u * picture.width as f32) as usize).min(picture.width as usize - 1);
        let y = ((v * picture.height as f32) as usize).min(picture.height as usize - 1);
        let i = (y * picture.width as usize + x) * 4;
        [picture.pixels[i], picture.pixels[i + 1], picture.pixels[i + 2]]
    }

    #[test]
    fn off_it_changes_nothing_and_a_scene_from_before_opens_with_it_off() {
        let look = Look::default();
        assert!(!look.sky.on);
        // A Look as an older version wrote it: no `sky` at all.
        let mut json = serde_json::to_value(&look).unwrap();
        assert!(json.as_object_mut().unwrap().remove("sky").is_some());
        let old: Look = crate::io::read_over(&Look::default(), &json).unwrap();
        assert_eq!(old.sky, SkySettings::default());
        assert_eq!(bytemuck::bytes_of(&old.uniform(&frame())), bytemuck::bytes_of(&look.uniform(&frame())));
        // Set but off: as if it were not there.
        let mut set = Look::default();
        set.sky = SkySettings { on: false, time: 17.0, haze: 0.9, direction: 120.0, ..SkySettings::default() };
        assert_eq!(bytemuck::bytes_of(&set.uniform(&frame())), bytemuck::bytes_of(&look.uniform(&frame())));
        assert!(!set.environment_on());
        // And saved on, it comes back as it was.
        set.sky.on = true;
        let back: Look = crate::io::read_over(&Look::default(), &serde_json::to_value(&set).unwrap()).unwrap();
        assert_eq!(back.sky, set.sky);
    }

    #[test]
    fn the_sun_climbs_to_midday_and_sinks_again_and_is_warmer_and_dimmer_low() {
        let noon = at(12.0, 0.15);
        assert!((noon.sun_height() - HIGHEST).abs() < 1e-3);
        assert!((at(SUNRISE, 0.15).sun_height() - LOWEST).abs() < 1e-3);
        assert!((at(9.0, 0.15).sun_height() - at(15.0, 0.15).sun_height()).abs() < 1e-3, "morning and afternoon alike");
        let mut last = 0.0;
        for time in [6.0, 7.0, 8.0, 10.0, 12.0] {
            let h = at(time, 0.15).sun_height();
            assert!(h > last, "{time}");
            last = h;
        }
        let high = Air::new(3.0, 60.0).sun();
        let low = Air::new(3.0, 8.0).sun();
        assert!(low[1] < high[1] * 0.6, "dimmer low: {low:?} {high:?}");
        assert!(low[0] / low[2] > high[0] / high[2] * 1.3, "redder low: {low:?} {high:?}");
        // A clear sun overhead is white.
        let top = Air::new(CLEAREST, 90.0).sun();
        assert!((top[0] - top[2]).abs() < 1e-3 * top[1] && (top[0] - top[1]).abs() < 1e-3 * top[1], "{top:?}");
        // The picture follows the dimming part of the way: a low sun is
        // still darker on the ground, but less so.
        let (morning, midday) = (at(7.0, 0.15).daylight(), noon.daylight());
        assert!(morning.colour[1] < midday.colour[1]);
        assert!(morning.sky_scale > midday.sky_scale);
    }

    #[test]
    fn the_sky_is_blue_overhead_paler_low_and_warm_by_a_low_sun() {
        let sky = at(12.0, 0.1);
        let picture = sky_picture(&sky);
        let turn = sky.turn();
        let sun = sky.toward();
        let opposite = Vec3::new(-sun.x, 0.0, -sun.z).normalize();
        let overhead = seen(&picture, Vec3::Y, turn);
        let low = seen(&picture, (opposite + Vec3::Y * 0.08).normalize(), turn);
        let blue = |c: [f32; 3]| c[2] / c[0].max(1e-6);
        assert!(blue(overhead) > 1.2, "blue overhead: {overhead:?}");
        assert!(blue(low) < blue(overhead), "paler low: {low:?} {overhead:?}");
        // Near a low sun the sky is warmer than across from it.
        let evening = at(17.5, 0.2);
        let picture = sky_picture(&evening);
        let sun = evening.toward();
        let flat = Vec3::new(sun.x, 0.0, sun.z).normalize();
        let by_sun = seen(&picture, (flat + Vec3::Y * 0.05).normalize(), evening.turn());
        let away = seen(&picture, (-flat + Vec3::Y * 0.05).normalize(), evening.turn());
        assert!(blue(by_sun) < blue(away), "warm by the sun: {by_sun:?} against {away:?}");
        assert!(luminance(by_sun) > luminance(away));
        // Hazier is paler overhead.
        let hazy = sky_picture(&at(12.0, 1.0));
        assert!(blue(seen(&hazy, Vec3::Y, turn)) < blue(overhead));
    }

    #[test]
    fn the_sky_has_no_sun_in_it_so_the_sun_is_not_counted_twice() {
        for (time, haze) in [(12.0, 0.0), (8.0, 0.15), (17.0, 0.6)] {
            let sky = at(time, haze);
            let picture = sky_picture(&sky);
            let right_at = seen(&picture, sky.toward(), sky.turn());
            let lum: Vec<f32> = picture.pixels.chunks(4).map(|p| luminance([p[0], p[1], p[2]])).collect();
            let brightest = lum.iter().cloned().fold(0.0, f32::max);
            // Where the sun stands the sky glows, but nothing like the sun:
            // its light there is a small part of the sun's on the model.
            let sun = luminance(sky.daylight().colour) * std::f32::consts::PI;
            let disc = (sky.sun_size().to_radians() * 0.5).powi(2) * std::f32::consts::PI;
            assert!(luminance(right_at) * disc < sun * 0.05, "{time} {haze}: {right_at:?}");
            assert!(brightest.is_finite(), "{time} {haze}: {brightest}");
            assert!(picture.pixels.iter().all(|v| v.is_finite() && *v >= 0.0));
        }
    }

    #[test]
    fn the_sun_is_the_first_light_and_the_sky_is_turned_to_it() {
        let mut look = Look::default();
        look.sky = SkySettings { on: true, direction: 70.0, time: 10.0, ..SkySettings::default() };
        let u = look.uniform(&frame());
        let toward = look.sky.toward();
        assert!(Vec3::from_slice(&u.light_dir[0][..3]).abs_diff_eq(toward, 1e-5));
        assert!(toward.x > 0.5 && toward.y > 0.5, "from the right and high: {toward}");
        assert_eq!(u.light_params[0], 1.0, "the sun alone");
        assert_eq!(u.light_dir[1], [0.0; 4]);
        assert_eq!(u.light_pos[0][3], 0.0, "a light far away, not a softbox");
        assert_eq!((u.env_params[0], u.bg_params[0]), (1.0, 2.0), "the sky lights and shows behind");
        // The picture's sun (its middle) lands where the sun is.
        let (s, c) = u.bg_params[1].sin_cos();
        let p = Vec3::new(c * toward.x - s * toward.z, toward.y, s * toward.x + c * toward.z);
        assert!(p.z.abs() < 1e-5 && p.x > 0.0, "{p}");
        // The viewport's shadow map looks along the sun.
        let mut back = Look::default();
        back.sky = look.sky.clone();
        back.sky.with_my_lights = true;
        assert_eq!(back.uniform(&frame()).shadow_view_proj, u.shadow_view_proj, "no lights of the user's: the same");
        // Behind off: the plain backdrop as before.
        look.sky.behind = false;
        assert_eq!(look.uniform(&frame()).bg_params[0], 0.0);
    }

    #[test]
    fn haze_softens_the_suns_shadow_and_brightness_dims_sun_and_sky_together() {
        let mut look = Look::default();
        look.sky = at(11.0, 0.0);
        let clear = look.uniform(&frame());
        look.sky.haze = 1.0;
        let hazy = look.uniform(&frame());
        assert!(hazy.light_dir[0][3] > clear.light_dir[0][3] * 5.0);
        assert_eq!(hazy.shadow_soft[2], hazy.light_dir[0][3], "the viewport's shadow too");
        assert!(clear.light_dir[0][3] < 0.006, "a clear sun is half a degree across");
        look.brightness = 0.5;
        let dim = look.uniform(&frame());
        assert!((dim.light_color[0][1] - hazy.light_color[0][1] * 0.5).abs() < 1e-6);
        assert!((dim.bg_params[2] - hazy.bg_params[2] * 0.5).abs() < 1e-6);
    }

    #[test]
    fn my_lights_can_shine_beside_the_sun() {
        let mut look = Look::default();
        look.use_own_lights(true);
        look.use_own_lights(false);
        look.sky = at(9.0, 0.15);
        let alone = look.uniform(&frame());
        look.sky.with_my_lights = true;
        let with = look.uniform(&frame());
        assert_eq!(with.light_params[0], 4.0, "the sun and the three lights");
        assert_eq!(with.light_dir[0], alone.light_dir[0]);
        assert_eq!(with.shadow_view_proj, alone.shadow_view_proj, "the sun still casts the viewport's shadow");
        assert!(Vec3::from_slice(&with.light_dir[1][..3]).abs_diff_eq(look.own_direction(0).unwrap(), 1e-5));
        // Eight of the user's: the sun and the first seven.
        while look.add_own_light().is_ok() {}
        let full = look.uniform(&frame());
        assert_eq!(full.light_params[0], MAX_LIGHTS as f32);
        // Every light off: the sun alone.
        for light in &mut look.own.lights {
            light.on = false;
        }
        assert_eq!(look.uniform(&frame()).light_params[0], 1.0);
    }

    #[test]
    fn numbers_that_are_not_numbers_do_not_reach_the_shaders() {
        let mut look = Look::default();
        look.sky = SkySettings { on: true, time: f32::NAN, direction: f32::INFINITY, haze: -3.0, ..SkySettings::default() };
        let u = look.uniform(&frame());
        assert!(bytemuck::cast_slice::<LookUniform, f32>(&[u]).iter().all(|v| v.is_finite()));
        let tidy = look.sky.tidied();
        assert_eq!((tidy.time, tidy.direction, tidy.haze), (9.0, -40.0, 0.0));
        look.sky.time = 30.0;
        assert_eq!(look.sky.tidied().time, SUNSET);
    }

    #[test]
    fn the_clock_and_the_sides_read_as_a_person_says_them() {
        assert_eq!(clock(9.0), "9:00 am");
        assert_eq!(clock(6.5), "6:30 am");
        assert_eq!(clock(12.0), "12:00 noon");
        assert_eq!(clock(12.25), "12:15 pm");
        assert_eq!(clock(17.75), "5:45 pm");
        assert_eq!(side_words(-40.0), "front left");
        assert_eq!(side_words(0.0), "front");
        assert_eq!(side_words(90.0), "right");
        assert_eq!(side_words(180.0), "behind");
        assert_eq!(side_words(-170.0), "behind");
    }
}
