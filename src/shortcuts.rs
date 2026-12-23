//! Editable keyboard shortcuts.
//!
//! Every command has up to two key chords (primary + alternate). The user's
//! bindings are saved as `shortcuts.json` in the config directory; commands
//! missing from the file use their defaults.

use std::collections::BTreeMap;

use egui::Key;

/// A key plus modifiers, e.g. `Ctrl+Shift+S`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    /// Lower-case character ("s", "=", "1") or a named key ("Space", "F5", "Left").
    pub key: String,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Chord {
    /// Builds a chord from a key press.
    pub fn from_event(key: Key, mods: egui::Modifiers) -> Option<Self> {
        let key = key_to_str(key)?;
        Some(Self { key, ctrl: mods.command, shift: mods.shift, alt: mods.alt })
    }

    /// Parses "Ctrl+Shift+S", "Space", "F5", "Ctrl+=".
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let mut c = Self { key: String::new(), ctrl: false, shift: false, alt: false };
        // the key itself may be "+" ("Ctrl++")
        let (mods, key) = match s.strip_suffix("++") {
            Some(m) => (m, "+"),
            None => match s.rsplit_once('+') {
                Some((m, k)) if !k.is_empty() => (m, k),
                _ => ("", s),
            },
        };
        for m in mods.split('+').filter(|m| !m.is_empty()) {
            match m.trim().to_lowercase().as_str() {
                "ctrl" | "cmd" | "command" => c.ctrl = true,
                "shift" => c.shift = true,
                "alt" | "option" => c.alt = true,
                _ => return None,
            }
        }
        let key = key.trim();
        c.key = if key.chars().count() == 1 {
            key.to_lowercase()
        } else {
            NAMED.iter().find(|n| n.eq_ignore_ascii_case(key)).map(|n| n.to_string())?
        };
        Some(c)
    }

    /// Single printable character without modifier keys (could be a note on the typing keyboard).
    pub fn is_plain_char(&self) -> bool {
        !self.ctrl && !self.alt && self.key.chars().count() == 1
    }
}

impl std::fmt::Display for Chord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.ctrl {
            f.write_str(if cfg!(target_os = "macos") { "Cmd+" } else { "Ctrl+" })?;
        }
        if self.alt {
            f.write_str("Alt+")?;
        }
        if self.shift {
            f.write_str("Shift+")?;
        }
        if self.key.chars().count() == 1 { f.write_str(&self.key.to_uppercase()) } else { f.write_str(&self.key) }
    }
}

/// Named keys accepted in key chords.
const NAMED: &[&str] = &[
    "Space", "Enter", "Tab", "Esc", "Backspace", "Del", "Insert", "Home", "End", "PageUp", "PageDown", "Left", "Right", "Up",
    "Down", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
];

/// Key name used in chords: a lower-case character ("s", "=", "1") or a named key.
fn key_to_str(key: Key) -> Option<String> {
    let s = match key {
        Key::Escape => "Esc",
        Key::Delete => "Del",
        Key::Minus => "-",
        Key::Plus => "+",
        Key::Equals => "=",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Slash => "/",
        Key::Backslash => "\\",
        Key::Semicolon => ";",
        Key::Quote => "'",
        Key::Backtick => "`",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        k => k.name(),
    };
    if s.chars().count() == 1 {
        return Some(s.to_lowercase());
    }
    NAMED.iter().find(|n| **n == s).map(|n| n.to_string())
}

/// A key press or release, as delivered to `App::update`.
#[derive(Clone, Debug)]
pub struct KeyInput {
    pub chord: Chord,
    pub pressed: bool,
    pub repeat: bool,
}

/// Every command that can be bound to a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cmd {
    NewProject,
    OpenProject,
    Save,
    SaveAs,
    ImportAudio,
    ImportMidi,
    ExportAudio,
    ExportMidi,
    Quit,
    Undo,
    Redo,
    Copy,
    Paste,
    Duplicate,
    Delete,
    Split,
    Quantize,
    MuteClip,
    AddAudioTrack,
    PlayStop,
    Record,
    GoToStart,
    GoToEnd,
    CursorBeatBack,
    CursorBeatForward,
    CursorBarBack,
    CursorBarForward,
    Loop,
    Metronome,
    Panic,
    ToolDraw,
    ToolSelect,
    ToolErase,
    ToolSplit,
    ZoomIn,
    ZoomOut,
    Explorer,
    Samples,
    Mixer,
    PluginManager,
    ClipEditor,
    PianoRoll,
    ChannelRack,
    ToggleDock,
    TypingKeyboard,
    Settings,
    Shortcuts,
    About,
}

