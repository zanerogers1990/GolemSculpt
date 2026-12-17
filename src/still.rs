//! Render Picture: the view as it is, saved as one finished PNG at a size of
//! its own, refined over as many samples as asked (render/refine.rs), with
//! the backdrop or without it. Its card in the File panel is here; the
//! drawing and saving are in app/still.rs.
//!
//! The picture is drawn as a recording's are: into a target of its own
//! (`capture::Target`), from the window's camera as it was when Render was
//! pressed, never a grab of the window. A few samples are drawn each frame,
//! so the window keeps answering and the card can show how far it has got.

use egui::{Color32, LayerId, Stroke, StrokeKind, vec2};

use crate::doc::Doc;
use crate::ui::theme::{self, ACCENT, ButtonStyle};

/// How many times the window's size a render can be.
pub const SCALES: [u32; 4] = [1, 2, 3, 4];
/// How many samples a render can be refined to.
pub const SAMPLES: [u32; 5] = [16, 64, 128, 256, 1024];
/// The longest side a render is drawn at. Past this one picture's working
/// textures take several gigabytes, and an 8K picture is already more than
/// any store listing or client preview asks for.
pub const MAX_SIDE: u32 = 8192;

/// The picture's shape.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Shape {
    /// The viewport's own: everything the view shows is in the picture.
    #[default]
    Viewport,
    /// 16:9, 1:1 and 9:16: the middle of the view that has that shape.
    Wide,
    Square,
    Tall,
}

impl Shape {
    pub const ALL: [Shape; 4] = [Shape::Viewport, Shape::Wide, Shape::Square, Shape::Tall];

    pub fn label(self) -> &'static str {
        match self {
            Shape::Viewport => "Viewport",
            Shape::Wide => "16:9",
            Shape::Square => "1:1",
            Shape::Tall => "9:16",
        }
    }

    /// A fixed shape's picture at 1x (1080 on its short side, as a
    /// turntable loop's sizes are); the viewport's has the window's size.
    pub fn base(self) -> Option<(u32, u32)> {
        match self {
            Shape::Viewport => None,
            Shape::Wide => Some((1920, 1080)),
            Shape::Square => Some((1080, 1080)),
            Shape::Tall => Some((1080, 1920)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub shape: Shape,
    /// A size in pixels to render at, whatever the shape and scale say: an
    /// agent's `render_picture` with a width and height.
    pub exact: Option<(u32, u32)>,
    /// Times the window's size, or the shape's own.
    pub scale: u32,
    pub samples: u32,
    /// Leave the backdrop out: the PNG is see-through wherever the model is not.
    pub transparent: bool,
    /// Trace the picture's light with the graphics card's ray tracing
    /// (render/ray.rs), on a card that has it.
    pub ray_traced: bool,
    /// With `ray_traced`: trace all of it, every bounce from the camera on,
    /// as Cycles does (render/path.rs).
    pub path_traced: bool,
    /// With `path_traced`: smooth away the noise left once the samples are
    /// in (render/denoise.rs).
    pub denoise: bool,
    /// With `denoise`: Intel's denoiser (render/oidn.rs) where its files
    /// are beside the exe, the built-in one otherwise.
    pub intel: bool,
    /// With `path_traced`: stop before `samples` once the picture is clean
    /// (app/still.rs), `samples` being the most it takes.
    pub stop_clean: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shape: Shape::Viewport,
            exact: None,
            scale: 2,
            samples: 256,
            transparent: false,
            ray_traced: true,
            path_traced: true,
            denoise: true,
            intel: true,
            stop_clean: true,
        }
    }
}

/// How a render's light is worked out, as the card offers it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lighting {
    /// As the viewport draws it.
    Viewport,
    /// The viewport's picture with traced shadows, bounced light and reflections.
    RayTraced,
    /// Every bounce of light traced from the camera on.
    PathTraced,
}

