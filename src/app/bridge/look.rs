//! The Claude bridge's look commands: the matcap, the surface finishes,
//! lighting, the environment, the post effects, and Render Picture. The
//! catalogue entries are in `agent/catalogue/look.rs`.
//!
//! Every setting here is one the Look panel has a slider, switch or button
//! for, with the same range: a number outside it is brought into it. Where
//! a button would open a file box (a matcap, an HDRI, a colour table), the
//! command takes a path and never opens one.

use serde_json::{Value, json};

use super::{Reply, Request, flag, key, num, text};
use crate::app::paint::colour_arg;
use crate::app::{Action, Running};
use crate::capture::LoopFormat;
use crate::look::{self, Finish, Look, Tonemap};
use crate::still::Shape;
use crate::turntable::{self, MAX_SPEED, MIN_SPEED};

/// `name` as a number brought into `low..=high`, if it was given.
fn between(args: &Value, name: &str, low: f32, high: f32) -> Option<f32> {
    num(args, name).filter(|v| v.is_finite()).map(|v| v.clamp(low, high))
}

/// The environment's `mist_height`: a number from 0 (a low mist on the
/// floor) to 1 (the whole scene), or "whole_scene"; a number outside that is
/// brought into it, and the note says so.
fn mist_height(args: &Value) -> Result<Option<(f32, Option<String>)>, String> {
    let Some(value) = args.get("mist_height").filter(|v| !v.is_null()) else { return Ok(None) };
    if value.as_str().is_some_and(|w| matches!(w, "whole_scene" | "whole scene" | "whole")) {
        return Ok(Some((1.0, None)));
    }
    let Some(v) = value.as_f64().map(|v| v as f32).filter(|v| v.is_finite()) else {
        return Err("mist_height is a number from 0 (a low mist lying on the floor) to 1 (the fog fills the whole scene), or \"whole_scene\".".into());
    };
    let kept = v.clamp(0.0, 1.0);
    let note = (kept != v).then(|| format!("mist_height goes from 0 to 1: {v} was taken as {kept}."));
    Ok(Some((kept, note)))
}

/// `name` as a colour, each channel 0 to 1.
fn colour(args: &Value, name: &str) -> Result<Option<[f32; 3]>, String> {
    let Some(value) = args.get(name).filter(|v| !v.is_null()) else { return Ok(None) };
    let [r, g, b] = colour_arg(value).map_err(|why| why.replace("colour is", &format!("{name} is")))?;
    Ok(Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]))
}

fn rgb255(c: [f32; 3]) -> Value {
    json!([(c[0] * 255.0).round(), (c[1] * 255.0).round(), (c[2] * 255.0).round()])
}

fn finish_named(word: &str) -> Option<Finish> {
    Some(match key(word).as_str() {
        "none" | "plain" => Finish::None,
        "lure" | "lureplastic" | "plastic" => Finish::LurePlastic,
        "metal" => Finish::Metal,
        "clay" => Finish::Clay,
        "wood" => Finish::Wood,
        "resin" => Finish::Resin,
        _ => return None,
    })
}

/// The word look_info and the commands use for a finish.
fn finish_word(finish: Finish) -> &'static str {
    match finish {
        Finish::None => "none",
        Finish::LurePlastic => "lure",
        Finish::Metal => "metal",
        Finish::Clay => "clay",
        Finish::Wood => "wood",
        Finish::Resin => "resin",
    }
}

/// A finish's presets as (id, name).
fn presets(finish: Finish) -> Vec<(&'static str, &'static str)> {
    match finish {
        Finish::None => Vec::new(),
        Finish::LurePlastic => look::LURES.iter().map(|p| (p.id, p.name)).collect(),
        Finish::Metal => look::METALS.iter().map(|p| (p.id, p.name)).collect(),
        Finish::Clay => look::CLAYS.iter().map(|p| (p.id, p.name)).collect(),
        Finish::Wood => look::WOODS.iter().map(|p| (p.id, p.name)).collect(),
        Finish::Resin => look::RESINS.iter().map(|p| (p.id, p.name)).collect(),
    }
}

/// The place of the preset `wanted` (an id or a name) in `list`.
fn preset_place(list: &[(&str, &str)], wanted: &str) -> Option<usize> {
    let wanted = key(wanted);
    list.iter().position(|(id, name)| key(id) == wanted || key(name) == wanted)
}

fn preset_now(look: &Look, finish: Finish) -> Option<&'static str> {
    let list = presets(finish);
    let at = match finish {
        Finish::None => return None,
        Finish::LurePlastic => look.lure.preset,
        Finish::Metal => look.metal.preset,
        Finish::Clay => look.clay.preset,
        Finish::Wood => look.wood.preset,
        Finish::Resin => look.resin.preset,
    };
    list.get(at).map(|(id, _)| *id)
}

