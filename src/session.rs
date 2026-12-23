//! Session logic: keeps the realtime graph in sync with the project model,
//! manages devices, undo/redo, project files, export and recording.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::app::*;
use crate::audio::{self, AudioSource, ExportFormat};
use crate::device::{Device, db_to_gain};
use crate::dsp::{self, sampler::SampleSlot};
use crate::engine::{Engine, MAX_BLOCK};
use crate::graph::{RtAudioClip, RtDevice, RtEvent, RtTrack};
use crate::midi::MidiInputs;
use crate::model::*;
use crate::plugin::{self, PluginFormat, PluginInfo};

impl App {
    pub fn new() -> Self {
        let project = Project::default();
        project.master.sync_shared();
        let user = crate::settings::UserSettings::load();
        let presence = crate::discord::start_if_enabled(user.discord_presence);
        let (engine, status) =
            match Engine::start(user.output_device.as_deref(), user.input_device.as_deref(), None, project.master.shared.clone()) {
            Ok(e) => {
                let s = if e.status.is_empty() {
                    format!("Audio: {} @ {} Hz", e.output_name, e.sample_rate)
                } else {
                    e.status.clone()
                };
                (Some(e), s)
            }
            Err(e) => (None, format!("Audio engine failed to start: {e}")),
        };
        let graph = engine.as_ref().map(|e| e.graph.clone()).unwrap_or_default();
        let mut midi = MidiInputs::new(graph);
        midi.connect_all();
        let home = crate::platform::home_dir();
        let mut app = Self {
            project,
            pool: AudioPool::default(),
            clip_renders: HashMap::new(),
            engine,
            midi,
            plugins: plugin::load_cache(),
            scanning: false,
            plugin_filter: String::new(),
            param_filter: String::new(),
            sel_track: None,
            sel_clip: None,
            sel_device: None,
            dock: Dock::Mixer,
            dock_visible: true,
            tool: Tool::Draw,
            snap: Snap::Beat,
            px_per_beat: 28.0,
            scroll_beats: 0.0,
            pr: PianoRollView { px_per_beat: 60.0, scroll_beats: 0.0, key_height: 12.0, top_key: 84.0, note_len: 0.25 },
            wave_sel: None,
            playhead: 0,
            meters: HashMap::new(),
            master_meter: (0.0, 0.0),
            input_meter: 0.0,
            cpu: 0.0,
            recording: None,
            undo: vec![],
            redo: vec![],
            project_path: None,
            dirty: false,
            status,
            menu: None,
            bpm_text: "120.00".into(),
            browser: BrowserState { dir: home.clone(), entries: vec![] },
            samples: SamplesState::default(),
            settings: None,
            about: false,
            keymap: crate::shortcuts::Keymap::load(),
            shortcut_editor: None,
            export_format: ExportFormat::Wav24,
            exporting: false,
            caches: Caches::default(),
            clipboard: None,
            typing_keyboard: false,
            held_keys: vec![],
            preview_notes: vec![],
            output_device: user.output_device.clone(),
            input_device: user.input_device.clone(),
            main_window: None,
            windows: HashMap::new(),
            presence,
            user,
            user_presets: crate::dsp::BUILTINS.iter().map(|b| (b.id.to_string(), crate::presets::load_user(b.id))).collect(),
            preset_name_text: String::new(),
            popup: None,
            menu_category: None,
            channel_tab: Default::default(),
        };
        app.refresh_browser();
        // a double-clicked .wsp opens that project instead of the demo
        match crate::branding::project_from_args() {
            Some(path) => {
                if let Err(e) = app.open_project(&path) {
                    app.status = e;
                    app.load_demo_project();
                }
            }
            None => app.load_demo_project(),
        }
        app
    }

    pub fn sample_rate(&self) -> f32 {
        self.engine.as_ref().map(|e| e.sample_rate as f32).unwrap_or(48000.0)
    }

    pub fn beats_to_samples(&self, beats: f64) -> i64 {
        (beats * 60.0 / self.project.bpm * self.sample_rate() as f64).round() as i64
    }

    pub fn samples_to_beats(&self, s: i64) -> f64 {
        s as f64 / self.sample_rate() as f64 * self.project.bpm / 60.0
    }

    pub fn playhead_beats(&self) -> f64 {
        self.samples_to_beats(self.playhead)
    }

    pub fn with_graph<R>(&self, f: impl FnOnce(&mut crate::graph::Graph) -> R) -> Option<R> {
        self.engine.as_ref().and_then(|e| e.with(f))
    }

    // ------------------------------------------------------------------
    // Demo / new project
    // ------------------------------------------------------------------