pub struct CmdInfo {
    pub cmd: Cmd,
    /// Stable id used in `shortcuts.json`.
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub defaults: &'static [&'static str],
}

macro_rules! cmds {
    ($( $cmd:ident, $id:literal, $label:literal, $cat:literal, [$($d:literal),*] ;)*) => {
        pub const COMMANDS: &[CmdInfo] = &[ $( CmdInfo { cmd: Cmd::$cmd, id: $id, label: $label, category: $cat, defaults: &[$($d),*] } ),* ];
    };
}

cmds! {
    NewProject, "new_project", "New Project", "File", ["Ctrl+N"];
    OpenProject, "open_project", "Open Project...", "File", ["Ctrl+O"];
    Save, "save", "Save", "File", ["Ctrl+S"];
    SaveAs, "save_as", "Save As...", "File", ["Ctrl+Shift+S"];
    ImportAudio, "import_audio", "Import Audio...", "File", ["Ctrl+I"];
    ImportMidi, "import_midi", "Import MIDI File...", "File", [];
    ExportAudio, "export_audio", "Render / Export Audio...", "File", ["Ctrl+E"];
    ExportMidi, "export_midi", "Export MIDI File...", "File", [];
    Quit, "quit", "Quit", "File", ["Ctrl+Q"];
    Undo, "undo", "Undo", "Edit", ["Ctrl+Z"];
    Redo, "redo", "Redo", "Edit", ["Ctrl+Y", "Ctrl+Shift+Z"];
    Copy, "copy", "Copy Clip", "Edit", ["Ctrl+C"];
    Paste, "paste", "Paste Clip at Cursor", "Edit", ["Ctrl+V"];
    Duplicate, "duplicate", "Duplicate Clip", "Edit", ["Ctrl+D"];
    Delete, "delete", "Delete Clip", "Edit", ["Del", "Backspace"];
    Split, "split", "Split at Cursor", "Edit", ["S"];
    Quantize, "quantize", "Quantize Notes", "Edit", ["Q"];
    MuteClip, "mute_clip", "Mute/Unmute Clip", "Edit", [];
    AddAudioTrack, "add_audio_track", "Add Audio Track", "Edit", ["Ctrl+T"];
    PlayStop, "play_stop", "Play / Stop", "Transport", ["Space"];
    Record, "record", "Record", "Transport", ["R"];
    GoToStart, "go_to_start", "Go to Start", "Transport", ["Home"];
    GoToEnd, "go_to_end", "Go to End", "Transport", ["End"];
    CursorBeatBack, "cursor_beat_back", "Cursor Back One Beat", "Transport", ["Left"];
    CursorBeatForward, "cursor_beat_forward", "Cursor Forward One Beat", "Transport", ["Right"];
    CursorBarBack, "cursor_bar_back", "Cursor Back One Bar", "Transport", ["Ctrl+Left", "PageUp"];
    CursorBarForward, "cursor_bar_forward", "Cursor Forward One Bar", "Transport", ["Ctrl+Right", "PageDown"];
    Loop, "loop", "Loop Playback", "Transport", ["L"];
    Metronome, "metronome", "Metronome", "Transport", ["M"];
    Panic, "panic", "All Notes Off (Panic)", "Transport", ["Esc"];
    ToolDraw, "tool_draw", "Draw Tool", "Tools & View", ["1"];
    ToolSelect, "tool_select", "Select Tool", "Tools & View", ["2"];
    ToolErase, "tool_erase", "Erase Tool", "Tools & View", ["3"];
    ToolSplit, "tool_split", "Split Tool", "Tools & View", ["4"];
    ZoomIn, "zoom_in", "Zoom In", "Tools & View", ["=", "+"];
    ZoomOut, "zoom_out", "Zoom Out", "Tools & View", ["-"];
    Explorer, "explorer", "Explorer", "Windows", ["F4"];
    Samples, "samples", "Samples Explorer", "Windows", ["Ctrl+B"];
    Mixer, "mixer", "Mixing Console", "Windows", ["F9"];
    PluginManager, "plugin_manager", "Plug-In Manager", "Windows", ["F8"];
    ClipEditor, "clip_editor", "Clip Editor", "Windows", ["F3"];
    PianoRoll, "piano_roll", "Piano Roll", "Windows", ["F7", "F6"];
    ChannelRack, "channel_rack", "Channel Rack", "Windows", ["F5"];
    ToggleDock, "toggle_dock", "Show/Hide Docked Windows", "Windows", ["F2"];
    TypingKeyboard, "typing_keyboard", "Typing Keyboard to Piano", "Options", ["Ctrl+K"];
    Settings, "settings", "Settings...", "Options", ["Ctrl+,"];
    Shortcuts, "shortcuts", "Settings: Keyboard Shortcuts", "Options", ["Ctrl+Shift+K"];
    About, "about", "About Wavesmith", "Help", ["F1"];
}