/// A finish's slider called `name` (as the card writes it, any case, with or
/// without the underscore): the number, and the range the card gives it.
fn slider<'a>(look: &'a mut Look, finish: &str, name: &str) -> Option<(&'a mut f32, f32, f32)> {
    let n = key(name);
    Some(match (finish, n.as_str()) {
        ("lure", "flakesize") => (&mut look.lure.flake_size, 0.25, 3.0),
        ("lure", "flakeamount") => (&mut look.lure.flake_amount, 0.0, 2.0),
        ("lure", "sparkle") => (&mut look.lure.sparkle, 0.0, 3.0),
        ("lure", "translucency") => (&mut look.lure.translucency, 0.25, 3.0),
        ("lure", "gloss") => (&mut look.lure.gloss, 0.0, 1.0),
        ("metal", "exposure") => (&mut look.metal.exposure, 0.0, 2.0),
        ("metal", "edgewear") => (&mut look.metal.edge_wear, 0.0, 2.0),
        ("metal", "burnish") => (&mut look.metal.burnish, 0.0, 1.0),
        ("metal", "grime") => (&mut look.metal.grime, 0.0, 1.0),
        ("metal", "oxidation") => (&mut look.metal.oxidation, 0.0, 1.0),
        ("metal", "heattint") => (&mut look.metal.heat_tint, 0.0, 1.0),
        ("metal", "wash") => (&mut look.metal.wash, 0.0, 1.5),
        ("metal", "detail") => (&mut look.metal.detail, 0.25, 3.0),
        ("metal", "patternsize") => (&mut look.metal.pattern_size, 0.25, 3.0),
        ("metal", "gloss") => (&mut look.metal.gloss, 0.0, 2.0),
        ("metal", "seed") => (&mut look.metal.seed, 0.0, 1.0),
        ("metal", "weathering") => (&mut look.metal.weathering, 0.0, 2.0),
        ("clay", "gloss") => (&mut look.clay.gloss, 0.0, 2.0),
        ("clay", "wetness") => (&mut look.clay.wetness, 0.0, 2.0),
        ("clay", "subsurface") => (&mut look.clay.subsurface, 0.0, 2.0),
        ("clay", "recess") => (&mut look.clay.recess, 0.0, 2.0),
        ("clay", "detail") => (&mut look.clay.detail, 0.25, 3.0),
        ("clay", "grain") => (&mut look.clay.grain, 0.0, 3.0),
        ("clay", "toolmarks") => (&mut look.clay.tool_marks, 0.0, 2.0),
        ("wood", "grain") => (&mut look.wood.grain, 0.0, 2.0),
        ("wood", "grainscale") => (&mut look.wood.grain_scale, 0.25, 3.0),
        ("wood", "edgewear") => (&mut look.wood.edge_wear, 0.0, 2.0),
        ("wood", "patina") => (&mut look.wood.patina, 0.0, 2.0),
        ("wood", "detail") => (&mut look.wood.detail, 0.25, 3.0),
        ("wood", "sheen") => (&mut look.wood.sheen, 0.0, 2.0),
        ("wood", "cracks") => (&mut look.wood.cracks, 0.0, 2.0),
        ("wood", "seed") => (&mut look.wood.seed, 0.0, 1.0),
        ("wood", "weathering") => (&mut look.wood.weathering, 0.0, 2.0),
        ("resin", "clarity") => (&mut look.resin.clarity, 0.1, 4.0),
        ("resin", "haze") => (&mut look.resin.haze, 0.0, 3.0),
        ("resin", "frost") => (&mut look.resin.frost, 0.0, 2.0),
        ("resin", "gloss") => (&mut look.resin.gloss, 0.0, 1.0),
        ("glow", "intensity") => (&mut look.glow.intensity, 0.0, 3.0),
        ("glow", "coverage") => (&mut look.glow.coverage, 0.0, 2.0),
        ("glow", "rim") => (&mut look.glow.rim, 0.0, 2.0),
        ("glow", "patternsize") => (&mut look.glow.pattern_size, 0.25, 3.0),
        ("glow", "speed") => (&mut look.glow.speed, 0.0, 3.0),
        ("glow", "pulse") => (&mut look.glow.pulse, 0.0, 2.0),
        ("glow", "dim") => (&mut look.glow.dim, 0.0, 2.0),
        ("glow", "hueshift") => (&mut look.glow.hue_shift, 0.0, 1.0),
        ("glow", "castlight") => (&mut look.glow_cast, 0.0, look::GLOW_CAST_MOST),
        _ => return None,
    })
}

/// The slider names of a finish, for a refusal that says what there is.
fn slider_names(finish: &str) -> &'static str {
    match finish {
        "lure" => "flake_size, flake_amount, sparkle, translucency, gloss",
        "metal" => "exposure, edge_wear, burnish, wash, grime, oxidation, heat_tint, detail, pattern_size, gloss, seed, weathering",
        "clay" => "gloss, wetness, subsurface, recess, detail, grain, tool_marks",
        "wood" => "grain, grain_scale, edge_wear, patina, detail, sheen, cracks, seed, weathering",
        "resin" => "clarity, haze, frost, gloss",
        _ => "intensity, coverage, rim, pattern_size, speed, pulse, dim, hue_shift, cast_light",
    }
}

fn tonemap_named(word: &str) -> Option<Tonemap> {
    Tonemap::ALL.into_iter().find(|t| key(t.label()) == key(word))
}

impl Running {
    pub(super) fn look_command(&mut self, name: &str, args: &Value) -> Option<Result<String, String>> {
        Some(match name {
            "lookinfo" => Ok(self.look_info().to_string()),
            "matcap" => self.matcap_call(args),
            "finish" => self.finish_call(args),
            "finishadjust" => self.finish_adjust_call(args),
            "lighting" => self.lighting_call(args),
            // My Lights: the user's own lights (app/bridge/lights.rs).
            "lights" | "addlight" | "changelight" | "removelight" => return self.lights_command(name, args),
            // Sun & Sky: daylight (app/bridge/sky.rs).
            "sunsky" => self.sun_sky_call(args),
            "environment" => self.environment_call(args),
            "effects" => self.effects_call(args),
            // Answered when the picture is written, from the request loop (`render_request`).
            "renderpicture" => Err("Render Picture is answered when the picture is written, which needs a live request.".into()),
            "renderedview" => self.rendered_view_call(args).map(|_| self.doc.still.live.said()),
            "turntable" => self.turntable_call(args),
            // Answered when the loop is written, from the request loop (`record_turntable_request`).
            "recordturntable" => Err("record_turntable is answered when the loop is written, which needs a live request.".into()),
            _ => return None,
        })
    }

    fn size_of_model(&self) -> f32 {
        look::model_size(&self.doc.scene, &self.doc.mesh)
    }

    // ---- what is set ----

    fn matcap_state(&self) -> Value {
        let o = &self.doc.opts;
        let name = self.ui.assets.matcaps.get(o.matcap).map(|m| m.name.clone());
        json!({ "on": o.matcap_on, "matcap": o.matcap, "name": name, "intensity": o.look.matcap_intensity, "tint": o.look.matcap_tint })
    }

    fn finish_state(&self) -> Value {
        let o = &self.doc.opts;
        let look = &o.look;
        let glow = presets_glow(look.glow.preset);
        json!({
            "finish": finish_word(look.finish), "preset": preset_now(look, look.finish),
            "matcap_on": o.matcap_on,
            "glow": {
                "on": look.glow.on, "preset": glow, "cast_light": look.glow_cast,
                // Its own colour (Own Colour on the card), or null for the
                // preset's turned by hue_shift.
                "colour": look.glow.colour_on.then(|| rgb255(look.glow.colour)),
                // Of the last path-traced picture, if a glow was painted on
                // it: "small" (aimed at as a light), "wide" (left to the
                // bounces) or "none" (nothing painted glows in the picture).
                "painted": self.renderer.painted_glow().map(crate::render::GlowReach::word),
                "painted_check_ms": self.renderer.painted_glow_took().map(|t| (t.as_secs_f64() * 1e4).round() / 10.0),
            },
            "metal": {
                "edge_wear": look.metal.edge_wear, "burnish": look.metal.burnish,
                "grime": look.metal.grime, "oxidation": look.metal.oxidation, "heat_tint": look.metal.heat_tint,
            },
            "metallic": look.metallic, "smoothness": o.smoothness,
            "normal_strength": look.normal_strength, "normal_scale": look.normal_scale,
            "lacquer": look.lacquer, "lacquer_gloss": look.lacquer_gloss,
            "brushed": look.brushed, "brushed_way": look.brushed_way.key(),
            "oil_slick": look.oil_slick, "oil_colour": look.oil_colour, "oil_swirl": look.oil_swirl,
            "scatter_forward": look.scatter_forward,
            "volume_haze": look.volume_haze,
            "caustics": look.caustics,
            "scratches": look.scratches,
            "fingerprints": look.fingerprints,
            "roughness_variation": look.roughness_variation,
            "wear_scale": look.wear_scale,
            "translucency": look.translucency, "translucency_depth": look.translucency_depth,
            "translucency_colour": rgb255(look.translucency_colour),
            // Whether it shows: not on metal or resin, whatever it is set to.
            "translucency_shows": look.translucent(),
            "translucent": look::translucent_now(o).map(|i| look::TRANSLUCENTS[i].id),
            "colour": rgb255(o.base_color),
        })
    }

