//! The look of the viewport, ported from the Unity app: the surface finishes
//! (lure plastic, aged metal, clay, wood), the glow layer, the lighting
//! presets, the HDRI environment and the post effects, plus the block of
//! shader inputs they turn into each frame.
//!
//! Colours here are written as they are in the Unity presets (sRGB) and are
//! converted to linear when the shader inputs are built. Sizes in the finish
//! presets are fractions of the model's size, measured when a preset is
//! picked, so a finish looks the same on a small sphere and a large import.

use std::path::PathBuf;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

pub type Rgb = [f32; 3];

/// Lights the user places, in place of a preset's.
pub mod lights;
/// Sun & Sky: daylight, with no picture to load.
pub mod sky;

fn lin1(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn linear(c: Rgb) -> Rgb {
    [lin1(c[0]), lin1(c[1]), lin1(c[2])]
}

fn rgba(c: Rgb, a: f32) -> [f32; 4] {
    let c = linear(c);
    [c[0], c[1], c[2], a]
}

// ---- lighting presets ------------------------------------------------------

/// One light of a preset, the way a photographer would describe it. Azimuth
/// is measured from the viewer: 0 is straight from the camera, +90 from
/// screen-right, 180 from behind the subject. Elevation is degrees above the
/// horizon.
#[derive(Clone, Copy)]
pub struct PresetLight {
    pub azimuth: f32,
    pub elevation: f32,
    pub color: Rgb,
    pub intensity: f32,
}

const fn light(azimuth: f32, elevation: f32, r: f32, g: f32, b: f32, intensity: f32) -> PresetLight {
    PresetLight { azimuth, elevation, color: [r, g, b], intensity }
}

/// A complete lighting look: key, fill and rim (3-point), plus kicker and top
/// (5-point), and the sky / equator / ground ambient they sit in.
pub struct LightingPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub lights: [PresetLight; 5],
    pub ambient_sky: Rgb,
    pub ambient_equator: Rgb,
    pub ambient_ground: Rgb,
    /// How dark the key light's shadow gets.
    pub shadow_strength: f32,
    /// Strength of the environment reflection.
    pub reflection: f32,
    /// How wide the key light looks from the subject, in degrees: a small
    /// hard source casts crisp shadows, a big softbox soft ones. The shadow
    /// is crisp where it meets what casts it and softens with distance.
    pub light_size: f32,
    /// Each light's softbox as the preset shapes it, in degrees across and
    /// up as seen from the subject (key, fill, rim, kicker, top); none for
    /// the usual shapes from `light_size` (`softbox`). Long thin ones are
    /// strip lights: on metal they show as clean lines along the form.
    pub boxes: Option<[(f32, f32); 5]>,
}

pub const LIGHTING: [LightingPreset; 12] = [
    LightingPreset {
        id: "studio",
        name: "Studio",
        description: "Balanced neutral studio light - the all-round default for judging form.",
        lights: [
            light(-40.0, 40.0, 1.00, 0.97, 0.92, 1.56),
            light(50.0, 10.0, 0.86, 0.91, 1.00, 0.4),
            light(150.0, 35.0, 1.00, 1.00, 1.00, 1.08),
            light(-140.0, 5.0, 1.00, 0.97, 0.92, 0.54),
            light(0.0, 85.0, 1.00, 1.00, 1.00, 0.3),
        ],
        ambient_sky: [0.42, 0.44, 0.48],
        ambient_equator: [0.30, 0.30, 0.31],
        ambient_ground: [0.16, 0.15, 0.14],
        shadow_strength: 0.75,
        reflection: 0.6,
        light_size: 6.0,
        boxes: None,
    },
    LightingPreset {
        id: "softclay",
        name: "Soft Clay",
        description: "Low contrast and soft shadows - easy on the eyes for long detailing sessions.",
        lights: [
            light(-30.0, 45.0, 1.00, 0.98, 0.95, 1.14),
            light(60.0, 20.0, 0.95, 0.97, 1.00, 0.66),
            light(170.0, 40.0, 1.00, 1.00, 1.00, 0.6),
            light(-120.0, 10.0, 1.00, 0.98, 0.95, 0.36),
            light(0.0, 85.0, 1.00, 1.00, 1.00, 0.42),
        ],
        ambient_sky: [0.42, 0.43, 0.45],
        ambient_equator: [0.33, 0.33, 0.34],
        ambient_ground: [0.21, 0.20, 0.19],
        shadow_strength: 0.35,
        reflection: 0.4,
        light_size: 14.0,
        boxes: None,
    },
    LightingPreset {
        id: "highkey",
        name: "High Key",
        description: "Bright, airy and nearly shadowless - clean product-shot presentation.",
        lights: [
            light(-25.0, 35.0, 1.00, 1.00, 1.00, 1.32),
            light(45.0, 5.0, 1.00, 1.00, 1.00, 0.7),
            light(180.0, 30.0, 1.00, 1.00, 1.00, 1.32),
            light(-130.0, 0.0, 1.00, 1.00, 1.00, 0.72),
            light(0.0, 80.0, 1.00, 1.00, 1.00, 0.6),
        ],
        ambient_sky: [0.58, 0.59, 0.61],
        ambient_equator: [0.48, 0.48, 0.49],
        ambient_ground: [0.36, 0.35, 0.34],
        shadow_strength: 0.25,
        reflection: 0.8,
        light_size: 16.0,
        boxes: None,
    },
    LightingPreset {
        id: "vibrant",
        name: "Vibrant",
        description: "Saturated complementary colours - warm key, blue fill, magenta and teal edges.",
        lights: [
            light(-45.0, 35.0, 1.00, 0.82, 0.55, 1.56),
            light(55.0, 5.0, 0.30, 0.55, 1.00, 0.84),
            light(145.0, 25.0, 1.00, 0.25, 0.65, 1.8),
            light(-140.0, 0.0, 0.15, 0.95, 0.85, 1.32),
            light(0.0, 80.0, 0.75, 0.55, 1.00, 0.48),
        ],
        ambient_sky: [0.35, 0.30, 0.50],
        ambient_equator: [0.25, 0.22, 0.32],
        ambient_ground: [0.15, 0.10, 0.15],
        shadow_strength: 0.7,
        reflection: 0.7,
        light_size: 6.0,
        boxes: None,
    },
    LightingPreset {
        id: "cinematic",
        name: "Cinematic",
        description: "Teal and orange film look - warm key against cool rim and shadows.",
        lights: [
            light(-50.0, 30.0, 1.00, 0.72, 0.42, 1.68),
            light(60.0, 0.0, 0.25, 0.60, 0.70, 0.42),
            light(160.0, 25.0, 0.35, 0.85, 1.00, 1.56),
            light(-135.0, 5.0, 0.30, 0.75, 0.85, 0.84),
            light(0.0, 80.0, 0.90, 0.80, 0.70, 0.18),
        ],
        ambient_sky: [0.18, 0.26, 0.30],
        ambient_equator: [0.12, 0.16, 0.18],
        ambient_ground: [0.06, 0.06, 0.06],
        shadow_strength: 0.9,
        reflection: 0.5,
        light_size: 4.0,
        boxes: None,
    },
    LightingPreset {
        id: "golden",
        name: "Golden Hour",
        description: "Low warm sun raking across the form, with a cool sky fill.",
        lights: [
            light(-70.0, 12.0, 1.00, 0.62, 0.30, 1.8),
            light(60.0, 25.0, 0.45, 0.50, 0.85, 0.48),
            light(140.0, 15.0, 1.00, 0.78, 0.45, 1.44),
            light(-150.0, 5.0, 1.00, 0.55, 0.35, 0.72),
            light(0.0, 80.0, 0.55, 0.60, 0.95, 0.3),
        ],
        ambient_sky: [0.40, 0.42, 0.62],
        ambient_equator: [0.35, 0.27, 0.30],
        ambient_ground: [0.18, 0.12, 0.08],
        shadow_strength: 0.85,
        reflection: 0.6,
        light_size: 3.0,
        boxes: None,
    },
    LightingPreset {
        id: "moody",
        name: "Moody",
        description: "Cool low-key light - deep shadows, a bright blue rim, very little fill.",
        lights: [
            light(-60.0, 45.0, 0.85, 0.90, 1.00, 1.56),
            light(60.0, 0.0, 0.35, 0.45, 0.70, 0.11),
            light(155.0, 30.0, 0.55, 0.75, 1.00, 1.44),
            light(-140.0, 0.0, 0.45, 0.55, 0.85, 0.48),
            light(0.0, 85.0, 0.70, 0.80, 1.00, 0.15),
        ],
        ambient_sky: [0.10, 0.12, 0.18],
        ambient_equator: [0.05, 0.06, 0.08],
        ambient_ground: [0.02, 0.02, 0.02],
        shadow_strength: 1.0,
        reflection: 0.25,
        light_size: 5.0,
        boxes: None,
    },
    LightingPreset {
        id: "dramatic",
        name: "Dramatic",
        description: "Hard side key and a hot rim out of near-black - chiaroscuro.",
        lights: [
            light(-85.0, 30.0, 1.00, 0.95, 0.88, 2.04),
            light(80.0, 10.0, 0.80, 0.85, 1.00, 0.05),
            light(165.0, 35.0, 1.00, 1.00, 1.00, 1.8),
            light(-150.0, 0.0, 1.00, 0.90, 0.80, 0.6),
            light(0.0, 85.0, 1.00, 1.00, 1.00, 0.12),
        ],
        ambient_sky: [0.06, 0.06, 0.07],
        ambient_equator: [0.03, 0.03, 0.03],
        ambient_ground: [0.01, 0.01, 0.01],
        shadow_strength: 1.0,
        reflection: 0.2,
        light_size: 2.0,
        boxes: None,
    },
    LightingPreset {
        id: "strip_studio",
        name: "Strip Studio",
        description: "Tall strip lights either side in a dark studio - clean lines of light down metal and glossy forms.",
        lights: [
            light(-55.0, 15.0, 1.00, 0.97, 0.93, 1.5),
            light(65.0, 10.0, 0.93, 0.96, 1.00, 0.55),
            light(170.0, 35.0, 1.00, 1.00, 1.00, 1.2),
            light(-135.0, 5.0, 1.00, 0.97, 0.93, 0.8),
            light(0.0, 80.0, 1.00, 1.00, 1.00, 0.25),
        ],
        ambient_sky: [0.025, 0.025, 0.03],
        ambient_equator: [0.012, 0.012, 0.012],
        ambient_ground: [0.004, 0.004, 0.004],
        shadow_strength: 0.9,
        reflection: 0.08,
        light_size: 8.0,
        boxes: Some([(9.0, 75.0), (7.0, 75.0), (70.0, 7.0), (6.0, 70.0), (80.0, 10.0)]),
    },
    LightingPreset {
        id: "rim_strips",
        name: "Rim Strips",
        description: "Two strip lights behind the model draw bright edges round a dark form - silhouettes and spines.",
        lights: [
            light(-125.0, 12.0, 1.00, 0.98, 0.95, 1.7),
            light(125.0, 12.0, 0.95, 0.97, 1.00, 1.6),
            light(180.0, 45.0, 1.00, 1.00, 1.00, 0.7),
            light(-30.0, 20.0, 1.00, 0.97, 0.93, 0.22),
            light(0.0, 85.0, 1.00, 1.00, 1.00, 0.1),
        ],
        ambient_sky: [0.015, 0.015, 0.02],
        ambient_equator: [0.008, 0.008, 0.008],
        ambient_ground: [0.003, 0.003, 0.003],
        shadow_strength: 1.0,
        reflection: 0.05,
        light_size: 8.0,
        boxes: Some([(8.0, 80.0), (8.0, 80.0), (60.0, 8.0), (10.0, 60.0), (60.0, 10.0)]),
    },
    LightingPreset {
        id: "neon_strips",
        name: "Neon Strips",
        description: "A teal strip on one side and a magenta one on the other, out of the dark - sci-fi and biomechanical.",
        lights: [
            light(-100.0, 10.0, 0.20, 0.90, 1.00, 1.6),
            light(100.0, 10.0, 1.00, 0.25, 0.70, 1.4),
            light(180.0, 40.0, 0.90, 0.90, 1.00, 0.6),
            light(-20.0, 15.0, 0.30, 0.85, 1.00, 0.2),
            light(0.0, 85.0, 0.80, 0.80, 1.00, 0.1),
        ],
        ambient_sky: [0.02, 0.015, 0.035],
        ambient_equator: [0.01, 0.008, 0.015],
        ambient_ground: [0.004, 0.003, 0.006],
        shadow_strength: 1.0,
        reflection: 0.06,
        light_size: 8.0,
        boxes: Some([(8.0, 80.0), (8.0, 80.0), (60.0, 8.0), (8.0, 60.0), (60.0, 10.0)]),
    },
    LightingPreset {
        id: "top_bar",
        name: "Top Bar",
        description: "A long bar of light above and in front, as in a car studio - a bright line along every top edge.",
        lights: [
            light(0.0, 55.0, 1.00, 0.98, 0.95, 1.6),
            light(0.0, -15.0, 0.95, 0.97, 1.00, 0.25),
            light(180.0, 20.0, 1.00, 1.00, 1.00, 1.0),
            light(-90.0, 5.0, 1.00, 0.98, 0.95, 0.45),
            light(0.0, 88.0, 1.00, 1.00, 1.00, 0.2),
        ],
        ambient_sky: [0.025, 0.025, 0.03],
        ambient_equator: [0.012, 0.012, 0.012],
        ambient_ground: [0.004, 0.004, 0.004],
        shadow_strength: 0.9,
        reflection: 0.08,
        light_size: 8.0,
        boxes: Some([(90.0, 10.0), (80.0, 8.0), (80.0, 6.0), (6.0, 60.0), (60.0, 12.0)]),
    },
];

pub const MAX_BRIGHTNESS: f32 = 2.0;

// ---- finish presets --------------------------------------------------------

/// One soft-plastic lure colourway: the plastic at its thinnest and thickest
/// and the glitter cast into it.
pub struct LurePreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub thin: Rgb,
    pub thick: Rgb,
    /// Thickness over which thin colour gives way to thick.
    pub depth: f32,
    pub transmission: f32,
    /// Glitter colours; the fourth number is each colour's share of the flakes.
    pub flakes: [[f32; 4]; 3],
    pub flake_density: f32,
    pub flake_size: f32,
    /// 0 = hexagonal glitter, 1 = square.
    pub flake_shape: f32,
    pub micro: Rgb,
    pub micro_density: f32,
    pub micro_size: f32,
}

/// Tilt of flakes away from the skin.
const FLAKE_TILT: f32 = 0.35;

pub const LURES: [LurePreset; 6] = [
    LurePreset {
        id: "black_blue_flake",
        name: "Black & Blue Flake",
        description: "Smoky black plastic packed with bright blue hex glitter.",
        thin: [0.13, 0.15, 0.22],
        thick: [0.035, 0.04, 0.055],
        depth: 0.05,
        transmission: 0.35,
        flakes: [[0.16, 0.52, 1.00, 0.6], [0.06, 0.32, 0.95, 0.4], [0.0, 0.0, 0.0, 0.0]],
        flake_density: 0.55,
        flake_size: 0.014,
        flake_shape: 0.0,
        micro: [0.10, 0.42, 0.95],
        micro_density: 0.3,
        micro_size: 0.0045,
    },
    LurePreset {
        id: "pumpkin_flake",
        name: "Pumpkin Flake",
        description: "Green pumpkin: olive body, amber claws, green and purple glitter.",
        thin: [0.80, 0.60, 0.16],
        thick: [0.33, 0.30, 0.14],
        depth: 0.05,
        transmission: 0.9,
        flakes: [[0.45, 0.95, 0.30, 0.55], [0.55, 0.25, 0.95, 0.30], [0.95, 0.30, 0.55, 0.15]],
        flake_density: 0.5,
        flake_size: 0.012,
        flake_shape: 0.0,
        micro: [0.95, 0.82, 0.50],
        micro_density: 0.15,
        micro_size: 0.004,
    },
    LurePreset {
        id: "blue_flake",
        name: "Blue Flake",
        description: "Translucent purple-blue plastic with teal glitter.",
        thin: [0.52, 0.52, 1.00],
        thick: [0.20, 0.10, 0.64],
        depth: 0.07,
        transmission: 1.0,
        flakes: [[0.10, 0.85, 0.75, 0.7], [0.05, 0.55, 0.50, 0.3], [0.0, 0.0, 0.0, 0.0]],
        flake_density: 0.55,
        flake_size: 0.012,
        flake_shape: 0.0,
        micro: [0.08, 0.06, 0.30],
        micro_density: 0.2,
        micro_size: 0.004,
    },
    LurePreset {
        id: "amber_flake",
        name: "Amber Flake",
        description: "Amber plastic with black square flake and fine red pepper.",
        thin: [0.88, 0.74, 0.22],
        thick: [0.28, 0.24, 0.10],
        depth: 0.05,
        transmission: 0.9,
        flakes: [[0.02, 0.02, 0.02, 1.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0]],
        flake_density: 0.4,
        flake_size: 0.013,
        flake_shape: 1.0,
        micro: [0.85, 0.16, 0.08],
        micro_density: 0.35,
        micro_size: 0.0035,
    },
    LurePreset {
        id: "watermelon_red_flake",
        name: "Watermelon Red Flake",
        description: "Pale translucent watermelon green with red and black flake.",
        thin: [0.68, 0.82, 0.52],
        thick: [0.36, 0.49, 0.27],
        depth: 0.07,
        transmission: 1.0,
        flakes: [[0.95, 0.35, 0.35, 0.6], [0.03, 0.04, 0.03, 0.4], [0.0, 0.0, 0.0, 0.0]],
        flake_density: 0.35,
        flake_size: 0.013,
        flake_shape: 0.5,
        micro: [0.12, 0.20, 0.10],
        micro_density: 0.08,
        micro_size: 0.004,
    },
    LurePreset {
        id: "red_flake",
        name: "Red Flake",
        description: "Red plastisol with gold, black and silver flake.",
        thin: [0.95, 0.28, 0.20],
        thick: [0.50, 0.05, 0.06],
        depth: 0.06,
        transmission: 0.9,
        flakes: [[1.00, 0.80, 0.30, 0.45], [0.03, 0.03, 0.03, 0.30], [0.85, 0.87, 0.92, 0.25]],
        flake_density: 0.5,
        flake_size: 0.012,
        flake_shape: 0.0,
        micro: [0.30, 0.02, 0.03],
        micro_density: 0.25,
        micro_size: 0.004,
    },
];

/// One aged-metal finish: a bare metal, a coat over it that gathers in
/// recesses and wears off raised edges, and a dark wash in the deepest ones.
pub struct MetalPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub metal: Rgb,
    pub metal_smoothness: f32,
    pub metal_metallic: f32,
    pub coat_a: Rgb,
    pub coat_b: Rgb,
    pub coat_metallic: f32,
    pub coat_smoothness: f32,
    pub wash_color: Rgb,
    pub wash: f32,
    pub coverage: f32,
    pub edge_wear: f32,
    pub patch_size: f32,
    pub patch_contrast: f32,
    pub patchiness: f32,
    pub follows_recesses: f32,
    pub grain: f32,
    pub grain_size: f32,
    pub patch_breakup: f32,
    pub sparkle: f32,
    pub undulation: f32,
    pub undulation_size: f32,
    /// The fine detail over all of that (`finish_metal`'s detail volume),
    /// each 0 for none: how far the coat is a crust that chips off whole (1)
    /// and not a film that thins out evenly (0), scratches in the bare metal
    /// and through the coat, smudges that dull the metal's shine, pits and
    /// blooms in the coat, and runs where the coat has washed down the piece.
    pub chipping: f32,
    pub scratches: f32,
    pub smudges: f32,
    pub pitting: f32,
    pub runs: f32,
}