pub const CATEGORIES: &[&str] = &["File", "Edit", "Transport", "Tools & View", "Windows", "Options", "Help"];

pub fn info(cmd: Cmd) -> &'static CmdInfo {
    COMMANDS.iter().find(|c| c.cmd == cmd).expect("every command is listed")
}

/// Mouse gestures (not rebindable; shown in the editor for reference).
pub const MOUSE_HINTS: &[(&str, &str)] = &[
    ("Click ruler / empty lane", "Place the cursor exactly there (Shift: snap to grid)"),
    ("Ruler top half", "Drag to set the loop region"),
    ("Ctrl+Wheel", "Zoom   (Shift+Wheel: scroll horizontally)"),
    ("Double-click clip", "Open in piano roll / audio editor"),
    ("Drag clip edges", "Trim; audio loops repeat when extended (Acid style)"),
    ("Shift+drag clip", "Move / trim without snapping"),
    ("Right-click", "Delete clip / note"),
];

pub const SLOTS: usize = 2;

#[derive(Clone, Debug)]
pub struct Keymap {
    pub map: BTreeMap<Cmd, [Option<Chord>; SLOTS]>,
}

fn defaults_of(info: &CmdInfo) -> [Option<Chord>; SLOTS] {
    let mut out: [Option<Chord>; SLOTS] = Default::default();
    for (slot, d) in out.iter_mut().zip(info.defaults) {
        *slot = Chord::parse(d);
    }
    out
}

impl Default for Keymap {
    fn default() -> Self {
        Self { map: COMMANDS.iter().map(|i| (i.cmd, defaults_of(i))).collect() }
    }
}

fn path() -> std::path::PathBuf {
    crate::platform::config_dir().join("shortcuts.json")
}

impl Keymap {
    pub fn load() -> Self {
        let mut km = Self::default();
        let Some(saved) = std::fs::read_to_string(path())
            .ok()
            .and_then(|t| serde_json::from_str::<BTreeMap<String, Vec<String>>>(&t).ok())
        else {
            return km;
        };
        for info in COMMANDS {
            if let Some(list) = saved.get(info.id) {
                let mut slots: [Option<Chord>; SLOTS] = Default::default();
                for (s, txt) in slots.iter_mut().zip(list) {
                    *s = Chord::parse(txt);
                }
                km.map.insert(info.cmd, slots);
            }
        }
        km
    }

    pub fn save(&self) {
        let out: BTreeMap<&str, Vec<String>> = COMMANDS
            .iter()
            .map(|i| {
                let slots = self.map.get(&i.cmd).cloned().unwrap_or_default();
                (i.id, slots.iter().map(|c| c.as_ref().map(|c| c.to_string()).unwrap_or_default()).collect())
            })
            .collect();
        let p = path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(t) = serde_json::to_string_pretty(&out) {
            let _ = std::fs::write(p, t);
        }
    }

