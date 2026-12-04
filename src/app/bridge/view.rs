//! The Claude bridge's view commands: the lens, the axis views, framing, Home
//! and orthographic. The catalogue entries are in `agent/catalogue/view.rs`.
//!
//! The view's buttons glide the camera over a third of a second. A reply is
//! given once the glide is over, so a screenshot taken straight afterwards
//! shows where it went (as `set_camera` does).

use serde_json::Value;

use super::{flag, key, num, text};
use crate::app::{Action, Running};

impl Running {
    /// Lets any turn or glide the camera has under way run to its end.
    fn settle_camera(&mut self) {
        for _ in 0..8 {
            if !self.doc.camera.update(1.0) {
                break;
            }
        }
        self.sync_view();
    }

    pub(super) fn view_command(&mut self, name: &str, args: &Value) -> Option<Result<String, String>> {
        Some(match name {
            "viewlens" => {
                let fov = match (num(args, "mm"), num(args, "degrees")) {
                    (Some(mm), _) if mm > 0.0 => crate::camera::fov_of_lens(mm),
                    (None, Some(degrees)) => degrees,
                    _ => return Some(Err("view_lens needs mm (such as 50) or degrees.".into())),
                };
                self.sync_view();
                self.act(Action::Lens(fov));
                self.settle_camera();
                Ok(self.camera_state().to_string())
            }
            "viewsnap" => {
                self.sync_view();
                let quarter = (self.doc.camera.yaw / 90.0).round() * 90.0;
                let (yaw, pitch) = match text(args, "view").map(key).as_deref() {
                    Some("front") => (0.0, 0.0),
                    Some("back") => (180.0, 0.0),
                    Some("right") => (-90.0, 0.0),
                    Some("left") => (90.0, 0.0),
                    Some("top") => (quarter, 90.0),
                    Some("bottom") => (quarter, -90.0),
                    _ => return Some(Err("view is required: front, back, left, right, top or bottom.".into())),
                };
                self.act(Action::Snap(yaw, pitch));
                self.settle_camera();
                Ok(self.camera_state().to_string())
            }
            "viewframe" => {
                self.sync_view();
                self.act(Action::Frame);
                self.settle_camera();
                Ok(self.camera_state().to_string())
            }
            "viewhome" => {
                self.sync_view();
                self.act(Action::HomeView);
                self.settle_camera();
                Ok(self.camera_state().to_string())
            }
            "viewortho" => {
                self.sync_view();
                let want = flag(args, "on").unwrap_or(!self.doc.camera.ortho);
                if want != self.doc.camera.ortho {
                    self.act(Action::ToggleOrtho);
                }
                self.settle_camera();
                Ok(self.camera_state().to_string())
            }
            _ => return None,
        })
    }
}