impl Settings {
    pub fn lighting(&self) -> Lighting {
        match (self.ray_traced, self.path_traced) {
            (false, _) => Lighting::Viewport,
            (true, false) => Lighting::RayTraced,
            (true, true) => Lighting::PathTraced,
        }
    }

    pub fn set_lighting(&mut self, lighting: Lighting) {
        (self.ray_traced, self.path_traced) = match lighting {
            Lighting::Viewport => (false, false),
            Lighting::RayTraced => (true, false),
            Lighting::PathTraced => (true, true),
        };
    }
}

/// The size of a render `scale` times `window`, brought down (keeping its
/// shape) until its longest side is no more than `MAX_SIDE` and `limit`.
pub fn size_for(window: (u32, u32), scale: u32, limit: u32) -> (u32, u32) {
    let (w, h) = (window.0.max(1) as f32 * scale.max(1) as f32, window.1.max(1) as f32 * scale.max(1) as f32);
    let longest = MAX_SIDE.min(limit).max(64) as f32;
    let shrink = (longest / w.max(h)).min(1.0);
    (((w * shrink).round() as u32).max(1), ((h * shrink).round() as u32).max(1))
}

/// The part of a `window`-shaped view that a `picture`-shaped render shows:
/// the largest piece of that shape that fits, in the middle, as the share
/// of the window's width and of its height that it takes.
pub fn frame_in(window: (u32, u32), picture: (u32, u32)) -> (f32, f32) {
    let shape = |(w, h): (u32, u32)| w.max(1) as f32 / h.max(1) as f32;
    let (window, picture) = (shape(window), shape(picture));
    // A pixel's rounding is not a different shape.
    if (picture / window - 1.0).abs() < 0.004 {
        (1.0, 1.0)
    } else if picture > window {
        (1.0, window / picture)
    } else {
        (picture / window, 1.0)
    }
}

/// The vertical field of view, in degrees, that frames just that part of a
/// view seen with `fov_y`. (The orthographic view's height follows the same
/// number.)
pub fn framed_fov(fov_y: f32, window: (u32, u32), picture: (u32, u32)) -> f32 {
    let (_, tall) = frame_in(window, picture);
    if tall >= 1.0 { fov_y } else { 2.0 * ((fov_y.to_radians() * 0.5).tan() * tall).atan().to_degrees() }
}

/// How far a render has got.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub samples: u32,
    pub total: u32,
    /// Every sample is in and the PNG is being written.
    pub saving: bool,
    /// Every sample is in and Intel's denoiser is at work on them.
    pub denoising: bool,
    /// Stop When Clean, once it has looked: the share of the picture's
    /// areas found clean so far, which take no more samples.
    pub clean: Option<f32>,
}

/// What the card's buttons ask the app to do; it picks these up each frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Render,
    Cancel,
    OpenFolder,
}

/// Rendered View: the viewport itself drawn by the path tracer, as a render
/// with Path Traced on would come out, whenever nothing is changing. It
/// starts again from one sample each time the view or the look changes and
/// refines to the card's Samples; while the model itself changes (a stroke,
/// a drag) the ordinary viewport shows. The app's side is in app/still.rs.
#[derive(Default)]
pub struct Live {
    /// The switch: on the bottom bar, and the agent's `rendered_view`.
    pub on: bool,
    /// While the view is traced: the samples it holds, and how many it
    /// refines to. `None` while the ordinary viewport shows.
    pub progress: Option<(u32, u32)>,
    /// The renderer's upload count last frame and how many frames it has
    /// held: the view is traced once the meshes have stopped changing.
    pub uploads: u64,
    pub held: u32,
    /// The app's clock when tracing began, held while it goes on: a moving
    /// glow would start the samples again every frame.
    pub clock: Option<f64>,
    /// Asked for by an agent that waits for the view to finish refining:
    /// called with what to answer once it has (app/bridge/look.rs).
    pub answer: Option<Box<dyn FnOnce(Result<String, String>) + Send>>,
    /// When that wait began: it is answered as it stands after a while.
    pub asked: Option<std::time::Instant>,
}

