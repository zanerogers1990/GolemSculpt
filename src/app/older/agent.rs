//! The Older Versions window as the Claude bridge uses it: the listing as
//! data, and a version brought back by the path the listing gave, with no
//! window opened.

use serde_json::{Value, json};

use super::Running;
use crate::ui::older::{Group, Row};

fn row(row: &Row) -> Value {
    json!({ "path": row.file.display().to_string(), "when": row.when, "what": row.what })
}

fn group(group: &Group) -> Value {
    json!({ "file": group.title, "folder": group.folder, "is_this_scene": group.current, "copies": group.rows.iter().map(row).collect::<Vec<_>>() })
}

impl Running {
    /// What the window would list: the scene's earlier saves, newest first, and
    /// the recovery copies kept, one list per file. The window is not left open.
    pub(in crate::app) fn older_listed_for_agent(&mut self) -> Value {
        self.older_versions_action();
        let Some(listing) = self.ui.older.open.take() else { return json!({ "saves": [], "recovery_copies": [] }) };
        json!({
            "scene_file": listing.document.map(|d| d.display().to_string()),
            "saves": listing.saves.iter().map(row).collect::<Vec<_>>(),
            "recovery_copies": listing.copies.iter().map(group).collect::<Vec<_>>(),
            "replacing_the_scene_is_allowed": listing.can_replace,
        })
    }

    /// Brings back a version the listing gave. A path the listing did not give
    /// is turned down, so this cannot be made to open any file.
    pub(in crate::app) fn open_older_for_agent(&mut self, file: std::path::PathBuf, add: bool) -> Result<String, String> {
        self.older_versions_action();
        self.ui.older.open = None;
        if !self.older.listed.iter().any(|(listed, _)| *listed == file) {
            return Err(format!("{} is not one of the older versions older_versions lists.", file.display()));
        }
        self.reported(|app| {
            app.open_older(file, add);
            app.behind_wait();
        })
    }
}