pub const METALS: [MetalPreset; 8] = [
    MetalPreset {
        id: "rust",
        name: "Rust",
        description: "Ochre-orange rust over dark iron, worn back to grey metal on the high points.",
        metal: [0.40, 0.41, 0.44],
        metal_smoothness: 0.42,
        metal_metallic: 0.8,
        coat_a: [0.70, 0.44, 0.14],
        coat_b: [0.38, 0.18, 0.06],
        coat_metallic: 0.0,
        coat_smoothness: 0.15,
        wash_color: [0.10, 0.055, 0.03],
        wash: 0.65,
        coverage: 0.62,
        edge_wear: 0.9,
        patch_size: 0.09,
        patch_contrast: 4.0,
        patchiness: 1.0,
        follows_recesses: 0.5,
        grain: 0.55,
        grain_size: 0.004,
        patch_breakup: 0.0,
        sparkle: 0.0,
        undulation: 0.0,
        undulation_size: 0.2,
        chipping: 1.0,
        scratches: 0.3,
        smudges: 0.5,
        pitting: 1.0,
        runs: 0.6,
    },
    MetalPreset {
        id: "patina",
        name: "Patina",
        description: "Antique bronze: dark brown metal with soft blue-green verdigris settled in the folds, rubbed back to gold on the raised edges.",
        metal: [0.50, 0.42, 0.26],
        metal_smoothness: 0.45,
        metal_metallic: 0.85,
        coat_a: [0.12, 0.115, 0.095],
        coat_b: [0.24, 0.29, 0.28],
        coat_metallic: 0.2,
        coat_smoothness: 0.3,
        wash_color: [0.04, 0.035, 0.03],
        wash: 0.4,
        coverage: 0.92,
        edge_wear: 0.4,
        patch_size: 0.05,
        patch_contrast: 2.5,
        patchiness: 0.7,
        follows_recesses: 0.7,
        grain: 0.25,
        grain_size: 0.005,
        patch_breakup: 0.0,
        sparkle: 0.0,
        undulation: 0.0,
        undulation_size: 0.2,
        chipping: 0.6,
        scratches: 0.4,
        smudges: 0.6,
        pitting: 0.5,
        runs: 0.5,
    },
    MetalPreset {
        id: "red_wash",
        name: "Red Wash",
        description: "Deep oxblood red with a black wash in the recesses and a coppery sheen on the highs.",
        metal: [0.74, 0.30, 0.20],
        metal_smoothness: 0.6,
        metal_metallic: 0.6,
        coat_a: [0.40, 0.07, 0.045],
        coat_b: [0.26, 0.045, 0.03],
        coat_metallic: 0.35,
        coat_smoothness: 0.55,
        wash_color: [0.03, 0.015, 0.012],
        wash: 0.9,
        coverage: 0.9,
        edge_wear: 0.55,
        patch_size: 0.1,
        patch_contrast: 2.0,
        patchiness: 0.5,
        follows_recesses: 0.8,
        grain: 0.1,
        grain_size: 0.004,
        patch_breakup: 0.0,
        sparkle: 0.0,
        undulation: 0.0,
        undulation_size: 0.2,
        chipping: 0.5,
        scratches: 0.5,
        smudges: 0.6,
        pitting: 0.2,
        runs: 0.0,
    },
    MetalPreset {
        id: "antique_silver",
        name: "Antique Silver",
        description: "Blackened base with bright silver dry-brushed onto every raised detail.",
        metal: [0.86, 0.86, 0.88],
        metal_smoothness: 0.55,
        metal_metallic: 1.0,
        coat_a: [0.06, 0.06, 0.065],
        coat_b: [0.035, 0.035, 0.04],
        coat_metallic: 0.6,
        coat_smoothness: 0.45,
        wash_color: [0.015, 0.015, 0.018],
        wash: 0.9,
        coverage: 0.5,
        edge_wear: 1.2,
        patch_size: 0.08,
        patch_contrast: 2.0,
        patchiness: 0.25,
        follows_recesses: 2.0,
        grain: 0.05,
        grain_size: 0.004,
        patch_breakup: 0.0,
        sparkle: 0.0,
        undulation: 0.0,
        undulation_size: 0.2,
        chipping: 0.35,
        scratches: 0.8,
        smudges: 0.7,
        pitting: 0.2,
        runs: 0.0,
    },
    MetalPreset {
        id: "antique_gold",
        name: "Antique Gold",
        description: "Polished brass-gold with black worked into the recesses.",
        metal: [0.86, 0.65, 0.30],
        metal_smoothness: 0.6,
        metal_metallic: 1.0,
        coat_a: [0.08, 0.06, 0.035],
        coat_b: [0.04, 0.03, 0.02],
        coat_metallic: 0.5,
        coat_smoothness: 0.5,
        wash_color: [0.02, 0.015, 0.01],
        wash: 0.9,
        coverage: 0.25,
        edge_wear: 1.0,
        patch_size: 0.08,
        patch_contrast: 2.0,
        patchiness: 0.2,
        follows_recesses: 2.0,
        grain: 0.05,
        grain_size: 0.004,
        patch_breakup: 0.0,
        sparkle: 0.0,
        undulation: 0.0,
        undulation_size: 0.2,
        chipping: 0.25,
        scratches: 0.8,
        smudges: 0.7,
        pitting: 0.2,
        runs: 0.0,
    },
    MetalPreset {
        id: "worn_steel",
        name: "Worn Steel",
        description: "Dark gunmetal steel, glossy but hand-worn: dull etched blotches, fine sparkle and a hammered ripple in the reflections.",
        metal: [0.39, 0.385, 0.39],
        metal_smoothness: 0.69,
        metal_metallic: 1.0,
        coat_a: [0.34, 0.335, 0.34],
        coat_b: [0.29, 0.285, 0.29],
        coat_metallic: 0.75,
        coat_smoothness: 0.55,
        wash_color: [0.07, 0.068, 0.07],
        wash: 0.35,
        coverage: 0.2,
        edge_wear: 0.5,
        patch_size: 0.045,
        patch_contrast: 2.0,
        patchiness: 1.0,
        follows_recesses: 0.3,
        grain: 0.3,
        grain_size: 0.0025,
        patch_breakup: 1.0,
        sparkle: 0.4,
        undulation: 0.3,
        undulation_size: 0.18,
        chipping: 0.6,
        scratches: 1.0,
        smudges: 0.8,
        pitting: 0.3,
        runs: 0.0,
    },
    MetalPreset {
        id: "gothic_pewter",
        name: "Gothic Pewter",
        description: "Dark cast pewter: cool blue-slate across the forms, warm polished silver on the crests, black in the deep carving.",
        metal: [0.60, 0.56, 0.50],
        metal_smoothness: 0.62,
        metal_metallic: 0.95,
        coat_a: [0.30, 0.345, 0.37],
        coat_b: [0.16, 0.185, 0.205],
        coat_metallic: 0.65,
        coat_smoothness: 0.5,
        wash_color: [0.02, 0.022, 0.026],
        wash: 0.9,
        coverage: 0.9,
        edge_wear: 1.1,
        patch_size: 0.1,
        patch_contrast: 1.5,
        patchiness: 0.15,
        follows_recesses: 1.4,
        grain: 0.15,
        grain_size: 0.002,
        patch_breakup: 0.0,
        sparkle: 0.15,
        undulation: 0.0,
        undulation_size: 0.2,
        chipping: 0.3,
        scratches: 0.6,
        smudges: 0.7,
        pitting: 0.4,
        runs: 0.0,
    },
    MetalPreset {
        id: "verdigris",
        name: "Verdigris",
        description: "Garden-statue bronze: an even sea-green patina over everything, deep green in the carving, warm bronze rubbed through on the crests.",
        metal: [0.55, 0.36, 0.14],
        metal_smoothness: 0.55,
        metal_metallic: 0.9,
        coat_a: [0.07, 0.15, 0.095],
        coat_b: [0.15, 0.29, 0.19],
        coat_metallic: 0.0,
        coat_smoothness: 0.4,
        wash_color: [0.012, 0.025, 0.016],
        wash: 0.75,
        coverage: 0.93,
        edge_wear: 0.9,
        patch_size: 0.12,
        patch_contrast: 1.5,
        patchiness: 0.35,
        follows_recesses: 1.0,
        grain: 0.2,
        grain_size: 0.003,
        patch_breakup: 0.0,
        sparkle: 0.0,
        undulation: 0.0,
        undulation_size: 0.2,
        chipping: 0.7,
        scratches: 0.3,
        smudges: 0.5,
        pitting: 0.6,
        runs: 1.0,
    },
];

/// One sculptor's-clay look: a satin body, a wet highlight on top, tinted
/// light bleeding past the shadow line and a richer colour in the recesses.
pub struct ClayPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub color: Rgb,
    pub recess_color: Rgb,
    pub recess_depth: f32,
    pub scatter_color: Rgb,
    pub subsurface: f32,
    pub smoothness: f32,
    pub wetness: f32,
    pub wet_sharpness: f32,
    pub ridge_burnish: f32,
    pub mottle: f32,
    pub mottle_size: f32,
    pub grain: f32,
    pub grain_size: f32,
    /// What the hands and tools left (`finish_clay`'s detail volume), each 0
    /// for none: smears where the clay was rubbed darker and shinier, the lumps
    /// of a surface modelled by hand, the pale grooves of a rake or a scraper,
    /// and pinholes in the body.
    pub smears: f32,
    pub lumps: f32,
    pub rake: f32,
    pub pinholes: f32,
}

pub const CLAYS: [ClayPreset; 5] = [
    ClayPreset {
        id: "grey_plasteline",
        name: "Grey Plasteline",
        description: "Mid-grey oil clay with a wet, greasy shine that catches every tool stroke.",
        color: [0.40, 0.40, 0.39],
        recess_color: [0.13, 0.13, 0.13],
        recess_depth: 0.85,
        scatter_color: [0.55, 0.50, 0.46],
        subsurface: 0.25,
        smoothness: 0.5,
        wetness: 1.0,
        wet_sharpness: 350.0,
        ridge_burnish: 0.35,
        mottle: 0.04,
        mottle_size: 0.12,
        grain: 0.25,
        grain_size: 0.0015,
        smears: 1.0,
        lumps: 0.7,
        rake: 0.5,
        pinholes: 0.25,
    },
    ClayPreset {
        id: "charcoal",
        name: "Charcoal Clay",
        description: "Near-black clay: dark satin body, bright wet glints on the forms, lighter where it's worked.",
        color: [0.14, 0.14, 0.145],
        recess_color: [0.035, 0.035, 0.038],
        recess_depth: 0.7,
        scatter_color: [0.25, 0.24, 0.24],
        subsurface: 0.15,
        smoothness: 0.52,
        wetness: 1.2,
        wet_sharpness: 260.0,
        ridge_burnish: 0.5,
        mottle: 0.1,
        mottle_size: 0.1,
        grain: 0.4,
        grain_size: 0.0015,
        smears: 1.0,
        lumps: 0.7,
        rake: 0.8,
        pinholes: 0.3,
    },
    ClayPreset {
        id: "warm_grey",
        name: "Warm Grey",
        description: "Soft taupe-grey clay, low shine, deep shadows in every fold.",
        color: [0.36, 0.34, 0.31],
        recess_color: [0.09, 0.08, 0.07],
        recess_depth: 1.0,
        scatter_color: [0.60, 0.45, 0.35],
        subsurface: 0.3,
        smoothness: 0.38,
        wetness: 0.4,
        wet_sharpness: 200.0,
        ridge_burnish: 0.3,
        mottle: 0.06,
        mottle_size: 0.12,
        grain: 0.4,
        grain_size: 0.0015,
        smears: 0.8,
        lumps: 0.9,
        rake: 0.7,
        pinholes: 0.5,
    },
    ClayPreset {
        id: "terracotta",
        name: "Terracotta",
        description: "Orange-brown modelling clay (Chavant-style) with a satin sheen and a warm glow at the shadow edge.",
        color: [0.55, 0.28, 0.16],
        recess_color: [0.25, 0.09, 0.045],
        recess_depth: 0.75,
        scatter_color: [0.85, 0.32, 0.16],
        subsurface: 0.55,
        smoothness: 0.42,
        wetness: 0.45,
        wet_sharpness: 220.0,
        ridge_burnish: 0.3,
        mottle: 0.07,
        mottle_size: 0.12,
        grain: 0.35,
        grain_size: 0.0015,
        smears: 0.8,
        lumps: 0.8,
        rake: 0.6,
        pinholes: 0.5,
    },
    ClayPreset {
        id: "red_oil",
        name: "Red Oil Clay",
        description: "Deep red-brown oil clay, waxy and warm, with rich dark-red recesses.",
        color: [0.44, 0.20, 0.12],
        recess_color: [0.18, 0.055, 0.03],
        recess_depth: 0.8,
        scatter_color: [0.80, 0.28, 0.14],
        subsurface: 0.5,
        smoothness: 0.48,
        wetness: 0.35,
        wet_sharpness: 180.0,
        ridge_burnish: 0.35,
        mottle: 0.06,
        mottle_size: 0.12,
        grain: 0.3,
        grain_size: 0.0015,
        smears: 0.9,
        lumps: 0.7,
        rake: 0.5,
        pinholes: 0.3,
    },
];

/// One carved-wood look: growth rings and fibre streaks around a log axis, a
/// dark patina in the recesses, worn edges and a dull wax sheen.
pub struct WoodPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub early: Rgb,
    pub late: Rgb,
    pub worn: Rgb,
    pub recess: Rgb,
    pub scatter: Rgb,
    pub subsurface: f32,
    pub ring_size: f32,
    pub ring_contrast: f32,
    pub latewood: f32,
    pub wobble: f32,
    pub figure_size: f32,
    pub streaks: f32,
    pub streak_size: f32,
    pub pores: f32,
    pub end_grain: f32,
    pub patina: f32,
    pub edge_wear: f32,
    pub smoothness: f32,
    pub wax: f32,
    pub wax_sharpness: f32,
    pub checks: f32,
    /// The fine detail over all of that (`finish_wood`'s detail volume), each
    /// 0 for none. In the wood itself: how much its colour drifts from year
    /// to year and in long streaks down the log, and how open the grain is
    /// (fibres standing proud, pores sunk). And what age did to the finish:
    /// scuffs through it to paler wood, dark specks, and wax polished unevenly.
    pub figure: f32,
    pub open_grain: f32,
    pub scuffs: f32,
    pub specks: f32,
    pub polish: f32,
}

pub const WOODS: [WoodPreset; 6] = [
    WoodPreset {
        id: "antique_fruitwood",
        name: "Antique Fruitwood",
        description: "Old waxed carving: warm red-brown, near-black grime in the recesses, edges rubbed back to glowing orange, a dull shine and the odd seasoning crack.",
        early: [0.36, 0.16, 0.07],
        late: [0.25, 0.10, 0.042],
        worn: [0.76, 0.38, 0.14],
        recess: [0.04, 0.018, 0.008],
        scatter: [0.85, 0.35, 0.12],
        subsurface: 0.2,
        ring_size: 0.012,
        ring_contrast: 0.4,
        latewood: 0.3,
        wobble: 1.4,
        figure_size: 0.25,
        streaks: 0.35,
        streak_size: 0.0012,
        pores: 0.0,
        end_grain: 0.3,
        patina: 1.0,
        edge_wear: 1.2,
        smoothness: 0.45,
        wax: 0.25,
        wax_sharpness: 30.0,
        checks: 0.3,
        figure: 0.8,
        open_grain: 0.5,
        scuffs: 0.8,
        specks: 0.8,
        polish: 1.0,
    },
    WoodPreset {
        id: "walnut",
        name: "Black Walnut",
        description: "Deep chocolate walnut with strong wavy figure and a soft oiled sheen.",
        early: [0.30, 0.18, 0.10],
        late: [0.17, 0.09, 0.05],
        worn: [0.50, 0.30, 0.16],
        recess: [0.04, 0.025, 0.015],
        scatter: [0.60, 0.30, 0.15],
        subsurface: 0.15,
        ring_size: 0.018,
        ring_contrast: 0.8,
        latewood: 0.35,
        wobble: 1.2,
        figure_size: 0.3,
        streaks: 0.5,
        streak_size: 0.0015,
        pores: 0.3,
        end_grain: 0.3,
        patina: 0.8,
        edge_wear: 0.8,
        smoothness: 0.45,
        wax: 0.22,
        wax_sharpness: 35.0,
        checks: 0.0,
        figure: 1.0,
        open_grain: 0.6,
        scuffs: 0.4,
        specks: 0.3,
        polish: 0.7,
    },
    WoodPreset {
        id: "oak",
        name: "Golden Oak",
        description: "Honey-coloured oak: bold rings, open pores, a matte oiled finish.",
        early: [0.62, 0.42, 0.22],
        late: [0.45, 0.28, 0.13],
        worn: [0.75, 0.55, 0.32],
        recess: [0.12, 0.07, 0.035],
        scatter: [0.80, 0.50, 0.25],
        subsurface: 0.15,
        ring_size: 0.025,
        ring_contrast: 0.9,
        latewood: 0.4,
        wobble: 1.0,
        figure_size: 0.3,
        streaks: 0.5,
        streak_size: 0.002,
        pores: 1.0,
        end_grain: 0.35,
        patina: 0.7,
        edge_wear: 0.6,
        smoothness: 0.4,
        wax: 0.2,
        wax_sharpness: 30.0,
        checks: 0.15,
        figure: 0.9,
        open_grain: 1.0,
        scuffs: 0.4,
        specks: 0.3,
        polish: 0.6,
    },
    WoodPreset {
        id: "mahogany",
        name: "Mahogany",
        description: "Red-brown mahogany, fine and even, with a French-polished glow.",
        early: [0.42, 0.14, 0.08],
        late: [0.30, 0.09, 0.05],
        worn: [0.65, 0.25, 0.12],
        recess: [0.07, 0.02, 0.012],
        scatter: [0.80, 0.20, 0.10],
        subsurface: 0.35,
        ring_size: 0.02,
        ring_contrast: 0.35,
        latewood: 0.35,
        wobble: 0.6,
        figure_size: 0.3,
        streaks: 0.5,
        streak_size: 0.0015,
        pores: 0.25,
        end_grain: 0.3,
        patina: 0.8,
        edge_wear: 0.7,
        smoothness: 0.6,
        wax: 0.4,
        wax_sharpness: 70.0,
        checks: 0.0,
        figure: 0.7,
        open_grain: 0.3,
        scuffs: 0.5,
        specks: 0.2,
        polish: 0.8,
    },
    WoodPreset {
        id: "limewood",
        name: "Limewood",
        description: "Pale, close-grained limewood (linden) - the classic carver's wood - left nearly bare.",
        early: [0.78, 0.66, 0.48],
        late: [0.72, 0.58, 0.40],
        worn: [0.86, 0.74, 0.55],
        recess: [0.35, 0.25, 0.15],
        scatter: [0.90, 0.70, 0.45],
        subsurface: 0.3,
        ring_size: 0.02,
        ring_contrast: 0.35,
        latewood: 0.3,
        wobble: 0.6,
        figure_size: 0.3,
        streaks: 0.2,
        streak_size: 0.0012,
        pores: 0.0,
        end_grain: 0.25,
        patina: 0.6,
        edge_wear: 0.4,
        smoothness: 0.3,
        wax: 0.1,
        wax_sharpness: 25.0,
        checks: 0.0,
        figure: 0.5,
        open_grain: 0.4,
        scuffs: 0.3,
        specks: 0.2,
        polish: 0.4,
    },
    WoodPreset {
        id: "ebonized",
        name: "Ebonized",
        description: "Blackened wood, waxed to a dull gleam, with warm brown showing through on the worn edges.",
        early: [0.07, 0.05, 0.04],
        late: [0.04, 0.03, 0.025],
        worn: [0.28, 0.15, 0.07],
        recess: [0.015, 0.012, 0.01],
        scatter: [0.30, 0.12, 0.05],
        subsurface: 0.05,
        ring_size: 0.02,
        ring_contrast: 0.5,
        latewood: 0.3,
        wobble: 0.8,
        figure_size: 0.3,
        streaks: 0.3,
        streak_size: 0.0015,
        pores: 0.2,
        end_grain: 0.2,
        patina: 0.6,
        edge_wear: 1.0,
        smoothness: 0.52,
        wax: 0.35,
        wax_sharpness: 45.0,
        checks: 0.0,
        figure: 0.6,
        open_grain: 0.6,
        scuffs: 0.9,
        specks: 0.4,
        polish: 0.9,
    },
];

/// One cast-resin look, for seeing a print or a casting as a buyer will: a
/// glossy surface that reflects at a glance and lets the world through head
/// on, bent by the resin and tinted by as much of it as the view crosses.
pub struct ResinPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// The colour light takes on through `depth` of resin.
    pub color: Rgb,
    /// How much resin, as a fraction of the model's size, gives that colour.
    pub depth: f32,
    /// Milkiness: how much of the light scatters inside instead of passing
    /// through (0 water-clear, 1 opaque).
    pub haze: f32,
    pub smoothness: f32,
    /// Light from behind glowing through.
    pub transmission: f32,
    /// A satin, acid-etched surface (0 polished, 1 fully frosted): what is
    /// behind blurs, light glows through softly from all round, and light
    /// coming in at the front lights the thin parts up in the glass's colour.
    pub frost: f32,
}

