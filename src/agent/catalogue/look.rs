//! Look: how the viewport and Render Picture show the model. The matcap, the
//! surface finishes, lighting, the HDRI environment, the colour LUT and the
//! post effects, and Render Picture. Answered by `app/bridge/look.rs`.
//!
//! The look is part of the scene file (the matcap and the quality settings
//! are the app's own). `look_info` says what is set and what can be set.

use super::super::{Command, Kind, Setting};
use super::{choice, flag, number, text};

pub const LIGHTING: &[&str] = &["studio", "softclay", "highkey", "vibrant", "cinematic", "golden", "moody", "dramatic", "strip_studio", "rim_strips", "neon_strips", "top_bar"];
pub const FINISHES: &[&str] = &["none", "lure", "metal", "clay", "wood", "resin"];
pub const TRANSLUCENTS: &[&str] = &["skin", "wax", "jade", "marble"];
pub const TONEMAPS: &[&str] = &["pbr_neutral", "soft_hdr", "agx", "aces", "neutral", "none"];

// The 360 loop's settings, which `turntable` sets and `record_turntable` takes too.
const LOOP_SPEED: Setting = number(
    "speed",
    "Degrees per second, 5 to 180. Also how long a recorded loop is: one turn takes 360 / speed seconds.",
);
const LOOP_REVERSE: Setting = flag("reverse", "Turn the other way.");
const LOOP_WIDTH: Setting = number(
    "width",
    "The loop's picture width in pixels, 64 to 8192 (the card offers 1920 x 1080, 1080 x 1080, 1080 x 1920 and 3840 x 2160).",
);
const LOOP_HEIGHT: Setting = number("height", "The loop's picture height in pixels, 64 to 8192.");
const LOOP_FPS: Setting = number("fps", "Frames per second of the loop, 1 to 120 (the card offers 24, 30 and 60).");
const LOOP_SAMPLES: Setting = number(
    "samples",
    "Samples per picture: 1, 16, 64 or 256 (the nearest is used). More gives smoother edges and shadows, and less grain when path traced.",
);
const LOOP_FORMAT: Setting =
    choice("format", &["video", "pictures"], "One MP4 video, or a folder of numbered PNG pictures.");
const LOOP_PATH_TRACED: Setting = flag(
    "path_traced",
    "Path trace every picture, as render_picture's path_traced does, on a graphics card that has ray tracing: at least 16 \
     samples a picture (64 is a good start), denoised as the Render Picture card is set. Much slower to record. Lit \
     shading only: a matcap is never path traced, so switch it off first.",
);