impl Live {
    /// What to tell an agent about the view.
    pub fn said(&self) -> String {
        match (self.on, self.progress) {
            (false, _) => "Rendered View is off: the viewport draws the ordinary way.".into(),
            (true, Some((shown, total))) if shown >= total => {
                format!("Rendered View is on, path traced and finished at {total} samples.")
            }
            (true, Some((shown, total))) => format!("Rendered View is on, path traced: {shown} of {total} samples so far."),
            (true, None) => "Rendered View is on, waiting for the model to hold still (or for a render to finish).".into(),
        }
    }
}

/// The Rendered View switch, for the bottom bar, with how far the view has
/// refined beside it. Nothing on a graphics card that cannot trace rays.
pub fn live_switch(ui: &mut egui::Ui, doc: &mut Doc) {
    let tips = doc.opts.tooltips;
    let still = &mut doc.still;
    if !still.rays {
        return;
    }
    let switch = theme::checkbox(ui, &mut still.live.on, "Rendered View", ACCENT());
    theme::tip(
        switch,
        tips,
        "Shows the view as a Path Traced render, live: real bounced light, soft shadows, reflections and glass, with the Look's finish in place of the matcap. With Denoise on, the preview smooths out after four samples and gets full denoising at the Render Picture sample goal. While you sculpt or move things the ordinary view shows.",
    );
    if let (true, Some((shown, total))) = (still.live.on, still.live.progress) {
        let words = if shown >= total { format!("{total} samples") } else { format!("{shown} / {total}") };
        ui.label(egui::RichText::new(words).font(theme::font(11.5)).color(theme::HINT()));
    }
}

#[derive(Default)]
pub struct Still {
    pub settings: Settings,
    /// Rendered View: the viewport path traced as it stands.
    pub live: Live,
    /// Set while a picture is being rendered.
    pub progress: Option<Progress>,
    /// One line for the card: where the last render went, or why it failed.
    pub status: String,
    pub status_ok: bool,
    pub request: Option<Request>,
    /// The window's size and the largest picture side this graphics card
    /// takes, which the app sets each frame, for the card to say what a
    /// render will come to.
    pub window: (u32, u32),
    pub limit: u32,
    /// Whether this graphics card traces rays, which the app sets too.
    pub rays: bool,
    /// The card was open this frame: the view shows the picture's frame.
    pub card_open: bool,
    /// The render or shots card is open and a path traced picture is selected.
    pub warm_picture: bool,
    /// For visual checks: keep the card open and scrolled into view.
    pub pinned: bool,
}

impl Still {
    /// The size a render would be now.
    pub fn size(&self) -> (u32, u32) {
        let (s, limit) = (&self.settings, self.limit.max(64));
        match (s.exact, s.shape.base()) {
            (Some(exact), _) => size_for(exact, 1, limit),
            (None, Some(base)) => size_for(base, s.scale, limit),
            (None, None) => size_for(self.window, s.scale, limit),
        }
    }
}

/// The picture whose frame the view shows, if any: a render's (`still`)
/// while one is under way or a card that renders pictures is `open`; a
/// camera move's (`recording`) while its card is open (`travel`) and it is
/// the only one, or the one the pointer was on last (`travel_last`).
pub(crate) fn guide_picture(
    rendering: bool,
    open: bool,
    travel: bool,
    travel_last: bool,
    still: (u32, u32),
    recording: (u32, u32),
) -> Option<(u32, u32)> {
    if rendering {
        Some(still)
    } else if travel && (travel_last || !open) {
        Some(recording)
    } else if open {
        Some(still)
    } else {
        None
    }
}

