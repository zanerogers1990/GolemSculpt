//! The app's side of Render Picture (`crate::still`): taking the camera as
//! it is, drawing the picture a few samples a frame into a target of its
//! own, and writing the PNG on a worker thread.

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use winit::event_loop::ActiveEventLoop;

use super::Running;
use super::bridge::Reply;
use crate::capture::{self, Target};
use crate::still::{Progress, Request};
use crate::timelapse::rig::Shot;

/// How long a frame may spend drawing samples, so the window keeps
/// answering while a picture renders.
const FRAME_BUDGET: Duration = Duration::from_millis(40);
/// Frames a scripted render lets pass first, so it is of a settled view.
const SCRIPT_LEAD_IN: u32 = 12;
/// Stop When Clean: the fewest samples a picture is measured at, and how
/// unsure a pixel's brightness may still be (path.rs's `NOISE`) with the
/// denoiser to come and without it, and the share of an area's pixels that
/// may be unsurer than that when the area is found clean.
const CLEAN_FIRST: u32 = 64;
// Smaller tiles stop borrowing samples from adjacent high-contrast edges.
// Tighten the tolerance to keep fine ridges resolved (renderer-study.md).
const CLEAN_DENOISED: f32 = 0.062;
/// What that limit is multiplied by for the built-in denoiser when light
/// goes under the surface (Translucency): that light's grain is of a kind it
/// takes less of than Intel's does, so the picture is cleaner before it.
const CLEAN_UNDER: f32 = 0.5;
const CLEAN_RAW: f32 = 0.017;
// Require every pixel to pass, so even one unresolved highlight
// keeps its workgroup active. Plain surfaces can still pass by stability.
const CLEAN_SHARE: f32 = 0.0;
/// A plain area (one flat face of one colour, or none: open fog, a bare
/// floor) of a picture bound for Intel's denoiser is also clean once the
/// denoised picture has settled there (render/path/settle.rs): no further
/// than `CLEAN_CALM` from where it is going, measured as the grain is, with
/// all but that share of its pixels less unsure than `CLEAN_CEILING` (twice
/// the allowance: a quarter of the samples at the least), past which a
/// denoiser has too little to go on. The denoised picture is looked at in
/// parts of an area `CLEAN_PART` pixels a side, the worst standing for the
/// area, and compared `CLEAN_LOOKS` times before it is trusted.
/// `CLEAN_TURN` and `CLEAN_TINT` are how far the normal's parts and the
/// colour's may range over an area that counts as plain. Originally tuned on oni
/// against 16,384-sample renders (docs/renderer-plan.md, Phase 5 stage 2q).
const CLEAN_CALM: f32 = 0.03;
const CLEAN_CEILING: f32 = 2.0 * CLEAN_DENOISED;
const CLEAN_PART: u32 = 4;
const CLEAN_LOOKS: u32 = 3;
const CLEAN_TURN: f32 = 0.12;
const CLEAN_TINT: f32 = 0.06;

/// How unsure a pixel may still be for its area to be found clean: with a
/// denoiser to come (Intel's or the built-in one) or none, and with light
/// under the surface or not.
fn clean_limit(denoise: bool, intel: bool, under: bool) -> f32 {
    match (denoise, intel, under) {
        (false, ..) => CLEAN_RAW,
        (true, false, true) => CLEAN_DENOISED * CLEAN_UNDER,
        (true, ..) => CLEAN_DENOISED,
    }
}

/// Brushed highlights stretch along the grooves. With the panel sampler
/// their brightness can settle before the thin edges are resolved. Give
/// them up to 10% less noise allowance when denoising a softbox render.
fn picture_limit(denoise: bool, intel: bool, look: &crate::look::Look) -> f32 {
    let limit = clean_limit(denoise, intel, look.translucent());
    if denoise && look.softboxes && look.finish != crate::look::Finish::Resin {
        limit * (1.0 - 0.1 * (2.0 * look.brushed).clamp(0.0, 1.0))
    } else {
        limit
    }
}

/// A path-traced render's passes take several samples each (a burst,
/// path.wgsl) when one sample is quick: setting a pass going costs the
/// same whatever it holds, which is most of a quick pass's time (a small
/// picture, or most areas already clean). As many as make a pass last about
/// `PASS_AIM`, `MOST_BURST` at most, and no more than four times as many as
/// in the stretch before, whose time is what it is judged from (`Pace`).
/// Fewer than `LEAST_BURST` are not worth it: a pass built for bursts
/// traces each sample a good fifth slower (render/path.rs's `Variant`),
/// which only the many make up for. A stretch the graphics card was not
/// waited for at the end of counts only if it held `STEADY_PASSES` passes:
/// the last of them is still with the card, and its time is missing.
const PASS_AIM: Duration = Duration::from_millis(8);
const LEAST_BURST: u32 = 6;
const MOST_BURST: u32 = 128;
const STEADY_PASSES: u32 = 4;

