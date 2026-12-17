//! Fingers on a touch screen steer the view, as they do in Nomad Sculpt,
//! while the pen keeps the brush.
//!
//! A touch display (a tablet shown through SuperDisplay, a touch laptop)
//! sends fingers and the pen alike as touch events (app/pen.rs). Windows
//! knows which is which: [`kind`] asks it as each touch lands. A pen goes on
//! to the brush as before; a finger never sculpts and comes here instead:
//!
//! - one finger dragged turns the view, about the same point a drag on the
//!   background turns it about (app/turn.rs);
//! - two fingers moved together pan, and pinched apart or together zoom,
//!   toward the place between them;
//! - a quick tap with two fingers undoes, with three redoes.
//!
//! Once two fingers have been down, lifting one does not go back to turning
//! until every finger is up: fingers rarely lift at the same moment, and a
//! pinch should never end in a twist of the view. A finger that lands on a
//! panel is the panel's (the interface takes it as a click), and so is the
//! rest of that gesture. While the pen or the mouse is at work, fingers are
//! kept track of and do nothing.

use glam::{Vec2, Vec3};
use winit::event::{Touch, TouchPhase};

use super::{Drag, Running};
use crate::doc::Action;

/// How far, in points, the fingers may wander before a touch is a drag and
/// no longer a tap.
const SLOP_POINTS: f32 = 10.0;
/// The longest a tap may last, from the first finger landing to the last
/// lifting, in seconds.
const TAP_SECONDS: f64 = 0.35;

/// What Windows says a touch is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Finger,
    Pen,
    /// Anything else, or a touch Windows no longer knows (it has lifted, or
    /// came the older WM_TOUCH way, which does not say).
    Unknown,
}

/// Asks Windows what the touch with this id is. The window's touch ids are
/// Windows' own pointer ids (winit's WM_POINTER handling), good while the
/// touch is down.
#[cfg(windows)]
pub(super) fn kind(id: u64) -> Kind {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetPointerType(pointer_id: u32, pointer_type: *mut i32) -> i32;
    }
    const PT_TOUCH: i32 = 2;
    const PT_PEN: i32 = 3;
    let Ok(id) = u32::try_from(id) else { return Kind::Unknown };
    let mut found = 0i32;
    // SAFETY: a plain query that writes one i32 through a valid pointer.
    if unsafe { GetPointerType(id, &mut found) } == 0 {
        return Kind::Unknown;
    }
    match found {
        PT_TOUCH => Kind::Finger,
        PT_PEN => Kind::Pen,
        _ => Kind::Unknown,
    }
}

/// Elsewhere the window does not say, and every touch goes to the brush as
/// it always did.
#[cfg(not(windows))]
pub(super) fn kind(_id: u64) -> Kind {
    Kind::Unknown
}

/// What the fingers come to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Gesture {
    /// One finger has begun turning the view, from here.
    TurnBegin(Vec2),
    /// And moved by so many pixels.
    Turn(Vec2),
    /// Two fingers have begun a pan and zoom, centred here.
    PinchBegin(Vec2),
    /// The place between them moved by `pan` pixels, and the gap between
    /// them was multiplied by `1 / zoom`: under 1 is nearer.
    Pinch { pan: Vec2, zoom: f32 },
    Undo,
    Redo,
    /// One finger tapped here (twice running frames the model: app/tablet.rs).
    Tap(Vec2),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    /// Fingers are down but have not yet moved far enough to be a drag.
    #[default]
    Waiting,
    Turning,
    Pinching,
    /// Two fingers were down and some have lifted: nothing more until all have.
    Finished,
}

/// The fingers on the glass and what they are doing: what the window says
/// they did in, gestures out. Knows nothing of the app, so it is tested
/// alone.
#[derive(Debug, Default)]
pub(super) struct Gestures {
    /// Each finger down, in landing order: its id, where it landed, where it is.
    down: Vec<(u64, Vec2, Vec2)>,
    phase: Phase,
    /// When the first finger of this gesture landed, in seconds.
    began: f64,
    /// The most fingers down at once in this gesture.
    most: usize,
    /// Some finger went further than the slop: not a tap.
    moved: bool,
    /// It began on a panel: the interface's, not the view's.
    on_panel: bool,
}