    pub fn load_demo_project(&mut self) {
        let mut drums = Track::new("Drums", TrackKind::Instrument, 0);
        let mut notes = Vec::new();
        for step in 0..16 {
            let t = step as f64 * 0.25;
            if step % 4 == 0 {
                notes.push(Note { pitch: 36, start: t, length: 0.25, velocity: 115 });
            }
            if step % 8 == 4 {
                notes.push(Note { pitch: 38, start: t, length: 0.25, velocity: 105 });
            }
            if step % 2 == 0 {
                notes.push(Note { pitch: 42, start: t, length: 0.25, velocity: if step % 4 == 2 { 100 } else { 70 } });
            }
        }
        drums.clips.push(Clip {
            id: new_id(),
            name: "Beat".into(),
            start: 0.0,
            length: 16.0,
            muted: false,
            content: ClipContent::Midi(MidiClip { notes, pattern_len: 4.0 }),
        });
        let mut synth = Track::new("Synth", TrackKind::Instrument, 1);
        let bass = [(45u8, 0.0), (45, 1.5), (48, 2.0), (43, 3.0)];
        let notes: Vec<Note> = bass.iter().map(|&(p, s)| Note { pitch: p, start: s, length: 0.45, velocity: 100 }).collect();
        synth.clips.push(Clip {
            id: new_id(),
            name: "Bassline".into(),
            start: 4.0,
            length: 12.0,
            muted: false,
            content: ClipContent::Midi(MidiClip { notes, pattern_len: 4.0 }),
        });
        let audio = Track::new("Audio 1", TrackKind::Audio, 2);
        let sel = drums.id;
        self.project.tracks = vec![drums, synth, audio];
        self.project.loop_end = 16.0;
        self.rebuild_graph();
        for (tid, id) in [(0usize, "drums"), (1, "synth")] {
            let track_id = self.project.tracks[tid].id;
            self.add_device(Some(track_id), &DeviceChoice::Builtin(id), true);
        }
        let synth_id = self.project.tracks[1].id;
        self.add_device(Some(synth_id), &DeviceChoice::Builtin("delay"), false);
        self.add_device(None, &DeviceChoice::Builtin("limiter"), false);
        self.sel_track = Some(sel);
        self.sel_clip = Some((sel, self.project.tracks[0].clips[0].id));
        self.dirty = false;
        self.update_midi_target();
        self.focus_piano_roll();
    }

    pub fn reset_project(&mut self) {
        for c in self.all_controls() {
            c.close_editor();
        }
        self.project = Project::default();
        self.project.master.sync_shared();
        self.pool = AudioPool::default();
        self.clip_renders.clear();
        self.undo.clear();
        self.redo.clear();
        self.sel_clip = None;
        self.sel_device = None;
        self.sel_track = None;
        self.project_path = None;
        self.bpm_text = format!("{:.2}", self.project.bpm);
        if let Some(e) = &self.engine {
            let master = self.project.master.shared.clone();
            e.with(|g| {
                g.set_playing(false);
                g.seek(0);
                g.tracks.clear();
                g.master_fx.clear();
                g.master = master;
            });
        }
        self.rebuild_graph();
    }

    // ------------------------------------------------------------------
    // Graph synchronisation
    // ------------------------------------------------------------------

    /// Rebuilds the list of realtime tracks (order, new/removed tracks) and
    /// all their content, keeping existing device instances.
    pub fn rebuild_graph(&mut self) {
        let max_block = MAX_BLOCK;
        let specs: Vec<(Id, TrackKind, Arc<TrackShared>)> =
            self.project.tracks.iter().map(|t| (t.id, t.kind, t.shared.clone())).collect();
        let channels: Vec<(Id, crate::midifx::ChannelOptions)> = self.project.tracks.iter().map(|t| (t.id, t.channel)).collect();
        for t in &self.project.tracks {
            t.sync_shared();
        }
        self.project.master.sync_shared();
        let master = self.project.master.shared.clone();
        self.with_graph(|g| {
            let mut old = std::mem::take(&mut g.tracks);
            let mut new = Vec::with_capacity(specs.len());
            for (id, kind, shared) in specs {
                match old.iter().position(|t| t.id == id) {
                    Some(p) => new.push(old.remove(p)),
                    None => new.push(RtTrack::new(id, kind, shared, max_block)),
                }
            }
            for t in &mut new {
                if let Some((_, c)) = channels.iter().find(|(id, _)| *id == t.id) {
                    t.channel = *c;
                }
            }
            g.tracks = new;
            g.master = master;
            drop(old);
        });
        self.sync_transport();
        let ids: Vec<Id> = self.project.tracks.iter().map(|t| t.id).collect();
        for id in ids {
            self.sync_track_content(id);
        }
    }

    pub fn sync_transport(&mut self) {
        let p = &self.project;
        let (bpm, num, den, loop_on, metro) = (p.bpm, p.sig_num, p.sig_den, p.loop_on, p.metronome);
        let ls = self.beats_to_samples(p.loop_start);
        let le = self.beats_to_samples(p.loop_end);
        self.with_graph(|g| {
            g.tempo = bpm;
            g.sig_num = num;
            g.sig_den = den;
            g.loop_on = loop_on;
            g.loop_start = ls;
            g.loop_end = le;
            g.metronome = metro;
        });
    }

    /// Converts the clips of a track into realtime data and pushes it to the graph.
    pub fn sync_track_content(&mut self, id: Id) {
        let Some(track) = self.project.track(id) else { return };
        let bpm = self.project.bpm;
        let sr = self.sample_rate() as f64;
        let to_s = |b: f64| (b * 60.0 / bpm * sr).round() as i64;
        let mut audio = Vec::new();
        let mut events = Vec::new();
        let clips = track.clips.clone();
        for clip in &clips {
            if clip.muted {
                continue;
            }
            match &clip.content {
                ClipContent::Audio(ac) => {
                    let Some(src) = self.pool.rendered(ac, bpm) else { continue };
                    self.clip_renders.insert(clip.id, src.clone());
                    let factor = if ac.stretch && ac.source_bpm > 0.0 { ac.source_bpm / bpm } else { 1.0 };
                    audio.push(RtAudioClip {
                        start: to_s(clip.start),
                        len: to_s(clip.length),
                        offset: ac.offset_secs * factor * src.sample_rate as f64,
                        looped: ac.looped,
                        gain: db_to_gain(ac.gain_db),
                        fade_in: to_s(ac.fade_in),
                        fade_out: to_s(ac.fade_out),
                        src,
                    });
                }
                ClipContent::Midi(mc) => {
                    let end = clip.start + clip.length;
                    let pat = mc.pattern_len.max(0.0625);
                    let reps = (clip.length / pat).ceil().max(1.0) as usize;
                    for k in 0..reps {
                        let base = clip.start + k as f64 * pat;
                        for n in &mc.notes {
                            if n.start >= pat {
                                continue;
                            }
                            let on = base + n.start;
                            if on >= end - 1e-9 {
                                continue;
                            }
                            let off = (on + n.length).min(end);
                            let t_on = to_s(on);
                            let t_off = to_s(off).max(t_on + 1) - 1;
                            events.push(RtEvent { time: t_on, data: [0x90, n.pitch, n.velocity.max(1)] });
                            events.push(RtEvent { time: t_off, data: [0x80, n.pitch, 0] });
                        }
                    }
                }
            }
        }
        // note-offs before note-ons at identical times
        events.sort_by_key(|e| (e.time, (e.data[0] & 0xF0) == 0x90));
        let audio = Arc::new(audio);
        let events = Arc::new(events);
        self.with_graph(|g| {
            if let Some(t) = g.track_mut(id) {
                t.audio = audio;
                t.events = events;
            }
        });
        self.caches.clear();
    }

