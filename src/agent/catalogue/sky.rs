//! Sun & Sky: daylight with no picture to load, the Lighting card's third way
//! of lighting beside the presets and My Lights (look/sky.rs). Answered by
//! `app/bridge/sky.rs`.
//!
//! The settings are part of the look, so of the scene file. `sun_sky` and
//! `lighting` say what they are.

use super::super::Command;
use super::{flag, number, text};

pub static COMMANDS: &[Command] = &[Command {
    name: "sun_sky",
    area: "look",
    about: "Sun & Sky: daylight, the sun and a blue sky lighting the model in place of the preset's lights or your \
            own (lights with use \"preset\" or \"own\" goes back to them), with no picture to load. The sun is one \
            light far away: it casts the viewport's shadow, and in Rendered View and ray traced or path traced \
            pictures a true shadow, crisp on a clear day and softer with haze. The sky (Preetham's daylight model) \
            gives the soft light from round about, what the model reflects, and the backdrop; it stands in for an \
            HDRI while on, and the HDRI comes back as it was when it goes off. Fog is lit by the sun too. With no \
            settings, says how it is set: the time and how high the sun stands, where it comes from, its size and \
            light. Only what is given changes; a number outside its range is brought into it, and the reply says so. \
            Every change is one undo step, named for what it was (the answer says so): undo puts the daylight, or \
            the lights there were before it, back as they were.",
    settings: &[
        flag("on", "Light the model with daylight (true), or go back to the preset's lights or your own (false)."),
        number(
            "time_of_day",
            "Time of Day in hours, 6 (sunrise) to 18 (sunset): how high the sun stands. Low and warm with long shadows \
             near 6 and 18, high and white at 12. Morning and afternoon at the same distance from noon look alike.",
        ),
        text("clock", "Time of Day as a clock reads, in place of time_of_day: \"9:30 am\", \"17:45\", \"5 pm\", \"noon\", \"sunrise\" or \"sunset\"."),
        number(
            "sun_direction",
            "Which way the sun comes from round the model, in degrees: 0 in front (where the front view looks from), \
             90 the right, 180 behind (a rim of light), -90 the left. It stays put while the view turns.",
        ),
        number("haze", "0 a clear day (crisp shadows, a deep blue sky) to 1 a hazy one (soft shadows, a pale sky)."),
        number("brightness", "The sun and the sky together, 0 to 2 (the same Brightness the lighting command sets). 1 is about as bright as the Studio preset."),
        flag("sky_behind", "The sky shows behind the model (true, as it starts), or the background set under environment stays."),
        flag("with_my_lights", "Your own lights (lights, add_light) shine beside the sun: up to seven of them, after the sun."),
        flag("shadows", "The sun casts a shadow (the same switch the lighting command sets)."),
    ],
}];
