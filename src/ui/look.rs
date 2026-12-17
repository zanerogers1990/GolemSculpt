//! The panels for how the model looks: its surface finish and glow, the
//! lighting rig and HDRI, the backdrop and the post effects.

use egui::{Color32, Sense, pos2, vec2};

use super::theme::{self, ButtonStyle, ACCENT};
use super::tip;
use crate::doc::{Action, Options};
use crate::look::{self, Finish, Look, Rgb, Tonemap};

pub(super) fn two(v: f32) -> String {
    format!("{v:.2}")
}

pub(super) fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

fn to_color(c: Rgb) -> Color32 {
    Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
}

/// A caption with a colour well that opens a picker.
pub(super) fn color_row(ui: &mut egui::Ui, label: &str, color: &mut Rgb) -> egui::Response {
    ui.horizontal(|ui| {
        ui.color_edit_button_rgb(color);
        ui.label(egui::RichText::new(label).font(theme::font(12.0)).color(theme::TEXT()));
    })
    .response
}

/// The glow's colour: its own (a tick and a colour box) or the preset's,
/// turned by Hue Shift. For the Glow card and glows painted on alike.
pub(super) fn glow_colour(ui: &mut egui::Ui, tips: bool, g: &mut look::GlowSettings) {
    ui.horizontal(|ui| {
        tip(
            theme::checkbox(ui, &mut g.colour_on, "Own Colour", ACCENT()),
            tips,
            "Glow in a colour you pick instead of the preset's. The strongest parts stay that colour, a little brighter, \
             instead of going white: pick deep red for molten rock glowing in the recesses.",
        );
        if g.colour_on {
            // As written, as the presets' colours and "#rrggbb" are, so the
            // box shows the colour that glows (the linear-light box would
            // show deep red as orange).
            let mut srgb = g.colour.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
            if tip(ui.color_edit_button_srgb(&mut srgb), tips, "The glow's colour. Click to pick another.").changed() {
                g.colour = srgb.map(|c| c as f32 / 255.0);
            }
        }
    });
    if !g.colour_on {
        tip(
            theme::slider(ui, "Hue Shift", &mut g.hue_shift, 0.0..=1.0, percent),
            tips,
            "Turns the preset's colours round the colour wheel. Tick Own Colour to pick one outright.",
        );
    }
}

/// A grid of preset buttons, each with a dot of the preset's colour. Returns
/// the one clicked.
pub(super) fn preset_grid(
    ui: &mut egui::Ui,
    tips: bool,
    selected: Option<usize>,
    presets: impl Iterator<Item = (&'static str, &'static str, Rgb)>,
) -> Option<usize> {
    let mut picked = None;
    let presets: Vec<_> = presets.collect();
    let w = theme::row_width(ui, 2, 6.0);
    for (row, pair) in presets.chunks(2).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (col, (name, description, color)) in pair.iter().enumerate() {
                let i = row * 2 + col;
                let style = ButtonStyle { active: (selected == Some(i)).then_some(ACCENT()), ..Default::default() };
                let response = theme::button(ui, w, name, style);
                let dot = pos2(response.rect.left() + 9.0, response.rect.center().y);
                ui.painter().circle_filled(dot, 4.5, to_color(*color));
                ui.painter().circle_stroke(dot, 4.5, egui::Stroke::new(1.0, Color32::from_black_alpha(90)));
                if tip(response, tips, description).clicked() {
                    picked = Some(i);
                }
            }
        });
        ui.add_space(4.0);
    }
    picked
}

/// A row of buttons of which one is on. Returns the one clicked.
pub(super) fn choice(ui: &mut egui::Ui, labels: &[&str], selected: usize) -> Option<usize> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let w = theme::row_width(ui, labels.len(), 6.0);
        for (i, label) in labels.iter().enumerate() {
            let style = ButtonStyle { active: (selected == i).then_some(ACCENT()), ..Default::default() };
            if theme::button(ui, w, label, style).clicked() {
                picked = Some(i);
            }
        }
    });
    picked
}

/// The Unity app's colour for a note that something set here is not showing.
const WARN: Color32 = Color32::from_rgb(242, 166, 102);

/// A note that something set here is not showing, with the button that puts
/// it right one click away (rather than the app changing another setting
/// behind the user's back). True when the button is clicked.
fn fix(ui: &mut egui::Ui, tips: bool, note: &str, button: &str, help: &str) -> bool {
    ui.add(egui::Label::new(egui::RichText::new(note).font(theme::font(11.0)).italics().color(WARN)).wrap());
    let clicked = tip(theme::button(ui, ui.available_width(), button, ButtonStyle::default()), tips, help).clicked();
    ui.add_space(4.0);
    clicked
}