    pub fn sync_all_content(&mut self) {
        let ids: Vec<Id> = self.project.tracks.iter().map(|t| t.id).collect();
        for id in ids {
            self.sync_track_content(id);
        }
    }

    /// Tempo change: re-render stretched clips and recompute sample positions.
    pub fn set_bpm(&mut self, bpm: f64) {
        let bpm = bpm.clamp(20.0, 400.0);
        if (bpm - self.project.bpm).abs() < 1e-9 {
            return;
        }
        let beat = self.playhead_beats();
        self.project.bpm = bpm;
        self.bpm_text = format!("{bpm:.2}");
        self.pool.renders.clear();
        self.sync_transport();
        self.sync_all_content();
        let pos = self.beats_to_samples(beat);
        self.with_graph(|g| {
            g.pos = pos.max(0);
            g.shared.pos.store(g.pos, Ordering::Relaxed);
        });
        self.dirty = true;
    }

    // ------------------------------------------------------------------
    // Devices
    // ------------------------------------------------------------------

    pub fn create_device(&self, choice: &DeviceChoice) -> Result<Device, String> {
        let sr = self.sample_rate();
        match choice {
            DeviceChoice::Builtin(id) => {
                let mut d = dsp::create_builtin(id).ok_or_else(|| format!("unknown device {id}"))?;
                d.processor.prepare(sr, MAX_BLOCK);
                Ok(d)
            }
            DeviceChoice::Plugin(info) => plugin::instantiate(info, sr, MAX_BLOCK),
        }
    }

    fn spec_of(choice: &DeviceChoice) -> DeviceSpec {
        match choice {
            DeviceChoice::Builtin(id) => DeviceSpec::Builtin { id: id.to_string() },
            DeviceChoice::Plugin(p) => match p.format {
                PluginFormat::Vst2 => DeviceSpec::Vst2 { path: p.path.clone() },
                PluginFormat::Vst3 => DeviceSpec::Vst3 { path: p.path.clone(), class_id: p.class_id.clone() },
            },
        }
    }

    pub fn choice_of(&self, spec: &DeviceSpec) -> Option<DeviceChoice> {
        match spec {
            DeviceSpec::Builtin { id } => dsp::builtin_info(id).map(|i| DeviceChoice::Builtin(i.id)),
            DeviceSpec::Vst2 { path } => {
                let info = self.plugins.iter().find(|p| &p.path == path).cloned().unwrap_or(PluginInfo {
                    name: path.file_stem().unwrap_or_default().to_string_lossy().to_string(),
                    vendor: String::new(),
                    format: PluginFormat::Vst2,
                    path: path.clone(),
                    instrument: false,
                    class_id: String::new(),
                });
                Some(DeviceChoice::Plugin(Box::new(info)))
            }
            DeviceSpec::Vst3 { path, class_id } => {
                let info = self.plugins.iter().find(|p| &p.path == path && &p.class_id == class_id).cloned().unwrap_or(
                    PluginInfo {
                        name: path.file_stem().unwrap_or_default().to_string_lossy().to_string(),
                        vendor: String::new(),
                        format: PluginFormat::Vst3,
                        path: path.clone(),
                        instrument: false,
                        class_id: class_id.clone(),
                    },
                );
                Some(DeviceChoice::Plugin(Box::new(info)))
            }
        }
    }

    /// Adds a device to a track (or the master bus when `track` is None).
    /// Returns the slot id.
    pub fn add_device(&mut self, track: Option<Id>, choice: &DeviceChoice, as_instrument: bool) -> Option<Id> {
        let dev = match self.create_device(choice) {
            Ok(d) => d,
            Err(e) => {
                self.status = format!("Could not load {}: {e}", choice.name());
                return None;
            }
        };
        let slot = DeviceSlot {
            id: new_id(),
            spec: Self::spec_of(choice),
            name: dev.control.name(),
            bypass: false,
            state: String::new(),
            sample_path: None,
            preset: None,
            control: Some(dev.control.clone()),
        };
        Some(self.insert_device(track, slot, dev, as_instrument))
    }