pub const RESINS: [ResinPreset; 10] = [
    ResinPreset {
        id: "clear",
        name: "Clear",
        description: "Water-clear casting resin: all reflections and the world seen through it.",
        color: [0.96, 0.98, 1.0],
        depth: 0.6,
        haze: 0.02,
        smoothness: 0.97,
        transmission: 1.0,
        frost: 0.0,
    },
    ResinPreset {
        id: "smoky",
        name: "Smoky",
        description: "Smoky grey resin: dark where it is thick, see-through at the edges.",
        color: [0.42, 0.40, 0.38],
        depth: 0.15,
        haze: 0.05,
        smoothness: 0.95,
        transmission: 0.8,
        frost: 0.0,
    },
    ResinPreset {
        id: "amber",
        name: "Amber",
        description: "Warm amber, golden at the edges and deep honey in the thick parts.",
        color: [1.0, 0.62, 0.18],
        depth: 0.25,
        haze: 0.04,
        smoothness: 0.96,
        transmission: 1.0,
        frost: 0.0,
    },
    ResinPreset {
        id: "ruby",
        name: "Ruby",
        description: "Deep transparent red.",
        color: [0.9, 0.06, 0.14],
        depth: 0.2,
        haze: 0.03,
        smoothness: 0.97,
        transmission: 1.0,
        frost: 0.0,
    },
    ResinPreset {
        id: "emerald",
        name: "Emerald",
        description: "Transparent green.",
        color: [0.12, 0.78, 0.38],
        depth: 0.2,
        haze: 0.03,
        smoothness: 0.97,
        transmission: 1.0,
        frost: 0.0,
    },
    ResinPreset {
        id: "sapphire",
        name: "Sapphire",
        description: "Transparent blue.",
        color: [0.12, 0.32, 0.95],
        depth: 0.2,
        haze: 0.03,
        smoothness: 0.97,
        transmission: 1.0,
        frost: 0.0,
    },
    ResinPreset {
        id: "frosted",
        name: "Frosted",
        description: "Milky translucent white, like a frosted print: light glows through it softly.",
        color: [0.95, 0.96, 1.0],
        depth: 0.4,
        haze: 0.55,
        smoothness: 0.6,
        transmission: 1.0,
        frost: 0.0,
    },
    ResinPreset {
        id: "frosted_emerald",
        name: "Frosted Emerald",
        description: "Satin-frosted green glass, as Art Deco perfume bottles were pressed: thin edges and fine cuts glow bright green, the thick parts go deep and dark.",
        color: [0.02, 0.42, 0.12],
        depth: 0.2,
        haze: 0.06,
        smoothness: 0.5,
        transmission: 1.0,
        frost: 0.85,
    },
    ResinPreset {
        id: "jade_glass",
        name: "Jade Glass",
        description: "Milky green glass like jade or malachite: light glows into it but you cannot see through.",
        color: [0.16, 0.66, 0.36],
        depth: 0.18,
        haze: 0.55,
        smoothness: 0.62,
        transmission: 0.8,
        frost: 0.5,
    },
    ResinPreset {
        id: "frosted_cobalt",
        name: "Frosted Cobalt",
        description: "Satin-frosted deep blue glass: bright blue where it is thin, nearly black where it is thick.",
        color: [0.05, 0.15, 0.62],
        depth: 0.2,
        haze: 0.06,
        smoothness: 0.5,
        transmission: 1.0,
        frost: 0.85,
    },
];

/// One glow look: an emissive layer over whatever shades the surface. The
/// pattern number is what the shader switches on.
pub struct GlowPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// 0 neon, 1 aura, 2 lava, 3 veins, 4 forge, 5 hologram, 6 spots, 7 inner light, 8 seams.
    pub pattern: u32,
    pub hot: Rgb,
    pub cool: Rgb,
    pub intensity: f32,
    pub coverage: f32,
    pub rim: f32,
    pub pattern_size: f32,
    pub speed: f32,
    pub pulse: f32,
    pub pulse_rate: f32,
    pub dim: f32,
}

pub const GLOWS: [GlowPreset; 9] = [
    GlowPreset {
        id: "lava",
        name: "Lava Cracks",
        description: "Dark cooled crust split by glowing molten cracks, with lava welling up in the recesses. The plates slowly shift.",
        pattern: 2,
        hot: [1.0, 0.85, 0.35],
        cool: [1.0, 0.18, 0.02],
        intensity: 4.0,
        coverage: 0.5,
        rim: 0.0,
        pattern_size: 0.12,
        speed: 1.0,
        pulse: 0.0,
        pulse_rate: 0.4,
        dim: 0.8,
    },
    GlowPreset {
        id: "neon",
        name: "Neon",
        description: "The whole model lit up like a neon tube - a pale hot core where it faces you, saturated colour at the edges.",
        pattern: 0,
        hot: [1.0, 0.78, 0.95],
        cool: [1.0, 0.1, 0.6],
        intensity: 2.5,
        coverage: 1.0,
        rim: 0.0,
        pattern_size: 0.2,
        speed: 1.0,
        pulse: 0.0,
        pulse_rate: 0.5,
        dim: 0.6,
    },
    GlowPreset {
        id: "aura",
        name: "Spirit Aura",
        description: "A cold glow hugging the silhouette, breathing slowly - ghosts, force fields, magic.",
        pattern: 1,
        hot: [0.75, 1.0, 1.0],
        cool: [0.1, 0.55, 1.0],
        intensity: 3.0,
        coverage: 0.5,
        rim: 0.0,
        pattern_size: 0.2,
        speed: 1.0,
        pulse: 0.25,
        pulse_rate: 0.3,
        dim: 0.3,
    },
    GlowPreset {
        id: "veins",
        name: "Energy Veins",
        description: "Branching lines of electric light crawling across the surface.",
        pattern: 3,
        hot: [0.85, 0.95, 1.0],
        cool: [0.25, 0.4, 1.0],
        intensity: 4.0,
        coverage: 0.4,
        rim: 0.15,
        pattern_size: 0.25,
        speed: 1.0,
        pulse: 0.0,
        pulse_rate: 0.5,
        dim: 0.5,
    },
    GlowPreset {
        id: "forge",
        name: "Forge Heat",
        description: "Metal fresh from the forge: raised forms and thin edges glow yellow-hot, cooling to dull red down the sides.",
        pattern: 4,
        hot: [1.0, 0.8, 0.35],
        cool: [0.8, 0.08, 0.01],
        intensity: 3.0,
        coverage: 0.5,
        rim: 0.0,
        pattern_size: 0.3,
        speed: 0.5,
        pulse: 0.0,
        pulse_rate: 0.5,
        dim: 0.5,
    },
    GlowPreset {
        id: "hologram",
        name: "Hologram",
        description: "A flickering projection: bright rim, scanlines rolling up the model, the body nearly see-through dark.",
        pattern: 5,
        hot: [0.6, 1.0, 0.95],
        cool: [0.0, 0.75, 0.9],
        intensity: 2.0,
        coverage: 0.4,
        rim: 0.0,
        pattern_size: 0.02,
        speed: 1.0,
        pulse: 0.0,
        pulse_rate: 0.5,
        dim: 0.9,
    },
    GlowPreset {
        id: "bio",
        name: "Bioluminescent",
        description: "Soft glowing spots scattered over the skin, each pulsing on its own - deep-sea creature.",
        pattern: 6,
        hot: [0.7, 1.0, 0.85],
        cool: [0.05, 0.9, 0.6],
        intensity: 3.0,
        coverage: 0.5,
        rim: 0.2,
        pattern_size: 0.06,
        speed: 1.0,
        pulse: 0.0,
        pulse_rate: 0.5,
        dim: 0.4,
    },
    GlowPreset {
        id: "inner",
        name: "Inner Light",
        description: "Golden light from inside the model, shining out through every crease and recess.",
        pattern: 7,
        hot: [1.0, 0.95, 0.7],
        cool: [1.0, 0.55, 0.1],
        intensity: 3.0,
        coverage: 0.5,
        rim: 0.0,
        pattern_size: 0.2,
        speed: 1.0,
        pulse: 0.0,
        pulse_rate: 0.5,
        dim: 0.3,
    },
    GlowPreset {
        id: "seams",
        name: "Power Seams",
        description: "Narrow luminous channels in folds and segmented bands around the model. Use Coverage for width and Pattern Size for spacing.",
        pattern: 8,
        hot: [0.36, 1.0, 0.98],
        cool: [0.01, 0.36, 0.85],
        intensity: 3.2,
        coverage: 0.5,
        rim: 0.0,
        pattern_size: 0.115,
        speed: 0.0,
        pulse: 0.0,
        pulse_rate: 0.6,
        dim: 0.0,
    },
];

// ---- settings --------------------------------------------------------------

/// The surface finish that replaces plain base-colour shading. At most one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Finish {
    None,
    LurePlastic,
    Metal,
    Clay,
    Wood,
    Resin,
}

impl Finish {
    pub const ALL: [Finish; 6] =
        [Finish::None, Finish::LurePlastic, Finish::Metal, Finish::Clay, Finish::Wood, Finish::Resin];

    pub fn name(self) -> &'static str {
        match self {
            Finish::None => "None",
            Finish::LurePlastic => "Lure Plastic",
            Finish::Metal => "Metal",
            Finish::Clay => "Clay",
            Finish::Wood => "Wood",
            Finish::Resin => "Resin",
        }
    }
}

/// The tone curve that brings the scene's light into what a screen shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Tonemap {
    None,
    /// The Unity pipeline's neutral curve.
    Neutral,
    Aces,
    /// Khronos PBR Neutral: colours as they are up to near white, only the
    /// brightest rolled off, so a product's colours come out true. The curve
    /// new scenes start with.
    PbrNeutral,
    /// Troy Sobotka's AgX: a filmic roll-off that keeps bright saturated
    /// colours from turning flat and garish.
    Agx,
    /// Preserve midtones and spread intense reflections over a longer shoulder.
    SoftHdr,
}

impl Tonemap {
    /// As the choice in the Backdrop & Effects card shows them, in its order.
    pub const ALL: [Tonemap; 6] =
        [Tonemap::PbrNeutral, Tonemap::SoftHdr, Tonemap::Agx, Tonemap::Aces, Tonemap::Neutral, Tonemap::None];

    pub fn label(self) -> &'static str {
        match self {
            Tonemap::PbrNeutral => "PBR Neutral",
            Tonemap::Agx => "AgX",
            Tonemap::SoftHdr => "Soft HDR",
            Tonemap::Aces => "ACES",
            Tonemap::Neutral => "Neutral",
            Tonemap::None => "None",
        }
    }

    /// The number the post shader switches on (`post.grade.x`).
    pub fn shader_index(self) -> f32 {
        match self {
            Tonemap::None => 0.0,
            Tonemap::Neutral => 1.0,
            Tonemap::Aces => 2.0,
            Tonemap::PbrNeutral => 3.0,
            Tonemap::Agx => 4.0,
            Tonemap::SoftHdr => 5.0,
        }
    }
}

// The sliders below are adjustments on top of whichever preset is picked
// (1 = as the preset has it), so switching preset keeps the user's taste.
// `reference` is the model size the preset's fractions are measured against,
// frozen when a preset is picked so the pattern does not crawl while
// sculpting; 0 means "measure it".

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct LureSettings {
    #[serde(with = "crate::io::preset::lure")]
    pub preset: usize,
    pub flake_size: f32,
    pub flake_amount: f32,
    pub sparkle: f32,
    pub translucency: f32,
    pub gloss: f32,
    pub reference: f32,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct MetalSettings {
    #[serde(with = "crate::io::preset::metal")]
    pub preset: usize,
    pub exposure: f32,
    pub edge_wear: f32,
    #[serde(default)]
    pub burnish: f32,
    #[serde(default)]
    pub grime: f32,
    #[serde(default)]
    pub oxidation: f32,
    #[serde(default)]
    pub heat_tint: f32,
    pub wash: f32,
    pub detail: f32,
    pub pattern_size: f32,
    pub gloss: f32,
    pub seed: f32,
    pub reference: f32,
    /// How weathered the surface is: how much of the preset's fine detail
    /// shows (scratches, smudges, pits, chipped edges, runs). 0 none, 1 as
    /// the preset has it.
    #[serde(default = "one")]
    pub weathering: f32,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct ClaySettings {
    #[serde(with = "crate::io::preset::clay")]
    pub preset: usize,
    pub gloss: f32,
    pub wetness: f32,
    pub subsurface: f32,
    pub recess: f32,
    pub detail: f32,
    pub grain: f32,
    pub reference: f32,
    /// How worked the clay looks: how much of the preset's marks show (smears,
    /// lumps, tool marks, pinholes). 0 none, 1 as the preset has them.
    #[serde(default = "one")]
    pub tool_marks: f32,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct WoodSettings {
    #[serde(with = "crate::io::preset::wood")]
    pub preset: usize,
    /// 0 vertical, 1 left-right, 2 front-back: the log the model was carved from.
    pub axis: usize,
    pub grain: f32,
    pub grain_scale: f32,
    pub edge_wear: f32,
    pub patina: f32,
    pub detail: f32,
    pub sheen: f32,
    pub cracks: f32,
    pub seed: f32,
    pub reference: f32,
    /// How weathered the finish is: how much of the preset's scuffs, specks
    /// and uneven polish show. 0 none, 1 as the preset has them.
    #[serde(default = "one")]
    pub weathering: f32,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ResinSettings {
    #[serde(with = "crate::io::preset::resin")]
    pub preset: usize,
    /// How see-through it is: more lets light further in before its colour
    /// takes over.
    pub clarity: f32,
    pub haze: f32,
    pub gloss: f32,
    /// The preset's frost (see `ResinPreset::frost`) at 1; below, polished
    /// toward none at 0; above, frosted toward fully at 2.
    pub frost: f32,
    pub reference: f32,
}

impl Default for ResinSettings {
    fn default() -> Self {
        Self { preset: 0, clarity: 1.0, haze: 1.0, gloss: 1.0, frost: 1.0, reference: 0.0 }
    }
}

/// The most Cast Light there is (`Look::glow_cast`). A glow that looks
/// right on screen gives off little light: glowing eyes only light a dark
/// face plainly from about 10.
pub const GLOW_CAST_MOST: f32 = 20.0;

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct GlowSettings {
    pub on: bool,
    #[serde(with = "crate::io::preset::glow")]
    pub preset: usize,
    pub intensity: f32,
    pub coverage: f32,
    pub rim: f32,
    pub pattern_size: f32,
    pub speed: f32,
    pub pulse: f32,
    pub dim: f32,
    pub hue_shift: f32,
    pub reference: f32,
    /// The glow's own colour in place of the preset's (Glow Colour): off,
    /// the preset's two colours with Hue Shift, as before there was one.
    /// Scenes and materials saved before it load with it off.
    #[serde(default)]
    pub colour_on: bool,
    /// That colour, as the colour box writes it (not linear light).
    #[serde(default = "glow_colour")]
    pub colour: Rgb,
}

/// The Glow Colour a glow starts with: deep molten red.
pub fn glow_colour() -> Rgb {
    [0.85, 0.08, 0.02]
}

/// The floor under the model: the backdrop itself, catching the key light's
/// shadow and the shading where the model meets it, and if glossy a soft
/// reflection of the model. It sits under the lowest point of what is shown
/// and fades out into the backdrop all round, so it has no edge.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FloorSettings {
    pub on: bool,
    /// How dark the model's shadow on it gets (0..1).
    pub shadow: f32,
    /// How strongly it reflects the model (0 for not at all).
    pub reflection: f32,
    /// Use visible GGX microfacets for a path-traced reflection.
    pub ggx: bool,
    /// How blurred that reflection is: 0 a mirror, 1 a satin.
    pub roughness: f32,
}

impl Default for FloorSettings {
    fn default() -> Self {
        Self { on: false, shadow: 0.85, reflection: 0.0, roughness: 0.3, ggx: false }
    }
}

/// Colour grading by a .cube look-up table (render/lut.rs). The table itself
/// is not in the scene file, only where it was, like the HDRI.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LutSettings {
    pub path: Option<PathBuf>,
    /// How much of the table's grading shows (0 none, 1 all).
    pub strength: f32,
    /// Set once a table is loaded (the renderer holds it).
    #[serde(skip)]
    pub loaded: bool,
    #[serde(skip)]
    pub status: String,
    #[serde(skip)]
    pub failed: bool,
}

impl Default for LutSettings {
    fn default() -> Self {
        Self { path: None, strength: 1.0, loaded: false, status: "No colour table loaded.".into(), failed: false }
    }
}

/// Image-based lighting from an equirectangular picture.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct HdriSettings {
    pub enabled: bool,
    /// Set once a picture is loaded (the renderer holds the pixels).
    #[serde(skip)]
    pub loaded: bool,
    pub path: Option<PathBuf>,
    #[serde(skip)]
    pub status: String,
    #[serde(skip)]
    pub failed: bool,
    /// Degrees of yaw, 0-360: turns the light around the sculpt.
    pub rotation: f32,
    pub exposure: f32,
    pub ambient: f32,
    pub reflection: f32,
    /// HDRI Casts Shadows: in Path Traced renders the picture's own lights
    /// (a sun, a window, studio panels) are aimed at from every surface, so
    /// they light the model from where they are and cast their shadows
    /// (render/envpick.rs). Off, the picture lights matte surfaces as an
    /// even glow, as the viewport shows it.
    #[serde(default = "yes")]
    pub shadows: bool,
    /// Where the loaded picture's brightest light is, as a direction in the
    /// picture before it is turned (`brightest_direction`).
    #[serde(skip)]
    pub brightest: Option<Vec3>,
    /// A side of the view the brightest light was asked to shine from, for
    /// the next frame to turn the picture to (`settle_aim`): it needs the
    /// camera.
    #[serde(skip)]
    pub aim: Option<LightSide>,
}

impl HdriSettings {
    /// True only when a picture is both loaded and switched on.
    pub fn active(&self) -> bool {
        self.enabled && self.loaded
    }

    /// Turns the picture so its brightest light shines from `side` of a
    /// view looking along `forward` with `right` to its right, if one was
    /// asked for and the picture's brightest light is known. Only its
    /// heading follows: a sun high in the picture stays high.
    pub fn settle_aim(&mut self, forward: Vec3, right: Vec3) {
        let (Some(side), Some(bright)) = (self.aim, self.brightest) else {
            return;
        };
        self.aim = None;
        let toward = side.toward(forward, right);
        if toward.x.abs() + toward.z.abs() < 1e-6 || bright.x.abs() + bright.z.abs() < 1e-6 {
            return;
        }
        // The picture shows world heading h at its own heading h + turn
        // (`hdri_uv` in the shaders).
        let turn = bright.z.atan2(bright.x) - toward.z.atan2(toward.x);
        self.rotation = turn.to_degrees().rem_euclid(360.0);
    }
}

/// A side of the view an HDRI's brightest light can be turned to shine from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LightSide {
    Left,
    Front,
    Right,
    Back,
}

impl LightSide {
    pub const ALL: [LightSide; 4] = [LightSide::Left, LightSide::Front, LightSide::Right, LightSide::Back];

    pub fn name(self) -> &'static str {
        match self {
            LightSide::Left => "Left",
            LightSide::Front => "Front",
            LightSide::Right => "Right",
            LightSide::Back => "Back",
        }
    }

    /// The word the agent commands and `--look` use.
    pub fn key(self) -> &'static str {
        match self {
            LightSide::Left => "left",
            LightSide::Front => "front",
            LightSide::Right => "right",
            LightSide::Back => "back",
        }
    }

    pub fn from_key(word: &str) -> Option<LightSide> {
        LightSide::ALL.into_iter().find(|s| s.key() == word)
    }

    /// From the model toward the light, level: Front from behind the eye,
    /// lighting the side seen; Back from behind the model, a rim light.
    fn toward(self, forward: Vec3, right: Vec3) -> Vec3 {
        let level = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        match self {
            LightSide::Left => level(-right),
            LightSide::Front => level(-forward),
            LightSide::Right => level(right),
            LightSide::Back => level(forward),
        }
    }
}

