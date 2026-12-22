//! Persistent user preferences (stored as JSON in the platform config dir).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    /// Discord Rich Presence on/off (on by default, fully automatic).
    pub discord_presence: bool,
    pub output_device: Option<String>,
    pub input_device: Option<String>,
    /// Folders shown in the Samples explorer.
    pub sample_folders: Vec<std::path::PathBuf>,
    /// Samples starred in the Samples explorer.
    pub sample_favorites: Vec<std::path::PathBuf>,
    /// Pinnacle Studio-style workflow bar (easy mode).
    pub workflow_bar: bool,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            discord_presence: true,
            output_device: None,
            input_device: None,
            sample_folders: vec![],
            sample_favorites: vec![],
            workflow_bar: true,
        }
    }
}

fn path() -> std::path::PathBuf {
    crate::platform::config_dir().join("settings.json")
}

impl UserSettings {
    pub fn load() -> Self {
        std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        let p = path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(t) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, t);
        }
    }

}