/// The place between the first two fingers and the gap between them.
fn pair(down: &[(u64, Vec2, Vec2)]) -> (Vec2, f32) {
    let (a, b) = (down[0].2, down[1].2);
    ((a + b) * 0.5, a.distance(b))
}

impl Gestures {
    /// Takes one event in. `now` is in seconds, `slop` in pixels, and
    /// `on_panel` whether the touch is over the interface.
    pub(super) fn feed(&mut self, id: u64, phase: TouchPhase, at: Vec2, now: f64, slop: f32, on_panel: bool) -> Vec<Gesture> {
        match phase {
            TouchPhase::Started => {
                self.land(id, at, now, on_panel);
                Vec::new()
            }
            TouchPhase::Moved => self.slide(id, at, slop),
            TouchPhase::Ended => self.lift(id, now, true),
            TouchPhase::Cancelled => self.lift(id, now, false),
        }
    }

    /// Whether any finger is down.
    pub(super) fn active(&self) -> bool {
        !self.down.is_empty()
    }

    /// Forgets every finger: the window lost focus, and no lift will come.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    fn land(&mut self, id: u64, at: Vec2, now: f64, on_panel: bool) {
        if let Some(finger) = self.down.iter_mut().find(|f| f.0 == id) {
            // Its lift went missing: it carries on where it is now.
            finger.2 = at;
            return;
        }
        if self.down.is_empty() {
            *self = Self { began: now, on_panel, ..Self::default() };
        }
        self.down.push((id, at, at));
        self.most = self.most.max(self.down.len());
    }

    fn slide(&mut self, id: u64, at: Vec2, slop: f32) -> Vec<Gesture> {
        let Some(index) = self.down.iter().position(|f| f.0 == id) else { return Vec::new() };
        let before = self.down.clone();
        self.down[index].2 = at;
        if !self.moved {
            self.moved = self.down.iter().any(|f| f.1.distance(f.2) > slop);
        }
        if !self.moved || self.on_panel {
            return Vec::new();
        }
        let mut out = Vec::new();
        match (self.down.len(), self.phase) {
            (_, Phase::Finished) => {}
            (1, Phase::Waiting) => {
                self.phase = Phase::Turning;
                out.push(Gesture::TurnBegin(at));
            }
            (1, Phase::Turning) => out.push(Gesture::Turn(at - before[index].2)),
            (1, Phase::Pinching) => self.phase = Phase::Finished,
            (_, phase) => {
                let (centre, gap) = pair(&self.down);
                if phase != Phase::Pinching {
                    self.phase = Phase::Pinching;
                    out.push(Gesture::PinchBegin(centre));
                }
                let (was_centre, was_gap) = pair(&before);
                // Fingers almost on top of each other say nothing of size.
                let zoom = if gap > 1.0 && was_gap > 1.0 { was_gap / gap } else { 1.0 };
                out.push(Gesture::Pinch { pan: centre - was_centre, zoom });
            }
        }
        out
    }

    fn lift(&mut self, id: u64, now: f64, ended: bool) -> Vec<Gesture> {
        let Some(index) = self.down.iter().position(|f| f.0 == id) else { return Vec::new() };
        let (_, _, at) = self.down.remove(index);
        if self.phase == Phase::Pinching && !self.down.is_empty() && self.down.len() < 2 {
            self.phase = Phase::Finished;
        }
        if !self.down.is_empty() {
            return Vec::new();
        }
        let tap = ended && !self.moved && !self.on_panel && now - self.began <= TAP_SECONDS;
        let most = self.most;
        self.clear();
        match most {
            1 if tap => vec![Gesture::Tap(at)],
            2 if tap => vec![Gesture::Undo],
            3 if tap => vec![Gesture::Redo],
            _ => Vec::new(),
        }
    }
}