    pub fn get(&self, cmd: Cmd, slot: usize) -> Option<&Chord> {
        self.map.get(&cmd).and_then(|s| s.get(slot)).and_then(|c| c.as_ref())
    }

    /// Text for menus: the primary binding (or the alternate if only that is set).
    pub fn label(&self, cmd: Cmd) -> String {
        (0..SLOTS).find_map(|s| self.get(cmd, s)).map(|c| c.to_string()).unwrap_or_default()
    }

    /// Command bound to a chord. Punctuation typed with Shift ("+") also matches
    /// a binding written without it.
    pub fn lookup(&self, chord: &Chord) -> Option<Cmd> {
        let find = |c: &Chord| self.map.iter().find(|(_, s)| s.iter().flatten().any(|x| x == c)).map(|(cmd, _)| *cmd);
        find(chord).or_else(|| {
            let punct = chord.key.chars().count() == 1 && !chord.key.chars().all(char::is_alphanumeric);
            (punct && chord.shift).then(|| Chord { shift: false, ..chord.clone() }).and_then(|c| find(&c))
        })
    }

    /// Binds a chord to a command slot; returns the command it was taken from, if any.
    pub fn assign(&mut self, cmd: Cmd, slot: usize, chord: Chord) -> Option<Cmd> {
        let mut taken = None;
        for (other, slots) in self.map.iter_mut() {
            for s in slots.iter_mut() {
                if s.as_ref() == Some(&chord) {
                    *s = None;
                    if *other != cmd {
                        taken = Some(*other);
                    }
                }
            }
        }
        if let Some(slots) = self.map.get_mut(&cmd) {
            slots[slot.min(SLOTS - 1)] = Some(chord);
        }
        taken
    }

    pub fn clear(&mut self, cmd: Cmd, slot: usize) {
        if let Some(s) = self.map.get_mut(&cmd).and_then(|s| s.get_mut(slot)) {
            *s = None;
        }
    }

    pub fn is_default(&self, cmd: Cmd) -> bool {
        self.map.get(&cmd) == Some(&defaults_of(info(cmd)))
    }

    /// Restores one command's defaults, removing those chords from other commands.
    pub fn reset(&mut self, cmd: Cmd) {
        let defs = defaults_of(info(cmd));
        for (slot, d) in defs.iter().enumerate() {
            match d {
                Some(c) => {
                    self.assign(cmd, slot, c.clone());
                }
                None => self.clear(cmd, slot),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_parse_and_print() {
        for s in ["Ctrl+Shift+S", "Space", "F5", "Del", "Ctrl+=", "Ctrl++", "Left", "Ctrl+,", "1"] {
            let c = Chord::parse(s).unwrap_or_else(|| panic!("{s}"));
            let again = Chord::parse(&c.to_string().replace("Cmd+", "Ctrl+")).unwrap();
            assert_eq!(c, again, "{s}");
        }
        assert_eq!(Chord::parse("Ctrl++").unwrap().key, "+");
        assert!(Chord::parse("Hyper+X").is_none());
    }

    #[test]
    fn defaults_are_unique_and_reassignment_moves_keys() {
        let mut seen = std::collections::HashSet::new();
        for i in COMMANDS {
            for d in i.defaults {
                let c = Chord::parse(d).unwrap_or_else(|| panic!("bad default {d}"));
                assert!(seen.insert(c), "duplicate default {d}");
            }
        }
        let mut km = Keymap::default();
        let space = Chord::parse("Space").unwrap();
        assert_eq!(km.lookup(&space), Some(Cmd::PlayStop));
        assert_eq!(km.assign(Cmd::Record, 1, space.clone()), Some(Cmd::PlayStop));
        assert_eq!(km.lookup(&space), Some(Cmd::Record));
        assert!(km.get(Cmd::PlayStop, 0).is_none());
        km.reset(Cmd::PlayStop);
        assert_eq!(km.lookup(&space), Some(Cmd::PlayStop));
        assert!(km.is_default(Cmd::PlayStop));
        // "+" typed with shift finds the "+"/"=" zoom binding
        let plus = Chord { key: "+".into(), ctrl: false, shift: true, alt: false };
        assert_eq!(km.lookup(&plus), Some(Cmd::ZoomIn));
    }
}