/// The direction of an environment picture's brightest light, before it is
/// turned: the brightest patch of it, each patch weighted by how much of the
/// sky it covers (the rows near the poles cover little), and the patches
/// blurred with their neighbours so one hot pixel does not win over a sun.
pub fn brightest_direction(image: &HdriImage) -> Option<Vec3> {
    const WIDE: usize = 64;
    const HIGH: usize = 32;
    let (w, h) = (image.width as usize, image.height as usize);
    if w == 0 || h == 0 || image.pixels.len() < w * h * 4 {
        return None;
    }
    let mut cells = vec![0.0f64; WIDE * HIGH];
    for y in 0..h {
        let row = (y * HIGH / h).min(HIGH - 1);
        let latitude = (0.5 - (y as f64 + 0.5) / h as f64) * std::f64::consts::PI;
        let area = latitude.cos();
        for x in 0..w {
            let p = &image.pixels[(y * w + x) * 4..][..3];
            let light = 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64;
            if light.is_finite() {
                cells[row * WIDE + (x * WIDE / w).min(WIDE - 1)] += light.max(0.0) * area;
            }
        }
    }
    let mut best = (0.0, 0usize, 0usize);
    for row in 0..HIGH {
        for col in 0..WIDE {
            let mut sum = 0.0;
            for dy in -1i32..=1 {
                let r = row as i32 + dy;
                if !(0..HIGH as i32).contains(&r) {
                    continue;
                }
                for dx in -1i32..=1 {
                    // Round the sides: the picture wraps.
                    let c = (col as i32 + dx).rem_euclid(WIDE as i32) as usize;
                    sum += cells[r as usize * WIDE + c];
                }
            }
            if sum > best.0 {
                best = (sum, row, col);
            }
        }
    }
    if best.0 <= 0.0 {
        return None;
    }
    // The light's own middle: the winning patch's cells, each by its light.
    let cell = |row: usize, col: usize| {
        let heading = ((col as f32 + 0.5) / WIDE as f32 - 0.5) * std::f32::consts::TAU;
        let up = (0.5 - (row as f32 + 0.5) / HIGH as f32) * std::f32::consts::PI;
        Vec3::new(up.cos() * heading.cos(), up.sin(), up.cos() * heading.sin())
    };
    let mut middle = Vec3::ZERO;
    for dy in -1i32..=1 {
        let r = best.1 as i32 + dy;
        if !(0..HIGH as i32).contains(&r) {
            continue;
        }
        for dx in -1i32..=1 {
            let c = (best.2 as i32 + dx).rem_euclid(WIDE as i32) as usize;
            middle += cell(r as usize, c) * cells[r as usize * WIDE + c] as f32;
        }
    }
    Some(middle.try_normalize().unwrap_or_else(|| cell(best.1, best.2)))
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Look {
    /// Stratified light selection after the first surface hit.
    #[serde(default)]
    pub sample_bounces: bool,
    /// Mean cosine of a scattering event inside translucent material.
    #[serde(default)]
    pub scatter_forward: f32,
    /// Use a scattering distance inside resin in path traced pictures.
    #[serde(default)]
    pub volume_haze: bool,
    /// Share of resin's transmitted studio lighting traced onto the floor.
    #[serde(default)]
    pub caustics: f32,
    #[serde(default)]
    pub scratches: f32,
    #[serde(default)]
    pub fingerprints: f32,
    #[serde(default)]
    pub roughness_variation: f32,
    #[serde(default = "wear_scale")]
    pub wear_scale: f32,
    pub metallic: f32,
    /// Procedural surface micro-bump: depth and scale.
    pub normal_strength: f32,
    pub normal_scale: f32,
    pub matcap_intensity: f32,
    pub matcap_tint: f32,
    pub finish: Finish,
    pub lure: LureSettings,
    pub metal: MetalSettings,
    pub clay: ClaySettings,
    pub wood: WoodSettings,
    #[serde(default)]
    pub resin: ResinSettings,
    pub glow: GlowSettings,

    #[serde(with = "crate::io::preset::lighting")]
    pub lighting: usize,
    pub five_point: bool,
    pub brightness: f32,
    /// Spins the whole rig around the subject's vertical axis, in degrees.
    pub rotation: f32,
    /// Lights locked to the camera (the key always from the upper left of the
    /// view) or frozen in the world.
    pub follow_camera: bool,
    /// The level direction the camera faced when the rig was unlocked.
    #[serde(with = "crate::io::vec3")]
    pub world_forward: Vec3,
    pub shadows: bool,
    /// How big the lights are against the preset's sizes (1 = as the preset
    /// has them, 0 = points): the key's shadow and every softbox's highlight.
    #[serde(default = "one")]
    pub shadow_softness: f32,
    /// Light the model with softboxes (rectangles facing it, render/ltc.rs)
    /// rather than plain directions: long soft highlights on gloss.
    #[serde(default = "yes")]
    pub softboxes: bool,
    pub hdri: HdriSettings,
    /// The shadow-catching floor (off unless asked for).
    #[serde(default)]
    pub floor: FloorSettings,
    /// Show the HDRI behind the model (when one is on).
    pub hdri_background: bool,
    pub gradient_bias: f32,

    pub ambient_occlusion: bool,
    /// Crisp shadows in fine creases, toward every light, where the shadow
    /// map is too coarse (drawn when the picture holds still).
    #[serde(default = "yes")]
    pub contact_shadows: bool,
    pub bloom: bool,
    pub bloom_intensity: f32,
    pub bloom_threshold: f32,
    pub vignette: bool,
    pub vignette_intensity: f32,
    pub vignette_smoothness: f32,
    pub grading: bool,
    pub saturation: f32,
    pub contrast: f32,
    /// Film grain over the finished picture (0 none, 1 heavy).
    #[serde(default)]
    pub film_grain: f32,
    /// Crisper edges (0 none, 1 strong).
    #[serde(default)]
    pub sharpen: f32,
    /// A colour table graded over the finished picture.
    #[serde(default)]
    pub lut: LutSettings,
    /// Brightness of the whole picture in photographic stops: +1 doubles
    /// the light, -1 halves it. Applied before the tone curve.
    #[serde(default)]
    pub exposure: f32,
    pub tonemap: Tonemap,
    /// Blur what is nearer or farther than the focus distance, as a camera
    /// lens does.
    pub depth_of_field: bool,
    /// Distance from the camera that stays sharp, on the Unity app's 0.1-10
    /// scale (see `render/dof.rs` for how that maps to distances here).
    pub focus_distance: f32,
    /// The lens's f-number, 1-32: lower blurs more.
    pub aperture: f32,
    /// Path-traced thin lens with a 24 mm sensor height and nine iris blades.
    #[serde(default)]
    pub physical_lens: bool,
    /// Track the orbit pivot instead of a fixed lens distance.
    #[serde(default)]
    pub focus_pivot: bool,
    /// A clear lacquer over whatever finish is on (not resin): 0 none, 1 a
    /// full wet coat. Its own sharp highlight over the finish's, which it
    /// dims a little where it reflects most.
    #[serde(default)]
    pub lacquer: f32,
    /// How glossy the lacquer is: 0 satin, 1 a mirror.
    #[serde(default = "lacquer_gloss")]
    pub lacquer_gloss: f32,
    /// Brushed: fine grooves that stretch the highlights across them, as on
    /// machined or brushed metal. 0 none, 1 strong.
    #[serde(default)]
    pub brushed: f32,
    /// Which way the grooves run.
    #[serde(default)]
    pub brushed_way: BrushedWay,
    /// Fog round the model, lit by the lights, which the model's shadows
    /// cut into beams (Path Traced renders): 0 none, 1 thick.
    #[serde(default)]
    pub fog: f32,
    /// How far the fog reaches round the model, in its own sizes: it thins
    /// out smoothly from the middle.
    #[serde(default = "fog_spread")]
    pub fog_spread: f32,
    /// How much brighter the fog is looking toward a light than away from
    /// it: 0 the same every way, near 1 a bright haze round a light behind
    /// the model, as real haze has.
    #[serde(default = "fog_toward")]
    pub fog_toward: f32,
    /// The fog's colour: what it gives back of the light it scatters.
    #[serde(default = "fog_color")]
    pub fog_color: Rgb,
    /// How high the fog reaches (Mist Height): 1 fills the whole scene, lower
    /// lays it down by the floor as a mist that thins out going up.
    #[serde(default = "fog_height")]
    pub fog_height: f32,
    /// A thin film over the finish (not resin), as oil on water or the
    /// oxide on heat-blued steel and anodised titanium: its reflection takes
    /// on colours that shift with the angle. 0 none, 1 full.
    #[serde(default)]
    pub oil_slick: f32,
    /// How thick the film is, 0 to 1: which colours it shows, as steel's
    /// tempering colours go (straw, bronze, purple, blue by about 0.4, pale
    /// blue), then on to gold, magenta, blue again and green.
    #[serde(default = "oil_colour")]
    pub oil_colour: f32,
    /// How much the film's thickness wanders over the surface, in swirls:
    /// 0 an even film (heat tint), 1 an oil slick.
    #[serde(default = "oil_swirl")]
    pub oil_swirl: f32,
    /// Light that goes a little way under the surface and comes back out
    /// somewhere else: what makes skin, wax, jade and marble look soft and
    /// not like painted stone. How much of the matte light does so, 0 none,
    /// 1 all of it. Traced in a Path Traced picture (render/path.wgsl's
    /// `pt_walk`), hinted at in the viewport. Not on resin, which is glass.
    #[serde(default)]
    pub translucency: f32,
    /// How deep that light gets, 0 to 1: from a hair's breadth to a good
    /// part of the model's size (`reach`).
    #[serde(default = "translucency_depth")]
    pub translucency_depth: f32,
    /// The colour of the light that gets deepest (sRGB): the red under
    /// skin, the warm glow of wax. Red, green and blue each get as deep as
    /// their share of it.
    #[serde(default = "translucency_colour")]
    pub translucency_colour: Rgb,
    /// Cast Light: how strongly glows (this Look's, and painted ones) light
    /// what is round them in Path Traced pictures: the model, the floor,
    /// the fog. 1 is as much as a glow that bright would; 0 none (it only
    /// shows); above 1 more, up to `GLOW_CAST_MOST`. How bright the glow
    /// itself looks stays.
    #[serde(default = "one")]
    pub glow_cast: f32,
    /// My Lights: lights the user places, in place of the preset's
    /// (look/lights.rs).
    #[serde(default)]
    pub own: lights::OwnLights,
    /// Sun & Sky: daylight in place of the lights, the sky in place of an
    /// HDRI (look/sky.rs).
    #[serde(default)]
    pub sky: sky::SkySettings,
}

/// A translucent material ready made: the plain finish in its colour and
/// shine, and how light travels inside it (`apply_translucent`).
pub struct TranslucentPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// The surface colour (sRGB) and shine.
    pub colour: Rgb,
    pub smoothness: f32,
    /// `Look::translucency`, `translucency_depth` and `translucency_colour`.
    pub translucency: f32,
    pub depth: f32,
    pub inner: Rgb,
}

pub const TRANSLUCENTS: [TranslucentPreset; 4] = [
    TranslucentPreset {
        id: "skin",
        name: "Skin",
        description: "Skin: light sinks in a little and comes back warm, with red showing through thin parts such as ears and nostrils.",
        colour: [0.83, 0.63, 0.53],
        smoothness: 0.45,
        translucency: 1.0,
        depth: 0.22,
        inner: [1.0, 0.3, 0.17],
    },
    TranslucentPreset {
        id: "wax",
        name: "Wax",
        description: "Candle wax: creamy and soft, glowing where it is thin.",
        colour: [0.93, 0.85, 0.64],
        smoothness: 0.55,
        translucency: 1.0,
        depth: 0.5,
        inner: [1.0, 0.78, 0.5],
    },
    TranslucentPreset {
        id: "jade",
        name: "Jade",
        description: "Polished jade: deep green stone that light travels well into.",
        colour: [0.34, 0.66, 0.44],
        smoothness: 0.85,
        translucency: 1.0,
        depth: 0.42,
        inner: [0.62, 1.0, 0.58],
    },
    TranslucentPreset {
        id: "marble",
        name: "Marble",
        description: "White marble: stone with a soft, slightly warm depth, as carved statues have.",
        colour: [0.91, 0.9, 0.87],
        smoothness: 0.72,
        translucency: 1.0,
        depth: 0.3,
        inner: [1.0, 0.9, 0.78],
    },
];

/// The ready-made translucent material the look is now, if it is one as
/// `apply_translucent` left it.
pub fn translucent_now(opts: &crate::doc::Options) -> Option<usize> {
    let look = &opts.look;
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    let same = |a: Rgb, b: Rgb| (0..3).all(|i| near(a[i], b[i]));
    TRANSLUCENTS.iter().position(|p| {
        look.finish == Finish::None
            && near(look.metallic, 0.0)
            && same(opts.base_color, p.colour)
            && near(opts.smoothness, p.smoothness)
            && near(look.translucency, p.translucency)
            && near(look.translucency_depth, p.depth)
            && same(look.translucency_colour, p.inner)
    })
}

/// Makes the whole model `preset`: the plain finish (no metal) in its
/// colour and shine, with its light under the surface.
pub fn apply_translucent(opts: &mut crate::doc::Options, preset: &TranslucentPreset) {
    opts.base_color = preset.colour;
    opts.smoothness = preset.smoothness;
    let look = &mut opts.look;
    look.finish = Finish::None;
    look.metallic = 0.0;
    look.translucency = preset.translucency;
    look.translucency_depth = preset.depth;
    look.translucency_colour = preset.inner;
}

/// Which way a brushed surface's grooves run.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum BrushedWay {
    /// Along each part's length: down a tube, along a rib, where the surface
    /// bends least.
    #[default]
    FollowsShape,
    /// Straight up and down the object.
    Straight,
    /// Round the object's upright axis, as a part turned on a lathe.
    Around,
}

impl BrushedWay {
    pub const ALL: [BrushedWay; 3] = [BrushedWay::FollowsShape, BrushedWay::Straight, BrushedWay::Around];

    pub fn name(self) -> &'static str {
        match self {
            BrushedWay::FollowsShape => "Follow Shape",
            BrushedWay::Straight => "Straight",
            BrushedWay::Around => "Around",
        }
    }

    /// The name the agent's commands use.
    pub fn key(self) -> &'static str {
        match self {
            BrushedWay::FollowsShape => "follow_shape",
            BrushedWay::Straight => "straight",
            BrushedWay::Around => "around",
        }
    }

}

/// For settings added after scenes were first saved: what a file without
/// them reads as.
fn one() -> f32 {
    1.0
}

fn lacquer_gloss() -> f32 {
    0.9
}

fn oil_colour() -> f32 {
    0.4
}

fn oil_swirl() -> f32 {
    0.5
}

fn translucency_depth() -> f32 {
    0.3
}

fn translucency_colour() -> Rgb {
    [1.0, 0.55, 0.4]
}

/// How far light gets under the surface at the two ends of Depth, in the
/// model's sizes (the walk's radius, `pt_walk`: light fades out within a
/// few times that).
pub const REACH_LEAST: f32 = 0.0015;
pub const REACH_MOST: f32 = 0.12;

/// The film's thickness, in nanometres, at the two ends of Colour (which
/// goes as its 1.5th power, so the first colours, each a few nanometres
/// apart, get more of the slider than the later ones).
const FILM_THINNEST: f32 = 25.0;
const FILM_THICKEST: f32 = 260.0;

fn fog_spread() -> f32 {
    1.0
}

fn fog_toward() -> f32 {
    0.5
}

/// A light grey (as the colour picker shows it): the fog gives back nine
/// tenths of what it scatters.
fn fog_color() -> Rgb {
    [0.95, 0.95, 0.95]
}

fn fog_height() -> f32 {
    1.0
}

/// How quickly the lowest mist (Mist Height at 0) thins going up: by e in
/// every this-much-th of the scene's height.
const MIST_STEEPEST: f32 = 30.0;

/// How much of the fog that sinks into a mist gathers there, as a power of
/// the share that sank: 0 none (the mist is only the bottom of the bell, and
/// thin), 1 all of it (a dense bank). In between, a lowered mist thickens
/// enough to read as mist without turning into a wall.
const MIST_GATHER: f32 = 0.5;

/// What the fog's density is multiplied by under a mist (`u` has the bell
/// and the mist laid out, `fog[0]` not yet multiplied): the fog that sank, as
/// the fog in a line straight up through the middle from the floor with no
/// mist over that with it, to the power `MIST_GATHER`. 1 with no mist.
fn mist_gathered(u: &LookUniform) -> f32 {
    use crate::render::fog::{Shape, depth};
    let shape = Shape::of(u);
    let whole = Shape { at: [u.fog_at[0], u.fog_at[1], u.fog_at[2], 0.0], ..shape };
    let from = Vec3::new(u.fog_at[0], shape.level, u.fog_at[2]);
    let up = u.fog_at[1] - shape.level + 6.0 * u.fog[1];
    let sank = depth(from, Vec3::Y, up, &whole) / depth(from, Vec3::Y, up, &shape).max(1e-12);
    sank.max(1.0).powf(MIST_GATHER)
}

/// The mist's k (how quickly it thins going up, per world unit; 0 for the
/// fog that fills the whole scene) for Mist Height `height` over a scene
/// `tall` and `radius` (its half diagonal) across. It eases off toward the
/// top of the slider, so the last steps up to Whole Scene change little.
pub fn mist_rate(height: f32, tall: f32, radius: f32) -> f32 {
    let low = 1.0 - clamp01(height);
    if low <= 1e-4 {
        return 0.0;
    }
    MIST_STEEPEST * low * low / tall.max(radius * 0.25).max(1e-3)
}

/// How thick the thickest fog is: the light lost on the way through its
/// middle, as an optical depth (e to the minus this gets through). The
/// slider gives this times its square, so the low end, where a haze is, has
/// room.
const FOG_DEPTH: f32 = 2.0;

fn yes() -> bool {
    true
}

fn wear_scale() -> f32 {
    1.0
}

impl Default for Look {
    fn default() -> Self {
        Self {
            metallic: 0.0,
            normal_strength: 0.0,
            normal_scale: 60.0,
            matcap_intensity: 1.0,
            matcap_tint: 0.0,
            finish: Finish::None,
            lure: LureSettings {
                preset: 0,
                flake_size: 1.0,
                flake_amount: 1.0,
                sparkle: 1.0,
                translucency: 1.0,
                gloss: 0.8,
                reference: 0.0,
            },
            metal: MetalSettings {
                preset: 0,
                exposure: 1.0,
                edge_wear: 1.0,
                burnish: 0.0,
                grime: 0.0,
                oxidation: 0.0,
                heat_tint: 0.0,
                wash: 1.0,
                detail: 1.0,
                pattern_size: 1.0,
                gloss: 1.0,
                seed: 0.0,
                reference: 0.0,
                weathering: 1.0,
            },
            clay: ClaySettings {
                preset: 3,
                gloss: 1.0,
                wetness: 1.0,
                subsurface: 1.0,
                recess: 1.0,
                detail: 1.0,
                grain: 1.0,
                reference: 0.0,
                tool_marks: 1.0,
            },
            wood: WoodSettings {
                preset: 0,
                axis: 0,
                grain: 1.0,
                grain_scale: 1.0,
                edge_wear: 1.0,
                patina: 1.0,
                detail: 1.0,
                sheen: 1.0,
                cracks: 1.0,
                seed: 0.0,
                reference: 0.0,
                weathering: 1.0,
            },
            resin: ResinSettings::default(),
            glow: GlowSettings {
                on: false,
                preset: 0,
                intensity: 1.0,
                coverage: 1.0,
                rim: 1.0,
                pattern_size: 1.0,
                speed: 1.0,
                pulse: 1.0,
                dim: 1.0,
                hue_shift: 0.0,
                reference: 0.0,
                colour_on: false,
                colour: glow_colour(),
            },
            lighting: 0,
            five_point: false,
            brightness: 1.0,
            rotation: 0.0,
            follow_camera: true,
            world_forward: Vec3::NEG_Z,
            shadows: true,
            shadow_softness: 1.0,
            softboxes: true,
            hdri: HdriSettings {
                enabled: false,
                loaded: false,
                path: None,
                status: "No HDRI loaded.".into(),
                failed: false,
                rotation: 0.0,
                exposure: 1.0,
                ambient: 1.0,
                reflection: 1.0,
                shadows: true,
                brightest: None,
                aim: None,
            },
            floor: FloorSettings::default(),
            hdri_background: false,
            gradient_bias: 1.0,
            ambient_occlusion: true,
            contact_shadows: true,
            bloom: true,
            bloom_intensity: 0.25,
            bloom_threshold: 1.0,
            vignette: true,
            vignette_intensity: 0.2,
            vignette_smoothness: 0.2,
            grading: false,
            saturation: 0.0,
            contrast: 0.0,
            film_grain: 0.0,
            sharpen: 0.0,
            lut: LutSettings::default(),
            exposure: 0.0,
            tonemap: Tonemap::PbrNeutral,
            // Off, at the Unity pipeline's own starting focus and aperture.
            depth_of_field: false,
            focus_distance: 10.0,
            aperture: 5.6,
            physical_lens: false,
            focus_pivot: false,
            lacquer: 0.0,
            lacquer_gloss: lacquer_gloss(),
            brushed: 0.0,
            brushed_way: BrushedWay::FollowsShape,
            fog: 0.0,
            fog_spread: fog_spread(),
            fog_toward: fog_toward(),
            fog_color: fog_color(),
            fog_height: fog_height(),
            oil_slick: 0.0,
            oil_colour: oil_colour(),
            oil_swirl: oil_swirl(),
            sample_bounces: false,
            scatter_forward: 0.0,
            volume_haze: false,
            caustics: 0.0,
            scratches: 0.0,
            fingerprints: 0.0,
            roughness_variation: 0.0,
            wear_scale: wear_scale(),
            translucency: 0.0,
            translucency_depth: translucency_depth(),
            translucency_colour: translucency_colour(),
            glow_cast: 1.0,
            own: lights::OwnLights::default(),
            sky: sky::SkySettings::default(),
        }
    }
}

impl Look {
    /// Whether the picture changes with time, so the viewport must keep
    /// redrawing.
    pub fn animated(&self) -> bool {
        let g = &self.glow;
        let p = &GLOWS[g.preset.min(GLOWS.len() - 1)];
        g.on && (p.speed * g.speed > 0.0 || (p.pulse + (g.pulse - 1.0) * 0.5) > 0.0)
    }

    /// Whether the shader will read per-vertex curvature (recess / ridge).
    pub fn needs_curvature(&self, matcap: bool) -> bool {
        self.glow.on || (!matcap && matches!(self.finish, Finish::Metal | Finish::Clay | Finish::Wood))
    }