/// Everything under the matcap grid in the Material card. `size` is the
/// model's size now, which a finish's pattern is measured against when picked.
pub fn material(ui: &mut egui::Ui, o: &mut Options, size: f32, actions: &mut Vec<Action>) {
    let tips = o.tooltips;
    if o.matcap_on {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let w = theme::row_width(ui, 2, 6.0);
            let import = theme::button(ui, w, "Import Matcap...", ButtonStyle::default());
            if tip(import, tips, "Add a matcap picture (.png or .jpg) of your own. It is copied into the matcap folder.").clicked() {
                actions.push(Action::ImportMatcap);
            }
            let rescan = theme::button(ui, w, "Rescan Folder", ButtonStyle::default());
            if tip(rescan, tips, "Look through the matcap folder again for pictures you have put there.").clicked() {
                actions.push(Action::RescanMatcaps);
            }
        });
        theme::slider(ui, "Matcap Intensity", &mut o.look.matcap_intensity, 0.0..=3.0, two);
        theme::slider(ui, "Tint by Base Colour", &mut o.look.matcap_tint, 0.0..=1.0, percent);
        if o.look.matcap_tint > 0.0 {
            color_row(ui, "Base Colour", &mut o.base_color);
        }
    }

    theme::heading(ui, "Surface Finish");
    // A matcap replaces the lighting outright, and every finish is lighting.
    if o.matcap_on
        && fix(
            ui,
            tips,
            "Matcap is on - it hides these finishes.",
            "Turn Off Matcap",
            "Switch the matcap off so the lights, and the surface finish, show.",
        )
    {
        o.matcap_on = false;
    }
    let finishes = Finish::ALL;
    let at = finishes.iter().position(|&f| f == o.look.finish).unwrap_or(0);
    for (row, chunk) in finishes.chunks(3).enumerate() {
        let names: Vec<&str> = chunk.iter().map(|f| f.name()).collect();
        let selected = if at / 3 == row { at % 3 } else { usize::MAX };
        if let Some(i) = choice(ui, &names, selected) {
            o.look.set_finish(chunk[i], size);
        }
        ui.add_space(4.0);
    }
    match o.look.finish {
        Finish::None => {
            theme::hint(ui, "Plain colour under the lighting rig.");
            // (Already just above, beside the tint that uses it.)
            if !(o.matcap_on && o.look.matcap_tint > 0.0) {
                color_row(ui, "Base Colour", &mut o.base_color);
            }
            theme::slider(ui, "Metallic", &mut o.look.metallic, 0.0..=1.0, two);
            theme::slider(ui, "Smoothness", &mut o.smoothness, 0.0..=1.0, two);
        }
        Finish::LurePlastic => lure(ui, &mut o.look, tips, size),
        Finish::Metal => metal(ui, &mut o.look, tips, size),
        Finish::Clay => clay(ui, &mut o.look, tips, size),
        Finish::Wood => wood(ui, &mut o.look, tips, size),
        Finish::Resin => resin(ui, &mut o.look, tips, size),
    }

    theme::heading(ui, "Surface Grain");
    theme::slider(ui, "Strength", &mut o.look.normal_strength, 0.0..=2.0, two);
    if o.look.normal_strength > 0.0 {
        theme::slider(ui, "Scale", &mut o.look.normal_scale, 1.0..=300.0, |v| format!("{v:.0}"));
    }

    theme::heading(ui, "Surface Imperfections");
    tip(
        theme::slider(ui, "Scratches", &mut o.look.scratches, 0.0..=1.0, percent),
        tips,
        "Fine scuffs that catch the light. Try 20% on polished metal.",
    );
    tip(
        theme::slider(ui, "Fingerprints", &mut o.look.fingerprints, 0.0..=1.0, percent),
        tips,
        "Soft oily marks with curved ridges, most visible in broad reflections.",
    );
    theme::slider(ui, "Roughness Variation", &mut o.look.roughness_variation, 0.0..=1.0, percent);
    if o.look.scratches > 0.0 || o.look.fingerprints > 0.0 || o.look.roughness_variation > 0.0 {
        theme::slider(ui, "Pattern Size", &mut o.look.wear_scale, 0.25..=4.0, |v| format!("{v:.2}×"));
    }

    // Resin is clear glass: neither means anything on it.
    if o.look.finish != Finish::Resin {
        theme::heading(ui, "Lacquer");
        tip(
            theme::slider(ui, "Lacquer", &mut o.look.lacquer, 0.0..=1.0, percent),
            tips,
            "A clear glossy coat over the finish, as wet paint or varnish: a sharp highlight of its own over whatever is under it.",
        );
        if o.look.lacquer > 0.0 {
            tip(
                theme::slider(ui, "Lacquer Gloss", &mut o.look.lacquer_gloss, 0.0..=1.0, percent),
                tips,
                "How glossy the coat is: low for satin, high for a mirror-wet shine.",
            );
        }

        theme::heading(ui, "Brushed");
        tip(
            theme::slider(ui, "Brushed", &mut o.look.brushed, 0.0..=1.0, percent),
            tips,
            "Fine grooves, as on brushed or machined metal: highlights stretch into streaks across them. Strongest on glossy metal.",
        );
        if o.look.brushed > 0.0 {
            let ways = look::BrushedWay::ALL;
            let names: Vec<&str> = ways.iter().map(|w| w.name()).collect();
            let at = ways.iter().position(|&w| w == o.look.brushed_way).unwrap_or(0);
            if let Some(i) = choice(ui, &names, at) {
                o.look.brushed_way = ways[i];
            }
            theme::hint(
                ui,
                match o.look.brushed_way {
                    look::BrushedWay::FollowsShape => "Grooves run along each part: down tubes, along ribs.",
                    look::BrushedWay::Straight => "Grooves run straight up and down the object.",
                    look::BrushedWay::Around => "Grooves run round the object's upright axis, as on a lathe.",
                },
            );
        }

        theme::heading(ui, "Oil Slick");
        tip(
            theme::slider(ui, "Oil Slick", &mut o.look.oil_slick, 0.0..=1.0, percent),
            tips,
            "A thin film over the finish, as oil on water or heat-tinted steel and titanium: rainbow colours in its shine that shift as you turn it. Strongest on glossy metal.",
        );
        if o.look.oil_slick > 0.0 {
            tip(
                theme::slider(ui, "Film Colour", &mut o.look.oil_colour, 0.0..=1.0, percent),
                tips,
                "How thick the film is, which picks its colours: straw and bronze, then purple and blue (heat-blued steel near 40%), then gold, pink and green.",
            );
            tip(
                theme::slider(ui, "Swirl", &mut o.look.oil_swirl, 0.0..=1.0, percent),
                tips,
                "How much the colours wander over the surface: none for an even heat tint, high for swirls of oil.",
            );
        }
    }

    theme::heading(ui, "Translucency");
    theme::hint(ui, "Light that sinks into the surface and comes back out soft, as in skin, wax and jade.");
    let made = look::TRANSLUCENTS.iter().map(|p| (p.name, p.description, p.colour));
    if let Some(i) = preset_grid(ui, tips, look::translucent_now(o), made) {
        look::apply_translucent(o, &look::TRANSLUCENTS[i]);
        if o.matcap_on {
            o.matcap_on = false;
        }
    }
    // Resin is glass with a depth of its own, and metal lets no light in.
    if Look::takes_translucency(o.look.finish) {
        tip(
            theme::slider(ui, "Translucency", &mut o.look.translucency, 0.0..=1.0, percent),
            tips,
            "How much of the light goes under the surface before it comes back: none for stone or paint, full for skin, wax or jade. It softens shadows and lets thin parts glow.",
        );
        if o.look.translucency > 0.0 {
            tip(
                theme::slider(ui, "Depth", &mut o.look.translucency_depth, 0.0..=1.0, percent),
                tips,
                "How deep the light gets: low for skin and stone, high for wax and thin jade that light shines right through.",
            );
            tip(
                theme::slider(ui, "Forward Scatter", &mut o.look.scatter_forward, 0.0..=0.75, two),
                tips,
                "Higher values carry more light forward through thin parts. Try 0.3 for skin or 0.5 for wax. Zero scatters equally in every direction.",
            );
            tip(
                color_row(ui, "Inner Colour", &mut o.look.translucency_colour),
                tips,
                "The colour of the light that gets deepest: red under skin, warm yellow in wax.",
            );
            theme::hint(ui, "Shows in full in a Path Traced picture and in Rendered View.");
        }
    } else {
        theme::hint(ui, "Picking one switches to the plain finish.");
    }

    theme::heading(ui, "Glow");
    let mut on = o.look.glow.on;
    let toggled = tip(
        theme::checkbox(ui, &mut on, "Enabled", ACCENT()),
        tips,
        "Light the surface gives off, over whatever shades it. Bloom turns it into a halo.",
    );
    if toggled.changed() {
        o.look.set_glow(on, size);
    }
    // The halo is Bloom's doing, and Bloom lives in another card.
    if o.look.glow.on
        && !o.look.bloom
        && fix(
            ui,
            tips,
            "Bloom is off - the glow has no halo.",
            "Turn On Bloom",
            "Switch on Bloom (under Backdrop & Effects), which spreads bright glowing areas into a soft halo.",
        )
    {
        o.look.bloom = true;
    }
    if o.look.glow.on {
        let presets = look::GLOWS.iter().map(|p| (p.name, p.description, p.cool));
        if let Some(i) = preset_grid(ui, tips, Some(o.look.glow.preset), presets) {
            o.look.pick_glow(i, size);
        }
        let g = &mut o.look.glow;
        theme::slider(ui, "Intensity", &mut g.intensity, 0.0..=3.0, two);
        theme::slider(ui, "Coverage", &mut g.coverage, 0.0..=2.0, two);
        theme::slider(ui, "Rim", &mut g.rim, 0.0..=2.0, two);
        theme::slider(ui, "Pattern Size", &mut g.pattern_size, 0.25..=3.0, two);
        theme::slider(ui, "Speed", &mut g.speed, 0.0..=3.0, two);
        theme::slider(ui, "Pulse", &mut g.pulse, 0.0..=2.0, two);
        theme::slider(ui, "Dim Surface", &mut g.dim, 0.0..=2.0, two);
        glow_colour(ui, tips, g);
    }
    // For this glow and for glows painted on as materials alike, so it
    // shows whether this one is on or not. The track is curved (the value
    // goes as its square): the low end, where a glow gives its true light,
    // has room, and a strong push is still in reach.
    let cast = |along: f32| look::GLOW_CAST_MOST * along * along;
    let mut along = (o.look.glow_cast / look::GLOW_CAST_MOST).clamp(0.0, 1.0).sqrt();
    let slid = theme::slider(ui, "Cast Light", &mut along, 0.0..=1.0, |along| percent(cast(along)));
    if slid.changed() {
        o.look.glow_cast = cast(along);
    }
    tip(
        slid,
        tips,
        "How strongly a glow lights what is round it: the model, the floor (when it is on) and the fog. 100% is as much as a glow that bright would give; 0 only shows the glow; higher throws more light without making the glow itself brighter. Small glows, like eyes, often want 500% or more. Glows painted on as materials follow it too.",
    );
    theme::hint(ui, "A glow lights the model, the floor and the fog in a Path Traced picture and in Rendered View.");
}

