//! Shots: views of the scene saved by name, and the camera move through
//! them. A shot is where the camera stands, how close, and its lens; the
//! scene keeps its shots in its file, so the same angles can be rendered
//! again after more sculpting (Render All Shots), and a camera move travels
//! from the first shot to the last, to watch in the view or to record as a
//! video. The two cards are here; the app's side (rendering the shots one
//! after another, recording the move) is in app/shots.rs and
//! app/recording.rs.
//!
//! A move is a path through the shots in the order they are listed. Between
//! two shots the camera does what an orbiting camera does: it turns the
//! short way round, and the point it looks at, how large the model is on
//! screen and the lens all go over smoothly. How large the model is is the
//! distance times the lens's spread, so a move between a wide shot and a
//! long-lens one changes the model's size evenly instead of lurching as the
//! distance and the lens trade places. Through three shots or more the path
//! bends through the middle ones (a Catmull-Rom spline) rather than turning
//! a corner at each.

use std::hash::{Hash, Hasher};
use std::ops::RangeInclusive;

use egui::{Align2, Color32, Rect, Sense, pos2, vec2};
use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::camera::{Camera, FOV_RANGE, SavedView};
use crate::capture::LoopFormat;
use crate::doc::Doc;
use crate::io::{self, Details};
use crate::ui::theme::{self, ACCENT, ButtonStyle};

/// Seconds the camera takes from one shot to the next.
pub const LEG_SECONDS: RangeInclusive<f32> = 0.5..=30.0;
/// Seconds the camera rests at each shot.
pub const PAUSE_SECONDS: RangeInclusive<f32> = 0.0..=5.0;
/// The most shots a scene keeps.
pub const MOST_SHOTS: usize = 64;
/// The longest name a shot takes.
const LONGEST_NAME: usize = 40;
/// How long the view takes to go to a shot that was picked.
const GO_SECONDS: f32 = 0.45;
const ROW: f32 = 26.0;
const TINT: Color32 = Color32::from_rgb(235, 200, 120);
const TRAVEL_TINT: Color32 = Color32::from_rgb(160, 200, 235);

/// One saved view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shot {
    pub name: String,
    pub view: SavedView,
}

/// How a camera move goes through the shots.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Travel {
    /// Seconds from each shot to the next.
    pub seconds: f32,
    /// Seconds the camera rests at each shot; 0 flows straight through.
    pub pause: f32,
    /// After the last shot, carry on to the first again: a loop.
    pub round_trip: bool,
}

impl Default for Travel {
    fn default() -> Self {
        Self { seconds: 4.0, pause: 0.0, round_trip: false }
    }
}

impl Travel {
    /// These settings with each number inside what its slider allows: for
    /// values read from a file or given by an agent.
    pub fn in_range(self) -> Travel {
        let held = |value: f32, range: RangeInclusive<f32>, otherwise: f32| {
            if value.is_finite() { value.clamp(*range.start(), *range.end()) } else { otherwise }
        };
        let defaults = Travel::default();
        Travel {
            seconds: held(self.seconds, LEG_SECONDS, defaults.seconds),
            pause: held(self.pause, PAUSE_SECONDS, defaults.pause),
            round_trip: self.round_trip,
        }
    }
}

/// What a scene keeps: its shots in the order they are listed, and how a
/// camera move goes through them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Set {
    pub shots: Vec<Shot>,
    pub travel: Travel,
}

/// A name as a shot takes it: no line breaks, no spaces at the ends, and
/// not longer than a row shows.
fn tidy(name: &str) -> String {
    let flat: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.trim().chars().take(LONGEST_NAME).collect::<String>().trim_end().to_owned()
}

/// Whether a camera would take `view`: its numbers are real ones.
fn sound(view: &SavedView) -> bool {
    Camera::default().restore_view(view)
}

impl Set {
    /// Into the fingerprint of what the scene's file keeps (app/unsaved.rs):
    /// the shots are saved but are not undo steps.
    pub fn hash_kept(&self, hasher: &mut impl Hasher) {
        self.shots.len().hash(hasher);
        for shot in &self.shots {
            let SavedView { yaw, pitch, distance, pivot, ortho, fov_y } = shot.view;
            (&shot.name, ortho).hash(hasher);
            for value in [yaw, pitch, distance, pivot[0], pivot[1], pivot[2], fov_y] {
                value.to_bits().hash(hasher);
            }
        }
        let Travel { seconds, pause, round_trip } = self.travel;
        (seconds.to_bits(), pause.to_bits(), round_trip).hash(hasher);
    }

    /// Puts the shots into what a file keeps. Nothing at all for a scene
    /// that has none and whose move is as it starts.
    pub fn keep(&self, details: &mut Details) {
        if *self != Set::default() {
            details.set(io::slot::SHOTS, self);
        }
    }

    /// The shots a file holds, made safe to use: a view whose numbers make
    /// no sense is left out, names are tidied, and no more than a scene
    /// keeps. A file without any gives none.
    pub fn restored(details: &Details) -> Set {
        let Some(mut set) = details.get::<Set>(io::slot::SHOTS) else { return Set::default() };
        set.shots.retain(|shot| sound(&shot.view));
        set.shots.truncate(MOST_SHOTS);
        for at in 0..set.shots.len() {
            let name = tidy(&set.shots[at].name);
            set.shots[at].name = if name.is_empty() { set.free_name() } else { name };
        }
        set.travel = set.travel.in_range();
        set
    }

    /// "Shot 3": the first such name no shot has yet.
    pub fn free_name(&self) -> String {
        (1..)
            .map(|n| format!("Shot {n}"))
            .find(|name| !self.shots.iter().any(|shot| shot.name.eq_ignore_ascii_case(name)))
            .unwrap_or_else(|| "Shot".to_owned())
    }

    /// Adds `view` as a new shot at the end, called `name` (or the next free
    /// "Shot N"). Gives back its place in the list.
    pub fn add(&mut self, name: Option<&str>, view: SavedView) -> Result<usize, String> {
        if self.shots.len() >= MOST_SHOTS {
            return Err(format!("A scene keeps {MOST_SHOTS} shots at most. Delete one first."));
        }
        if !sound(&view) {
            return Err("That view's numbers make no sense, so it was not saved.".into());
        }
        let name = name.map(tidy).filter(|name| !name.is_empty()).unwrap_or_else(|| self.free_name());
        self.shots.push(Shot { name, view });
        Ok(self.shots.len() - 1)
    }