pub(super) struct StillRun {
    target: Target,
    /// Where the camera was when Render was pressed, and its lens.
    shot: Shot,
    fov_y: f32,
    samples: u32,
    transparent: bool,
    /// Ray traced (render/ray.rs), and with it path traced (render/path.rs).
    traced: bool,
    path_traced: bool,
    denoise: bool,
    /// With `denoise`: Intel's denoiser (render/oidn.rs), if its files are there.
    intel: bool,
    /// Stop When Clean, how many samples were asked for, and when the noise
    /// is next measured (`CLEAN_FIRST`); `samples` drops to where it stops.
    /// It works area by area (path.rs's `AREA`): each look has the areas
    /// that are clean take no more, and the picture is done when none is
    /// left open. `clean` is the share found clean at the last look, `taken`
    /// how many samples the areas took, once it is finished.
    stop_clean: bool,
    asked: u32,
    next_check: u32,
    /// How many samples each pass takes now (`PASS_AIM`).
    pace: Pace,
    clean: Option<f32>,
    taken: Option<crate::render::SamplesTaken>,
    /// How many looks Stop When Clean took at the picture, and how long they
    /// took in all (each waits for the graphics card).
    looks: (u32, Duration),
    /// Where a picture of how many samples each area took goes
    /// (`sample_map`), if one was asked for, and the areas' counts for it.
    map: Option<PathBuf>,
    areas: Option<Vec<u32>>,
    /// While Intel's denoiser works on a worker thread: its result goes here.
    denoising: Option<Arc<Mutex<Option<Denoised>>>>,
    /// What Intel's denoiser ran on, once it has; or why it could not.
    intel_ran: Option<Result<&'static str, String>>,
    path: PathBuf,
    /// When Render was pressed, and the app's clock then (`Running::time`):
    /// a moving glow is drawn as it was at that moment.
    started: Instant,
    clock: f64,
    /// Samples drawn so far, counting any drawn again after a change.
    drawn: u32,
    /// Samples the picture holds.
    shown: u32,
    /// Once every sample is in: the worker writing the PNG puts its result here.
    saved: Option<Arc<Mutex<Option<Result<(), String>>>>>,
    cancelled: bool,
    /// A render Claude asked for: answered when the picture is written, or it fails or is cancelled.
    reply: Option<Sender<Reply>>,
}

/// Intel's denoiser's result: the picture's light, denoised, and what it ran on.
pub(super) type Denoised = Result<(Vec<f32>, &'static str), String>;

impl StillRun {
    /// Whether the picture, now it has all its samples, goes to Intel's denoiser.
    fn for_intel(&self) -> bool {
        self.path_traced
            && self.denoise
            && self.intel
            && self.shown >= crate::render::DENOISE_LEAST_SAMPLES
            && crate::render::oidn::present()
    }
}

/// How many samples a finished picture took, in words: `shown` of the
/// `asked`, or with Stop When Clean what its areas took (`taken`).
fn samples_said(taken: Option<crate::render::SamplesTaken>, shown: u32, asked: u32) -> String {
    let before = if shown < asked { format!(", clean before {asked}") } else { String::new() };
    match taken {
        Some(t) if t.least < t.most => {
            format!("{:.0} samples on average, {} to {} by area{before}", t.average, t.least, t.most)
        }
        _ => format!("{shown} samples{before}"),
    }
}

/// A picture of how many samples each area of a finished picture of `size`
/// took (`areas`: path.rs's counts, 0 for one that took all `shown`): black
/// for none through white for all `asked`, by the square root, so the low
/// counts tell apart.
fn sample_map(areas: &[u32], size: (u32, u32), shown: u32, asked: u32) -> image::GrayImage {
    let (across, _) = crate::render::areas_in(size);
    let side = crate::render::AREA;
    image::GrayImage::from_fn(size.0, size.1, |x, y| {
        let had = areas.get(((y / side) * across + x / side) as usize).copied().unwrap_or(0);
        let n = if had == 0 { shown } else { had.min(shown) };
        image::Luma([((n as f32 / asked.max(1) as f32).sqrt().min(1.0) * 255.0).round() as u8])
    })
}

/// Where rendered pictures go: the Sculpt folder in the user's Pictures.
pub fn pictures_folder() -> PathBuf {
    match std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        Some(home) => PathBuf::from(home).join("Pictures").join("Sculpt"),
        None => PathBuf::from("Renders"),
    }
}

impl Running {
    /// What the card's buttons asked for during the last interface pass.
    pub(super) fn still_requests(&mut self) {
        let size = self.window.inner_size();
        let still = &mut self.doc.still;
        (still.window, still.limit) = ((size.width, size.height), self.gpu.max_texture_side() as u32);
        still.rays = self.gpu.rays;
        match still.request.take() {
            Some(Request::Render) => self.start_still(None),
            Some(Request::Cancel) => {
                if let Some(run) = &mut self.still {
                    run.cancelled = true;
                }
            }
            Some(Request::OpenFolder) => {
                if let Err(e) = capture::open_folder(&pictures_folder()) {
                    self.status(e, false);
                }
            }
            None => {}
        }
        // A scripted run (--render-picture): the settings it was given, and
        // Render once the view has settled.
        if let Some(path) = self.args.render_picture.clone() {
            if self.frames == SCRIPT_LEAD_IN && self.still.is_none() {
                let s = &mut self.doc.still.settings;
                s.scale = self.args.render_scale.unwrap_or(1).clamp(1, 4);
                s.samples = self.args.render_samples.unwrap_or(64).max(1);
                s.transparent = self.args.render_transparent;
                s.ray_traced = !self.args.render_no_rays;
                s.path_traced = self.args.render_path && s.ray_traced;
                s.denoise = !self.args.render_no_denoise;
                s.intel = !self.args.render_quick_denoise;
                s.stop_clean = self.args.render_stop_clean;
                self.start_still(Some(path));
                if let Some(map) = self.args.render_sample_map.clone() {
                    let _ = self.still_sample_map(Some(map));
                }
            }
        }
    }