/// How quickly the view catches up with the fingers, in seconds: the time
/// for all but a third of a move to be made. Touches through a tablet shown
/// over a cable or Wi-Fi (SuperDisplay) come in uneven bursts, and two
/// fingers' moves arrive one at a time; applied as they came, the view
/// stepped. Eased in over a frame or two, it glides.
const EASE_SECONDS: f64 = 0.035;

/// Motion the fingers have asked for that the view has not yet made.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Owed {
    turn: Vec2,
    pan: Vec2,
    /// The zoom factor's logarithm, so that parts of it add up.
    zoom: f32,
}

impl Owed {
    fn is_zero(&self) -> bool {
        self.turn == Vec2::ZERO && self.pan == Vec2::ZERO && self.zoom == 0.0
    }

    /// The share of what is owed to make in a step of `dt` seconds, taken
    /// off what is owed. Once what is left is too small to see, it is all
    /// made, so the view comes to rest exactly where the fingers left it.
    fn take(&mut self, dt: f64) -> Owed {
        let k = (1.0 - (-dt / EASE_SECONDS).exp()) as f32;
        let mut part = Owed { turn: self.turn * k, pan: self.pan * k, zoom: self.zoom * k };
        let left = Owed { turn: self.turn - part.turn, pan: self.pan - part.pan, zoom: self.zoom - part.zoom };
        if left.turn.length() < 0.05 && left.pan.length() < 0.05 && left.zoom.abs() < 1e-4 {
            part = *self;
            *self = Owed::default();
        } else {
            *self = left;
        }
        part
    }
}

/// How evenly a gesture's touches came, for the log.
#[derive(Clone, Copy, Debug, Default)]
struct Timing {
    moves: u32,
    first: f64,
    last: f64,
    longest_gap: f64,
}

/// The fingers' part of the app's input.
#[derive(Debug, Default)]
pub(super) struct Fingers {
    gestures: Gestures,
    /// The touches Windows said were fingers when they landed.
    ids: Vec<u64>,
    /// The point on the model a pinch zooms toward, found when it began.
    pinch_at: Option<Vec3>,
    owed: Owed,
    /// When the owed motion was last eased in.
    last_step: Option<f64>,
    timing: Timing,
    /// Which kinds of touch have been written to the log this session.
    logged: [bool; 3],
}

impl Fingers {
    /// Whether any finger is down.
    pub(super) fn busy(&self) -> bool {
        self.gestures.active()
    }

    /// Forgets every finger: the window lost focus.
    pub(super) fn clear(&mut self) {
        self.gestures.clear();
        self.ids.clear();
        self.pinch_at = None;
        self.owed = Owed::default();
        self.last_step = None;
        self.timing = Timing::default();
    }
}

