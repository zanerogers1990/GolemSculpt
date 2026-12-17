//! What Tablet Mode's buttons (ui/tablet.rs) mean to the app.
//!
//! With no keyboard to hold Shift or Ctrl, the Smooth and Sub buttons stand
//! in for them: a tap latches one on (or off), and a stroke begun while one
//! is lit works as if that key were held. Held down by a finger while the
//! pen draws, one works only until the finger lifts, as the key would.
//!
//! Those two buttons and the keys of the on-screen keyboard are pressed
//! here, before egui is told of the press (see the top of ui/tablet.rs):
//! the interface lists where they are each frame, and a touch or a click
//! that lands on one is the app's from landing to lifting. What the
//! keyboard types goes to egui with the next frame's input.

use std::time::{Duration, Instant};

use glam::Vec2;
use winit::event::{ElementState, MouseButton, Touch, TouchPhase, WindowEvent};
use winit::keyboard::ModifiersState;

use super::fingers::{Kind, kind};
use super::{Drag, Running};
use crate::doc::{Action, Tool};
use crate::sculpt::Brush;
use crate::ui::tablet::{Ask, Claim, Key, Popup};

/// The longest a press on Smooth or Sub lasts and still counts as a tap,
/// which latches the button; longer, or with a stroke made meanwhile, it
/// was held.
const TAP: Duration = Duration::from_millis(600);

/// How long the pen is held still, with a tool up, for a right-click.
const HOLD: Duration = Duration::from_millis(550);
/// How far it may wander meanwhile, in points.
const HOLD_SLOP: f32 = 9.0;
/// Two one-finger taps this close in time and place frame the model.
const DOUBLE_TAP: Duration = Duration::from_millis(400);
const DOUBLE_TAP_SLOP: f32 = 40.0;

/// The pen down and held still with a tool up: not yet given to the tool.
#[derive(Clone, Copy)]
struct Hold {
    id: u64,
    at: Vec2,
    since: Instant,
    /// The right-click was made: the rest of this touch is nothing.
    fired: bool,
}

/// The presses this file has taken.
#[derive(Default)]
pub(super) struct Presses {
    /// Touches taken, by id: what for, and when each landed.
    touches: Vec<(u64, Claim, Instant)>,
    /// The mouse's left button, taken the same way.
    mouse: Option<(Claim, Instant)>,
    /// Something else was pressed (the pen began a stroke) while Smooth or
    /// Sub was held: letting go of it is then no tap.
    used: bool,
    /// What the keyboard typed, for egui's next frame.
    typed: Vec<egui::Event>,
    /// The finger holding a handle (see [`Running::finger_grab`]).
    grab: Option<u64>,
    /// The pen held still with a tool up (see [`Running::tablet_hold`]).
    hold: Option<Hold>,
    /// The pen, not the mouse, was the last to point: its ring stays where
    /// it lifted when it goes out of the window's reach.
    pen_last: bool,
    /// The modifier keys really held, and those Tablet Mode's buttons added
    /// to the app's (see [`Running::tablet_mods`]).
    keys: ModifiersState,
    applied: ModifiersState,
    /// The last one-finger tap: when and where.
    last_tap: Option<(Instant, Vec2)>,
    /// egui is holding Ctrl for Add to Selection.
    egui_ctrl: bool,
    /// Right-clicks made by holding the pen still (for the self-check).
    right_clicks: u32,
    /// The self-check, while one runs (`--demo-ui tablet=check`).
    check: Option<Check>,
    /// The self-check's touches count as fingers (Windows knows nothing of them).
    check_fingers: bool,
}

impl Running {
    /// The keys a stroke begun now works under: those held, and the ones
    /// Tablet Mode's lit buttons stand in for. Smooth leaves mask painting
    /// and the Paint brush alone (Shift means something else to them).
    pub(super) fn stroke_mods(&self) -> ModifiersState {
        let mut mods = self.input.mods;
        let tablet = self.doc.opts.tablet;
        if !tablet.on {
            return mods;
        }
        let s = &self.doc.sculptor.settings;
        if tablet.smoothing() && !s.mask_mode && s.brush != Brush::Paint {
            mods |= ModifiersState::SHIFT;
        }
        if tablet.inverting() {
            mods |= ModifiersState::CONTROL;
        }
        mods
    }