    /// Calls shot `at` `name`, tidied. An empty name is refused.
    pub fn rename(&mut self, at: usize, name: &str) -> Result<(), String> {
        let name = tidy(name);
        if name.is_empty() {
            return Err("A shot needs a name.".into());
        }
        match self.shots.get_mut(at) {
            Some(shot) => {
                shot.name = name;
                Ok(())
            }
            None => Err("There is no such shot.".into()),
        }
    }

    /// The shot `word` names: by its name (capitals aside), or by its number
    /// in the list, counted from 1.
    pub fn find(&self, word: &str) -> Option<usize> {
        let word = word.trim();
        let by_name = self.shots.iter().position(|shot| shot.name.eq_ignore_ascii_case(word));
        by_name.or_else(|| word.parse::<usize>().ok().filter(|n| (1..=self.shots.len()).contains(n)).map(|n| n - 1))
    }

    /// The path a camera move takes, with two shots or more.
    pub fn route(&self) -> Option<Route> {
        let views: Vec<SavedView> = self.shots.iter().map(|shot| shot.view).collect();
        Route::through(&views, self.travel.round_trip)
    }

    /// When the camera is where along that path.
    pub fn timing(&self) -> Option<Timing> {
        self.route().map(|route| Timing::of(&route, self.travel))
    }
}

// ---- the path

/// Signed shortest difference between two angles in degrees.
fn delta_angle(from: f32, to: f32) -> f32 {
    let d = (to - from).rem_euclid(360.0);
    if d > 180.0 { d - 360.0 } else { d }
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A shot as the path goes through it. `size` is the natural logarithm of
/// the distance times the tangent of half the angle of view: how much of
/// the scene the picture takes in at the pivot.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    yaw: f32,
    pitch: f32,
    pivot: Vec3,
    size: f32,
    fov_y: f32,
}

impl Key {
    fn of(view: &SavedView) -> Key {
        let spread = (view.fov_y.to_radians() * 0.5).tan().max(1e-6);
        Key {
            yaw: view.yaw,
            pitch: view.pitch,
            pivot: Vec3::from_array(view.pivot),
            size: (view.distance.max(1e-6) * spread).ln(),
            fov_y: view.fov_y,
        }
    }

    fn view(&self, ortho: bool) -> SavedView {
        let fov_y = self.fov_y.clamp(*FOV_RANGE.start(), *FOV_RANGE.end());
        let spread = (fov_y.to_radians() * 0.5).tan();
        SavedView {
            yaw: self.yaw,
            pitch: self.pitch.clamp(-89.0, 89.0),
            distance: (self.size.exp() / spread).max(1e-5),
            pivot: self.pivot.to_array(),
            ortho,
            fov_y,
        }
    }

    /// The point `t` of the way from `k[1]` to `k[2]` on the Catmull-Rom
    /// spline through the four.
    fn between(k: [Key; 4], t: f32) -> Key {
        let (t2, t3) = (t * t, t * t * t);
        let w = [-t + 2.0 * t2 - t3, 2.0 - 5.0 * t2 + 3.0 * t3, t + 4.0 * t2 - 3.0 * t3, -t2 + t3].map(|w| w * 0.5);
        let mix = |of: fn(&Key) -> f32| (0..4).map(|i| of(&k[i]) * w[i]).sum::<f32>();
        Key {
            yaw: mix(|k| k.yaw),
            pitch: mix(|k| k.pitch),
            pivot: (0..4).map(|i| k[i].pivot * w[i]).sum(),
            size: mix(|k| k.size),
            fov_y: mix(|k| k.fov_y),
        }
    }
}

/// The path of a camera move: through each shot in turn, and for a round
/// trip back to the first.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    keys: Vec<Key>,
    closed: bool,
    ortho: bool,
    /// Degrees the yaw gains over one round of a closed route: a whole
    /// number of turns, so the view at the end is the view at the start.
    turn: f32,
}

impl Route {
    /// The route through `views` in order; `closed` carries on from the
    /// last to the first. `None` with fewer than two. The whole move is
    /// orthographic or not as its first shot is: there is no half-way.
    pub fn through(views: &[SavedView], closed: bool) -> Option<Route> {
        if views.len() < 2 {
            return None;
        }
        let mut keys: Vec<Key> = views.iter().map(Key::of).collect();
        // Each turn goes the short way round from the shot before.
        for at in 1..keys.len() {
            keys[at].yaw = keys[at - 1].yaw + delta_angle(keys[at - 1].yaw, keys[at].yaw);
        }
        let (first, last) = (keys[0].yaw, keys[keys.len() - 1].yaw);
        let turn = if closed { last + delta_angle(last, first) - first } else { 0.0 };
        Some(Route { keys, closed, ortho: views[0].ortho, turn })
    }

    /// The same route seen orthographically, or not.
    pub fn with_ortho(mut self, ortho: bool) -> Route {
        self.ortho = ortho;
        self
    }

    /// How many times the camera goes from one shot to the next.
    pub fn legs(&self) -> u32 {
        (if self.closed { self.keys.len() } else { self.keys.len() - 1 }) as u32
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    /// The shot at place `at`, counted on past either end: round again for
    /// a closed route, the end shot itself for an open one.
    fn key(&self, at: isize) -> Key {
        let count = self.keys.len() as isize;
        if self.closed {
            let mut key = self.keys[at.rem_euclid(count) as usize];
            key.yaw += self.turn * at.div_euclid(count) as f32;
            key
        } else {
            self.keys[at.clamp(0, count - 1) as usize]
        }
    }

    /// The view `along` legs into the route: 0 is the first shot, 1 the
    /// second, 1.5 half-way from the second to the third.
    pub fn at(&self, along: f32) -> SavedView {
        let legs = self.legs();
        let along = if along.is_finite() { along.clamp(0.0, legs as f32) } else { 0.0 };
        let leg = (along.floor() as isize).clamp(0, legs as isize - 1);
        let keys = [self.key(leg - 1), self.key(leg), self.key(leg + 1), self.key(leg + 2)];
        Key::between(keys, along - leg as f32).view(self.ortho)
    }
}

/// When the camera is where on a route.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    pub legs: u32,
    /// Seconds a leg takes, and seconds rested at each shot.
    pub leg: f32,
    pub pause: f32,
    pub closed: bool,
}

impl Timing {
    pub fn of(route: &Route, travel: Travel) -> Timing {
        let travel = travel.in_range();
        Timing { legs: route.legs(), leg: travel.seconds, pause: travel.pause, closed: route.closed() }
    }