pub(super) fn lure(ui: &mut egui::Ui, look: &mut Look, tips: bool, size: f32) {
    theme::hint(ui, "Translucent soft plastic with glitter cast into it.");
    let presets = look::LURES.iter().map(|p| (p.name, p.description, p.thin));
    if let Some(i) = preset_grid(ui, tips, Some(look.lure.preset), presets) {
        look.pick_preset(Finish::LurePlastic, i, size);
    }
    let s = &mut look.lure;
    theme::slider(ui, "Flake Size", &mut s.flake_size, 0.25..=3.0, two);
    theme::slider(ui, "Flake Amount", &mut s.flake_amount, 0.0..=2.0, two);
    theme::slider(ui, "Sparkle", &mut s.sparkle, 0.0..=3.0, two);
    theme::slider(ui, "Translucency", &mut s.translucency, 0.25..=3.0, two);
    theme::slider(ui, "Gloss", &mut s.gloss, 0.0..=1.0, two);
}

pub(super) fn metal(ui: &mut egui::Ui, look: &mut Look, tips: bool, size: f32) {
    theme::hint(ui, "Aged metal: a coat in the recesses, worn bright on the edges.");
    let presets = look::METALS.iter().map(|p| (p.name, p.description, p.coat_a));
    if let Some(i) = preset_grid(ui, tips, Some(look.metal.preset), presets) {
        look.pick_preset(Finish::Metal, i, size);
    }
    let s = &mut look.metal;
    theme::slider(ui, "Exposed Metal", &mut s.exposure, 0.0..=2.0, two);
    theme::slider(ui, "Edge Wear", &mut s.edge_wear, 0.0..=2.0, two);
    tip(
        theme::slider(ui, "Burnish", &mut s.burnish, 0.0..=1.0, percent), tips,
        "Polish high points to bright bare metal. Edge Wear controls how much of the original coat wears away.",
    );
    theme::slider(ui, "Wash", &mut s.wash, 0.0..=1.5, two);
    tip(
        theme::slider(ui, "Grime", &mut s.grime, 0.0..=1.0, percent), tips,
        "Collect dark, uneven residue in grooves and pits. Detail controls sensitivity to curvature.",
    );
    tip(
        theme::slider(ui, "Oxidation", &mut s.oxidation, 0.0..=1.0, percent), tips,
        "Grow rough patches of verdigris on warm metals and iron oxide on cooler metals.",
    );
    tip(
        theme::slider(ui, "Heat Tint", &mut s.heat_tint, 0.0..=1.0, percent), tips,
        "Temper exposed metal from straw through violet to blue. Pattern Size and Pattern move the patches.",
    );
    theme::slider(ui, "Detail", &mut s.detail, 0.25..=3.0, two);
    theme::slider(ui, "Weathering", &mut s.weathering, 0.0..=2.0, two);
    theme::slider(ui, "Pattern Size", &mut s.pattern_size, 0.25..=3.0, two);
    theme::slider(ui, "Gloss", &mut s.gloss, 0.0..=2.0, two);
    theme::slider(ui, "Pattern", &mut s.seed, 0.0..=1.0, percent);
    let w = ui.available_width();
    if tip(theme::button(ui, w, "Shuffle Pattern", ButtonStyle::default()), tips, "Move the blotches somewhere random.")
        .clicked()
    {
        s.seed = random(ui);
    }
}