    /// Starts rendering the view as it is, to `path` if given (a scripted
    /// run's) or to a new name in the Pictures folder.
    pub(super) fn start_still(&mut self, path: Option<PathBuf>) {
        if self.still.is_some() {
            return;
        }
        let still = &mut self.doc.still;
        let size = still.size();
        let window = still.window;
        let settings = still.settings;
        let path = path.unwrap_or_else(|| {
            capture::unused(pictures_folder().join(crate::io::export_file_name("Render", "png")))
        });
        if let Some(folder) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(folder) {
                still.status = format!("Could not make {}: {e}", folder.display());
                still.status_ok = false;
                return;
            }
        }
        // The window's camera where it stands. A picture of the window's
        // shape is framed by the same lens; one of another shape shows the
        // middle of the view (the card's frame on the viewport).
        let (shot, fov_y) = (self.artist_shot(), crate::still::framed_fov(self.doc.camera.fov_y, window, size));
        let still = &mut self.doc.still;
        still.progress = Some(Progress { samples: 0, total: settings.samples, saving: false, denoising: false, clean: None });
        still.status.clear();
        self.still = Some(StillRun {
            target: Target::new(&self.gpu, size),
            shot,
            fov_y,
            samples: settings.samples.max(1),
            transparent: settings.transparent,
            // A matcap is drawn as it shows, never traced (render/mod.rs).
            traced: settings.ray_traced && self.gpu.rays && !self.doc.opts.matcap_on,
            path_traced: settings.ray_traced && settings.path_traced && self.gpu.rays && !self.doc.opts.matcap_on,
            denoise: settings.denoise,
            intel: settings.intel,
            stop_clean: settings.stop_clean,
            asked: settings.samples.max(1),
            next_check: CLEAN_FIRST,
            pace: Pace::new(),
            clean: None,
            taken: None,
            looks: (0, Duration::ZERO),
            map: None,
            areas: None,
            denoising: None,
            intel_ran: None,
            path,
            started: Instant::now(),
            clock: self.time(),
            drawn: 0,
            shown: 0,
            saved: None,
            cancelled: false,
            reply: None,
        });
        self.redraw = true;
    }

    /// Has the render under way also write its sample map (`sample_map`):
    /// at `at`, or beside the picture under its name with " samples" after
    /// it. Only a Path Traced render with Stop When Clean has one.
    pub(super) fn still_sample_map(&mut self, at: Option<PathBuf>) -> Result<(), String> {
        let Some(run) = &mut self.still else { return Err("No render is under way.".into()) };
        if !(run.path_traced && run.stop_clean) {
            return Err("Only a Path Traced render with Stop When Clean has a sample map.".into());
        }
        run.map = Some(at.unwrap_or_else(|| {
            let name = run.path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            run.path.with_file_name(format!("{name} samples.png"))
        }));
        Ok(())
    }

    /// Has the render under way answer `reply` when it is finished.
    pub(super) fn answer_render_with(&mut self, reply: Sender<Reply>) {
        if let Some(run) = &mut self.still {
            run.reply = Some(reply);
        }
    }

    /// End of a frame, once the window's picture has gone out: draws the
    /// next few samples, or writes the picture once they are all in.
    pub(super) fn still_capture(&mut self, event_loop: &ActiveEventLoop) {
        let Some(mut run) = self.still.take() else {
            // A scripted render that could not start (its folder could not
            // be made) ends the run, saying why.
            let still = &self.doc.still;
            if self.args.render_picture.is_some() && self.frames > SCRIPT_LEAD_IN && !still.status_ok {
                eprintln!("render failed: {}", still.status);
                event_loop.exit();
            }
            return;
        };
        self.redraw = true;
        if run.cancelled && run.saved.is_none() {
            self.renderer.release_rays();
            let still = &mut self.doc.still;
            (still.progress, still.status, still.status_ok) = (None, "Render cancelled.".into(), false);
            if let Some(reply) = &run.reply {
                Reply::answer(reply, Err("The render was cancelled.".into()));
            }
            return;
        }
        // Intel's denoiser at work: once it is done, its picture in place of
        // the built-in denoiser's (kept, should it fail), then saved.
        if let Some(slot) = run.denoising.clone() {
            let outcome = slot.lock().ok().and_then(|mut s| s.take());
            let Some(outcome) = outcome else {
                self.still = Some(run);
                return;
            };
            run.denoising = None;
            self.doc.still.progress =
                Some(Progress { samples: run.shown, total: run.samples, saving: true, denoising: false, clean: run.clean });
            run.intel_ran = Some(match outcome {
                Ok((light, on)) => {
                    let look = &self.doc.opts.look;
                    self.renderer.show_denoised(&self.gpu, &mut run.target.side, &run.target.view, &light, run.target.size, look);
                    Ok(on)
                }
                Err(e) => {
                    log::warn!("Intel's denoiser: {e}");
                    Err(e)
                }
            });
            self.save_still(&mut run);
            self.still = Some(run);
            return;
        }
        if let Some(saved) = &run.saved {
            let outcome = saved.lock().ok().and_then(|mut s| s.take());
            let Some(outcome) = outcome else {
                self.still = Some(run);
                return;
            };
            let still = &mut self.doc.still;
            still.progress = None;
            match outcome {
                Ok(()) => {
                    let name = run.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let place = run.path.parent().map(|p| capture::tail(p, 2)).unwrap_or_default();
                    let (w, h) = run.target.size;
                    let denoised = run.denoise && run.shown >= crate::render::DENOISE_LEAST_SAMPLES;
                    let traced = match (run.traced, run.path_traced, &run.intel_ran) {
                        (true, true, Some(Ok(on))) => format!(", path traced, denoised by Intel's denoiser on {on}"),
                        (true, true, Some(Err(e))) => {
                            format!(", path traced, denoised by the built-in denoiser as Intel's failed: {e}")
                        }
                        (true, true, None) if denoised => ", path traced, denoised".into(),
                        (true, true, _) => ", path traced".into(),
                        (true, false, _) => ", ray traced".into(),
                        _ => String::new(),
                    };
                    let samples = samples_said(run.taken, run.shown, run.asked);
                    still.status = format!("Saved {name} ({w} x {h}, {samples}{traced}) in {place}");
                    still.status_ok = true;
                    let map = match (&run.map, run.taken) {
                        (Some(at), Some(_)) => format!(" Its sample map is {}.", at.display()),
                        _ => String::new(),
                    };
                    let looks = match run.looks {
                        (0, _) => String::new(),
                        (n, took) => format!(" Stop When Clean looked at the picture {n} times, {:.0} ms in all.", took.as_secs_f64() * 1e3),
                    };
                    if let Some(reply) = &run.reply {
                        Reply::answer(reply, Ok(format!("{} The file is {}.{map}{looks}", still.status, run.path.display())));
                    }
                    if self.args.render_picture.is_some() {
                        let seconds = run.started.elapsed().as_secs_f32();
                        println!("render: {w}x{h}, {samples}{traced}, {seconds:.2} s, in {}", run.path.display());
                        event_loop.exit();
                    }
                }
                Err(e) => {
                    still.status = e;
                    still.status_ok = false;
                    if let Some(reply) = &run.reply {
                        Reply::answer(reply, Err(still.status.clone()));
                    }
                    if self.args.render_picture.is_some() {
                        eprintln!("render failed: {}", still.status);
                        event_loop.exit();
                    }
                }
            }
            return;
        }

        // A few more samples, as many as fit in this frame's budget. What
        // the picture shows changing meanwhile (a stroke) starts its samples
        // again: it is done when it holds them all, or, should they keep
        // starting again, after four times as many draws.
        let measured = run.path_traced && run.stop_clean;
        if measured {
            // Stop When Clean times its samples from one look at the noise
            // to the next, each of which waits for the graphics card; so
            // does this, so the frame's first stretch is timed from a card
            // with nothing of the window's own frame left to do.
            let _ = self.gpu.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None });
        }
        let frame = Instant::now();
        if run.path_traced {
            run.pace.begin(frame, run.shown, measured);
        }
        let finished = loop {
            let camera = self.camera_at(run.shot, run.fov_y);
            self.renderer.ray_traced = run.traced;
            self.renderer.path_traced = run.path_traced;
            self.renderer.denoise = run.denoise;
            self.renderer.measure_noise = measured;
            // Up to where Stop When Clean next looks at the noise, and no
            // burst past it; otherwise to the last sample.
            let to = if measured { run.next_check.min(run.samples) } else { run.samples }.max(run.shown + 1);
            self.renderer.burst = run.pace.burst;
            self.renderer.burst_to = if measured { to } else { 0 };
            // A requested burst can be a single sample while the shader
            // builds. Give capture enough draws even then. It stops at
            // burst_to using the number actually traced, or at the budget.
            let draws = if measured {
                to - run.shown
            } else {
                (to - run.shown).div_ceil(run.pace.burst.clamp(1, MOST_BURST))
            };
            let budget = FRAME_BUDGET.saturating_sub(frame.elapsed());
            let before = run.shown;
            self.held_time = Some(run.clock);
            let (done, drawn, shown) =
                self.draw_capture(&mut run.target, camera, run.samples, run.transparent, draws, budget);
            self.held_time = None;
            self.renderer.ray_traced = false;
            self.renderer.path_traced = false;
            self.renderer.denoise = false;
            self.renderer.measure_noise = false;
            (self.renderer.burst, self.renderer.burst_to) = (1, 0);
            run.drawn += drawn;
            run.shown = shown.min(run.samples);
            if run.shown < before {
                // What the picture shows changed, and it started again:
                // every area is open once more (render/path.rs), so the
                // looks at the noise start over too.
                run.pace = Pace::new();
                if measured {
                    (run.samples, run.next_check, run.clean) = (run.asked, CLEAN_FIRST, None);
                }
            }
            run.pace.drew(drawn);
            // Stop When Clean: the noise looked at now and then, area by
            // area. The areas found clean take no more samples, so each
            // further one costs only what the open areas cost; once none is
            // open, one sample more is the last (the built-in denoiser runs
            // as the last goes in).
            if measured && !done && run.shown >= run.next_check {
                let limit = picture_limit(run.denoise, run.for_intel(), &self.doc.opts.look);
                let mut interval = (run.shown / 4).max(16);
                if let Some(left) = self.clean_look(&mut run, limit) {
                    run.clean = Some(1.0 - left.open as f32 / left.areas.max(1) as f32);
                    if left.open == 0 {
                        run.samples = run.samples.min(run.shown + 1);
                    } else if left.open <= left.areas / 10 {
                        // A check waits for the GPU. When only a few groups
                        // remain, let them trace a longer burst between checks.
                        interval = (run.shown / 2).clamp(64, 256).max(interval);
                    }
                }
                run.next_check = run.shown.saturating_add(interval);
                // The look waited for the graphics card, so the time since
                // the stretch began is all its samples' own: how many go in
                // a pass is judged again here, where areas have just stopped.
                run.pace.looked(Instant::now(), run.shown);
            }
            let finished = done || run.drawn >= run.samples.saturating_mul(4);
            if finished || drawn == 0 || frame.elapsed() >= FRAME_BUDGET {
                break finished;
            }
        };
        if measured {
            run.pace.end(Instant::now(), run.shown);
        }
        if finished && run.path_traced && run.stop_clean {
            if let Some(areas) = self.renderer.path_areas(&self.gpu, run.target.size) {
                run.taken = Some(crate::render::samples_taken(&areas, run.shown));
                run.areas = Some(areas);
            }
        }
        let intel = finished && run.for_intel();
        self.doc.still.progress =
            Some(Progress { samples: run.shown, total: run.asked, saving: finished, denoising: intel, clean: run.clean });
        if intel {
            // The samples' sums read back, and Intel's denoiser run on them
            // on a worker thread; the picture is saved once it is done.
            if let Some((sums, areas)) = self.renderer.read_path_sums(&self.gpu, run.target.size, run.shown) {
                self.renderer.release_rays();
                let (size, samples) = (run.target.size, run.shown.max(1) as f32);
                let slot = Arc::new(Mutex::new(None));
                let into = slot.clone();
                rayon::spawn(move || {
                    let outcome = intel_denoise(&sums, &areas, size, samples);
                    if let Ok(mut slot) = into.lock() {
                        *slot = Some(outcome);
                    }
                });
                run.denoising = Some(slot);
                self.still = Some(run);
                return;
            }
        }
        if finished {
            self.renderer.release_rays();
            self.save_still(&mut run);
        }
        self.still = Some(run);
    }

    /// One look of Stop When Clean at `run`'s picture as it stands: the
    /// areas that are clean take no more samples. A picture is judged by its
    /// grain against `limit`; one bound for Intel's denoiser also, where it
    /// is plain, by whether the denoised picture has settled
    /// (render/path/settle.rs).
    fn clean_look(&mut self, run: &mut StillRun, limit: f32) -> Option<crate::render::NoiseLeft> {
        let started = Instant::now();
        let (size, shown) = (run.target.size, run.shown);
        // Start with a cheap grain check. A sparse tail cannot justify
        // filtering a whole image repeatedly. Once sparse, it stays sparse.
        let sparse = run.clean.is_some_and(|clean| clean >= 0.9);
        let by_picture = if run.denoise && run.for_intel() && run.clean.is_some() && !sparse {
            let judge = crate::render::Judge {
                limit,
                share: CLEAN_SHARE,
                ceiling: CLEAN_CEILING,
                calm: CLEAN_CALM,
                part: CLEAN_PART,
                looks: CLEAN_LOOKS,
                turn: CLEAN_TURN,
                tint: CLEAN_TINT,
            };
            self.renderer.path_settled(&self.gpu, size, shown, judge).map(|(left, _)| left)
        } else {
            None
        };
        // By the grain alone where the denoised picture is not looked at,
        // or the card refused that look.
        let left = by_picture.or_else(|| self.renderer.path_noise(&self.gpu, size, shown, limit, CLEAN_SHARE));
        run.looks = (run.looks.0 + 1, run.looks.1 + started.elapsed());
        left
    }

    /// Reads the finished picture back and writes its PNG on a worker thread.
    fn save_still(&mut self, run: &mut StillRun) {
        let picture = crate::render::read_texture_as(&self.gpu, &run.target.texture, run.transparent);
        let slot = Arc::new(Mutex::new(None));
        let (into, path, transparent) = (slot.clone(), run.path.clone(), run.transparent);
        let map = match (run.map.clone(), run.areas.take()) {
            (Some(at), Some(areas)) => Some((at, areas, run.target.size, run.shown, run.asked)),
            _ => None,
        };
        rayon::spawn(move || {
            // Opaque pictures without the unused channel: a quarter less to write.
            let written = if transparent {
                picture.save(&path)
            } else {
                image::DynamicImage::ImageRgba8(picture).into_rgb8().save(&path)
            };
            let mut outcome = written.map_err(|e| format!("Could not write {}: {e}", path.display()));
            if let (Ok(()), Some((at, areas, size, shown, asked))) = (&outcome, map) {
                outcome = sample_map(&areas, size, shown, asked)
                    .save(&at)
                    .map_err(|e| format!("Could not write {}: {e}", at.display()));
            }
            if let Ok(mut slot) = into.lock() {
                *slot = Some(outcome);
            }
        });
        run.saved = Some(slot);
    }
}