    /// Rests in the whole move: one at each shot, and for a round trip the
    /// first shot's once only (the move ends as it arrives back there).
    fn rests(&self) -> u32 {
        match (self.pause > 0.0, self.closed) {
            (false, _) => 0,
            (true, true) => self.legs,
            (true, false) => self.legs + 1,
        }
    }

    /// How long the whole move takes.
    pub fn seconds(&self) -> f32 {
        self.legs as f32 * self.leg + self.rests() as f32 * self.pause
    }

    /// How far along the route the camera is `time` seconds in, in legs.
    ///
    /// With a rest at each shot, every leg starts and stops gently. Without
    /// one the camera flows through the middle shots at a steady pace; a
    /// move that is not a round trip eases away from the first shot and
    /// into the last, and a round trip keeps its pace throughout, so the
    /// video plays round and round without a hitch.
    pub fn along(&self, time: f32) -> f32 {
        let total = self.seconds();
        let legs = self.legs as f32;
        if !(total > 0.0) || !time.is_finite() {
            return 0.0;
        }
        let time = time.clamp(0.0, total);
        if self.pause > 0.0 {
            let stage = self.pause + self.leg;
            let leg = (time / stage).floor().min(legs);
            let into = time - leg * stage;
            return (leg + smoothstep((into - self.pause) / self.leg)).min(legs);
        }
        if self.closed {
            return time / self.leg;
        }
        // Speed rises evenly over `ramp` seconds, holds, and falls the same way.
        let ramp = (self.leg * 0.5).min(1.0).min(total * 0.5);
        let top = 1.0 / (total - ramp);
        let done = if time < ramp {
            top * time * time / (2.0 * ramp)
        } else if time <= total - ramp {
            top * (time - ramp * 0.5)
        } else {
            1.0 - top * (total - time) * (total - time) / (2.0 * ramp)
        };
        done.clamp(0.0, 1.0) * legs
    }

    /// Pictures in a recording at `fps`. A round trip leaves out the one
    /// that would be the first again, as a 360 loop does; any other move
    /// has its first picture on the first shot and its last on the last.
    pub fn frames(&self, fps: u32) -> u32 {
        let whole = (self.seconds() * fps.max(1) as f32).round().max(1.0) as u32;
        if self.closed { whole.max(2) } else { whole + 1 }
    }

    /// The time of picture `frame` of `total`.
    pub fn frame_time(&self, frame: u32, total: u32) -> f32 {
        let steps = if self.closed { total } else { total.saturating_sub(1) };
        self.seconds() * frame.min(steps) as f32 / steps.max(1) as f32
    }
}

// ---- in the app

/// The view travelling by itself: to a shot that was picked, or along the
/// whole move for Play.
pub struct Playing {
    route: Route,
    timing: Timing,
    time: f32,
    /// The view this last put in place. Anything else found there means
    /// someone moved the view by hand, and it is theirs again.
    set: Option<SavedView>,
    /// Where to end up exactly, when that is not simply the route's end.
    finish: Option<SavedView>,
    /// The whole move, for Play, rather than a hop to one shot.
    pub whole: bool,
}

/// Render All Shots under way.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendering {
    pub done: u32,
    pub total: u32,
    /// The shot being rendered now.
    pub name: String,
}

/// What the cards' buttons ask the app to do; it picks these up each frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    RenderAll,
    CancelRender,
    Record,
    CancelRecord,
}

/// How an agent waiting on Render All Shots is answered (app/bridge/shots.rs).
pub type Answer = Box<dyn FnOnce(Result<String, String>) + Send>;

/// The cards' own state. The shots themselves are the scene's (`Scene::shots`).
#[derive(Default)]
pub struct Shots {
    /// The shot the list has picked.
    pub selected: Option<usize>,
    pub playing: Option<Playing>,
    pub request: Option<Request>,
    pub rendering: Option<Rendering>,
    /// One line for the Shots card: what the last thing done came to.
    pub status: String,
    pub status_ok: bool,
    /// The same for the Camera Move card.
    pub travel_status: String,
    pub travel_status_ok: bool,
    /// The shot Delete last took away, and where it was, for Put It Back.
    pub deleted: Option<(usize, Shot)>,
    /// The Shots card was open this frame: the view shows the frame of the
    /// picture a render would be (`still::frame_guide`).
    pub card_open: bool,
    /// The Camera Move card was open this frame: the view shows the frame
    /// of the picture a recording would be.
    pub travel_open: bool,
    /// Of the cards that show a frame over the view, the Camera Move card
    /// is the one the pointer was on last.
    pub travel_last: bool,
    /// For visual checks: keep the cards open and scrolled into view.
    pub pinned: bool,
    pub travel_pinned: bool,
    /// An agent waiting to hear how Render All Shots ended, and since when.
    pub answer: Option<Answer>,
    pub asked: Option<std::time::Instant>,
}

impl Shots {
    /// Another scene has taken this one's place: nothing picked, nothing
    /// to put back, no move under way.
    pub fn reset(&mut self) {
        self.selected = None;
        self.playing = None;
        self.deleted = None;
        self.status.clear();
        self.travel_status.clear();
    }

    fn say(&mut self, text: impl Into<String>, ok: bool) {
        (self.status, self.status_ok) = (text.into(), ok);
    }
}

/// Saves the view as it is as a new shot, picked in the list. `name` is
/// what to call it; without one it is the next "Shot N".
pub fn save_view(doc: &mut Doc, name: Option<&str>) -> Result<usize, String> {
    let view = doc.camera.saved_view();
    let at = doc.scene.shots.add(name, view)?;
    doc.shots.selected = Some(at);
    doc.shots.deleted = None;
    Ok(at)
}

/// Sends the view to shot `at`: over a moment with `glide`, or at once.
pub fn go_to(doc: &mut Doc, at: usize, glide: bool) -> bool {
    let Some(shot) = doc.scene.shots.shots.get(at) else { return false };
    let target = shot.view;
    doc.shots.selected = Some(at);
    doc.turntable.spin.halt();
    let now = doc.camera.saved_view();
    let route = if glide && now != target { Route::through(&[now, target], false) } else { None };
    match route {
        Some(route) => {
            let route = route.with_ortho(target.ortho);
            let timing = Timing { legs: 1, leg: GO_SECONDS, pause: 0.0, closed: false };
            doc.shots.playing = Some(Playing { route, timing, time: 0.0, set: None, finish: Some(target), whole: false });
        }
        None => {
            doc.shots.playing = None;
            doc.camera.restore_view(&target);
        }
    }
    true
}