pub(super) fn clay(ui: &mut egui::Ui, look: &mut Look, tips: bool, size: f32) {
    theme::hint(ui, "Sculptor's oil clay: satin, a wet highlight, richer in the recesses.");
    let presets = look::CLAYS.iter().map(|p| (p.name, p.description, p.color));
    if let Some(i) = preset_grid(ui, tips, Some(look.clay.preset), presets) {
        look.pick_preset(Finish::Clay, i, size);
    }
    let s = &mut look.clay;
    theme::slider(ui, "Gloss", &mut s.gloss, 0.0..=2.0, two);
    theme::slider(ui, "Wetness", &mut s.wetness, 0.0..=2.0, two);
    theme::slider(ui, "Subsurface", &mut s.subsurface, 0.0..=2.0, two);
    theme::slider(ui, "Recess", &mut s.recess, 0.0..=2.0, two);
    theme::slider(ui, "Detail", &mut s.detail, 0.25..=3.0, two);
    theme::slider(ui, "Grain", &mut s.grain, 0.0..=3.0, two);
    theme::slider(ui, "Tool Marks", &mut s.tool_marks, 0.0..=2.0, two);
}

pub(super) fn wood(ui: &mut egui::Ui, look: &mut Look, tips: bool, size: f32) {
    theme::hint(ui, "Carved, waxed wood: rings around a log through the model.");
    let presets = look::WOODS.iter().map(|p| (p.name, p.description, p.early));
    if let Some(i) = preset_grid(ui, tips, Some(look.wood.preset), presets) {
        look.pick_preset(Finish::Wood, i, size);
    }
    let s = &mut look.wood;
    theme::heading(ui, "Grain Runs");
    if let Some(i) = choice(ui, &["Vertical", "Left-Right", "Front-Back"], s.axis) {
        s.axis = i;
    }
    theme::slider(ui, "Grain", &mut s.grain, 0.0..=2.0, two);
    theme::slider(ui, "Grain Scale", &mut s.grain_scale, 0.25..=3.0, two);
    theme::slider(ui, "Edge Wear", &mut s.edge_wear, 0.0..=2.0, two);
    theme::slider(ui, "Patina", &mut s.patina, 0.0..=2.0, two);
    theme::slider(ui, "Detail", &mut s.detail, 0.25..=3.0, two);
    theme::slider(ui, "Weathering", &mut s.weathering, 0.0..=2.0, two);
    theme::slider(ui, "Sheen", &mut s.sheen, 0.0..=2.0, two);
    theme::slider(ui, "Cracks", &mut s.cracks, 0.0..=2.0, two);
    theme::slider(ui, "Heart of the Log", &mut s.seed, 0.0..=1.0, percent);
    let w = ui.available_width();
    if tip(theme::button(ui, w, "Shuffle Grain", ButtonStyle::default()), tips, "Run the log's heart somewhere random.")
        .clicked()
    {
        s.seed = random(ui);
    }
}

