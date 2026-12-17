//! My Lights: the user's own lights (look/lights.rs), on the Lighting card
//! and in the view.
//!
//! The card (`card`) is the top of the Lighting card: Presets or My Lights,
//! and with My Lights the list of lights, the picked light's settings, and
//! what is set for all of them. While those rows are on screen each light
//! has a dot in the view (`markers`), on a ring round the middle of the
//! picture that stands for a ball round the model: where the dot is on the
//! ball is where the light stands. A dot is dragged to move its light, and
//! dragged out past the ring's edge it goes round behind the model (drawn
//! hollow there). The dots are the interface's, like the panels: they are in
//! no rendered picture or recording, and a screenshot leaves them out unless
//! it asks for them. They keep out of a brush's way too: a stroke on the
//! model hides them, and the pointer back over the card's rows shows them.

use egui::{Align2, Color32, Id, LayerId, Order, Pos2, Rect, Sense, Stroke, pos2, vec2};
use glam::Vec3;

use super::look::{choice, color_row, two};
use super::theme::{self, ButtonStyle, ACCENT};
use super::{panels, tip};
use crate::doc::Options;
use crate::look::lights::{self, Aim, Shape};
use crate::look::{self, Look, Rgb};

fn to_color(c: Rgb) -> Color32 {
    let part = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
    Color32::from_rgb(part(c[0]), part(c[1]), part(c[2]))
}

/// What the Lighting card's header says beside its name.
pub(super) fn summary(look: &Look) -> &'static str {
    if look.sky.on {
        "Sun & Sky"
    } else if look.own.on {
        "My Lights"
    } else {
        look.preset().name
    }
}

fn degrees(v: f32) -> String {
    format!("{v:.0}\u{b0}")
}

/// Notes where a control of the card was drawn, by the word on it, for the
/// interface's self-check (`app/ui_demo/lights.rs`), which works it the way
/// a pen would and has no other way to find it.
fn noted(response: egui::Response, name: &'static str) -> egui::Response {
    response.ctx.data_mut(|d| d.insert_temp(Id::new(("my_lights_place", name)), response.rect));
    response
}

/// Where the control called `name` was last drawn (`noted`).
pub fn place(ctx: &egui::Context, name: &'static str) -> Option<Rect> {
    ctx.data(|d| d.get_temp(Id::new(("my_lights_place", name))))
}

/// The top of the Lighting card: Presets or My Lights, and with My Lights
/// the lights and everything set of them. True when it drew the user's
/// lights, so the card leaves the preset's own rows out.
pub(super) fn card(ui: &mut egui::Ui, o: &mut Options) -> bool {
    let tips = o.tooltips;
    let look = &mut o.look;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let w = theme::row_width(ui, 3, 6.0);
        // Sun & Sky stands in for either while it is on (sky.rs).
        let (sun, own) = (look.sky.on, look.own.on && !look.sky.on);
        let style = |on: bool| ButtonStyle { active: on.then_some(ACCENT()), ..Default::default() };
        let presets = theme::button(ui, w, "Presets", style(!own && !sun));
        let help = "Light the model with a ready-made set of lights. Your own lights are kept for when you come back to them.";
        if tip(presets, tips, help).clicked() {
            look.sky.on = false;
            look.use_own_lights(false);
        }
        let mine = theme::button(ui, w, "My Lights", style(own));
        let help = "Place your own lights, up to eight. The first time, they start as the preset's lights exactly as they \
                    are now, so nothing changes until you move one.";
        if tip(mine, tips, help).clicked() {
            look.sky.on = false;
            look.use_own_lights(true);
        }
        let day = theme::button(ui, w, "Sun & Sky", style(sun));
        let help = "Daylight: the sun and a blue sky, with no picture to load. Pick the time of day and which way the \
                    sun comes from. Your preset, your own lights and any HDRI are kept for when you come back to them.";
        if tip(day, tips, help).clicked() {
            look.sky.on = true;
            look.own.aiming = None;
        }
    });
    ui.add_space(4.0);
    if look.sky.on {
        super::sky::rows(ui, o);
        return true;
    }
    if !look.own.on {
        return false;
    }
    // The lights' dots show in the view while these rows are on screen (`markers`).
    look.own.card_open = true;
    let top = ui.cursor().min.y;
    theme::hint(ui, "Each light is a dot in the view: drag one to move its light round the model. The dots hide while you sculpt.");
    list(ui, look, tips);
    let picked = look.own.picked;
    if picked < look.own.lights.len() {
        one(ui, look, picked, tips);
    }
    all(ui, o);
    // The pointer back over these rows brings back the dots a stroke hid.
    let rows = Rect::from_min_max(pos2(ui.min_rect().left(), top), pos2(ui.min_rect().right(), ui.cursor().min.y));
    if ui.rect_contains_pointer(rows) {
        o.look.own.dots_away = false;
    }
    true
}