/// Starts the whole move in the view, at its real speed.
pub fn play(doc: &mut Doc) -> Result<(), String> {
    let (Some(route), Some(timing)) = (doc.scene.shots.route(), doc.scene.shots.timing()) else {
        return Err("A camera move needs two shots or more. Save some on the Shots card first.".into());
    };
    doc.turntable.spin.halt();
    doc.shots.playing = Some(Playing { route, timing, time: 0.0, set: None, finish: None, whole: true });
    Ok(())
}

/// Each frame: moves the view along whatever is playing. Gives back whether
/// it moved, so the app knows to draw again.
pub fn step(doc: &mut Doc, dt: f32) -> bool {
    let Some(playing) = &mut doc.shots.playing else { return false };
    // Moved by hand meanwhile (an orbit, a zoom, another view chosen).
    if playing.set.is_some_and(|set| doc.camera.saved_view() != set) {
        doc.shots.playing = None;
        return false;
    }
    // The first frame shows the start; time runs from there.
    if playing.set.is_some() {
        playing.time += dt.max(0.0);
    }
    let total = playing.timing.seconds();
    let over = playing.time >= total;
    let view = match (over, playing.finish) {
        (true, Some(finish)) => finish,
        _ => playing.route.at(playing.timing.along(playing.time)),
    };
    doc.camera.restore_view(&view);
    playing.set = Some(doc.camera.saved_view());
    if over {
        doc.shots.playing = None;
    }
    true
}

/// A shot's name as part of a file's name.
pub fn file_part(name: &str) -> String {
    let cleaned: String =
        name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let cleaned = cleaned.trim_matches(|c| c == ' ' || c == '.');
    if cleaned.is_empty() { "Shot".to_owned() } else { cleaned.to_owned() }
}

/// "3.5 s", "1 min 20 s".
pub fn clock(seconds: f32) -> String {
    if seconds < 60.0 {
        format!("{seconds:.1} s")
    } else {
        let whole = seconds.round() as u32;
        format!("{} min {} s", whole / 60, whole % 60)
    }
}

// ---- the cards

/// The Shots card of the File panel: the list, the picked shot's buttons,
/// and Render All Shots.
pub fn card(ui: &mut egui::Ui, doc: &mut Doc) {
    let tips = doc.opts.tooltips;
    let tip = |r: egui::Response, text: &str| theme::tip(r, tips, text);
    let count = doc.scene.shots.shots.len();
    let summary = match (&doc.shots.rendering, count) {
        (Some(_), _) => "Rendering".to_owned(),
        (None, 0) => String::new(),
        (None, 1) => "1 shot".to_owned(),
        (None, n) => format!("{n} shots"),
    };
    if doc.shots.pinned {
        theme::open_category(ui, "Shots");
        ui.scroll_to_cursor_animation(Some(egui::Align::TOP), egui::style::ScrollAnimation::none());
    }
    theme::category(ui, "Shots", TINT, &summary, false, |ui| {
        doc.shots.card_open = true;
        let busy = doc.shots.rendering.is_some() || doc.turntable.recording.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            let style = ButtonStyle { active: Some(ACCENT()), ..Default::default() };
            let save = theme::button(ui, ui.available_width(), "Save This View", style);
            if tip(save, "Remembers the view as it is now as a shot: where the camera is, how close, and its lens. Shots are saved with the scene, so you can come back to the same angle, render it again after more sculpting, or send the camera from one shot to the next (the Camera Move card).").clicked() {
                match save_view(doc, None) {
                    Ok(at) => {
                        let name = doc.scene.shots.shots[at].name.clone();
                        doc.shots.say(format!("Saved {name}."), true);
                    }
                    Err(why) => doc.shots.say(why, false),
                }
            }
            if doc.scene.shots.shots.is_empty() {
                theme::hint(ui, "No shots yet. Turn the view to an angle you like and press Save This View.");
            } else {
                rows(ui, doc, tips);
                picked(ui, doc, tips);
            }
            if doc.shots.deleted.is_some() {
                let back = theme::button(ui, ui.available_width(), "Put It Back", ButtonStyle::default());
                if tip(back, "Brings back the shot that was just deleted, where it was in the list.").clicked() {
                    if let Some((at, shot)) = doc.shots.deleted.take() {
                        let shots = &mut doc.scene.shots.shots;
                        let at = at.min(shots.len());
                        let name = shot.name.clone();
                        shots.insert(at, shot);
                        doc.shots.selected = Some(at);
                        doc.shots.say(format!("{name} is back."), true);
                    }
                }
            }
        });

        let count = doc.scene.shots.shots.len();
        if count > 0 {
            theme::heading(ui, "Render");
            let (width, height) = doc.still.size();
            let pictures = if count == 1 { "1 picture".to_owned() } else { format!("{count} pictures") };
            theme::hint(ui, &format!("{pictures}, {width} x {height} each, as the Render Picture card is set, saved to Pictures\\Sculpt"));
            let rendering = doc.shots.rendering.clone();
            let (label, style) = match rendering {
                Some(_) => ("Cancel", ButtonStyle { active: Some(theme::SUB), ..Default::default() }),
                None => ("Render All Shots", ButtonStyle { active: Some(ACCENT()), ..Default::default() }),
            };
            let idle = rendering.is_some() || (doc.still.progress.is_none() && doc.turntable.recording.is_none());
            let render = ui.add_enabled_ui(idle, |ui| theme::button(ui, ui.available_width(), label, style)).inner;
            if tip(render, "Renders every shot in the list, one after another, as the Render Picture card is set (its shape, size, samples and lighting), each to its own PNG named after the shot. The view goes to each shot as it is rendered and comes back when they are done.").clicked() {
                doc.shots.request = Some(if rendering.is_some() { Request::CancelRender } else { Request::RenderAll });
            }
            if let Some(r) = rendering {
                let samples = doc.still.progress.map(|p| format!("   {} / {} samples", p.samples, p.total)).unwrap_or_default();
                theme::line(ui, &format!("Rendering {} of {}: {}{samples}", r.done + 1, r.total, r.name), theme::HINT());
            }
        }
        if doc.shots.rendering.is_none() && !doc.shots.status.is_empty() {
            let color = if doc.shots.status_ok { theme::OK } else { theme::ERROR };
            theme::line(ui, &doc.shots.status, color);
        }
        // The frame over the view is the pictures' again (`still::frame_guide`).
        if ui.rect_contains_pointer(ui.min_rect()) {
            doc.shots.travel_last = false;
        }
    });
}