    fn lighting_state(&self) -> Value {
        let look = &self.doc.opts.look;
        json!({
            "preset": look::LIGHTING.get(look.lighting).map(|p| p.id), "brightness": look.brightness, "rotation": look.rotation,
            "follow_camera": look.follow_camera, "five_point": look.five_point, "shadows": look.shadows,
            "sample_bounces": look.sample_bounces,
            "light_size": look.shadow_softness, "softboxes": look.softboxes, "ambient_occlusion": look.ambient_occlusion,
            "contact_shadows": look.contact_shadows, "steady": self.doc.opts.quality.steady,
            "matcap_on": self.doc.opts.matcap_on,
            // The user's own lights, and whether they are the ones in use (app/bridge/lights.rs).
            "my_lights": self.lights_state(),
            // Daylight, in place of both while it is on (app/bridge/sky.rs).
            "sun_sky": self.sky_state(),
        })
    }

    fn environment_state(&self) -> Value {
        let o = &self.doc.opts;
        let look = &o.look;
        let hdri = &look.hdri;
        json!({
            "hdri": { "loaded": hdri.loaded, "on": hdri.enabled, "status": hdri.status, "path": hdri.path,
                      "background": look.hdri_background, "rotation": hdri.rotation, "exposure": hdri.exposure,
                      "ambient": hdri.ambient, "reflection": hdri.reflection, "shadows": hdri.shadows,
                      // Sun & Sky's sky in its place while that is on (app/bridge/sky.rs).
                      "sky_stands_in": look.sky.on },
            "gradient": o.gradient_background, "background": rgb255(o.background), "background_top": rgb255(o.background_top),
            "floor": { "on": look.floor.on, "shadow": look.floor.shadow, "reflection": look.floor.reflection, "blur": look.floor.roughness, "ggx": look.floor.ggx },
            "fog": { "amount": look.fog, "spread": look.fog_spread, "toward_lights": look.fog_toward, "colour": rgb255(look.fog_color),
                     "mist_height": look.fog_height, "fills_whole_scene": look.fog_height >= 0.999,
                     "shows": "a preview in the view (lit shading, not a matcap); in full, with beams, in Path Traced renders and Rendered View" },
        })
    }

    fn effects_state(&self) -> Value {
        let look = &self.doc.opts.look;
        json!({
            "tonemap": look.tonemap.label(), "exposure": look.exposure,
            "bloom": { "on": look.bloom, "intensity": look.bloom_intensity, "threshold": look.bloom_threshold },
            "vignette": { "on": look.vignette, "intensity": look.vignette_intensity },
            "depth_of_field": { "on": look.depth_of_field, "focus_distance": look.focus_distance, "aperture": look.aperture, "physical_lens": look.physical_lens, "focus_pivot": look.focus_pivot },
            "grading": { "on": look.grading, "saturation": look.saturation, "contrast": look.contrast },
            "film_grain": look.film_grain, "sharpen": look.sharpen,
            "lut": { "loaded": look.lut.loaded, "status": look.lut.status, "strength": look.lut.strength },
        })
    }

    fn look_info(&self) -> Value {
        let matcaps: Vec<Value> = self
            .ui
            .assets
            .matcaps
            .iter()
            .enumerate()
            .map(|(i, m)| json!({ "number": i, "name": m.name, "group": m.category }))
            .collect();
        let finishes: Vec<Value> = Finish::ALL
            .iter()
            .map(|&f| {
                let list: Vec<Value> = presets(f).into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
                json!({ "finish": finish_word(f), "presets": list })
            })
            .collect();
        let glows: Vec<Value> = look::GLOWS.iter().map(|p| json!({ "id": p.id, "name": p.name })).collect();
        let translucents: Vec<Value> =
            look::TRANSLUCENTS.iter().map(|p| json!({ "id": p.id, "name": p.name, "about": p.description })).collect();
        let lights: Vec<Value> = look::LIGHTING.iter().map(|p| json!({ "id": p.id, "name": p.name })).collect();
        let still = &self.doc.still;
        let (shown, of) = still.live.progress.unwrap_or((0, still.settings.samples));
        let rendered = json!({
            "on": still.live.on, "can": self.gpu.rays, "traced_now": still.live.progress.is_some(),
            "samples": shown, "refines_to": of, "denoise": still.settings.denoise,
        });
        json!({
            "matcap": self.matcap_state(), "finish": self.finish_state(), "lighting": self.lighting_state(),
            "environment": self.environment_state(), "effects": self.effects_state(), "rendered_view": rendered,
            "turntable": self.turntable_state(),
            "render_picture": {
                "shape": still.settings.shape.label().to_lowercase(), "scale": still.settings.scale,
                "size": [still.size().0, still.size().1], "samples": still.settings.samples,
                "ray_traced": still.settings.ray_traced, "path_traced": still.settings.path_traced,
                "denoise": still.settings.denoise, "stop_when_clean": still.settings.stop_clean,
                "transparent": still.settings.transparent, "rendering": still.progress.is_some(),
                // While one renders: how far it has got, and with Stop When
                // Clean the share of the picture's areas already clean.
                "progress": still.progress.map(|p| json!({ "samples": p.samples, "of": p.total, "clean_share": p.clean })),
            },
            "choices": { "matcaps": matcaps, "finishes": finishes, "glows": glows, "lighting": lights, "translucents": translucents },
        })
    }

    // ---- matcap ----

    fn matcap_call(&mut self, args: &Value) -> Result<String, String> {
        let mut said = Vec::new();
        if args.get("path").is_some_and(|v| !v.is_null()) {
            let (path, extension) = Self::path_named(args, "path")?;
            if !matches!(extension.as_str(), "png" | "jpg" | "jpeg") {
                return Err("A matcap is a .png or .jpg picture.".into());
            }
            if !path.is_file() {
                return Err(format!("There is no file at {}.", path.display()));
            }
            said.push(self.reported(|app| app.import_matcap(&path))?);
        }
        if let Some(wanted) = args.get("matcap").filter(|v| !v.is_null()) {
            let matcaps = &self.ui.assets.matcaps;
            let found = match wanted.as_u64() {
                Some(n) => (n as usize).lt(&matcaps.len()).then_some(n as usize),
                None => {
                    let wanted = key(wanted.as_str().unwrap_or_default());
                    let exact = matcaps.iter().position(|m| key(&m.name) == wanted);
                    exact.or_else(|| {
                        let close: Vec<usize> =
                            matcaps.iter().enumerate().filter(|(_, m)| key(&m.name).contains(&wanted)).map(|(i, _)| i).collect();
                        (close.len() == 1 && !wanted.is_empty()).then(|| close[0])
                    })
                }
            };
            let Some(index) = found else {
                return Err(format!("There is no matcap {wanted}. look_info lists them with their numbers."));
            };
            self.act(Action::Matcap(index));
        }
        let o = &mut self.doc.opts;
        if let Some(on) = flag(args, "on") {
            o.matcap_on = on;
        }
        if let Some(v) = between(args, "intensity", 0.0, 3.0) {
            o.look.matcap_intensity = v;
        }
        if let Some(v) = between(args, "tint", 0.0, 1.0) {
            o.look.matcap_tint = v;
        }
        self.redraw = true;
        Ok(json!({ "notes": said, "matcap": self.matcap_state() }).to_string())
    }