    /// Takes a press, its moves and its lift, when it lands on one of the
    /// places Tablet Mode keeps for itself. True when the event is taken:
    /// neither egui nor the rest of the app is to see it.
    pub(super) fn tablet_takes(&mut self, event: &WindowEvent) -> bool {
        let on = self.doc.opts.tablet.on && !self.doc.opts.clean_view;
        match event {
            WindowEvent::ModifiersChanged(m) => self.input.tablet.keys = m.state(),
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => self.input.tablet.pen_last = false,
            _ => {}
        }
        self.tablet_mods();
        match event {
            // The pen lifted out of reach (a tablet shown through SuperDisplay
            // may not say where it hovers): the brush's ring stays where it
            // lifted, so the next stroke can be aimed. egui still hears of it.
            WindowEvent::CursorLeft { .. } if on && self.input.tablet.pen_last => {
                let _ = self.egui_state.on_window_event(&self.window, event);
                true
            }
            WindowEvent::Touch(touch) => {
                let taken = &mut self.input.tablet.touches;
                if let Some(k) = taken.iter().position(|&(id, ..)| id == touch.id) {
                    if matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                        let (_, claim, since) = taken.remove(k);
                        self.tablet_lift(claim, since);
                    }
                    return true;
                }
                if !on || touch.phase != TouchPhase::Started {
                    return false;
                }
                let at = Vec2::new(touch.location.x as f32, touch.location.y as f32);
                match self.claim_at(at) {
                    Some(claim) => {
                        self.input.tablet.touches.push((touch.id, claim, Instant::now()));
                        self.tablet_press(claim);
                        true
                    }
                    None => {
                        self.input.tablet.used = true;
                        false
                    }
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => match state {
                ElementState::Released => match self.input.tablet.mouse.take() {
                    Some((claim, since)) => {
                        self.tablet_lift(claim, since);
                        true
                    }
                    None => false,
                },
                ElementState::Pressed if on => match self.claim_at(self.input.pointer) {
                    Some(claim) => {
                        self.input.tablet.mouse = Some((claim, Instant::now()));
                        self.tablet_press(claim);
                        true
                    }
                    None => {
                        self.input.tablet.used = true;
                        false
                    }
                },
                ElementState::Pressed => false,
            },
            _ => false,
        }
    }

    /// Once a frame, before the interface is drawn: what the keyboard typed
    /// since the last frame into egui's input, with Add to Selection as Ctrl;
    /// what Tablet Mode's buttons asked for; the held pen's clock.
    pub(super) fn tablet_typed(&mut self, input: &mut egui::RawInput) {
        self.tablet_check_frame();
        input.events.append(&mut self.input.tablet.typed);
        // The Scene list adds a row to the selection with Ctrl held: Add to
        // Selection holds it for egui, and lets go of it once put out.
        let t = self.doc.opts.tablet;
        let ctrl = t.on && t.add_select;
        if ctrl != self.input.tablet.egui_ctrl {
            self.input.tablet.egui_ctrl = ctrl;
            let keys = self.input.tablet.keys;
            let modifiers = egui::Modifiers {
                alt: keys.alt_key(),
                shift: keys.shift_key(),
                ctrl: ctrl || keys.control_key(),
                mac_cmd: false,
                command: ctrl || keys.control_key(),
            };
            input.events.insert(0, egui::Event::ModifiersChanged(modifiers));
        }
        if let Some(ask) = self.doc.opts.tablet.ask.take() {
            self.redraw = true;
            match ask {
                Ask::LocalView => self.local_view_key(),
                Ask::HideOthers => self.hide_others(),
                Ask::ShowAll => self.show_everything(),
            }
        }
        self.tablet_hold_frame();
        self.tablet_mods();
    }

    /// The modifier keys Tablet Mode's buttons stand for, with nothing held:
    /// Shift and Ctrl for a tool other than the brushes, Add to Selection as
    /// Ctrl for Transform, Box as Shift for mask painting. (Smooth and Sub
    /// are the brushes', added at the stroke: [`Self::stroke_mods`].)
    fn tablet_extra(&self) -> ModifiersState {
        let t = self.doc.opts.tablet;
        let mut m = ModifiersState::empty();
        if !t.on || self.doc.opts.clean_view {
            return m;
        }
        let tools = self.doc.tool != Tool::Sculpt;
        if tools && t.shifting() {
            m |= ModifiersState::SHIFT;
        }
        if tools && t.ctrling() || self.doc.tool == Tool::Transform && t.add_select {
            m |= ModifiersState::CONTROL;
        }
        if !tools && t.box_mask && self.doc.sculptor.settings.mask_mode {
            m |= ModifiersState::SHIFT;
        }
        m
    }

    /// Puts the keys [`Self::tablet_extra`] stands for into the app's held
    /// keys, and takes out those it put there that no longer are (unless
    /// really held). Called with every event and every frame, so every part
    /// of the app that asks what is held hears it.
    fn tablet_mods(&mut self) {
        let extra = self.tablet_extra();
        let p = &mut self.input.tablet;
        let gone = p.applied.difference(p.keys);
        self.input.mods = self.input.mods.difference(gone) | extra;
        p.applied = extra;
    }

    /// The pen's touch with a tool up in Tablet Mode. Held still for
    /// [`HOLD`] it is a right-click where it landed; moved, or lifted
    /// sooner, it goes to the tool as it came (its press where it landed),
    /// a moment late. True when the touch is taken.
    pub(super) fn tablet_hold(&mut self, touch: &Touch) -> bool {
        self.input.tablet.pen_last = true;
        let at = Vec2::new(touch.location.x as f32, touch.location.y as f32);
        if let Some(hold) = self.input.tablet.hold {
            if touch.id != hold.id {
                return false;
            }
            let landed = Touch { phase: TouchPhase::Started, location: winit::dpi::PhysicalPosition::new(hold.at.x as f64, hold.at.y as f64), ..*touch };
            match touch.phase {
                TouchPhase::Started | TouchPhase::Moved => {
                    let slop = HOLD_SLOP * self.egui_ctx.pixels_per_point();
                    if !hold.fired && at.distance(hold.at) > slop {
                        // A drag after all.
                        self.end_hold();
                        self.pen_touch(&landed);
                        self.pen_touch(touch);
                    }
                }
                TouchPhase::Ended | TouchPhase::Cancelled => {
                    self.end_hold();
                    if !hold.fired && touch.phase == TouchPhase::Ended {
                        // A tap.
                        self.pen_touch(&landed);
                        self.pen_touch(touch);
                    }
                }
            }
            return true;
        }
        if touch.phase != TouchPhase::Started || !self.holds_here(at) {
            return false;
        }
        self.input.tablet.hold = Some(Hold { id: touch.id, at, since: Instant::now(), fired: false });
        let ppp = self.egui_ctx.pixels_per_point();
        self.doc.opts.tablet.hold = Some((egui::pos2(at.x / ppp, at.y / ppp), 0.0));
        self.input.pointer = at;
        self.redraw = true;
        true
    }

    fn end_hold(&mut self) {
        self.input.tablet.hold = None;
        self.doc.opts.tablet.hold = None;
        self.redraw = true;
    }

    /// Whether a pen landing at `at` waits to see if it is held: a tool is
    /// up (one with a right-click), on the view, off the interface and the
    /// gizmo's handles.
    fn holds_here(&mut self, at: Vec2) -> bool {
        let t = self.doc.opts.tablet;
        let input = &self.input;
        if !t.on || self.doc.opts.clean_view || t.popup != Popup::None || input.drag != Drag::None || input.pen_touch.is_some() {
            return false;
        }
        if !(self.tools_active() || self.spheres_active()) || !self.view.contains(at) {
            return false;
        }
        let ppp = self.egui_ctx.pixels_per_point();
        let over_panel = self.egui_ctx.layer_id_at(egui::pos2(at.x / ppp, at.y / ppp)).is_some_and(|l| l.order != egui::Order::Background);
        !over_panel && !self.gizmo_handle_at(at)
    }

    /// A frame while the pen is held still: the ring fills, and once full
    /// the right-click is made.
    fn tablet_hold_frame(&mut self) {
        let Some(mut hold) = self.input.tablet.hold.filter(|h| !h.fired) else { return };
        self.redraw = true;
        let done = hold.since.elapsed().as_secs_f32() / HOLD.as_secs_f32();
        if done < 1.0 {
            if let Some((_, shown)) = &mut self.doc.opts.tablet.hold {
                *shown = done;
            }
            return;
        }
        hold.fired = true;
        self.input.tablet.hold = Some(hold);
        self.doc.opts.tablet.hold = None;
        self.input.inside = true;
        self.input.pointer = hold.at;
        self.pointer_pressed(MouseButton::Right, None);
        self.pointer_released(MouseButton::Right);
        self.input.tablet.right_clicks += 1;
    }

    /// One finger tapped at `at`: a second tap soon after, near the first
    /// and on empty space, frames the model.
    pub(super) fn finger_tapped(&mut self, at: Vec2) {
        let ppp = self.egui_ctx.pixels_per_point();
        let now = Instant::now();
        let before = self.input.tablet.last_tap.replace((now, at));
        let double = before.is_some_and(|(when, was)| now - when < DOUBLE_TAP && was.distance(at) < DOUBLE_TAP_SLOP * ppp);
        if !double {
            return;
        }
        self.input.tablet.last_tap = None;
        self.sync_view();
        let (origin, dir) = self.view.ray(at);
        if self.doc.scene.pick(origin, dir, &self.doc.mesh).is_none() {
            self.act(Action::Frame);
        }
    }

    /// The window lost focus: no finger is left holding a button.
    pub(super) fn tablet_let_go(&mut self) {
        let presses = &mut self.input.tablet;
        presses.touches.clear();
        presses.mouse = None;
        presses.grab = None;
        presses.hold = None;
        presses.keys = ModifiersState::empty();
        let t = &mut self.doc.opts.tablet;
        (t.held_smooth, t.held_invert, t.held_shift, t.held_ctrl) = (false, false, false, false);
        t.hold = None;
    }

    /// A finger that lands on something made to be dragged (an arrow, ring
    /// or box of the gizmo, a deformer's handle, a sphere of an SSphere rig)
    /// drags it as the pen would, from landing to lifting. Anywhere else a
    /// finger still steers the view (app/fingers.rs). True when the touch
    /// is taken. Tablet Mode or not: a finger on a handle means the handle.
    pub(super) fn finger_grab(&mut self, touch: &Touch) -> bool {
        let at = Vec2::new(touch.location.x as f32, touch.location.y as f32);
        if let Some(id) = self.input.tablet.grab {
            if self.input.drag == Drag::None {
                // The drag was ended some other way.
                self.input.tablet.grab = None;
            } else if touch.id != id {
                // While a finger holds a handle, another finger or the pen
                // would only fight it.
                return true;
            } else {
                match touch.phase {
                    TouchPhase::Started | TouchPhase::Moved => self.pointer_moved(at, None),
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        self.pointer_moved(at, None);
                        self.pointer_released(MouseButton::Left);
                        self.input.tablet.grab = None;
                    }
                }
                return true;
            }
        }
        let input = &self.input;
        if touch.phase != TouchPhase::Started || input.drag != Drag::None || input.pen_down || input.fingers.busy() {
            return false;
        }
        if self.doc.opts.clean_view || !(self.input.tablet.check_fingers || kind(touch.id) == Kind::Finger) {
            return false;
        }
        if !self.handle_at(at) {
            return false;
        }
        self.input.inside = true;
        self.input.pointer = at;
        self.pointer_pressed(MouseButton::Left, None);
        if self.input.drag == Drag::None {
            return false;
        }
        self.input.tablet.grab = Some(touch.id);
        true
    }