    pub fn insert_device(&mut self, track: Option<Id>, slot: DeviceSlot, dev: Device, as_instrument: bool) -> Id {
        let slot_id = slot.id;
        let rt = RtDevice { id: slot_id, dev };
        match track {
            Some(tid) => {
                let Some(t) = self.project.track_mut(tid) else { return slot_id };
                let instrument = as_instrument && t.kind == TrackKind::Instrument;
                if instrument {
                    if let Some(old) = t.instrument.take() {
                        if let Some(c) = &old.control {
                            c.close_editor();
                        }
                    }
                    t.instrument = Some(slot);
                } else {
                    t.fx.push(slot);
                }
                self.with_graph(move |g| {
                    if let Some(t) = g.track_mut(tid) {
                        if instrument {
                            t.instrument = Some(rt);
                        } else {
                            t.fx.push(rt);
                        }
                    }
                });
            }
            None => {
                self.project.master.fx.push(slot);
                self.with_graph(move |g| g.master_fx.push(rt));
            }
        }
        self.sel_device = Some(DevRef { track, slot: slot_id });
        self.dirty = true;
        slot_id
    }

    pub fn device_slot(&self, r: &DevRef) -> Option<&DeviceSlot> {
        match r.track {
            Some(t) => {
                let t = self.project.track(t)?;
                t.instrument.iter().chain(t.fx.iter()).find(|s| s.id == r.slot)
            }
            None => self.project.master.fx.iter().find(|s| s.id == r.slot),
        }
    }

    pub fn device_slot_mut(&mut self, r: &DevRef) -> Option<&mut DeviceSlot> {
        match r.track {
            Some(t) => {
                let t = self.project.track_mut(t)?;
                t.instrument.iter_mut().chain(t.fx.iter_mut()).find(|s| s.id == r.slot)
            }
            None => self.project.master.fx.iter_mut().find(|s| s.id == r.slot),
        }
    }

    pub fn remove_device(&mut self, r: DevRef) {
        if let Some(c) = self.device_slot(&r).and_then(|s| s.control.clone()) {
            c.close_editor();
        }
        match r.track {
            Some(tid) => {
                if let Some(t) = self.project.track_mut(tid) {
                    if t.instrument.as_ref().is_some_and(|s| s.id == r.slot) {
                        t.instrument = None;
                    }
                    t.fx.retain(|s| s.id != r.slot);
                }
                self.with_graph(|g| {
                    if let Some(t) = g.track_mut(tid) {
                        if t.instrument.as_ref().is_some_and(|d| d.id == r.slot) {
                            t.instrument = None;
                        }
                        t.fx.retain(|d| d.id != r.slot);
                    }
                });
            }
            None => {
                self.project.master.fx.retain(|s| s.id != r.slot);
                self.with_graph(|g| g.master_fx.retain(|d| d.id != r.slot));
            }
        }
        if self.sel_device == Some(r) {
            self.sel_device = None;
        }
        self.dirty = true;
    }

    pub fn move_device(&mut self, r: DevRef, delta: i32) {
        let swap = |len: usize, idx: usize| -> Option<usize> {
            let n = idx as i32 + delta;
            (n >= 0 && (n as usize) < len).then_some(n as usize)
        };
        match r.track {
            Some(tid) => {
                let Some(t) = self.project.track_mut(tid) else { return };
                let Some(i) = t.fx.iter().position(|s| s.id == r.slot) else { return };
                let Some(j) = swap(t.fx.len(), i) else { return };
                t.fx.swap(i, j);
                self.with_graph(|g| {
                    if let Some(t) = g.track_mut(tid) {
                        if i < t.fx.len() && j < t.fx.len() {
                            t.fx.swap(i, j);
                        }
                    }
                });
            }
            None => {
                let fx = &mut self.project.master.fx;
                let Some(i) = fx.iter().position(|s| s.id == r.slot) else { return };
                let Some(j) = swap(fx.len(), i) else { return };
                fx.swap(i, j);
                self.with_graph(|g| {
                    if i < g.master_fx.len() && j < g.master_fx.len() {
                        g.master_fx.swap(i, j);
                    }
                });
            }
        }
        self.dirty = true;
    }

    pub fn all_controls(&self) -> Vec<Arc<dyn crate::device::DeviceControl>> {
        let mut v = Vec::new();
        for t in &self.project.tracks {
            for s in t.instrument.iter().chain(t.fx.iter()) {
                if let Some(c) = &s.control {
                    v.push(c.clone());
                }
            }
        }
        for s in &self.project.master.fx {
            if let Some(c) = &s.control {
                v.push(c.clone());
            }
        }
        v
    }