    // ---- finish ----

    fn finish_call(&mut self, args: &Value) -> Result<String, String> {
        let size = self.size_of_model();
        let wanted = match text(args, "finish") {
            Some(word) => Some(finish_named(word).ok_or_else(|| format!("There is no finish \"{word}\": none, lure, metal, clay, wood or resin."))?),
            None => None,
        };
        let target = wanted.unwrap_or(self.doc.opts.look.finish);
        let preset = match text(args, "preset") {
            Some(word) if target == Finish::None => {
                return Err(format!("preset \"{word}\" needs a finish: give finish too."));
            }
            Some(word) => {
                let list = presets(target);
                let at = preset_place(&list, word).ok_or_else(|| {
                    let ids: Vec<&str> = list.iter().map(|(id, _)| *id).collect();
                    format!("There is no {} preset \"{word}\". They are: {}.", finish_word(target), ids.join(", "))
                })?;
                Some(at)
            }
            None => None,
        };
        let glow_preset = match text(args, "glow_preset") {
            Some(word) => {
                let list: Vec<(&str, &str)> = look::GLOWS.iter().map(|p| (p.id, p.name)).collect();
                let at = preset_place(&list, word).ok_or_else(|| {
                    let ids: Vec<&str> = list.iter().map(|(id, _)| *id).collect();
                    format!("There is no glow preset \"{word}\". They are: {}.", ids.join(", "))
                })?;
                Some(at)
            }
            None => None,
        };
        let base = colour(args, "colour")?;
        let inner = colour(args, "translucency_colour")?;
        let glow_colour = colour(args, "glow_colour")?;
        let translucent = match text(args, "translucent") {
            Some(word) => Some(look::TRANSLUCENTS.iter().find(|p| key(p.id) == key(word) || key(p.name) == key(word)).ok_or_else(|| {
                let ids: Vec<&str> = look::TRANSLUCENTS.iter().map(|p| p.id).collect();
                format!("There is no translucent material \"{word}\". They are: {}.", ids.join(", "))
            })?),
            None => None,
        };
        if translucent.is_some() && (preset.is_some() || wanted.is_some_and(|f| f != Finish::None)) {
            return Err("translucent makes the whole material, on the plain finish: leave finish and preset out.".to_owned());
        }
        let brushed_way = match text(args, "brushed_way") {
            Some(word) => Some(
                look::BrushedWay::ALL
                    .into_iter()
                    .find(|w| key(w.key()) == key(word))
                    .ok_or_else(|| format!("There is no brushed_way \"{word}\": follow_shape, straight or around."))?,
            ),
            None => None,
        };
        let mut said = Vec::new();
        let o = &mut self.doc.opts;
        match (preset, wanted) {
            (Some(at), _) => o.look.pick_preset(target, at, size),
            (None, Some(finish)) => o.look.set_finish(finish, size),
            (None, None) => {}
        }
        if let Some(made) = translucent {
            // The whole material; what else is given changes it after.
            look::apply_translucent(o, made);
            if o.matcap_on {
                o.matcap_on = false;
                said.push("Matcap shading is off now, so the material shows.".to_owned());
            }
        }
        if (preset.is_some() || wanted.is_some()) && o.look.finish != Finish::None && o.matcap_on {
            o.matcap_on = false;
            said.push("Matcap shading is off now, so the finish shows.".to_owned());
        }
        if let Some(at) = glow_preset {
            o.look.pick_glow(at, size);
        }
        if let Some(on) = flag(args, "glow") {
            o.look.set_glow(on, size);
        }
        if let Some(c) = glow_colour {
            o.look.glow.colour = c;
            o.look.glow.colour_on = true;
        }
        if let Some(on) = flag(args, "glow_own_colour") {
            o.look.glow.colour_on = on;
        }
        if o.look.glow.colour_on && (glow_colour.is_some() || flag(args, "glow_own_colour").is_some()) && !o.look.glow.on {
            said.push("The glow's colour is set, but the Glow is off: give glow true or a glow_preset to see it.".to_owned());
        }
        if let Some(v) = between(args, "cast_light", 0.0, look::GLOW_CAST_MOST) {
            o.look.glow_cast = v;
            said.push(
                "Cast Light shows in a Path Traced picture and in Rendered View: glows (this one, and glows painted on as materials) light the model, the floor when it is on, and the fog."
                    .to_owned(),
            );
        }
        if let Some(v) = between(args, "metallic", 0.0, 1.0) {
            o.look.metallic = v;
        }
        if let Some(v) = between(args, "smoothness", 0.0, 1.0) {
            o.smoothness = v;
        }
        if let Some(v) = between(args, "normal_strength", 0.0, 2.0) {
            o.look.normal_strength = v;
        }
        if let Some(v) = between(args, "normal_scale", 1.0, 300.0) {
            o.look.normal_scale = v;
        }
        if let Some(v) = between(args, "lacquer", 0.0, 1.0) {
            o.look.lacquer = v;
        }
        if let Some(v) = between(args, "lacquer_gloss", 0.0, 1.0) {
            o.look.lacquer_gloss = v;
        }
        if let Some(v) = between(args, "brushed", 0.0, 1.0) {
            o.look.brushed = v;
        }
        if let Some(way) = brushed_way {
            o.look.brushed_way = way;
        }
        if let Some(v) = between(args, "oil_slick", 0.0, 1.0) {
            o.look.oil_slick = v;
        }
        if let Some(v) = between(args, "oil_colour", 0.0, 1.0) {
            o.look.oil_colour = v;
        }
        if let Some(v) = between(args, "oil_swirl", 0.0, 1.0) {
            o.look.oil_swirl = v;
        }
        if let Some(v) = between(args, "translucency", 0.0, 1.0) {
            o.look.translucency = v;
        }
        if let Some(v) = between(args, "caustics", 0.0, 1.0) {
            o.look.caustics = v;
        }
        if let Some(v) = between(args, "scratches", 0.0, 1.0) {
            o.look.scratches = v;
        }
        if let Some(v) = between(args, "fingerprints", 0.0, 1.0) {
            o.look.fingerprints = v;
        }
        if let Some(v) = between(args, "roughness_variation", 0.0, 1.0) {
            o.look.roughness_variation = v;
        }
        if let Some(v) = between(args, "wear_scale", 0.25, 4.0) {
            o.look.wear_scale = v;
        }
        if let Some(v) = flag(args, "volume_haze") {
            o.look.volume_haze = v;
        }
        if let Some(v) = between(args, "scatter_forward", 0.0, 0.75) {
            o.look.scatter_forward = v;
        }
        if let Some(v) = between(args, "translucency_depth", 0.0, 1.0) {
            o.look.translucency_depth = v;
        }
        if let Some(inner) = inner {
            o.look.translucency_colour = inner;
        }
        if let Some(base) = base {
            o.base_color = base;
        }
        if o.look.translucency > 0.0 && !o.look.translucent() {
            said.push(format!("Translucency does not show on {}: light does not go under it.", finish_word(o.look.finish)));
        } else if o.look.translucent() && o.matcap_on {
            said.push("Translucency needs matcap shading off to show.".to_owned());
        } else if o.look.translucent() {
            said.push("Translucency shows in full in a Path Traced picture (render_picture path_traced) and in Rendered View; the plain view only hints at it.".to_owned());
        }
        self.redraw = true;
        Ok(json!({ "notes": said, "finish": self.finish_state() }).to_string())
    }