impl Running {
    /// A touch that is a finger is taken here, and true is returned; a pen
    /// (or a touch Windows will not name) is left for the brush.
    pub(super) fn finger_touch(&mut self, touch: &Touch) -> bool {
        let id = touch.id;
        let fingers = &mut self.input.fingers;
        let known = fingers.ids.contains(&id);
        if !known {
            // The pen that has the pointer is the pen; it need not be asked.
            if self.input.pen_touch == Some(id) {
                return false;
            }
            let kind = kind(id);
            let slot = match kind {
                Kind::Finger => 0,
                Kind::Pen => 1,
                Kind::Unknown => 2,
            };
            if !fingers.logged[slot] {
                fingers.logged[slot] = true;
                log::info!("touch: Windows says a touch is {kind:?} (finger gestures need Finger)");
            }
            if kind != Kind::Finger || matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                return kind == Kind::Finger;
            }
            fingers.ids.push(id);
        }
        let at = Vec2::new(touch.location.x as f32, touch.location.y as f32);
        let ppp = self.egui_ctx.pixels_per_point();
        let on_panel = touch.phase == TouchPhase::Started && self.over_panel_at(at);
        let now = self.time();
        let fingers = &mut self.input.fingers;
        let gestures = fingers.gestures.feed(id, touch.phase, at, now, SLOP_POINTS * ppp, on_panel);
        let timing = &mut fingers.timing;
        if touch.phase == TouchPhase::Moved {
            if timing.moves == 0 {
                timing.first = now;
            } else {
                timing.longest_gap = timing.longest_gap.max(now - timing.last);
            }
            timing.moves += 1;
            timing.last = now;
        }
        if matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            fingers.ids.retain(|&f| f != id);
        }
        if !fingers.gestures.active() {
            // `pinch_at` stays for the zoom still easing in; the next pinch finds its own.
            let t = std::mem::take(&mut fingers.timing);
            if t.moves >= 10 {
                let span = (t.last - t.first).max(1e-6);
                log::info!(
                    "fingers: {} touch moves in {:.0} ms ({:.0} a second), longest gap {:.0} ms",
                    t.moves,
                    span * 1000.0,
                    f64::from(t.moves - 1) / span,
                    t.longest_gap * 1000.0
                );
            }
        }
        // The pen or the mouse is at work: the fingers wait.
        if self.input.drag != Drag::None || self.input.pen_down {
            self.input.fingers.owed = Owed::default();
            return true;
        }
        for gesture in gestures {
            self.finger_gesture(gesture);
        }
        true
    }

    fn finger_gesture(&mut self, gesture: Gesture) {
        self.redraw = true;
        match gesture {
            Gesture::TurnBegin(at) => self.turn_from_finger(Vec2::ZERO, Some(at)),
            Gesture::Turn(by) => self.input.fingers.owed.turn += by,
            Gesture::PinchBegin(centre) => {
                self.doc.camera.cancel_glide();
                self.sync_view();
                let (origin, dir) = self.view.ray(centre);
                self.input.fingers.pinch_at = self.doc.scene.pick(origin, dir, &self.doc.mesh).map(|hit| hit.pos);
            }
            Gesture::Pinch { pan, zoom } => {
                let owed = &mut self.input.fingers.owed;
                owed.pan += pan;
                owed.zoom += zoom.ln();
            }
            Gesture::Undo => self.act(Action::Undo),
            Gesture::Redo => self.act(Action::Redo),
            Gesture::Tap(at) => self.finger_tapped(at),
        }
    }

    /// Between batches of events: eases in a share of the motion the
    /// fingers have asked for, and asks for another frame while any is left.
    pub(super) fn finger_step(&mut self) {
        let now = self.time();
        let fingers = &mut self.input.fingers;
        if fingers.owed.is_zero() {
            fingers.last_step = None;
            return;
        }
        if self.input.drag != Drag::None || self.input.pen_down {
            fingers.owed = Owed::default();
            return;
        }
        // The first step after a rest is a frame's worth.
        let dt = fingers.last_step.map_or(1.0 / 60.0, |t| (now - t).clamp(0.0, 0.1));
        fingers.last_step = Some(now);
        let part = fingers.owed.take(dt);
        let anchor = fingers.pinch_at;
        if part.turn != Vec2::ZERO {
            self.turn_from_finger(part.turn, None);
        }
        if part.pan != Vec2::ZERO {
            let wpp = self.view.world_per_pixel(self.view_depth);
            self.doc.camera.pan(part.pan, wpp);
        }
        if part.zoom != 0.0 {
            self.doc.camera.zoom(part.zoom.exp(), self.view_depth, self.scene_size, anchor);
        }
        self.redraw = true;
    }

    /// Whether a point is over one of the interface's panels or windows.
    fn over_panel_at(&self, at: Vec2) -> bool {
        let ppp = self.egui_ctx.pixels_per_point();
        let pos = egui::pos2(at.x / ppp, at.y / ppp);
        self.egui_ctx.layer_id_at(pos).is_some_and(|l| l.order != egui::Order::Background)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLOP: f32 = 10.0;

    fn run(g: &mut Gestures, events: &[(u64, TouchPhase, (f32, f32), f64)]) -> Vec<Gesture> {
        events.iter().flat_map(|&(id, phase, (x, y), t)| g.feed(id, phase, Vec2::new(x, y), t, SLOP, false)).collect()
    }

    use TouchPhase::{Cancelled, Ended, Moved, Started};

    #[test]
    fn one_finger_turns_once_past_the_slop() {
        let mut g = Gestures::default();
        let out = run(&mut g, &[(1, Started, (100.0, 100.0), 0.0), (1, Moved, (105.0, 100.0), 0.05)]);
        assert!(out.is_empty(), "a wobble inside the slop does nothing");
        let out = run(&mut g, &[(1, Moved, (120.0, 100.0), 0.1), (1, Moved, (130.0, 104.0), 0.15)]);
        assert_eq!(out, [Gesture::TurnBegin(Vec2::new(120.0, 100.0)), Gesture::Turn(Vec2::new(10.0, 4.0))]);
        assert!(run(&mut g, &[(1, Ended, (130.0, 104.0), 0.2)]).is_empty(), "a drag is no tap");
    }

    #[test]
    fn two_fingers_pan_and_pinch() {
        let mut g = Gestures::default();
        run(&mut g, &[(1, Started, (100.0, 100.0), 0.0), (2, Started, (200.0, 100.0), 0.01)]);
        // Both slide right by 20, one after the other: a pan of 20 in all,
        // and the gap that closed opens again.
        let out = run(&mut g, &[(1, Moved, (120.0, 100.0), 0.05), (2, Moved, (220.0, 100.0), 0.06)]);
        assert_eq!(out[0], Gesture::PinchBegin(Vec2::new(160.0, 100.0)));
        assert_eq!(out[1], Gesture::Pinch { pan: Vec2::new(10.0, 0.0), zoom: 100.0 / 80.0 });
        assert_eq!(out[2], Gesture::Pinch { pan: Vec2::new(10.0, 0.0), zoom: 80.0 / 100.0 });
        // Spread apart: the gap doubles, so it comes nearer (zoom under 1).
        let out = run(&mut g, &[(2, Moved, (320.0, 100.0), 0.1)]);
        let Gesture::Pinch { zoom, .. } = out[0] else { panic!("{out:?}") };
        assert!((zoom - 0.5).abs() < 1e-6);
    }

    #[test]
    fn after_a_pinch_the_last_finger_does_not_turn() {
        let mut g = Gestures::default();
        run(&mut g, &[(1, Started, (100.0, 100.0), 0.0), (2, Started, (200.0, 100.0), 0.0)]);
        run(&mut g, &[(2, Moved, (240.0, 100.0), 0.1)]);
        assert!(run(&mut g, &[(2, Ended, (240.0, 100.0), 0.2)]).is_empty());
        assert!(run(&mut g, &[(1, Moved, (160.0, 160.0), 0.3), (1, Moved, (200.0, 200.0), 0.35)]).is_empty());
        assert!(run(&mut g, &[(1, Ended, (200.0, 200.0), 0.4)]).is_empty());
        assert!(!g.active());
        // The next finger turns again.
        let out = run(&mut g, &[(3, Started, (0.0, 0.0), 1.0), (3, Moved, (30.0, 0.0), 1.1)]);
        assert_eq!(out, [Gesture::TurnBegin(Vec2::new(30.0, 0.0))]);
    }

    #[test]
    fn a_turn_becomes_a_pinch_when_a_second_finger_lands() {
        let mut g = Gestures::default();
        run(&mut g, &[(1, Started, (100.0, 100.0), 0.0), (1, Moved, (130.0, 100.0), 0.1)]);
        run(&mut g, &[(2, Started, (300.0, 100.0), 0.2)]);
        let out = run(&mut g, &[(2, Moved, (310.0, 100.0), 0.3)]);
        assert_eq!(out[0], Gesture::PinchBegin(Vec2::new(220.0, 100.0)));
        assert!(matches!(out[1], Gesture::Pinch { pan, .. } if (pan - Vec2::new(5.0, 0.0)).length() < 1e-5), "no jump: {out:?}");
    }

    #[test]
    fn two_and_three_finger_taps_undo_and_redo() {
        let mut g = Gestures::default();
        let two = [(1, Started, (100.0, 100.0), 0.0), (2, Started, (200.0, 100.0), 0.02), (1, Ended, (101.0, 100.0), 0.12), (2, Ended, (200.0, 101.0), 0.14)];
        assert_eq!(run(&mut g, &two), [Gesture::Undo]);
        let three = [
            (4, Started, (100.0, 100.0), 1.0),
            (5, Started, (150.0, 100.0), 1.01),
            (6, Started, (200.0, 100.0), 1.02),
            (5, Ended, (150.0, 100.0), 1.1),
            (4, Ended, (100.0, 100.0), 1.11),
            (6, Ended, (200.0, 100.0), 1.12),
        ];
        assert_eq!(run(&mut g, &three), [Gesture::Redo]);
    }

    #[test]
    fn slow_or_cancelled_taps_do_nothing_and_a_single_tap_is_a_tap() {
        let mut g = Gestures::default();
        let slow = [(1, Started, (100.0, 100.0), 0.0), (2, Started, (200.0, 100.0), 0.0), (1, Ended, (100.0, 100.0), 0.5), (2, Ended, (200.0, 100.0), 0.5)];
        assert!(run(&mut g, &slow).is_empty());
        let cancelled = [(1, Started, (100.0, 100.0), 1.0), (2, Started, (200.0, 100.0), 1.0), (1, Cancelled, (100.0, 100.0), 1.1), (2, Cancelled, (200.0, 100.0), 1.1)];
        assert!(run(&mut g, &cancelled).is_empty());
        let single = [(1, Started, (100.0, 100.0), 2.0), (1, Ended, (100.0, 100.0), 2.05)];
        assert_eq!(run(&mut g, &single), [Gesture::Tap(Vec2::new(100.0, 100.0))]);
    }

    #[test]
    fn owed_motion_eases_in_and_comes_to_rest_exactly() {
        let mut owed = Owed { turn: Vec2::new(100.0, 0.0), pan: Vec2::new(0.0, 40.0), zoom: 0.5f32.ln() };
        let first = owed.take(EASE_SECONDS);
        assert!((first.turn.x - 63.212).abs() < 0.01, "a third left after one ease time: {first:?}");
        let (mut turn, mut pan, mut zoom) = (first.turn, first.pan, first.zoom);
        for _ in 0..200 {
            let part = owed.take(1.0 / 60.0);
            (turn, pan, zoom) = (turn + part.turn, pan + part.pan, zoom + part.zoom);
        }
        assert!(owed.is_zero(), "nothing left owing: {owed:?}");
        assert!((turn - Vec2::new(100.0, 0.0)).length() < 1e-3 && (pan - Vec2::new(0.0, 40.0)).length() < 1e-3);
        assert!((zoom.exp() - 0.5).abs() < 1e-4, "and the zoom adds up to the pinch: {}", zoom.exp());
    }

    #[test]
    fn a_gesture_begun_on_a_panel_is_the_panels() {
        let mut g = Gestures::default();
        g.feed(1, Started, Vec2::new(10.0, 10.0), 0.0, SLOP, true);
        g.feed(2, Started, Vec2::new(60.0, 10.0), 0.0, SLOP, false);
        assert!(g.feed(1, Moved, Vec2::new(50.0, 50.0), 0.1, SLOP, false).is_empty());
        g.feed(1, Ended, Vec2::new(50.0, 50.0), 0.1, SLOP, false);
        assert!(g.feed(2, Ended, Vec2::new(60.0, 10.0), 0.1, SLOP, false).is_empty(), "no undo from a panel tap either");
    }
}
