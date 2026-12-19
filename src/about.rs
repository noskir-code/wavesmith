//! "About" information, read from `assets/about.ini` (compiled in).
//!
//! The file is plain `Key = Value` lines so it can be edited by hand; see the
//! comments at its top.

use std::sync::OnceLock;

const SOURCE: &str = include_str!("../assets/about.ini");

pub struct About {
    /// Every non-empty entry, in file order.
    pub entries: Vec<(String, String)>,
}

impl About {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }

    /// Entries shown in the details list (everything except the header fields).
    pub fn details(&self) -> impl Iterator<Item = &(String, String)> {
        self.entries
            .iter()
            .filter(|(k, _)| !["name", "version", "edition", "description"].contains(&k.to_lowercase().as_str()))
    }

    pub fn name(&self) -> &str {
        self.get("Name").unwrap_or("Wavesmith")
    }

    pub fn version(&self) -> &str {
        self.get("Version").unwrap_or(env!("CARGO_PKG_VERSION"))
    }

    /// "Version 0.1.0 — Community Edition"
    pub fn version_line(&self) -> String {
        match self.get("Edition") {
            Some(e) => format!("Version {} — {e}", self.version()),
            None => format!("Version {}", self.version()),
        }
    }
}

pub fn parse(src: &str) -> About {
    let entries = src
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with(';'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect();
    About { entries }
}

pub fn get() -> &'static About {
    static ABOUT: OnceLock<About> = OnceLock::new();
    ABOUT.get_or_init(|| parse(SOURCE))
}

#[cfg(test)]
mod tests {
    #[test]
    fn about_file_parses() {
        let a = super::get();
        assert!(!a.name().is_empty());
        assert!(!a.version().is_empty());
        let t = super::parse("# c\nName = X\nVersion=2.0\nEmpty =\nCreator = Me = You\n");
        assert_eq!(t.name(), "X");
        assert_eq!(t.version_line(), "Version 2.0");
        assert_eq!(t.get("creator"), Some("Me = You"));
        assert!(t.get("Empty").is_none());
        assert_eq!(t.details().count(), 1);
    }
}