/// How a path-traced render settles how many samples its passes take
/// (`PASS_AIM`): it times stretches of samples and judges from each how
/// many the next passes hold.
///
/// With Stop When Clean a stretch runs from one look at the noise to the
/// next: a look waits for the graphics card, so the time between two is the
/// samples' own, and a look is where areas stop and a pass gets cheaper. A
/// frame's first stretch begins once the card has been waited for; its last
/// is cut off unwaited when the frame's time is up, and what it timed goes
/// with the next frame's first (`STEADY_PASSES`).
///
/// Without looks a stretch is a whole frame, the window's own drawing
/// included: that counts a sample as slower than it is, which only keeps
/// the bursts a little smaller than they could be.
struct Pace {
    /// Samples each pass takes now.
    burst: u32,
    /// When the stretch being timed began, and the samples the picture held.
    from: Option<(Instant, u32)>,
    /// Passes drawn in it so far.
    passes: u32,
    /// Time and samples kept from the frame before's last stretch.
    kept: (Duration, u32),
}

impl Pace {
    fn new() -> Pace {
        Pace { burst: 1, from: None, passes: 0, kept: (Duration::ZERO, 0) }
    }

    /// A frame's samples begin, the picture holding `shown`; `looks`: with
    /// looks at the noise to time from (and the card just waited for).
    fn begin(&mut self, now: Instant, shown: u32, looks: bool) {
        match self.from {
            Some((_, held)) if shown < held => *self = Pace::new(),
            Some((then, held)) if !looks => self.burst = burst_after(self.burst, now - then, shown - held),
            _ => {}
        }
        (self.from, self.passes) = (Some((now, shown)), 0);
    }

