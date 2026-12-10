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
/// denoiser to come and without it, and the share of pixels that may be
/// unsurer than that.
const CLEAN_FIRST: u32 = 32;
const CLEAN_DENOISED: f32 = 0.1;
const CLEAN_RAW: f32 = 0.03;
const CLEAN_SHARE: f32 = 0.005;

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
    stop_clean: bool,
    asked: u32,
    next_check: u32,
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
        still.progress = Some(Progress { samples: 0, total: settings.samples, saving: false, denoising: false });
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
                Some(Progress { samples: run.shown, total: run.samples, saving: true, denoising: false });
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
                    let samples = if run.shown < run.asked {
                        format!("{} samples, clean before {}", run.shown, run.asked)
                    } else {
                        format!("{} samples", run.shown)
                    };
                    still.status = format!("Saved {name} ({w} x {h}, {samples}{traced}) in {place}");
                    still.status_ok = true;
                    if let Some(reply) = &run.reply {
                        Reply::answer(reply, Ok(format!("{} The file is {}.", still.status, run.path.display())));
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
        let camera = self.camera_at(run.shot, run.fov_y);
        self.renderer.ray_traced = run.traced;
        self.renderer.path_traced = run.path_traced;
        self.renderer.denoise = run.denoise;
        self.renderer.measure_noise = run.path_traced && run.stop_clean;
        self.held_time = Some(run.clock);
        let (done, drawn, shown) =
            self.draw_capture(&mut run.target, camera, run.samples, run.transparent, run.samples, FRAME_BUDGET);
        self.held_time = None;
        self.renderer.ray_traced = false;
        self.renderer.path_traced = false;
        self.renderer.denoise = false;
        self.renderer.measure_noise = false;
        run.drawn += drawn;
        run.shown = shown.min(run.samples);
        // Stop When Clean: the noise measured now and then, and once little
        // is left, one sample more is the last (the built-in denoiser runs
        // as the last sample goes in).
        if run.path_traced && run.stop_clean && !done && run.shown >= run.next_check {
            let limit = if run.denoise { CLEAN_DENOISED } else { CLEAN_RAW };
            if let Some(noisy) = self.renderer.path_noise(&self.gpu, run.target.size, run.shown, limit) {
                if noisy <= CLEAN_SHARE {
                    run.samples = run.samples.min(run.shown + 1);
                }
            }
            run.next_check = (run.shown + 16).max(run.shown * 5 / 4);
        }
        let finished = done || run.drawn >= run.samples.saturating_mul(4);
        let intel = finished && run.for_intel();
        self.doc.still.progress =
            Some(Progress { samples: run.shown, total: run.samples, saving: finished, denoising: intel });
        if intel {
            // The samples' sums read back, and Intel's denoiser run on them
            // on a worker thread; the picture is saved once it is done.
            if let Some(sums) = self.renderer.read_path_sums(&self.gpu, run.target.size) {
                self.renderer.release_rays();
                let (size, samples) = (run.target.size, run.shown.max(1) as f32);
                let slot = Arc::new(Mutex::new(None));
                let into = slot.clone();
                rayon::spawn(move || {
                    let outcome = intel_denoise(&sums, size, samples);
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

    /// Reads the finished picture back and writes its PNG on a worker thread.
    fn save_still(&mut self, run: &mut StillRun) {
        let picture = crate::render::read_texture_as(&self.gpu, &run.target.texture, run.transparent);
        let slot = Arc::new(Mutex::new(None));
        let (into, path, transparent) = (slot.clone(), run.path.clone(), run.transparent);
        rayon::spawn(move || {
            // Opaque pictures without the unused channel: a quarter less to write.
            let written = if transparent {
                picture.save(&path)
            } else {
                image::DynamicImage::ImageRgba8(picture).into_rgb8().save(&path)
            };
            let outcome = written.map_err(|e| format!("Could not write {}: {e}", path.display()));
            if let Ok(mut slot) = into.lock() {
                *slot = Some(outcome);
            }
        });
        run.saved = Some(slot);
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
pub(super) fn intel_denoise(sums: &[f32], size: (u32, u32), samples: f32) -> Denoised {
    let pixels = sums.len() / 12;
    let (mut light, mut albedo, mut normal) =
        (Vec::with_capacity(pixels * 3), Vec::with_capacity(pixels * 3), Vec::with_capacity(pixels * 3));
    for p in sums.chunks_exact(12) {
        light.extend([p[0], p[1], p[2]].map(|v| (v / samples).max(0.0)));
        albedo.extend([p[4], p[5], p[6]].map(|v| (v / samples).clamp(0.0, 1.0)));
        normal.extend([p[8], p[9], p[10]].map(|v| (v / samples).clamp(-1.0, 1.0)));
    }
    crate::render::oidn::denoise(size, &light, &albedo, &normal)
}
