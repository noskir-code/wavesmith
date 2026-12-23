//! Project data model (serializable). Times are expressed in beats (quarter notes).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::audio::AudioSource;
use crate::device::{AtomicF32, DeviceControl, db_to_gain};

pub type Id = u64;

static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub fn new_id() -> Id {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

pub fn bump_ids_past(id: Id) {
    NEXT_ID.fetch_max(id + 1, Ordering::Relaxed);
}

/// Values shared between a track/bus in the UI and the realtime graph.
pub struct TrackShared {
    pub gain: AtomicF32,
    pub pan: AtomicF32,
    pub mute: AtomicBool,
    pub solo: AtomicBool,
    pub armed: AtomicBool,
    pub monitor: AtomicBool,
    pub peak_l: AtomicF32,
    pub peak_r: AtomicF32,
}

impl Default for TrackShared {
    fn default() -> Self {
        Self {
            gain: AtomicF32::new(1.0),
            pan: AtomicF32::new(0.0),
            mute: AtomicBool::new(false),
            solo: AtomicBool::new(false),
            armed: AtomicBool::new(false),
            monitor: AtomicBool::new(false),
            peak_l: AtomicF32::new(0.0),
            peak_r: AtomicF32::new(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackKind {
    Audio,
    Instrument,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum DeviceSpec {
    Builtin { id: String },
    Vst2 { path: PathBuf },
    Vst3 { path: PathBuf, class_id: String },
}

/// A device (instrument or effect) slot on a track.
#[derive(Clone, Serialize, Deserialize)]
pub struct DeviceSlot {
    pub id: Id,
    pub spec: DeviceSpec,
    pub name: String,
    pub bypass: bool,
    /// Serialized plugin state (hex) — only filled when saving.
    #[serde(default)]
    pub state: String,
    /// Sample file for the built-in sampler.
    #[serde(default)]
    pub sample_path: Option<PathBuf>,
    /// Name of the last loaded preset ("Category / Name"), for display.
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(skip)]
    pub control: Option<Arc<dyn DeviceControl>>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Note {
    pub pitch: u8,
    /// Start relative to the start of the pattern, in beats.
    pub start: f64,
    pub length: f64,
    pub velocity: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ClipContent {
    Audio(AudioClip),
    Midi(MidiClip),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AudioClip {
    pub source: Id,
    /// Offset into the (stretched) source, in seconds of the original audio.
    pub offset_secs: f64,
    pub gain_db: f32,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Acid-style: repeat the source when the clip is longer than the source.
    pub looped: bool,
    /// Acid-style tempo sync: stretch from `source_bpm` to the project tempo.
    pub stretch: bool,
    pub source_bpm: f64,
    pub pitch_semis: f32,
    pub reverse: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MidiClip {
    pub notes: Vec<Note>,
    /// Pattern length in beats; the pattern repeats when the clip is longer.
    pub pattern_len: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Clip {
    pub id: Id,
    pub name: String,
    pub start: f64,
    pub length: f64,
    pub muted: bool,
    pub content: ClipContent,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: Id,
    pub name: String,
    pub color: [u8; 3],
    pub kind: TrackKind,
    pub volume_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub armed: bool,
    pub monitor: bool,
    pub clips: Vec<Clip>,
    pub instrument: Option<DeviceSlot>,
    pub fx: Vec<DeviceSlot>,
    /// Channel options (arpeggiator, chord, transpose...) applied before the instrument.
    #[serde(default)]
    pub channel: crate::midifx::ChannelOptions,
    #[serde(skip, default = "default_shared")]
    pub shared: Arc<TrackShared>,
}

fn default_shared() -> Arc<TrackShared> {
    Arc::new(TrackShared::default())
}

pub const TRACK_COLORS: &[[u8; 3]] = &[
    // muted versions of the brand gradient, then neutral-friendly hues
    [0x86, 0x74, 0xc8], // violet
    [0xc0, 0x72, 0x98], // rose
    [0xd0, 0x86, 0x4a], // orange
    [0x5f, 0x9e, 0xb8], // steel blue
    [0x6f, 0xa8, 0x7c], // sage
    [0xc4, 0xa9, 0x5a], // ochre
    [0xb0, 0x6a, 0x6a], // brick
    [0x7a, 0x86, 0xb8], // slate
    [0x9a, 0x8a, 0x78], // taupe
    [0xa8, 0xaa, 0xb0], // gray
    [0xd0, 0x5a, 0x5a], // red
    [0xe0, 0x9a, 0x3c], // amber
    [0xc8, 0xc0, 0x50], // lemon
    [0x8c, 0xbc, 0x4c], // lime
    [0x4c, 0xb0, 0x9c], // teal
    [0x4c, 0x9c, 0xd8], // sky
    [0x5c, 0x6c, 0xd0], // indigo
    [0xa8, 0x5c, 0xd0], // purple
    [0xd8, 0x6c, 0xc0], // magenta
    [0x6c, 0x70, 0x78], // graphite
];

impl Track {
    pub fn new(name: impl Into<String>, kind: TrackKind, color_index: usize) -> Self {
        Self {
            id: new_id(),
            name: name.into(),
            color: TRACK_COLORS[color_index % TRACK_COLORS.len()],
            kind,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            armed: false,
            monitor: false,
            clips: vec![],
            instrument: None,
            fx: vec![],
            channel: Default::default(),
            shared: default_shared(),
        }
    }

    /// Pushes the UI-side mixer values into the shared atomics.
    pub fn sync_shared(&self) {
        let s = &self.shared;
        s.gain.set(db_to_gain(self.volume_db));
        s.pan.set(self.pan);
        s.mute.store(self.mute, Ordering::Relaxed);
        s.solo.store(self.solo, Ordering::Relaxed);
        s.armed.store(self.armed, Ordering::Relaxed);
        s.monitor.store(self.monitor, Ordering::Relaxed);
    }

    pub fn clip(&self, id: Id) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }

    pub fn clip_mut(&mut self, id: Id) -> Option<&mut Clip> {
        self.clips.iter_mut().find(|c| c.id == id)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct MasterBus {
    pub volume_db: f32,
    pub pan: f32,
    pub fx: Vec<DeviceSlot>,
    #[serde(skip, default = "default_shared")]
    pub shared: Arc<TrackShared>,
}

impl MasterBus {
    pub fn sync_shared(&self) {
        self.shared.gain.set(db_to_gain(self.volume_db));
        self.shared.pan.set(self.pan);
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub bpm: f64,
    pub sig_num: u32,
    pub sig_den: u32,
    pub tracks: Vec<Track>,
    pub master: MasterBus,
    pub loop_on: bool,
    pub loop_start: f64,
    pub loop_end: f64,
    pub metronome: bool,
    /// Audio sources referenced by clips: id -> file path relative to the project (filled on save).
    #[serde(default)]
    pub sources: HashMap<Id, PathBuf>,
    #[serde(default)]
    pub source_bpm_hint: HashMap<Id, f64>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            name: "Untitled".into(),
            bpm: 120.0,
            sig_num: 4,
            sig_den: 4,
            tracks: vec![],
            master: MasterBus { volume_db: 0.0, pan: 0.0, fx: vec![], shared: default_shared() },
            loop_on: false,
            loop_start: 0.0,
            loop_end: 16.0,
            metronome: false,
            sources: HashMap::new(),
            source_bpm_hint: HashMap::new(),
        }
    }
}

impl Project {
    pub fn beats_per_bar(&self) -> f64 {
        self.sig_num as f64 * 4.0 / self.sig_den as f64
    }

    pub fn track(&self, id: Id) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: Id) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    pub fn track_index(&self, id: Id) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }

    /// End of the last clip, in beats.
    pub fn end_beat(&self) -> f64 {
        self.tracks.iter().flat_map(|t| t.clips.iter()).map(|c| c.start + c.length).fold(0.0, f64::max)
    }

    pub fn beats_to_secs(&self, beats: f64) -> f64 {
        beats * 60.0 / self.bpm
    }

    pub fn secs_to_beats(&self, secs: f64) -> f64 {
        secs * self.bpm / 60.0
    }
}

/// Holds all audio sources of the session.
#[derive(Default)]
pub struct AudioPool {
    pub sources: HashMap<Id, Arc<AudioSource>>,
    /// Cache of tempo-stretched / transposed renders: (source, factor bits, semis bits, reverse).
    pub renders: HashMap<(Id, u64, u32, bool), Arc<AudioSource>>,
}

impl AudioPool {
    pub fn add(&mut self, src: AudioSource) -> Id {
        let id = new_id();
        self.sources.insert(id, Arc::new(src));
        id
    }

    pub fn get(&self, id: Id) -> Option<&Arc<AudioSource>> {
        self.sources.get(&id)
    }

    pub fn replace(&mut self, id: Id, src: AudioSource) {
        self.sources.insert(id, Arc::new(src));
        self.renders.retain(|k, _| k.0 != id);
    }

    /// Returns the buffer actually played for an audio clip (stretched/pitched/reversed).
    pub fn rendered(&mut self, clip: &AudioClip, project_bpm: f64) -> Option<Arc<AudioSource>> {
        let src = self.sources.get(&clip.source)?.clone();
        let factor = if clip.stretch && clip.source_bpm > 0.0 { clip.source_bpm / project_bpm } else { 1.0 };
        if (factor - 1.0).abs() < 1e-6 && clip.pitch_semis.abs() < 1e-3 && !clip.reverse {
            return Some(src);
        }
        let key = (clip.source, factor.to_bits(), clip.pitch_semis.to_bits(), clip.reverse);
        if let Some(r) = self.renders.get(&key) {
            return Some(r.clone());
        }
        let mut out = src.stretched(factor, clip.pitch_semis);
        if clip.reverse {
            out.left.reverse();
            out.right.reverse();
            out.compute_peaks();
        }
        let out = Arc::new(out);
        self.renders.insert(key, out.clone());
        Some(out)
    }
}