    /// So many passes more were drawn.
    fn drew(&mut self, passes: u32) {
        self.passes += passes;
    }

    /// A look at the noise was just taken, the picture holding `shown`.
    fn looked(&mut self, now: Instant, shown: u32) {
        if let Some((then, held)) = self.from {
            self.burst = match shown.checked_sub(held) {
                Some(added) => burst_after(self.burst, self.kept.0 + (now - then), self.kept.1 + added),
                None => 1,
            };
        }
        self.kept = (Duration::ZERO, 0);
        (self.from, self.passes) = (Some((now, shown)), 0);
    }

    /// The frame's samples are over, the last of them still with the card.
    fn end(&mut self, now: Instant, shown: u32) {
        if let Some((then, held)) = self.from
            && self.passes >= STEADY_PASSES
            && shown >= held
        {
            self.kept.0 += now - then;
            self.kept.1 += shown - held;
        }
        self.passes = 0;
    }
}

/// How many samples each of a render's next passes takes (`PASS_AIM`), from
/// the stretch before: `burst` samples were asked of each of its passes,
/// and in `took` it `added` so many to the picture (none: nothing to judge
/// from, so as many as before).
fn burst_after(burst: u32, took: Duration, added: u32) -> u32 {
    if added == 0 {
        return burst.clamp(1, MOST_BURST);
    }
    let a_sample = took.as_secs_f64() / added as f64;
    let fit = (PASS_AIM.as_secs_f64() / a_sample.max(1e-9)) as u32;
    // A match, not an if with a min on the other side: crates/README.md rule 9.
    match fit {
        0..LEAST_BURST => 1,
        _ => fit.clamp(LEAST_BURST, MOST_BURST).min(burst.clamp(2, MOST_BURST) * 4),
    }
}