    pub fn load_sampler_sample(&mut self, r: DevRef, path: &Path) {
        let src = match audio::load_file(path) {
            Ok(s) => Arc::new(s),
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let Some(slot) = self.device_slot_mut(&r) else { return };
        slot.sample_path = Some(path.to_path_buf());
        let Some(c) = slot.control.clone() else { return };
        if let Some(bc) = c.as_any().downcast_ref::<crate::device::BuiltinControl>() {
            if let Some(extra) = &bc.extra {
                if let Some(ss) = extra.clone().downcast::<SampleSlot>().ok() {
                    *ss.sample.lock() = Some(src);
                    self.status = format!("Sample loaded: {}", path.display());
                }
            }
        }
        self.dirty = true;
    }

    /// Picks the track that receives live MIDI input: armed instrument track,
    /// else the selected instrument track.
    pub fn update_midi_target(&mut self) {
        let armed = self.project.tracks.iter().find(|t| t.armed && t.kind == TrackKind::Instrument).map(|t| t.id);
        let selected = self
            .sel_track
            .and_then(|id| self.project.track(id))
            .filter(|t| t.kind == TrackKind::Instrument)
            .map(|t| t.id);
        self.midi.target.store(armed.or(selected).unwrap_or(0), Ordering::Relaxed);
    }

    pub fn live_note(&mut self, pitch: u8, on: bool, vel: u8) {
        let target = self.midi.target.load(Ordering::Relaxed);
        if target == 0 {
            return;
        }
        let data = if on { [0x90, pitch, vel] } else { [0x80, pitch, 0] };
        self.with_graph(|g| {
            if let Some(t) = g.track_mut(target) {
                t.live.push(crate::device::MidiEvent { offset: 0, data });
            }
        });
        let beat = self.samples_to_beats(self.engine.as_ref().map(|e| e.position()).unwrap_or(0));
        if let Some(rec) = &mut self.recording {
            record_note(rec, pitch, on, vel, beat);
        }
    }

    // ------------------------------------------------------------------
    // Undo / redo
    // ------------------------------------------------------------------

    pub fn snapshot(&self) -> UndoState {
        UndoState {
            tracks: self.project.tracks.iter().map(|t| (t.id, t.clips.clone())).collect(),
            bpm: self.project.bpm,
            sources: self.pool.sources.clone(),
        }
    }

    pub fn push_undo(&mut self) {
        let s = self.snapshot();
        self.undo.push(s);
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    fn restore(&mut self, s: UndoState) {
        for (id, clips) in s.tracks {
            if let Some(t) = self.project.track_mut(id) {
                t.clips = clips;
            }
        }
        let changed: Vec<Id> = s
            .sources
            .iter()
            .filter(|(id, src)| self.pool.sources.get(id).is_none_or(|cur| !Arc::ptr_eq(cur, src)))
            .map(|(id, _)| *id)
            .collect();
        self.pool.sources = s.sources;
        self.pool.renders.retain(|k, _| !changed.contains(&k.0));
        if (s.bpm - self.project.bpm).abs() > 1e-9 {
            self.project.bpm = s.bpm;
            self.bpm_text = format!("{:.2}", s.bpm);
            self.pool.renders.clear();
            self.sync_transport();
        }
        if let Some((t, c)) = self.sel_clip {
            if self.project.track(t).and_then(|t| t.clip(c)).is_none() {
                self.sel_clip = None;
            }
        }
        self.sync_all_content();
    }

    pub fn do_undo(&mut self) {
        if let Some(s) = self.undo.pop() {
            let cur = self.snapshot();
            self.redo.push(cur);
            self.restore(s);
            self.status = "Undo".into();
        }
    }

    pub fn do_redo(&mut self) {
        if let Some(s) = self.redo.pop() {
            let cur = self.snapshot();
            self.undo.push(cur);
            self.restore(s);
            self.status = "Redo".into();
        }
    }

    // ------------------------------------------------------------------
    // Importing
    // ------------------------------------------------------------------

    /// Loads an audio file into the pool (resampled to the engine rate).
    pub fn load_audio_source(&mut self, path: &Path) -> Result<Id, String> {
        let src = audio::load_file(path)?;
        let sr = self.sample_rate() as u32;
        let src = if src.sample_rate != sr { src.resampled(sr) } else { src };
        Ok(self.pool.add(src))
    }

    /// Imports an audio file as a clip on `track` (or a new audio track) at `beat`.
    pub fn import_audio_at(&mut self, path: &Path, track: Option<Id>, beat: f64) {
        let id = match self.load_audio_source(path) {
            Ok(id) => id,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        self.push_undo();
        let src = self.pool.get(id).unwrap().clone();
        let secs = src.duration_secs();
        let name = src.name.clone();
        let bpm_guess = audio::guess_bpm_from_name(&name).or_else(|| audio::guess_bpm_from_length(secs));
        let is_loop = bpm_guess.is_some() && secs < 40.0;
        let source_bpm = bpm_guess.unwrap_or(self.project.bpm);
        let length = if is_loop { secs * source_bpm / 60.0 } else { self.project.secs_to_beats(secs) };
        let tid = match track.filter(|t| self.project.track(*t).is_some_and(|t| t.kind == TrackKind::Audio)) {
            Some(t) => t,
            None => {
                let n = self.project.tracks.len();
                let t = Track::new(name.clone(), TrackKind::Audio, n);
                let tid = t.id;
                self.project.tracks.push(t);
                self.rebuild_graph();
                tid
            }
        };
        let clip = Clip {
            id: new_id(),
            name: name.clone(),
            start: beat.max(0.0),
            length,
            muted: false,
            content: ClipContent::Audio(AudioClip {
                source: id,
                offset_secs: 0.0,
                gain_db: 0.0,
                fade_in: 0.0,
                fade_out: 0.0,
                looped: is_loop,
                stretch: is_loop,
                source_bpm,
                pitch_semis: 0.0,
                reverse: false,
            }),
        };
        let cid = clip.id;
        if let Some(t) = self.project.track_mut(tid) {
            t.clips.push(clip);
        }
        self.sync_track_content(tid);
        self.sel_track = Some(tid);
        self.sel_clip = Some((tid, cid));
        self.status = if is_loop {
            format!("Imported loop '{name}' — detected {source_bpm:.0} BPM, stretched to project tempo")
        } else {
            format!("Imported '{name}' ({secs:.2} s)")
        };
    }

    pub fn import_midi_file(&mut self, path: &Path) {
        let imported = match crate::midi::import_file(path) {
            Ok(m) => m,
            Err(e) => {
                self.status = format!("MIDI import failed: {e}");
                return;
            }
        };
        self.push_undo();
        let start = self.playhead_beats();
        let count = imported.tracks.len();
        for it in imported.tracks {
            let n = self.project.tracks.len();
            let mut t = Track::new(it.name.clone(), TrackKind::Instrument, n);
            let end = it.notes.iter().map(|n| n.start + n.length).fold(0.0, f64::max);
            let bpb = self.project.beats_per_bar();
            let length = ((end / bpb).ceil() * bpb).max(bpb);
            t.clips.push(Clip {
                id: new_id(),
                name: it.name.clone(),
                start,
                length,
                muted: false,
                content: ClipContent::Midi(MidiClip { notes: it.notes, pattern_len: length }),
            });
            let tid = t.id;
            self.project.tracks.push(t);
            self.rebuild_graph();
            let inst = if it.drums { "drums" } else { "synth" };
            self.add_device(Some(tid), &DeviceChoice::Builtin(inst), true);
        }
        if let Some(bpm) = imported.bpm {
            if self.project.tracks.len() == count {
                self.set_bpm(bpm);
            }
        }
        self.status = format!("Imported {count} MIDI track(s) from {}", path.display());
    }

    // ------------------------------------------------------------------
    // Recording
    // ------------------------------------------------------------------

    pub fn start_recording(&mut self) {
        if self.recording.is_some() {
            return;
        }
        let audio_tracks: Vec<Id> =
            self.project.tracks.iter().filter(|t| t.armed && t.kind == TrackKind::Audio).map(|t| t.id).collect();
        let mut midi_tracks: Vec<Id> =
            self.project.tracks.iter().filter(|t| t.armed && t.kind == TrackKind::Instrument).map(|t| t.id).collect();
        if audio_tracks.is_empty() && midi_tracks.is_empty() {
            match self.sel_track.and_then(|id| self.project.track(id)) {
                Some(t) if t.kind == TrackKind::Instrument => midi_tracks.push(t.id),
                Some(t) => {
                    let id = t.id;
                    if let Some(t) = self.project.track_mut(id) {
                        t.armed = true;
                        t.sync_shared();
                    }
                    return self.start_recording();
                }
                None => {
                    self.status = "Arm a track (R button) to record".into();
                    return;
                }
            }
        }
        let rate = self.engine.as_ref().map(|e| e.input_rate).unwrap_or(0);
        if !audio_tracks.is_empty() && rate == 0 {
            self.status = "No audio input device available for recording".into();
            return;
        }
        // flush stale input
        if let Some(e) = &mut self.engine {
            if let Some(rx) = &mut e.rec_rx {
                let n = rx.slots();
                if let Ok(c) = rx.read_chunk(n) {
                    c.commit_all();
                }
            }
        }
        let start_beat = self.playhead_beats();
        self.recording = Some(Recording {
            start_beat,
            audio_tracks,
            midi_tracks,
            left: Vec::with_capacity(rate as usize * 60),
            right: Vec::with_capacity(rate as usize * 60),
            rate,
            notes: vec![],
            open: HashMap::new(),
        });
        self.with_graph(|g| g.set_playing(true));
        self.status = "● Recording...".into();
    }

    /// Moves captured input samples into the recording buffer (called every tick).
    pub fn drain_input(&mut self) {
        let Some(e) = &mut self.engine else { return };
        let Some(rx) = &mut e.rec_rx else { return };
        let n = rx.slots() & !1;
        if n == 0 {
            return;
        }
        let Ok(chunk) = rx.read_chunk(n) else { return };
        if let Some(rec) = &mut self.recording {
            if !rec.audio_tracks.is_empty() {
                let (a, b) = chunk.as_slices();
                for pair in a.chunks_exact(2).chain(b.chunks_exact(2)) {
                    rec.left.push(pair[0]);
                    rec.right.push(pair[1]);
                }
            }
        }
        chunk.commit_all();
    }

    pub fn stop_recording(&mut self) {
        self.drain_input();
        let Some(mut rec) = self.recording.take() else { return };
        let end_beat = self.playhead_beats();
        let sr = self.sample_rate() as u32;
        self.push_undo();
        if !rec.left.is_empty() && !rec.audio_tracks.is_empty() {
            let n = self.pool.sources.len() + 1;
            let src = AudioSource::new(format!("Recording {n}"), None, rec.rate, std::mem::take(&mut rec.left), std::mem::take(&mut rec.right));
            let src = if rec.rate != sr { src.resampled(sr) } else { src };
            let secs = src.duration_secs();
            let id = self.pool.add(src);
            for tid in &rec.audio_tracks {
                let clip = Clip {
                    id: new_id(),
                    name: format!("Recording {n}"),
                    start: rec.start_beat,
                    length: self.project.secs_to_beats(secs),
                    muted: false,
                    content: ClipContent::Audio(AudioClip {
                        source: id,
                        offset_secs: 0.0,
                        gain_db: 0.0,
                        fade_in: 0.0,
                        fade_out: 0.0,
                        looped: false,
                        stretch: false,
                        source_bpm: self.project.bpm,
                        pitch_semis: 0.0,
                        reverse: false,
                    }),
                };
                let cid = clip.id;
                if let Some(t) = self.project.track_mut(*tid) {
                    t.clips.push(clip);
                }
                self.sel_clip = Some((*tid, cid));
                self.sync_track_content(*tid);
            }
            self.status = format!("Recorded {secs:.2} s of audio");
        }
        // close hanging notes
        let open: Vec<(u8, (f64, u8))> = rec.open.drain().collect();
        for (p, (s, v)) in open {
            rec.notes.push(Note { pitch: p, start: s, length: (end_beat - s).max(0.05), velocity: v });
        }
        if !rec.notes.is_empty() && !rec.midi_tracks.is_empty() {
            let bpb = self.project.beats_per_bar();
            let start = (rec.start_beat / bpb).floor() * bpb;
            let mut notes: Vec<Note> = rec.notes.iter().map(|n| Note { start: n.start - start, ..*n }).collect();
            notes.sort_by(|a, b| a.start.total_cmp(&b.start));
            let end = notes.iter().map(|n| n.start + n.length).fold(0.0, f64::max);
            let length = ((end / bpb).ceil() * bpb).max(bpb);
            for tid in &rec.midi_tracks {
                let clip = Clip {
                    id: new_id(),
                    name: "MIDI Take".into(),
                    start,
                    length,
                    muted: false,
                    content: ClipContent::Midi(MidiClip { notes: notes.clone(), pattern_len: length }),
                };
                let cid = clip.id;
                if let Some(t) = self.project.track_mut(*tid) {
                    t.clips.push(clip);
                }
                self.sel_clip = Some((*tid, cid));
                self.sync_track_content(*tid);
            }
            self.status = format!("Recorded {} MIDI notes", notes.len());
        }
    }

    // ------------------------------------------------------------------
    // Project files
    // ------------------------------------------------------------------

    pub fn save_project_to(&mut self, path: &Path) -> Result<(), String> {
        let dir = path.parent().unwrap_or(Path::new("."));
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "project".into());
        let audio_dir = dir.join(format!("{stem}_audio"));
        let mut p = self.project.clone();
        p.name = stem.clone();
        // Sources actually used by clips
        let used: std::collections::HashSet<Id> = p
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter_map(|c| if let ClipContent::Audio(a) = &c.content { Some(a.source) } else { None })
            .collect();
        p.sources.clear();
        for id in used {
            let Some(src) = self.pool.get(id) else { continue };
            let file = match &src.path {
                Some(fp) if fp.exists() => fp.clone(),
                _ => {
                    std::fs::create_dir_all(&audio_dir).map_err(|e| e.to_string())?;
                    let f = audio_dir.join(format!("audio_{id}.wav"));
                    audio::save_source_wav(src, &f)?;
                    f
                }
            };
            p.sources.insert(id, file);
        }
        // Device states
        let save_slot = |s: &mut DeviceSlot| {
            if let Some(c) = &s.control {
                s.state = plugin::hex_encode(&c.save_state());
                s.bypass = c.bypassed();
                s.name = c.name();
            }
        };
        for t in &mut p.tracks {
            t.instrument.iter_mut().for_each(save_slot);
            t.fx.iter_mut().for_each(save_slot);
        }
        p.master.fx.iter_mut().for_each(save_slot);
        let json = serde_json::to_string_pretty(&p).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())?;
        // Remember where unsaved sources live now
        for (id, f) in &p.sources {
            if let Some(src) = self.pool.sources.get(id) {
                if src.path.is_none() {
                    let mut s = (**src).clone();
                    s.path = Some(f.clone());
                    self.pool.sources.insert(*id, Arc::new(s));
                }
            }
        }
        self.project_path = Some(path.to_path_buf());
        self.project.name = stem;
        self.dirty = false;
        Ok(())
    }

    pub fn open_project(&mut self, path: &Path) -> Result<(), String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut p: Project = serde_json::from_str(&text).map_err(|e| format!("Invalid project file: {e}"))?;
        self.reset_project();
        let mut warnings = Vec::new();
        // ids
        let mut max_id = 0;
        for t in &p.tracks {
            max_id = max_id.max(t.id);
            for c in &t.clips {
                max_id = max_id.max(c.id);
            }
            for s in t.instrument.iter().chain(t.fx.iter()) {
                max_id = max_id.max(s.id);
            }
        }
        for s in &p.master.fx {
            max_id = max_id.max(s.id);
        }
        for id in p.sources.keys() {
            max_id = max_id.max(*id);
        }
        bump_ids_past(max_id);
        // audio
        let sr = self.sample_rate() as u32;
        for (id, file) in &p.sources {
            match audio::load_file(file) {
                Ok(src) => {
                    let src = if src.sample_rate != sr { src.resampled(sr) } else { src };
                    self.pool.sources.insert(*id, Arc::new(src));
                }
                Err(e) => warnings.push(format!("missing audio {}: {e}", file.display())),
            }
        }
        // devices: instantiate after graph tracks exist
        let mut slots: Vec<(Option<Id>, DeviceSlot, bool)> = Vec::new();
        for t in &mut p.tracks {
            if let Some(s) = t.instrument.take() {
                slots.push((Some(t.id), s, true));
            }
            for s in t.fx.drain(..) {
                slots.push((Some(t.id), s, false));
            }
        }
        for s in p.master.fx.drain(..) {
            slots.push((None, s, false));
        }
        let master_shared = self.project.master.shared.clone();
        p.master.shared = master_shared;
        self.project = p;
        self.bpm_text = format!("{:.2}", self.project.bpm);
        self.rebuild_graph();
        for (track, slot, inst) in slots {
            let Some(choice) = self.choice_of(&slot.spec) else {
                warnings.push(format!("unknown device {}", slot.name));
                continue;
            };
            match self.create_device(&choice) {
                Ok(dev) => {
                    let state = plugin::hex_decode(&slot.state);
                    if !state.is_empty() {
                        dev.control.load_state(&state);
                    }
                    dev.control.set_bypassed(slot.bypass);
                    let sample = slot.sample_path.clone();
                    let new_slot = DeviceSlot { control: Some(dev.control.clone()), ..slot };
                    let id = self.insert_device(track, new_slot, dev, inst);
                    if let Some(sp) = sample {
                        self.load_sampler_sample(DevRef { track, slot: id }, &sp);
                    }
                }
                Err(e) => warnings.push(format!("{}: {e}", slot.name)),
            }
        }
        self.sel_device = None;
        self.sel_track = self.project.tracks.first().map(|t| t.id);
        self.project_path = Some(path.to_path_buf());
        self.dirty = false;
        self.update_midi_target();
        self.status = if warnings.is_empty() {
            format!("Opened {}", path.display())
        } else {
            format!("Opened with warnings: {}", warnings.join("; "))
        };
        Ok(())
    }

