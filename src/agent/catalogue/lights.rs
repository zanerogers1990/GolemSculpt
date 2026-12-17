//! My Lights: lights the user places in place of a lighting preset's (the
//! Lighting card, look/lights.rs). Answered by `app/bridge/lights.rs`.
//!
//! The lights are part of the look, so of the scene file. `lights` and
//! `look_info` say what they are.

use super::super::{Command, Kind, Setting};
use super::{choice, flag, name_or_number, number, text};

const LIGHT: Setting = name_or_number("light", "Required. Which light: its number in the list (from 1) or its name, as lights gives them.");
const NAME: Setting = text("name", "What to call it. No two lights share a name, and a name is not a number.");
const ON: Setting = flag("on", "On, or off: an off light gives no light but keeps its place and settings.");
const AROUND: Setting = number(
    "around",
    "Where it stands round the model, in degrees: 0 in front of the model (where the front view looks from), 90 to the \
     right, 180 behind, -90 to the left. With follow_camera on, round the view instead: 0 from the camera, 90 from the right of the picture.",
);
const HEIGHT: Setting = number("height", "How high it stands, -90 to 90 degrees: 0 level with the model, 90 straight overhead, below 0 from underneath.");
const AIM_AT: Setting = Setting {
    name: "aim_at",
    kind: Kind::Numbers,
    about: "Stand the light where it shines straight onto the point of the model at this place on screen, [x, y] each 0 to 1 \
            (as pick takes them). Not with around, height, highlight_at or aim_point.",
};
const HIGHLIGHT_AT: Setting = Setting {
    name: "highlight_at",
    kind: Kind::Numbers,
    about: "Stand the light where its shine (the bright highlight on a glossy surface) shows at this place on screen, \
            [x, y] each 0 to 1, as the model is seen now.",
};
const AIM_POINT: Setting = Setting {
    name: "aim_point",
    kind: Kind::Numbers,
    about: "Stand the light where it shines straight onto this point of the model's surface, [x, y, z] in the world (as pick answers).",
};
const BRIGHTNESS: Setting = number("brightness", "How strong it is, 0 to 5. 1 is about a preset's key light; a fill is nearer 0.4.");
const COLOUR: Setting = Setting { name: "colour", kind: Kind::Colour, about: "Its colour, [red, green, blue] each 0 to 255, or \"#rrggbb\"." };
const SIZE: Setting = number(
    "size",
    "How big the light is, in degrees across as seen from the model, 0.1 to 150 (its longer side). Small (1 to 5) is a \
     bare bulb or the sun: crisp shadows, tight highlights. Big (30 to 90) is a large softbox: soft shadows, broad highlights.",
);
const SHAPE: Setting = choice("shape", &["square", "tall", "wide"], "Its shape at the size it has: square, or a strip light standing up (tall) or lying down (wide), an eighth as wide as it is long.");
const SPOT: Setting = flag("spotlight", "Focus a local light on its target. Use aim_at or aim_point to choose a detail. Off restores the panel.");
const CONE: Setting = number("cone_angle", "Full spotlight opening in degrees, 3 to 150.");
const FEATHER: Setting = number("feather", "Fraction of the cone softened at its edge, 0 to 1.");
const BEAM: Setting = number("beam", "Spotlight scattering in atmospheric fog, 0 to 8. Default 1. Enable fog with environment.");
const LOCAL: Setting = flag("local", "Place a panel near the model. Use aim_at, highlight_at or aim_point to pick its target. Off restores studio lighting.");
const DISTANCE: Setting = number("distance", "Local panel distance from its target in scene radii, 0.05 to 3. Target brightness stays fixed as distance changes.");
const CENTER_TARGET: Setting = flag("center_target", "Reset the local panel target to the scene center before aiming.");
const WIDE: Setting = number("wide", "Its exact width in degrees, 0 to 150, in place of size and shape.");
const TALL: Setting = number("tall", "Its exact height in degrees, 0 to 150, in place of size and shape.");
const VIEWPORT_SHADOW: Setting = flag(
    "viewport_shadow",
    "True makes this the light whose shadow the plain viewport draws: it can draw one (the first light's, until another is      chosen). Rendered View and ray traced or path traced pictures draw every light's shadow whatever this says.",
);

pub static COMMANDS: &[Command] = &[
    Command {
        name: "lights",
        area: "look",
        about: "My Lights: your own lights in place of a lighting preset's, up to eight. With no settings, lists them: \
                each one's number, name, on or off, where it stands (around and height in degrees, and the direction \
                toward it), brightness, colour, size and shape, and which casts the viewport's shadow. use switches \
                between the preset's lights and your own; the first time, your own start as a copy of the preset's \
                as they stand, so nothing in the picture changes. Each light shows in every way of drawing: the \
                viewport, Rendered View, and ray traced and path traced pictures, where every light casts its own \
                shadow (the plain viewport draws one shadow: the first light's, or the one change_light's viewport_shadow chose). The preset stays as what is \
                round them: its soft light from the sky and ground, and how dark shadows get. lighting still sets \
                brightness, rotation, shadows and softboxes for all of them. Every change to your lights is one undo \
                step, named for what it was (the answer says so, and get_state's undo_next names the step undo would \
                take back): undo puts the lights back as they were, redo brings the change again.",
        settings: &[
            choice("use", &["preset", "own"], "Light the model with the preset's lights, or with your own. Your own are kept while the preset is in use."),
            flag("copy_preset", "True replaces your lights with a copy of the lighting preset's as they stand now (three, or five with five_point)."),
            flag("follow_camera", "Your lights turn with the view (true), or stay where they were put round the model while the view turns (false, as they start). Switching it moves nothing at that moment."),
            number("light_from_around", "How much of the preset's soft light from the sky and ground lights the model, and of what it reflects of them, 0 to 2. 1 is as the preset has it; 0 leaves only your lights (an HDRI that is on lights from around in its place)."),
            flag("put_back", "True puts the light last removed back in the list."),
        ],
    },
    Command {
        name: "add_light",
        area: "look",
        about: "Add a light of your own and set it up in one go (switching to your own lights if the preset's are in \
                use). With nothing given it is white, brightness 1, 10 degrees across, from the upper side of the \
                view where no light stands yet. Eight lights is the most.",
        settings: &[NAME, ON, AROUND, HEIGHT, AIM_AT, HIGHLIGHT_AT, AIM_POINT, BRIGHTNESS, COLOUR, SIZE, SHAPE, WIDE, TALL, LOCAL, SPOT, CONE, FEATHER, BEAM, DISTANCE, CENTER_TARGET, VIEWPORT_SHADOW],
    },
    Command {
        name: "change_light",
        area: "look",
        about: "Change one of your own lights: move it (by its angles, or by the spot on the model it should light), \
                rename it, switch it on or off, or set its brightness, colour, size and shape. Only what is given changes.",
        settings: &[LIGHT, NAME, ON, AROUND, HEIGHT, AIM_AT, HIGHLIGHT_AT, AIM_POINT, BRIGHTNESS, COLOUR, SIZE, SHAPE, WIDE, TALL, LOCAL, SPOT, CONE, FEATHER, BEAM, DISTANCE, CENTER_TARGET, VIEWPORT_SHADOW],
    },
    Command {
        name: "remove_light",
        area: "look",
        about: "Take one of your own lights out of the list. undo brings it back, and so does lights with put_back true (the last one removed).",
        settings: &[LIGHT],
    },
];
