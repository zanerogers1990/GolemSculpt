//! Sun & Sky's sky (look/sky.rs) where an HDRI goes: the renderer shows it
//! in place of the user's HDRI for as long as Sun & Sky is on, made afresh
//! only when Time of Day or Haze changes, and puts the HDRI back as it was
//! when Sun & Sky goes off (env.rs keeps it aside meanwhile).

use super::{Gpu, Renderer};
use crate::look::Look;

impl Renderer {
    /// The sky shown if `look` has Sun & Sky on, the HDRI if not: before
    /// anything of a frame is drawn.
    pub(super) fn sync_sky(&mut self, gpu: &Gpu, look: &Look) {
        let before = self.env.generation;
        if look.sky.on {
            let sky = look.sky.tidied();
            self.env.show_sky(gpu, sky.picture_key(), || crate::look::sky::sky_picture(&sky));
        } else if self.env.sky_shown.is_some() {
            self.env.hide_sky(gpu);
        }
        if self.env.generation != before {
            // As a new HDRI does (`set_hdri`).
            self.scene_dirty = true;
        }
    }
}