    // ------------------------------------------------------------------
    // Export
    // ------------------------------------------------------------------

    /// Renders the whole song offline on a worker thread.
    pub fn export_audio(&mut self, path: PathBuf) -> Option<iced::Task<Message>> {
        let engine = self.engine.as_ref()?;
        let end_beats = self.project.end_beat();
        if end_beats <= 0.0 {
            self.status = "Nothing to export: the project is empty".into();
            return None;
        }
        let sr = engine.sample_rate;
        let total = self.beats_to_samples(end_beats) as usize + sr as usize * 2; // 2 s tail
        let graph_arc = engine.graph.clone();
        let mut graph = graph_arc.lock().take()?;
        let fmt = self.export_format;
        self.exporting = true;
        self.status = format!("Exporting to {} ...", path.display());
        let (tx, rx) = iced::futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let result = (move || {
                    let saved = (graph.playing, graph.pos, graph.loop_on, graph.metronome);
                    graph.set_playing(false);
                    graph.seek(0);
                    graph.loop_on = false;
                    graph.metronome = false;
                    graph.preview = None;
                    let input = graph.input.take();
                    graph.set_playing(true);
                    let mut l = vec![0.0f32; total];
                    let mut r = vec![0.0f32; total];
                    graph.render_planar(&mut l, &mut r);
                    graph.set_playing(false);
                    graph.panic();
                    graph.seek(saved.1);
                    graph.loop_on = saved.2;
                    graph.metronome = saved.3;
                    graph.input = input;
                    *graph_arc.lock() = Some(graph);
                    let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
                    audio::write_file(&path, fmt, sr, &l, &r)
                        .map(|_| format!("Exported {} ({:.1} s, peak {:.1} dBFS)", path.display(), total as f64 / sr as f64, crate::device::gain_to_db(peak)))
            })();
            let _ = tx.send(result);
        });
        Some(iced::Task::perform(async move { rx.await.unwrap_or_else(|_| Err("export cancelled".into())) }, Message::ExportFinished))
    }

    pub fn export_midi(&mut self, path: &Path) {
        let tracks: Vec<(String, Vec<Note>)> = self
            .project
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Instrument)
            .map(|t| {
                let mut notes = Vec::new();
                for c in &t.clips {
                    if let ClipContent::Midi(m) = &c.content {
                        let reps = (c.length / m.pattern_len.max(0.0625)).ceil() as usize;
                        for k in 0..reps.max(1) {
                            for n in &m.notes {
                                let s = c.start + k as f64 * m.pattern_len + n.start;
                                if s < c.start + c.length && n.start < m.pattern_len {
                                    notes.push(Note { start: s, length: n.length.min(c.start + c.length - s), ..*n });
                                }
                            }
                        }
                    }
                }
                (t.name.clone(), notes)
            })
            .collect();
        self.status = match crate::midi::export_file(path, self.project.bpm, &tracks) {
            Ok(()) => format!("Exported MIDI to {}", path.display()),
            Err(e) => format!("MIDI export failed: {e}"),
        };
    }

    // ------------------------------------------------------------------
    // Audio devices
    // ------------------------------------------------------------------

    pub fn restart_audio(&mut self) {
        let old = self.engine.take();
        let graph = old.and_then(|e| e.shutdown());
        let out = self.output_device.clone();
        let inp = self.input_device.clone();
        match Engine::start(out.as_deref(), inp.as_deref(), graph, self.project.master.shared.clone()) {
            Ok(e) => {
                self.status = if e.status.is_empty() {
                    format!("Audio: {} @ {} Hz | Input: {}", e.output_name, e.sample_rate, if e.input_name.is_empty() { "none" } else { &e.input_name })
                } else {
                    e.status.clone()
                };
                self.midi.set_graph(e.graph.clone());
                self.engine = Some(e);
                self.pool.renders.clear();
                self.sync_transport();
                self.sync_all_content();
            }
            Err(e) => self.status = format!("Audio engine failed: {e}"),
        }
    }

    pub fn refresh_browser(&mut self) {
        let mut entries: Vec<(String, PathBuf, bool)> = std::fs::read_dir(&self.browser.dir)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        let p = e.path();
                        let name = e.file_name().to_string_lossy().to_string();
                        if name.starts_with('.') {
                            return None;
                        }
                        let is_dir = p.is_dir();
                        let is_project = p.extension().is_some_and(|x| x == "wsp");
                        (is_dir || audio::is_audio_file(&p) || audio::is_midi_file(&p) || is_project).then_some((name, p, is_dir))
                    })
                    .collect()
            })
            .unwrap_or_default();
        entries.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        self.browser.entries = entries;
    }
}

pub fn record_note(rec: &mut Recording, pitch: u8, on: bool, vel: u8, beat: f64) {
    if on {
        rec.open.insert(pitch, (beat, vel));
    } else if let Some((s, v)) = rec.open.remove(&pitch) {
        rec.notes.push(Note { pitch, start: s, length: (beat - s).max(0.02), velocity: v });
    }
}