pub static COMMANDS: &[Command] = &[
    Command {
        name: "look_info",
        area: "look",
        about: "What the look is now (finish and its preset, lighting, environment, effects, matcap) and what can \
                be chosen: the matcaps, the preset names of each finish and of the glow, the lighting presets. \
                finish.glow.painted says how a glow painted on as a material fared in the last path-traced picture: \
                \"small\" (a small part of the scene: aimed at as a light), \"wide\" (spread over much of it: left to \
                the bounces, which light as well for less) or \"none\" (nothing painted glows in the picture); \
                painted_check_ms is how long finding that out took the last time the paint, the objects or the glow changed.",
        settings: &[],
    },
    Command {
        name: "matcap",
        area: "look",
        about: "Choose the matcap (the picture the surface is shaded with) or switch matcap shading off for plain \
                lit shading. With path, a picture is copied into the matcap folder and used. Only what is given \
                changes.",
        settings: &[
            Setting { name: "matcap", kind: Kind::NameOrNumber, about: "The matcap's name or number, from look_info. It switches matcap shading on." },
            flag("on", "Matcap shading on or off. Off is plain lit shading, which the finishes and lighting use."),
            text("path", "The full path of a .png or .jpg on this computer's own drives to import as a matcap and use. Never opens a file box."),
            number("intensity", "Matcap intensity, 0 to 3. Default 1."),
            number("tint", "How much the base colour tints it, 0 to 1."),
        ],
    },
    Command {
        name: "finish",
        area: "look",
        about: "The surface finish: None (the matcap or plain lit shading), Lure Plastic, Metal, Clay, Wood or \
                Resin, with a preset of it, the Glow layer, and Translucency (light under the surface: skin, wax, \
                jade, marble). Only what is given changes. A finish needs matcap \
                shading off to show, which picking one does for you. Pattern sizes are measured against the model's size \
                when a preset is picked. finish_adjust changes the finish's own sliders.",
        settings: &[
            choice("finish", FINISHES, "The finish to use."),
            text("preset", "A preset of that finish by name, as look_info lists them, such as \"patina\" or \"jade_glass\". Picking one resets the finish's sliders to its own."),
            flag("glow", "The Glow layer on or off (light the surface gives off; Bloom turns it into a halo)."),
            text("glow_preset", "A glow preset by name, including seams for segmented luminous channels, as look_info lists them. It switches the glow on."),
            Setting { name: "glow_colour", kind: Kind::Colour, about: "The glow's own colour in place of its preset's, [red, green, blue] each 0 to 255, or \"#rrggbb\" (Own Colour on the card). Where the glow is strongest it stays this colour, a little brighter and warmer, instead of going white: deep red [200, 20, 5] with the inner preset gives molten rock glowing only in the recesses. Giving it switches Own Colour on; it does not switch the glow on. Picking a glow_preset keeps it." },
            flag("glow_own_colour", "Own Colour on or off: false goes back to the preset's colours (turned by hue_shift), keeping the colour for next time. hue_shift does nothing while it is on."),
            number("cast_light", "Cast Light: how strongly glows (the Glow layer, and glows painted on as materials) light what is round them in a Path Traced picture and in Rendered View: the model, the floor when it is on, the fog. 0 (the glow only shows) to 20; 1 is as much as a glow that bright would give, and small glows (eyes, runes) often want 5 to 20 to light what is round them plainly."),
            number("metallic", "Metallic, 0 to 1 (plain lit shading)."),
            number("smoothness", "Smoothness, 0 to 1 (plain lit shading)."),
            number("normal_strength", "Depth of the fine surface bump, 0 to 2."),
            number("normal_scale", "Scale of the fine surface bump, 1 to 300."),
            number("lacquer", "A clear glossy coat over any finish but resin, 0 (none) to 1 (a full wet coat)."),
            number("lacquer_gloss", "How glossy the lacquer is, 0 (satin) to 1 (mirror)."),
            number("brushed", "Brushed grooves that stretch highlights into streaks, 0 (none) to 1 (strong); any finish but resin."),
            choice("brushed_way", &["follow_shape", "straight", "around"], "Which way the grooves run: along each part (tubes, ribs), straight up the object, or round its upright axis (lathe-turned)."),
            number("oil_slick", "A thin film over any finish but resin, 0 (none) to 1: rainbow colours in the shine, as oil on water or heat-tinted metal."),
            number("oil_colour", "The film's thickness, 0 to 1, which picks its colours: straw, bronze, purple, blue (heat-blued steel near 0.4), then gold, pink, green."),
            number("oil_swirl", "How much the film's colours wander over the surface, 0 (an even tint) to 1 (oil swirls)."),
            choice("translucent", TRANSLUCENTS, "A ready-made translucent material for the whole model: the plain finish in its colour and shine, with light going under the surface. Not with finish or preset; the other settings given change it after."),
            number("translucency", "How much of the matte light goes under the surface and comes back out somewhere else, 0 (none) to 1 (all), as in skin, wax, jade and marble: softer shadows, thin parts glow. On any finish but metal and resin. Shows in full in a Path Traced picture and in Rendered View."),
            number("caustics", "Fraction of light focused through resin onto an enabled floor in path tracing, 0 to 1."),
            number("scratches", "Fine surface scuffs, 0 to 1."),
            number("fingerprints", "Fingerprint ridges in reflections, 0 to 1."),
            number("roughness_variation", "Uneven polish, 0 to 1."),
            number("wear_scale", "Size of surface imperfections, 0.25 to 4, default 1."),
            flag("volume_haze", "Scatter light inside path traced resin according to thickness."),
            number("scatter_forward", "Forward scattering inside translucent surfaces, 0 to 0.75. Zero is isotropic."),
            number("translucency_depth", "How deep that light gets, 0 (a hair's breadth) to 1 (a good part of the model's size). Skin about 0.2, marble 0.3, wax 0.5. Default 0.3."),
            Setting { name: "translucency_colour", kind: Kind::Colour, about: "The colour of the light that gets deepest, [red, green, blue] each 0 to 255, or \"#rrggbb\": red under skin, warm yellow in wax." },
            Setting { name: "colour", kind: Kind::Colour, about: "The base colour, [red, green, blue] each 0 to 255, or \"#rrggbb\"." },
        ],
    },
    Command {
        name: "finish_adjust",
        area: "look",
        about: "Adjust the sliders of a finish (or the Glow) on top of its preset, as {\"gloss\": 0.5, ...}. The names \
                are the card's: lure: flake_size, flake_amount, sparkle, translucency, gloss; metal: exposure, \
                edge_wear, burnish, wash, grime, oxidation, heat_tint, detail, pattern_size, gloss, seed, weathering; clay: gloss, wetness, subsurface, recess, \
                detail, grain, tool_marks; wood: grain, grain_scale, edge_wear, patina, detail, sheen, cracks, seed, \
                weathering; resin: \
                clarity, haze, frost, gloss; glow: intensity, coverage, rim, pattern_size, speed, pulse, dim, \
                hue_shift, cast_light. A value outside the card's range is brought into it.",
        settings: &[
            choice("finish", &["lure", "metal", "clay", "wood", "resin", "glow"], "The finish whose sliders to set. Default: the one in use."),
            Setting { name: "values", kind: Kind::Fields, about: "Required. The sliders by name and their new values." },
        ],
    },
    Command {
        name: "lighting",
        area: "look",
        about: "The lights: a preset (key, fill and rim, with kicker and top for five-point), their brightness and \
                turn, whether they follow the camera, shadows, and Steady Lighting. Only what is given changes. \
                Renders and recordings are always drawn at full quality.",
        settings: &[
            choice("preset", LIGHTING, "The lighting preset."),
            number("brightness", "0 to 2. Default 1."),
            number("rotation", "Spin the whole rig about the model, -180 to 180 degrees."),
            flag("follow_camera", "Lights locked to the camera (the key from the upper left of the view) or fixed in the world."),
            flag("five_point", "Five lights (kicker and top added) instead of three."),
            flag("shadows", "The key light casts a soft shadow."),
            number("light_size", "How big the lights are against the preset's own, 0 (points: crisp shadows) to 4."),
            flag("sample_bounces", "Sample two studio lights on indirect bounces in a rig of three or more. Can add noise."),
            flag("softboxes", "Light with softboxes, giving long soft highlights on gloss, instead of plain directions."),
            flag("ambient_occlusion", "Darken creases and contacts."),
            flag("contact_shadows", "Crisp shadows in fine creases, drawn when the picture holds still."),
            flag("steady", "Steady Lighting: draw every frame the same way, moving or still, so the lighting never shifts when moving stops."),
        ],
    },
    Command {
        name: "environment",
        area: "look",
        about: "The backdrop and the world round the model: an HDRI picture that lights and reflects, the gradient \
                or plain background, the shadow floor, and fog or a low mist (Mist Height; previewed in the view, in full with beams in Path Traced renders). Only what is given changes.",
        settings: &[
            text("hdri", "The full path of an .hdr, .exr, .png or .jpg environment picture to light the scene with. Never opens a file box."),
            flag("hdri_on", "Light with the HDRI (once one is loaded)."),
            flag("clear_hdri", "Drop the HDRI."),
            flag("hdri_background", "Show the HDRI behind the model."),
            flag("hdri_shadows", "HDRI Casts Shadows: in Path Traced renders and Rendered View the HDRI's own lights (sun, window, studio panels) light the model from where they are and cast their shadows. Off, it lights matte surfaces as an even glow. Default on."),
            number("hdri_rotation", "Turn the light about the model, 0 to 360 degrees."),
            choice("hdri_aim", &["left", "front", "right", "back"], "Turn the HDRI so its brightest light (sun, window) shines from that side of the current view: front lights the side seen, back makes a rim light. Sets hdri_rotation."),
            number("hdri_exposure", "0 to 4."),
            number("hdri_ambient", "0 to 3."),
            number("hdri_reflection", "0 to 1."),
            flag("gradient", "A gradient background, instead of plain."),
            Setting { name: "background", kind: Kind::Colour, about: "The plain background colour (the bottom of the gradient), [red, green, blue] each 0 to 255, or \"#rrggbb\"." },
            Setting { name: "background_top", kind: Kind::Colour, about: "The top of the gradient." },
            flag("floor", "The shadow-catching floor under the model."),
            number("floor_shadow", "How dark the model's shadow on the floor gets, 0 to 1."),
            number("floor_reflection", "How strongly the floor reflects the model, 0 to 1."),
            flag("floor_ggx", "Use GGX rough reflections on a path traced floor."),
            number("floor_blur", "How blurred the reflection is, 0 (a mirror) to 1."),
            number("fog", "Haze round the model, lit by the lights and cut into beams by the model's shadows, 0 (none) to 1 (thick). The lit viewport previews spotlight cones. Path Traced renders and Rendered View include shadows in the fog. 0.2 to 0.4 is a haze. Beams show best with a light behind the model."),
            number("fog_spread", "How far the fog reaches round the model, in model sizes, 0.25 to 6."),
            number("fog_toward_lights", "How much brighter the fog is looking toward a light, 0 (same every way) to 0.95 (a bright halo and strong beams)."),
            Setting { name: "fog_colour", kind: Kind::Colour, about: "The fog's colour, [red, green, blue] each 0 to 255, or \"#rrggbb\"." },
            number("mist_height", "Mist Height: how high the fog reaches, 1 (the default) fills the whole scene, lower lays it down as a mist on the floor that thins out going up (0 the lowest, hugging the floor). The mist lies at the bottom of the scene with the floor off too. Numbers outside 0 to 1 are brought into it."),
        ],
    },
    Command {
        name: "effects",
        area: "look",
        about: "The picture's post effects: tone curve, exposure, bloom, vignette, depth of field, colour grading, \
                film grain, sharpening and a colour LUT. Only what is given changes.",
        settings: &[
            choice("tonemap", TONEMAPS, "The display tone curve. Use soft_hdr to retain detail in intense reflections."),
            number("exposure", "Brightness of the whole picture in stops, -4 to 4."),
            flag("bloom", "A halo round bright and glowing areas."),
            number("bloom_intensity", "0 to 3."),
            number("bloom_threshold", "0 to 2."),
            flag("vignette", "Darken the corners."),
            number("vignette_intensity", "0 to 1."),
            flag("depth_of_field", "Blur what is nearer or farther than the focus distance."),
            number("focus_distance", "0.1 to 10 (the Unity app's scale)."),
            number("aperture", "The f-number, 1 to 32: lower blurs more."),
            flag("focus_pivot", "With physical_lens, keep the orbit pivot sharp as the camera moves."),
            flag("physical_lens", "Use a nine-blade thin lens with depth of field in Rendered View and path-traced renders."),
            flag("grading", "Colour adjustment on."),
            number("saturation", "-100 to 100, with grading on."),
            number("contrast", "-100 to 100, with grading on."),
            number("film_grain", "0 to 1."),
            number("sharpen", "0 to 1."),
            text("lut", "The full path of a .cube colour table to grade the picture by. Never opens a file box."),
            flag("clear_lut", "Drop the colour table."),
            number("lut_strength", "How much of the table's grading shows, 0 to 1."),
        ],
    },
    Command {
        name: "rendered_view",
        area: "look",
        about: "Rendered View: show the viewport itself as a Path Traced render, live (the Rendered View switch on \
                the bottom bar), on a graphics card that has ray tracing. The view starts grainy and refines while \
                nothing changes; it starts again when the camera or the look changes, and the ordinary viewport \
                shows while the model itself is changing. screenshot then shows the traced picture, so a look can be \
                tuned by eye without writing a file each time; render_picture still makes the finished PNG. Lit \
                shading only: the Look's finish shows in place of the matcap while it is on. Only what is given changes.",
        settings: &[
            flag("on", "Rendered View on or off. Default: the other one from what it is now."),
            number("samples", "How many samples the view refines to, 1 or more (16, 64, 128, 256 or 1024 are the card's). It is the Render Picture card's Samples, which renders use too."),
            flag("denoise", "Reduce grain during refinement and apply full denoising at the end. Also sets Denoise for Render Picture."),
            flag("wait", "Answer only once the view has all its samples (90 seconds at most), so a screenshot taken next shows the finished picture. Default: true."),
        ],
    },
    Command {
        name: "render_picture",
        area: "look",
        about: "Render Picture: draw the view as it is now, refined over many samples, and save it as a PNG; answers \
                when the file is written, with its path. It uses the camera as it is, the look, and the viewport's \
                shape unless shape, or width and height, give it another: the picture then shows the middle of \
                the view that has that shape. A render takes seconds to minutes (more samples and ray tracing take longer); if the answer \
                times out the render carries on and finishes, and the file appears in the Pictures folder \
                (look_info's render_picture says how far it has got meanwhile).",
        settings: &[
            choice("shape", &["viewport", "16:9", "1:1", "9:16"], "The picture's shape: the viewport's own, or widescreen (1920 x 1080 at scale 1), square (1080 x 1080) or upright (1080 x 1920). Default: the card's setting (viewport)."),
            number("scale", "Times the viewport's size, or the shape's own, 1 to 4. Default: the card's setting (2)."),
            number("width", "With height: the picture's exact size in pixels, 64 to 8192 each, instead of shape and scale."),
            number("height", "With width: the picture's exact height in pixels."),
            number("samples", "How many samples to refine over, 1 or more (16, 64, 128, 256 or 1024 are the card's). Default: the card's setting (256)."),
            flag("transparent", "Leave the backdrop out: the PNG is see-through where the model is not."),
            flag("ray_traced", "Trace real light, on a graphics card that has ray tracing. Default: the card's setting."),
            flag("path_traced", "Trace all the light, every bounce, as Blender's Cycles does (slowest, most real; implies ray_traced). Off with ray_traced on gives the quicker ray traced picture. Default: the card's setting."),
            flag("denoise", "With path_traced: smooth away the grain left once the samples are in, keeping edges and detail sharp (a clean picture from far fewer samples). Default: the card's setting (on)."),
            flag("intel_denoiser", "With denoise: use Intel's Open Image Denoise (cleaner, glass included; a moment slower) where its files are beside the app, the built-in denoiser otherwise. Default: the card's setting (on)."),
            flag("stop_when_clean", "With path_traced: work area by area, each part of the picture taking samples only until it is clean enough (samples are then the most any part takes), so the simple parts finish early and the time goes to the hard ones. With Intel's denoiser to come, a plain part (open fog before the backdrop or a bare floor) is also clean once its denoised picture has stopped changing. The answer says how many samples the areas took, and how many times and for how long the picture was looked at. Default: the card's setting (on)."),
            flag("sample_map", "With path_traced and stop_when_clean: also save a grey picture of how many samples each area took (black few, white all of them), beside the render as \"<name> samples.png\"; the answer gives its path. Shows where the hard parts of a picture are."),
            text("path", "The full path of the .png to write on this computer's own drives. Default: a new name in Pictures\\Sculpt."),
        ],
    },
    Command {
        name: "turntable",
        area: "look",
        about: "The Turntable card: spin the view round the model, and set up the 360 loop that record_turntable \
                records. Only what is given changes. Answers how it is set and, while a loop records, how far that \
                has got.",
        settings: &[
            flag("spin", "Turn the view round the model, like a turntable (the O key). Not while a loop records."),
            LOOP_SPEED,
            LOOP_REVERSE,
            LOOP_WIDTH,
            LOOP_HEIGHT,
            LOOP_FPS,
            LOOP_SAMPLES,
            LOOP_FORMAT,
            LOOP_PATH_TRACED,
            flag("temporal", "Stabilize denoised path traced frames with surface reprojection. Skips fog, depth of field and large camera jumps."),
        ],
    },
    Command {
        name: "record_turntable",
        area: "look",
        about: "Record a 360 loop (the Turntable card's Record 360 Loop): exactly one turn round the model from the \
                view as it is now, seamless, as an MP4 or numbered PNG pictures, with the look as it is. It takes \
                turntable's loop settings too, for this recording alone (the card's stay as they were). Answers when the loop is written, with where it \
                is; a long one (path traced, 4K) answers after about 100 seconds with how far it has got and carries \
                on by itself: run it again to wait for the rest. The panels hide while it records, and the view \
                ends where it began.",
        settings: &[
            LOOP_SPEED,
            LOOP_REVERSE,
            LOOP_WIDTH,
            LOOP_HEIGHT,
            LOOP_FPS,
            LOOP_SAMPLES,
            LOOP_FORMAT,
            LOOP_PATH_TRACED,
            flag("temporal", "Stabilize denoised path traced frames with surface reprojection. Skips fog, depth of field and large camera jumps."),
            text("path", "Where to write it, a full path on this computer's own drives: a new .mp4 file for a video, or a new or empty folder for pictures (which also picks the format). Default: a new name in the recordings folder."),
            flag("wait", "Answer only when the loop is written (or after about 100 seconds, with how far it has got). Default: true. False answers as soon as it has started."),
            flag("cancel", "Stop the loop being recorded now, and keep none of it."),
        ],
    },
];