/// Frames the meshes must have held still before Rendered View traces them:
/// what the rays meet is built again whenever a mesh changes, which a stroke
/// or a drag does every frame.
const LIVE_HELD: u32 = 2;
/// The most samples Rendered View refines to in one frame, and how long a
/// frame may spend on them: the view cleans up several times sooner than one
/// a frame would, and orbiting stays smooth.
const LIVE_SAMPLES_A_FRAME: u32 = 8;
const LIVE_BUDGET: Duration = Duration::from_millis(12);
/// How long an agent's wait for Rendered View to finish lasts, at most.
const LIVE_WAIT: Duration = Duration::from_secs(90);

impl Running {
    /// Rendered View (`crate::still::Live`), at the start of a frame: whether
    /// this frame's viewport is path traced. With the switch on the view is
    /// lit, never under the matcap, traced or not, so it does not change its
    /// whole look each time a stroke starts and ends.
    pub(super) fn live_frame(&mut self, globals: &mut crate::render::Globals) -> bool {
        let uploads = self.renderer.uploads();
        let busy = self.still.is_some() || self.recording_under_way() || self.doc.sculptor.is_active();
        let live = &mut self.doc.still.live;
        if uploads == live.uploads {
            live.held = live.held.saturating_add(1);
        } else {
            (live.uploads, live.held) = (uploads, 0);
        }
        if !(live.on && self.gpu.rays) {
            live.clock = None;
            return false;
        }
        globals.shading[0] = 0.0;
        if busy || live.held < LIVE_HELD {
            live.clock = None;
            return false;
        }
        // A moving glow stands still meanwhile, as in a render.
        let clock = *live.clock.get_or_insert(self.start.elapsed().as_secs_f64());
        self.held_time = Some(clock);
        true
    }

    /// Before the viewport is drawn: the renderer set to trace it, refined
    /// to the Render Picture card's samples.
    pub(super) fn live_before_draw(&mut self, live: bool) {
        if !live {
            return;
        }
        let settings = self.doc.still.settings;
        let r = &mut self.renderer;
        (r.ray_traced, r.path_traced, r.denoise, r.steady) = (true, true, settings.denoise, false);
        r.refine_to = settings.samples.max(1);
    }

    /// After it is drawn: the renderer as other pictures expect it, how far
    /// the view has got, and an agent waiting for it answered.
    pub(super) fn live_after_draw(&mut self, live: bool) {
        let total = self.doc.still.settings.samples.max(1);
        if live {
            let r = &mut self.renderer;
            (r.ray_traced, r.path_traced, r.denoise) = (false, false, false);
            self.held_time = None;
            // Really traced: a scene with nothing to trace is drawn the ordinary way.
            let traced = self.renderer.path_drew();
            self.doc.still.live.progress = traced.then(|| (self.renderer.samples_shown().min(total), total));
        } else {
            let was = self.doc.still.live.progress.take().is_some();
            // Switched off: what the rays met is let go.
            if was && !self.doc.still.live.on && self.still.is_none() {
                self.renderer.release_rays();
            }
        }
        let state = &mut self.doc.still.live;
        let finished = state.progress.is_some_and(|(shown, total)| shown >= total);
        let waited = state.asked.is_some_and(|since| since.elapsed() >= LIVE_WAIT);
        if state.answer.is_some() && (finished || waited || !state.on) {
            let said = state.said();
            (state.answer.take().unwrap())(Ok(said));
            state.asked = None;
        }
        if state.answer.is_some() {
            self.redraw = true;
        }
    }

    /// More samples of a Rendered View this frame, after the first: each its
    /// own batch of work, as a render's are (`draw_capture`), while the
    /// frame's time lasts.
    pub(super) fn live_more_samples(
        &mut self,
        live: bool,
        target: &wgpu::TextureView,
        size: (u32, u32),
        globals: &crate::render::Globals,
        look: &crate::look::LookUniform,
        items: &[crate::render::DrawItem],
    ) {
        if !live {
            return;
        }
        let started = Instant::now();
        let mut previous: Option<wgpu::SubmissionIndex> = None;
        self.renderer.accumulate_only = true;
        for _ in 1..LIVE_SAMPLES_A_FRAME {
            // Only a picture that is already refining: its first sample is
            // the frame's own, drawn last, which shows what changed at once.
            if !self.renderer.refining() || self.renderer.samples_shown() + 1 >= self.renderer.refine_to {
                break;
            }
            let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
            self.renderer.draw(&self.gpu, &mut encoder, target, size, globals, look, &self.doc.opts, items);
            let sent = self.gpu.queue.submit([encoder.finish()]);
            if let Some(before) = previous.replace(sent) {
                let _ = self.gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(before), timeout: None });
            }
            if started.elapsed() >= LIVE_BUDGET {
                break;
            }
        }
        self.renderer.accumulate_only = false;
    }
}

