//! The app's side of the turntable, the 360 loop and the timelapse: stepping
//! the spin, keeping the clean view clean, and drawing the viewport a second
//! time, at the recording's own size, for the pictures that are saved.
//!
//! The rules are in `crate::turntable`, `crate::capture` and
//! `crate::timelapse`; this file is where they meet the window, the camera
//! and the renderer.
//!
//! A recorded picture is never a grab of the window. It is drawn again into
//! a target of its own (`capture::Target`), from this frame's list of
//! objects, after the window's frame has gone out: so its size and shape are
//! the file's and not the window's, and the panels, the brush ring and the
//! guides cannot be in it.
//!
//! A 360 loop is drawn one picture per app frame and goes to a video or to
//! numbered pictures (`capture::LoopSink`). Neither may lose a picture, so
//! when the writer is behind the next picture simply waits its turn, with
//! the camera held where the last one left it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use winit::event::MouseButton;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::KeyCode;

use super::{Drag, Running};
use crate::camera::{Camera, SavedView, View};
use crate::capture::{self, LoopFormat, LoopSink, Target};
use crate::doc::Action;
use crate::render::DrawItem;
use crate::render::spheres::SkinLook;
use crate::sculpt::{Brush, PointerSample};
use crate::shots::{Route, Timing};
use crate::ssphere::view::Armature;
use crate::timelapse::recorder::{Outcome, Recorder};
use crate::timelapse::rig::{Rig, Shot, Subject};
use crate::timelapse::{self, Phase, Schedule, activity, tool_use};
use crate::turntable::{self, POINTER_REST_SECONDS, Progress};

/// How long a loop that was cancelled waits for its writers before the app
/// closes regardless.
const CLOSE_WAIT: Duration = Duration::from_secs(3);
/// How long an agent that asked for a loop is kept waiting for it before it
/// is told how far the recording has got instead (the bridge gives up on an
/// answer after two minutes).
const AGENT_WAIT: Duration = Duration::from_secs(100);

#[derive(Default)]
pub(super) struct State {
    looping: Option<LoopRun>,
    timelapse: Option<TimelapseRun>,
    /// What the window drew this frame; a recorded picture draws the same.
    pub(super) items: Vec<DrawItem>,
    /// This frame's length, for the timelapse's clock.
    dt: f32,
    /// Clean view: where the pointer was last frame and when it last moved.
    pointer: Vec2,
    pointer_moved: Option<Instant>,
    /// A recording run from the command line, which closes the app after.
    script: Option<Script>,
    /// The script wants the app closed now, whatever is still recording.
    close: bool,
    /// Where this run's recordings go instead of the user's Videos folder
    /// (the self-check keeps its own in the folder it was given).
    folder: Option<PathBuf>,
    /// What the tools are showing, watched for the timelapse: a preview made,
    /// reshaped or moved is a tool being used (timelapse/tool_use.rs).
    tools: tool_use::Watch,
    /// The working camera as of the last frame, to tell a preview the camera
    /// moved from one the artist did.
    camera_was: Option<(f32, f32, f32, Vec3)>,
    /// The SSphere skin's number as of the last frame: it changes while the
    /// spheres are being moved.
    skin_was: Option<u64>,
}

/// A view to put the camera back to.
#[derive(Clone, Copy)]
struct Pose {
    yaw: f32,
    pitch: f32,
    distance: f32,
    pivot: Vec3,
}

struct LoopRun {
    writer: Option<LoopSink>,
    target: Target,
    /// The video's frame rate, which is the card's unless a script chose.
    fps: u32,
    /// Frame 0's view. Pitch, distance and pivot are put back every frame,
    /// so a stray drag cannot break the loop.
    start: Pose,
    direction: f32,
    spinning_before: bool,
    clean_before: bool,
    /// Samples each picture gets, and whether they are path traced
    /// (render/path.rs): then denoised or not, and by Intel's denoiser or
    /// the built-in one, as the Render Picture card is set.
    samples: u32,
    traced: bool,
    denoise: bool,
    intel: bool,
    history: Option<crate::render::Temporal>,
    /// A camera move through the scene's shots (shots.rs) rather than a turn.
    travel: Option<Travel>,
    /// When the first picture was taken, for the time left.
    began: Option<Instant>,
    /// The camera is placed for the next picture, to be taken once the
    /// window's frame is out.
    due: bool,
    /// The recording is over without a loop to show for it; this is why.
    /// Held until the writers have stopped, then what they wrote is removed.
    ending: Option<String>,
}

/// A camera move being recorded: its path, when the camera is where on it,
/// and the view to go back to afterwards (with whether an axis view had made
/// it orthographic, which a saved view does not keep).
struct Travel {
    route: Route,
    timing: Timing,
    home: SavedView,
    home_from_axis: bool,
}

impl Drop for LoopRun {
    /// Reached with a loop still being written only when the app closes
    /// mid-recording: part of a loop is not a loop, so it is removed.
    fn drop(&mut self) {
        let Some(writer) = self.writer.take() else { return };
        writer.cancel();
        let start = Instant::now();
        while !writer.settled() && start.elapsed() < CLOSE_WAIT {
            std::thread::sleep(Duration::from_millis(5));
        }
        writer.discard();
    }
}

struct TimelapseRun {
    recorder: Recorder,
    rig: Rig,
    schedule: Schedule,
    target: Target,
    /// Seconds already in the video this run carries on (0 for a new one).
    earlier: f32,
    /// The video's: the card's, or the one carried on's own.
    frame_rate: u32,
    /// Another scene was put in place while this ran: the video is the
    /// scene before's, and must not become the new scene's when it is done.
    detached: bool,
    /// The scene's video before a new one was started, to go back to if the
    /// new one comes to nothing.
    previous: Option<PathBuf>,
}

/// `--record-loop` and `--demo-timelapse`: recordings made without a person
/// at the tablet, to check the pictures and the video by.
enum Script {
    /// `path` is a folder for numbered pictures, or a file ending in `.mp4`
    /// for a video. `stop_after` cancels the loop (or, with
    /// `SCULPT_DEMO_CAMERA=close`, closes the app) once that many pictures
    /// are in, to see that nothing is left behind. `before` is what was at
    /// `path` when the recording started (see [`names_at`]): the folder or
    /// file named may be one the user already had, and that is not the
    /// recording's to remove.
    Loop {
        path: PathBuf,
        size: (u32, u32),
        frames: u32,
        fps: u32,
        stop_after: Option<u32>,
        started: bool,
        before: Option<Vec<String>>,
    },
    /// `frame` is the next step of the scripted session; `since` is when it
    /// began. The steps are paced by the clock (sixty a second), not by the
    /// app's frames, because the timelapse itself runs on real time.
    Timelapse { path: PathBuf, frame: u32, since: Option<Instant> },
    Check(Check),
}

/// `--record-loop <folder>` with `SCULPT_DEMO_CAMERA=check`: the app presses
/// its own keys and buttons and prints what happened, one line per thing
/// checked. It goes through the same handlers real input does, so it shows
/// that the turntable's hooks in the app are still connected.
struct Check {
    stage: u32,
    /// Frames drawn, and time passed, in this stage.
    frames: u32,
    since: Instant,
    /// The camera's yaw at a moment worth comparing with later.
    yaw: f32,
    /// Where the check last put the pointer.
    pointer: Vec2,
    failed: u32,
}

/// What a loop is to be recorded as: where, how, and how many.
pub(super) struct LoopStart {
    path: PathBuf,
    format: LoopFormat,
    size: (u32, u32),
    /// How many pictures; a camera move's own count where there is none.
    frames: Option<u32>,
    fps: u32,
}

/// The stage the self-check ends on.
const LAST_CHECK_STAGE: u32 = 13;

/// The `.mp4` files in `folder`, finished or not, with what each says of
/// itself (nothing, for one that cannot be read).
fn videos_in(folder: &Path) -> Vec<(String, Option<timelapse::mp4::Summary>)> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<_> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("mp4")))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), timelapse::mp4::summary(&e.path()).ok()))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// How many pictures each loop folder under `folder` holds.
fn loops_in(folder: &std::path::Path) -> Vec<usize> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut counts: Vec<usize> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("Turntable_"))
        .filter_map(|e| Some(std::fs::read_dir(e.path()).ok()?.flatten().count()))
        .collect();
    counts.sort();
    counts
}

