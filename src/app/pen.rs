//! The pen as the window reports it: which touch has the pointer, and what
//! each touch event comes to for the app.
//!
//! A pen arrives as touch events (so does a finger, where the display takes
//! touch): its tip landing, moving and lifting, each with the pressure of
//! that moment, and plain moves while it only hovers. A mouse never arrives
//! this way. What the tablet does not say is left out rather than made up:
//! a pressure of nothing at all comes with no pressure, exactly as a touch
//! from a display that cannot measure pressure does.
//!
//! One touch has the pointer from when it lands to when it lifts: the
//! [`Input::pen_touch`]. Anything another touch does meanwhile is left
//! alone. Without that, the heel of the hand or a second finger landing on
//! a touch display mid-stroke moved the brush to itself, and its lifting
//! ended the stroke under the pen.

use glam::Vec2;
use winit::event::{MouseButton, Touch, TouchPhase};

use super::{Input, Running};
use crate::sculpt::PenMeter;

/// What a touch event comes to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    /// The tip has landed: a press, opening at this pressure. `None` is a
    /// touch that says nothing of pressure and no pen has yet been seen to:
    /// it draws as a mouse does, at full strength.
    Press(Option<f32>),
    /// The tip that has the pointer has moved, reporting this pressure.
    Move(Option<f32>),
    /// It has lifted.
    Lift,
    /// A pen moving over the tablet without touching it: the pointer goes
    /// with it and nothing is drawn.
    Hover,
    /// Another touch while one has the pointer, or the end of a touch that
    /// never had it: nothing to do with what is being drawn.
    Ignore,
}

/// Takes a touch event in: notes it for the pen readout, keeps track of
/// which touch has the pointer, and says what the app is to do about it.
pub(super) fn touched(input: &mut Input, meter: &mut PenMeter, touch: &Touch) -> Step {
    let force = touch.force.map(|force| force.normalized() as f32);
    if force.is_some() {
        // Windows Ink reports the pen's pressure: WinTab's packets are
        // ignored from here on, so the pen never counts twice (app/wintab.rs).
        input.ink_seen = true;
        meter.wintab = false;
    }
    let ours = input.pen_touch == Some(touch.id);
    if input.pen_touch.is_some() && !ours {
        return Step::Ignore;
    }
    input.inside = true;
    match touch.phase {
        // A start from the touch that already has the pointer is one whose
        // lift went missing: it carries on as a move.
        TouchPhase::Started if !ours => {
            input.pointer = Vec2::new(touch.location.x as f32, touch.location.y as f32);
            (input.pen_touch, input.pen_down) = (Some(touch.id), true);
            // A touch too light to measure still opens a pen's stroke.
            input.pen_pressure = meter.down(force);
            Step::Press(input.pen_pressure)
        }
        TouchPhase::Started | TouchPhase::Moved if ours => {
            let pressure = meter.tip_moved(force);
            input.pen_pressure = pressure;
            Step::Move(pressure)
        }
        TouchPhase::Started | TouchPhase::Moved => {
            input.pen_pressure = force;
            Step::Hover
        }
        TouchPhase::Ended | TouchPhase::Cancelled if ours => {
            meter.lifted();
            input.pen_touch = None;
            Step::Lift
        }
        TouchPhase::Ended | TouchPhase::Cancelled => Step::Ignore,
    }
}

/// The furthest back [`PenClock`] dates a point from when it arrived.
const MOST_LATE: f64 = 0.05;

/// The times a stroke's pen points are given: when the pen read them, as
/// near as can be told, not when they reached the window.
///
/// A pen shown through a tablet over a cable or Wi-Fi (SuperDisplay) is read
/// evenly, about 120 times a second, but its points arrive in bursts: half
/// of them under 2 ms after the one before, then nothing for 25 to 50 ms.
/// Stamped as they arrived, a burst looked to the stroke like no time at all
/// and the point after a gap like a long one, and what the stroke paces by
/// time went in steps: the pressure filter (sculpt/input.rs) all but stood
/// still through a burst and then jumped most of the way, Lazy Mouse's
/// pressure the same. That was the pen's roughness.
///
/// So each point is dated one interval after the one before, the interval
/// being the stroke's own so far (its time over its points), but never
/// later than it arrived nor more than [`MOST_LATE`] before. A pen that
/// arrives evenly (the Huion's) keeps its own times. Only the stamps change:
/// every point is still used the moment it arrives.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PenClock {
    first: f64,
    last: f64,
    count: u32,
}

impl PenClock {
    /// The stroke's first point, arriving at `now`.
    pub(super) fn start(&mut self, now: f64) -> f64 {
        *self = PenClock { first: now, last: now, count: 0 };
        now
    }

