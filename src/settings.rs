//! Persistent user preferences (stored as JSON in the platform config dir).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    /// Discord Rich Presence on/off (on by default, fully automatic).
    pub discord_presence: bool,
    pub output_device: Option<String>,
    pub input_device: Option<String>,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            discord_presence: true,
            output_device: None,
            input_device: None,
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