/// Reads a finished loop video back from disk and says, check by check,
/// whether it is what was asked for: the frames, the size, the frame rate,
/// the length (both what the frames add up to and what the header says), and
/// that the encoder did not delay the picture or leave its working file.
fn report_video(path: &Path, frames: u32, size: (u32, u32), fps: u32) {
    let file = match timelapse::mp4::summary(path) {
        Ok(file) => file,
        Err(e) => return println!("loop file: {e} ... FAILED"),
    };
    println!("loop file: {file:?}");
    let seconds = frames as f64 / fps as f64;
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    // The header is kept in ticks of 1 / (1000 x fps) second and may be one
    // short of the frames' own length (see `mp4::Mp4Writer::create_for_loop`).
    let tick = 1.0 / (1000.0 * fps as f64);
    let checks = [
        (format!("{frames} frames"), file.frames == frames),
        (format!("{} x {}", size.0, size.1), (file.width, file.height) == size),
        (format!("{fps} frames a second ({:.4} found)", file.frame_rate), near(file.frame_rate, fps as f64)),
        (
            format!(
                "{seconds:.4} s long (the frames come to {:.6}, the header says {:.6})",
                file.frames_seconds, file.seconds
            ),
            near(file.frames_seconds, seconds) && (file.seconds - seconds).abs() <= tick + 1e-9,
        ),
        ("no frame shown late (no B-frames)".to_owned(), !file.reordered),
        (format!("{} key frames", file.keyframes), file.keyframes >= 1),
        ("no working file left beside it".to_owned(), !capture::partial_name(path).exists()),
    ];
    for (what, ok) in checks {
        println!("loop check: {what} ... {}", if ok { "ok" } else { "FAILED" });
    }
}

/// What is at `path`: nothing (`None`), a file (no names), or a folder (the
/// names in it, in order).
fn names_at(path: &Path) -> Option<Vec<String>> {
    if !path.exists() {
        return None;
    }
    let found = std::fs::read_dir(path).into_iter().flatten().flatten();
    let mut names: Vec<String> = found.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    Some(names)
}

/// A loop that was cancelled, or failed, leaves nothing of its own and
/// takes nothing else with it. `before` is what was at `path` when it
/// started: if something was, it must be there still, exactly as it was;
/// if nothing was, this lists whatever is still under the loop's name.
fn report_leftovers(path: &Path, before: Option<&[String]>) {
    if let Some(before) = before {
        let now = names_at(path);
        let unchanged = now.as_deref() == Some(before) && !capture::partial_name(path).exists();
        let ok = if unchanged { "ok" } else { "FAILED" };
        println!("loop check: {} was there before, and is as it was ({now:?}) ... {ok}", path.display());
        return;
    }
    let (Some(folder), Some(stem)) = (path.parent(), path.file_stem()) else { return };
    let stem = stem.to_string_lossy().into_owned();
    let found = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let left: Vec<String> =
        found.map(|e| e.file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with(&stem)).collect();
    let ok = if left.is_empty() { "ok" } else { "FAILED" };
    println!("loop check: nothing of the cancelled loop is left in {} ({left:?}) ... {ok}", folder.display());
}

