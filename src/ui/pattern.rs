use super::theme::{self, ButtonStyle};
use crate::{
    doc::{Action, Doc},
    pattern::Pattern,
    sculpt::alpha::{self, AlphaImage},
};
use egui::{ColorImage, TextureHandle, TextureOptions, Ui};

fn preview(ui: &mut Ui, p: &Pattern, image: Option<&AlphaImage>) {
    type Cache = (Pattern, usize, TextureHandle);
    let id = ui.id().with("pattern_swatch");
    let key = image.map_or(0, |a| a as *const _ as usize);
    let cached = ui.data(|d| d.get_temp::<Cache>(id));
    let tex = if let Some((_, _, tex)) = cached.filter(|(s, k, _)| s == p && *k == key) {
        tex
    } else {
        let w = 256;
        let h = 128;
        let density = 64.0;
        let value = |x: usize, y: usize| {
            p.sample(x as f32 / density, y as f32 / (density * p.pitch), image) * p.height * density
        };
        let mut pixels = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let z = value(x, y);
                let n = glam::Vec3::new(z - value(x + 1, y), z - value(x, y + 1), 1.).normalize();
                let l = (0.36 + 0.58 * n.dot(glam::Vec3::new(-0.42, -0.65, 0.63)) + 0.018 * z)
                    .clamp(0.12, 1.);
                pixels.extend([(202. * l) as u8, (225. * l) as u8, (239. * l) as u8]);
            }
        }
        let tex = ui.ctx().load_texture(
            "Pattern relief",
            ColorImage::from_rgb([w, h], &pixels),
            TextureOptions::LINEAR,
        );
        ui.data_mut(|d| d.insert_temp(id, (p.clone(), key, tex.clone())));
        tex
    };
    let w = ui.available_width();
    ui.image((tex.id(), egui::vec2(w, w * 0.5)));
}

pub fn card(ui: &mut Ui, doc: &mut Doc, actions: &mut Vec<Action>) {
    let p = &mut doc.opts.pattern;
    let summary = format!("{} · {:.0}", p.style, p.count);
    theme::category(ui, "Surface Pattern", theme::MASK, &summary, false, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (key, label) in [
                ("fish", "Fish"),
                ("reptile", "Reptile"),
                ("dragon", "Dragon"),
                ("alpha", "Alpha"),
            ] {
                if ui.selectable_label(p.style == key, label).clicked() {
                    p.preset(key);
                }
            }
        });
        if p.style == "alpha" {
            egui::ComboBox::from_id_salt("pattern_image")
                .selected_text(if p.alpha.is_empty() {
                    "Choose picture"
                } else {
                    &p.alpha
                })
                .show_ui(ui, |ui| {
                    for entry in alpha::listing() {
                        ui.selectable_value(&mut p.alpha, entry.name.clone(), entry.name);
                    }
                });
            ui.horizontal(|ui| {
                if ui.button("Import Alpha…").clicked() {
                    actions.push(Action::ImportAlpha);
                }
                ui.checkbox(&mut p.invert, "Invert");
            });
            theme::hint(
                ui,
                "Use Gap for isolated motifs. Leave it at zero for a seamless texture.",
            );
        }
        let valid = match p.image() {
            Ok(image) => {
                preview(ui, p, image);
                true
            }
            Err(_) => {
                theme::hint(ui, "Choose a grayscale image. White raises the surface.");
                false
            }
        };
        let slide = |ui: &mut Ui, label: &str, v: &mut f32, max: f32| {
            theme::slider(ui, label, v, 0.0..=max, |x| format!("{:.0}%", 100. * x));
        };
        theme::slider(ui, "Height", &mut p.height, -0.25..=0.25, |x| {
            format!("{:.1}%", 100. * x)
        });
        theme::slider(ui, "Row spacing", &mut p.pitch, 0.25..=2., |x| {
            format!("{:.0}%", 100. * x)
        });
        if p.style != "alpha" {
            slide(ui, "Point", &mut p.point, 1.);
            slide(ui, "Ridge", &mut p.ridge, 1.);
        }
        slide(
            ui,
            if p.style == "alpha" {
                "Gap"
            } else {
                "Edge softness"
            },
            &mut p.gap,
            0.4,
        );
        slide(ui, "Stagger", &mut p.stagger, 1.);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (key, label) in [
                ("wrap", "Wrap"),
                ("sphere", "Sphere"),
                ("planar", "Planar"),
                ("blend", "Blend"),
            ] {
                ui.selectable_value(&mut p.mapping, key.into(), label);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Axis");
            for key in ["auto", "x", "y", "z"] {
                ui.selectable_value(&mut p.axis, key.into(), key.to_uppercase());
            }
        });
        theme::slider(ui, "Repeats", &mut p.count, 3.0..=256., |v| {
            format!("{v:.0}")
        });
        p.count = p.count.round();
        if matches!(p.mapping.as_str(), "wrap" | "sphere") {
            ui.checkbox(&mut p.auto_tips, "Auto tips");
            if p.auto_tips {
                theme::hint(
                    ui,
                    "Cover the ends where rows pinch together. Masks still protect details.",
                );
                theme::slider(ui, "Tip radius", &mut p.tip_radius, 0.1..=0.85, |x| {
                    format!("{:.0}%", x * 100.)
                });
                theme::slider(ui, "Tip tile size", &mut p.tip_scale, 0.25..=1.5, |x| {
                    format!("{:.0}%", x * 100.)
                });
                theme::slider(ui, "Tip rotation", &mut p.tip_angle, -180.0..=180., |x| {
                    format!("{x:.0}°")
                });
            }
        }
        slide(ui, "Shift across", &mut p.phase, 1.);
        slide(ui, "Shift rows", &mut p.offset, 1.);
        ui.checkbox(&mut p.flip, "Reverse direction");
        theme::slider(ui, "Mask feather", &mut p.feather, 0.0..=3., |x| {
            format!("{x:.2} tiles")
        });
        theme::hint(
            ui,
            "Paint a mask to protect details. Hidden faces stay fixed. Subdivide first for small patterns.",
        );
        ui.add_enabled_ui(valid && p.height != 0., |ui| {
            if theme::button(
                ui,
                ui.available_width(),
                "Apply Surface Pattern",
                ButtonStyle::default(),
            )
            .clicked()
            {
                actions.push(Action::SurfacePattern);
            }
        });
    });
}