    fn finish_adjust_call(&mut self, args: &Value) -> Result<String, String> {
        let which = match text(args, "finish") {
            Some(word) if key(word) == "glow" => "glow",
            Some(word) => finish_word(finish_named(word).ok_or_else(|| format!("There is no finish \"{word}\"."))?),
            None => finish_word(self.doc.opts.look.finish),
        };
        if which == "none" {
            return Err("No finish is in use, so there are no sliders. Pick one with finish, or name it here.".into());
        }
        let Some(values) = args.get("values").and_then(Value::as_object).filter(|v| !v.is_empty()) else {
            return Err(format!("values is required, as {{\"gloss\": 0.5}}. The {which} sliders are: {}.", slider_names(which)));
        };
        // Everything is checked before anything is set.
        let mut scratch = Look::default();
        let mut wanted = Vec::new();
        for (name, value) in values {
            if slider(&mut scratch, which, name).is_none() {
                return Err(format!("The {which} has no slider \"{name}\". Its sliders are: {}.", slider_names(which)));
            }
            let number = value.as_f64().or_else(|| value.as_str()?.trim().parse().ok()).filter(|v| v.is_finite());
            let Some(number) = number else { return Err(format!("{name} is a number.")) };
            wanted.push((name.as_str(), number as f32));
        }
        let look = &mut self.doc.opts.look;
        let mut now = serde_json::Map::new();
        for (name, number) in wanted {
            if let Some((slot, low, high)) = slider(look, which, name) {
                *slot = number.clamp(low, high);
                now.insert(key(name), json!(*slot));
            }
        }
        self.redraw = true;
        Ok(json!({ "finish": which, "now": now }).to_string())
    }

    // ---- lighting ----

    fn lighting_call(&mut self, args: &Value) -> Result<String, String> {
        let at = match text(args, "preset") {
            Some(word) => {
                let list: Vec<(&str, &str)> = look::LIGHTING.iter().map(|p| (p.id, p.name)).collect();
                Some(preset_place(&list, word).ok_or_else(|| {
                    let ids: Vec<&str> = list.iter().map(|(id, _)| *id).collect();
                    format!("There is no lighting preset \"{word}\". They are: {}.", ids.join(", "))
                })?)
            }
            None => None,
        };
        let o = &mut self.doc.opts;
        if let Some(at) = at {
            o.look.lighting = at;
        }
        if let Some(v) = between(args, "brightness", 0.0, look::MAX_BRIGHTNESS) {
            o.look.brightness = v;
        }
        if let Some(v) = between(args, "rotation", -180.0, 180.0) {
            o.look.rotation = v;
        }
        if let Some(v) = flag(args, "follow_camera") {
            o.look.follow_camera = v;
        }
        if let Some(v) = flag(args, "five_point") {
            o.look.five_point = v;
        }
        if let Some(v) = flag(args, "shadows") {
            o.look.shadows = v;
        }
        if let Some(v) = between(args, "light_size", 0.0, 4.0) {
            o.look.shadow_softness = v;
        }
        if let Some(v) = flag(args, "sample_bounces") {
            o.look.sample_bounces = v;
        }
        if let Some(v) = flag(args, "softboxes") {
            o.look.softboxes = v;
        }
        if let Some(v) = flag(args, "ambient_occlusion") {
            o.look.ambient_occlusion = v;
        }
        if let Some(v) = flag(args, "contact_shadows") {
            o.look.contact_shadows = v;
        }
        if let Some(v) = flag(args, "steady") {
            o.quality.steady = v;
        }
        self.redraw = true;
        let note = self
            .doc
            .opts
            .matcap_on
            .then_some("A matcap carries its own lighting: matcap with on false shows these lights.");
        Ok(json!({ "notes": note, "lighting": self.lighting_state() }).to_string())
    }

    // ---- environment ----