/// The list: a row to a light, and Add Light under it.
fn list(ui: &mut egui::Ui, look: &mut Look, tips: bool) {
    look.own.picked = look.own.picked.min(look.own.lights.len().saturating_sub(1));
    for i in 0..look.own.lights.len() {
        let picked = look.own.picked == i;
        let light = &mut look.own.lights[i];
        let mut pick = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            const SWITCH: f32 = 46.0;
            let w = (ui.available_width() - 6.0 - SWITCH).max(60.0);
            let style = ButtonStyle { active: picked.then_some(ACCENT()), ..Default::default() };
            let row = theme::button(ui, w, &light.name, style);
            let dot = pos2(row.rect.left() + 11.0, row.rect.center().y);
            ui.painter().circle_filled(dot, 5.0, to_color(light.colour));
            ui.painter().circle_stroke(dot, 5.0, Stroke::new(1.0, Color32::from_black_alpha(110)));
            pick = tip(row, tips, "Show this light's settings below. Its dot in the view is ringed.").clicked();
            let style = ButtonStyle { active: light.on.then_some(ACCENT()), ..Default::default() };
            let switch = theme::button(ui, SWITCH, if light.on { "On" } else { "Off" }, style);
            if tip(switch, tips, "Switch this light off without losing it, and back on.").clicked() {
                light.on = !light.on;
            }
        });
        if pick {
            look.own.picked = i;
        }
        ui.add_space(2.0);
    }
    let full = look.own.lights.len() >= lights::MOST;
    ui.add_enabled_ui(!full, |ui| {
        let add = noted(theme::button(ui, ui.available_width(), "Add Light", ButtonStyle::default()), "Add Light");
        let help = "One more light, from the upper side of the view where no light stands yet. Then drag its dot, or use \
                    the buttons and sliders below.";
        if tip(add, tips, help).clicked() {
            // The list is not full (the button is greyed out when it is).
            let _ = look.add_own_light();
        }
    });
    if full {
        theme::hint(ui, lights::FULL);
    }
    if let Some((_, gone)) = &look.own.removed {
        let label = format!("Put Back {}", gone.name);
        ui.add_enabled_ui(!full, |ui| {
            let back = theme::button(ui, ui.available_width(), &label, ButtonStyle::default());
            if tip(back, tips, "Bring back the light you removed last, as it was.").clicked() {
                let _ = look.own.put_back();
            }
        });
    }
}