    /// Whether something a finger may drag is under `at`.
    fn handle_at(&mut self, at: Vec2) -> bool {
        self.gizmo_handle_at(at) || self.deform_handle_near(at) || (self.spheres_active() && self.spheres_claims_pointer(at))
    }

    /// The claim at a point in the window's pixels, if any: the keyboard's
    /// keys first, since it sits over everything.
    fn claim_at(&self, at: Vec2) -> Option<Claim> {
        let ppp = self.egui_ctx.pixels_per_point();
        let at = egui::pos2(at.x / ppp, at.y / ppp);
        self.ui.tablet_claims.iter().rev().find(|(rect, _)| rect.contains(at)).map(|&(_, claim)| claim)
    }

    fn tablet_press(&mut self, claim: Claim) {
        self.redraw = true;
        let t = &mut self.doc.opts.tablet;
        match claim {
            Claim::Smooth => {
                t.held_smooth = true;
                self.input.tablet.used = false;
            }
            Claim::Invert => {
                t.held_invert = true;
                self.input.tablet.used = false;
            }
            Claim::Shift => {
                t.held_shift = true;
                self.input.tablet.used = false;
            }
            Claim::Ctrl => {
                t.held_ctrl = true;
                self.input.tablet.used = false;
            }
            Claim::Key(key) => self.type_key(key),
        }
    }