    fn environment_call(&mut self, args: &Value) -> Result<String, String> {
        let background = colour(args, "background")?;
        let top = colour(args, "background_top")?;
        let fog_colour = colour(args, "fog_colour")?;
        let mist_height = mist_height(args)?;
        let mut said = Vec::new();
        if flag(args, "clear_hdri") == Some(true) {
            self.act(Action::ClearHdri);
            said.push("The HDRI is dropped.".to_owned());
        }
        if args.get("hdri").is_some_and(|v| !v.is_null()) {
            let (path, extension) = Self::path_named(args, "hdri")?;
            if !matches!(extension.as_str(), "hdr" | "exr" | "png" | "jpg" | "jpeg") {
                return Err("An HDRI is an .hdr, .exr, .png or .jpg picture.".into());
            }
            if !path.is_file() {
                return Err(format!("There is no file at {}.", path.display()));
            }
            self.load_hdri(path);
            let hdri = &self.doc.opts.look.hdri;
            if hdri.failed {
                return Err(hdri.status.clone());
            }
            said.push(format!("Lighting with {}.", hdri.status));
        }
        let o = &mut self.doc.opts;
        if let Some(on) = flag(args, "hdri_on") {
            if on && !o.look.hdri.loaded {
                return Err("No HDRI is loaded. Give hdri with a path.".into());
            }
            o.look.hdri.enabled = on;
        }
        if let Some(v) = flag(args, "hdri_background") {
            o.look.hdri_background = v;
        }
        if let Some(v) = flag(args, "hdri_shadows") {
            o.look.hdri.shadows = v;
        }
        if let Some(v) = between(args, "hdri_rotation", 0.0, 360.0) {
            o.look.hdri.rotation = v;
        }
        if let Some(word) = text(args, "hdri_aim") {
            let side = crate::look::LightSide::from_key(word)
                .ok_or_else(|| format!("There is no hdri_aim \"{word}\": left, front, right or back."))?;
            if o.look.hdri.brightest.is_none() {
                return Err("No HDRI with a bright light is loaded. Give hdri with a path.".into());
            }
            o.look.hdri.aim = Some(side);
            o.look.hdri.settle_aim(self.view.forward, self.view.right);
            said.push(format!("The HDRI's brightest light now shines from the {} ({:.0} degrees).", word, o.look.hdri.rotation));
        }
        if let Some(v) = between(args, "hdri_exposure", 0.0, 4.0) {
            o.look.hdri.exposure = v;
        }
        if let Some(v) = between(args, "hdri_ambient", 0.0, 3.0) {
            o.look.hdri.ambient = v;
        }
        if let Some(v) = between(args, "hdri_reflection", 0.0, 1.0) {
            o.look.hdri.reflection = v;
        }
        if let Some(v) = flag(args, "gradient") {
            o.gradient_background = v;
        }
        if let Some(c) = background {
            o.background = c;
        }
        if let Some(c) = top {
            o.background_top = c;
        }
        if let Some(v) = flag(args, "floor") {
            o.look.floor.on = v;
        }
        if let Some(v) = between(args, "floor_shadow", 0.0, 1.0) {
            o.look.floor.shadow = v;
        }
        if let Some(v) = between(args, "floor_reflection", 0.0, 1.0) {
            o.look.floor.reflection = v;
        }
        if let Some(v) = flag(args, "floor_ggx") {
            o.look.floor.ggx = v;
        }
        if let Some(v) = between(args, "floor_blur", 0.0, 1.0) {
            o.look.floor.roughness = v;
        }
        if let Some(v) = between(args, "fog", 0.0, 1.0) {
            o.look.fog = v;
        }
        if let Some(v) = between(args, "fog_spread", 0.25, 6.0) {
            o.look.fog_spread = v;
        }
        if let Some(v) = between(args, "fog_toward_lights", 0.0, 0.95) {
            o.look.fog_toward = v;
        }
        if let Some(c) = fog_colour {
            o.look.fog_color = c;
        }
        if let Some((v, note)) = mist_height {
            o.look.fog_height = v;
            said.extend(note);
        }
        // Sun & Sky's sky stands in for the HDRI meanwhile (app/bridge/sky.rs).
        if self.doc.opts.look.sky.on && args.as_object().is_some_and(|a| a.keys().any(|k| k.starts_with("hdri"))) {
            said.push("Sun & Sky is on: its sky stands in for the HDRI. These HDRI settings are kept and show once sun_sky has on false.".into());
        }
        self.redraw = true;
        Ok(json!({ "notes": said, "environment": self.environment_state() }).to_string())
    }

    // ---- effects ----

    fn effects_call(&mut self, args: &Value) -> Result<String, String> {
        let tonemap = match text(args, "tonemap") {
            Some(word) => Some(tonemap_named(word).ok_or_else(|| format!("There is no tone curve \"{word}\": pbr_neutral, soft_hdr, agx, aces, neutral or none."))?),
            None => None,
        };
        let mut said = Vec::new();
        if flag(args, "clear_lut") == Some(true) {
            self.act(Action::ClearLut);
            said.push("The colour table is dropped.".to_owned());
        }
        if args.get("lut").is_some_and(|v| !v.is_null()) {
            let (path, extension) = Self::path_named(args, "lut")?;
            if extension != "cube" {
                return Err("A colour table is a .cube file.".into());
            }
            if !path.is_file() {
                return Err(format!("There is no file at {}.", path.display()));
            }
            self.load_lut(path);
            let lut = &self.doc.opts.look.lut;
            if lut.failed {
                return Err(lut.status.clone());
            }
            said.push(format!("Grading by {}.", lut.status));
        }
        let look = &mut self.doc.opts.look;
        if let Some(t) = tonemap {
            look.tonemap = t;
        }
        if let Some(v) = between(args, "exposure", -4.0, 4.0) {
            look.exposure = v;
        }
        if let Some(v) = flag(args, "bloom") {
            look.bloom = v;
        }
        if let Some(v) = between(args, "bloom_intensity", 0.0, 3.0) {
            look.bloom_intensity = v;
        }
        if let Some(v) = between(args, "bloom_threshold", 0.0, 2.0) {
            look.bloom_threshold = v;
        }
        if let Some(v) = flag(args, "vignette") {
            look.vignette = v;
        }
        if let Some(v) = between(args, "vignette_intensity", 0.0, 1.0) {
            look.vignette_intensity = v;
        }
        if let Some(v) = flag(args, "depth_of_field") {
            look.depth_of_field = v;
        }
        if let Some(v) = between(args, "focus_distance", 0.1, 10.0) {
            look.focus_distance = v;
        }
        if let Some(v) = between(args, "aperture", 1.0, 32.0) {
            look.aperture = v;
        }
        if let Some(v) = flag(args, "focus_pivot") {
            look.focus_pivot = v;
        }
        if let Some(v) = flag(args, "physical_lens") {
            look.physical_lens = v;
        }
        if let Some(v) = flag(args, "grading") {
            look.grading = v;
        }
        if let Some(v) = between(args, "saturation", -100.0, 100.0) {
            look.saturation = v;
        }
        if let Some(v) = between(args, "contrast", -100.0, 100.0) {
            look.contrast = v;
        }
        if let Some(v) = between(args, "film_grain", 0.0, 1.0) {
            look.film_grain = v;
        }
        if let Some(v) = between(args, "sharpen", 0.0, 1.0) {
            look.sharpen = v;
        }
        if let Some(v) = between(args, "lut_strength", 0.0, 1.0) {
            look.lut.strength = v;
        }
        self.redraw = true;
        Ok(json!({ "notes": said, "effects": self.effects_state() }).to_string())
    }

    // ---- Rendered View ----

    /// `rendered_view`, from the request loop: sets the view as asked, and
    /// answers once it has refined (or at once, if it was not asked to wait
    /// or the view is off).
    pub(super) fn rendered_view_request(&mut self, request: Request) {
        let Request { args, reply, .. } = request;
        match self.rendered_view_call(&args) {
            Ok(true) => {
                let live = &mut self.doc.still.live;
                // An earlier wait is answered as things stand now.
                if let Some(earlier) = live.answer.take() {
                    earlier(Ok(live.said()));
                }
                live.answer = Some(Box::new(move |said| Reply::answer(&reply, said)));
                live.asked = Some(std::time::Instant::now());
            }
            Ok(false) => Reply::answer(&reply, Ok(self.doc.still.live.said())),
            Err(why) => Reply::answer(&reply, Err(why)),
        }
    }

    /// Sets Rendered View as `args` ask. Gives back whether the answer
    /// should wait for the view to finish refining.
    fn rendered_view_call(&mut self, args: &Value) -> Result<bool, String> {
        if !self.gpu.rays {
            return Err("This graphics card has no ray tracing, so there is no Rendered View (nor Path Traced renders). \
                        render_picture still renders the viewport's own picture."
                .into());
        }
        let still = &mut self.doc.still;
        still.live.on = flag(args, "on").unwrap_or(!still.live.on);
        if let Some(samples) = num(args, "samples").filter(|s| s.is_finite() && *s >= 1.0) {
            still.settings.samples = samples.round().min(100_000.0) as u32;
        }
        if let Some(denoise) = flag(args, "denoise") {
            still.settings.denoise = denoise;
        }
        // How far it has got is against the samples as they are now.
        let total = still.settings.samples.max(1);
        still.live.progress = still.live.progress.filter(|_| still.live.on).map(|(shown, _)| (shown.min(total - 1), total));
        self.redraw = true;
        Ok(still.live.on && flag(args, "wait").unwrap_or(true))
    }

