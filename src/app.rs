//! Application state and messages.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use iced::widget::canvas;
use iced::{Subscription, Task, Theme, keyboard};

use crate::audio::{AudioSource, EditOp, ExportFormat};
use crate::engine::Engine;
use crate::midi::MidiInputs;
use crate::model::{AudioPool, Clip, Id, Project, TrackKind};
use crate::plugin::PluginInfo;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Draw,
    Select,
    Erase,
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Snap {
    Off,
    Bar,
    Half,
    Beat,
    Eighth,
    Sixteenth,
    ThirtySecond,
    Triplet,
}

impl Snap {
    pub const ALL: [Snap; 8] =
        [Snap::Off, Snap::Bar, Snap::Half, Snap::Beat, Snap::Eighth, Snap::Sixteenth, Snap::ThirtySecond, Snap::Triplet];

    /// Grid step in beats (None = no snapping).
    pub fn step(self, beats_per_bar: f64) -> Option<f64> {
        match self {
            Snap::Off => None,
            Snap::Bar => Some(beats_per_bar),
            Snap::Half => Some(2.0),
            Snap::Beat => Some(1.0),
            Snap::Eighth => Some(0.5),
            Snap::Sixteenth => Some(0.25),
            Snap::ThirtySecond => Some(0.125),
            Snap::Triplet => Some(1.0 / 3.0),
        }
    }

    pub fn apply(self, beat: f64, bpb: f64) -> f64 {
        match self.step(bpb) {
            Some(s) => (beat / s).round() * s,
            None => beat,
        }
    }

    pub fn floor(self, beat: f64, bpb: f64) -> f64 {
        match self.step(bpb) {
            Some(s) => (beat / s + 1e-9).floor() * s,
            None => beat,
        }
    }
}

impl std::fmt::Display for Snap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Snap::Off => "Snap: Off",
            Snap::Bar => "Snap: Bar",
            Snap::Half => "Snap: 1/2",
            Snap::Beat => "Snap: Beat",
            Snap::Eighth => "Snap: 1/8",
            Snap::Sixteenth => "Snap: 1/16",
            Snap::ThirtySecond => "Snap: 1/32",
            Snap::Triplet => "Snap: 1/4T",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dock {
    Explorer,
    Samples,
    Mixer,
    Plugins,
    AudioEditor,
    PianoRoll,
    ChannelRack,
    Export,
}

/// Pinnacle Studio-style workflow steps shown in the workflow bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workflow {
    Import,
    Compose,
    Edit,
    Mix,
    Export,
}

impl Workflow {
    pub const ALL: [Workflow; 5] = [Workflow::Import, Workflow::Compose, Workflow::Edit, Workflow::Mix, Workflow::Export];
    pub fn label(self) -> &'static str {
        match self {
            Workflow::Import => "Import",
            Workflow::Compose => "Compose",
            Workflow::Edit => "Edit",
            Workflow::Mix => "Mix",
            Workflow::Export => "Export",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Workflow::Import => "↓",
            Workflow::Compose => "♫",
            Workflow::Edit => "✄",
            Workflow::Mix => "≡",
            Workflow::Export => "↑",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Workflow::Import => "Step 1 — bring in sounds: browse samples, import audio / MIDI or record",
            Workflow::Compose => "Step 2 — write music: instruments, piano roll and step sequencer",
            Workflow::Edit => "Step 3 — arrange and edit clips on the timeline",
            Workflow::Mix => "Step 4 — balance levels, pan and add effects",
            Workflow::Export => "Step 5 — save and render your song",
        }
    }
    /// The docked window each step opens.
    pub fn dock(self) -> Dock {
        match self {
            Workflow::Import => Dock::Samples,
            Workflow::Compose => Dock::PianoRoll,
            Workflow::Edit => Dock::AudioEditor,
            Workflow::Mix => Dock::Mixer,
            Workflow::Export => Dock::Export,
        }
    }
    pub fn of(dock: Dock) -> Option<Workflow> {
        Some(match dock {
            Dock::Explorer | Dock::Samples => Workflow::Import,
            Dock::PianoRoll | Dock::ChannelRack | Dock::Plugins => Workflow::Compose,
            Dock::AudioEditor => Workflow::Edit,
            Dock::Mixer => Workflow::Mix,
            Dock::Export => Workflow::Export,
        })
    }
}