/// The list: a row for each shot, numbered in the order a camera move
/// visits them. A tap picks the shot and sends the view there.
fn rows(ui: &mut egui::Ui, doc: &mut Doc, tips: bool) {
    let selected = doc.shots.selected;
    let mut pick = None;
    for (at, shot) in doc.scene.shots.shots.iter().enumerate() {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        if response.clicked() {
            pick = Some(at);
        }
        let response = theme::tip(response, tips, "Go to this shot. The buttons below rename it, set it to the view as it is now, move it in the list or delete it.");
        if !ui.is_rect_visible(rect) {
            continue;
        }
        let picked = selected == Some(at);
        let p = ui.painter();
        p.rect_filled(rect, 5.0, if picked { ACCENT() } else { theme::CONTROL() });
        if response.hovered() {
            p.rect_filled(rect, 5.0, Color32::from_white_alpha(20));
        }
        let ink = if picked { Color32::WHITE } else { theme::TEXT() };
        let number = pos2(rect.left() + 16.0, rect.center().y);
        p.text(number, Align2::CENTER_CENTER, (at + 1).to_string(), theme::bold(11.5), ink.gamma_multiply(0.7));
        let lens = format!("{:.0} mm", crate::camera::lens_mm(shot.view.fov_y));
        let lens = if shot.view.ortho { "ortho".to_owned() } else { lens };
        let right = pos2(rect.right() - 10.0, rect.center().y);
        let lens = p.text(right, Align2::RIGHT_CENTER, lens, theme::font(11.0), ink.gamma_multiply(0.6));
        let clip = Rect::from_min_max(rect.min, pos2(lens.left() - 6.0, rect.bottom()));
        let text = pos2(rect.left() + 32.0, rect.center().y);
        p.with_clip_rect(clip.intersect(p.clip_rect())).text(text, Align2::LEFT_CENTER, &shot.name, theme::font(12.0), ink);
    }
    if let Some(at) = pick {
        go_to(doc, at, true);
    }
}

/// The picked shot's name and buttons.
fn picked(ui: &mut egui::Ui, doc: &mut Doc, tips: bool) {
    let tip = |r: egui::Response, text: &str| theme::tip(r, tips, text);
    let count = doc.scene.shots.shots.len();
    let Some(at) = doc.shots.selected.filter(|&at| at < count) else {
        theme::hint(ui, "Tap a shot to go to it.");
        return;
    };
    let mut name = doc.scene.shots.shots[at].name.clone();
    let field = theme::labelled_field(ui, "Name", &mut name);
    if field.changed() {
        doc.scene.shots.shots[at].name = name.chars().filter(|c| !c.is_control()).take(LONGEST_NAME).collect();
    }
    if field.lost_focus() {
        let name = tidy(&doc.scene.shots.shots[at].name);
        doc.scene.shots.shots[at].name = if name.is_empty() { doc.scene.shots.free_name() } else { name };
    }
    ui.horizontal(|ui| {
        let w = theme::row_width(ui, 2, 6.0);
        let update = theme::button(ui, w, "Set to This View", ButtonStyle::default());
        if tip(update, "Makes this shot the view as it is now, keeping its name and its place in the list.").clicked() {
            let view = doc.camera.saved_view();
            let shot = &mut doc.scene.shots.shots[at];
            shot.view = view;
            let name = shot.name.clone();
            doc.shots.say(format!("{name} is this view now."), true);
        }
        let delete = theme::button(ui, w, "Delete", ButtonStyle::default());
        if tip(delete, "Takes this shot off the list. Put It Back brings it back if that was a slip.").clicked() {
            let shot = doc.scene.shots.shots.remove(at);
            doc.shots.say(format!("Deleted {}.", shot.name), true);
            doc.shots.deleted = Some((at, shot));
            doc.shots.selected = None;
            doc.shots.playing = None;
        }
    });
    // Deleted just now: nothing more to draw for it.
    if doc.shots.selected != Some(at) {
        return;
    }
    ui.horizontal(|ui| {
        let w = theme::row_width(ui, 2, 6.0);
        let up = ui.add_enabled_ui(at > 0, |ui| theme::button(ui, w, "Move Up", ButtonStyle::default())).inner;
        if tip(up, "Earlier in the list. A camera move visits the shots in the order they are listed.").clicked() {
            doc.scene.shots.shots.swap(at, at - 1);
            doc.shots.selected = Some(at - 1);
        }
        let down = ui.add_enabled_ui(at + 1 < count, |ui| theme::button(ui, w, "Move Down", ButtonStyle::default())).inner;
        if tip(down, "Later in the list. A camera move visits the shots in the order they are listed.").clicked() {
            doc.scene.shots.shots.swap(at, at + 1);
            doc.shots.selected = Some(at + 1);
        }
    });
}