/// The picked light's own settings.
fn one(ui: &mut egui::Ui, look: &mut Look, at: usize, tips: bool) {
    let caster = look.own.shadow_caster();
    let aiming = look.own.aiming;
    let heading = format!("Light {}: {}", at + 1, look.own.lights[at].name);
    theme::heading(ui, &heading);
    noted(theme::labelled_field(ui, "Name", &mut look.own.lights[at].name), "Name");

    // Where it stands, by what it should light: a click on the model.
    let mut arm = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let w = theme::row_width(ui, 2, 6.0);
        let style = |on: bool| ButtonStyle { active: on.then_some(ACCENT()), ..Default::default() };
        let spot = theme::button(ui, w, "Light This Spot", style(aiming == Some(Aim::Spot)));
        let help = "Then click the model: the light moves to where it shines straight onto the spot you clicked.";
        if tip(spot, tips, help).clicked() {
            arm = Some(Aim::Spot);
        }
        let shine = theme::button(ui, w, "Put Shine Here", style(aiming == Some(Aim::Highlight)));
        let help = "Then click the model: the light moves to where its bright highlight shows on the spot you clicked, \
                    as you see the model now. Best on a glossy finish.";
        if tip(shine, tips, help).clicked() {
            arm = Some(Aim::Highlight);
        }
    });
    if let Some(aim) = arm {
        // A second click on the button takes it back.
        look.own.aiming = if aiming == Some(aim) { None } else { Some(aim) };
    }
    if look.own.aiming.is_some() {
        theme::hint(ui, "Now click the model. Esc or the button again to leave it.");
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            look.own.aiming = None;
        }
    }

    let light = &mut look.own.lights[at];
    tip(
        noted(theme::slider(ui, "Brightness", &mut light.brightness, 0.0..=lights::BRIGHTEST, two), "Brightness"),
        tips,
        "How strong this light is. 1 is about a main light; a fill light is nearer 0.4.",
    );
    color_row(ui, "Colour", &mut light.colour);
    tip(
        theme::checkbox(ui, &mut light.spotlight, "Spotlight", ACCENT()),
        tips,
        "Focus this light on a detail. Use Light This Spot to pick the target. Turn off to restore the previous panel.",
    );
    if light.spotlight {
        theme::slider(ui, "Cone Angle", &mut light.cone_angle, 3.0..=150.0, degrees);
        theme::slider(ui, "Feather", &mut light.feather, 0.0..=1.0, |v| format!("{:.0}%", v * 100.0));
        tip(
            theme::slider(ui, "Fog Beam", &mut light.beam, 0.0..=8.0, |v| format!("{v:.2}×")),
            tips,
            "Boost this beam in fog while keeping the surface lighting. Use Rendered View for shadows in the beam.",
        );
        if look.fog <= 0.0 && theme::button(ui, ui.available_width(), "Add Light Fog", ButtonStyle::default()).clicked() {
            look.fog = 0.12;
        }
    } else {
        tip(
            theme::checkbox(ui, &mut light.local, "Local Light", ACCENT()),
            tips,
            "Place a panel near the model. Light This Spot or Put Shine Here sets its target. The dot moves it around that target. Use Rendered View for accurate shadows.",
        );
    }
    if light.local || light.spotlight {
        tip(
            theme::slider(ui, "Distance", &mut light.distance, lights::NEAREST..=lights::FARTHEST, two),
            tips,
            "Distance from the target in scene radii. Bring it close to light a smaller area. Size and brightness stay the same at the target.",
        );
        if light.target != [0.0; 3] {
            if theme::button(ui, ui.available_width(), "Aim at Scene Center", ButtonStyle::default()).clicked() {
                light.target = [0.0; 3];
            }
        } else {
            theme::hint(ui, "Aimed at scene center. Use Light This Spot to pick a detail.");
        }
    }
    let mut size = light.size();
    let before = size;
    let readout = |v: f32| if v < 10.0 { format!("{v:.1}\u{b0}") } else { degrees(v) };
    tip(
        theme::slider(ui, "Size", &mut size, lights::SMALLEST..=lights::BIGGEST, readout),
        tips,
        "How big the light is, in degrees as seen from the model. Small is a bare bulb or the sun: crisp shadows and \
         tight highlights. Big is a large softbox: soft shadows and broad highlights. It gives the same amount of light \
         either way. Hold Shift for fine steps.",
    );
    if size != before {
        light.set_size(size);
    }
    ui.label(egui::RichText::new("Shape").font(theme::font(12.0)).color(theme::TEXT()));
    let shapes = Shape::ALL.map(Shape::name);
    let now = Shape::ALL.iter().position(|s| *s == light.shape()).unwrap_or(0);
    if let Some(i) = choice(ui, &shapes, now) {
        light.set_shape(Shape::ALL[i]);
    }
    tip(
        theme::slider(ui, "Around", &mut light.around, -180.0..=180.0, degrees),
        tips,
        "Where the light stands round the model: 0 in front, 90 to the right, 180 behind, -90 to the left. With Follow \
         Camera on, round the view instead.",
    );
    tip(
        theme::slider(ui, "Height", &mut light.height, -90.0..=90.0, degrees),
        tips,
        "How high the light stands: 0 level with the model, 90 straight overhead, below 0 from underneath.",
    );
    let mut casts = caster == Some(at);
    let help = "The normal viewport can draw one light's shadow: tick this on the light whose shadow it should be. \
                Rendered View and ray traced or path traced pictures draw every light's shadow whatever is ticked.";
    if tip(theme::checkbox(ui, &mut casts, "Casts the Viewport's Shadow", ACCENT()), tips, help).clicked() && casts {
        look.own.shadow = at;
    }
    let full = look.own.lights.len() >= lights::MOST;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let w = theme::row_width(ui, 2, 6.0);
        ui.add_enabled_ui(!full, |ui| {
            let copy = theme::button(ui, w, "Copy", ButtonStyle::default());
            if tip(copy, tips, "A second light like this one, a little way round from it.").clicked() {
                let _ = look.copy_own_light(at);
            }
        });
        let remove = theme::button(ui, w, "Remove", ButtonStyle::default());
        if tip(remove, tips, "Take this light away. Undo (Ctrl+Z) brings it back, and so does Put Back, under the list.").clicked() {
            look.own.remove(at);
        }
    });
}

