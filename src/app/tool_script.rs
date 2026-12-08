//! The scripted timelapse (`--demo-timelapse`) with a tool in the hand
//! instead of the brush, to see that a tool at work is filmed.
//!
//! `SCULPT_DEMO_CAMERA=tool` swaps the four brush strokes for four drags of
//! the pointer, as the tool that is up would be given them, with the same rests
//! between; `SCULPT_DEMO_TOOL` names the tool (the Tube by default). The
//! pointer goes through the handlers a person's does, so what comes out of the
//! tool is what a person would get. See timelapse/tool_use.rs for what counts.

use glam::Vec2;
use winit::event::MouseButton;

use super::Running;

/// The tool the scripted session uses, if it uses one.
fn scripted_tool() -> Option<String> {
    std::env::var("SCULPT_DEMO_CAMERA")
        .is_ok_and(|v| v == "tool")
        .then(|| std::env::var("SCULPT_DEMO_TOOL").unwrap_or_else(|_| "tube".into()))
}

impl Running {
    /// Brings the scripted session's tool up, if it has one.
    pub(super) fn script_tool_up(&mut self) {
        if let Some(id) = scripted_tool() {
            self.tools_demo(&format!("{id}:"));
        }
    }

    /// Step `step` of a scripted drag from `from` to `to` (pixels from the
    /// middle of a 900 px high view), `last` being the step it lets go on.
    /// False when the session is not using a tool, which leaves it to the
    /// brush.
    pub(super) fn script_tool_drag(&mut self, step: u32, last: u32, from: Vec2, to: Vec2) -> bool {
        if scripted_tool().is_none() {
            return false;
        }
        let k = self.view.size.y / 900.0;
        let centre = self.view.size * 0.5;
        let at = |step: u32| centre + from.lerp(to, step as f32 / last.max(1) as f32) * k;
        self.input.inside = true;
        if step == 0 {
            self.pointer_moved(at(0), None);
            self.pointer_pressed(MouseButton::Left, None);
        } else if step < last {
            self.pointer_moved(at(step), None);
        } else {
            self.pointer_moved(at(last), None);
            self.pointer_released(MouseButton::Left);
        }
        true
    }
}