impl Dock {
    /// Tabs of the window docking area (Acid Pro naming).
    pub const ALL: [Dock; 8] =
        [Dock::Explorer, Dock::Samples, Dock::Mixer, Dock::Plugins, Dock::AudioEditor, Dock::PianoRoll, Dock::ChannelRack, Dock::Export];
    pub fn label(self) -> &'static str {
        match self {
            Dock::Explorer => "Explorer",
            Dock::Samples => "Samples",
            Dock::Mixer => "Mixing Console",
            Dock::Plugins => "Plug-In Manager",
            Dock::AudioEditor => "Clip Editor",
            Dock::PianoRoll => "Piano Roll",
            Dock::ChannelRack => "Channel Rack",
            Dock::Export => "Export",
        }
    }
}

/// Where a picked instrument goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstTarget {
    NewTrack,
    Replace(Id),
}

/// What a cascading popup menu shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PopupKind {
    Presets(DevRef),
    Instruments(InstTarget),
    /// Effects to insert on a track (`None` = master bus).
    Effects(Option<Id>),
}

/// An open cascading popup menu in a window.
#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub window: iced::window::Id,
    pub kind: PopupKind,
    /// Category whose submenu is open.
    pub category: Option<String>,
}

/// Dedicated floating windows (Acid's "Track FX" / "Soft Synth Properties").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolWindow {
    /// Plug-in chain of a track (`None` = master bus) with the selected slot.
    FxChain { track: Option<Id>, selected: Option<Id> },
    /// Instrument of an instrument track.
    Instrument { track: Id },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    File,
    Edit,
    Insert,
    Transport,
    Options,
    Help,
}

/// Reference to a device slot: `track == None` means the master bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DevRef {
    pub track: Option<Id>,
    pub slot: Id,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DeviceChoice {
    Builtin(&'static str),
    Plugin(Box<PluginInfo>),
}

impl DeviceChoice {
    pub fn name(&self) -> String {
        match self {
            DeviceChoice::Builtin(id) => crate::dsp::builtin_info(id).map(|i| i.name.to_string()).unwrap_or_default(),
            DeviceChoice::Plugin(p) => p.name.clone(),
        }
    }
}

impl std::fmt::Display for DeviceChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeviceChoice::Builtin(_) => write!(f, "{}", self.name()),
            DeviceChoice::Plugin(p) => write!(f, "{} [{}]", p.name, if p.format == crate::plugin::PluginFormat::Vst2 { "VST2" } else { "VST3" }),
        }
    }
}

#[derive(Clone, Debug)]
pub enum ClipEdit {
    Move { to_track: Id, start: f64 },
    Resize { start: f64, length: f64, offset_delta: f64 },
}

#[derive(Clone, Debug)]
pub enum Message {
    Tick,
    Key(keyboard::Event),
    FileDropped(PathBuf),
    Menu(Option<Menu>),
    Noop,

    // transport
    TogglePlay,
    Play,
    Stop,
    Record,
    Rewind,
    ToEnd,
    ToggleLoop,
    ToggleMetronome,
    Seek(f64),
    SetLoop(f64, f64),
    BpmText(String),
    BpmSubmit,
    BpmNudge(f64),
    SigNum(u32),
    Panic,
    ToggleTypingKeyboard,

    // file
    NewProject,
    OpenProject,
    SaveProject,
    SaveProjectAs,
    ImportAudio,
    ImportMidi,
    ExportAudio,
    ExportMidi,
    ExportFormat(ExportFormat),
    ExportFinished(Result<String, String>),
    Quit,

    // edit
    Undo,
    Redo,
    DeleteSelection,
    Duplicate,
    Copy,
    Paste,
    SplitAtPlayhead,
    SetTool(Tool),
    SetSnap(Snap),