/// What is set for all the lights together.
fn all(ui: &mut egui::Ui, o: &mut Options) {
    let tips = o.tooltips;
    let look = &mut o.look;
    theme::heading(ui, "All the Lights");
    tip(
        theme::slider(ui, "Brightness", &mut look.brightness, 0.0..=look::MAX_BRIGHTNESS, two),
        tips,
        "Brightens or dims every light together, and the light from around.",
    );
    tip(
        theme::slider(ui, "Rotation", &mut look.rotation, -180.0..=180.0, degrees),
        tips,
        "Turns all the lights round the model together.",
    );
    let mut follow = look.own.follow_camera;
    let help = "Off, the lights stay where you put them round the model: turn the view and you see the model's other \
                side as they light it. On, the lights turn with the view, so the model is lit the same way from \
                wherever you look. Switching it moves nothing at that moment.";
    if tip(theme::checkbox(ui, &mut follow, "Follow Camera", ACCENT()), tips, help).clicked() {
        look.set_own_follow(follow);
    }
    let hdri = look.hdri.active();
    ui.add_enabled_ui(!hdri, |ui| {
        tip(
            theme::slider(ui, "Light From Around", &mut look.own.around, 0.0..=lights::AROUND_MOST, two),
            tips,
            "The soft light that comes from everywhere (the preset's sky and ground) and what the model reflects of it. \
             1 is as the preset has it. 0 leaves only your lights: a dark room, for strong shadows.",
        );
    });
    if hdri {
        theme::hint(ui, "The HDRI lights from around now: use its Ambient and Reflection below.");
    }
    tip(
        theme::checkbox(ui, &mut look.shadows, "Shadows", ACCENT()),
        tips,
        "The lights cast shadows. The normal viewport draws one light's soft shadow (Casts the Viewport's Shadow, on \
         the light) and fine contact shadows for the rest; Rendered View and ray traced or path traced pictures draw \
         every light's.",
    );
    tip(
        theme::checkbox(ui, &mut look.softboxes, "Softbox Lights", ACCENT()),
        tips,
        "Light with softboxes, as a photo studio does: each light a glowing panel of its own size and shape, which \
         shows as a soft highlight on glossy surfaces. Off, studio lights are distant points. Local lights stay panels.",
    );
    if look.shadows {
        let sizes = crate::render::quality::SHADOW_SIZES;
        let at = sizes.iter().position(|&s| s == o.quality.shadow_size()).unwrap_or(1);
        // The shadow map's size: a setting of this computer, not of the scene.
        ui.label(egui::RichText::new("Shadow Detail").font(theme::font(12.0)).color(theme::TEXT()));
        if let Some(i) = choice(ui, &["Fast", "Sharp", "Finest"], at) {
            o.quality.shadow_map = sizes[i];
        }
    }
    start_again(ui, &mut o.look, tips);
}

