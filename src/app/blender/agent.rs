//! What the Claude bridge needs of Send to Blender: to know, before the
//! button's own routine runs, whether it would put up a file box (it asks
//! where Blender is when it cannot find it), which nothing scripted may do.

use super::{OPENING, Running, blender_is_open, find_blender, process_is_running};

impl Running {
    /// Whether Send to Blender could go ahead without asking the user anything:
    /// a Blender with the link is open (or opening), or one is found to start.
    /// `Err` says what to tell the user.
    pub(in crate::app) fn blender_can_be_reached(&self) -> Result<(), String> {
        let Some(folder) = self.blender.folder.as_deref() else {
            return Err("This run of GolemSculpt keeps no settings folder, so it has no link to Blender.".into());
        };
        let opening = self.blender.opening.is_some_and(|(pid, at)| at.elapsed() < OPENING && process_is_running(pid));
        if self.blender.scripted || blender_is_open(folder) || opening || find_blender(folder).is_some() {
            return Ok(());
        }
        Err("GolemSculpt does not know where Blender is, and asking would put a file box on the user's screen. \
             Nothing was sent. The user presses Send to Blender once and shows it blender.exe; after that this \
             command works."
            .into())
    }
}