/// A number in 0..1 that differs from click to click.
pub(super) fn resin(ui: &mut egui::Ui, look: &mut Look, tips: bool, size: f32) {
    let presets = look::RESINS.iter().map(|p| (p.name, p.description, p.color));
    if let Some(i) = preset_grid(ui, tips, Some(look.resin.preset), presets) {
        look.pick_preset(Finish::Resin, i, size);
    }
    let s = &mut look.resin;
    tip(
        theme::slider(ui, "Clarity", &mut s.clarity, 0.1..=4.0, two),
        tips,
        "How see-through it is: more lets the light further in before the resin's colour takes over.",
    );
    tip(theme::slider(ui, "Haze", &mut s.haze, 0.0..=3.0, two), tips, "Milkiness: light scattered inside, as in a frosted print.");
    tip(
        theme::slider(ui, "Frost", &mut s.frost, 0.0..=2.0, two),
        tips,
        "A satin, etched surface like frosted glass: what is behind blurs and thin parts glow in the glass's colour. 0 polished, 2 fully frosted.",
    );
    theme::slider(ui, "Gloss", &mut s.gloss, 0.0..=1.0, two);
    tip(
        theme::checkbox(ui, &mut look.volume_haze, "Volume Haze", ACCENT()),
        tips,
        "Path tracing scatters light inside the resin. Thick areas look milkier than thin edges. Best on closed meshes.",
    );
    if look.volume_haze {
        theme::slider(ui, "Forward Scatter", &mut look.scatter_forward, 0.0..=0.75, two);
    }
    tip(
        theme::slider(ui, "Caustics", &mut look.caustics, 0.0..=1.0, percent),
        tips,
        "Focus light through resin onto the floor in path tracing. Try a small, bright light and a closed, polished shape.",
    );
    if look.caustics > 0.0 && !look.floor.on {
        theme::checkbox(ui, &mut look.floor.on, "Enable Floor for Caustics", ACCENT());
    }
}

fn random(ui: &egui::Ui) -> f32 {
    let t = ui.input(|i| i.time);
    (t * 1000.0).sin().abs().fract() as f32
}