    // ---- Turntable ----

    fn turntable_state(&self) -> Value {
        let table = &self.doc.turntable;
        let s = table.settings;
        let format = match s.loop_output() {
            LoopFormat::Video => "video",
            LoopFormat::Pictures => "pictures",
        };
        let recording = table.recording.map(|p| {
            json!({
                "written": p.written, "total": p.total, "seconds_left": p.left,
                "path_traced": self.loop_path_traced().unwrap_or(false),
            })
        });
        json!({
            "spin": table.spin.on, "speed": s.speed, "reverse": s.reverse,
            "loop": {
                "width": s.loop_width, "height": s.loop_height, "fps": s.loop_fps, "samples": s.samples(),
                "format": format, "path_traced": s.path_traced, "temporal": s.temporal, "frames": s.loop_frames(), "seconds": s.loop_seconds(),
            },
            "can_path_trace": self.gpu.rays,
            "recording": recording,
            "last_recording": table.status,
        })
    }

    /// Sets the Turntable card's loop as `args` ask. Gives back what the
    /// loop cannot be as it is now set, for the caller to pass on.
    pub(super) fn turntable_set(&mut self, args: &Value) -> Result<Vec<String>, String> {
        if flag(args, "path_traced") == Some(true) && !self.gpu.rays {
            return Err("This graphics card has no ray tracing, so a loop cannot be path traced. Leave path_traced out \
                        for the viewport's own picture."
                .into());
        }
        let format = match text(args, "format").map(key).as_deref() {
            None => None,
            Some("video" | "mp4") => Some(LoopFormat::Video),
            Some("pictures" | "png" | "pngframes" | "frames") => Some(LoopFormat::Pictures),
            Some(_) => return Err("format is \"video\" (an MP4) or \"pictures\" (numbered PNGs).".into()),
        };
        let s = &mut self.doc.turntable.settings;
        if let Some(speed) = between(args, "speed", MIN_SPEED, MAX_SPEED) {
            s.speed = speed.round();
        }
        if let Some(reverse) = flag(args, "reverse") {
            s.reverse = reverse;
        }
        if let Some(width) = between(args, "width", 64.0, 8192.0) {
            s.loop_width = width.round() as u32;
        }
        if let Some(height) = between(args, "height", 64.0, 8192.0) {
            s.loop_height = height.round() as u32;
        }
        if let Some(fps) = between(args, "fps", 1.0, 120.0) {
            s.loop_fps = fps.round() as u32;
        }
        if let Some(samples) = between(args, "samples", 1.0, 100_000.0) {
            s.loop_samples = samples.round() as u32;
        }
        if let Some(format) = format {
            s.loop_format = format;
        }
        if let Some(traced) = flag(args, "path_traced") {
            s.path_traced = traced;
        }
        if let Some(temporal) = flag(args, "temporal") {
            s.temporal = temporal;
        }
        *s = s.in_range();
        let s = *s;
        let mut cannot = Vec::new();
        if s.loop_format == LoopFormat::Video && s.loop_output() != LoopFormat::Video {
            cannot.push("This build has no video encoder, so the loop is saved as PNG pictures.".to_owned());
        }
        if s.path_traced && self.gpu.rays && self.doc.opts.matcap_on {
            cannot.push(
                "A matcap is on, and a matcap is never path traced: the loop would show the matcap. Switch it off \
                 first (matcap with on: false)."
                    .to_owned(),
            );
        }
        self.redraw = true;
        Ok(cannot)
    }

    fn turntable_call(&mut self, args: &Value) -> Result<String, String> {
        let mut notes = self.turntable_set(args)?;
        if let Some(spin) = flag(args, "spin") {
            if self.recording_under_way() {
                notes.push("A loop is being recorded, so the spin is left alone.".to_owned());
            } else {
                self.doc.turntable.spin.on = spin;
            }
        }
        Ok(json!({ "notes": notes, "turntable": self.turntable_state() }).to_string())
    }

    /// `record_turntable`, from the request loop: starts the loop (or
    /// cancels the one under way), and answers when it is written, or at
    /// once if it was not asked to wait.
    pub(super) fn record_turntable_request(&mut self, request: Request) {
        let Request { args, reply, .. } = request;
        match self.record_turntable_call(&args) {
            Ok(Some(said)) => Reply::answer(&reply, Ok(said)),
            Ok(None) => {
                let table = &mut self.doc.turntable;
                // An earlier wait is answered as things stand now.
                if let Some(earlier) = table.answer.take() {
                    let progress = table.recording;
                    earlier(Ok(progress.map(turntable::still_recording).unwrap_or_else(|| "A loop is being recorded.".into())));
                }
                table.answer = Some(Box::new(move |said| Reply::answer(&reply, said)));
                table.asked = Some(std::time::Instant::now());
            }
            Err(why) => Reply::answer(&reply, Err(why)),
        }
    }

    /// Does what `record_turntable` asks. Gives back what to answer at
    /// once, or nothing if the answer is to wait for the loop.
    fn record_turntable_call(&mut self, args: &Value) -> Result<Option<String>, String> {
        let recording = self.recording_under_way();
        if flag(args, "cancel") == Some(true) {
            if !recording {
                return Err("No loop is being recorded.".into());
            }
            self.cancel_loop_recording();
            return Ok(Some("The recording is cancelled, and nothing of it is kept.".into()));
        }
        let wait = flag(args, "wait").unwrap_or(true);
        if recording {
            // One loop at a time: this call hears about the one under way.
            if wait {
                return Ok(None);
            }
            let progress = self.doc.turntable.recording;
            return Ok(Some(progress.map(turntable::still_recording).unwrap_or_else(|| "A loop is being recorded.".into())));
        }
        if self.mid_stroke() {
            return Err("Someone is in the middle of a stroke or drag in the app. Try again in a moment.".into());
        }
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 || self.window.is_minimized() == Some(true) {
            return Err("The Sculpt window is minimised, so there is nothing to record. Restore it first.".into());
        }
        if self.still.is_some() {
            return Err("A render is under way. Wait for it first (the Render Picture card shows how far it is).".into());
        }
        let path = Self::recording_path(args)?;
        self.deform_commit();
        // The card's settings stay as they were; this recording takes its own.
        let kept = self.doc.turntable.settings;
        let started = match self.turntable_set(args) {
            Ok(cannot) if cannot.is_empty() => self.record_loop_at(path),
            Ok(cannot) => Err(cannot.join(" ")),
            Err(why) => Err(why),
        };
        let s = std::mem::replace(&mut self.doc.turntable.settings, kept);
        started?;
        if wait {
            return Ok(None);
        }
        let traced = if self.loop_path_traced() == Some(true) { ", path traced" } else { "" };
        Ok(Some(format!(
            "Recording {} pictures of {} x {}{traced}. Run record_turntable again to wait for it and hear where it was saved, \
             or turntable to see how far it has got.",
            s.loop_frames(),
            s.loop_width,
            s.loop_height
        )))
    }