    fn tablet_lift(&mut self, claim: Claim, since: Instant) {
        self.redraw = true;
        let tap = !self.input.tablet.used && since.elapsed() < TAP;
        let t = &mut self.doc.opts.tablet;
        match claim {
            Claim::Smooth => {
                t.held_smooth = false;
                t.smooth ^= tap;
            }
            Claim::Invert => {
                t.held_invert = false;
                t.invert ^= tap;
            }
            Claim::Shift => {
                t.held_shift = false;
                t.shift ^= tap;
            }
            Claim::Ctrl => {
                t.held_ctrl = false;
                t.ctrl ^= tap;
            }
            Claim::Key(_) => {}
        }
    }

    /// One key of the on-screen keyboard, as egui would have it from a real one.
    fn type_key(&mut self, key: Key) {
        let t = &mut self.doc.opts.tablet;
        let typed = &mut self.input.tablet.typed;
        let mut press = |key: egui::Key| {
            for pressed in [true, false] {
                typed.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE });
            }
        };
        match key {
            Key::Char(c) => {
                typed.push(egui::Event::Text(c.to_string()));
                // Shift is for the next letter only.
                t.caps = false;
            }
            Key::Space => typed.push(egui::Event::Text(" ".into())),
            Key::Backspace => press(egui::Key::Backspace),
            Key::Done => press(egui::Key::Enter),
            Key::Hide => press(egui::Key::Escape),
            Key::Shift => t.caps = !t.caps,
        }
    }
}