    /// The next point, arriving at `now`: the time to give it.
    pub(super) fn next(&mut self, now: f64) -> f64 {
        self.count += 1;
        let interval = ((now - self.first) / f64::from(self.count)).clamp(1.0 / 480.0, 1.0 / 60.0);
        let time = (self.last + interval).clamp(now - MOST_LATE, now);
        self.last = time;
        time
    }
}

/// How evenly one stroke's pen points came, written to the log as it ends:
/// a pen shown through a tablet over a cable or Wi-Fi (SuperDisplay) can
/// arrive in bursts, with gaps, or with its pressure jumping, and each of
/// those feels rough in its own way.
#[derive(Clone, Copy, Debug, Default)]
struct StrokeTiming {
    moves: u32,
    first: f64,
    last: f64,
    longest_gap: f64,
    /// Gaps over 25 ms: more than a frame and a half at 60 a second.
    long_gaps: u32,
    /// Moves that came less than 2 ms after the one before: a burst.
    bunched: u32,
    last_at: Vec2,
    longest_step: f32,
    last_pressure: Option<f32>,
    biggest_pressure_jump: f32,
}

thread_local! {
    static STROKE: std::cell::Cell<StrokeTiming> = std::cell::Cell::new(StrokeTiming::default());
}

fn stroke_timing(step: Step, now: f64, at: Vec2) {
    let mut t = STROKE.get();
    match step {
        Step::Press(pressure) => {
            t = StrokeTiming { first: now, last: now, last_at: at, last_pressure: pressure, ..StrokeTiming::default() };
        }
        Step::Move(pressure) => {
            let gap = now - t.last;
            t.longest_gap = t.longest_gap.max(gap);
            t.long_gaps += u32::from(gap > 0.025);
            t.bunched += u32::from(gap < 0.002);
            t.longest_step = t.longest_step.max(at.distance(t.last_at));
            if let (Some(p), Some(was)) = (pressure, t.last_pressure) {
                t.biggest_pressure_jump = t.biggest_pressure_jump.max((p - was).abs());
            }
            (t.moves, t.last, t.last_at, t.last_pressure) = (t.moves + 1, now, at, pressure);
        }
        Step::Lift if t.moves >= 10 => {
            let span = (t.last - t.first).max(1e-6);
            log::info!(
                "pen stroke: {} moves in {:.0} ms ({:.0} a second), longest gap {:.0} ms, {} gaps over 25 ms, {} bunched under 2 ms, longest step {:.0} px, biggest pressure jump {:.2}",
                t.moves,
                span * 1000.0,
                f64::from(t.moves) / span,
                t.longest_gap * 1000.0,
                t.long_gaps,
                t.bunched,
                t.longest_step,
                t.biggest_pressure_jump
            );
        }
        _ => return,
    }
    STROKE.set(t);
}

impl Running {
    /// A touch event from the window: the pen, or a finger.
    pub(super) fn on_touch(&mut self, touch: &Touch) {
        // A finger on a handle (the gizmo's) moves it as the pen would (app/tablet.rs).
        if self.finger_grab(touch) {
            return;
        }
        // Elsewhere a finger steers the view and never draws (app/fingers.rs).
        if self.finger_touch(touch) {
            return;
        }
        // With a tool up in Tablet Mode, the pen held still is a right-click (app/tablet.rs).
        if self.tablet_hold(touch) {
            return;
        }
        self.pen_touch(touch);
    }

    /// The pen's touch, as the brush and the tools have it.
    pub(super) fn pen_touch(&mut self, touch: &Touch) {
        let pos = Vec2::new(touch.location.x as f32, touch.location.y as f32);
        let step = touched(&mut self.input, &mut self.doc.sculptor.pen_meter, touch);
        let now = self.time();
        stroke_timing(step, now, pos);
        // The stroke is told when the pen read each point, not when it came.
        self.input.sample_time = match step {
            Step::Press(_) => Some(self.input.pen_clock.start(now)),
            Step::Move(_) => Some(self.input.pen_clock.next(now)),
            _ => None,
        };
        match step {
            Step::Press(pressure) => self.pointer_pressed(MouseButton::Left, pressure),
            Step::Move(pressure) => self.pointer_moved(pos, pressure),
            Step::Hover => self.pointer_moved(pos, None),
            Step::Lift => {
                self.pointer_moved(pos, None);
                self.pointer_released(MouseButton::Left);
                self.input.pen_down = false;
            }
            Step::Ignore => {}
        }
        self.input.sample_time = None;
    }
}

