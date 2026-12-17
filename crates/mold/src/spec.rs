//! Reproducible `.moldspec.json` export & import for mold settings and user channels.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::channels::Channel;
use crate::settings::MoldSettings;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MoldSpec {
    pub version: u32,
    pub settings: MoldSettings,
    pub channels: Vec<Channel>,
}

impl MoldSpec {
    pub const CURRENT_VERSION: u32 = 1;

    pub fn new(settings: MoldSettings, channels: Vec<Channel>) -> Self {
        Self { version: Self::CURRENT_VERSION, settings, channels }
    }

    pub fn to_json_pretty(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("Failed to serialize mold spec: {e}"))
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| format!("Failed to parse mold spec: {e}"))
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        let json = self.to_json_pretty()?;
        std::fs::write(path, json).map_err(|e| format!("Failed to write {}: {e}", path.display()))
    }

    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        Self::from_json(&text)
    }
}