/// The Lighting card: the preset rig and the HDRI environment.
pub fn lighting(ui: &mut egui::Ui, o: &mut Options, actions: &mut Vec<Action>) {
    let tips = o.tooltips;
    let summary = super::lights::summary(&o.look);
    theme::category(ui, "Lighting", Color32::from_rgb(255, 196, 110), summary, false, |ui| {
        if o.matcap_on {
            theme::hint(ui, "A matcap carries its own lighting. Turn Matcap off to see these lights.");
        }
        // Presets, or My Lights: the user's own lights, with rows of their
        // own in place of the preset's (lights.rs).
        let own = super::lights::card(ui, o);
        let look = &mut o.look;
        tip(
            theme::checkbox(ui, &mut look.sample_bounces, "Sample Bounce Lights", ACCENT()),
            tips,
            "For three lights or more, sample two lights per indirect bounce. Keeps every direct highlight. May add grain in indirect light.",
        );
        // (Not indented: the preset's rows are as they were.)
        'preset: {
        if own {
            break 'preset;
        }
        let presets = look::LIGHTING.iter().map(|p| (p.name, p.description, p.lights[0].color));
        if let Some(i) = preset_grid(ui, tips, Some(look.lighting), presets) {
            look.lighting = i;
        }
        if let Some(i) = choice(ui, &["3-Point", "5-Point"], look.five_point as usize) {
            look.five_point = i == 1;
        }
        theme::slider(ui, "Brightness", &mut look.brightness, 0.0..=look::MAX_BRIGHTNESS, two);
        theme::slider(ui, "Rotation", &mut look.rotation, -180.0..=180.0, |v| format!("{v:.0}\u{b0}"));
        tip(
            theme::checkbox(ui, &mut look.follow_camera, "Follow Camera", ACCENT()),
            tips,
            "Keep the key light at the upper left of the view. Off freezes the lights where they are.",
        );
        tip(theme::checkbox(ui, &mut look.shadows, "Shadows", ACCENT()), tips, "The key light casts a soft shadow.");
        tip(
            theme::checkbox(ui, &mut look.softboxes, "Softbox Lights", ACCENT()),
            tips,
            "Light with softboxes, as a photo studio does: long soft highlights on glossy surfaces. Off, each light is a point far away.",
        );
        tip(
            theme::slider(ui, "Light Size", &mut look.shadow_softness, 0.0..=4.0, two),
            tips,
            "How big the lights are: bigger spreads the highlights and softens the shadows, which stay crisp where they touch. 1 is the preset's own, 0 is hard points.",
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
        }

        theme::heading(ui, "HDRI Environment");
        // Sun & Sky's sky stands in for the HDRI while it is on (sky.rs):
        // its settings are kept, greyed out. (Not indented, as they were.)
        let sky = look.sky.on;
        if sky {
            theme::hint(ui, "Sun & Sky is on: its sky stands in for the HDRI. Your HDRI and these settings come back when you pick Presets or My Lights.");
        }
        ui.add_enabled_ui(!sky, |ui| {
        let hdri = &mut look.hdri;
        let color = if hdri.failed { theme::ERROR } else { theme::HINT() };
        ui.add(egui::Label::new(egui::RichText::new(&hdri.status).font(theme::font(11.0)).color(color)).wrap());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let w = theme::row_width(ui, 2, 6.0);
            let load = theme::button(ui, w, "Load...", ButtonStyle::default());
            if tip(load, tips, "Light the scene from a 360 degree picture (.hdr, .exr, .png, .jpg).").clicked() {
                actions.push(Action::LoadHdri);
            }
            ui.add_enabled_ui(hdri.loaded, |ui| {
                if theme::button(ui, w, "Clear", ButtonStyle::default()).clicked() {
                    actions.push(Action::ClearHdri);
                }
            });
        });
        if hdri.loaded {
            theme::checkbox(ui, &mut hdri.enabled, "Light with the HDRI", ACCENT());
            tip(
                theme::checkbox(ui, &mut hdri.shadows, "HDRI Casts Shadows", ACCENT()),
                tips,
                "In Path Traced renders and Rendered View, the picture's own lights (a sun, a window, studio panels) light the model from where they are and cast their own shadows, as in a photograph. Off, the picture lights matte surfaces as a soft even glow, as the viewport shows it.",
            );
            theme::slider(ui, "HDRI Rotation", &mut hdri.rotation, 0.0..=360.0, |v| format!("{v:.0}\u{b0}"));
            if hdri.brightest.is_some() {
                ui.label(egui::RichText::new("Brightest Light From").font(theme::font(12.0)).color(theme::TEXT()));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let w = theme::row_width(ui, 4, 6.0);
                    for side in look::LightSide::ALL {
                        let button = theme::button(ui, w, side.name(), ButtonStyle::default());
                        if tip(
                            button,
                            tips,
                            "Turns the HDRI so its brightest light (the sun, a window) shines from this side of the view. Front lights the side you see; Back makes a rim light.",
                        )
                        .clicked()
                        {
                            hdri.aim = Some(side);
                        }
                    }
                });
            }
            theme::slider(ui, "Exposure", &mut hdri.exposure, 0.0..=4.0, two);
            theme::slider(ui, "Ambient", &mut hdri.ambient, 0.0..=3.0, two);
            theme::slider(ui, "Reflection", &mut hdri.reflection, 0.0..=1.0, two);
        }
        });
        // The reflection cube's size: a setting of this computer, not of the scene.
        let sizes = crate::render::quality::REFLECTION_SIZES;
        let at = sizes.iter().position(|&s| s == o.quality.reflection_size()).unwrap_or(0);
        ui.label(egui::RichText::new("Reflection Detail").font(theme::font(12.0)).color(theme::TEXT()));
        if let Some(i) = choice(ui, &["Sharp", "Finest"], at) {
            o.quality.reflections = sizes[i];
        }
    });
}

