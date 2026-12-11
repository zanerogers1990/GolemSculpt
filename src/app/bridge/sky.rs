//! The Claude bridge's command for Sun & Sky (look/sky.rs): `sun_sky`
//! switches daylight on or off and sets everything the Lighting card's Sun &
//! Sky rows set. The catalogue entry is in `agent/catalogue/sky.rs`.
//!
//! A number outside a slider's range is brought into it, and the reply says
//! so; something that is not a number, or a time that is not one, is turned
//! down in words.

use serde_json::{Value, json};

use super::{flag, point, round};
use crate::app::Running;
use crate::look::{self, sky};

/// `name` as a number, if given: brought into `low..=high` with a note when
/// it was outside, refused when it is not a number.
fn number_in(args: &Value, name: &str, low: f32, high: f32, notes: &mut Vec<String>) -> Result<Option<f32>, String> {
    let Some(value) = args.get(name).filter(|v| !v.is_null()) else { return Ok(None) };
    let Some(v) = value.as_f64().map(|v| v as f32).filter(|v| v.is_finite()) else {
        return Err(format!("{name} is a number from {low} to {high}."));
    };
    let kept = v.clamp(low, high);
    if kept != v {
        notes.push(format!("{name} goes from {low} to {high}: {v} was taken as {kept}."));
    }
    Ok(Some(kept))
}

/// A time of day as a person writes it: hours as a number (9.5), "9:30",
/// "9:30 am", "5 pm", "noon", "midday", "sunrise" or "sunset". In hours.
pub fn time_of_day(word: &str) -> Option<f32> {
    let w = word.trim().to_ascii_lowercase();
    match w.as_str() {
        "noon" | "midday" => return Some(12.0),
        "sunrise" | "dawn" => return Some(sky::SUNRISE),
        "sunset" | "dusk" => return Some(sky::SUNSET),
        _ => {}
    }
    let (clock, half) = if let Some(rest) = w.strip_suffix("am") {
        (rest.trim(), Some(false))
    } else if let Some(rest) = w.strip_suffix("pm") {
        (rest.trim(), Some(true))
    } else {
        (w.as_str(), None)
    };
    let (h, m) = match clock.split_once(':') {
        Some((h, m)) => (h.trim().parse::<f32>().ok()?, m.trim().parse::<f32>().ok()?),
        None => (clock.parse::<f32>().ok()?, 0.0),
    };
    if !(h.is_finite() && m.is_finite()) || !(0.0..60.0).contains(&m) || h < 0.0 {
        return None;
    }
    let h = match half {
        Some(_) if h > 12.0 => return None,
        Some(true) if h < 12.0 => h + 12.0,
        Some(false) if h == 12.0 => 0.0,
        _ => h,
    };
    Some(h + m / 60.0)
}

impl Running {
    /// Sun & Sky as `sun_sky` and `lighting` report it.
    pub(super) fn sky_state(&self) -> Value {
        let look = &self.doc.opts.look;
        let s = look.sky.tidied();
        let day = s.daylight();
        let k = look.brightness.clamp(0.0, look::MAX_BRIGHTNESS);
        json!({
            "on": s.on,
            "time_of_day": round(s.time), "clock": s.clock(),
            "sun_height": round(day.height),
            "sun_direction": round(s.direction), "sun_from": sky::side_words(s.direction),
            // Toward the sun from the model, in the world.
            "toward_sun": point(s.toward()),
            "haze": round(s.haze), "sun_size": round(s.sun_size()),
            // The sun's light as it reaches the model (linear, the app's light units).
            "sun_light": [round(day.colour[0] * k), round(day.colour[1] * k), round(day.colour[2] * k)],
            "brightness": look.brightness,
            "sky_behind": s.behind, "with_my_lights": s.with_my_lights, "shadows": look.shadows,
            "hdri_kept": look.hdri.loaded,
        })
    }

    pub(super) fn sun_sky_call(&mut self, args: &Value) -> Result<String, String> {
        let mut notes = Vec::new();
        // Everything is read before anything changes: a refusal leaves it all as it was.
        // As hours (time_of_day) or as a clock reads (clock).
        let time = match args.get("clock").and_then(Value::as_str) {
            Some(word) => Some(time_of_day(word).ok_or_else(|| {
                format!("clock \"{word}\" is not a time: give \"9:30 am\", \"17:45\", \"noon\", \"sunrise\" or \"sunset\".")
            })?),
            None => number_in(args, "time_of_day", 0.0, 24.0, &mut Vec::new())?,
        };
        let time = time.map(|t| {
            let kept = t.clamp(sky::SUNRISE, sky::SUNSET);
            if kept != t {
                notes.push(format!(
                    "The sun is up from 6 am to 6 pm: {} was taken as {}.",
                    sky::clock(t),
                    sky::clock(kept)
                ));
            }
            kept
        });
        // Round the model, any number of times: 400 is 40.
        let direction = number_in(args, "sun_direction", f32::MIN, f32::MAX, &mut Vec::new())?.map(|d| {
            let round = look::lights::wrap_degrees(d);
            if round != d {
                notes.push(format!("sun_direction {d} is {round} degrees round the model."));
            }
            round
        });
        let haze = number_in(args, "haze", 0.0, 1.0, &mut notes)?;
        let brightness = number_in(args, "brightness", 0.0, look::MAX_BRIGHTNESS, &mut notes)?;
        let look = &mut self.doc.opts.look;
        if let Some(on) = flag(args, "on") {
            look.sky.on = on;
            if on {
                look.own.aiming = None;
            }
        }
        if let Some(t) = time {
            look.sky.time = t;
        }
        if let Some(d) = direction {
            look.sky.direction = d;
        }
        if let Some(h) = haze {
            look.sky.haze = h;
        }
        if let Some(b) = brightness {
            look.brightness = b;
        }
        if let Some(v) = flag(args, "sky_behind") {
            look.sky.behind = v;
        }
        if let Some(v) = flag(args, "with_my_lights") {
            look.sky.with_my_lights = v;
            if v && !look.own.lights.iter().any(|l| l.on) {
                notes.push("There are no lights of your own switched on yet: set some up with lights and add_light.".into());
            }
        }
        if let Some(v) = flag(args, "shadows") {
            look.shadows = v;
        }
        self.redraw = true;
        let o = &self.doc.opts;
        if o.matcap_on {
            notes.push("A matcap carries its own lighting: matcap with on false shows the daylight.".into());
        }
        if !o.look.sky.on {
            notes.push("Sun & Sky is off: sun_sky with on true switches it on.".into());
        } else if o.look.hdri.loaded {
            notes.push("The sky stands in for your HDRI while Sun & Sky is on; it comes back, as it was, with on false.".into());
        }
        Ok(json!({ "notes": notes, "sun_sky": self.sky_state() }).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::time_of_day;

    #[test]
    fn times_are_read_as_a_person_writes_them() {
        assert_eq!(time_of_day("9:30"), Some(9.5));
        assert_eq!(time_of_day("9:30 am"), Some(9.5));
        assert_eq!(time_of_day("5 pm"), Some(17.0));
        assert_eq!(time_of_day("5:45pm"), Some(17.75));
        assert_eq!(time_of_day("12 pm"), Some(12.0));
        assert_eq!(time_of_day("Noon"), Some(12.0));
        assert_eq!(time_of_day("sunset"), Some(18.0));
        assert_eq!(time_of_day("14.25"), Some(14.25));
        assert_eq!(time_of_day("13 pm"), None);
        assert_eq!(time_of_day("9:75"), None);
        assert_eq!(time_of_day("teatime"), None);
    }
}