/// While the Render Picture card or the Shots card is open and the picture
/// is not the viewport's shape: the view outside the picture is dimmed and
/// the picture's edge drawn, so the shot can be framed before it is
/// rendered. The Camera Move card shows the frame of what it records the
/// same way; with it and one of the others open, the frame is that of the
/// card the pointer was on last.
pub fn frame_guide(ctx: &egui::Context, doc: &mut Doc) {
    let still = &mut doc.still;
    let open = std::mem::take(&mut still.card_open) | std::mem::take(&mut doc.shots.card_open);
    let travel = std::mem::take(&mut doc.shots.travel_open);
    still.warm_picture = open && !doc.opts.clean_view && still.settings.lighting() == Lighting::PathTraced;
    if doc.opts.clean_view {
        return;
    }
    let recording = (doc.turntable.settings.loop_width, doc.turntable.settings.loop_height);
    let Some(picture) = guide_picture(still.progress.is_some(), open, travel, doc.shots.travel_last, still.size(), recording) else {
        return;
    };
    let (wide, tall) = frame_in(still.window, picture);
    if wide >= 1.0 && tall >= 1.0 {
        return;
    }
    let screen = ctx.content_rect();
    let frame = egui::Rect::from_center_size(screen.center(), vec2(screen.width() * wide, screen.height() * tall));
    let p = ctx.layer_painter(LayerId::background());
    let dim = Color32::from_black_alpha(120);
    if wide < 1.0 {
        p.rect_filled(egui::Rect::from_min_max(screen.min, egui::pos2(frame.left(), screen.bottom())), 0.0, dim);
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(frame.right(), screen.top()), screen.max), 0.0, dim);
    } else {
        p.rect_filled(egui::Rect::from_min_max(screen.min, egui::pos2(screen.right(), frame.top())), 0.0, dim);
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(screen.left(), frame.bottom()), screen.max), 0.0, dim);
    }
    p.rect_stroke(frame, 0.0, Stroke::new(1.0, Color32::from_white_alpha(150)), StrokeKind::Inside);
}