/// `--demo-ui tablet=check`: Tablet Mode's presses tried as the window
/// would send them, each step a frame or two after the last, with `ok` or
/// `FAIL` printed for each thing that must then be true. It closes by itself.
#[derive(Default)]
pub(super) struct Check {
    step: u32,
    wait: u32,
    failed: u32,
}

impl Running {
    /// Starts the check (from `--demo-ui`).
    pub(super) fn tablet_check_start(&mut self) {
        self.input.tablet.check = Some(Check { wait: 20, ..Default::default() });
    }

    /// One frame of the check, before the interface is drawn.
    fn tablet_check_frame(&mut self) {
        let Some(mut check) = self.input.tablet.check.take() else { return };
        self.redraw = true;
        if check.wait > 0 {
            check.wait -= 1;
            self.input.tablet.check = Some(check);
            return;
        }
        let mut failed = 0;
        let done = self.tablet_check_step(check.step, &mut |what: &str, ok: bool| {
            println!("{} {what}", if ok { "ok  " } else { "FAIL" });
            failed += u32::from(!ok);
        });
        check.failed += failed;
        if done {
            println!("tablet check: done, {} failed", check.failed);
            use std::io::Write;
            let _ = std::io::stdout().flush();
            std::process::exit(i32::from(check.failed > 0));
        }
        check.step += 1;
        check.wait = 3;
        self.input.tablet.check = Some(check);
    }

    /// The middle of a claim's place on the screen, in the window's pixels.
    fn claim_point(&self, claim: Claim) -> Option<Vec2> {
        let ppp = self.egui_ctx.pixels_per_point();
        self.ui.tablet_claims.iter().find(|&&(_, c)| c == claim).map(|(rect, _)| Vec2::new(rect.center().x, rect.center().y) * ppp)
    }

    fn check_touch(&mut self, id: u64, at: Vec2, phase: TouchPhase) -> bool {
        let touch = winit::event::Touch {
            device_id: winit::event::DeviceId::dummy(),
            phase,
            location: winit::dpi::PhysicalPosition::new(at.x as f64, at.y as f64),
            force: None,
            id,
        };
        let taken = self.tablet_takes(&WindowEvent::Touch(touch));
        if !taken {
            // As the window would: the rest of the app has it.
            self.on_touch(&touch);
        }
        taken
    }

    /// A touch the window would send, taken (or not) by the pen's hold.
    fn check_touch_taken_by_hold(&mut self, id: u64, at: Vec2, phase: TouchPhase) -> bool {
        self.check_touch(id, at, phase);
        self.input.tablet.hold.is_some_and(|h| h.id == id)
    }

    fn check_mouse(&mut self, at: Vec2, state: ElementState) -> bool {
        self.input.pointer = at;
        let event = WindowEvent::MouseInput { device_id: winit::event::DeviceId::dummy(), state, button: MouseButton::Left };
        self.tablet_takes(&event)
    }