/// Intel's denoiser on a path-traced picture of `size`, from the sums of
/// its `samples` samples (path.wgsl's `pt_sums`, twelve floats a pixel):
/// its average light, guided by the average colour and normal of what the
/// camera's ray first met.
pub(super) fn intel_denoise(sums: &[f32], areas: &[u32], size: (u32, u32), samples: f32) -> Denoised {
    let pixels = sums.len() / 12;
    let (mut light, mut albedo, mut normal) =
        (Vec::with_capacity(pixels * 3), Vec::with_capacity(pixels * 3), Vec::with_capacity(pixels * 3));
    for p in sums.chunks_exact(12) {
        light.extend([p[0], p[1], p[2]].map(|v| (v / samples).max(0.0)));
        albedo.extend([p[4], p[5], p[6]].map(|v| (v / samples).clamp(0.0, 1.0)));
        normal.extend([p[8], p[9], p[10]].map(|v| (v / samples).clamp(-1.0, 1.0)));
    }
    let (mut clean, device) = crate::render::oidn::denoise(size, &light, &albedo, &normal)?;
    use crate::render::{AREA, areas_in};
    use rayon::prelude::*;
    let across = areas_in(size).0;
    clean.par_chunks_exact_mut(3).enumerate().for_each(|(i, rgb)| {
        let x = i as u32 % size.0;
        let y = i as u32 / size.0;
        let had = areas[((y / AREA) * across + x / AREA) as usize];
        let n = if had == 0 { samples } else { had as f32 };
        restore_detail(rgb, &light[i * 3..][..3], sums[i * 12 + 3] / samples, n);
    });
    Ok((clean, device))
}