    /// Picks a finish. `size` is the model's size now, which the finish's
    /// pattern is frozen against the first time it is used.
    pub fn set_finish(&mut self, finish: Finish, size: f32) {
        self.finish = finish;
        let reference = match finish {
            Finish::None => return,
            Finish::LurePlastic => &mut self.lure.reference,
            Finish::Metal => &mut self.metal.reference,
            Finish::Clay => &mut self.clay.reference,
            Finish::Wood => &mut self.wood.reference,
            Finish::Resin => &mut self.resin.reference,
        };
        if *reference <= 0.0 {
            *reference = size;
        }
    }

    /// Picks a preset of a finish and turns that finish on, measuring the
    /// model afresh: picking a preset is the moment the user is looking at
    /// what they want it on.
    pub fn pick_preset(&mut self, finish: Finish, preset: usize, size: f32) {
        match finish {
            Finish::None => {}
            Finish::LurePlastic => (self.lure.preset, self.lure.reference) = (preset, size),
            Finish::Metal => (self.metal.preset, self.metal.reference) = (preset, size),
            Finish::Clay => (self.clay.preset, self.clay.reference) = (preset, size),
            Finish::Wood => (self.wood.preset, self.wood.reference) = (preset, size),
            Finish::Resin => (self.resin.preset, self.resin.reference) = (preset, size),
        }
        self.finish = finish;
    }

    pub fn pick_glow(&mut self, preset: usize, size: f32) {
        self.glow.preset = preset;
        self.glow.reference = size;
        self.glow.on = true;
    }

    pub fn set_glow(&mut self, on: bool, size: f32) {
        self.glow.on = on;
        if on && self.glow.reference <= 0.0 {
            self.glow.reference = size;
        }
    }

    /// Call every frame with the camera's axes. While the rig follows the
    /// camera this remembers its heading, so that unlocking freezes the
    /// lights where they are on screen right then. Only the heading is kept:
    /// a world rig stays level whatever angle it was unlocked at.
    pub fn track_camera(&mut self, cam_forward: Vec3, cam_up: Vec3) {
        self.own.seen = Some((cam_forward, cam_up));
        self.hdri.settle_aim(cam_forward, cam_forward.cross(cam_up));
        if !self.follow_camera {
            return;
        }
        let mut level = Vec3::new(cam_forward.x, 0.0, cam_forward.z);
        if level.length_squared() < 1e-6 {
            // Looking straight down or up: the heading is where the top of the view points.
            level = Vec3::new(cam_up.x, 0.0, cam_up.z) * -cam_forward.y.signum();
        }
        self.world_forward = level.normalize_or(Vec3::NEG_Z);
    }
}

// ---- shader inputs ---------------------------------------------------------

/// A preset has five lights at most; the user's own (look/lights.rs) may be eight.
pub const MAX_LIGHTS: usize = 8;

/// Material, lighting and environment inputs of the viewport shader; mirrors
/// `Look` in sculpt_pbr.wgsl. Every member is four floats wide so the two
/// layouts cannot drift apart through padding.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct LookUniform {
    /// World direction toward each light; w the tangent of half the angle
    /// it covers as a light far away (how wide the disc is its rays are
    /// sent to: its own size, which softens its shadow).
    pub light_dir: [[f32; 4]; MAX_LIGHTS],
    pub light_color: [[f32; 4]; MAX_LIGHTS],
    /// x count, y shadows on, z shadow strength, w time in seconds
    pub light_params: [f32; 4],
    pub shadow_view_proj: [[f32; 4]; 4],
    /// x one shadow texel in uv, y depth bias, z normal bias (world units),
    /// w 1 while the shadow changes frame after frame (the renderer sets it:
    /// its soft edge then takes half the taps)
    pub shadow_params: [f32; 4],
    /// x the map's width in world units (world per uv), y world units per
    /// unit of map depth, z tangent of the key light's angular radius (how
    /// fast its shadow softens with distance), w the part of the texture the
    /// map fills (1; the renderer makes it less while it draws the map small)
    pub shadow_soft: [f32; 4],
    /// Ambient light as nine spherical harmonic terms, ready to evaluate.
    pub sh: [[f32; 4]; 9],
    pub ambient_sky: [f32; 4],
    pub ambient_equator: [f32; 4],
    pub ambient_ground: [f32; 4],
    /// x ambient from sh (1) or sky/equator/ground (0), y reflection
    /// strength, z ambient occlusion on, w its strength on direct light
    pub env_params: [f32; 4],
    /// x orthographic half height (0 = perspective), y how far back an
    /// orthographic camera is parked, w how far the eye is from what it
    /// turns about (both for depth of field; the surface shader reads
    /// neither; the renderer puts the sample in z)
    pub cam_params: [f32; 4],
    /// x backdrop (0 flat, 1 gradient, 2 HDRI), y HDRI turn in radians,
    /// z HDRI exposure, w gradient bias
    pub bg_params: [f32; 4],
    /// z normal detail strength, w normal detail scale
    pub base_params: [f32; 4],
    /// x intensity, y tint by base colour, z finish (0 none, 1 plastic,
    /// 2 metal, 3 clay, 4 wood; the renderer picks the finish's pipeline by
    /// it), w back-face depth buffer is valid
    pub matcap_params: [f32; 4],
    pub mask_tint: [f32; 4],
    /// The finish's own settings (see [`FinishParams`]), and the glow's.
    pub finish: FinishParams,
    pub glow: FinishParams,
    /// The floor: x 1 when it shows, y its height, z how far it reaches from
    /// its middle (it has faded out there), w how dark shadows on it get
    pub floor: [f32; 4],
    /// x z its middle, z how strongly it reflects the model, w how blurred
    pub floor_more: [f32; 4],
    /// Each light as a softbox (render/ltc.rs): its middle, w 1 for a
    /// softbox (0 for a plain direction); half its width as a vector, w pi
    /// over its solid angle from the subject (the radiance that gives its
    /// intensity there); half its height, w its distance from the subject
    /// squared (its diffuse light falls off from there).
    pub light_pos: [[f32; 4]; MAX_LIGHTS],
    pub light_side: [[f32; 4]; MAX_LIGHTS],
    pub light_up: [[f32; 4]; MAX_LIGHTS],
    /// x how far the contact shadows march toward each light, as a fraction
    /// of the view's height at the surface's depth (0 for none; the renderer
    /// clears it while the picture moves)
    pub contact: [f32; 4],
    /// Ray traced (render/ray.rs): x 1 when the shadows and the light from
    /// around come from the rays, y 1 when the view through resin does too.
    /// The renderer sets it.
    pub rays: [f32; 4],
    /// Over the finish: x the lacquer (0 none), y its smoothness, z brushed
    /// (0 none), w which way the grooves run (0 along the shape, 1 straight
    /// up the object, 2 round it).
    pub layers: [f32; 4],
    /// The fog (Path Traced): x how thick at its middle (per world unit; 0
    /// for none), y how far it reaches (the spread of its bell, in world
    /// units), z how strongly it scatters forward (Henyey and Greenstein's
    /// g), w 1 while it is on.
    pub fog: [f32; 4],
    /// Its middle (xyz), and its colour (`fog_color`, rgb).
    pub fog_at: [f32; 4],
    pub fog_color: [f32; 4],
    /// A thin film over the finish (`oil_slick`): x how much (0 none), y how
    /// thick in nanometres, z how much that wanders (0 to 1), w how fine its
    /// swirls are (per world unit).
    pub film: [f32; 4],
    /// Light under the surface (`translucency`): x how much of the matte
    /// light goes under (0 none), y how far it gets (world units, `reach`).
    /// z forward scattering, w enables GGX floor reflections.
    pub under: [f32; 4],
    /// How far each of red, green and blue gets, as a share of that (rgb,
    /// the most 1). Alpha stores the scattering coefficient inside resin.
    pub under_tint: [f32; 4],
    /// x how strongly glows light what is round them (`glow_cast`), in Path
    /// Traced pictures.
    pub glow_light: [f32; 4],
    /// Scratch, print and roughness strengths, and inverse pattern size.
    pub wear: [f32; 4],
    /// Strength, scene centre height, enclosing radius and padding.
    pub caustics: [f32; 4],
    /// Outer and inner cone cosines, fog multiplier, enabled.
    pub spot: [[f32; 4]; MAX_LIGHTS],
}

/// A finish's settings as its shader function reads them: sixteen groups of
/// four numbers, laid out by each finish its own way (the `pack_` functions
/// below, which the `finish_` functions in sculpt_pbr.wgsl mirror). A saved
/// material can be a finish and one of these.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, PartialEq, Debug)]
pub struct FinishParams {
    pub v: [[f32; 4]; 16],
}

impl FinishParams {
    /// Settings made of `slots`, the rest zero. `N` is the finish's slot
    /// count (`PLASTIC_SLOTS` and the others), so a packer that fills more
    /// or fewer than its finish reads does not compile.
    fn of<const N: usize>(slots: [[f32; 4]; N]) -> FinishParams {
        let mut out = FinishParams::zeroed();
        out.v[..N].copy_from_slice(&slots);
        out
    }
}

/// How many of the sixteen slots each finish uses (the shader test checks
/// its functions read no further).
pub const PBR_SLOTS: usize = 1;
pub const PLASTIC_SLOTS: usize = 9;
pub const METAL_SLOTS: usize = 12;
pub const CLAY_SLOTS: usize = 7;
pub const WOOD_SLOTS: usize = 13;
pub const GLOW_SLOTS: usize = 5;
pub const RESIN_SLOTS: usize = 2;

/// A preset's `frost` turned by the Frost slider (`ResinSettings::frost`):
/// as it is at 1, none at 0, fully frosted at 2.
pub fn frost_of(preset: f32, slider: f32) -> f32 {
    let preset = clamp01(preset);
    if slider <= 1.0 {
        preset * slider.max(0.0)
    } else {
        preset + (1.0 - preset) * (slider - 1.0).min(1.0)
    }
}

/// What the uniform builder needs to know about the frame.
pub struct Frame {
    pub cam_right: Vec3,
    pub cam_up: Vec3,
    pub cam_forward: Vec3,
    pub ortho_half_height: Option<f32>,
    /// How far behind its perspective position the camera sits. An
    /// orthographic view parks it well back from the scene; depth of field
    /// takes that off, so the focus distance means the same in both views.
    pub eye_offset: f32,
    /// How far the camera's eye is from what it turns about (the orbit's
    /// distance): where depth of field in an orthographic view sizes its
    /// lens.
    pub orbit: f32,
    /// World bounds of everything shown, for the shadow map.
    pub scene_min: Vec3,
    pub scene_max: Vec3,
    /// Largest extent of any one object, for finishes that were never measured.
    pub model_size: f32,
    pub time: f32,
    pub gradient_background: bool,
    /// The model's own smoothness (the plain finish's gloss).
    pub smoothness: f32,
    /// Side of the shadow map the renderer draws (render/quality.rs).
    pub shadow_size: u32,
}

/// How far the softboxes stand from the middle of the scene, in its radii:
/// a studio's distance, near enough that a highlight moves across a form.
const SOFTBOX_DISTANCE: f32 = 3.0;

/// The softbox light `i` of a preset is, in degrees across and up as seen
/// from the subject: as the preset shapes it, or else the key as the
/// preset's light size, the fill a bank twice that, the rim and kicker tall
/// strips, the top a wide overhead.
fn softbox(preset: &LightingPreset, i: usize) -> (f32, f32) {
    if let Some(boxes) = preset.boxes {
        return boxes[i.min(4)];
    }
    let s = preset.light_size;
    match i {
        0 => (s, s),
        1 => (s * 2.0, s * 2.0),
        2 | 3 => (s * 0.5, s * 2.5),
        _ => (s * 1.5, s * 1.5),
    }
}

/// The key light's shadow map, fitted to the scene: the box of everything
/// shown, seen from the light, inside the map's square with a little room
/// at the edges for the soft filter, and in depth inside the map's middle
/// half (casters are pushed away from the light a little, which must not
/// push them out of it).
pub struct ShadowFit {
    /// The light's axes: across, up, and toward the light.
    x: Vec3,
    y: Vec3,
    key: Vec3,
    /// The middle of the map, along `x` and `y`.
    centre: [f32; 2],
    /// Along `key`, the side of the box nearest the light and how deep it is.
    near: f32,
    /// The map's side, in world units.
    pub side: f32,
    /// World units per unit of map depth.
    pub depth: f32,
}

impl ShadowFit {
    /// With `floor` (its height, under the box) the map also takes in where
    /// the box's shadow falls on the floor, so the shadow is not cut off at
    /// the map's edge however low the light.
    pub fn around(key: Vec3, min: Vec3, max: Vec3, floor: Option<f32>) -> ShadowFit {
        let (min, max) =
            if min.is_finite() && max.is_finite() && min.cmple(max).all() { (min, max) } else { (Vec3::splat(-0.5), Vec3::splat(0.5)) };
        let up = if key.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
        let x = up.cross(key).normalize();
        let y = key.cross(x);
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        let mut take = |p: Vec3| {
            let q = Vec3::new(p.dot(x), p.dot(y), p.dot(key));
            lo = lo.min(q);
            hi = hi.max(q);
        };
        // The longest a shadow on the floor is followed: a light near the
        // horizon would otherwise stretch the map over a great deal of floor.
        let longest = (max - min).max_element().max(1e-3) * 3.0;
        for i in 0..8 {
            let p = Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            );
            take(p);
            if let Some(height) = floor.filter(|h| h.is_finite() && key.y > 0.05) {
                let along = ((p.y - height) / key.y).min(longest);
                take(p - key * along);
            }
        }
        let extent = (hi - lo).max(Vec3::splat(1e-4));
        // A twentieth more on every side: the widest soft edge stays on the map.
        let side = extent.x.max(extent.y) * 1.1;
        ShadowFit {
            x,
            y,
            key,
            centre: [(lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5],
            near: hi.z,
            side,
            // The box's depth fills half the map's.
            depth: extent.z * 2.0,
        }
    }

    /// World to the map: x and y -1..1 across it, depth 0..1 away from the
    /// light with the box between a quarter and three quarters.
    pub fn view_proj(&self) -> Mat4 {
        let half = self.side * 0.5;
        let rows = [
            (self.x / half).extend(-self.centre[0] / half),
            (self.y / half).extend(-self.centre[1] / half),
            (-self.key / self.depth).extend(0.25 + self.near / self.depth),
            glam::Vec4::W,
        ];
        Mat4::from_cols(rows[0], rows[1], rows[2], rows[3]).transpose()
    }
}

const fn idx(i: usize, len: usize) -> usize {
    if i < len { i } else { len - 1 }
}

fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// The glow's hot and cool colours in linear light, as `finish_glow` mixes
/// them (cool where the glow is faint, hot where it is strongest): the
/// preset's, turned by Hue Shift, or with Glow Colour on the picked colour
/// for cool and for hot a brighter, slightly warmer one of the same hue.
/// The preset's hot colours are near white, so its strongest parts read
/// white whatever the hue; this keeps them the picked colour, so Inner
/// Light picked deep red gives red recesses rather than pink-white ones.
fn glow_colours(s: &GlowSettings, p: &GlowPreset) -> ([f32; 4], [f32; 4]) {
    if !s.colour_on {
        return (rgba(shift_hue(p.hot, s.hue_shift), 1.0), rgba(shift_hue(p.cool, s.hue_shift), 1.0));
    }
    let cool = linear(s.colour.map(clamp01));
    // A little warm white in proportion to the colour's strongest part, so
    // the hue stays (red stays red, blue stays blue) and a black glow stays
    // black.
    let most = cool[0].max(cool[1]).max(cool[2]);
    let warm = [0.12, 0.09, 0.05];
    let hot = [0, 1, 2].map(|i| cool[i] * 1.6 + warm[i] * most);
    (rgba_linear(hot), rgba_linear(cool))
}

fn rgba_linear(c: [f32; 3]) -> [f32; 4] {
    [c[0], c[1], c[2], 1.0]
}

fn shift_hue(c: Rgb, shift: f32) -> Rgb {
    if shift <= 0.0 || shift >= 1.0 {
        return c;
    }
    let (r, g, b) = (c[0], c[1], c[2]);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let mut h = if d <= 1e-6 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } / 6.0;
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    h = (h + shift).rem_euclid(1.0);
    let f = |n: f32| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        max - max * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0)]
}