/// The Render Picture card of the File panel.
pub fn card(ui: &mut egui::Ui, doc: &mut Doc) {
    let tips = doc.opts.tooltips;
    let tip = |r: egui::Response, text: &str| theme::tip(r, tips, text);
    let still = &mut doc.still;
    let summary = if still.progress.is_some() { "Rendering".to_owned() } else { String::new() };
    if still.pinned {
        theme::open_category(ui, "Render Picture");
        ui.scroll_to_cursor_animation(Some(egui::Align::TOP), egui::style::ScrollAnimation::none());
    }
    theme::category(ui, "Render Picture", Color32::from_rgb(235, 170, 120), &summary, false, |ui| {
        let busy = still.progress.is_some();
        still.card_open = true;
        let s = &mut still.settings;
        ui.add_enabled_ui(!busy, |ui| {
            theme::heading(ui, "Shape");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let w = theme::row_width(ui, Shape::ALL.len(), 4.0);
                for shape in Shape::ALL {
                    let style = ButtonStyle { active: (s.shape == shape).then_some(ACCENT()), height: 24.0, ..Default::default() };
                    let what = match shape {
                        Shape::Viewport => "The picture has the viewport's own shape: everything the view shows is in it.".to_owned(),
                        _ => {
                            let (width, height) = shape.base().unwrap_or_default();
                            let kind = match shape {
                                Shape::Wide => "A widescreen picture",
                                Shape::Square => "A square picture, for posts and shop listings",
                                _ => "An upright picture, for phones and reels",
                            };
                            format!("{kind}: {width} x {height} at 1x. The view dims outside the picture's frame, so you can line the shot up before rendering.")
                        }
                    };
                    if tip(theme::button(ui, w, shape.label(), style), &what).clicked() {
                        s.shape = shape;
                    }
                }
            });
            theme::heading(ui, "Size");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let w = theme::row_width(ui, SCALES.len(), 4.0);
                for scale in SCALES {
                    let style = ButtonStyle { active: (s.scale == scale).then_some(ACCENT()), height: 24.0, ..Default::default() };
                    let button = theme::button(ui, w, &format!("{scale}x"), style);
                    if tip(button, "Times the size of the viewport, or of the shape chosen above (2x of 16:9 is a 4K picture). The line below says what it comes to.").clicked() {
                        s.scale = scale;
                    }
                }
            });
            theme::heading(ui, "Samples");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let w = theme::row_width(ui, SAMPLES.len(), 4.0);
                for samples in SAMPLES {
                    let style = ButtonStyle { active: (s.samples == samples).then_some(ACCENT()), height: 24.0, ..Default::default() };
                    let button = theme::button(ui, w, &samples.to_string(), style);
                    if tip(button, "How many times the picture is drawn and averaged: more is smoother edges, cleaner soft shadows and glossier gloss, and takes longer.").clicked() {
                        s.samples = samples;
                    }
                }
            });
            tip(
                theme::checkbox(ui, &mut s.transparent, "Transparent Background", ACCENT()),
                "Leave the backdrop out: the PNG is see-through wherever the model is not, ready to put on any background.",
            );
            if still.rays {
                theme::heading(ui, "Lighting");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let choices = [
                        (Lighting::Viewport, "Viewport", "Lights the picture as the viewport does: the quickest."),
                        (
                            Lighting::RayTraced,
                            "Ray Traced",
                            "The viewport's picture with real soft shadows from every light, light bounced once off the model and the floor, the model reflected in itself, and the view through resin bent as glass bends it.",
                        ),
                        (
                            Lighting::PathTraced,
                            "Path Traced",
                            "Traces all the light, as Blender's Cycles does: light bounces many times between the model and the floor, creases fill with soft bounced light, reflections show the model's own finish, and resin is real glass. The slowest and the most real; 256 samples or more for a clean picture.",
                        ),
                    ];
                    let w = theme::row_width(ui, choices.len(), 4.0);
                    for (lighting, label, what) in choices {
                        let active = (s.lighting() == lighting).then_some(ACCENT());
                        let button = theme::button(ui, w, label, ButtonStyle { active, height: 24.0, ..Default::default() });
                        if tip(button, what).clicked() {
                            s.set_lighting(lighting);
                        }
                    }
                });
                if s.lighting() == Lighting::PathTraced {
                    tip(
                        theme::checkbox(ui, &mut s.stop_clean, "Stop When Clean", ACCENT()),
                        "Works through the picture area by area: each part stops taking samples as soon as it is clean enough, and the time goes to the parts that still need it. The samples above become the most any part takes. Simple parts finish in a fraction of the time; hard ones (glass, fog over detail, dark corners) keep going. With Intel's denoiser, open fog and other plain parts also stop once their denoised picture has stopped changing.",
                    );
                    tip(
                        theme::checkbox(ui, &mut s.denoise, "Denoise", ACCENT()),
                        "Once every sample is in, smooths away the grain that is left, keeping edges, detail and the finish's pattern sharp: a clean picture from far fewer samples. Off shows the samples as they are.",
                    );
                    if s.denoise && crate::render::oidn::present() {
                        tip(
                            theme::checkbox(ui, &mut s.intel, "Best Denoiser (Intel)", ACCENT()),
                            "Intel's Open Image Denoise, the one Blender uses: cleaner still, glass and fine detail included, from fewer samples. It takes a moment more at the end. Off uses the quick built-in one.",
                        );
                    }
                }
            }
        });
        let (width, height) = still.size();
        let traced = match (still.rays, still.settings.lighting()) {
            (true, Lighting::RayTraced) => ", ray traced",
            (true, Lighting::PathTraced) if still.settings.denoise => ", path traced, denoised",
            (true, Lighting::PathTraced) => ", path traced",
            _ => "",
        };
        theme::hint(ui, &format!("{width} x {height} PNG, {} samples{traced}, saved to Pictures\\Sculpt", still.settings.samples));

        let (label, style) = match still.progress {
            Some(_) => ("Cancel", ButtonStyle { active: Some(theme::SUB), ..Default::default() }),
            None => ("Render Picture", ButtonStyle { active: Some(ACCENT()), ..Default::default() }),
        };
        let render = theme::button(ui, ui.available_width(), label, style);
        let what = "Draws the view as it is now at the shape and size above, refined over that many samples, and saves it as a PNG. Lit shading only: a matcap is rendered as it shows.";
        if tip(render, what).clicked() {
            still.request = Some(if busy { Request::Cancel } else { Request::Render });
        }
        if let Some(p) = still.progress {
            let line = match (p.denoising, p.saving) {
                (true, _) => "Denoising...".to_owned(),
                (false, true) => "Saving the picture...".to_owned(),
                _ => match p.clean {
                    Some(clean) => format!("Rendering {} / {}, {:.0}% of the picture clean", p.samples, p.total, clean * 100.0),
                    None => format!("Rendering {} / {}", p.samples, p.total),
                },
            };
            theme::line(ui, &line, theme::HINT());
        } else if !still.status.is_empty() {
            let color = if still.status_ok { theme::OK } else { theme::ERROR };
            theme::line(ui, &still.status, color);
        }
        let open = theme::button(ui, ui.available_width(), "Open Pictures Folder", ButtonStyle::default());
        if tip(open, "Opens the folder rendered pictures are saved to.").clicked() {
            still.request = Some(Request::OpenFolder);
        }
        // The frame over the view is this card's again (see `frame_guide`).
        if ui.rect_contains_pointer(ui.min_rect()) {
            doc.shots.travel_last = false;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_another_shape_shows_the_middle_of_the_view() {
        // The viewport's own shape is all of it, a pixel's rounding included.
        assert_eq!(frame_in((1920, 1009), (3840, 2018)), (1.0, 1.0));
        assert_eq!(frame_in((1921, 1009), (3840, 2018)), (1.0, 1.0));
        assert_eq!(framed_fov(40.0, (1920, 1009), (3840, 2018)), 40.0);
        // Narrower: full height, the middle of the width, the same lens.
        let (wide, tall) = frame_in((1600, 900), (1080, 1080));
        assert!((wide - 0.5625).abs() < 1e-4 && tall == 1.0);
        assert_eq!(framed_fov(40.0, (1600, 900), (1080, 1080)), 40.0);
        // Wider: full width, the middle of the height, a narrower lens.
        let (wide, tall) = frame_in((1000, 1000), (1920, 1080));
        assert!(wide == 1.0 && (tall - 0.5625).abs() < 1e-4);
        let fov = framed_fov(40.0, (1000, 1000), (1920, 1080));
        let expected = 2.0 * ((20f32.to_radians()).tan() * 0.5625).atan().to_degrees();
        assert!((fov - expected).abs() < 1e-3 && fov < 40.0);
    }

    #[test]
    fn a_render_keeps_the_window_shape_and_no_side_passes_the_limit() {
        assert_eq!(size_for((1600, 900), 2, 16384), (3200, 1800));
        // A shape of its own is that shape at every scale, whatever the window; an exact size is itself.
        let mut still = Still { window: (1600, 900), limit: 16384, ..Default::default() };
        still.settings.shape = Shape::Square;
        assert_eq!(still.size(), (2160, 2160));
        still.settings.shape = Shape::Wide;
        assert_eq!(still.size(), (3840, 2160));
        still.settings.exact = Some((1500, 500));
        assert_eq!(still.size(), (1500, 500));
        assert_eq!(size_for((1600, 900), 1, 16384), (1600, 900));
        // 4x a 2560 x 1440 window would be 10240 wide: brought down to 8192.
        let (w, h) = size_for((2560, 1440), 4, 16384);
        assert_eq!(w, MAX_SIDE);
        assert!((w as f32 / h as f32 - 2560.0 / 1440.0).abs() < 0.01, "{w} x {h}");
        // A card that takes less than that.
        assert_eq!(size_for((1600, 900), 4, 4096).0, 4096);
        // Nonsense in, something drawable out.
        let (w, h) = size_for((0, 0), 0, 0);
        assert!(w >= 1 && h >= 1);
    }
}