// A ridge or a narrow shadow can disappear in a denoised image. Recover
// only changes larger than the uncertainty of the traced pixel. A rare
// bright path also raises the second moment, so it stays filtered.
fn restore_detail(clean: &mut [f32], raw: &[f32], second: f32, n: f32) {
    if n < 16.0 {
        return;
    }
    let luma = |c: &[f32]| 0.2126729 * c[0] + 0.7151522 * c[1] + 0.0721750 * c[2];
    let l = luma(raw);
    let variance = (second - l * l).max(0.0) / (n - 1.0);
    let error = (l - luma(clean)).powi(2);
    let threshold = 4.0 * variance + (0.003 * l + 0.0001).powi(2);
    if error > threshold {
        let keep = (1.0 - threshold / error) * (n / (n + 64.0));
        for (c, r) in clean.iter_mut().zip(raw) {
            *c += keep * (r - *c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_recovery_distinguishes_a_ridge_from_a_rare_bright_path() {
        let mut ridge = [0.25; 3];
        restore_detail(&mut ridge, &[0.5; 3], 0.25, 256.0);
        assert!(ridge[0] > 0.44 && ridge[0] <= 0.5);
        let mut speck = [0.25; 3];
        restore_detail(&mut speck, &[0.5; 3], 16.25, 256.0);
        assert_eq!(speck, [0.25; 3]);
    }

    #[test]
    fn detail_recovery_respects_the_actual_samples_in_an_adaptive_tile() {
        let mut early = [0.25; 3];
        let mut late = early;
        restore_detail(&mut early, &[0.125; 3], 0.20, 32.0);
        restore_detail(&mut late, &[0.125; 3], 0.20, 256.0);
        assert_eq!(early, [0.25; 3]);
        assert!(late[0] < 0.20 && late[0] >= 0.125);
    }

    /// A picture bound for a denoiser may stop noisier than one that is not,
    /// and with light under the surface the built-in denoiser asks for a
    /// cleaner one than Intel's does.
    #[test]
    fn a_picture_is_clean_at_the_limit_its_denoiser_can_take() {
        assert_eq!(clean_limit(false, false, false), CLEAN_RAW);
        assert_eq!(clean_limit(false, true, true), CLEAN_RAW);
        assert_eq!(clean_limit(true, true, false), CLEAN_DENOISED);
        assert_eq!(clean_limit(true, false, false), CLEAN_DENOISED);
        assert_eq!(clean_limit(true, true, true), CLEAN_DENOISED);
        let under = clean_limit(true, false, true);
        assert!(under < CLEAN_DENOISED && under > CLEAN_RAW);
    }

    #[test]
    fn brushed_panel_highlights_get_a_margin_before_denoising() {
        let mut look = crate::look::Look::default();
        look.finish = crate::look::Finish::Metal;
        look.softboxes = true;
        assert_eq!(picture_limit(true, true, &look), CLEAN_DENOISED);
        look.brushed = 1.0;
        assert_eq!(picture_limit(true, true, &look), 0.9 * CLEAN_DENOISED);
        assert_eq!(picture_limit(false, false, &look), CLEAN_RAW);
        look.softboxes = false;
        assert_eq!(picture_limit(true, true, &look), CLEAN_DENOISED);
        look.softboxes = true;
        look.finish = crate::look::Finish::Resin;
        assert_eq!(picture_limit(true, true, &look), CLEAN_DENOISED);
    }

    /// A plain area's denoised picture is trusted past the allowance for
    /// grain, or that rule would close nothing the grain does not; but no
    /// further than twice it (a quarter of the samples), and only after it
    /// has been compared more than once.
    #[test]
    fn the_denoised_picture_is_trusted_a_little_past_the_grain() {
        let (ceiling, allowance) = (CLEAN_CEILING, CLEAN_DENOISED);
        assert!(ceiling > allowance && ceiling <= 2.0 * allowance + 1e-6);
        let (looks, part) = (CLEAN_LOOKS, CLEAN_PART);
        assert!(looks >= 2 && (1..=crate::render::AREA).contains(&part));
    }
    use crate::render::SamplesTaken;

    #[test]
    fn a_finished_picture_says_what_its_areas_took() {
        // Without Stop When Clean, or with every area alike: the plain count.
        assert_eq!(samples_said(None, 256, 256), "256 samples");
        assert_eq!(samples_said(None, 191, 1024), "191 samples, clean before 1024");
        let alike = SamplesTaken { least: 64, most: 64, average: 64.0 };
        assert_eq!(samples_said(Some(alike), 65, 1024), "65 samples, clean before 1024");
        // Areas that stopped at different counts: the average and the range.
        let mixed = SamplesTaken { least: 32, most: 412, average: 118.4 };
        assert_eq!(samples_said(Some(mixed), 413, 1024), "118 samples on average, 32 to 412 by area, clean before 1024");
        // Some areas never came clean: they took every sample asked for.
        let capped = SamplesTaken { least: 32, most: 1024, average: 301.6 };
        assert_eq!(samples_said(Some(capped), 1024, 1024), "302 samples on average, 32 to 1024 by area");
    }

    #[test]
    fn a_pass_takes_as_many_samples_as_fit_its_time() {
        let ms = |n: f64| Duration::from_secs_f64(n / 1000.0);
        // Slow samples (20 ms each), and ones of which fewer than six
        // fit a pass's time: one to a pass.
        assert_eq!(burst_after(1, ms(40.0), 2), 1);
        assert_eq!(burst_after(1, ms(30.0), 20), 1);
        assert_eq!(burst_after(1, ms(8.1), 1), 1);
        assert_eq!(burst_after(1, ms(1.4), 1), 1);
        assert_eq!(burst_after(1, ms(1.3), 1), 6);
        // Quick ones (half a millisecond): more, but no more than four
        // times as many as the stretch before had (from eight at first).
        assert_eq!(burst_after(1, ms(20.0), 40), 8);
        assert_eq!(burst_after(1, ms(36.0), 40), 8);
        assert_eq!(burst_after(8, ms(10.0), 80), 32);
        // A stretch of 20 ms that added 160: 8 ms holds 64.
        assert_eq!(burst_after(16, ms(20.0), 160), 64);
        assert_eq!(burst_after(16, ms(40.0), 160), 32);
        // Never more than the most, however quick.
        assert_eq!(burst_after(64, ms(0.04), 256), MOST_BURST);
        // A stretch that turns out slow brings it straight back down.
        assert_eq!(burst_after(64, ms(64.0), 64), 8);
        assert_eq!(burst_after(64, ms(128.0), 64), 1);
        // Nothing was added: as it was.
        assert_eq!(burst_after(64, ms(3.0), 0), 64);
        assert_eq!(burst_after(0, ms(3.0), 0), 1);
    }

    #[test]
    fn stop_when_clean_paces_its_passes_from_look_to_look() {
        let ms = |n: u64| Duration::from_millis(n);
        let start = Instant::now();
        let mut pace = Pace::new();
        // The first frame: 13 slow samples (3 ms each), no look yet.
        pace.begin(start, 0, true);
        pace.drew(13);
        pace.end(start + ms(39), 13);
        assert_eq!(pace.burst, 1);
        // The window's own frame takes 20 ms, which is not counted. The
        // next frame reaches the first look after 3 samples more: the two
        // stretches go together, 16 samples in 48 ms.
        pace.begin(start + ms(59), 13, true);
        pace.drew(3);
        pace.looked(start + ms(68), 16);
        assert_eq!(pace.burst, 1);
        assert_eq!(pace.kept, (Duration::ZERO, 0));
        // Most areas stopped there: 16 samples more take 8 ms, so sixteen
        // fit a pass, of which the first step up takes eight.
        pace.drew(16);
        pace.looked(start + ms(76), 32);
        assert_eq!(pace.burst, 8);
        // Two passes of eight in 2 ms: 32 fit (four times as many).
        pace.drew(2);
        pace.looked(start + ms(78), 48);
        assert_eq!(pace.burst, 32);
        // A frame cut off after two passes: too few to count, their last
        // still with the card.
        pace.drew(2);
        pace.end(start + ms(80), 112);
        assert_eq!(pace.kept, (Duration::ZERO, 0));
        // The look after it is judged from its own stretch alone.
        pace.begin(start + ms(100), 112, true);
        pace.drew(1);
        pace.looked(start + ms(104), 144);
        assert_eq!(pace.burst, 64);
        // The picture started again (something in it changed): one.
        pace.begin(start + ms(140), 5, true);
        assert_eq!((pace.burst, pace.kept), (1, (Duration::ZERO, 0)));
    }

    #[test]
    fn a_render_without_looks_is_paced_frame_by_frame() {
        let ms = |n: u64| Duration::from_millis(n);
        let start = Instant::now();
        let mut pace = Pace::new();
        // A small picture: 80 samples a frame of 50 ms, window and all.
        pace.begin(start, 0, false);
        pace.drew(80);
        pace.begin(start + ms(50), 80, false);
        assert_eq!(pace.burst, 8);
        pace.drew(40);
        pace.begin(start + ms(100), 400, false);
        assert_eq!(pace.burst, 32);
        // A big one: 10 samples a frame, one to a pass.
        let mut pace = Pace::new();
        pace.begin(start, 0, false);
        pace.begin(start + ms(50), 10, false);
        assert_eq!(pace.burst, 1);
    }

    #[test]
    fn the_sample_map_is_brighter_where_more_samples_went() {
        // 19 by 11 pixels: three areas across, two down.
        let size = (19, 11);
        assert_eq!(crate::render::areas_in(size), (3, 2));
        let map = sample_map(&[64, 0, 256, 0, 1024, 16], size, 1024, 1024);
        assert_eq!(map.dimensions(), (19, 11));
        let at = |x, y| map.get_pixel(x, y).0[0];
        assert_eq!(at(0, 0), 64, "a sixteenth of the samples: a quarter of the way to white");
        assert_eq!(at(7, 7), 64);
        assert_eq!(at(8, 0), 255, "an area still open took them all");
        assert_eq!(at(18, 0), 128);
        assert_eq!(at(0, 10), 255);
        assert_eq!(at(10, 8), 255);
        assert_eq!(at(18, 10), 32);
    }
}