impl Look {
    pub fn preset(&self) -> &'static LightingPreset {
        &LIGHTING[idx(self.lighting, LIGHTING.len())]
    }

    /// The axes lights are placed in: the camera's when locked, a level
    /// world frame when not, turned by `rotation` either way.
    fn rig_frame(&self, f: &Frame) -> (Vec3, Vec3, Vec3) {
        let (right, up, forward) = if self.follow_camera {
            (f.cam_right, f.cam_up, f.cam_forward)
        } else {
            let forward = self.world_forward;
            (forward.cross(Vec3::Y).normalize_or(Vec3::X), Vec3::Y, forward)
        };
        // A turn about the rig's own vertical: forward swings toward right.
        let (s, c) = self.rotation.to_radians().sin_cos();
        (right * c - forward * s, up, forward * c + right * s)
    }

    /// World direction toward light `i` of the current preset.
    fn light_source(&self, i: usize, f: &Frame) -> Vec3 {
        let spec = &self.preset().lights[i];
        let (right, up, forward) = self.rig_frame(f);
        let (se, ce) = spec.elevation.to_radians().sin_cos();
        let (sa, ca) = spec.azimuth.to_radians().sin_cos();
        (right * (ce * sa) + up * se - forward * (ce * ca)).normalize()
    }

    /// The sun of the default sky the model reflects when no HDRI is on: the
    /// key light as it falls in a level front view.
    pub fn sky_sun(&self) -> (Vec3, Rgb) {
        let spec = &self.preset().lights[0];
        let (se, ce) = spec.elevation.to_radians().sin_cos();
        let (sa, ca) = spec.azimuth.to_radians().sin_cos();
        let c = linear(spec.color);
        let k = spec.intensity * self.brightness.clamp(0.0, MAX_BRIGHTNESS);
        (Vec3::new(ce * sa, se, ce * ca).normalize(), [c[0] * k, c[1] * k, c[2] * k])
    }

    pub fn uniform(&self, f: &Frame) -> LookUniform {
        let mut u = LookUniform::zeroed();
        let preset = self.preset();
        let brightness = self.brightness.clamp(0.0, MAX_BRIGHTNESS);

        // Lights. All directional, so a preset looks the same on any sculpt
        // at any scale. The key is the one that casts shadows.
        let count = if self.five_point { 5 } else { 3 };
        for i in 0..count {
            let spec = &preset.lights[i];
            let d = self.light_source(i, f);
            let c = linear(spec.color);
            let k = spec.intensity * brightness;
            u.light_dir[i] = [d.x, d.y, d.z, 0.0];
            u.light_color[i] = [c[0] * k, c[1] * k, c[2] * k, 0.0];
        }
        // Softboxes: each light a rectangle facing the middle of the scene
        // from its direction, studio-far, as big as the preset says.
        if self.softboxes {
            let (min, max) = (f.scene_min, f.scene_max);
            let (centre, radius) = if min.is_finite() && max.is_finite() {
                ((min + max) * 0.5, ((max - min).length() * 0.5).max(1e-3))
            } else {
                (Vec3::ZERO, 1.0)
            };
            let distance = radius * SOFTBOX_DISTANCE;
            let size = self.shadow_softness.clamp(0.0, 4.0);
            for i in 0..count {
                let (across, high) = softbox(preset, i);
                let (half_w, half_h) =
                    ((across * size).to_radians() * 0.5, (high * size).to_radians() * 0.5);
                if half_w.min(half_h) < 0.002 {
                    // Too small to be anything but a point: a direction.
                    continue;
                }
                let d = Vec3::from_slice(&u.light_dir[i][..3]);
                let right = Vec3::Y.cross(d).normalize_or(Vec3::X);
                let up = d.cross(right);
                let (a, b) = (distance * half_w.tan(), distance * half_h.tan());
                // The solid angle of the rectangle from its middle's axis.
                let solid = 4.0 * (a * b / ((a * a + distance * distance) * (b * b + distance * distance)).sqrt()).asin();
                u.light_pos[i] = (centre + d * distance).extend(1.0).to_array();
                u.light_side[i] = (right * a).extend(std::f32::consts::PI / solid.max(1e-9)).to_array();
                u.light_up[i] = (up * b).extend(distance * distance).to_array();
            }
        }
        u.light_params = [
            count as f32,
            if self.shadows { 1.0 } else { 0.0 },
            preset.shadow_strength,
            f.time,
        ];

        // One shadow map fitted around everything shown.
        let key = self.light_source(0, f);
        let floor = self.floor.on.then_some(f.scene_min.y);
        let fit = ShadowFit::around(key, f.scene_min, f.scene_max, floor);
        u.shadow_view_proj = fit.view_proj().to_cols_array_2d();
        // The Unity pipeline's biases (depth 0.1, normal 0.5 texels), widened
        // for the soft filter's reach as it does.
        let size = f.shadow_size.max(1) as f32;
        let texel = fit.side / size;
        u.shadow_params = [1.0 / size, 0.1 * texel * 2.5, 0.5 * texel * 2.5, 0.0];
        let softness = self.shadow_softness.clamp(0.0, 4.0);
        let light_tan = (preset.light_size.to_radians() * 0.5 * softness).tan();
        u.shadow_soft = [fit.side, fit.depth, light_tan, 1.0];
        // Each light's own size as a light far away: a preset's are all the key's.
        for dir in &mut u.light_dir[..count] {
            dir[3] = light_tan;
        }

        // Ambient and reflection: the HDRI's when one is on, otherwise the
        // preset's sky / equator / ground, scaled in linear space so
        // Brightness acts on it as it does on the lights.
        let amb = |c: Rgb| {
            let c = linear(c);
            [c[0] * brightness, c[1] * brightness, c[2] * brightness, 0.0]
        };
        u.ambient_sky = amb(preset.ambient_sky);
        u.ambient_equator = amb(preset.ambient_equator);
        u.ambient_ground = amb(preset.ambient_ground);
        let hdri = self.hdri.active();
        u.env_params = [
            if hdri { 1.0 } else { 0.0 },
            if hdri { clamp01(self.hdri.reflection) } else { preset.reflection },
            0.0,
            0.25,
        ];
        u.cam_params = [f.ortho_half_height.unwrap_or(0.0), f.eye_offset, 0.0, f.orbit];
        let backdrop = if hdri && self.hdri_background {
            2.0
        } else if f.gradient_background || self.hdri_background {
            // HDRI asked for with none loaded falls back to the gradient.
            1.0
        } else {
            0.0
        };
        u.bg_params = [
            backdrop,
            self.hdri.rotation.to_radians(),
            self.hdri.exposure.clamp(0.0, 4.0),
            self.gradient_bias.clamp(0.2, 4.0),
        ];

        u.base_params = [0.0, 0.0, self.normal_strength.clamp(0.0, 2.0), self.normal_scale.clamp(1.0, 300.0)];
        let finish = match self.finish {
            Finish::None => 0.0,
            Finish::LurePlastic => 1.0,
            Finish::Metal => 2.0,
            Finish::Clay => 3.0,
            Finish::Wood => 4.0,
            // 5 is the matcap's pipeline.
            Finish::Resin => 6.0,
        };
        u.matcap_params = [self.matcap_intensity.clamp(0.0, 3.0), clamp01(self.matcap_tint), finish, 0.0];
        // Masked areas go toward dark grey rather than a colour, as in
        // ZBrush and Blender, so the mask does not read as paint.
        u.mask_tint = rgba([0.1, 0.1, 0.1], 0.6);

        if self.floor.on && f.scene_min.is_finite() && f.scene_max.is_finite() {
            let (min, max) = (f.scene_min, f.scene_max);
            let reach = (max.x - min.x).max(max.z - min.z).max(max.y - min.y).max(1e-3) * 1.6;
            let floor = &self.floor;
            u.floor = [1.0, min.y, reach, clamp01(floor.shadow)];
            u.floor_more = [(min.x + max.x) * 0.5, (min.z + max.z) * 0.5, clamp01(floor.reflection), clamp01(floor.roughness)];
        }
        // Contact shadows march a sixtieth of the view's height.
        if self.contact_shadows {
            u.contact[0] = 1.0 / 60.0;
        }
        u.finish = self.finish_params(self.finish, f);
        // Resin is glass: a lacquer or grooves on it mean nothing.
        if self.finish != Finish::Resin {
            let way = match self.brushed_way {
                BrushedWay::FollowsShape => 0.0,
                BrushedWay::Straight => 1.0,
                BrushedWay::Around => 2.0,
            };
            u.layers = [clamp01(self.lacquer), clamp01(self.lacquer_gloss), clamp01(self.brushed), way];
            if self.oil_slick > 0.0 {
                let thick = FILM_THINNEST + (FILM_THICKEST - FILM_THINNEST) * clamp01(self.oil_colour).powf(1.5);
                // Swirls a few to the model's size.
                let fine = 4.0 / self.size_of(0.0, f).max(1e-3);
                u.film = [clamp01(self.oil_slick), thick, clamp01(self.oil_swirl), fine];
            }
        }
        if self.translucent() {
            u.under = [clamp01(self.translucency), self.reach(f), 0.0, 0.0];
            // As the colour is written, not turned to linear light: the
            // three then stay near enough to one another for a walk to
            // carry them together (less coloured grain).
            let inner = self.translucency_colour;
            let most = inner[0].max(inner[1]).max(inner[2]).max(1e-3);
            let share = |c: f32| (c / most).clamp(0.02, 1.0);
            u.under_tint = [share(inner[0]), share(inner[1]), share(inner[2]), 0.0];
        }
        if self.fog > 0.0 && f.scene_min.is_finite() && f.scene_max.is_finite() {
            // A bell of fog round the middle of everything shown, as wide as
            // the scene times the spread; its density set so a line through
            // its middle loses `FOG_DEPTH` times the amount squared.
            let (min, max) = (f.scene_min, f.scene_max);
            let middle = (min + max) * 0.5;
            let radius = ((max - min).length() * 0.5).max(1e-3);
            let spread = radius * self.fog_spread.clamp(0.25, 6.0);
            let amount = clamp01(self.fog);
            let density = amount * amount * FOG_DEPTH / (spread * (std::f32::consts::TAU).sqrt());
            u.fog = [density, spread, self.fog_toward.clamp(0.0, 0.95), 1.0];
            u.fog_at = [middle.x, middle.y, middle.z, 0.0];
            let c = linear(self.fog_color.map(clamp01));
            u.fog_color = [c[0], c[1], c[2], 0.0];
            // Mist Height: laid down from the bottom of the scene, where the
            // floor is (with the floor off too).
            u.fog_at[3] = mist_rate(self.fog_height, max.y - min.y, radius);
            if u.fog_at[3] > 0.0 {
                u.fog_color[3] = min.y;
                u.fog[0] *= mist_gathered(&u);
            }
        }
        if self.glow.on {
            u.glow = self.pack_glow(self.size_of(self.glow.reference, f));
        }
        u.glow_light = [self.glow_cast.clamp(0.0, GLOW_CAST_MOST), 0.0, 0.0, 0.0];
        // The user's own lights in place of the preset's (look/lights.rs).
        if self.own.on {
            self.own_uniform(&mut u, f);
        }
        // Sun & Sky in place of both, and of an HDRI (look/sky.rs).
        if self.sky.on {
            self.sky_uniform(&mut u, f);
        }
        if self.sample_bounces {
            u.light_distribution();
        }
        if self.scratches > 0.0 || self.fingerprints > 0.0 || self.roughness_variation > 0.0 {
            let size = f.model_size.max(1e-5) * self.wear_scale.clamp(0.25, 4.0);
            u.wear = [clamp01(self.scratches), clamp01(self.fingerprints), clamp01(self.roughness_variation), 1.0 / size];
        }
        if self.finish == Finish::Resin && self.caustics > 0.0 && u.floor[0] > 0.0 && u.light_params[0] > 0.0 {
            let radius = (f.scene_max - f.scene_min).length() * 0.5;
            if radius.is_finite() && radius > 1e-5 {
                u.caustics = [clamp01(self.caustics), (f.scene_max.y + f.scene_min.y) * 0.5, radius, 0.0];
            }
        }
        let volume = self.finish == Finish::Resin && self.volume_haze && u.finish.v[1][0] > 0.0;
        if volume {
            // Scattering coefficient per world unit for the reference thickness.
            u.under_tint[3] = -(1.0 - u.finish.v[1][0]).max(1e-4).ln() / u.finish.v[0][3].max(1e-5);
        }
        if self.translucent() || volume {
            u.under[2] = self.scatter_forward.clamp(0.0, 0.75);
        }
        if u.floor_more[2] > 0.0 && u.floor_more[3] > 0.0 && self.floor.ggx {
            u.under[3] = 1.0;
        }
        u
    }

    /// The size a finish's pattern is drawn at: the one it was frozen
    /// against, or the model's now if it never was.
    fn size_of(&self, reference: f32, f: &Frame) -> f32 {
        if reference > 0.0 { reference } else { f.model_size }
    }

    /// Whether light goes under the surface: Translucency is up, on a
    /// finish it means something on. Resin is glass and has its own depth;
    /// metal lets no light in.
    pub fn translucent(&self) -> bool {
        self.translucency > 0.0 && Self::takes_translucency(self.finish)
    }

    /// The finishes Translucency goes on.
    pub fn takes_translucency(finish: Finish) -> bool {
        !matches!(finish, Finish::Resin | Finish::Metal)
    }

    /// How far light gets under the surface, in world units: Depth's
    /// square between `REACH_LEAST` and `REACH_MOST` of the model's size,
    /// so the low end of the slider (skin, stone) has the finer steps.
    pub fn reach(&self, f: &Frame) -> f32 {
        let depth = clamp01(self.translucency_depth);
        self.size_of(0.0, f).max(1e-6) * (REACH_LEAST + (REACH_MOST - REACH_LEAST) * depth * depth)
    }

    /// `finish`'s settings as its shader function reads them.
    pub fn finish_params(&self, finish: Finish, f: &Frame) -> FinishParams {
        match finish {
            Finish::None => self.pack_pbr(f.smoothness),
            Finish::LurePlastic => self.pack_plastic(self.size_of(self.lure.reference, f)),
            Finish::Metal => self.pack_metal(self.size_of(self.metal.reference, f)),
            Finish::Clay => self.pack_clay(self.size_of(self.clay.reference, f)),
            Finish::Wood => self.pack_wood(self.size_of(self.wood.reference, f)),
            Finish::Resin => self.pack_resin(self.size_of(self.resin.reference, f)),
        }
    }

    /// The plain finish: v[0] x metallic, y smoothness (see `finish_pbr`).
    pub fn pack_pbr(&self, smoothness: f32) -> FinishParams {
        FinishParams::of::<PBR_SLOTS>([[clamp01(self.metallic), smoothness, 0.0, 0.0]])
    }

    /// The lure plastic (see `finish_plastic`), its pattern at `size`.
    pub fn pack_plastic(&self, size: f32) -> FinishParams {
        let s = &self.lure;
        let p = &LURES[idx(s.preset, LURES.len())];
        let flake = |c: [f32; 4]| rgba([c[0], c[1], c[2]], c[3]);
        FinishParams::of::<PLASTIC_SLOTS>([
            rgba(p.thin, 1.0),
            rgba(p.thick, 1.0),
            // Translucency drives both how deep light gets and how much of it
            // makes it back out: one "how see-through" dial.
            [p.depth * size * s.translucency, p.transmission * s.translucency, clamp01(s.gloss), 0.0],
            flake(p.flakes[0]),
            flake(p.flakes[1]),
            flake(p.flakes[2]),
            rgba(p.micro, 1.0),
            // A cell holds one flake averaging 0.67 of the cell's width.
            [
                p.flake_size * size * s.flake_size / 0.67,
                clamp01(p.flake_density * s.flake_amount),
                p.flake_shape,
                FLAKE_TILT,
            ],
            [s.sparkle, p.micro_size * size * s.flake_size / 0.67, clamp01(p.micro_density * s.flake_amount), 0.0],
        ])
    }

    /// The aged metal (see `finish_metal`), its pattern at `size`.
    pub fn pack_metal(&self, size: f32) -> FinishParams {
        // Coverage shift at each end of the Exposed Metal slider: enough to
        // take any preset from almost fully coated to mostly bare.
        const EXPOSURE_REACH: f32 = 0.6;
        // How far the seed slider walks through the patch noise, in patch
        // widths, along a direction off the noise lattice's rows.
        const PATTERN_PATH_LENGTH: f32 = 40.0;
        let s = &self.metal;
        let p = &METALS[idx(s.preset, METALS.len())];
        let path = Vec3::new(0.53, 0.29, 0.80).normalize() * (clamp01(s.seed) * PATTERN_PATH_LENGTH);
        FinishParams::of::<METAL_SLOTS>([
            rgba(p.metal, 1.0),
            rgba(p.coat_a, 1.0),
            rgba(p.coat_b, 1.0),
            rgba(p.wash_color, 1.0),
            [path.x, path.y, path.z, 0.0],
            [
                clamp01(p.metal_smoothness * s.gloss),
                p.metal_metallic,
                p.coat_metallic,
                clamp01(p.coat_smoothness * s.gloss),
            ],
            [
                clamp01(p.wash * s.wash),
                p.coverage - (s.exposure - 1.0) * EXPOSURE_REACH,
                p.edge_wear * s.edge_wear,
                p.patch_size * size * s.pattern_size,
            ],
            [p.patch_contrast, p.patchiness, p.follows_recesses, p.grain_size * size * s.pattern_size],
            [p.grain, s.detail, p.patch_breakup, p.sparkle],
            [p.undulation, p.undulation_size * size * s.pattern_size, s.weathering.clamp(0.0, 2.0), p.scratches],
            [p.smudges, p.pitting, p.runs, p.chipping],
            [clamp01(s.burnish), clamp01(s.grime), clamp01(s.oxidation), clamp01(s.heat_tint)],
        ])
    }

    /// The sculptor's clay (see `finish_clay`), its pattern at `size`.
    pub fn pack_clay(&self, size: f32) -> FinishParams {
        let s = &self.clay;
        let p = &CLAYS[idx(s.preset, CLAYS.len())];
        FinishParams::of::<CLAY_SLOTS>([
            rgba(p.color, 1.0),
            rgba(p.recess_color, 1.0),
            rgba(p.scatter_color, 1.0),
            [
                clamp01(p.smoothness * s.gloss),
                // Gloss takes the wet film with it: a matte clay has no wet shine either.
                p.wetness * s.wetness * s.gloss.min(1.0),
                p.wet_sharpness,
                p.subsurface * s.subsurface,
            ],
            [p.recess_depth * s.recess, p.ridge_burnish, p.mottle, p.mottle_size * size],
            [p.grain * s.grain, p.grain_size * size, s.detail, s.tool_marks.clamp(0.0, 2.0)],
            [p.smears, p.lumps, p.rake, p.pinholes],
        ])
    }

    /// The carved wood (see `finish_wood`), its pattern at `size`.
    pub fn pack_wood(&self, size: f32) -> FinishParams {
        // The pith's walk, in model sizes: from a little off centre (dead
        // centre rings the model with bullseyes) out past its edge, where the
        // rings flatten into the stripes of quarter-sawn wood.
        const PITH_START: f32 = 0.12;
        const PITH_PATH_LENGTH: f32 = 0.9;
        let s = &self.wood;
        let p = &WOODS[idx(s.preset, WOODS.len())];
        let scale = size * s.grain_scale;
        let axis = match s.axis {
            1 => [1.0, 0.0, 0.0, 0.0],
            2 => [0.0, 0.0, 1.0, 0.0],
            _ => [0.0, 1.0, 0.0, 0.0],
        };
        let pith = Vec3::new(0.61, 0.17, -0.77).normalize() * ((PITH_START + clamp01(s.seed) * PITH_PATH_LENGTH) * size);
        FinishParams::of::<WOOD_SLOTS>([
            rgba(p.early, 1.0),
            rgba(p.late, 1.0),
            rgba(p.worn, 1.0),
            rgba(p.recess, 1.0),
            rgba(p.scatter, 1.0),
            axis,
            [pith.x, pith.y, pith.z, 0.0],
            [p.ring_size * scale, p.ring_contrast * s.grain, p.latewood, p.wobble],
            [p.figure_size * scale, p.streaks * s.grain, p.streak_size * scale, p.pores * s.grain],
            [p.end_grain, p.patina * s.patina, p.edge_wear * s.edge_wear, clamp01(p.smoothness * s.sheen)],
            [
                // Sheen takes the wax with it: a dry wood has no wax highlight either.
                p.wax * s.sheen,
                p.wax_sharpness,
                p.subsurface,
                // Additive, so the slider can add cracks to a preset that has none.
                clamp01(p.checks + (s.cracks - 1.0) * 0.5),
            ],
            // The figure goes with the Grain slider, as the rings and fibres do.
            [s.detail, s.weathering.clamp(0.0, 2.0), (p.figure * s.grain).min(2.0), p.open_grain],
            [p.scuffs, p.specks, p.polish, 0.0],
        ])
    }

    /// The cast resin (see `finish_resin`), its depths at `size`.
    pub fn pack_resin(&self, size: f32) -> FinishParams {
        let s = &self.resin;
        let p = &RESINS[idx(s.preset, RESINS.len())];
        FinishParams::of::<RESIN_SLOTS>([
            rgba(p.color, p.depth * size * s.clarity.clamp(0.05, 10.0)),
            [clamp01(p.haze * s.haze), clamp01(p.smoothness * s.gloss), p.transmission, frost_of(p.frost, s.frost)],
        ])
    }

    /// The glow (see `finish_glow`), its pattern at `size`. v[2].x is 1: on.
    pub fn pack_glow(&self, size: f32) -> FinishParams {
        let s = &self.glow;
        let p = &GLOWS[idx(s.preset, GLOWS.len())];
        let (hot, cool) = glow_colours(s, p);
        FinishParams::of::<GLOW_SLOTS>([
            hot,
            cool,
            // Additive around the preset (1 = the preset), so a slider at 2
            // gives a rim, a pulse or a dim to presets that have none.
            [1.0, p.pattern as f32, p.intensity * s.intensity, (p.coverage + (s.coverage - 1.0) * 0.5).clamp(0.0, 1.5)],
            [
                (p.rim + (s.rim - 1.0) * 0.5).max(0.0),
                p.pattern_size * size * s.pattern_size,
                // Power Seams stay still until Pulse is turned up.
                if p.pattern == 8 && s.pulse > 1.0 { s.speed } else { p.speed * s.speed },
                clamp01(p.pulse + (s.pulse - 1.0) * 0.5),
            ],
            [p.pulse_rate, clamp01(p.dim + (s.dim - 1.0) * 0.5), 0.0, 0.0],
        ])
    }
}

// ---- HDRI ------------------------------------------------------------------

/// An equirectangular environment picture in linear colour.
pub struct HdriImage {
    pub width: u32,
    pub height: u32,
    /// RGBA, row by row from the top.
    pub pixels: Vec<f32>,
}