/// A video's length for the card: "12.5 s" under a minute, "3:07" after.
fn clock(seconds: f32) -> String {
    let seconds = seconds.max(0.0);
    if seconds < 60.0 {
        return format!("{seconds:.1} s");
    }
    let whole = seconds.round() as u32;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// The scripted timelapse's strokes: brush, radius, from and to (pixels from
/// the middle of a 900 px high view), and how long to rest afterwards, in
/// frames. The long rests are longer than the idle grace, so the recording
/// has pauses to leave out.
const SCRIPT_STROKES: [(Brush, f32, Vec2, Vec2, u32); 4] = [
    (Brush::Clay, 34.0, Vec2::new(-130.0, -110.0), Vec2::new(60.0, -70.0), 20),
    (Brush::Standard, 30.0, Vec2::new(-120.0, 20.0), Vec2::new(70.0, 50.0), 110),
    (Brush::Crease, 26.0, Vec2::new(-90.0, 110.0), Vec2::new(90.0, 130.0), 20),
    (Brush::Inflate, 40.0, Vec2::new(-20.0, -150.0), Vec2::new(40.0, 40.0), 80),
];
/// Frames a scripted stroke takes, and the pointer samples fed in each.
const SCRIPT_STROKE_FRAMES: u32 = 30;
const SCRIPT_SAMPLES_PER_FRAME: u32 = 2;
/// Frames the scripts let pass first, so the first pictures are of a settled view.
const SCRIPT_LEAD_IN: u32 = 12;

impl Running {
    /// Once, when the app has started: what the command line asked for.
    pub(super) fn recording_startup(&mut self) {
        if self.args.clean_view {
            turntable::set_clean_view(&mut self.doc, true);
        }
        // Looks and runs for checks made without a person at the tablet.
        let demo = std::env::var("SCULPT_DEMO_CAMERA").unwrap_or_default();
        match demo.as_str() {
            "turntable" => self.doc.turntable.pinned = true,
            // The Render Picture card open on a square picture, with its frame on the view.
            "picture" => {
                self.doc.still.pinned = true;
                self.doc.still.settings.shape = crate::still::Shape::Square;
                self.doc.opts.tabs.scene = crate::ui::tabs::Scene::File;
            }
            "timelapse" => {
                self.doc.timelapse.pinned = true;
                self.doc.opts.tabs.scene = crate::ui::tabs::Scene::File;
            }
            // The Shots card, or the Camera Move card, open and in view.
            "shots" | "move" => {
                (self.doc.shots.pinned, self.doc.shots.travel_pinned) = (demo == "shots", demo == "move");
                self.doc.opts.tabs.scene = crate::ui::tabs::Scene::File;
            }
            // What a loop looks like part of the way through recording.
            "recording" => {
                self.doc.opts.clean_view = true;
                self.doc.turntable.recording = Some(Progress { written: 37, total: 360, video: true, left: Some(95), travel: false });
            }
            _ => {}
        }
        if let Some(folder) = self.args.record_loop.clone() {
            if demo == "check" {
                self.recording.folder = Some(folder);
                let check = Check { stage: 0, frames: 0, since: Instant::now(), yaw: 0.0, pointer: Vec2::ZERO, failed: 0 };
                self.recording.script = Some(Script::Check(check));
                return;
            }
            let size = self.args.loop_size.unwrap_or((640, 360));
            if self.args.render_path {
                let settings = &mut self.doc.turntable.settings;
                settings.path_traced = true;
                settings.temporal = self.args.loop_temporal;
                settings.loop_samples = self.args.render_samples.unwrap_or(16);
                self.doc.still.settings.denoise = !self.args.render_no_denoise;
                self.doc.still.settings.intel = !self.args.render_quick_denoise;
            }
            let frames = self.args.loop_frames.unwrap_or(12).max(2);
            let fps = self.args.loop_fps.unwrap_or(30).clamp(1, 120);
            let stop_after = self.args.loop_cancel;
            let script = Script::Loop { path: folder, size, frames, fps, stop_after, started: false, before: None };
            self.recording.script = Some(script);
        } else if let Some(path) = self.args.demo_timelapse.clone() {
            self.recording.script = Some(Script::Timelapse { path, frame: 0, since: None });
        }
    }

    /// A key went down. True when it was the turntable's, or when the clean
    /// view swallows it.
    pub(super) fn recording_key(&mut self, code: KeyCode) -> bool {
        let mods = self.input.mods;
        let bare = !(mods.control_key() || mods.alt_key() || mods.shift_key());
        let clean = self.doc.opts.clean_view;
        let looping = self.recording.looping.is_some();
        // The turntable's key and the fullscreen key are the Keyboard Shortcuts card's (app/keys.rs).
        let command = self.key_command(code);
        match code {
            // Tab for the panels. Not with a modifier: Alt + Tab is the system's.
            KeyCode::Tab => {
                if bare {
                    turntable::set_clean_view(&mut self.doc, !clean);
                }
                return true;
            }
            // O as shipped, for "orbit": T is the Tube tool's.
            _ if command.as_deref() == Some("turntable") => {
                if !looping {
                    let spin = &mut self.doc.turntable.spin;
                    spin.on = !spin.on;
                    let on = spin.on;
                    // The clean view is a presentation; the turning says it.
                    if !clean {
                        self.toast(if on { "Spin" } else { "Spin Off" });
                    }
                }
                return true;
            }
            KeyCode::Escape if looping => {
                self.cancel_loop("Recording cancelled.");
                return true;
            }
            KeyCode::Escape if clean => {
                turntable::set_clean_view(&mut self.doc, false);
                return true;
            }
            _ => {}
        }
        // None of the bare-key shortcuts work in the clean view: an R there
        // would remesh, a Ctrl+Z undo, a Delete ask about an object no panel is
        // showing. Fullscreen and quit still do.
        clean && command.as_deref() != Some("fullscreen") && !(code == KeyCode::KeyQ && mods.control_key())
    }

    /// Whether the pointer itself should be hidden: in the clean view, once
    /// it has rested. A presentation with an arrow parked on the model is
    /// not one. While a loop records it stays, for the Cancel button.
    /// Whether a 360 loop is being recorded: the graphics card's time is its.
    pub(super) fn recording_under_way(&self) -> bool {
        self.recording.looping.is_some()
    }

    pub(super) fn recording_hides_pointer(&self) -> bool {
        self.doc.opts.clean_view
            && self.recording.looping.is_none()
            && self.recording.pointer_moved.is_some_and(|t| t.elapsed().as_secs_f32() >= POINTER_REST_SECONDS)
    }

    /// Start of a frame, before the view is worked out and before the brush
    /// runs: turns the camera, and notes whether the model is being changed.
    pub(super) fn recording_step(&mut self, dt: f32) {
        self.recording.dt = dt;
        self.recording_requests();
        self.still_requests();
        self.shots_step(dt);
        self.script_step();

        if let Some(run) = &mut self.recording.looping {
            let total = run.writer.as_ref().map_or(1, |w| w.total());
            let issued = run.writer.as_ref().map_or(0, |w| w.issued());
            run.due = run.ending.is_none() && run.writer.as_ref().is_some_and(|w| w.ready() && w.error().is_none());
            // While the picture writers catch up, the view holds the last
            // picture taken.
            let frame = if run.due { issued } else { issued.saturating_sub(1) };
            let frame = frame.clamp(0, total - 1);
            let camera = &mut self.doc.camera;
            camera.cancel_glide();
            match &run.travel {
                // The whole view is the move's: where it stands, and its lens.
                Some(travel) => {
                    let along = travel.timing.along(travel.timing.frame_time(frame, total));
                    camera.restore_view(&travel.route.at(along));
                }
                None => {
                    camera.yaw = turntable::loop_yaw(run.start.yaw, run.direction, frame, total);
                    (camera.pitch, camera.distance, camera.pivot) = (run.start.pitch, run.start.distance, run.start.pivot);
                }
            }
            self.redraw = true;
        } else {
            // An orbit by hand or an axis snap has the yaw while it runs.
            let yielding = self.input.drag == Drag::Orbit || self.doc.camera.is_snapping();
            let table = &mut self.doc.turntable;
            let turn = table.spin.step(&table.settings, dt, yielding);
            if turn != 0.0 {
                self.doc.camera.add_yaw(turn);
            }
            if table.spin.moving() {
                self.redraw = true;
            }
        }

        // The timelapse's signal, from the two changes that last longer than
        // a frame: a stroke laying down dabs, and a drag on the gizmo. (The
        // rest report when they go onto the undo history.)
        let doc = &self.doc;
        if doc.sculptor.is_active() && (!self.input.samples.is_empty() || doc.sculptor.settings.build_up_on_hold) {
            match doc.sculptor.last_hit {
                Some(point) => activity::edited_at(doc.scene.stroke_object().id, point),
                None => activity::edited(),
            }
        } else if self.input.drag == Drag::Gizmo {
            activity::edited();
        }
        self.recording_tool_use();

        // The clean view's resting pointer.
        if self.doc.opts.clean_view {
            let now = Instant::now();
            let moved = self.input.pointer != self.recording.pointer || self.input.button.is_some();
            self.recording.pointer = self.input.pointer;
            if moved || self.recording.pointer_moved.is_none() {
                self.recording.pointer_moved = Some(now);
            }
            // Nothing else may ask for a frame when the rest is over.
            let hide_at = self.recording.pointer_moved.unwrap_or(now) + Duration::from_secs_f32(POINTER_REST_SECONDS);
            if hide_at > now {
                self.repaint_at = Some(self.repaint_at.map_or(hide_at, |t| t.min(hide_at)));
            }
        } else {
            self.recording.pointer_moved = None;
        }
    }

    /// A tool at work counts as editing, though the model only changes when
    /// it is accepted: the preview it shows is the work (see
    /// timelapse/tool_use.rs, which says what counts). The SSpheres are the
    /// tool that is not one of the hosted ones; the skin they grow is what
    /// shows, and its number changes as they are moved.
    fn recording_tool_use(&mut self) {
        let c = &self.doc.camera;
        let camera = (c.yaw, c.pitch, c.distance, c.pivot);
        let moving = matches!(self.input.drag, Drag::Orbit | Drag::Pan | Drag::Zoom);
        let moved = moving || self.recording.camera_was.is_some_and(|was| was != camera);
        self.recording.camera_was = Some(camera);
        if let Some(change) = self.recording.tools.step(self.doc.tools.draw.previews(), moved) {
            activity::tool_used(change.at);
        }
        let skin = if self.spheres_active() { self.doc.spheres.skin().map(|(_, generation)| generation) } else { None };
        if skin.is_some() && skin != self.recording.skin_was {
            activity::edited();
        }
        self.recording.skin_was = skin;
    }

    /// Just before the window's frame is drawn: in the clean view the
    /// pulses, the tools' previews and the SSphere armature are left out.
    pub(super) fn recording_before_draw(&mut self) {
        let clean = self.doc.opts.clean_view;
        self.renderer.overlays = !clean;
        self.renderer.picture_previews = false;
        if clean {
            let view = self.view;
            self.show_skin_only(&view);
            // A preview that stands in for an object (a Shape Builder build
            // not yet made) is the model, not a working aid: it stays.
            let kept: Vec<_> = self.doc.tools.draw.previews().iter().filter(|p| p.style.in_picture).cloned().collect();
            if !kept.is_empty() {
                self.renderer.previews.show(&self.gpu, &view, &kept);
                self.renderer.picture_previews = true;
            }
        }
    }

    /// The frame's shading inputs as the clean view wants them: without the
    /// darkening a mask puts on the surface. A mask is a working aid, like
    /// the guides; it is not part of the model being shown.
    pub(super) fn recording_look(&self, mut look: crate::look::LookUniform) -> crate::look::LookUniform {
        if self.doc.opts.clean_view {
            look.mask_tint[3] = 0.0;
        }
        look
    }

    /// End of a frame, once the window's picture has gone out: takes the
    /// pictures that are due.
    pub(super) fn recording_capture(&mut self, event_loop: &ActiveEventLoop) {
        self.loop_capture();
        // Render Picture's samples (app/still.rs).
        self.still_capture(event_loop);
        self.timelapse_capture();
        self.script_end(event_loop);
    }

    /// What the cards' buttons asked for during the last interface pass.
    fn recording_requests(&mut self) {
        if let Some(request) = self.doc.turntable.request.take() {
            match request {
                turntable::Request::RecordLoop => self.start_loop(None, false),
                turntable::Request::CancelLoop => self.cancel_loop("Recording cancelled."),
                turntable::Request::OpenFolder => self.open_recordings(None),
            }
        }
        if let Some(request) = self.doc.timelapse.request.take() {
            match request {
                timelapse::Request::Start => self.start_timelapse(None, false),
                timelapse::Request::Continue => self.start_timelapse(None, true),
                timelapse::Request::Stop => self.stop_timelapse(),
                // The last video's own folder, when there is one.
                timelapse::Request::OpenFolder => self.open_recordings(self.doc.timelapse.last_output.clone()),
            }
        }
        // A model saved mid-recording carries on once the last scene's
        // recording, if there was one, is done.
        if self.doc.timelapse.resume && self.recording.timelapse.is_none() {
            self.doc.timelapse.resume = false;
            self.start_timelapse(None, true);
        }
    }

    /// Where recordings go.
    fn recordings_folder(&self) -> PathBuf {
        self.recording.folder.clone().unwrap_or_else(capture::recordings_folder)
    }

    fn open_recordings(&mut self, last: Option<PathBuf>) {
        let folder = last
            .filter(|file| file.exists())
            .and_then(|file| file.parent().map(PathBuf::from))
            .unwrap_or_else(|| self.recordings_folder());
        if let Err(e) = capture::open_folder(&folder) {
            self.status(e, false);
        }
    }

    // ---- drawing a picture at a size of its own ----------------------------

    /// A camera at `shot`, with the working camera's lens unless `fov_y`
    /// gives another.
    pub(super) fn camera_at(&self, shot: Shot, fov_y: f32) -> Camera {
        let mut camera = Camera::default();
        (camera.yaw, camera.pitch, camera.distance, camera.pivot) = (shot.yaw, shot.pitch, shot.distance, shot.pivot);
        camera.ortho = shot.ortho;
        camera.fov_y = fov_y;
        camera
    }

    /// Where the working camera is.
    pub(super) fn artist_shot(&self) -> Shot {
        let c = &self.doc.camera;
        Shot { yaw: c.yaw, pitch: c.pitch, distance: c.distance, pivot: c.pivot, ortho: c.ortho }
    }

    /// `camera`'s view of a picture of `size`, with the near plane set from
    /// the nearest surface it sees, as the window's own view is.
    fn capture_view(&self, camera: &Camera, size: (u32, u32)) -> View {
        let size = Vec2::new(size.0 as f32, size.1 as f32);
        let probe = camera.view(Vec2::ZERO, size, camera.distance, self.scene_size);
        let mut depth = camera.distance;
        for uv in [(0.5, 0.5), (0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
            let (origin, dir) = probe.ray(Vec2::new(uv.0, uv.1) * size);
            if let Some(hit) = self.doc.scene.pick(origin, dir, &self.doc.mesh) {
                let forward = probe.depth_of(hit.pos);
                if forward > 0.0 {
                    depth = depth.min(forward);
                }
            }
        }
        camera.view(Vec2::ZERO, size, depth.max(1e-5), self.scene_size)
    }

    /// With the SSphere tool up, shows its skin without the spheres, links,
    /// ghost and mirror plane: the skin is the model as far as anyone looking
    /// at it is concerned, the rest is scaffolding. The tool puts its own
    /// drawing back on its next frame.
    fn show_skin_only(&mut self, view: &View) {
        if !self.spheres_active() {
            return;
        }
        let s = &self.doc.spheres;
        let look = if s.preview { SkinLook::Solid } else { SkinLook::Shell };
        let model = s.frame().matrix();
        self.renderer.spheres.show(&self.gpu, view, &Armature::default(), s.skin(), look, s.shell_lift(), model);
    }

    /// Draws what the window just drew into `target`, as `camera` sees it,
    /// with nothing over the model: once, or refined toward `samples`
    /// (render/refine.rs), at most `draws` of them and only while `budget`
    /// lasts. With `transparent` the backdrop is left out. Gives back
    /// whether the picture now has all its samples, how many it drew, and
    /// how many it holds (fewer, if what it shows changed meanwhile).
    pub(super) fn draw_capture(
        &mut self,
        target: &mut Target,
        camera: Camera,
        samples: u32,
        transparent: bool,
        draws: u32,
        budget: Duration,
    ) -> (bool, u32, u32) {
        let view = self.capture_view(&camera, target.size);
        // The frame's inputs are worked out from the app's own view and
        // camera, so those are lent this shot for the moment.
        let window_view = std::mem::replace(&mut self.view, view);
        let window_camera = std::mem::replace(&mut self.doc.camera, camera);
        self.doc.opts.look.hdri.settle_aim(self.view.forward, self.view.right);
        let mut globals = self.globals();
        let look = self.recording_look(self.look_uniform());
        self.doc.camera = window_camera;
        self.view = window_view;
        // No symmetry guides.
        globals.symmetry[..3].fill(0.0);

        self.show_skin_only(&view);
        // A timelapse films the tool at work: its previews are the model so
        // far, drawn for this camera (the window's frame sends its own again).
        if self.renderer.picture_previews {
            self.renderer.previews.show(&self.gpu, &view, self.doc.tools.draw.previews());
        }
        self.renderer.overlays = false;
        self.renderer.picture = true;
        self.renderer.transparent = transparent;
        let refine_to = std::mem::replace(&mut self.renderer.refine_to, samples.max(1));
        let started = Instant::now();
        self.renderer.swap_side(&mut target.side);
        let (mut done, mut drawn) = (false, 0);
        // The sample before this one: waited for instead of the one just
        // sent, so the card has the next sample to start on while this
        // one is made ready, and never stands idle between them.
        let mut previous: Option<wgpu::SubmissionIndex> = None;
        while !done && drawn < draws.max(1) {
            // Only the last sample of this call is finished into a picture
            // (bloom, the tone curve, the copy into the target): the ones
            // before it are only added in, which costs a good deal less.
            // Which one is the last is judged from how long a sample has
            // been taking; the renderer finishes the picture's own last
            // sample whatever is asked here.
            let each = match drawn {
                0 => target.sample_took,
                _ => started.elapsed() / drawn,
            };
            let last = drawn + 1 >= draws.max(1) || (budget != Duration::MAX && started.elapsed() + each >= budget);
            self.renderer.accumulate_only = !last;
            // Each sample goes out as its own batch of work: the renderer's
            // settings are shared with the window's frame, and each batch
            // reads them as they were last written.
            let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
            self.renderer.draw(
                &self.gpu,
                &mut encoder,
                &target.view,
                target.size,
                &globals,
                &look,
                &self.doc.opts,
                &self.recording.items,
            );
            let sent = self.gpu.queue.submit([encoder.finish()]);
            drawn += 1;
            done = !self.renderer.refining();
            // Waited for (the one before this, so the card always has the
            // next to start on), so the budget is the graphics card's time
            // and not only the time to hand it the work.
            let before = previous.replace(sent);
            // A noise check consumes the path sums directly. Its last
            // batch needs no colour processing unless the picture is done.
            let check = self.renderer.burst_to;
            if last || (check != 0 && self.renderer.samples_shown() >= check) {
                break;
            }
            if !done && budget != Duration::MAX {
                if let Some(before) = before {
                    let _ = self.gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(before), timeout: None });
                }
            }
        }
        self.renderer.accumulate_only = false;
        if budget != Duration::MAX && drawn > 0 {
            // Near enough: the last sample is still with the graphics card
            // (not waited for, so the card works on while the window's own
            // frame is made ready).
            target.sample_took = started.elapsed() / drawn;
        }
        let shown = self.renderer.samples_shown();
        self.renderer.swap_side(&mut target.side);
        self.renderer.overlays = !self.doc.opts.clean_view;
        self.renderer.picture = false;
        self.renderer.transparent = false;
        self.renderer.refine_to = refine_to;
        (done, drawn, shown)
    }

    /// Whether the graphics card can hold a picture this large.
    fn fits(&self, size: (u32, u32)) -> bool {
        let limit = self.gpu.max_texture_side() as u32;
        size.0 <= limit && size.1 <= limit
    }

    // ---- 360 loop ----------------------------------------------------------

    /// Records one turn from the view as it is, or with `travel` the camera
    /// move through the scene's shots (shots.rs). `script` says where, as
    /// what, at what size and how many pictures for a run from the command
    /// line or for an agent; otherwise it is what the Turntable card is set
    /// to.
    pub(super) fn start_loop(&mut self, script: Option<LoopStart>, travel: bool) {
        if self.recording.looping.is_some() || self.doc.sculptor.is_active() {
            return;
        }
        let fail = |app: &mut Running, why: String| {
            if travel {
                (app.doc.shots.travel_status, app.doc.shots.travel_status_ok) = (why, false);
            } else {
                (app.doc.turntable.status, app.doc.turntable.status_ok) = (why, false);
            }
        };
        let settings = self.doc.turntable.settings;
        let course = match travel {
            true => match (self.doc.scene.shots.route(), self.doc.scene.shots.timing()) {
                (Some(route), Some(timing)) => Some((route, timing)),
                _ => return fail(self, "A camera move needs two shots or more. Save some on the Shots card first.".into()),
            },
            false => None,
        };
        let LoopStart { path, format, size, frames, fps } = script.unwrap_or_else(|| {
            let format = settings.loop_output();
            let folder = self.recordings_folder();
            LoopStart {
                path: if travel { capture::move_output_in(format, &folder) } else { format.output_in(&folder) },
                format,
                size: (settings.loop_width, settings.loop_height),
                frames: None,
                fps: settings.loop_fps,
            }
        });
        let total = frames.unwrap_or_else(|| match &course {
            Some((_, timing)) => timing.frames(fps),
            None => settings.loop_frames(),
        });
        let size = capture::even_size(size.0, size.1);
        if !self.fits(size) {
            return fail(self, format!("This graphics card cannot draw a {} x {} picture.", size.0, size.1));
        }
        let writer = match LoopSink::create(format, path, total, size, fps) {
            Ok(writer) => writer,
            Err(e) => return fail(self, e),
        };
        let video = writer.is_video();
        // Path traced as a render is: on a card that traces rays, and never
        // under a matcap, which is drawn as it shows.
        let traced = settings.path_traced && self.gpu.rays && !self.doc.opts.matcap_on;
        let still = self.doc.still.settings;
        // The view is the recording's from here on.
        self.doc.shots.playing = None;
        let camera = &mut self.doc.camera;
        camera.cancel_glide();
        let start = Pose { yaw: camera.yaw, pitch: camera.pitch, distance: camera.distance, pivot: camera.pivot };
        let travel = course.map(|(route, timing)| Travel {
            route,
            timing,
            home: camera.saved_view(),
            home_from_axis: camera.ortho_from_axis,
        });
        let travelling = travel.is_some();
        let run = LoopRun {
            writer: Some(writer),
            target: Target::new(&self.gpu, size),
            fps,
            start,
            direction: settings.direction(),
            spinning_before: self.doc.turntable.spin.on,
            clean_before: self.doc.opts.clean_view,
            samples: settings.picture_samples(traced),
            traced,
            denoise: still.denoise,
            intel: still.denoise && still.intel && crate::render::oidn::present(),
            history: if traced && still.denoise && settings.temporal {
                crate::render::Temporal::new(&self.gpu, size)
            } else {
                None
            },
            travel,
            began: None,
            due: false,
            ending: None,
        };
        self.doc.turntable.spin.halt();
        // The window shows what is being written, so it gets the clean view
        // too, and no stroke can land on the model mid-turn.
        turntable::set_clean_view(&mut self.doc, true);
        self.doc.turntable.recording = Some(Progress { written: 0, total, video, left: None, travel: travelling });
        if travelling {
            self.doc.shots.travel_status.clear();
        } else {
            self.doc.turntable.status.clear();
        }
        self.recording.looping = Some(run);
        self.redraw = true;
    }

    /// Stops a recording that will not be kept. What was written is removed
    /// once the picture writers have stopped.
    fn cancel_loop(&mut self, why: &str) {
        if let Some(run) = &mut self.recording.looping {
            if run.ending.is_none() {
                if let Some(writer) = &run.writer {
                    writer.cancel();
                }
                run.ending = Some(why.to_owned());
            }
        }
    }

    fn loop_capture(&mut self) {
        let Some(mut run) = self.recording.looping.take() else { return };
        let Some(mut writer) = run.writer.take() else { return };
        if run.due {
            run.due = false;
            // The window's camera where it stands, with a wider lens if the
            // picture is narrower than the window. A camera move's picture
            // is framed as a render of a shot is instead: the middle of the
            // view in the picture's shape (the frame its card shows).
            let window = self.view.size.x / self.view.size.y.max(1.0);
            let picture = run.target.size.0 as f32 / run.target.size.1 as f32;
            let fov_y = match run.travel {
                Some(_) => crate::still::framed_fov(self.doc.camera.fov_y, self.doc.still.window, run.target.size),
                None => capture::widened_fov(self.doc.camera.fov_y, window, picture),
            };
            let camera = self.camera_at(self.artist_shot(), fov_y);
            run.began.get_or_insert_with(Instant::now);
            let view = run.history.as_ref().map(|_| self.capture_view(&camera, run.target.size));
            self.loop_picture(&mut run, camera);
            if let (Some(history), Some(view)) = (&mut run.history, view) {
                self.renderer.stabilize_loop(&self.gpu, &mut run.target, history, view, &self.doc.opts.look);
            }
            writer.push(crate::render::read_texture(&self.gpu, &run.target.texture));
        }
        let (written, total, video) = (writer.written(), writer.total(), writer.is_video());
        let left = run.began.and_then(|began| turntable::seconds_left(began.elapsed().as_secs_f32(), written, total));
        let travelling = run.travel.is_some();
        let progress = Progress { written, total, video, left, travel: travelling };
        self.doc.turntable.recording = Some(progress);
        if run.ending.is_none() {
            if let Some(e) = writer.error() {
                writer.cancel();
                run.ending = Some(format!("Recording failed. {e}"));
            }
        }
        self.redraw = true;

        let outcome = match &run.ending {
            Some(why) if writer.settled() => Some(Err(why.clone())),
            None if writer.complete() => Some(Ok(writer.path().to_owned())),
            _ => None,
        };
        let Some(outcome) = outcome else {
            run.writer = Some(writer);
            self.recording.looping = Some(run);
            // An agent that has waited long enough hears how far it has got.
            let table = &mut self.doc.turntable;
            if table.asked.is_some_and(|since| since.elapsed() >= AGENT_WAIT) {
                table.asked = None;
                if let Some(answer) = table.answer.take() {
                    answer(Ok(turntable::still_recording(progress)));
                }
            }
            return;
        };
        if run.traced {
            self.renderer.release_rays();
        }
        let made = outcome.as_ref().ok().cloned();

        // Back to the starting view, which the next picture would have been
        // anyway; after a camera move, to the view it was started from.
        let camera = &mut self.doc.camera;
        match &run.travel {
            Some(travel) => {
                camera.restore_view(&travel.home);
                camera.ortho_from_axis = travel.home_from_axis;
            }
            None => {
                (camera.yaw, camera.pitch, camera.distance, camera.pivot) =
                    (run.start.yaw, run.start.pitch, run.start.distance, run.start.pivot);
            }
        }
        let table = &mut self.doc.turntable;
        table.recording = None;
        table.spin.on = run.spinning_before;
        let (status, status_ok);
        match outcome {
            Ok(path) => {
                // A move is as long as it was set to be; a loop as long as its frames play.
                let seconds = match &run.travel {
                    Some(travel) => travel.timing.seconds(),
                    None => turntable::loop_seconds(total, run.fps),
                };
                let kind = if travelling { "camera move" } else { "loop" };
                status = if video {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let place = path.parent().map(|p| capture::tail(p, 2)).unwrap_or_default();
                    format!("Saved {name} ({seconds:.1} s {kind}, {total} frames) in {place}")
                } else {
                    format!("Saved {total} pictures ({seconds:.1} s {kind}) in {}", capture::tail(&path, 3))
                };
                status_ok = true;
                if let Some(Script::Loop { .. }) = self.recording.script {
                    let size = run.target.size;
                    if video {
                        let (width, height, fps) = (size.0, size.1, run.fps);
                        println!("loop: {total} frames of {width}x{height} at {fps} fps in {}", path.display());
                        report_video(&path, total, size, run.fps);
                    } else {
                        println!("loop: {total} pictures of {}x{} in {}", size.0, size.1, path.display());
                    }
                }
            }
            Err(why) => {
                writer.discard();
                (status, status_ok) = (why, false);
            }
        }
        // On the card that asked for it.
        if travelling {
            (self.doc.shots.travel_status, self.doc.shots.travel_status_ok) = (status.clone(), status_ok);
        } else {
            (self.doc.turntable.status, self.doc.turntable.status_ok) = (status.clone(), status_ok);
        }
        // An agent that asked for the loop hears where it is, or why there is none.
        let table = &mut self.doc.turntable;
        table.asked = None;
        if let Some(answer) = table.answer.take() {
            answer(match made {
                Some(path) => {
                    let what = if video { "file" } else { "folder" };
                    let how = match (run.traced, run.denoise) {
                        (true, true) => format!(" Path traced at {} samples a picture, denoised.", run.samples),
                        (true, false) => format!(" Path traced at {} samples a picture.", run.samples),
                        _ => String::new(),
                    };
                    Ok(format!("{status} The {what} is {}.{how}", path.display()))
                }
                None => Err(status),
            });
        }
        if !run.clean_before {
            turntable::set_clean_view(&mut self.doc, false);
        }
    }

    /// Draws one picture of a loop into its target, every sample of it:
    /// path traced and denoised, if the loop is.
    fn loop_picture(&mut self, run: &mut LoopRun, camera: Camera) {
        let r = &mut self.renderer;
        (r.ray_traced, r.path_traced, r.denoise) = (run.traced, run.traced, run.traced && run.denoise);
        let (_, _, shown) = self.draw_capture(&mut run.target, camera, run.samples, false, run.samples, Duration::MAX);
        let r = &mut self.renderer;
        (r.ray_traced, r.path_traced, r.denoise) = (false, false, false);
        // Intel's denoiser in place of the built-in one, as a render's is
        // (app/still.rs), here and now: the next picture waits for this one.
        if run.traced && run.intel && shown >= crate::render::DENOISE_LEAST_SAMPLES {
            let size = run.target.size;
            let Some((sums, areas)) = self.renderer.read_path_sums(&self.gpu, size, shown.max(1)) else { return };
            match super::still::intel_denoise(&sums, &areas, size, shown.max(1) as f32) {
                Ok((light, _)) => {
                    let look = &self.doc.opts.look;
                    self.renderer.show_denoised(&self.gpu, &mut run.target.side, &run.target.view, &light, size, look);
                }
                // The built-in denoiser's picture is kept, for this one and the rest.
                Err(e) => {
                    log::warn!("Intel's denoiser: {e}");
                    run.intel = false;
                }
            }
        }
    }

    /// For an agent (app/bridge/look.rs): records a loop as the Turntable
    /// card is set, at `path` if one is given (an .mp4, or a folder for
    /// pictures). Says why if it could not start.
    pub(super) fn record_loop_at(&mut self, path: Option<PathBuf>) -> Result<(), String> {
        self.record_at(path, false)
    }

    /// The same for the camera move through the scene's shots, as the
    /// Camera Move card is set (app/bridge/shots.rs).
    pub(super) fn record_move_at(&mut self, path: Option<PathBuf>) -> Result<(), String> {
        self.record_at(path, true)
    }

    fn record_at(&mut self, path: Option<PathBuf>, travel: bool) -> Result<(), String> {
        let settings = self.doc.turntable.settings;
        let spec = path.map(|path| {
            let video = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
            LoopStart {
                path,
                format: if video { LoopFormat::Video } else { LoopFormat::Pictures },
                size: (settings.loop_width, settings.loop_height),
                frames: None,
                fps: settings.loop_fps,
            }
        });
        self.doc.turntable.status.clear();
        self.doc.shots.travel_status.clear();
        self.start_loop(spec, travel);
        if self.recording.looping.is_some() {
            return Ok(());
        }
        let status = if travel { &self.doc.shots.travel_status } else { &self.doc.turntable.status };
        Err(if status.is_empty() { "The recording could not start.".into() } else { status.clone() })
    }

    /// Whether what is being recorded is a camera move, if anything is.
    pub(super) fn loop_is_a_move(&self) -> Option<bool> {
        self.recording.looping.as_ref().map(|run| run.travel.is_some())
    }

    /// For an agent: stops the loop being recorded, keeping none of it.
    pub(super) fn cancel_loop_recording(&mut self) {
        self.cancel_loop("Recording cancelled.");
    }

    /// Whether the loop being recorded is path traced, if one is.
    pub(super) fn loop_path_traced(&self) -> Option<bool> {
        self.recording.looping.as_ref().map(|run| run.traced)
    }

    // ---- timelapse ---------------------------------------------------------

    /// Starts recording. `script` names the file for a run from the command
    /// line. `carry_on` adds onto the model's own video (`Timelapse::video`)
    /// at that video's size and frame rate; with no video there to add onto,
    /// a new one is started instead.
    fn start_timelapse(&mut self, script: Option<PathBuf>, carry_on: bool) {
        if self.recording.timelapse.is_some() {
            return;
        }
        let options = self.doc.timelapse.options;
        let previous = self.doc.timelapse.video.clone();
        // Read again now: the video may have been moved or deleted since.
        let onto = previous.clone().filter(|_| carry_on).and_then(|path| Some((timelapse::VideoInfo::read(&path)?, path)));
        let (size, frame_rate) = match &onto {
            Some((info, _)) => (info.size, info.frame_rate),
            None => (capture::even_size(options.width.max(320), options.height.max(240)), options.frame_rate),
        };
        let fail = |app: &mut Running, why: String| {
            app.doc.timelapse.status = format!("Could not start recording. {why}");
            app.doc.timelapse.status_ok = false;
        };
        if !self.fits(size) {
            return fail(self, format!("This graphics card cannot draw a {} x {} picture.", size.0, size.1));
        }
        let (path, onto_path) = match &onto {
            // The new part is written beside the video and joined onto it at Stop.
            Some((_, video)) => {
                let stem = video.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                (capture::unused(video.with_file_name(format!("{stem} (adding).mp4"))), Some(video.clone()))
            }
            None => (
                script.unwrap_or_else(|| {
                    capture::unused(self.recordings_folder().join(crate::io::export_file_name("Timelapse", "mp4")))
                }),
                None,
            ),
        };
        let video = onto_path.clone().unwrap_or_else(|| path.clone());
        let recorder = match Recorder::start(&self.gpu, path, size, frame_rate, onto_path) {
            Ok(recorder) => recorder,
            Err(e) => return fail(self, e),
        };
        let earlier = onto.as_ref().map_or(0.0, |(info, _)| info.seconds);
        self.recording.timelapse = Some(TimelapseRun {
            recorder,
            rig: Rig::default(),
            schedule: Schedule::default(),
            target: Target::new(&self.gpu, size),
            earlier,
            frame_rate,
            detached: false,
            previous,
        });
        let t = &mut self.doc.timelapse;
        t.phase = Phase::Recording;
        t.status = match &onto {
            Some(_) => format!("Carrying on this model's timelapse ({}). Sculpt, and the video follows.", clock(earlier)),
            None if carry_on && t.video.is_some() => {
                "This model's timelapse video is gone, so a new one is being recorded.".into()
            }
            None => "Recording. Sculpt, and the video follows.".into(),
        };
        t.status_ok = true;
        // Kept in the model's file from now on, so a save made mid-recording
        // carries it on when the model is opened again.
        t.video = Some(video);
        t.video_info = None;
        self.redraw = true;
    }

    /// What a `.sclp` keeps of the timelapse: the model's video, and whether
    /// it is being recorded.
    pub(super) fn keep_timelapse(&self, details: &mut crate::io::Details) {
        let t = &self.doc.timelapse;
        let Some(video) = t.video.clone() else { return };
        let recording = self.recording.timelapse.as_ref().is_some_and(|run| !run.detached && !run.recorder.stopping());
        details.set(crate::io::slot::TIMELAPSE, &timelapse::Saved { video: Some(video), recording });
    }

    /// Another scene is in place: its own timelapse, if its file kept one,
    /// becomes the one Continue carries on, and if it was being recorded when
    /// it was saved it carries on straight away. A recording still going is
    /// the scene before's, and is finished now.
    pub(super) fn restore_timelapse(&mut self, details: &crate::io::Details) {
        if let Some(run) = &mut self.recording.timelapse {
            run.detached = true;
            let going = !run.recorder.stopping();
            if going {
                self.stop_timelapse();
            }
        }
        let saved = details.get::<timelapse::Saved>(crate::io::slot::TIMELAPSE).unwrap_or_default();
        let t = &mut self.doc.timelapse;
        t.video_info = saved.video.as_deref().and_then(timelapse::VideoInfo::read);
        // Only whether it is there: the same model opened again while its
        // video is still being recorded finds it unfinished, and it is read
        // again once that recording is done (`start_timelapse`).
        let there = saved.video.as_deref().is_some_and(Path::is_file);
        t.resume = saved.recording && there && timelapse::mp4::SUPPORTED;
        t.video = saved.video;
        self.redraw = true;
    }

    /// Stops taking frames; the file is finished over the next frames, so
    /// pressing Stop never makes the app hitch.
    fn stop_timelapse(&mut self) {
        if let Some(run) = &mut self.recording.timelapse {
            run.recorder.stop();
            self.doc.timelapse.phase = Phase::Saving;
            self.doc.timelapse.status = "Saving the video...".into();
            self.redraw = true;
        }
    }

    fn timelapse_capture(&mut self) {
        let Some(mut run) = self.recording.timelapse.take() else { return };
        // The encoder gave up mid-recording (a full disk, most likely).
        if !run.recorder.stopping() && run.recorder.error().is_some() {
            run.recorder.stop();
            self.doc.timelapse.phase = Phase::Saving;
        }
        if run.recorder.stopping() {
            match run.recorder.finished() {
                Some(outcome) => self.timelapse_concluded(outcome, run.detached, run.previous.take()),
                None => {
                    // Still writing: keep the frames coming so this is asked again.
                    self.redraw = true;
                    self.recording.timelapse = Some(run);
                }
            }
            return;
        }
        run.recorder.poll();

        // Read every frame, so the sliders work while recording. The size
        // and the frame rate were fixed when it started.
        let options = self.doc.timelapse.options;
        let signal = activity::current();
        let editing = signal.editing(activity::now(), options.idle_grace);
        if run.schedule.tick(self.recording.dt, editing, options.capture_interval()) && run.recorder.has_room() {
            // The camera moves only on recorded frames, one frame of video
            // at a time (see timelapse/rig.rs).
            let scene = &self.doc.scene;
            let subject = signal.point.and_then(|(id, _)| scene.get(id)).unwrap_or(scene.active());
            let mut bounds = scene.bounds_of(subject, &self.doc.mesh);
            // A tool's work that is not in the scene yet (the first hand, a
            // lathe turned from nothing) is what the shot is of.
            if let Some(shown) = self.recording.tools.bounds() {
                bounds = if bounds.is_empty() { shown } else { crate::mesh::bvh::Aabb::union(bounds, shown) };
            }
            let size = run.target.size;
            let shot = run.rig.step(
                &options,
                &Subject {
                    artist: self.artist_shot(),
                    edit_point: signal
                        .world
                        .or_else(|| signal.point.and_then(|(id, p)| Some(scene.get(id)?.matrix().transform_point3(p)))),
                    bounds: (!bounds.is_empty()).then_some(bounds),
                    fov_y: self.doc.camera.fov_y,
                    aspect: size.0 as f32 / size.1 as f32,
                },
            );
            let camera = self.camera_at(shot, self.doc.camera.fov_y);
            self.renderer.picture_previews = true;
            self.draw_capture(&mut run.target, camera, 1, false, 1, Duration::MAX);
            self.renderer.picture_previews = false;
            run.recorder.capture(&self.gpu, &run.target.texture);
        }

        let frames = run.recorder.frames_taken();
        let seconds = frames as f32 / run.frame_rate.max(1) as f32;
        let status = match (editing, run.earlier > 0.0) {
            (true, false) => format!("Recording   {seconds:.1} s of video ({frames} frames)"),
            (true, true) => format!("Recording   {} of video ({seconds:.1} s new)", clock(run.earlier + seconds)),
            (false, false) => format!("Paused while you are not sculpting   {seconds:.1} s of video so far"),
            (false, true) => {
                format!("Paused while you are not sculpting   {} of video so far", clock(run.earlier + seconds))
            }
        };
        // While the model is changing every frame counts; after that, frames
        // are only needed until the last copies are back, and for the card
        // to show a line that has just changed (the interface was built
        // before this ran).
        if editing || run.recorder.pending() || status != self.doc.timelapse.status {
            self.redraw = true;
        }
        self.doc.timelapse.status = status;
        self.recording.timelapse = Some(run);
    }

    /// A recording is written out. `detached`: the scene it was of is no
    /// longer the one open, so its video is not this scene's. `previous` is
    /// the scene's video from before a new one was started.
    fn timelapse_concluded(&mut self, outcome: Outcome, detached: bool, previous: Option<PathBuf>) {
        let t = &mut self.doc.timelapse;
        t.phase = Phase::Idle;
        let name = |path: &Path| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let earlier = if detached { " (the timelapse of the model you had open before)" } else { "" };
        match (&outcome.error, &outcome.onto, &outcome.not_added) {
            (Some(e), _, _) => {
                t.status = e.clone();
                t.status_ok = false;
            }
            (None, Some(onto), None) if outcome.frames == 0 => {
                t.status = format!("Nothing was added to {}: no sculpting happened while recording.", name(onto));
                t.status_ok = true;
            }
            (None, Some(_), None) => {
                t.status = format!("Added to {}, now {} long{earlier}", name(&outcome.path), clock(outcome.seconds));
                t.status_ok = true;
                t.last_output = Some(outcome.path.clone());
            }
            (None, Some(onto), Some(why)) => {
                t.status = format!("{why} The new part was saved as {} instead of being added to {}.", name(&outcome.path), name(onto));
                t.status_ok = false;
                t.last_output = Some(outcome.path.clone());
            }
            (None, None, _) => {
                t.status = format!("Saved {} ({:.1} s){earlier}", name(&outcome.path), outcome.seconds);
                t.status_ok = true;
                t.last_output = Some(outcome.path.clone());
            }
        }
        if !detached {
            // The scene's video is where the frames went; a new video that
            // came to nothing gives back the one the scene had before.
            if outcome.path.is_file() {
                t.video = Some(outcome.path.clone());
            } else if outcome.onto.is_none() {
                t.video = previous;
            }
            t.video_info = t.video.as_deref().and_then(timelapse::VideoInfo::read);
        }
        if outcome.dropped > 0 {
            log::warn!("timelapse: {} frames were dropped because the encoder fell behind", outcome.dropped);
        }
        if let Some(Script::Timelapse { .. }) = self.recording.script {
            println!(
                "timelapse: {} frames, {:.2} s, {} dropped, {} -> {}",
                outcome.frames,
                outcome.seconds,
                outcome.dropped,
                outcome.error.as_deref().unwrap_or("ok"),
                outcome.path.display()
            );
            // What the file says of itself, read back from disk.
            match timelapse::mp4::summary(&outcome.path) {
                Ok(file) => println!("timelapse file: {file:?}"),
                Err(e) => println!("timelapse file: {e}"),
            }
        }
        self.redraw = true;
    }

    // ---- recordings run from the command line ------------------------------

    /// Start of a frame: the script's next move.
    fn script_step(&mut self) {
        let lead_in = self.frames >= SCRIPT_LEAD_IN;
        match &mut self.recording.script {
            Some(Script::Loop { path, size, frames, fps, started, before, .. }) if lead_in && !*started => {
                *started = true;
                *before = names_at(path);
                // A file name asks for a video, a folder for pictures.
                let is_video = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
                let format = if is_video { LoopFormat::Video } else { LoopFormat::Pictures };
                let spec = LoopStart { path: path.clone(), format, size: *size, frames: Some(*frames), fps: *fps };
                self.start_loop(Some(spec), false);
            }
            Some(Script::Loop { stop_after: stop_after @ Some(_), .. }) => {
                let written = self.recording.looping.as_ref().and_then(|run| run.writer.as_ref()).map(|w| w.written());
                if written.zip(*stop_after).is_some_and(|(written, at)| written >= at) {
                    println!("loop: {} pictures are in", written.unwrap_or(0));
                    *stop_after = None;
                    if std::env::var("SCULPT_DEMO_CAMERA").is_ok_and(|v| v == "close") {
                        println!("loop: closing the app mid-recording");
                        self.recording.close = true;
                    } else {
                        println!("loop: cancelling");
                        self.cancel_loop("Recording cancelled.");
                    }
                }
            }
            Some(Script::Timelapse { path, since, .. }) if lead_in && since.is_none() => {
                *since = Some(Instant::now());
                let path = path.clone();
                // Small and in real time, so a few strokes make a few seconds.
                let options = &mut self.doc.timelapse.options;
                (options.width, options.height, options.speed) = (640, 360, 1.0);
                // SCULPT_DEMO_CAMERA=continue carries on the video at `path`
                // instead, to check that a second session joins onto a first.
                let carry_on = std::env::var("SCULPT_DEMO_CAMERA").is_ok_and(|v| v == "continue");
                if carry_on {
                    self.doc.timelapse.video = Some(path.clone());
                }
                self.start_timelapse(Some(path), carry_on);
                // `SCULPT_DEMO_CAMERA=tool`: a tool in the hand, not the brush.
                self.script_tool_up();
            }
            Some(Script::Timelapse { frame, since: Some(since), .. }) => {
                let at = *frame;
                if at as f32 <= since.elapsed().as_secs_f32() * 60.0 {
                    *frame += 1;
                    self.script_stroke(at);
                }
            }
            _ => {}
        }
        if self.recording.script.is_some() {
            self.redraw = true;
        }
    }

    /// Frame `at` of the scripted session: strokes fed to the brush a few
    /// samples a frame, as a pen would, with rests between them and a turn
    /// of the view half way through.
    fn script_stroke(&mut self, at: u32) {
        let mut start = 0;
        for (index, (brush, radius, from, to, rest)) in SCRIPT_STROKES.into_iter().enumerate() {
            let length = SCRIPT_STROKE_FRAMES + 1 + rest;
            if at >= start + length {
                start += length;
                continue;
            }
            let step = at - start;
            // `SCULPT_DEMO_CAMERA=close`: the window is closed with the
            // recording still running, part of the way through the third
            // stroke. The video must come out finished all the same.
            if index == 2 && step == 12 && std::env::var("SCULPT_DEMO_CAMERA").is_ok_and(|v| v == "close") {
                println!("timelapse: closing the app mid-recording");
                self.recording.close = true;
            }
            if step > SCRIPT_STROKE_FRAMES {
                // Resting. Part of the way through the long rest after the
                // second stroke the "artist" turns the model, for the camera
                // to follow.
                if index == 1 && step == SCRIPT_STROKE_FRAMES + 40 {
                    self.doc.camera.orbit(Vec2::new(-140.0, 30.0), None);
                }
                // `SCULPT_DEMO_CAMERA=reopen`: the scene is saved beside the
                // video with the recording running, and opened again. The
                // last two strokes must land in the same video, added onto
                // the end of the first two.
                let reopen = std::env::var("SCULPT_DEMO_CAMERA").is_ok_and(|v| v == "reopen");
                if reopen && index == 1 && step == SCRIPT_STROKE_FRAMES + 60 {
                    if let Some(Script::Timelapse { path, .. }) = &self.recording.script {
                        let file = path.with_extension("sclp");
                        let saved = self.save_scene(&file);
                        println!("timelapse: saved {} mid-recording: {saved:?}", file.display());
                        self.open_as(file, crate::doc::OpenHow::Replace);
                        let t = &self.doc.timelapse;
                        println!("timelapse: opened it again; carries on {:?}, straight away {}", t.video, t.resume);
                    }
                }
                // `SCULPT_DEMO_CAMERA=exit`: the File card's Exit is pressed
                // in that rest, with the recording still running, and its
                // question answered Exit Without Saving. The video must come
                // out finished, as it does when the window is closed.
                let exit = std::env::var("SCULPT_DEMO_CAMERA").is_ok_and(|v| v == "exit");
                if exit && index == 1 && step == SCRIPT_STROKE_FRAMES + 20 {
                    self.act(Action::Exit);
                    println!("timelapse: Exit pressed mid-recording; it asks {:?}", self.ui.graph.question());
                    self.ui.graph.answer(false);
                    self.act(Action::Quit { save: false });
                    println!("timelapse: Exit Without Saving; the app may close: {}", self.quitting());
                }
                return;
            }
            if self.script_tool_drag(step, SCRIPT_STROKE_FRAMES, from, to) {
                return;
            }
            let k = self.view.size.y / 900.0;
            let centre = self.view.size * 0.5;
            let total = SCRIPT_STROKE_FRAMES * SCRIPT_SAMPLES_PER_FRAME;
            let sample = |i: u32| PointerSample {
                pos: centre + from.lerp(to, i as f32 / total as f32) * k,
                pressure: None,
                time: i as f64 / 120.0,
            };
            if step == 0 {
                self.sync_view();
                let settings = &mut self.doc.sculptor.settings;
                settings.brush = brush;
                settings.mask_mode = false;
                settings.radius_px = radius * k;
                let doc = &mut self.doc;
                if doc.begin_stroke(&self.local, sample(0), false, false) {
                    self.input.samples.clear();
                }
            } else if self.doc.sculptor.is_active() {
                let first = (step - 1) * SCRIPT_SAMPLES_PER_FRAME + 1;
                self.input.samples.extend((first..first + SCRIPT_SAMPLES_PER_FRAME).map(sample));
                if step == SCRIPT_STROKE_FRAMES {
                    self.finish_stroke();
                }
            }
            return;
        }
        // Every stroke and rest is done.
        if self.doc.timelapse.phase == Phase::Recording {
            self.stop_timelapse();
        }
    }

    /// End of a frame: closes the app once the script's recording is over.
    fn script_end(&mut self, event_loop: &ActiveEventLoop) {
        if self.recording.close {
            return event_loop.exit();
        }
        let done = match &self.recording.script {
            Some(Script::Loop { started, .. }) => *started && self.recording.looping.is_none(),
            Some(Script::Timelapse { since, .. }) => {
                since.is_some() && self.recording.timelapse.is_none() && !self.doc.timelapse.resume
            }
            Some(Script::Check(_)) => return self.check_step(event_loop),
            None => false,
        };
        if done {
            if let Some(Script::Loop { path, before, .. }) = &self.recording.script {
                let table = &self.doc.turntable;
                if !table.status_ok {
                    eprintln!("loop: {}", table.status);
                    report_leftovers(path, before.as_deref());
                }
            } else if !self.doc.timelapse.status_ok {
                eprintln!("timelapse: {}", self.doc.timelapse.status);
            }
            self.recording.script = None;
            event_loop.exit();
        }
    }

    /// One frame of the self-check (see [`Check`]).
    fn check_step(&mut self, event_loop: &ActiveEventLoop) {
        let Some(Script::Check(mut c)) = self.recording.script.take() else { return };
        if self.frames < SCRIPT_LEAD_IN {
            c.since = Instant::now();
            self.recording.script = Some(Script::Check(c));
            return;
        }
        c.frames += 1;
        let mut failed = 0;
        let mut expect = |what: &str, ok: bool| {
            println!("check: {what} ... {}", if ok { "ok" } else { "FAILED" });
            failed += u32::from(!ok);
        };
        // Signed shortest way from one yaw to another.
        let turned = |from: f32, to: f32| (to - from + 180.0).rem_euclid(360.0) - 180.0;
        let yaw = self.doc.camera.yaw;
        let waited = c.since.elapsed().as_secs_f32();
        // Whether nothing but the check has moved the pointer (the real one
        // may wander over the window while this runs).
        let undisturbed = self.input.pointer == c.pointer;
        let stage = c.stage;
        match stage {
            0 => {
                c.yaw = yaw;
                self.key_pressed(event_loop, KeyCode::KeyO);
                expect("O starts the spin", self.doc.turntable.spin.on);
                c.stage += 1;
            }
            1 if c.frames >= 45 => {
                let turn = turned(c.yaw, yaw);
                expect(&format!("the view goes round to its right ({turn:.1} degrees in {waited:.2} s)"), turn < -3.0);
                self.key_pressed(event_loop, KeyCode::Tab);
                expect("Tab puts the clean view up", self.doc.opts.clean_view);
                let time = self.time();
                expect("the clean view shows its hint", self.doc.turntable.hint_alpha(time) > 0.99);
                let (steps, brush) = (self.doc.history.steps(), self.doc.sculptor.settings.brush);
                for key in [KeyCode::KeyR, KeyCode::Digit3, KeyCode::KeyM, KeyCode::KeyZ] {
                    self.key_pressed(event_loop, key);
                }
                let s = &self.doc.sculptor.settings;
                let untouched = self.doc.history.steps() == steps && s.brush == brush && !s.mask_mode;
                expect("R, 3, M and Z do nothing in the clean view", untouched);
                self.input.pointer = self.view.size * 0.5;
                self.input.inside = true;
                c.pointer = self.input.pointer;
                self.pointer_pressed(MouseButton::Left, None);
                let orbiting = self.input.drag == Drag::Orbit && !self.doc.sculptor.is_active();
                expect("a press on the model orbits and does not sculpt", orbiting);
                c.yaw = self.doc.camera.yaw;
                c.stage += 1;
            }
            2 if c.frames >= 6 => {
                if undisturbed {
                    expect("the spin lets go of the view while it is dragged", turned(c.yaw, yaw).abs() < 0.01);
                } else {
                    println!("check: the spin lets go of the view while it is dragged ... skipped (the real pointer moved)");
                }
                expect("the pointer shows while it is in use", !self.recording_hides_pointer());
                self.pointer_released(MouseButton::Left);
                c.pointer = self.input.pointer;
                c.stage += 1;
            }
            3 if waited >= POINTER_REST_SECONDS + 0.5 => {
                if undisturbed {
                    expect("the pointer hides once it has rested", self.recording_hides_pointer());
                } else {
                    println!("check: the pointer hides once it has rested ... skipped (the real pointer moved)");
                }
                self.key_pressed(event_loop, KeyCode::Escape);
                expect("Esc leaves the clean view", !self.doc.opts.clean_view);
                self.key_pressed(event_loop, KeyCode::KeyO);
                expect("O stops the spin", !self.doc.turntable.spin.on);
                c.stage += 1;
            }
            4 if !self.doc.turntable.spin.moving() => {
                expect(&format!("the spin eases out ({} frames)", c.frames), c.frames > 3);
                let s = &mut self.doc.turntable.settings;
                (s.speed, s.loop_fps, s.loop_width, s.loop_height) = (180.0, 24, 640, 360);
                // Pictures first; the video is stage 9.
                s.loop_format = LoopFormat::Pictures;
                c.yaw = yaw;
                self.doc.turntable.request = Some(turntable::Request::RecordLoop);
                c.stage += 1;
            }
            5 if c.frames >= 6 => {
                let recording = self.recording.looping.is_some() && self.doc.turntable.recording.is_some();
                expect("Record 360 Loop starts recording, in the clean view", recording && self.doc.opts.clean_view);
                self.key_pressed(event_loop, KeyCode::KeyO);
                self.key_pressed(event_loop, KeyCode::Tab);
                expect("O and Tab wait while it records", !self.doc.turntable.spin.on && self.doc.opts.clean_view);
                c.stage += 1;
            }
            6 if self.recording.looping.is_none() => {
                let table = &self.doc.turntable;
                expect(&format!("the loop finishes: \"{}\"", table.status), table.status_ok && table.recording.is_none());
                expect("the panels come back", !self.doc.opts.clean_view);
                expect("the view is back where it started", yaw == c.yaw);
                let pictures = loops_in(&self.recordings_folder());
                expect(&format!("one loop of 48 pictures is on disk ({pictures:?})"), pictures == [48]);
                self.doc.turntable.request = Some(turntable::Request::RecordLoop);
                c.stage += 1;
            }
            7 if c.frames >= 5 => {
                self.key_pressed(event_loop, KeyCode::Escape);
                expect("Esc cancels a recording", self.recording.looping.as_ref().is_some_and(|run| run.ending.is_some()));
                c.stage += 1;
            }
            8 if self.recording.looping.is_none() => {
                let table = &self.doc.turntable;
                expect(&format!("the cancelled loop says so: \"{}\"", table.status), !table.status_ok && table.recording.is_none());
                let pictures = loops_in(&self.recordings_folder());
                expect(&format!("nothing of the cancelled loop is left ({pictures:?})"), pictures == [48]);
                expect("the panels come back", !self.doc.opts.clean_view);
                c.stage += 1;
            }
            9 => {
                // The same again as a video, which is what the card starts on.
                self.doc.turntable.settings.loop_format = LoopFormat::Video;
                self.doc.turntable.request = Some(turntable::Request::RecordLoop);
                c.stage += 1;
            }
            10 if c.frames >= 6 => {
                let writer = self.recording.looping.as_ref().and_then(|run| run.writer.as_ref());
                let video = writer.is_some_and(|w| w.is_video());
                expect("Record 360 Loop with MP4 chosen records a video, in the clean view", video && self.doc.opts.clean_view);
                c.stage += 1;
            }
            11 if self.recording.looping.is_none() => {
                let table = &self.doc.turntable;
                let finished = table.status_ok && table.recording.is_none();
                expect(&format!("the video finishes: \"{}\"", table.status), finished);
                expect("the panels come back", !self.doc.opts.clean_view);
                expect("the view is back where it started", yaw == c.yaw);
                let videos = videos_in(&self.recordings_folder());
                let whole = matches!(videos.as_slice(), [(_, Some(v))] if (v.frames, v.width, v.height) == (48, 640, 360)
                    && (v.frame_rate - 24.0).abs() < 1e-9 && (v.frames_seconds - 2.0).abs() < 1e-9);
                expect(&format!("one video of 48 frames, 640 x 360, 24 fps, 2 s is on disk ({videos:?})"), whole);
                self.doc.turntable.request = Some(turntable::Request::RecordLoop);
                c.stage += 1;
            }
            12 if c.frames >= 5 => {
                self.key_pressed(event_loop, KeyCode::Escape);
                let ending = self.recording.looping.as_ref().is_some_and(|run| run.ending.is_some());
                expect("Esc cancels a video recording", ending);
                c.stage += 1;
            }
            13 if self.recording.looping.is_none() => {
                let table = &self.doc.turntable;
                let cancelled = !table.status_ok && table.recording.is_none();
                expect(&format!("the cancelled video says so: \"{}\"", table.status), cancelled);
                let videos = videos_in(&self.recordings_folder());
                expect(&format!("nothing of the cancelled video is left ({} files)", videos.len()), videos.len() == 1);
                expect("the panels come back", !self.doc.opts.clean_view);
                c.stage += 1;
            }
            _ => {}
        }
        c.failed += failed;
        if c.stage != stage {
            (c.frames, c.since) = (0, Instant::now());
        }
        if c.stage > LAST_CHECK_STAGE || c.frames > 1800 {
            if c.stage <= LAST_CHECK_STAGE {
                println!("check: stage {} never finished ... FAILED", c.stage);
                c.failed += 1;
            }
            println!("check: done, {} failed", c.failed);
            event_loop.exit();
            return;
        }
        self.recording.script = Some(Script::Check(c));
    }
}