/// The backdrop and the post effects.
pub fn effects(ui: &mut egui::Ui, o: &mut Options, actions: &mut Vec<Action>) {
    let tips = o.tooltips;
    theme::category(ui, "Backdrop & Effects", Color32::from_rgb(150, 205, 240), "", false, |ui| {
        theme::heading(ui, "Background");
        let hdri = o.look.hdri.active();
        let selected = if o.look.hdri_background && hdri {
            2
        } else if o.gradient_background {
            1
        } else {
            0
        };
        if let Some(i) = choice(ui, &["Flat", "Gradient", "HDRI"], selected) {
            o.look.hdri_background = i == 2;
            if i < 2 {
                o.gradient_background = i == 1;
            }
        }
        if o.look.hdri_background && !hdri {
            theme::hint(ui, "Load an HDRI under Lighting to show it here.");
        }
        if o.look.sky.on && o.look.sky.behind {
            theme::hint(ui, "Sun & Sky's sky shows behind the model now: Show the Sky Behind, under Lighting, puts this background back.");
        }
        if selected < 2 {
            color_row(ui, if selected == 1 { "Bottom" } else { "Colour" }, &mut o.background);
        }
        if selected == 1 {
            color_row(ui, "Top", &mut o.background_top);
            theme::slider(ui, "Gradient Bias", &mut o.look.gradient_bias, 0.2..=4.0, two);
        }

        let look = &mut o.look;
        theme::heading(ui, "Floor");
        tip(
            theme::checkbox(ui, &mut look.floor.on, "Shadow Floor", ACCENT()),
            tips,
            "A floor under the model that is the background itself: it catches the key light's shadow and the contact shading where the model meets it, and fades out all round. Lit shading only.",
        );
        if look.floor.on {
            let floor = &mut look.floor;
            theme::slider(ui, "Shadow", &mut floor.shadow, 0.0..=1.0, two);
            tip(
                theme::slider(ui, "Reflection", &mut floor.reflection, 0.0..=1.0, two),
                tips,
                "A glossy floor: the model reflected in it. Draws the model a second time while it is on.",
            );
            if floor.reflection > 0.0 {
                theme::slider(ui, "Blur", &mut floor.roughness, 0.0..=1.0, two);
                tip(
                    theme::checkbox(ui, &mut floor.ggx, "GGX Reflection", ACCENT()),
                    tips,
                    "In path tracing, use a rough reflective surface with stronger grazing reflections. High blur may need more samples.",
                );
            }
        }
        theme::heading(ui, "Fog");
        tip(
            theme::slider(ui, "Fog", &mut look.fog, 0.0..=1.0, percent),
            tips,
            "Haze round the model, lit by the lights. The model's shadow cuts it into beams of light: put a light behind the model to see them. The view shows a preview of it; a Path Traced render shows it in full, beams and all.",
        );
        if look.fog > 0.0 {
            tip(
                theme::slider(ui, "Spread", &mut look.fog_spread, 0.25..=6.0, two),
                tips,
                "How far the fog reaches round the model, in model sizes. It thins out smoothly toward its edge.",
            );
            let mist = |v: f32| if v >= 0.999 { "Whole Scene".to_owned() } else { percent(v) };
            tip(
                theme::slider(ui, "Mist Height", &mut look.fog_height, 0.0..=1.0, mist),
                tips,
                "How high the fog reaches. At the top it fills the whole scene. Lower, it sinks into a mist lying on the floor that thins out going up, so the model's base stands in mist and its top is clear. Works with the floor off too.",
            );
            tip(
                theme::slider(ui, "Glow Toward Lights", &mut look.fog_toward, 0.0..=0.95, percent),
                tips,
                "How much brighter the fog looks toward a light than away from it. High makes a bright halo and strong beams round a light behind the model.",
            );
            color_row(ui, "Fog Colour", &mut look.fog_color);
            theme::hint(ui, "Lit shading previews spotlight beams. Use Rendered View or a Path Traced picture to see shadows in the fog.");
        }
        theme::heading(ui, "Bloom");
        theme::checkbox(ui, &mut look.bloom, "Enabled", ACCENT());
        if look.bloom {
            theme::slider(ui, "Intensity", &mut look.bloom_intensity, 0.0..=3.0, two);
            theme::slider(ui, "Threshold", &mut look.bloom_threshold, 0.0..=2.0, two);
        }
        theme::heading(ui, "Vignette");
        theme::checkbox(ui, &mut look.vignette, "Enabled", ACCENT());
        if look.vignette {
            theme::slider(ui, "Intensity", &mut look.vignette_intensity, 0.0..=1.0, two);
            theme::slider(ui, "Smoothness", &mut look.vignette_smoothness, 0.01..=1.0, two);
        }
        theme::heading(ui, "Depth of Field");
        tip(
            theme::checkbox(ui, &mut look.depth_of_field, "Enabled", ACCENT()),
            tips,
            "Blurs what is nearer or farther than the focus distance, like a camera lens.",
        );
        if look.depth_of_field {
            // At the settings it starts with there is next to nothing to see.
            theme::hint(ui, "A close-up effect: bring Focus Distance in to the model, then lower Aperture.");
            if !look.physical_lens || !look.focus_pivot {
                tip(
                    theme::slider(ui, "Focus Distance", &mut look.focus_distance, 0.1..=10.0, two),
                    tips,
                    "Distance from the camera that stays sharp.",
                );
            }
            tip(
                theme::slider(ui, "Aperture (lower = blurrier)", &mut look.aperture, 1.0..=32.0, |v| format!("f/{v:.1}")),
                tips,
                "The lens opening: lower values blur what is out of focus more.",
            );
            tip(
                theme::checkbox(ui, &mut look.physical_lens, "Physical Lens", ACCENT()),
                tips,
                "Uses the camera field of view, focus and f-number to simulate a nine-blade aperture in Rendered View and path-traced pictures.",
            );
            if look.physical_lens {
                tip(
                    theme::checkbox(ui, &mut look.focus_pivot, "Focus on Pivot", ACCENT()),
                    tips,
                    "Keep the point you orbit around sharp as the camera moves. Switch off to set the focus distance by hand.",
                );
                theme::hint(ui, "Use Rendered View to preview the nine-blade lens.");
            }
        }
        theme::heading(ui, "Colour");
        theme::checkbox(ui, &mut look.grading, "Adjust", ACCENT());
        if look.grading {
            theme::slider(ui, "Saturation", &mut look.saturation, -100.0..=100.0, |v| format!("{v:.0}"));
            theme::slider(ui, "Contrast", &mut look.contrast, -100.0..=100.0, |v| format!("{v:.0}"));
        }
        // A colour table: a grade made in a photo or video tool.
        let lut = &mut look.lut;
        let color = if lut.failed { theme::ERROR } else { theme::HINT() };
        ui.add(egui::Label::new(egui::RichText::new(&lut.status).font(theme::font(11.0)).color(color)).wrap());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let w = theme::row_width(ui, 2, 6.0);
            let load = theme::button(ui, w, "Load LUT...", ButtonStyle::default());
            if tip(load, tips, "Grade the picture with a colour table (.cube) made in a photo or video tool.").clicked() {
                actions.push(Action::LoadLut);
            }
            ui.add_enabled_ui(lut.loaded, |ui| {
                if theme::button(ui, w, "Clear", ButtonStyle::default()).clicked() {
                    actions.push(Action::ClearLut);
                }
            });
        });
        if lut.loaded {
            theme::slider(ui, "LUT Strength", &mut lut.strength, 0.0..=1.0, percent);
        }
        tip(
            theme::slider(ui, "Film Grain", &mut look.film_grain, 0.0..=1.0, percent),
            tips,
            "A fine grain over the picture, as film has: strongest in the mid tones.",
        );
        tip(
            theme::slider(ui, "Sharpen", &mut look.sharpen, 0.0..=1.0, percent),
            tips,
            "Crisper edges and detail, without the bright halos plain sharpening leaves.",
        );
        theme::heading(ui, "Tone Curve");
        tip(
            theme::slider(ui, "Exposure", &mut look.exposure, -4.0..=4.0, |v| format!("{v:+.1} EV")),
            tips,
            "Brightens or darkens the whole picture in camera stops: +1 is twice the light.",
        );
        // Two rows: the curves for presenting work, then the older ones.
        let at = Tonemap::ALL.iter().position(|&t| t == look.tonemap).unwrap_or(0);
        let labels = Tonemap::ALL.map(Tonemap::label);
        if let Some(i) = choice(ui, &labels[..3], at) {
            look.tonemap = Tonemap::ALL[i];
        }
        if let Some(i) = choice(ui, &labels[3..], at.wrapping_sub(3)) {
            look.tonemap = Tonemap::ALL[i + 3];
        }
        let note = match look.tonemap {
            Tonemap::PbrNeutral => "Keeps colours true: the one for product shots.",
            Tonemap::SoftHdr => "Keeps bright reflections distinct while preserving midtones.",
            Tonemap::Agx => "Filmic: rolls bright colours off gently.",
            _ => "",
        };
        if tips && !note.is_empty() {
            theme::hint(ui, note);
        }
        ui.add_space(4.0);
        tip(
            theme::checkbox(ui, &mut look.ambient_occlusion, "Ambient Occlusion", ACCENT()),
            tips,
            "Soft contact shadows in creases and where forms meet (lit shading only).",
        );
        tip(
            theme::checkbox(ui, &mut look.contact_shadows, "Contact Shadows", ACCENT()),
            tips,
            "Crisp shadows in fine creases from every light, finer than the key light's shadow can draw. Added once the view holds still (lit shading with Cavity or Ambient Occlusion on).",
        );
        // How the still picture is refined: settings of this computer.
        theme::heading(ui, "Still Picture");
        let quality = &mut o.quality;
        tip(
            theme::checkbox(ui, &mut quality.steady, "Steady Lighting", ACCENT()),
            tips,
            "Draw every frame the same way, moving or still, so the light never shifts when you stop a stroke or an orbit. Softbox highlights and shadows are drawn the quicker way and Contact Shadows are left out. Render Picture still uses full quality.",
        );
        // Steady Lighting never refines: the choice is hidden meanwhile.
        if !quality.steady {
            tip(
                theme::checkbox(ui, &mut quality.refine, "Refine When Still", ACCENT()),
                tips,
                "When nothing moves, keep drawing the picture a little differently and average it: smooth edges, clean soft shadows. Never during a stroke or an orbit.",
            );
        }
        if quality.refine && !quality.steady {
            let counts = crate::render::quality::SAMPLE_COUNTS;
            let at = counts.iter().position(|&n| n == quality.refine_samples()).unwrap_or(1);
            let labels = counts.map(|n| n.to_string());
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            if let Some(i) = choice(ui, &labels, at) {
                quality.samples = counts[i];
            }
        }
        // The space the last row's hover needs before the card's edge.
        let _ = ui.allocate_exact_size(vec2(1.0, 2.0), Sense::hover());
    });
}