/// The button that replaces the user's lights with the preset's. It throws
/// every light away at once, so it asks for a second click, as the bin asks
/// before it deletes an object. It is one undo step like every change to the
/// lights (app/lights/undo.rs), and the tooltip says that Undo brings them back.
fn start_again(ui: &mut egui::Ui, look: &mut Look, tips: bool) {
    const WAIT: f64 = 5.0;
    let id = Id::new("my_lights_start_again");
    let now = ui.input(|i| i.time);
    let asked: Option<f64> = ui.data(|d| d.get_temp(id));
    let waiting = asked.is_some_and(|at| now - at < WAIT);
    let label = if waiting {
        "Click Again to Replace My Lights".to_owned()
    } else {
        format!("Start Again From {}", look.preset().name)
    };
    let style = ButtonStyle { active: waiting.then_some(theme::ERROR), ..Default::default() };
    let button = theme::button(ui, ui.available_width(), &label, style);
    let help = "Throws your lights away and starts again from the preset's lights (the preset picked under Presets). \
                It asks for a second click first. Undo (Ctrl+Z) brings your lights back.";
    if tip(button, tips, help).clicked() {
        if waiting {
            look.copy_preset_lights();
            ui.data_mut(|d| d.remove::<f64>(id));
        } else {
            ui.data_mut(|d| d.insert_temp(id, now));
        }
    }
    if waiting {
        // So the button goes back to its own words when the time is up.
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(0.5));
    }
}

// ---- the dots in the view ----------------------------------------------------

/// A dot's side on screen, in points (what takes the pen), and its radius as drawn.
const DOT_AREA: f32 = 30.0;
const DOT: f32 = 8.0;

/// Where on the ball a point of the ring's disc is: `from_middle` is the way
/// from the ring's middle to the pointer over the ring's radius (x right, y
/// up). Inside the ring that is a point of the half of the ball the drag
/// began on (`behind` or not). Past the edge the light goes on round to the
/// other half, as far past the edge as the pointer is. The answer is (x, y,
/// toward the viewer), of length 1.
fn on_ball(from_middle: egui::Vec2, behind: bool) -> Vec3 {
    let r = from_middle.length();
    let (flat, behind) = if r <= 1.0 {
        (from_middle, behind)
    } else {
        (from_middle * ((2.0 - r).max(0.0) / r), !behind)
    };
    let depth = (1.0 - flat.length_sq()).max(0.0).sqrt();
    Vec3::new(flat.x, flat.y, if behind { -depth } else { depth }).normalize_or(Vec3::Z)
}

/// The ring a ball round the model is drawn as: its middle and radius, in
/// the room between the panels.
pub fn ring(screen: Rect, folded: [bool; 2]) -> (Pos2, f32) {
    let middle = screen.center();
    let left = middle.x - panels::bottom_bar_origin(screen, folded[0]).x;
    let right = panels::gizmo_origin(screen, folded[1]).x - middle.x;
    let radius = left.min(right).min(screen.height() * 0.5 - 70.0) * 0.9;
    (middle, radius.clamp(60.0, 420.0))
}