#[cfg(test)]
mod tests {
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, Force};

    use super::*;

    const PEN: u64 = 7;
    const PALM: u64 = 9;

    fn touch(phase: TouchPhase, id: u64, at: (f64, f64), force: Option<f64>) -> Touch {
        Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: PhysicalPosition::new(at.0, at.1),
            force: force.map(Force::Normalized),
            id,
        }
    }

    /// The events of one pen stroke as the window sends them, taken in, with
    /// what each came to.
    fn feed(input: &mut Input, meter: &mut PenMeter, events: &[Touch]) -> Vec<Step> {
        events.iter().map(|event| touched(input, meter, event)).collect()
    }

    #[test]
    fn a_touch_that_says_nothing_of_pressure_draws_as_a_mouse_until_a_pen_has_been_seen() {
        let (mut input, mut meter) = (Input::default(), PenMeter::default());
        // No pen seen this session: a finger on a touch display, or a pen's
        // first touch so light the tablet measured nothing.
        let steps = feed(&mut input, &mut meter, &[touch(TouchPhase::Started, PEN, (400.0, 300.0), None)]);
        assert_eq!(steps, [Step::Press(None)], "it opens as a mouse would: full strength, full size");
        assert_eq!((input.pointer, input.pen_down, input.pen_touch), (Vec2::new(400.0, 300.0), true, Some(PEN)));
        assert_eq!(meter, PenMeter::default());

        // Pressure arrives mid-stroke: it is a pen, and is from here on.
        let steps = feed(&mut input, &mut meter, &[touch(TouchPhase::Moved, PEN, (410.0, 300.0), Some(0.4))]);
        assert_eq!(steps, [Step::Move(Some(0.4))]);
        assert_eq!((meter.seen, meter.now, input.pen_pressure), (true, Some(0.4), Some(0.4)));

        // The lift.
        let steps = feed(&mut input, &mut meter, &[touch(TouchPhase::Ended, PEN, (420.0, 300.0), None)]);
        assert_eq!(steps, [Step::Lift]);
        assert_eq!((meter.now, input.pen_touch), (None, None), "the readout shows the tip up, and the pointer is free");

        // Now that a pen has been seen, a touch with no pressure is a pen
        // pressing too lightly to measure, and opens at none: not the blob
        // at full strength a mouse's press would be.
        let steps = feed(&mut input, &mut meter, &[touch(TouchPhase::Started, PEN, (500.0, 300.0), None)]);
        assert_eq!(steps, [Step::Press(Some(0.0))]);
        assert_eq!(input.pen_pressure, Some(0.0));
        // One with pressure opens at its own.
        feed(&mut input, &mut meter, &[touch(TouchPhase::Cancelled, PEN, (500.0, 300.0), None)]);
        let steps = feed(&mut input, &mut meter, &[touch(TouchPhase::Started, PEN, (500.0, 300.0), Some(0.25))]);
        assert_eq!(steps, [Step::Press(Some(0.25))]);
    }

    #[test]
    fn a_pen_without_pressure_still_sculpts_after_one_with_pressure_was_used() {
        let (mut input, mut meter) = (Input::default(), PenMeter { known: true, ..PenMeter::default() });
        // The first stroke opens at a guessed no-pressure, as a light pen's would.
        assert_eq!(feed(&mut input, &mut meter, &[touch(TouchPhase::Started, PEN, (400.0, 300.0), None)]), [Step::Press(Some(0.0))]);
        let moves: Vec<Touch> = (1..=8).map(|i| touch(TouchPhase::Moved, PEN, (400.0 + i as f64, 300.0), None)).collect();
        let steps = feed(&mut input, &mut meter, &moves);
        // No pressure ever comes: the stroke goes on at full pressure.
        assert_eq!(steps[..GUESS_POINTS_FOR_TEST], [Step::Move(None); GUESS_POINTS_FOR_TEST]);
        assert_eq!(steps[GUESS_POINTS_FOR_TEST..], [Step::Move(Some(1.0)); 8 - GUESS_POINTS_FOR_TEST]);
        feed(&mut input, &mut meter, &[touch(TouchPhase::Ended, PEN, (410.0, 300.0), None)]);
        // The next stroke draws as a mouse's from its first point.
        assert_eq!(feed(&mut input, &mut meter, &[touch(TouchPhase::Started, PEN, (500.0, 300.0), None)]), [Step::Press(None)]);
        feed(&mut input, &mut meter, &[touch(TouchPhase::Ended, PEN, (500.0, 300.0), None)]);
        // Until a pen reports pressure again.
        feed(&mut input, &mut meter, &[touch(TouchPhase::Started, PEN, (500.0, 300.0), Some(0.3))]);
        feed(&mut input, &mut meter, &[touch(TouchPhase::Ended, PEN, (500.0, 300.0), None)]);
        assert_eq!(feed(&mut input, &mut meter, &[touch(TouchPhase::Started, PEN, (500.0, 300.0), None)]), [Step::Press(Some(0.0))]);
    }

    /// Moves a guessed stroke goes without pressure before it draws at full:
    /// six points with the press.
    const GUESS_POINTS_FOR_TEST: usize = 5;

    #[test]
    fn a_second_touch_mid_stroke_neither_takes_the_stroke_nor_ends_it() {
        let (mut input, mut meter) = (Input::default(), PenMeter::default());
        feed(&mut input, &mut meter, &[touch(TouchPhase::Started, PEN, (400.0, 300.0), Some(0.5))]);
        let palm = [
            touch(TouchPhase::Started, PALM, (900.0, 700.0), Some(1.0)),
            touch(TouchPhase::Moved, PALM, (905.0, 702.0), Some(1.0)),
            touch(TouchPhase::Ended, PALM, (905.0, 702.0), None),
        ];
        let steps = feed(&mut input, &mut meter, &palm);
        assert_eq!(steps, [Step::Ignore; 3]);
        assert_eq!(input.pointer, Vec2::new(400.0, 300.0), "the brush did not jump to the other touch");
        assert_eq!((input.pen_touch, input.pen_down), (Some(PEN), true), "and the pen still has the stroke");
        assert_eq!((meter.now, input.pen_pressure), (Some(0.5), Some(0.5)), "at the pen's own pressure, not the palm's");
        // The pen carries on and ends its own stroke.
        let steps = feed(
            &mut input,
            &mut meter,
            &[touch(TouchPhase::Moved, PEN, (430.0, 310.0), Some(0.6)), touch(TouchPhase::Ended, PEN, (430.0, 310.0), None)],
        );
        assert_eq!(steps, [Step::Move(Some(0.6)), Step::Lift]);
        // A touch still down from before lifts later: it has nothing to end.
        assert_eq!(feed(&mut input, &mut meter, &[touch(TouchPhase::Ended, PALM, (0.0, 0.0), None)]), [Step::Ignore]);
    }

    #[test]
    fn the_pen_clock_spreads_a_burst_over_the_gap_before_it() {
        let mut clock = PenClock::default();
        assert_eq!(clock.start(10.0), 10.0);
        // Read every 8 ms, but arriving in fours after a 32 ms wait.
        let mut times = Vec::new();
        for burst in 1..=20 {
            let arrives = 10.0 + f64::from(burst) * 0.032;
            for _ in 0..4 {
                times.push(clock.next(arrives));
            }
        }
        let gaps: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
        // Once the stroke has a few bursts behind it, the points are evenly spaced.
        for gap in &gaps[40..] {
            assert!((gap - 0.008).abs() < 0.0015, "gaps {gaps:?}");
        }
        // And none is dated after it came, or long before.
        let last_arrival = 10.0 + 20.0 * 0.032;
        assert!(*times.last().unwrap() <= last_arrival && *times.last().unwrap() > last_arrival - MOST_LATE);
    }

    #[test]
    fn the_pen_clock_keeps_an_even_pens_own_times() {
        let mut clock = PenClock::default();
        clock.start(5.0);
        for i in 1..=100 {
            let arrives = 5.0 + f64::from(i) * 0.005;
            assert!((clock.next(arrives) - arrives).abs() < 1e-9);
        }
    }

    #[test]
    fn a_hovering_pen_moves_the_pointer_and_presses_nothing() {
        let (mut input, mut meter) = (Input::default(), PenMeter::default());
        let hover = [touch(TouchPhase::Moved, PEN, (300.0, 200.0), None), touch(TouchPhase::Moved, PEN, (310.0, 205.0), None)];
        assert_eq!(feed(&mut input, &mut meter, &hover), [Step::Hover; 2]);
        assert!(input.inside && !input.pen_down && input.pen_touch.is_none());
        assert_eq!(meter, PenMeter::default(), "hovering is not pressure: the readout still waits for a touch");
        // Then it lands, as the same touch.
        assert_eq!(feed(&mut input, &mut meter, &[touch(TouchPhase::Started, PEN, (310.0, 205.0), Some(0.3))]), [Step::Press(Some(0.3))]);
    }

    #[test]
    fn a_start_whose_lift_went_missing_carries_the_stroke_on() {
        let (mut input, mut meter) = (Input::default(), PenMeter::default());
        let events = [
            touch(TouchPhase::Started, PEN, (400.0, 300.0), Some(0.5)),
            touch(TouchPhase::Started, PEN, (410.0, 300.0), Some(0.6)),
        ];
        assert_eq!(feed(&mut input, &mut meter, &events), [Step::Press(Some(0.5)), Step::Move(Some(0.6))]);
        assert_eq!(input.pointer, Vec2::new(400.0, 300.0), "where the pointer goes is the move's to say, as for any move");
    }
}