/// The Camera Move card: how the camera travels through the shots, Play,
/// and recording it.
pub fn travel_card(ui: &mut egui::Ui, doc: &mut Doc) {
    let tips = doc.opts.tooltips;
    let tip = |r: egui::Response, text: &str| theme::tip(r, tips, text);
    let timing = doc.scene.shots.timing();
    let recording = doc.turntable.recording.filter(|p| p.travel);
    let playing = doc.shots.playing.as_ref().is_some_and(|p| p.whole);
    let summary = match (recording, playing, timing) {
        (Some(_), _, _) => "Recording".to_owned(),
        (None, true, _) => "Playing".to_owned(),
        (None, false, Some(timing)) => clock(timing.seconds()),
        (None, false, None) => String::new(),
    };
    if doc.shots.travel_pinned {
        theme::open_category(ui, "Camera Move");
        ui.scroll_to_cursor_animation(Some(egui::Align::TOP), egui::style::ScrollAnimation::none());
    }
    theme::category(ui, "Camera Move", TRAVEL_TINT, &summary, false, |ui| {
        let Some(timing) = timing else {
            theme::hint(ui, "The camera travels from one shot to the next: a pan, a push in, a move round the model. Save two shots or more on the Shots card to set one up.");
            return;
        };
        doc.shots.travel_open = true;
        let busy = doc.turntable.recording.is_some() || doc.shots.rendering.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            let travel = &mut doc.scene.shots.travel;
            let seconds = theme::slider(ui, "Seconds Between Shots", &mut travel.seconds, LEG_SECONDS, |v| format!("{v:.1} s"));
            if tip(seconds, "How long the camera takes from each shot to the next. Longer is a slower, calmer move.").changed() {
                travel.seconds = (travel.seconds * 2.0).round() / 2.0;
            }
            let pause = theme::slider(ui, "Pause at Each Shot", &mut travel.pause, PAUSE_SECONDS, |v| {
                if v <= 0.0 { "None".to_owned() } else { format!("{v:.1} s") }
            });
            if tip(pause, "How long the camera rests at each shot before moving on. None flows straight through the shots in between.").changed() {
                travel.pause = (travel.pause * 2.0).round() / 2.0;
            }
            tip(
                theme::checkbox(ui, &mut travel.round_trip, "Return to the First Shot", ACCENT()),
                "After the last shot the camera carries on to the first again, so the video ends where it began and can play round and round.",
            );
            let style = ButtonStyle { active: playing.then_some(ACCENT()), ..Default::default() };
            let button = theme::button(ui, ui.available_width(), if playing { "Stop" } else { "Play" }, style);
            if tip(button, "Shows the move in the view, at its real speed. Moving the view by hand stops it.").clicked() {
                if playing {
                    doc.shots.playing = None;
                } else if let Err(why) = play(doc) {
                    (doc.shots.travel_status, doc.shots.travel_status_ok) = (why, false);
                }
            }

            theme::heading(ui, "Recording");
            let (rays, matcap) = (doc.still.rays, doc.opts.matcap_on);
            crate::turntable::loop_rows(ui, &mut doc.turntable.settings, rays, matcap, tips);
        });
        let s = doc.turntable.settings;
        let output = match s.loop_output() {
            LoopFormat::Video => "MP4 video",
            LoopFormat::Pictures => "PNG pictures",
        };
        let traced = if doc.still.rays && s.path_traced && !doc.opts.matcap_on { ", path traced" } else { "" };
        let frames = timing.frames(s.loop_fps);
        theme::hint(ui, &format!("{} x {}, {}, {frames} frames, {output}{traced}", s.loop_width, s.loop_height, clock(timing.seconds())));

        let (label, style) = match recording {
            Some(_) => ("Cancel Recording", ButtonStyle { active: Some(theme::SUB), badge: "Esc", ..Default::default() }),
            None => ("Record Camera Move", ButtonStyle { active: Some(ACCENT()), ..Default::default() }),
        };
        let free = recording.is_some() || !busy;
        let record = ui.add_enabled_ui(free, |ui| theme::button(ui, ui.available_width(), label, style)).inner;
        if tip(record, "Saves the move as an MP4 video or numbered PNG pictures, as chosen above, starting on the first shot and ending on the last. The picture shows the middle of the view in the shape chosen: the view dims outside it while this card is open. The panels hide while it records. Esc cancels.").clicked() {
            doc.shots.request = Some(if recording.is_some() { Request::CancelRecord } else { Request::Record });
        }
        if let Some(p) = recording {
            let left = p.left.map(|s| format!("   {}", crate::turntable::left_words(s))).unwrap_or_default();
            theme::line(ui, &format!("Recording {} / {}{left}", p.written, p.total), theme::HINT());
        } else if !doc.shots.travel_status.is_empty() {
            let color = if doc.shots.travel_status_ok { theme::OK } else { theme::ERROR };
            theme::line(ui, &doc.shots.travel_status, color);
        }
        // The frame over the view is the recording's (`still::frame_guide`).
        if ui.rect_contains_pointer(ui.min_rect()) {
            doc.shots.travel_last = true;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(yaw: f32, pitch: f32, distance: f32, fov_y: f32) -> SavedView {
        SavedView { yaw, pitch, distance, pivot: [0.0, 0.5, 0.0], ortho: false, fov_y }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    /// The two views show the same thing: the same turn (whole turns
    /// aside), the same place, the same lens.
    fn same(a: &SavedView, b: &SavedView) -> bool {
        close(delta_angle(a.yaw, b.yaw), 0.0)
            && close(a.pitch, b.pitch)
            && (a.distance / b.distance - 1.0).abs() < 1e-3
            && close(a.fov_y, b.fov_y)
            && (0..3).all(|i| close(a.pivot[i], b.pivot[i]))
    }

    #[test]
    fn a_route_passes_through_each_shot() {
        let shots = [view(10.0, 5.0, 3.0, 60.0), view(80.0, 30.0, 2.0, 30.0), view(-40.0, -10.0, 5.0, 45.0)];
        let route = Route::through(&shots, false).unwrap();
        assert_eq!(route.legs(), 2);
        for (at, shot) in shots.iter().enumerate() {
            assert!(same(&route.at(at as f32), shot), "shot {at}: {:?}", route.at(at as f32));
        }
        // Past either end is the end.
        assert!(same(&route.at(-1.0), &shots[0]));
        assert!(same(&route.at(9.0), &shots[2]));
        assert!(same(&route.at(f32::NAN), &shots[0]));
        assert!(Route::through(&shots[..1], false).is_none());
        assert!(Route::through(&[], true).is_none());
    }

    #[test]
    fn the_camera_turns_the_short_way_round() {
        // From 170 to -170 is twenty degrees through the back, not 340 through the front.
        let route = Route::through(&[view(170.0, 0.0, 3.0, 60.0), view(-170.0, 0.0, 3.0, 60.0)], false).unwrap();
        let half = route.at(0.5);
        assert!(close(delta_angle(half.yaw, 180.0), 0.0), "half-way is at {}", half.yaw);
        for step in 0..=20 {
            let yaw = route.at(step as f32 / 20.0).yaw;
            assert!(delta_angle(180.0, yaw).abs() <= 10.001, "{yaw} is off the short way");
        }
    }

    #[test]
    fn the_model_changes_size_evenly_when_the_lens_changes() {
        // The same framing with a wide lens close up and a long lens far off:
        // the model stays the size it is all the way.
        let wide = view(0.0, 0.0, 2.0, 60.0);
        let spread = |v: &SavedView| v.distance * (v.fov_y.to_radians() * 0.5).tan();
        let far = SavedView { fov_y: 20.0, distance: spread(&wide) / (10f32.to_radians()).tan(), ..wide };
        let route = Route::through(&[wide, far], false).unwrap();
        for step in 0..=10 {
            let at = route.at(step as f32 / 10.0);
            assert!((spread(&at) / spread(&wide) - 1.0).abs() < 1e-3, "size changed at step {step}");
            assert!(at.fov_y <= 60.001 && at.fov_y >= 19.999);
        }
    }

    #[test]
    fn a_round_trip_ends_where_it_began() {
        let shots = [view(0.0, 10.0, 3.0, 50.0), view(120.0, 20.0, 2.5, 50.0), view(240.0, 0.0, 3.5, 50.0)];
        let route = Route::through(&shots, true).unwrap();
        assert_eq!(route.legs(), 3);
        assert!(same(&route.at(3.0), &shots[0]));
        // Three shots a third of a turn apart go once round, not there and back.
        assert!(close((route.at(3.0).yaw - route.at(0.0).yaw).abs(), 360.0));
        // And the pace across the join is that of any other step: a loop.
        let timing = Timing::of(&route, Travel { seconds: 2.0, pause: 0.0, round_trip: true });
        let frames = timing.frames(30);
        assert_eq!(frames, 180);
        let yaw = |frame: u32| route.at(timing.along(timing.frame_time(frame, frames))).yaw;
        let (first, second, last) = (yaw(0), yaw(1), yaw(frames - 1));
        assert!(close(delta_angle(last, first), second - first), "{last} to {first} is not a step of {}", second - first);
    }

    #[test]
    fn a_move_starts_on_the_first_shot_and_ends_on_the_last() {
        let shots = [view(0.0, 0.0, 3.0, 50.0), view(60.0, 20.0, 2.0, 50.0), view(90.0, 0.0, 4.0, 50.0)];
        for pause in [0.0, 1.5] {
            let travel = Travel { seconds: 3.0, pause, round_trip: false };
            let route = Route::through(&shots, false).unwrap();
            let timing = Timing::of(&route, travel);
            assert!(close(timing.seconds(), 6.0 + 3.0 * pause));
            let frames = timing.frames(24);
            assert_eq!(frames, ((6.0 + 3.0 * pause) * 24.0) as u32 + 1);
            let at = |frame: u32| route.at(timing.along(timing.frame_time(frame, frames)));
            assert!(same(&at(0), &shots[0]));
            assert!(same(&at(frames - 1), &shots[2]));
            // It never goes backwards, and never jumps.
            let mut before = 0.0;
            for frame in 0..frames {
                let along = timing.along(timing.frame_time(frame, frames));
                assert!(along >= before - 1e-5, "frame {frame} went back");
                assert!(along - before < 0.05, "frame {frame} jumped {}", along - before);
                before = along;
            }
            assert!(close(before, 2.0));
        }
    }

    #[test]
    fn a_pause_holds_the_camera_on_each_shot() {
        let timing = Timing { legs: 2, leg: 2.0, pause: 1.0, closed: false };
        assert!(close(timing.seconds(), 7.0));
        // Resting on the first shot, half-way along the first leg, resting on the second, at the end.
        for (time, along) in [(0.0, 0.0), (0.9, 0.0), (2.0, 0.5), (3.0, 1.0), (3.9, 1.0), (6.0, 2.0), (7.0, 2.0)] {
            assert!(close(timing.along(time), along), "at {time} s: {} not {along}", timing.along(time));
        }
        // A round trip rests once at each shot, the first included.
        let round = Timing { legs: 3, leg: 2.0, pause: 1.0, closed: true };
        assert!(close(round.seconds(), 9.0));
        assert!(close(round.along(9.0), 3.0));
    }

    #[test]
    fn shots_are_named_found_and_kept() {
        let mut set = Set::default();
        assert_eq!(set.add(None, view(0.0, 0.0, 3.0, 50.0)), Ok(0));
        assert_eq!(set.add(Some("  Front\tview  "), view(10.0, 0.0, 3.0, 50.0)), Ok(1));
        assert_eq!(set.add(None, view(20.0, 0.0, 3.0, 50.0)), Ok(2));
        let names: Vec<&str> = set.shots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Shot 1", "Front view", "Shot 2"]);
        assert_eq!(set.find("front VIEW"), Some(1));
        assert_eq!(set.find("3"), Some(2));
        assert_eq!(set.find("4"), None);
        assert_eq!(set.find("Back"), None);
        // A view that makes no sense is not taken.
        assert!(set.add(None, view(0.0, 0.0, f32::NAN, 50.0)).is_err());
        assert_eq!(set.shots.len(), 3);

        // Through a file and back.
        let mut details = Details::default();
        set.travel = Travel { seconds: 6.5, pause: 1.0, round_trip: true };
        set.keep(&mut details);
        assert_eq!(Set::restored(&details), set);
        // A scene without shots keeps nothing, and a file without any gives none.
        let mut empty = Details::default();
        Set::default().keep(&mut empty);
        assert!(empty.get::<Set>(io::slot::SHOTS).is_none());
        assert_eq!(Set::restored(&empty), Set::default());
    }

    #[test]
    fn a_damaged_file_s_shots_are_made_safe() {
        let mut set = Set::default();
        set.shots = vec![
            Shot { name: String::new(), view: view(0.0, 0.0, 3.0, 50.0) },
            Shot { name: "Broken".into(), view: view(0.0, 0.0, -1.0, 50.0) },
            Shot { name: "x".repeat(200), view: view(0.0, 0.0, 3.0, 50.0) },
        ];
        set.travel = Travel { seconds: 999.0, pause: -3.0, round_trip: false };
        let mut details = Details::default();
        details.set(io::slot::SHOTS, &set);
        let back = Set::restored(&details);
        assert_eq!(back.shots.len(), 2);
        assert_eq!(back.shots[0].name, "Shot 1");
        assert_eq!(back.shots[1].name.chars().count(), LONGEST_NAME);
        assert_eq!(back.travel, Travel { seconds: 30.0, pause: 0.0, round_trip: false });
        // Numbers that are not numbers at all fall back to how a move starts.
        assert_eq!(Travel { seconds: f32::NAN, pause: f32::INFINITY, round_trip: true }.in_range(), Travel { round_trip: true, ..Travel::default() });
    }

    #[test]
    fn a_change_to_the_shots_changes_the_fingerprint() {
        let print = |set: &Set| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            set.hash_kept(&mut hasher);
            hasher.finish()
        };
        let mut set = Set::default();
        let empty = print(&set);
        set.add(None, view(0.0, 0.0, 3.0, 50.0)).unwrap();
        let one = print(&set);
        assert_ne!(one, empty);
        set.shots[0].view.yaw = 1.0;
        let turned = print(&set);
        assert_ne!(turned, one);
        set.shots[0].name = "Front".into();
        assert_ne!(print(&set), turned);
        let named = print(&set);
        set.travel.pause = 1.0;
        assert_ne!(print(&set), named);
    }

    /// One frame of the two cards, as the File panel has them, with the
    /// frame over the view worked out first as the app does. Gives back
    /// where each card was drawn.
    fn cards_frame(ctx: &egui::Context, doc: &mut Doc, events: Vec<egui::Event>) -> (Rect, Rect) {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 1600.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let mut drawn = (Rect::NOTHING, Rect::NOTHING);
        ctx.run_ui(input, |root| {
            crate::still::frame_guide(root.ctx(), doc);
            drawn.0 = root.scope(|ui| card(ui, doc)).response.rect;
            drawn.1 = root.scope(|ui| travel_card(ui, doc)).response.rect;
        })
        .drop_without_applying_deltas();
        drawn
    }

    /// The frame over the view is the pictures' while only the Shots card
    /// is open, the recording's while only the Camera Move card is, and
    /// with both open it follows the pointer from one card to the other.
    #[test]
    fn the_frame_over_the_view_follows_the_card_in_use() {
        use crate::still::guide_picture;
        let (still, recording) = ((3840, 2160), (1080, 1080));
        assert_eq!(guide_picture(false, false, false, false, still, recording), None);
        assert_eq!(guide_picture(false, true, false, false, still, recording), Some(still));
        assert_eq!(guide_picture(false, false, true, false, still, recording), Some(recording));
        assert_eq!(guide_picture(false, true, true, false, still, recording), Some(still));
        assert_eq!(guide_picture(false, true, true, true, still, recording), Some(recording));
        // A card that is shut shows no frame, whichever the pointer was on last.
        assert_eq!(guide_picture(false, true, false, true, still, recording), Some(still));
        assert_eq!(guide_picture(false, false, false, true, still, recording), None);
        // A render under way keeps its own frame up.
        assert_eq!(guide_picture(true, false, true, true, still, recording), Some(still));

        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut doc = crate::ui::overlay::tests::wheel_doc();
        (doc.shots.pinned, doc.shots.travel_pinned) = (true, true);
        // No shots: the Camera Move card has nothing to frame.
        cards_frame(&ctx, &mut doc, vec![]);
        assert!(doc.shots.card_open && !doc.shots.travel_open);
        save_view(&mut doc, Some("Front")).unwrap();
        doc.camera.yaw += 1.0;
        save_view(&mut doc, None).unwrap();
        // A frame for the cards to open and one to be laid out.
        cards_frame(&ctx, &mut doc, vec![]);
        let (shots, travel) = cards_frame(&ctx, &mut doc, vec![]);
        assert!(shots.height() > 100.0 && travel.height() > 100.0 && shots.bottom() <= travel.top() + 0.5, "{shots:?} {travel:?}");
        assert!(doc.shots.card_open && doc.shots.travel_open && !doc.shots.travel_last);

        let on = |doc: &mut Doc, card: Rect| {
            let at = pos2(card.center().x, card.bottom() - 12.0);
            cards_frame(&ctx, doc, vec![egui::Event::PointerMoved(at)]);
            cards_frame(&ctx, doc, vec![]);
            doc.shots.travel_last
        };
        assert!(on(&mut doc, travel), "the pointer is on the Camera Move card");
        // Off both cards: nothing changes.
        cards_frame(&ctx, &mut doc, vec![egui::Event::PointerMoved(pos2(150.0, 1590.0))]);
        assert!(doc.shots.travel_last);
        assert!(!on(&mut doc, shots), "the pointer is on the Shots card");
        // Each frame's flags are used up by the next: a card that is shut shows no frame.
        assert!(doc.shots.card_open && doc.shots.travel_open);
    }

    /// The buttons' own work: a tap on a row glides to the shot and ends on
    /// it exactly; Play runs the whole move and ends on the last shot; and
    /// moving the view by hand stops either.
    #[test]
    fn going_to_a_shot_and_playing_end_where_they_should() {
        let mut doc = crate::ui::overlay::tests::wheel_doc();
        let home = doc.camera.saved_view();
        doc.camera.yaw += 40.0;
        doc.camera.distance *= 1.5;
        save_view(&mut doc, Some("Side")).unwrap();
        doc.camera.pitch += 10.0;
        doc.camera.fov_y = 20.0;
        save_view(&mut doc, Some("Close")).unwrap();
        let (side, close) = (doc.scene.shots.shots[0].view, doc.scene.shots.shots[1].view);
        assert_eq!(doc.shots.selected, Some(1));

        // At once.
        assert!(go_to(&mut doc, 0, false));
        assert!(doc.camera.saved_view() == side && doc.shots.playing.is_none() && doc.shots.selected == Some(0));
        assert!(!go_to(&mut doc, 9, true), "no such shot");

        // Gliding: under way after a step, and exactly there at the end.
        doc.camera.restore_view(&home);
        assert!(go_to(&mut doc, 1, true));
        assert!(step(&mut doc, 0.016) && step(&mut doc, 0.1));
        let part_way = doc.camera.saved_view();
        assert!(part_way != home && part_way != close && doc.shots.playing.is_some());
        let mut steps = 0;
        while step(&mut doc, 0.05) {
            steps += 1;
            assert!(steps < 100, "the glide never ends");
        }
        assert!(doc.camera.saved_view() == close && doc.shots.playing.is_none());

        // Play: from the first shot to the last, in the time the move takes.
        doc.scene.shots.travel = Travel { seconds: 1.0, pause: 0.0, round_trip: false };
        play(&mut doc).unwrap();
        assert!(step(&mut doc, 0.016));
        assert!(same(&doc.camera.saved_view(), &side), "the first frame shows the first shot");
        let mut time = 0.0_f32;
        while step(&mut doc, 0.05) {
            time += 0.05;
            assert!(time < 5.0, "the move never ends");
        }
        assert!(same(&doc.camera.saved_view(), &close) && (time - 1.0).abs() < 0.11, "{time}");

        // Moved by hand part of the way: it lets go of the view.
        play(&mut doc).unwrap();
        step(&mut doc, 0.016);
        step(&mut doc, 0.3);
        doc.camera.yaw += 5.0;
        let by_hand = doc.camera.saved_view();
        assert!(!step(&mut doc, 0.05));
        assert!(doc.camera.saved_view() == by_hand && doc.shots.playing.is_none());

        // Fewer than two shots: nothing to play.
        doc.scene.shots.shots.truncate(1);
        assert!(play(&mut doc).is_err());
    }

    #[test]
    fn names_make_safe_file_names() {
        assert_eq!(file_part("Front 3/4: close?"), "Front 3_4_ close_");
        assert_eq!(file_part(" . "), "Shot");
        assert_eq!(clock(7.5), "7.5 s");
        assert_eq!(clock(80.0), "1 min 20 s");
    }
}