    // tracks
    AddTrack(TrackKind),
    AddInstrumentTrack(DeviceChoice),
    RemoveTrack(Id),
    SelectTrack(Id),
    /// Click in the track area: deselect clips, optionally select a track, move the cursor.
    PlaceCursor(Option<Id>, f64),
    TrackVolume(Id, f32),
    TrackPan(Id, f32),
    TrackMute(Id),
    TrackSolo(Id),
    TrackArm(Id),
    TrackMonitor(Id),
    TrackRename(Id, String),
    TrackColor(Id),
    TrackMove(Id, i32),
    MasterVolume(f32),
    MasterPan(f32),

    // timeline
    ClipSelect(Option<(Id, Id)>),
    ClipEdit(Id, Id, ClipEdit),
    ClipCreateMidi(Id, f64),
    ClipDelete(Id, Id),
    ClipSplit(Id, Id, f64),
    ClipOpen(Id, Id),
    ClipToggleLoop,
    ClipToggleStretch,
    ClipToggleReverse,
    ClipToggleMute,
    ClipSourceBpm(String),
    ClipPitch(f32),
    ClipGain(f32),
    ClipFadeIn(f32),
    ClipFadeOut(f32),
    ClipRename(String),
    Scroll(f64),
    Zoom(f32, f64),
    EmptyAreaDoubleClick,

    // piano roll / step sequencer
    NoteAdd(u8, f64, f64),
    NoteEdit(usize, u8, f64, f64),
    NoteDelete(usize),
    NoteVelocity(usize, u8),
    NotePreview(u8, bool),
    PrScroll(f64, f32),
    PrZoom(f32),
    PatternLength(f64),
    Quantize,
    StepToggle(u8, usize),
    DefaultNoteLen(f64),

    // audio editor
    WaveSelect(Option<(usize, usize)>),
    WaveOp(EditOp),

    // devices
    AddDevice(Option<Id>, DeviceChoice, bool),
    RemoveDevice(DevRef),
    MoveDevice(DevRef, i32),
    SelectDevice(DevRef),
    BypassDevice(DevRef),
    Param(DevRef, usize, f32),
    OpenEditor(DevRef),
    CloseEditor(DevRef),
    LoadSample(DevRef),
    ParamFilter(String),

    // browser
    BrowseDir(PathBuf),
    BrowseUp,
    BrowserPreview(PathBuf),
    BrowserAdd(PathBuf),
    StopPreview,
    // samples explorer
    Workflow(Workflow),
    ToggleWorkflowBar,
    SamplesSource(SampleSource),
    SamplesScanned(SampleSource, Vec<crate::samples::SampleEntry>),
    SamplesSearch(String),
    SamplesCategory(Option<crate::samples::Category>),
    SamplesClick(PathBuf),
    SamplesFavorite(PathBuf),
    SamplesAutoPreview(bool),
    SamplesAddFolder,
    SamplesRemoveFolder(PathBuf),
    SamplesNewTrack(PathBuf),
    SamplesRegenerate,
    SamplesGenerated(Result<usize, String>),
    RescanPlugins,
    ScanFinished(Vec<PluginInfo>, Vec<String>),
    PluginFilter(String),

    // settings
    OpenSettings,
    CloseSettings,
    SetOutputDevice(String),
    SetInputDevice(String),
    MidiToggle(String),
    ShowAbout(bool),

    // keyboard shortcuts editor
    OpenShortcuts(bool),
    /// Wait for the next key press to bind it to (command, slot); None cancels.
    ShortcutCapture(Option<(crate::shortcuts::Cmd, usize)>),
    ShortcutClear(crate::shortcuts::Cmd, usize),
    ShortcutReset(crate::shortcuts::Cmd),
    ShortcutResetAll,
    /// Move the cursor by whole beats (false) or bars (true).
    NudgeCursor(i32, bool),

    // dock
    Dock(Dock),
    ToggleDock,

