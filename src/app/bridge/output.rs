//! The Claude bridge's output and file commands: Check for Printing, Send to
//! Blender, Import, Import Alpha, Save, New Scene and the older versions. The
//! catalogue entries are in `agent/catalogue/output.rs`.
//!
//! None of them opens a file box: where the button would ask for a file, the
//! command takes a path, as `open_file` and `save_file` do.

use sculpt_toolkit::Loss;
use serde_json::Value;

use super::{flag, saved_words};
use crate::app::{Action, Running};
use crate::ui::question::listed;

impl Running {
    pub(super) fn outputs_command(&mut self, name: &str, args: &Value) -> Option<Result<String, String>> {
        Some(match name {
            "checkforprinting" => {
                self.act(Action::CheckForPrinting);
                // The answer is the findings, good news or not.
                Ok(self.ui.status.0.clone())
            }
            "sendtoblender" => match self.blender_can_be_reached() {
                Ok(()) => self.reported(|app| app.act(Action::SendToBlender)),
                Err(why) => Err(why),
            },
            "importfile" => self.import_call(args),
            "importalpha" => match Self::path_named(args, "path") {
                Ok((path, _)) if !path.is_file() => Err(format!("There is no file at {}.", path.display())),
                Ok((path, _)) => self.reported(|app| app.import_alpha(&path)),
                Err(why) => Err(why),
            },
            "save" => self.save_call(),
            "newscene" => self.new_scene_call(args),
            "olderversions" => Ok(self.older_listed_for_agent().to_string()),
            "openolderversion" => match Self::path_named(args, "path") {
                Ok((path, _)) => self.open_older_for_agent(path, flag(args, "add").unwrap_or(false)),
                Err(why) => Err(why),
            },
            _ => return None,
        })
    }

    fn import_call(&mut self, args: &Value) -> Result<String, String> {
        let (path, extension) = Self::path_named(args, "path")?;
        if !matches!(extension.as_str(), "sclp" | "sculpt") && !crate::io::MODEL_EXTENSIONS.contains(&extension.as_str()) {
            return Err(format!("Import takes .sclp files (and .sculpt files from the Unity app) and {}.", crate::io::model_types()));
        }
        if !path.is_file() {
            return Err(format!("There is no file at {}.", path.display()));
        }
        // Added to the scene, whatever the file is: the scene and its file stay.
        self.reported(|app| {
            app.load(path, false);
            app.behind_wait();
        })
    }

    fn save_call(&mut self) -> Result<String, String> {
        let Some(path) = self.doc.path.clone() else {
            return Err("This scene has no file yet. save_file with a path ending in .sclp gives it one.".into());
        };
        if crate::unity_import::is_unity(&path) {
            return Err("This scene came from the Unity app, whose files are never saved over. save_file with a new .sclp path keeps it.".into());
        }
        self.save_scene(&path)?;
        let message = saved_words(&path, &self.saved_note(), false);
        self.status(message.clone(), true);
        Ok(message)
    }

    fn new_scene_call(&mut self, args: &Value) -> Result<String, String> {
        if !flag(args, "discard").unwrap_or(false) {
            let lost = self.scaffolds_at_risk(Loss::SceneReplaced);
            if !lost.is_empty() {
                return Err(format!(
                    "A new scene would put the scene aside and lose work that is in no file, which saving does not \
                     keep: {}. Nothing was changed. Ask the user what to do with it first; if the user says it can \
                     go, call new_scene again with discard: true.",
                    listed(&lost)
                ));
            }
            if self.unsaved() {
                return Err("The scene has unsaved changes, which a new scene would put aside (Undo brings the scene back, but its file is not written). \
                            Save first (save, or save_file with a .sclp path), or if the user says they can go, call new_scene again with discard: true."
                    .into());
            }
        }
        let before = self.doc.history.steps().0;
        let said = self.reported(|app| app.new_scene());
        // A refusal (a background job at work) says so; otherwise there is a fresh scene.
        match said {
            Ok(text) if text == "Done." || self.doc.history.steps().0 != before => Ok("A new scene is open.".into()),
            other => other,
        }
    }
}