    fn tablet_check_step(&mut self, step: u32, expect: &mut dyn FnMut(&str, bool)) -> bool {
        let smooth = self.claim_point(Claim::Smooth);
        let invert = self.claim_point(Claim::Invert);
        match step {
            0 => {
                let s = &mut self.doc.sculptor.settings;
                (s.brush, s.mask_mode) = (Brush::Clay, false);
                expect("the Smooth and Sub buttons are taken by the app", smooth.is_some() && invert.is_some());
                let Some(at) = smooth else { return true };
                let down = self.check_touch(1, at, TouchPhase::Started);
                expect("a finger landing on Smooth is the app's", down && self.doc.opts.tablet.held_smooth);
                self.check_touch(1, at, TouchPhase::Ended);
                let t = self.doc.opts.tablet;
                expect("a quick tap latches Smooth on", t.smooth && !t.held_smooth);
                self.check_touch(2, at, TouchPhase::Started);
                self.check_touch(2, at, TouchPhase::Ended);
                expect("a second tap lets it go", !self.doc.opts.tablet.smooth);
            }
            1 => {
                let Some(at) = invert else { return true };
                expect("a click on Sub is the app's", self.check_mouse(at, ElementState::Pressed));
                self.check_mouse(at, ElementState::Released);
                expect("a quick click latches Sub on", self.doc.opts.tablet.invert);
                expect("and strokes then go as with Ctrl held", self.stroke_mods().control_key());
                self.check_mouse(at, ElementState::Pressed);
                self.check_mouse(at, ElementState::Released);
                expect("a second click lets it go", !self.doc.opts.tablet.invert && !self.stroke_mods().control_key());
                self.input.pointer = Vec2::ZERO;
            }
            2 => {
                // A finger holds Smooth; the pen strokes the model in the middle of the window.
                let Some(at) = smooth else { return true };
                self.check_touch(3, at, TouchPhase::Started);
                let size = self.window.inner_size();
                let middle = Vec2::new(size.width as f32, size.height as f32) * 0.5;
                let taken = self.check_touch(4, middle, TouchPhase::Started);
                expect("the pen's press on the model is not taken", !taken);
                expect("it begins a stroke", self.input.drag == super::Drag::Sculpt);
                expect("which smooths while Smooth is held", self.stroke_mods().shift_key());
                let tint = self.cursor().tint;
                expect("and the ring says so (blue)", tint == crate::ui::overlay_colors::SMOOTH);
                self.check_touch(4, middle + Vec2::new(30.0, 0.0), TouchPhase::Moved);
            }
            3 => {
                let size = self.window.inner_size();
                let middle = Vec2::new(size.width as f32, size.height as f32) * 0.5;
                self.check_touch(4, middle + Vec2::new(60.0, 0.0), TouchPhase::Ended);
                let Some(at) = smooth else { return true };
                self.check_touch(3, at, TouchPhase::Ended);
                let t = self.doc.opts.tablet;
                expect("letting go after a stroke does not latch Smooth", !t.smooth && !t.held_smooth);
                expect("the stroke was one undo step", self.doc.can_undo());
                self.doc.opts.tablet.keyboard_demo = true;
            }
            4 => {
                let Some(a) = self.claim_point(Claim::Key(Key::Char('a'))) else {
                    expect("the keyboard is up", false);
                    return true;
                };
                self.input.tablet.typed.clear();
                expect("a key is the app's", self.check_touch(5, a, TouchPhase::Started));
                self.check_touch(5, a, TouchPhase::Ended);
                let a_typed = matches!(self.input.tablet.typed.as_slice(), [egui::Event::Text(t)] if t == "a");
                expect("it typed a, for egui's next frame", a_typed);
                let shift = self.claim_point(Claim::Key(Key::Shift));
                if let Some(shift) = shift {
                    self.check_touch(6, shift, TouchPhase::Started);
                    self.check_touch(6, shift, TouchPhase::Ended);
                }
                expect("Shift is for the next letter", self.doc.opts.tablet.caps);
            }
            5 => {
                expect("what was typed went to egui with the frame", self.input.tablet.typed.is_empty());
                // With Shift down the keys show capitals.
                if let Some(q) = self.claim_point(Claim::Key(Key::Char('Q'))) {
                    self.check_touch(7, q, TouchPhase::Started);
                    self.check_touch(7, q, TouchPhase::Ended);
                }
                if let Some(back) = self.claim_point(Claim::Key(Key::Backspace)) {
                    self.check_touch(8, back, TouchPhase::Started);
                    self.check_touch(8, back, TouchPhase::Ended);
                }
                let typed: Vec<String> = self
                    .input
                    .tablet
                    .typed
                    .iter()
                    .map(|e| match e {
                        egui::Event::Text(t) => t.clone(),
                        egui::Event::Key { key, pressed: true, .. } => format!("<{key:?}>"),
                        _ => String::new(),
                    })
                    .collect();
                let typed = typed.concat();
                expect(&format!("Shift, Q and Delete typed Q, then Delete (got {typed:?})"), typed == "Q<Backspace>");
                expect("Shift let go after one letter", !self.doc.opts.tablet.caps);
                self.doc.opts.tablet.keyboard_demo = false;
                self.doc.opts.tablet.popup = crate::ui::tablet::Popup::Brushes;
            }
            6 => {
                expect("with a window up, Smooth is left to the window over it", smooth.is_none());
                self.doc.opts.tablet.popup = crate::ui::tablet::Popup::None;
                self.set_tool(crate::doc::Tool::Transform);
            }
            7 => {
                // The gizmo is up on the sphere: a finger on one of its
                // handles moves it, as the pen does.
                let size = self.window.inner_size();
                let middle = Vec2::new(size.width as f32, size.height as f32) * 0.5;
                let mut handle = None;
                'scan: for r in (8..400).step_by(6) {
                    for k in 0..48 {
                        let a = k as f32 / 48.0 * std::f32::consts::TAU;
                        let p = middle + Vec2::new(a.cos(), a.sin()) * r as f32;
                        if self.gizmo_handle_at(p) {
                            handle = Some(p);
                            break 'scan;
                        }
                    }
                }
                expect("the Transform gizmo has a handle on screen", handle.is_some());
                let Some(h) = handle else { return true };
                let placed = |app: &Self| {
                    let o = app.doc.scene.active();
                    (o.position, o.rotation, o.scale)
                };
                let before = placed(self);
                self.input.tablet.check_fingers = true;
                self.check_touch(10, h, TouchPhase::Started);
                expect("a finger landing on a handle grabs it", self.input.drag == Drag::Gizmo);
                self.check_touch(10, h + Vec2::new(40.0, -40.0), TouchPhase::Moved);
                self.check_touch(10, h + Vec2::new(90.0, -90.0), TouchPhase::Moved);
                self.check_touch(10, h + Vec2::new(90.0, -90.0), TouchPhase::Ended);
                expect("the object went with the finger", placed(self) != before);
                expect("and the finger let it go", self.input.drag == Drag::None && self.input.tablet.grab.is_none());
                self.act(crate::doc::Action::Undo);
                expect("one undo puts it back", placed(self) == before);
                // The pen (a touch Windows does not call a finger) the same.
                self.input.tablet.check_fingers = false;
                self.check_touch(11, h, TouchPhase::Started);
                expect("the pen landing on a handle grabs it", self.input.drag == Drag::Gizmo);
                self.check_touch(11, h + Vec2::new(90.0, -90.0), TouchPhase::Moved);
                self.check_touch(11, h + Vec2::new(90.0, -90.0), TouchPhase::Ended);
                expect("the object went with the pen", placed(self) != before);
                self.act(crate::doc::Action::Undo);
                // A finger off the handles is left to steer the view.
                self.input.tablet.check_fingers = true;
                let away = Vec2::new(size.width as f32 * 0.5, size.height as f32 * 0.93);
                let touch = winit::event::Touch {
                    device_id: winit::event::DeviceId::dummy(),
                    phase: TouchPhase::Started,
                    location: winit::dpi::PhysicalPosition::new(away.x as f64, away.y as f64),
                    force: None,
                    id: 12,
                };
                let off = !self.gizmo_handle_at(away) && !self.finger_grab(&touch);
                expect("a finger away from the handles is not taken", off && self.input.drag == Drag::None);
                self.input.tablet.check_fingers = false;
            }
            8 => {
                // Shift and Ctrl for the tool (Transform is up).
                let shift = self.claim_point(Claim::Shift);
                expect("Shift and Ctrl are up with a tool", shift.is_some() && self.claim_point(Claim::Ctrl).is_some());
                let Some(at) = shift else { return true };
                self.check_touch(20, at, TouchPhase::Started);
                self.tablet_mods();
                expect("held, Shift is held for the tool", self.input.mods.shift_key() && self.doc.opts.tablet.held_shift);
                self.check_touch(20, at, TouchPhase::Ended);
                self.tablet_mods();
                expect("a quick tap latches it", self.doc.opts.tablet.shift && self.input.mods.shift_key());
                self.check_touch(21, at, TouchPhase::Started);
                self.check_touch(21, at, TouchPhase::Ended);
                self.tablet_mods();
                expect("a second tap lets it go", !self.doc.opts.tablet.shift && !self.input.mods.shift_key());
                // A real Shift held stays held through the button's.
                self.input.tablet.keys = ModifiersState::SHIFT;
                self.input.mods = ModifiersState::SHIFT;
                self.doc.opts.tablet.shift = true;
                self.tablet_mods();
                self.doc.opts.tablet.shift = false;
                self.tablet_mods();
                expect("the real key is not let go with the button", self.input.mods.shift_key());
                self.input.tablet.keys = ModifiersState::empty();
                self.input.mods = ModifiersState::empty();
                self.doc.opts.tablet.add_select = true;
                self.tablet_mods();
                expect("Add to Selection is Ctrl for Transform", self.input.mods.control_key());
                self.doc.opts.tablet.add_select = false;
                self.tablet_mods();
                expect("and lets go of it", !self.input.mods.control_key());
                // Box, while mask painting.
                self.set_tool(Tool::Sculpt);
                self.doc.sculptor.settings.mask_mode = true;
                self.doc.opts.tablet.box_mask = true;
                self.tablet_mods();
                expect("with Box lit a drag masks a box", self.mask_box_takes_press(MouseButton::Left));
                let size = self.window.inner_size();
                let middle = Vec2::new(size.width as f32, size.height as f32) * 0.5;
                self.check_touch(22, middle - Vec2::splat(80.0), TouchPhase::Started);
                expect("and the pen draws it", self.input.mask_box.is_some());
                self.check_touch(22, middle + Vec2::splat(80.0), TouchPhase::Moved);
                self.check_touch(22, middle + Vec2::splat(80.0), TouchPhase::Ended);
                expect("let go, the box is done", self.input.mask_box.is_none() && self.input.drag == Drag::None);
                self.doc.opts.tablet.box_mask = false;
                self.tablet_mods();
                expect("Box off, a drag paints again", !self.mask_box_takes_press(MouseButton::Left));
                self.doc.sculptor.settings.mask_mode = false;
                self.set_tool(Tool::SSpheres);
            }
            9 => {
                // The pen held still with a tool up (SSpheres) is a right-click.
                let size = self.window.inner_size();
                let corner = Vec2::new(size.width as f32 * 0.42, size.height as f32 * 0.82);
                expect("the pen held at an empty place waits", self.check_touch_taken_by_hold(30, corner, TouchPhase::Started));
                expect("its ring shows", self.doc.opts.tablet.hold.is_some());
                if let Some(hold) = &mut self.input.tablet.hold {
                    hold.since -= HOLD;
                }
                let before = self.input.tablet.right_clicks;
                self.tablet_hold_frame();
                expect("held long enough, it right-clicks", self.input.tablet.right_clicks == before + 1 && self.doc.opts.tablet.hold.is_none());
                self.check_touch(30, corner, TouchPhase::Ended);
                expect("and its lift is nothing more", self.input.tablet.hold.is_none() && self.input.drag == Drag::None);
                // A quick tap goes to the tool as a tap.
                self.check_touch(31, corner, TouchPhase::Started);
                self.check_touch(31, corner, TouchPhase::Ended);
                expect("a quick tap is a tap", self.input.tablet.right_clicks == before + 1 && self.input.drag == Drag::None && self.input.pen_touch.is_none());
                // A drag goes to the tool from where it landed.
                self.check_touch(32, corner, TouchPhase::Started);
                self.check_touch(32, corner + Vec2::new(60.0, 0.0), TouchPhase::Moved);
                let drag = self.input.drag;
                expect(&format!("a drag goes to the tool from where it landed ({drag:?})"), drag != Drag::None && self.input.tablet.hold.is_none());
                self.check_touch(32, corner + Vec2::new(60.0, 0.0), TouchPhase::Ended);
                self.set_tool(Tool::Sculpt);
                // Two finger taps on empty space frame the model.
                self.finger_tapped(corner);
                let waiting = self.input.tablet.last_tap.is_some();
                self.finger_tapped(corner + Vec2::splat(5.0));
                expect("a double tap on empty space is taken as one", waiting && self.input.tablet.last_tap.is_none());
                self.doc.opts.tablet.popup = Popup::Mesh;
            }
            10 => self.doc.opts.tablet.popup = Popup::View,
            11 => self.doc.opts.tablet.popup = Popup::Brush,
            12 => self.doc.opts.tablet.popup = Popup::Mirror,
            13 => {
                expect("the Mesh, View, Brush and Mirror windows drew", true);
                self.doc.opts.tablet.popup = Popup::None;
                return true;
            }
            _ => return true,
        }
        false
    }
}