/// The lights' dots in the view, while the card shows the user's lights.
/// Call after the panels are built: the card says there whether it is open.
pub(super) fn markers(ctx: &egui::Context, o: &mut Options, screen: Rect, folded: [bool; 2]) {
    let tips = o.tooltips;
    let look = &mut o.look;
    let open = std::mem::take(&mut look.own.card_open);
    if !open || !look.own.on {
        // The card is away: a click it armed is not waited for any longer.
        look.own.aiming = None;
        return;
    }
    if look.own.hide_markers || look.own.dots_away || o.matcap_on {
        return;
    }
    let (right, up, forward) = look.camera_seen();
    let axes = look.own_axes((right, up, forward));
    let (middle, radius) = ring(screen, folded);
    // A direction's place on the ring, and whether it is on the far half of the ball.
    let place = |d: Vec3| (middle + vec2(d.dot(right), -d.dot(up)) * radius, d.dot(forward) > 0.0);
    let p = ctx.layer_painter(LayerId::background());

    // The ball: its outline, and the level ring round it (height 0), the
    // near half brighter, so up and down and near and far can be told.
    p.circle_stroke(middle, radius, Stroke::new(1.0, Color32::from_white_alpha(46)));
    const STEPS: usize = 72;
    let level = |k: usize| place(lights::direction(k as f32 * 360.0 / STEPS as f32, 0.0, axes));
    for k in 0..STEPS {
        let ((a, far_a), (b, far_b)) = (level(k), level(k + 1));
        let alpha = if far_a && far_b { 22 } else { 70 };
        p.line_segment([a, b], Stroke::new(1.0, Color32::from_white_alpha(alpha)));
    }

    // What the armed click is waiting for, said where the eye is.
    if let Some(aim) = look.own.aiming {
        let text = match aim {
            Aim::Spot => "Click the model where this light should fall",
            Aim::Highlight => "Click the model where this light's shine should show",
        };
        let at = pos2(middle.x, screen.top() + 46.0);
        p.text(at + vec2(0.0, 1.5), Align2::CENTER_CENTER, text, theme::bold(15.0), Color32::from_black_alpha(170));
        p.text(at, Align2::CENTER_CENTER, text, theme::bold(15.0), Color32::WHITE);
    }

    let picked = look.own.picked;
    let caster = look.own.shadow_caster();
    // The picked light last, so its dot is on top where two overlap.
    let mut order: Vec<usize> = (0..look.own.lights.len()).collect();
    order.sort_by_key(|&i| i == picked);
    for i in order {
        let light = &look.own.lights[i];
        let (at, behind) = place(lights::direction(light.around, light.height, axes));
        let (colour, on, name) = (to_color(light.colour), light.on, light.name.clone());
        let id = Id::new(("my_light_dot", i));
        let response = egui::Area::new(id)
            .order(Order::Middle)
            .fade_in(false)
            .constrain(false)
            .fixed_pos(at - vec2(DOT_AREA, DOT_AREA) * 0.5)
            .show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(vec2(DOT_AREA, DOT_AREA), Sense::click_and_drag());
                let c = rect.center();
                let p = ui.painter();
                let hot = response.hovered() || response.dragged();
                let r = DOT + if hot { 1.5 } else { 0.0 };
                let body = if on { colour } else { Color32::from_gray(70) };
                p.circle_filled(c + vec2(0.0, 1.0), r + 1.5, Color32::from_black_alpha(120));
                if behind {
                    // Round the back of the model: hollow.
                    p.circle_filled(c, r, Color32::from_black_alpha(150));
                    p.circle_stroke(c, r - 1.5, Stroke::new(3.0, body));
                } else {
                    p.circle_filled(c, r, body);
                }
                let edge = if i == picked { Stroke::new(2.5, ACCENT()) } else { Stroke::new(1.5, Color32::from_white_alpha(210)) };
                p.circle_stroke(c, r + 1.0, edge);
                if !on {
                    // Off: struck through.
                    let d = vec2(r, r) * 0.6;
                    p.line_segment([c - d, c + d], Stroke::new(2.0, Color32::from_white_alpha(200)));
                }
                response
            })
            .inner;

        // The light's name beside its dot: the picked one's always, another's under the pointer.
        if i == picked || response.hovered() || response.dragged() {
            let mut label = name;
            if caster == Some(i) && on {
                label.push_str("  (viewport shadow)");
            }
            let to = at + vec2(DOT + 8.0, 0.0);
            p.text(to + vec2(0.0, 1.5), Align2::LEFT_CENTER, &label, theme::bold(12.0), Color32::from_black_alpha(190));
            p.text(to, Align2::LEFT_CENTER, &label, theme::bold(12.0), Color32::WHITE);
        }

        // A drag moves the light over the ball. What the drag began with is
        // kept for its length: which half of the ball, and how far off the
        // dot's middle the pen took hold (where it came down: a drag is only
        // known for one once the pen has moved).
        let grip = Id::new(("my_light_grip", i));
        if response.drag_started() {
            let pressed = ctx.input(|input| input.pointer.press_origin()).or(response.interact_pointer_pos());
            let hold = pressed.map_or(egui::Vec2::ZERO, |pointer| at - pointer);
            ctx.data_mut(|d| d.insert_temp(grip, (behind, hold)));
            look.own.picked = i;
        }
        if response.dragged() {
            let (began_behind, hold): (bool, egui::Vec2) = ctx.data(|d| d.get_temp(grip)).unwrap_or((behind, egui::Vec2::ZERO));
            if let Some(pointer) = response.interact_pointer_pos() {
                let from_middle = (pointer + hold - middle) / radius;
                let b = on_ball(vec2(from_middle.x, -from_middle.y), began_behind);
                look.aim_own_light(i, right * b.x + up * b.y - forward * b.z);
            }
        }
        if response.clicked() {
            look.own.picked = i;
        }
        let help = "Drag to move this light round the model. Drag it out past the ring and it goes round behind the \
                    model, where its dot is hollow. Click to show its settings on the Lighting card.";
        tip(response, tips, help);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dot_dragged_past_the_rings_edge_goes_round_to_the_other_half_of_the_ball() {
        // In the middle of the ring: straight toward the viewer, or straight away.
        assert!(on_ball(vec2(0.0, 0.0), false).abs_diff_eq(Vec3::Z, 1e-6));
        assert!(on_ball(vec2(0.0, 0.0), true).abs_diff_eq(Vec3::NEG_Z, 1e-6));
        // Inside the ring: under the pointer, on the half the drag began on.
        let near = on_ball(vec2(0.6, 0.0), false);
        assert!((near.x - 0.6).abs() < 1e-6 && (near.z - 0.8).abs() < 1e-6);
        let far = on_ball(vec2(0.6, 0.0), true);
        assert!((far.x - 0.6).abs() < 1e-6 && (far.z + 0.8).abs() < 1e-6);
        // On the edge: the ball's own edge, whichever half.
        assert!(on_ball(vec2(0.0, 1.0), false).abs_diff_eq(Vec3::Y, 1e-6));
        // Past the edge by as much as it was short of it: the same place on screen, the other half.
        let over = on_ball(vec2(1.4, 0.0), false);
        assert!((over.x - 0.6).abs() < 1e-6 && (over.z + 0.8).abs() < 1e-6, "{over}");
        // It goes on smoothly over the edge, and no further than the far middle.
        let just_in = on_ball(vec2(0.999, 0.0), false);
        let just_out = on_ball(vec2(1.001, 0.0), false);
        assert!(just_in.distance(just_out) < 0.1);
        assert!(on_ball(vec2(5.0, 0.0), false).abs_diff_eq(Vec3::NEG_Z, 1e-6));
        // Always a direction.
        for (x, y) in [(0.0, 0.0), (0.3, -0.9), (1.0, 1.0), (-3.0, 0.2)] {
            for behind in [false, true] {
                assert!((on_ball(vec2(x, y), behind).length() - 1.0).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn the_ring_keeps_clear_of_the_panels_on_any_window() {
        for (w, h) in [(1920.0, 1080.0), (1280.0, 720.0), (900.0, 600.0), (2560.0, 1440.0)] {
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
            for folded in [[false, false], [true, true], [true, false]] {
                let (middle, radius) = ring(screen, folded);
                assert_eq!(middle, screen.center());
                assert!((60.0..=420.0).contains(&radius), "{w} x {h}: {radius}");
                assert!(radius <= h * 0.5, "{w} x {h}: {radius}");
            }
        }
    }
}
