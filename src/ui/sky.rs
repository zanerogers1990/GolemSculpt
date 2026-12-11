//! Sun & Sky on the Lighting card (look/sky.rs): daylight with a handful of
//! plain controls, in place of the preset's rows or My Lights'.

use super::look::{choice, two};
use super::theme::{self, ACCENT};
use super::tip;
use crate::doc::Options;
use crate::look::{self, sky};

/// Time of Day as the slider shows it: the clock, and how high the sun is.
fn time_readout(time: f32) -> String {
    let s = sky::SkySettings { time, ..Default::default() };
    format!("{} ({:.0}\u{b0} up)", sky::clock(time), s.sun_height())
}

fn direction_readout(degrees: f32) -> String {
    format!("{degrees:.0}\u{b0} {}", sky::side_words(degrees))
}

fn haze_readout(haze: f32) -> String {
    let word = match haze {
        h if h < 0.2 => "clear",
        h if h < 0.5 => "light haze",
        h if h < 0.8 => "hazy",
        _ => "very hazy",
    };
    format!("{} {word}", two(haze))
}

/// The Sun & Sky rows.
pub(super) fn rows(ui: &mut egui::Ui, o: &mut Options) {
    let tips = o.tooltips;
    let look = &mut o.look;
    theme::hint(ui, "Daylight: the sun and a blue sky light the model, with no picture to load.");
    let s = &mut look.sky;
    tip(
        theme::slider(ui, "Time of Day", &mut s.time, sky::SUNRISE..=sky::SUNSET, time_readout),
        tips,
        "How high the sun stands: low and warm at sunrise (6 am) and sunset (6 pm), with long shadows; high and white \
         at midday, with short ones. Which way it comes from is Sun Direction.",
    );
    tip(
        theme::slider(ui, "Sun Direction", &mut s.direction, -180.0..=180.0, direction_readout),
        tips,
        "Which way the sun comes from round the model: 0 in front, 90 from the right, 180 from behind (a rim of light), \
         -90 from the left. It stays put while you turn the view.",
    );
    tip(
        theme::slider(ui, "Haze", &mut s.haze, 0.0..=1.0, haze_readout),
        tips,
        "How clear the air is. Clear gives crisp shadows and a deep blue sky; hazy gives soft shadows and a pale, \
         milky sky.",
    );
    tip(
        theme::slider(ui, "Brightness", &mut look.brightness, 0.0..=look::MAX_BRIGHTNESS, two),
        tips,
        "Brightens or dims the sun and the sky together. 1 is about as bright as the Studio preset.",
    );
    let s = &mut look.sky;
    tip(
        theme::checkbox(ui, &mut s.behind, "Show the Sky Behind", ACCENT()),
        tips,
        "The sky shows behind the model. Off, the background stays as it is set under Backdrop & Effects; the sky \
         still lights the model.",
    );
    tip(
        theme::checkbox(ui, &mut look.shadows, "Shadows", ACCENT()),
        tips,
        "The sun casts a shadow: soft-edged in the normal viewport, true to the sun's size in Rendered View and ray \
         traced or path traced pictures (crisper on a clear day).",
    );
    let has_own = look.own.lights.iter().any(|l| l.on);
    ui.add_enabled_ui(has_own || look.sky.with_my_lights, |ui| {
        tip(
            theme::checkbox(ui, &mut look.sky.with_my_lights, "Add My Lights", ACCENT()),
            tips,
            "Your own lights (set them up under My Lights) shine beside the sun, as fill or rim lights. Seven of \
             them at most beside the sun. Follow Camera and Rotation under My Lights move them; the sun stays \
             where Sun Direction puts it.",
        );
    });
    if !has_own {
        theme::hint(ui, "To add lights of your own beside the sun, set them up under My Lights first.");
    }
    if look.shadows {
        let sizes = crate::render::quality::SHADOW_SIZES;
        let at = sizes.iter().position(|&s| s == o.quality.shadow_size()).unwrap_or(1);
        // The shadow map's size: a setting of this computer, not of the scene.
        ui.label(egui::RichText::new("Shadow Detail").font(theme::font(12.0)).color(theme::TEXT()));
        if let Some(i) = choice(ui, &["Fast", "Sharp", "Finest"], at) {
            o.quality.shadow_map = sizes[i];
        }
    }
}