/// Loads an environment picture: Radiance .hdr, OpenEXR, or a PNG / JPG
/// (which has no values above white, so it lights flatly).
pub fn load_hdri(path: &std::path::Path) -> Result<HdriImage, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !matches!(ext.as_str(), "hdr" | "exr" | "png" | "jpg" | "jpeg") {
        return Err(format!("Unsupported format .{ext}."));
    }
    let mut reader = image::ImageReader::open(path)
        .map_err(|e| format!("Could not read file: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Could not read file: {e}"))?;
    // The decoder's own limit (512 MB) refuses the 16K pictures HDRI sites
    // offer, which are shrunk to MAX_WIDTH straight after anyway.
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(8 << 30);
    reader.limits(limits);
    let image = reader.decode().map_err(|e| format!("Could not read file: {e}"))?;
    // Bigger than this gains nothing on screen and costs a great deal of memory.
    const MAX_WIDTH: u32 = 8192;
    let image = if image.width() > MAX_WIDTH {
        image.resize(MAX_WIDTH, MAX_WIDTH / 2, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let hdr = matches!(ext.as_str(), "hdr" | "exr");
    let rgba = image.into_rgba32f();
    let (width, height) = rgba.dimensions();
    let mut pixels = rgba.into_raw();
    for px in pixels.chunks_exact_mut(4) {
        for c in &mut px[..3] {
            // Pictures are sRGB-encoded; .hdr and .exr are linear already.
            let v = if hdr { *c } else { lin1(*c) };
            // Half floats top out near 65504; a stray NaN would poison every blur.
            *c = if v.is_finite() { v.clamp(0.0, 65000.0) } else { 0.0 };
        }
        px[3] = 1.0;
    }
    if width < 2 || height < 2 {
        return Err("The picture is too small.".into());
    }
    Ok(HdriImage { width, height, pixels })
}

// ---- helpers for the app ---------------------------------------------------

/// The size finishes are measured against: the largest extent of any one
/// shown object. An empty scene counts as the startup sphere.
pub fn model_size(scene: &crate::scene::Scene, slot: &crate::mesh::Mesh) -> f32 {
    let size = scene
        .objects
        .iter()
        .filter(|o| o.visible)
        .map(|o| scene.bounds_of(o, slot))
        .filter(|b| !b.is_empty())
        .map(|b| (b.max - b.min).max_element())
        .fold(0.0f32, f32::max);
    if size > 1e-4 { size } else { 1.0 }
}

/// Applies shading settings written as `key=value,key=value` (the `--look`
/// option, for visual checks). Returns an HDRI to load, if one was named.
///
/// Keys: `matcap`, `panels`, `gradient`, `flat`, `five`, `follow`, `shadows`, `ao`, `contact`,
/// `bloom`, `vignette`, `hdribg`, `dof` (on / off); `finish` (none, lure, metal,
/// clay, wood, optionally `:preset`); `glow` (off or a preset) and `glowcast`
/// (its Cast Light, 0 to 20); `light` (a
/// preset); `tonemap` (none, neutral, aces, pbr, agx, soft_hdr); `brightness`, `rotation`, `exposure`,
/// `metallic`, `smoothness`, `normal`, `focus`, `aperture`, `softness`
/// (numbers); `shadowmap`, `reflections` (the shadow map's and the
/// reflection cube's sides); `refine` (on / off) and `samples` (how many);
/// `steady` (on / off, Steady Lighting);
/// `floor` (on / off) with `floorshadow`, `floorreflect`, `floorrough` (numbers);
/// `softboxes` (on / off);
/// `backdrop` (a grey, 0 black to 1 white); `grain`, `sharpen` (0 to 1);
/// `lacquer`, `lacquergloss`, `brushed` (0 to 1) and `brushedway`
/// (follow_shape, straight, around);
/// `fog`, `fogtoward` (0 to 1), `fogspread` (model sizes), `fogcolor`
/// (a grey, 0 to 1) and `mistheight` (0 a low mist to 1 the whole scene); `oil`, `oilcolour`, `oilswirl` (0 to 1);
/// `translucency`, `translucencydepth` (0 to 1) and `translucent` (skin, wax,
/// jade or marble: the whole ready-made material);
/// `mylights` (how many lights of the user's own, up to 8, in place of the
/// preset's: the preset's as they stand, more added or the last left out);
/// `sky` (on / off: Sun & Sky) with `skytime` (hours, 6 sunrise to 18
/// sunset), `skydir` (degrees round, 0 front, -90 left), `skyhaze` (0 to 1),
/// `skybehind` and `skymylights` (on / off);
/// `hdri` (a file).
pub fn apply_spec(opts: &mut crate::doc::Options, spec: &str, size: f32) -> Option<PathBuf> {
    let mut hdri = None;
    for item in spec.split(',') {
        let (key, value) = item.split_once('=').unwrap_or((item, "on"));
        let (key, value) = (key.trim(), value.trim());
        let on = !matches!(value, "off" | "0" | "false" | "no");
        let number = value.parse::<f32>().ok();
        let look = &mut opts.look;
        match key {
            "matcap" => opts.matcap_on = on,
            "panels" => opts.clean_view = !on,
            "gradient" => opts.gradient_background = on,
            "backdrop" => opts.background = [number.unwrap_or(0.1).clamp(0.0, 1.0); 3],
            "flat" => opts.flat_shading = on,
            "backfaces" => opts.show_backfaces = on,
            "wire" => opts.wireframe = on,
            "five" => look.five_point = on,
            "follow" => look.follow_camera = on,
            "shadows" => look.shadows = on,
            "softness" => look.shadow_softness = number.unwrap_or(1.0),
            "softboxes" => look.softboxes = on,
            "shadowmap" => opts.quality.shadow_map = number.map_or(2048, |n| n as u32),
            "floor" => look.floor.on = on,
            "floorshadow" => look.floor.shadow = number.unwrap_or(0.85),
            "floorreflect" => look.floor.reflection = number.unwrap_or(0.0),
            "floorggx" => look.floor.ggx = on,
            "samplebounces" => look.sample_bounces = on,
            "caustics" => look.caustics = number.unwrap_or(if on { 1.0 } else { 0.0 }).clamp(0.0, 1.0),
            "scratches" => look.scratches = number.unwrap_or(0.0).clamp(0.0, 1.0),
            "fingerprints" => look.fingerprints = number.unwrap_or(0.0).clamp(0.0, 1.0),
            "roughnessvariation" => look.roughness_variation = number.unwrap_or(0.0).clamp(0.0, 1.0),
            "wearscale" => look.wear_scale = number.unwrap_or(1.0).clamp(0.25, 4.0),
            "volumehaze" => look.volume_haze = on,
            "resinhaze" => look.resin.haze = number.unwrap_or(1.0).clamp(0.0, 3.0),
            "scatterforward" => look.scatter_forward = number.unwrap_or(0.0).clamp(0.0, 0.75),
            "floorrough" => look.floor.roughness = number.unwrap_or(0.3),
            "reflections" => opts.quality.reflections = number.map_or(256, |n| n as u32),
            "refine" => opts.quality.refine = on,
            "steady" => opts.quality.steady = on,
            "samples" => opts.quality.samples = number.map_or(64, |n| n as u32),
            "ao" => look.ambient_occlusion = on,
            "contact" => look.contact_shadows = on,
            "bloom" => look.bloom = on,
            "vignette" => look.vignette = on,
            "hdribg" => look.hdri_background = on,
            "dof" => look.depth_of_field = on,
            "physicallens" | "physical_lens" => look.physical_lens = on,
            "focuspivot" | "focus_pivot" => look.focus_pivot = on,
            "focus" => look.focus_distance = number.unwrap_or(10.0),
            "aperture" => look.aperture = number.unwrap_or(5.6),
            "brightness" => look.brightness = number.unwrap_or(1.0),
            "exposure" => look.exposure = number.unwrap_or(0.0),
            "grain" => look.film_grain = number.unwrap_or(0.0),
            "sharpen" => look.sharpen = number.unwrap_or(0.0),
            "rotation" => look.rotation = number.unwrap_or(0.0),
            "hdriaim" => look.hdri.aim = LightSide::from_key(value),
            "hdrishadows" => look.hdri.shadows = on,
            "metallic" => look.metallic = number.unwrap_or(0.0),
            "smoothness" => opts.smoothness = number.unwrap_or(0.4),
            "normal" => look.normal_strength = number.unwrap_or(0.0),
            "lacquer" => look.lacquer = number.unwrap_or(0.0).clamp(0.0, 1.0),
            "lacquergloss" => look.lacquer_gloss = number.unwrap_or(0.9).clamp(0.0, 1.0),
            "brushed" => look.brushed = number.unwrap_or(0.0).clamp(0.0, 1.0),
            "fog" => look.fog = number.unwrap_or(0.0).clamp(0.0, 1.0),
            "fogspread" => look.fog_spread = number.unwrap_or(1.0).clamp(0.25, 6.0),
            "fogtoward" => look.fog_toward = number.unwrap_or(0.5).clamp(0.0, 0.95),
            "mistheight" => look.fog_height = number.unwrap_or(1.0).clamp(0.0, 1.0),
            "oil" => look.oil_slick = number.unwrap_or(0.0).clamp(0.0, 1.0),
            "oilcolour" => look.oil_colour = number.unwrap_or(0.4).clamp(0.0, 1.0),
            "oilswirl" => look.oil_swirl = number.unwrap_or(0.5).clamp(0.0, 1.0),
            "translucency" => look.translucency = number.unwrap_or(1.0).clamp(0.0, 1.0),
            "translucencydepth" => look.translucency_depth = number.unwrap_or(0.3).clamp(0.0, 1.0),
            "translucent" => match TRANSLUCENTS.iter().find(|p| p.id == value) {
                Some(preset) => apply_translucent(opts, preset),
                None => eprintln!("unknown translucent material {value}"),
            },
            "fogcolor" => look.fog_color = [number.unwrap_or(0.95).clamp(0.0, 1.0); 3],
            "brushedway" => {
                if let Some(way) = BrushedWay::ALL.into_iter().find(|w| w.key() == value) {
                    look.brushed_way = way;
                }
            }
            "hdri" => hdri = Some(PathBuf::from(value)),
            "tonemap" => {
                look.tonemap = match value {
                    "none" => Tonemap::None,
                    "aces" => Tonemap::Aces,
                    "pbr" => Tonemap::PbrNeutral,
                    "agx" => Tonemap::Agx,
                    "soft_hdr" => Tonemap::SoftHdr,
                    _ => Tonemap::Neutral,
                }
            }
            "light" => {
                if let Some(i) = LIGHTING.iter().position(|p| p.id == value) {
                    look.lighting = i;
                }
            }
            "mylights" => look.own_lights_of(number.map_or(3, |n| n.max(0.0) as usize)),
            "spotlight" | "coneangle" | "feather" | "beam" | "spotdistance" => {
                look.use_own_lights(true);
                if let Some(light) = look.own.lights.first_mut() {
                    match key {
                        "spotlight" => light.spotlight = on,
                        "coneangle" => light.cone_angle = number.unwrap_or(32.0).clamp(3.0, 150.0),
                        "feather" => light.feather = number.unwrap_or(0.35).clamp(0.0, 1.0),
                        "beam" => light.beam = number.unwrap_or(1.0).clamp(0.0, 8.0),
                        _ => light.distance = number.unwrap_or(1.0).clamp(lights::NEAREST, lights::FARTHEST),
                    }
                }
            }
            "sky" => look.sky.on = on,
            "skytime" => look.sky.time = number.unwrap_or(9.0).clamp(sky::SUNRISE, sky::SUNSET),
            "skydir" => look.sky.direction = lights::wrap_degrees(number.unwrap_or(-40.0)),
            "skyhaze" => look.sky.haze = number.unwrap_or(0.15).clamp(0.0, 1.0),
            "skybehind" => look.sky.behind = on,
            "skymylights" => look.sky.with_my_lights = on,
            "glowspeed" => look.glow.speed = number.unwrap_or(1.0),
            "edgewear" => look.metal.edge_wear = number.unwrap_or(1.0).clamp(0.0, 2.0),
            "burnish" => look.metal.burnish = clamp01(number.unwrap_or(0.0)),
            "grime" => look.metal.grime = clamp01(number.unwrap_or(0.0)),
            "oxidation" => look.metal.oxidation = clamp01(number.unwrap_or(0.0)),
            "heattint" => look.metal.heat_tint = clamp01(number.unwrap_or(0.0)),
            "glowcoverage" => look.glow.coverage = number.unwrap_or(1.0).clamp(0.0, 2.0),
            "glowintensity" => look.glow.intensity = number.unwrap_or(1.0).clamp(0.0, 3.0),
            "glowcast" => look.glow_cast = number.unwrap_or(1.0).clamp(0.0, GLOW_CAST_MOST),
            "glow" => match GLOWS.iter().position(|p| p.id == value) {
                Some(i) => look.pick_glow(i, size),
                None => look.glow.on = false,
            },
            "finish" => {
                let (kind, preset) = value.split_once(':').unwrap_or((value, ""));
                let (finish, found) = match kind {
                    "lure" => (Finish::LurePlastic, LURES.iter().position(|p| p.id == preset)),
                    "metal" => (Finish::Metal, METALS.iter().position(|p| p.id == preset)),
                    "clay" => (Finish::Clay, CLAYS.iter().position(|p| p.id == preset)),
                    "wood" => (Finish::Wood, WOODS.iter().position(|p| p.id == preset)),
                    "resin" => (Finish::Resin, RESINS.iter().position(|p| p.id == preset)),
                    _ => (Finish::None, None),
                };
                match found {
                    Some(i) => look.pick_preset(finish, i, size),
                    None => look.set_finish(finish, size),
                }
            }
            other => eprintln!("unknown look setting {other}"),
        }
    }
    hdri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shadow_map_holds_the_whole_scene_and_little_else() {
        let (min, max) = (Vec3::new(-1.0, 0.0, -0.5), Vec3::new(2.0, 0.5, 0.5));
        for key in [Vec3::Y, Vec3::new(-0.49, 0.64, 0.59).normalize(), Vec3::new(0.3, -0.2, -0.93).normalize()] {
            let fit = ShadowFit::around(key, min, max, None);
            let m = fit.view_proj();
            let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
            for i in 0..8 {
                let p = Vec3::new(
                    if i & 1 == 0 { min.x } else { max.x },
                    if i & 2 == 0 { min.y } else { max.y },
                    if i & 4 == 0 { min.z } else { max.z },
                );
                let q = m.project_point3(p);
                lo = lo.min(q);
                hi = hi.max(q);
            }
            // Every corner on the map, inside the room left for soft edges...
            assert!(lo.x >= -1.0 && hi.x <= 1.0 && lo.y >= -1.0 && hi.y <= 1.0, "{key}: {lo} {hi}");
            // ...the longer side filling it bar that room...
            let filled = (hi.x - lo.x).max(hi.y - lo.y) / 2.0;
            assert!((filled - 1.0 / 1.1).abs() < 1e-4, "{key}: {filled}");
            // ...and in depth the middle half, nearest the light first.
            assert!((lo.z - 0.25).abs() < 1e-4 && (hi.z - 0.75).abs() < 1e-4, "{key}: {lo} {hi}");
            let toward = m.project_point3((min + max) * 0.5 + key);
            assert!(toward.z < 0.5, "nearer the light is smaller depth");
        }
        // Nothing to fit, or bounds that are not numbers: a unit box instead.
        let fit = ShadowFit::around(Vec3::Y, Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY), None);
        assert!(fit.side.is_finite() && fit.side > 0.0 && fit.depth > 0.0);
    }

    #[test]
    fn with_a_floor_the_shadow_map_takes_in_where_the_shadow_lands() {
        let (min, max) = (Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 1.0, 0.5));
        // A low light from the side: the shadow runs a long way over the floor.
        let key = Vec3::new(1.0, 0.4, 0.0).normalize();
        let bare = ShadowFit::around(key, min, max, None);
        let floored = ShadowFit::around(key, min, max, Some(0.0));
        // Along the light a shadow stays where its caster is across the map;
        // what the floor needs is depth, out to where the shadow lands.
        assert!((floored.side - bare.side).abs() < 1e-5);
        assert!(floored.depth > bare.depth * 1.5, "{} {}", floored.depth, bare.depth);
        // The tip of the shadow of the top far corner is on the map, and
        // within its depth (beyond it would read as lit).
        let top = Vec3::new(0.5, 1.0, 0.5);
        let tip = top - key * (top.y / key.y);
        let q = floored.view_proj().project_point3(tip);
        assert!(q.x.abs() <= 1.0 && q.y.abs() <= 1.0 && q.z > 0.0 && q.z < 1.0, "{q}");
        assert!(bare.view_proj().project_point3(tip).z > 1.0, "without the floor it was beyond the map");
        // A light below the floor casts nothing onto it: no change.
        let under = Vec3::new(0.3, -0.5, 0.2).normalize();
        assert_eq!(ShadowFit::around(under, min, max, Some(0.0)).depth, ShadowFit::around(under, min, max, None).depth);
    }

    #[test]
    fn the_floor_lies_under_the_lowest_point_and_is_off_in_a_file_from_before() {
        let mut look: Look = crate::io::read_over(&Look::default(), &serde_json::json!({ "shadows": true })).unwrap();
        assert!(!look.floor.on);
        let frame = Frame {
            cam_right: Vec3::X,
            cam_up: Vec3::Y,
            cam_forward: Vec3::NEG_Z,
            ortho_half_height: None,
            eye_offset: 0.0,
            orbit: 0.0,
            scene_min: Vec3::new(-1.0, -0.25, -2.0),
            scene_max: Vec3::new(3.0, 1.0, 2.0),
            model_size: 4.0,
            time: 0.0,
            gradient_background: false,
            smoothness: 0.4,
            shadow_size: 2048,
        };
        assert_eq!(look.uniform(&frame).floor[0], 0.0, "off: the shader draws none");
        look.floor.on = true;
        let u = look.uniform(&frame);
        assert_eq!(u.floor[0], 1.0);
        assert_eq!(u.floor[1], -0.25, "under the lowest point");
        assert_eq!([u.floor_more[0], u.floor_more[1]], [1.0, 0.0], "centred under the scene");
        assert!(u.floor[2] >= 4.0 * 1.5, "reaching well past the scene before it fades out");
    }

    #[test]
    fn resin_focus_needs_a_floor_and_wear_stays_in_model_space() {
        let mut opts = crate::doc::Options::default();
        let frame = Frame {
            cam_right: Vec3::X,
            cam_up: Vec3::Y,
            cam_forward: Vec3::NEG_Z,
            ortho_half_height: None,
            eye_offset: 0.0,
            orbit: 0.0,
            scene_min: Vec3::new(-2.0, 0.0, -1.0),
            scene_max: Vec3::new(2.0, 2.0, 1.0),
            model_size: 4.0,
            time: 0.0,
            gradient_background: false,
            smoothness: 0.4,
            shadow_size: 2048,
        };
        let old: Look = crate::io::read_over(&Look::default(), &serde_json::json!({ "shadows": true })).unwrap();
        assert_eq!(old.uniform(&frame).wear, [0.0; 4]);
        assert_eq!(old.wear_scale, 1.0);
        assert_eq!(old.caustics, 0.0);
        apply_spec(&mut opts, "finish=resin:amber,caustics=0.8,scratches=2,fingerprints=0.4,roughnessvariation=0.2,wearscale=2", 4.0);
        let look = &mut opts.look;
        assert_eq!(look.uniform(&frame).caustics, [0.0; 4]);
        look.floor.on = true;
        let u = look.uniform(&frame);
        assert_eq!(u.wear, [1.0, 0.4, 0.2, 0.125]);
        assert_eq!(u.caustics, [0.8, 1.0, 6.0f32.sqrt(), 0.0]);
        look.finish = Finish::Metal;
        assert_eq!(look.uniform(&frame).caustics, [0.0; 4]);
        assert_eq!(look.uniform(&frame).wear, u.wear);
        assert_eq!(look.uniform(&Frame { model_size: 8.0, ..frame }).wear[3], 0.0625);
    }

    #[test]
    fn fog_sits_round_the_scene_and_is_off_in_a_file_from_before() {
        let mut look: Look = crate::io::read_over(&Look::default(), &serde_json::json!({ "shadows": true })).unwrap();
        assert_eq!(look.fog, 0.0);
        assert_eq!((look.fog_spread, look.fog_toward), (fog_spread(), fog_toward()));
        let frame = Frame {
            cam_right: Vec3::X,
            cam_up: Vec3::Y,
            cam_forward: Vec3::NEG_Z,
            ortho_half_height: None,
            eye_offset: 0.0,
            orbit: 0.0,
            scene_min: Vec3::new(-1.0, 0.0, -2.0),
            scene_max: Vec3::new(3.0, 4.0, 2.0),
            model_size: 4.0,
            time: 0.0,
            gradient_background: false,
            smoothness: 0.4,
            shadow_size: 2048,
        };
        assert_eq!(look.uniform(&frame).fog, [0.0; 4], "off: the tracer's build without fog");
        look.fog = 0.5;
        let u = look.uniform(&frame);
        assert_eq!(u.fog[3], 1.0);
        assert_eq!(&u.fog_at[..3], &[1.0, 2.0, 0.0], "round the middle of the scene");
        // A line through the middle holds the bell's whole: density times
        // its spread times the square root of two pi.
        let depth = u.fog[0] * u.fog[1] * std::f32::consts::TAU.sqrt();
        assert!((depth - FOG_DEPTH * 0.25).abs() < 1e-4, "{depth}");
        assert!((u.fog[1] - 48f32.sqrt() * 0.5 * fog_spread()).abs() < 1e-4, "the scene's half diagonal times the spread");
        assert!(u.fog_color[0] < look.fog_color[0], "the colour picker's grey, made linear");
    }

    #[test]
    fn mist_height_fills_the_scene_until_lowered_and_lies_on_the_floor() {
        // A file from before has none: the fog fills the scene as it did.
        let mut look: Look = crate::io::read_over(&Look::default(), &serde_json::json!({ "fog": 0.5 })).unwrap();
        assert_eq!(look.fog_height, 1.0);
        let frame = Frame {
            cam_right: Vec3::X,
            cam_up: Vec3::Y,
            cam_forward: Vec3::NEG_Z,
            ortho_half_height: None,
            eye_offset: 0.0,
            orbit: 0.0,
            scene_min: Vec3::new(-1.0, 0.5, -2.0),
            scene_max: Vec3::new(3.0, 4.5, 2.0),
            model_size: 4.0,
            time: 0.0,
            gradient_background: false,
            smoothness: 0.4,
            shadow_size: 2048,
        };
        let whole = look.uniform(&frame);
        assert_eq!((whole.fog_at[3], whole.fog_color[3]), (0.0, 0.0), "the tracer's plain bell");
        // Lowered: laid at the bottom of the scene, thinning faster the lower.
        look.fog_height = 0.5;
        let half = look.uniform(&frame);
        assert_eq!(half.fog_color[3], 0.5, "at the floor's height");
        assert!(half.fog_at[3] > 0.0);
        look.fog_height = 0.0;
        let low = look.uniform(&frame);
        assert!((low.fog_at[3] - MIST_STEEPEST / 4.0).abs() < 1e-4, "by e in a thirtieth of the scene's height");
        assert!(low.fog_at[3] > half.fog_at[3]);
        // The rest of the fog is as it was, but thicker: some of what sank
        // gathers in the mist.
        assert_eq!((&low.fog[1..], &low.fog_at[..3]), (&whole.fog[1..], &whole.fog_at[..3]));
        assert!(low.fog[0] > half.fog[0] && half.fog[0] > whole.fog[0]);
        assert!((mist_gathered(&whole) - 1.0).abs() < 1e-6, "nothing gathers with no mist");
        // Easing off toward Whole Scene: nearly nothing at the top.
        assert!(mist_rate(0.99, 4.0, 3.0) < 1e-3);
        assert_eq!(mist_rate(1.0, 4.0, 3.0), 0.0);
        // A flat scene keeps the mist a sensible height.
        assert!(mist_rate(0.0, 0.0, 2.0).is_finite());
    }

    #[test]
    fn the_brightest_light_of_an_hdri_is_found_and_turned_to_the_side_asked() {
        // A dim sky with a sun a quarter of the way along and well up.
        let (w, h) = (128u32, 64u32);
        let mut pixels = vec![0.05f32; (w * h * 4) as usize];
        for (x, y) in [(32, 16), (33, 16), (32, 17), (33, 17)] {
            pixels[((y * w + x) * 4) as usize..][..3].copy_from_slice(&[500.0; 3]);
        }
        let sun = brightest_direction(&HdriImage { width: w, height: h, pixels }).unwrap();
        // u 0.25 is a heading of -90 degrees, v 0.25 45 degrees up.
        let heading = sun.z.atan2(sun.x).to_degrees();
        let up = sun.y.asin().to_degrees();
        assert!((heading + 90.0).abs() < 6.0 && (up - 45.0).abs() < 6.0, "{heading} {up}");

        let mut hdri = Look::default().hdri;
        hdri.brightest = Some(sun);
        let (forward, right) = (Vec3::NEG_Z, Vec3::X);
        for side in LightSide::ALL {
            hdri.aim = Some(side);
            hdri.settle_aim(forward, right);
            assert_eq!(hdri.aim, None, "done once");
            // Where the picture's sun lands in the world, turned back as
            // `hdri_uv` turns it.
            let turn = hdri.rotation.to_radians();
            let world = sun.z.atan2(sun.x) - turn;
            let at = Vec3::new(world.cos(), 0.0, world.sin());
            assert!(at.dot(side.toward(forward, right).normalize()) > 0.999, "{side:?}");
        }
        hdri.brightest = None;
        hdri.aim = Some(LightSide::Left);
        let before = hdri.rotation;
        hdri.settle_aim(forward, right);
        assert_eq!(hdri.rotation, before, "no picture: nothing to turn");
    }

    /// Translucency: off in a file from before it, off on resin and metal,
    /// its depth measured against the model, and each colour's reach a share
    /// of the deepest.
    #[test]
    fn light_under_the_surface_is_measured_against_the_model_and_off_where_it_means_nothing() {
        let sized = |model_size: f32| Frame {
            cam_right: Vec3::X,
            cam_up: Vec3::Y,
            cam_forward: Vec3::NEG_Z,
            ortho_half_height: None,
            eye_offset: 0.0,
            orbit: 0.0,
            scene_min: Vec3::ZERO,
            scene_max: Vec3::ONE,
            model_size,
            time: 0.0,
            gradient_background: false,
            smoothness: 0.4,
            shadow_size: 2048,
        };
        let frame = sized(2.0);
        // A file from before has none, and the depth and colour it would start with.
        let mut look: Look = crate::io::read_over(&Look::default(), &serde_json::json!({ "shadows": true })).unwrap();
        assert_eq!((look.translucency, look.translucency_depth), (0.0, translucency_depth()));
        assert_eq!(look.translucency_colour, translucency_colour());
        look.finish = Finish::None;
        assert_eq!(look.uniform(&frame).under, [0.0; 4], "off: the shaders skip it");

        look.translucency = 0.8;
        look.translucency_depth = 0.0;
        let shallow = look.uniform(&frame);
        assert_eq!(shallow.under[0], 0.8);
        assert!((shallow.under[1] - 2.0 * REACH_LEAST).abs() < 1e-6);
        look.translucency_depth = 1.0;
        assert!((look.uniform(&frame).under[1] - 2.0 * REACH_MOST).abs() < 1e-6);
        // Deeper with every step of the slider, and with the model's size.
        let mut last = 0.0;
        for step in 0..=10 {
            look.translucency_depth = step as f32 / 10.0;
            let reach = look.reach(&frame);
            assert!(reach > last);
            last = reach;
        }
        let big = sized(20.0);
        assert!((look.reach(&big) - 10.0 * look.reach(&frame)).abs() < 1e-4);

        // The deepest colour gets the whole reach, the others their share.
        look.translucency_colour = [1.0, 0.5, 0.25];
        let tint = look.uniform(&frame).under_tint;
        assert_eq!(tint[0], 1.0);
        assert!(tint[1] < 1.0 && tint[2] < tint[1] && tint[2] >= 0.02);
        look.translucency_colour = [0.0, 0.0, 0.0];
        let tint = look.uniform(&frame).under_tint;
        assert!(tint[..3].iter().all(|c| c.is_finite() && *c >= 0.02 && *c <= 1.0));

        for finish in Finish::ALL {
            look.finish = finish;
            let on = !matches!(finish, Finish::Resin | Finish::Metal);
            assert_eq!(look.translucent(), on, "{finish:?}");
            assert_eq!(look.uniform(&frame).under[0] > 0.0, on, "{finish:?}");
        }

        assert!(!look.volume_haze && !look.sample_bounces && !look.floor.ggx);
        look.finish = Finish::Resin;
        look.scatter_forward = 0.5;
        assert_eq!(look.uniform(&frame).under_tint[3], 0.0);
        look.volume_haze = true;
        let resin = look.uniform(&frame);
        assert_eq!(resin.under[2], 0.5);
        let clear = (-resin.under_tint[3] * resin.finish.v[0][3]).exp();
        assert!((clear - (1.0 - resin.finish.v[1][0])).abs() < 1e-5);
        look.resin.haze = 0.0;
        assert_eq!(look.uniform(&frame).under_tint[3], 0.0);
    }

    /// Each ready-made translucent material sets the whole look, and is
    /// known again afterwards until something of it is changed.
    #[test]
    fn a_ready_made_translucent_material_sets_the_plain_finish_and_is_known_again() {
        let ids: std::collections::HashSet<&str> = TRANSLUCENTS.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), TRANSLUCENTS.len());
        for (i, preset) in TRANSLUCENTS.iter().enumerate() {
            let mut opts = crate::doc::Options::default();
            opts.look.finish = Finish::Clay;
            opts.look.metallic = 0.7;
            assert_eq!(translucent_now(&opts), None);
            apply_translucent(&mut opts, preset);
            assert_eq!(opts.look.finish, Finish::None);
            assert_eq!(opts.look.metallic, 0.0);
            assert_eq!(opts.base_color, preset.colour);
            assert!(opts.look.translucent());
            assert_eq!(translucent_now(&opts), Some(i));
            opts.look.translucency_depth += 0.1;
            assert_eq!(translucent_now(&opts), None);
            for c in preset.colour.iter().chain(&preset.inner) {
                assert!((0.0..=1.0).contains(c));
            }
            assert!((0.0..=1.0).contains(&preset.depth) && (0.0..=1.0).contains(&preset.translucency));
            assert!(preset.description.ends_with('.'));
        }
        // By its name in a look written out as text.
        let mut opts = crate::doc::Options::default();
        apply_spec(&mut opts, "translucent=jade,translucencydepth=0.6", 1.0);
        assert_eq!(opts.base_color, TRANSLUCENTS[2].colour);
        assert_eq!(opts.look.translucency_depth, 0.6);
        apply_spec(&mut opts, "translucency=0.25", 1.0);
        assert_eq!(opts.look.translucency, 0.25);
    }

    /// Cast Light: as much as the glow would give in a file from before it,
    /// kept within its range, and read from a look written out as text.
    #[test]
    fn a_glows_cast_light_is_full_in_old_files_and_kept_in_range() {
        let mut old = serde_json::to_value(Look::default()).unwrap();
        assert!(old.as_object_mut().unwrap().remove("glow_cast").is_some());
        let mut look: Look = serde_json::from_value(old).unwrap();
        assert_eq!(look.glow_cast, 1.0);
        let frame = Frame {
            cam_right: Vec3::X,
            cam_up: Vec3::Y,
            cam_forward: Vec3::NEG_Z,
            ortho_half_height: None,
            eye_offset: 0.0,
            orbit: 0.0,
            scene_min: Vec3::ZERO,
            scene_max: Vec3::ONE,
            model_size: 2.0,
            time: 0.0,
            gradient_background: false,
            smoothness: 0.4,
            shadow_size: 2048,
        };
        // It is the painted glows' too, so it is there with the Look's glow off.
        assert!(!look.glow.on);
        assert_eq!(look.uniform(&frame).glow_light, [1.0, 0.0, 0.0, 0.0]);
        look.glow_cast = GLOW_CAST_MOST + 5.0;
        assert_eq!(look.uniform(&frame).glow_light[0], GLOW_CAST_MOST);
        look.glow_cast = -1.0;
        assert_eq!(look.uniform(&frame).glow_light[0], 0.0);

        let mut opts = crate::doc::Options::default();
        apply_spec(&mut opts, "glowcast=2.5", 1.0);
        assert_eq!(opts.look.glow_cast, 2.5);
        apply_spec(&mut opts, "glowcast=400", 1.0);
        assert_eq!(opts.look.glow_cast, GLOW_CAST_MOST);
    }

    #[test]
    fn an_oil_film_spans_its_thicknesses_and_stays_off_resin_and_old_files() {
        let mut look: Look = crate::io::read_over(&Look::default(), &serde_json::json!({ "shadows": true })).unwrap();
        assert_eq!((look.oil_slick, look.oil_colour, look.oil_swirl), (0.0, oil_colour(), oil_swirl()));
        let frame = Frame {
            cam_right: Vec3::X,
            cam_up: Vec3::Y,
            cam_forward: Vec3::NEG_Z,
            ortho_half_height: None,
            eye_offset: 0.0,
            orbit: 0.0,
            scene_min: Vec3::ZERO,
            scene_max: Vec3::ONE,
            model_size: 2.0,
            time: 0.0,
            gradient_background: false,
            smoothness: 0.4,
            shadow_size: 2048,
        };
        look.finish = Finish::None;
        assert_eq!(look.uniform(&frame).film, [0.0; 4], "off: the shaders skip it");
        look.oil_slick = 1.0;
        look.oil_colour = 0.0;
        assert_eq!(look.uniform(&frame).film[1], FILM_THINNEST);
        look.oil_colour = 1.0;
        let u = look.uniform(&frame);
        assert_eq!((u.film[0], u.film[1]), (1.0, FILM_THICKEST));
        assert_eq!(u.film[3], 2.0, "two swirls to a model this size");
        look.finish = Finish::Resin;
        assert_eq!(look.uniform(&frame).film, [0.0; 4], "resin is glass: no film on it");
    }

    #[test]
    fn a_strip_preset_makes_long_thin_softboxes_the_way_it_says() {
        let strips = LIGHTING.iter().position(|p| p.id == "strip_studio").unwrap();
        let bar = LIGHTING.iter().position(|p| p.id == "top_bar").unwrap();
        let frame = Frame {
            cam_right: Vec3::X,
            cam_up: Vec3::Y,
            cam_forward: Vec3::NEG_Z,
            ortho_half_height: None,
            eye_offset: 0.0,
            orbit: 0.0,
            scene_min: Vec3::splat(-1.0),
            scene_max: Vec3::splat(1.0),
            model_size: 2.0,
            time: 0.0,
            gradient_background: false,
            smoothness: 0.4,
            shadow_size: 2048,
        };
        let size = |u: &LookUniform, i: usize| {
            (Vec3::from_slice(&u.light_side[i][..3]).length(), Vec3::from_slice(&u.light_up[i][..3]).length())
        };
        let u = Look { lighting: strips, ..Look::default() }.uniform(&frame);
        let (across, up) = size(&u, 0);
        assert!(up > across * 5.0, "the key stands as a tall strip: {across} by {up}");
        let u = Look { lighting: bar, ..Look::default() }.uniform(&frame);
        let (across, up) = size(&u, 0);
        assert!(across > up * 5.0, "the key lies as a long bar: {across} by {up}");
        // The presets from before keep their shapes from the light's size.
        assert!(LIGHTING[..8].iter().all(|p| p.boxes.is_none()));
    }

    #[test]
    fn a_softbox_lights_the_subject_as_the_light_it_stands_for() {
        let look = Look { five_point: true, ..Look::default() };
        let frame = Frame {
            cam_right: Vec3::X,
            cam_up: Vec3::Y,
            cam_forward: Vec3::NEG_Z,
            ortho_half_height: None,
            eye_offset: 0.0,
            orbit: 0.0,
            scene_min: Vec3::splat(-1.0),
            scene_max: Vec3::splat(1.0),
            model_size: 2.0,
            time: 0.0,
            gradient_background: false,
            smoothness: 0.4,
            shadow_size: 2048,
        };
        let u = look.uniform(&frame);
        for i in 0..5 {
            assert_eq!(u.light_pos[i][3], 1.0, "light {i} is a softbox");
            let d = Vec3::from_slice(&u.light_dir[i][..3]);
            let c = Vec3::from_slice(&u.light_pos[i][..3]);
            let (side, up) = (Vec3::from_slice(&u.light_side[i][..3]), Vec3::from_slice(&u.light_up[i][..3]));
            let corners = [c - side - up, c + side - up, c + side + up, c - side + up];
            // At the middle of the scene, facing the light: what a direction
            // of the same intensity gives, nl = 1.
            let diffuse = crate::render::ltc_integral(d, d, Vec3::ZERO, glam::Mat3::IDENTITY, corners)
                * u.light_side[i][3]
                / std::f32::consts::TAU;
            assert!((diffuse - 1.0).abs() < 0.02, "light {i}: {diffuse}");
            // Turned 60 degrees from it: half, as the cosine has it.
            let away = (d.any_orthonormal_vector() * 3f32.sqrt() + d).normalize() * 1.0;
            let n = (d * 0.5 + d.cross(away).cross(d).normalize() * (3f32.sqrt() / 2.0)).normalize();
            let tilted = crate::render::ltc_integral(n, n, Vec3::ZERO, glam::Mat3::IDENTITY, corners)
                * u.light_side[i][3]
                / std::f32::consts::TAU;
            assert!((tilted - 0.5).abs() < 0.03, "light {i} at 60 degrees: {tilted}");
        }
    }

    #[test]
    fn softness_widens_the_key_light_and_zero_makes_it_a_point() {
        let mut look = Look::default();
        let frame = Frame {
            cam_right: Vec3::X,
            cam_up: Vec3::Y,
            cam_forward: Vec3::NEG_Z,
            ortho_half_height: None,
            eye_offset: 0.0,
            orbit: 0.0,
            scene_min: Vec3::splat(-1.0),
            scene_max: Vec3::splat(1.0),
            model_size: 2.0,
            time: 0.0,
            gradient_background: false,
            smoothness: 0.4,
            shadow_size: 2048,
        };
        let usual = look.uniform(&frame).shadow_soft[2];
        let expected = (look.preset().light_size.to_radians() * 0.5).tan();
        assert!((usual - expected).abs() < 1e-6);
        look.shadow_softness = 2.0;
        assert!(look.uniform(&frame).shadow_soft[2] > usual * 1.9);
        look.shadow_softness = 0.0;
        assert_eq!(look.uniform(&frame).shadow_soft[2], 0.0);
        // A bigger map has finer texels.
        let fine = look.uniform(&frame).shadow_params;
        let coarse = look.uniform(&Frame { shadow_size: 512, ..frame }).shadow_params;
        assert_eq!(fine[0] * 4.0, coarse[0]);
        assert!(fine[1] < coarse[1] && fine[2] < coarse[2]);
    }

    #[test]
    fn new_scenes_get_pbr_neutral_and_saved_ones_keep_their_curve() {
        assert_eq!(Look::default().tonemap, Tonemap::PbrNeutral);
        assert_eq!(Look::default().exposure, 0.0);
        // A scene from before: its curve as it was, and no change of exposure.
        let saved = serde_json::json!({ "tonemap": "Neutral", "bloom": false });
        let look: Look = crate::io::read_over(&Look::default(), &saved).unwrap();
        assert_eq!((look.tonemap, look.exposure, look.bloom), (Tonemap::Neutral, 0.0, false));
        // Each curve has its own number in the shader and its own place in the card.
        let mut numbers: Vec<f32> = Tonemap::ALL.iter().map(|t| t.shader_index()).collect();
        numbers.sort_by(f32::total_cmp);
        assert_eq!(numbers, [0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
        let mut opts = crate::doc::Options::default();
        apply_spec(&mut opts, "tonemap=soft_hdr", 1.0);
        assert_eq!(opts.look.tonemap, Tonemap::SoftHdr);
        let saved = serde_json::to_value(&opts.look).unwrap();
        let restored: Look = crate::io::read_over(&Look::default(), &saved).unwrap();
        assert_eq!(restored.tonemap, Tonemap::SoftHdr);
    }

    #[test]
    fn a_scene_saved_before_soft_shadows_reads_as_the_presets_own() {
        let look: Look = crate::io::read_over(&Look::default(), &serde_json::json!({ "shadows": false })).unwrap();
        assert_eq!(look.shadow_softness, 1.0);
        assert!(!look.shadows);
    }

    #[test]
    fn a_glow_colour_keeps_its_hue_where_the_glow_is_strongest_and_old_files_keep_the_preset() {
        // A glow saved before there was a Glow Colour: the preset's colours.
        let mut old = serde_json::to_value(Look::default()).unwrap();
        let glow = old["glow"].as_object_mut().unwrap();
        assert!(glow.remove("colour_on").is_some() && glow.remove("colour").is_some());
        glow.insert("on".into(), serde_json::json!(true));
        glow.insert("hue_shift".into(), serde_json::json!(0.3));
        let mut look: Look = serde_json::from_value(old).unwrap();
        assert!(!look.glow.colour_on);
        assert_eq!(look.glow.colour, glow_colour());
        look.glow.preset = GLOWS.iter().position(|p| p.id == "inner").unwrap();
        let p = &GLOWS[look.glow.preset];
        let before = look.pack_glow(1.0);
        assert_eq!(before.v[0], rgba(shift_hue(p.hot, 0.3), 1.0));
        assert_eq!(before.v[1], rgba(shift_hue(p.cool, 0.3), 1.0));

        // Deep red: both ends red, the hot one brighter, hue shift ignored.
        look.glow.colour_on = true;
        look.glow.colour = [0.8, 0.08, 0.02];
        let red = look.pack_glow(1.0);
        let (hot, cool) = (red.v[0], red.v[1]);
        assert_eq!([cool[0], cool[1], cool[2]], linear([0.8, 0.08, 0.02]));
        assert!(hot[0] > cool[0] * 1.5, "{hot:?} {cool:?}");
        assert!(hot[0] > hot[1] * 8.0 && hot[0] > hot[2] * 8.0, "hot stays red, not near white: {hot:?}");
        // The rest of the glow is the preset's still.
        assert_eq!(red.v[2..], before.v[2..]);
        // A blue stays blue: the warmth is a touch, not a turn of hue.
        look.glow.colour = [0.05, 0.2, 0.9];
        let blue = look.pack_glow(1.0).v[0];
        assert!(blue[2] > blue[1] * 2.0 && blue[2] > blue[0] * 4.0, "{blue:?}");
        // Black gives no light at all.
        look.glow.colour = [0.0; 3];
        assert_eq!(look.pack_glow(1.0).v[0], [0.0, 0.0, 0.0, 1.0]);
        // Off again: the preset's colours, the picked one kept for next time.
        look.glow.colour_on = false;
        assert_eq!(look.pack_glow(1.0), before);
    }
}

impl LookUniform {
    /// A CDF in the spare alpha channels. Square-root power and a uniform
    /// share keep dim fills and nearby panels in play. Only indirect rays
    /// use it, and only in rigs with more than two lights.
    fn light_distribution(&mut self) {
        let count = (self.light_params[0] as usize).min(MAX_LIGHTS);
        if count < 3 {
            return;
        }
        let lights = &mut self.light_color[..count];
        let weight = |c: &[f32; 4]| c[0].max(c[1]).max(c[2]).max(0.0).sqrt();
        let total: f32 = lights.iter().map(weight).sum();
        if total <= 0.0 || !total.is_finite() {
            return;
        }
        let mut end = 0.0;
        for c in lights.iter_mut() {
            end += 0.8 * weight(c) / total + 0.2 / count as f32;
            c[3] = end;
        }
        lights[count - 1][3] = 1.0;
    }
}

#[test]
fn bounce_distribution_keeps_fills_and_preserves_power() {
    let mut u = <LookUniform as bytemuck::Zeroable>::zeroed();
    u.light_params[0] = 5.0;
    for (c, k) in u.light_color.iter_mut().zip([9., 1., 0., 0.01, 4.]) {
        c[0] = k;
    }
    u.light_distribution();
    let mut previous = 0.0;
    for c in &u.light_color[..5] {
        assert!(c[3] > previous);
        previous = c[3];
    }
    assert_eq!(previous, 1.0);
    let mut estimate = 0.0;
    for i in 0..4096 {
        for stratum in 0..2 {
            let pick = ((i as f32 + 0.5) / 4096.0 + stratum as f32) * 0.5;
            let mut start = 0.0;
            for c in &u.light_color[..5] {
                if pick < c[3] {
                    estimate += f64::from(c[0] / (2.0 * (c[3] - start)));
                    break;
                }
                start = c[3];
            }
        }
    }
    assert!((estimate / 4096.0 - 14.01).abs() < 0.01);
}