    // dedicated windows
    OpenFxChain(Option<Id>, Option<Id>),
    OpenInstrument(Id),
    FxSelect(iced::window::Id, Id),
    ReplaceInstrument(Id, DeviceChoice),
    KeyNote(Id, u8, bool),
    KeyGlide(Id, u8, u8),
    PlayFromStart,
    WindowOpened(#[allow(dead_code)] iced::window::Id),
    WindowCloseRequested(iced::window::Id),
    WindowClosed(iced::window::Id),

    // Discord Rich Presence
    ToggleDiscord,

    // presets
    LoadPreset(DevRef, crate::presets::PresetChoice),
    PresetStep(DevRef, i32),
    PresetInit(DevRef),
    PresetNameText(String),
    SavePreset(DevRef),
    DeletePreset(DevRef),
    OpenPopup(iced::window::Id, PopupKind),
    ClosePopup,
    PopupCategory(String),
    /// Hovered category in the main window's Insert menu.
    MenuCategory(String),
    InstrumentTab(iced::window::Id, bool),
    ChannelOpt(Id, crate::midifx::ChannelOptions),
}

pub struct PianoRollView {
    pub px_per_beat: f32,
    pub scroll_beats: f64,
    pub key_height: f32,
    /// Highest visible pitch.
    pub top_key: f32,
    pub note_len: f64,
}

pub struct Recording {
    pub start_beat: f64,
    pub audio_tracks: Vec<Id>,
    pub midi_tracks: Vec<Id>,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub rate: u32,
    pub notes: Vec<crate::model::Note>,
    pub open: HashMap<u8, (f64, u8)>,
}

#[derive(Clone)]
pub struct UndoState {
    pub tracks: Vec<(Id, Vec<Clip>)>,
    pub bpm: f64,
    pub sources: HashMap<Id, Arc<AudioSource>>,
}

/// Where the Samples explorer is looking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SampleSource {
    Factory,
    Favorites,
    Folder(PathBuf),
}

pub struct SamplesState {
    pub source: SampleSource,
    pub entries: Vec<crate::samples::SampleEntry>,
    pub search: String,
    pub category: Option<crate::samples::Category>,
    pub scanning: bool,
    pub generating: bool,
    pub auto_preview: bool,
    pub selected: Option<PathBuf>,
    pub loaded: bool,
}

impl Default for SamplesState {
    fn default() -> Self {
        Self {
            source: SampleSource::Factory,
            entries: vec![],
            search: String::new(),
            category: None,
            scanning: false,
            generating: false,
            auto_preview: true,
            selected: None,
            loaded: false,
        }
    }
}

pub struct BrowserState {
    pub dir: PathBuf,
    pub entries: Vec<(String, PathBuf, bool)>,
}

pub struct Settings {
    pub outputs: Vec<String>,
    pub inputs: Vec<String>,
    pub midi_ports: Vec<String>,
}

#[derive(Default)]
pub struct Caches {
    pub timeline: canvas::Cache,
    pub ruler: canvas::Cache,
    pub piano: canvas::Cache,
    pub wave: canvas::Cache,
}

impl Caches {
    pub fn clear(&self) {
        self.timeline.clear();
        self.ruler.clear();
        self.piano.clear();
        self.wave.clear();
    }
}

pub struct App {
    pub project: Project,
    pub pool: AudioPool,
    /// Rendered (stretched) buffer used by each audio clip, for drawing.
    pub clip_renders: HashMap<Id, Arc<AudioSource>>,
    pub engine: Option<Engine>,
    pub midi: MidiInputs,
    pub plugins: Vec<PluginInfo>,
    pub scanning: bool,
    pub plugin_filter: String,
    pub param_filter: String,

    pub sel_track: Option<Id>,
    pub sel_clip: Option<(Id, Id)>,
    pub sel_device: Option<DevRef>,
    pub dock: Dock,
    pub dock_visible: bool,
    pub tool: Tool,
    pub snap: Snap,
    pub px_per_beat: f32,
    pub scroll_beats: f64,
    pub pr: PianoRollView,
    pub wave_sel: Option<(usize, usize)>,