    // ---- Render Picture ----

    /// `render_picture`, from the request loop: starts the render with the
    /// settings asked for, and answers when the picture is written (or the
    /// render fails or is cancelled), as `screenshot` answers after a frame.
    pub(super) fn render_request(&mut self, request: Request) {
        let Request { args, reply, .. } = request;
        match self.start_render_for_claude(&args) {
            Ok(()) => self.answer_render_with(reply),
            Err(why) => Reply::answer(&reply, Err(why)),
        }
    }

    /// The Render Picture card's settings with what `args` gives in their
    /// place (`render_picture`'s shape, size, samples and the rest): for one
    /// render, or one set of them. The card's own are left as they are.
    pub(super) fn render_settings(&self, args: &Value) -> Result<crate::still::Settings, String> {
        let mut settings = self.doc.still.settings;
        if let Some(shape) = text(args, "shape") {
            settings.shape = match key(shape).as_str() {
                "viewport" | "view" | "window" => Shape::Viewport,
                "169" | "wide" | "widescreen" | "landscape" => Shape::Wide,
                "11" | "square" => Shape::Square,
                "916" | "tall" | "upright" | "portrait" => Shape::Tall,
                _ => {
                    return Err("shape is \"viewport\", \"16:9\", \"1:1\" or \"9:16\".".into());
                }
            };
        }
        match (between(args, "width", 64.0, 8192.0), between(args, "height", 64.0, 8192.0)) {
            (Some(width), Some(height)) => settings.exact = Some((width.round() as u32, height.round() as u32)),
            (None, None) => {}
            _ => {
                return Err("width and height go together: give both, or neither.".into());
            }
        }
        if let Some(scale) = between(args, "scale", 1.0, 4.0) {
            settings.scale = scale.round() as u32;
        }
        if let Some(samples) = num(args, "samples").filter(|s| s.is_finite() && *s >= 1.0) {
            settings.samples = samples.round().min(100_000.0) as u32;
        }
        if let Some(transparent) = flag(args, "transparent") {
            settings.transparent = transparent;
        }
        if let Some(traced) = flag(args, "ray_traced") {
            settings.ray_traced = traced;
        }
        if let Some(denoise) = flag(args, "denoise") {
            settings.denoise = denoise;
        }
        if let Some(intel) = flag(args, "intel_denoiser") {
            settings.intel = intel;
        }
        if let Some(stop) = flag(args, "stop_when_clean") {
            settings.stop_clean = stop;
        }
        if let Some(path_traced) = flag(args, "path_traced") {
            settings.path_traced = path_traced;
            settings.ray_traced |= path_traced;
        }
        Ok(settings)
    }

    /// Where an agent wants a recording written (`path`): a new .mp4 file,
    /// or a new or empty folder for pictures; nothing if it gave none. The
    /// folder it goes in is made.
    pub(super) fn recording_path(args: &Value) -> Result<Option<std::path::PathBuf>, String> {
        let path = match args.get("path").filter(|v| !v.is_null()) {
            Some(_) => {
                let (path, extension) = Self::path_named(args, "path")?;
                match extension.as_str() {
                    "mp4" if !crate::timelapse::mp4::SUPPORTED => {
                        return Err("This build has no video encoder. Give a folder instead, for PNG pictures.".into());
                    }
                    "mp4" if path.exists() => {
                        return Err(format!("There is already a file at {}. Give a new name.", path.display()));
                    }
                    "mp4" => {}
                    "" if path.is_file() => return Err(format!("{} is a file. Give a new or empty folder.", path.display())),
                    "" if std::fs::read_dir(&path).is_ok_and(|mut inside| inside.next().is_some()) => {
                        return Err(format!("{} already has files in it. Give a new or empty folder.", path.display()));
                    }
                    "" => {}
                    _ => return Err("Give a .mp4 file for a video, or a folder for PNG pictures.".into()),
                }
                if let Some(folder) = path.parent() {
                    std::fs::create_dir_all(folder).map_err(|e| format!("Could not make {}: {e}", folder.display()))?;
                }
                Some(path)
            }
            None => None,
        };
        Ok(path)
    }

    fn start_render_for_claude(&mut self, args: &Value) -> Result<(), String> {
        if self.mid_stroke() {
            return Err("Someone is in the middle of a stroke or drag in the app. Try again in a moment.".into());
        }
        self.deform_commit();
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 || self.window.is_minimized() == Some(true) {
            return Err("The Sculpt window is minimised, so there is nothing to render. Restore it first.".into());
        }
        if self.still.is_some() {
            return Err("A render is already under way. Wait for it (the Render Picture card shows how far it is), or cancel it there.".into());
        }
        let path = match args.get("path").filter(|v| !v.is_null()) {
            Some(_) => {
                let (path, extension) = Self::path_named(args, "path")?;
                if extension != "png" {
                    return Err("A render is written as a .png.".into());
                }
                Some(path)
            }
            None => None,
        };
        // The card's settings stay as they were; this render takes its own.
        let settings = self.render_settings(args)?;
        let sample_map = flag(args, "sample_map") == Some(true);
        if sample_map {
            if !(settings.ray_traced && settings.path_traced && settings.stop_clean) {
                return Err("sample_map goes with path_traced and stop_when_clean: it shows how many samples each area took before it was clean.".into());
            }
            if !self.gpu.rays {
                return Err("This graphics card cannot trace rays, so there is no sample map.".into());
            }
            if self.doc.opts.matcap_on {
                return Err("A matcap is never traced, so there is no sample map. Switch the matcap off first.".into());
            }
        }
        let kept = std::mem::replace(&mut self.doc.still.settings, settings);
        self.start_still(path);
        self.doc.still.settings = kept;
        if self.still.is_none() {
            let still = &self.doc.still;
            return Err(if still.status.is_empty() { "The render could not start.".into() } else { still.status.clone() });
        }
        if sample_map {
            self.still_sample_map(None)?;
        }
        Ok(())
    }
}

/// The id of the glow preset at `at`.
fn presets_glow(at: usize) -> Option<&'static str> {
    look::GLOWS.get(at).map(|p| p.id)
}

#[test]
fn metal_controls_are_addressable_by_their_bridge_names() {
    let mut look = Look::default();
    for (i, name) in ["burnish", "grime", "oxidation", "heat_tint"].iter().enumerate() {
        assert!(slider_names("metal").contains(name));
        let (slot, low, high) = slider(&mut look, "metal", name).unwrap();
        assert_eq!((low, high), (0.0, 1.0));
        *slot = 0.5;
        assert_eq!(look.pack_metal(1.0).v[11][i], 0.5);
    }
}