    pub playhead: i64,
    pub meters: HashMap<Id, (f32, f32)>,
    pub master_meter: (f32, f32),
    pub input_meter: f32,
    pub cpu: f32,
    pub recording: Option<Recording>,
    pub undo: Vec<UndoState>,
    pub redo: Vec<UndoState>,
    pub project_path: Option<PathBuf>,
    pub dirty: bool,
    pub status: String,
    pub menu: Option<Menu>,
    pub bpm_text: String,
    pub browser: BrowserState,
    pub samples: SamplesState,
    pub settings: Option<Settings>,
    pub about: bool,
    pub keymap: crate::shortcuts::Keymap,
    pub shortcut_editor: Option<ShortcutEditor>,
    pub export_format: ExportFormat,
    pub exporting: bool,
    pub caches: Caches,
    pub clipboard: Option<Clip>,
    pub typing_keyboard: bool,
    pub held_keys: Vec<u8>,
    pub preview_notes: Vec<u8>,
    pub output_device: Option<String>,
    pub input_device: Option<String>,
    pub main_window: Option<iced::window::Id>,
    pub windows: HashMap<iced::window::Id, ToolWindow>,
    pub user: crate::settings::UserSettings,
    pub presence: Option<crate::discord::Presence>,
    /// User presets per built-in device id.
    pub user_presets: HashMap<String, Vec<crate::presets::UserPreset>>,
    pub preset_name_text: String,
    /// Open cascading popup (presets / instruments / effects).
    pub popup: Option<Popup>,
    pub menu_category: Option<String>,
    /// Instrument windows showing the Channel Options tab.
    pub channel_tab: std::collections::HashSet<iced::window::Id>,
}

impl App {
    pub fn project_title(&self) -> String {
        let name = self
            .project_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| self.project.name.clone());
        format!("{}{} — Wavesmith", name, if self.dirty { " *" } else { "" })
    }

    pub fn title(&self, window: iced::window::Id) -> String {
        match self.windows.get(&window) {
            Some(ToolWindow::FxChain { track, .. }) => {
                let owner = match track.and_then(|t| self.project.track(t)) {
                    Some(t) => format!("Track FX: {}", t.name),
                    None => "Master FX".into(),
                };
                format!("{owner} — Wavesmith")
            }
            Some(ToolWindow::Instrument { track }) => {
                let t = self.project.track(*track);
                let inst = t.and_then(|t| t.instrument.as_ref()).map(|s| s.name.clone()).unwrap_or_else(|| "No instrument".into());
                format!("{} — {} — Wavesmith", inst, t.map(|t| t.name.clone()).unwrap_or_default())
            }
            None => self.project_title(),
        }
    }

    pub fn theme(&self, _window: iced::window::Id) -> Theme {
        crate::ui::style::theme()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let tick = iced::time::every(Duration::from_millis(30)).map(|_| Message::Tick);
        let keys = keyboard::listen().map(Message::Key);
        let drops = iced::event::listen_with(|event, _status, _id| match event {
            iced::Event::Window(iced::window::Event::FileDropped(p)) => Some(Message::FileDropped(p)),
            _ => None,
        });
        let close_req = iced::window::close_requests().map(Message::WindowCloseRequested);
        let closed = iced::window::close_events().map(Message::WindowClosed);
        Subscription::batch([tick, keys, drops, close_req, closed])
    }

    pub fn boot() -> (Self, Task<Message>) {
        let mut app = Self::new();
        crate::branding::set_dock_icon();
        let (id, open) = iced::window::open(crate::branding::window_settings(
            iced::Size::new(1500.0, 940.0),
            iced::Size::new(980.0, 640.0),
        ));
        app.main_window = Some(id);
        (app, open.map(Message::WindowOpened))
    }
}

/// State of the keyboard shortcuts editor dialog.
#[derive(Default)]
pub struct ShortcutEditor {
    /// Slot waiting for a key press.
    pub capture: Option<(crate::shortcuts::Cmd, usize)>,
    pub notice: String,
}
