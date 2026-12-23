//! Message handling.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use iced::Task;
use iced::keyboard::{self, Key, key::Named};
use crate::shortcuts::Cmd;

use crate::app::*;
use crate::audio;
use crate::dsp::drums;
use crate::model::*;
use crate::plugin;

fn pick_file(title: &str, filters: &[(&str, &[&str])]) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new().set_title(title);
    for (name, ext) in filters {
        d = d.add_filter(*name, ext);
    }
    d.pick_file()
}

fn save_file(title: &str, name: &str, filters: &[(&str, &[&str])]) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new().set_title(title).set_file_name(name);
    for (n, ext) in filters {
        d = d.add_filter(*n, ext);
    }
    d.save_file()
}

const AUDIO_EXT: &[&str] = &["wav", "flac", "mp3", "ogg", "oga", "m4a", "aac", "aif", "aiff", "caf"];

/// Computer keyboard to MIDI note (FL Studio style typing keyboard), base C4 = 60.
fn typing_note(key: &str) -> Option<u8> {
    let lower = "zsxdcvgbhnjm";
    let upper = "q2w3er5t6y7ui9o0p";
    if let Some(i) = lower.find(key) {
        return Some(48 + i as u8);
    }
    upper.find(key).map(|i| 60 + i as u8)
}

impl App {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let is_tick = matches!(message, Message::Tick);
        if self.exporting && !matches!(message, Message::Tick | Message::ExportFinished(_)) {
            return Task::none();
        }
        if !is_tick
            && !matches!(
                message,
                Message::Menu(_) | Message::Key(_) | Message::MenuCategory(_) | Message::WindowOpened(_) | Message::WindowClosed(_)
            )
        {
            self.menu = None;
            self.menu_category = None;
        }
        let task = self.handle(message);
        if !is_tick {
            self.caches.clear();
        }
        task
    }

    fn selected_midi_clip_mut(&mut self) -> Option<(Id, &mut MidiClip)> {
        let (tid, cid) = self.sel_clip?;
        let clip = self.project.track_mut(tid)?.clip_mut(cid)?;
        match &mut clip.content {
            ClipContent::Midi(m) => Some((tid, m)),
            _ => None,
        }
    }

    pub fn selected_clip(&self) -> Option<(&Track, &Clip)> {
        let (tid, cid) = self.sel_clip?;
        let t = self.project.track(tid)?;
        Some((t, t.clip(cid)?))
    }

    fn selected_audio_clip_mut(&mut self) -> Option<(Id, &mut Clip)> {
        let (tid, cid) = self.sel_clip?;
        let clip = self.project.track_mut(tid)?.clip_mut(cid)?;
        matches!(clip.content, ClipContent::Audio(_)).then_some((tid, clip))
    }

    fn edit_selected_audio(&mut self, f: impl FnOnce(&mut Clip, &mut AudioClip)) {
        self.push_undo();
        if let Some((tid, clip)) = self.selected_audio_clip_mut() {
            let mut c = clip.clone();
            if let ClipContent::Audio(a) = &mut c.content {
                let mut a2 = a.clone();
                f(&mut c, &mut a2);
                c.content = ClipContent::Audio(a2);
            }
            *clip = c;
            self.sync_track_content(tid);
        }
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Noop => {}
            Message::Tick => self.tick(),
            Message::Key(ev) => return self.on_key(ev),
            Message::FileDropped(path) => {
                if audio::is_audio_file(&path) {
                    let beat = self.playhead_beats();
                    self.import_audio_at(&path, self.sel_track, beat);
                } else if audio::is_midi_file(&path) {
                    self.import_midi_file(&path);
                } else if path.extension().is_some_and(|e| e == "wsp") {
                    if let Err(e) = self.open_project(&path) {
                        self.status = e;
                    }
                }
            }
            Message::Menu(m) => {
                self.menu = if self.menu == m { None } else { m };
                self.menu_category = None;
            }

            // ---------------- transport
            Message::TogglePlay => {
                if self.engine.as_ref().is_some_and(|e| e.playing()) {
                    return self.handle(Message::Stop);
                } else {
                    return self.handle(Message::Play);
                }
            }
            Message::Play => {
                self.with_graph(|g| g.set_playing(true));
            }
            Message::Stop => {
                let was_playing = self.engine.as_ref().is_some_and(|e| e.playing());
                self.with_graph(|g| g.set_playing(false));
                if self.recording.is_some() {
                    self.stop_recording();
                } else if !was_playing {
                    // second stop: return to start (like most DAWs)
                    self.with_graph(|g| g.seek(0));
                }
            }
            Message::Record => {
                if self.recording.is_some() {
                    self.with_graph(|g| g.set_playing(false));
                    self.stop_recording();
                } else {
                    self.start_recording();
                }
            }
            Message::Rewind => {
                self.with_graph(|g| g.seek(0));
                self.scroll_beats = 0.0;
            }
            Message::ToEnd => {
                let s = self.beats_to_samples(self.project.end_beat());
                self.with_graph(|g| g.seek(s));
            }
            Message::ToggleLoop => {
                self.project.loop_on = !self.project.loop_on;
                self.sync_transport();
            }
            Message::ToggleMetronome => {
                self.project.metronome = !self.project.metronome;
                self.sync_transport();
            }
            Message::PlaceCursor(track, beat) => {
                let mut tasks = vec![self.handle(Message::ClipSelect(None))];
                if let Some(t) = track {
                    tasks.push(self.handle(Message::SelectTrack(t)));
                }
                tasks.push(self.handle(Message::Seek(beat)));
                return Task::batch(tasks);
            }
            Message::Seek(beat) => {
                let s = self.beats_to_samples(beat.max(0.0));
                self.with_graph(|g| g.seek(s));
                self.playhead = s;
            }
            Message::SetLoop(a, b) => {
                let (a, b) = if a <= b { (a, b) } else { (b, a) };
                if b - a > 0.01 {
                    self.project.loop_start = a.max(0.0);
                    self.project.loop_end = b;
                    self.project.loop_on = true;
                    self.sync_transport();
                }
            }
            Message::BpmText(t) => self.bpm_text = t,
            Message::BpmSubmit => match self.bpm_text.trim().replace(',', ".").parse::<f64>() {
                Ok(v) => {
                    self.push_undo();
                    self.set_bpm(v)
                }
                Err(_) => self.bpm_text = format!("{:.2}", self.project.bpm),
            },
            Message::BpmNudge(d) => {
                self.push_undo();
                let v = (self.project.bpm + d).round();
                self.set_bpm(v);
            }
            Message::SigNum(n) => {
                self.project.sig_num = n.clamp(1, 16);
                self.sync_transport();
                self.dirty = true;
            }
            Message::Panic => {
                self.with_graph(|g| g.panic());
                self.status = "All notes off".into();
            }
            Message::ToggleTypingKeyboard => {
                self.typing_keyboard = !self.typing_keyboard;
                self.status = if self.typing_keyboard {
                    "Typing keyboard ON: Z-M / Q-P play notes on the selected instrument".into()
                } else {
                    "Typing keyboard OFF".into()
                };
            }

            // ---------------- file
            Message::NewProject => {
                self.reset_project();
                let t = Track::new("Audio 1", TrackKind::Audio, 0);
                self.sel_track = Some(t.id);
                self.project.tracks.push(t);
                let t2 = Track::new("Instrument 1", TrackKind::Instrument, 1);
                let t2id = t2.id;
                self.project.tracks.push(t2);
                self.rebuild_graph();
                self.add_device(Some(t2id), &DeviceChoice::Builtin("synth"), true);
                self.dirty = false;
                self.status = "New project".into();
                self.update_midi_target();
            }
            Message::OpenProject => {
                if let Some(p) = pick_file("Open project", &[("Wavesmith project", &["wsp"])]) {
                    if let Err(e) = self.open_project(&p) {
                        self.status = e;
                    }
                }
            }
            Message::SaveProject => match self.project_path.clone() {
                Some(p) => {
                    self.status = match self.save_project_to(&p) {
                        Ok(()) => format!("Saved {}", p.display()),
                        Err(e) => format!("Save failed: {e}"),
                    }
                }
                None => return self.handle(Message::SaveProjectAs),
            },
            Message::SaveProjectAs => {
                if let Some(mut p) = save_file("Save project", &format!("{}.wsp", self.project.name), &[("Wavesmith project", &["wsp"])]) {
                    if p.extension().is_none() {
                        p.set_extension("wsp");
                    }
                    self.status = match self.save_project_to(&p) {
                        Ok(()) => format!("Saved {}", p.display()),
                        Err(e) => format!("Save failed: {e}"),
                    }
                }
            }
            Message::ImportAudio => {
                if let Some(files) = rfd::FileDialog::new().set_title("Import audio").add_filter("Audio", AUDIO_EXT).pick_files() {
                    let beat = self.playhead_beats();
                    for f in files {
                        self.import_audio_at(&f, self.sel_track, beat);
                    }
                }
            }
            Message::ImportMidi => {
                if let Some(p) = pick_file("Import MIDI file", &[("MIDI", &["mid", "midi"])]) {
                    self.import_midi_file(&p);
                }
            }
            Message::ExportFormat(f) => self.export_format = f,
            Message::ExportAudio => {
                let ext = self.export_format.extension();
                let name = format!("{}.{}", self.project.name, ext);
                if let Some(mut p) = save_file("Export audio", &name, &[(if ext == "wav" { "WAV" } else { "FLAC" }, &[ext])]) {
                    if p.extension().is_none() {
                        p.set_extension(ext);
                    }
                    if let Some(t) = self.export_audio(p) {
                        return t;
                    }
                }
            }
            Message::ExportFinished(r) => {
                self.exporting = false;
                self.status = r.unwrap_or_else(|e| format!("Export failed: {e}"));
            }
            Message::ExportMidi => {
                if let Some(mut p) = save_file("Export MIDI", &format!("{}.mid", self.project.name), &[("MIDI", &["mid"])]) {
                    if p.extension().is_none() {
                        p.set_extension("mid");
                    }
                    self.export_midi(&p);
                }
            }
            Message::Quit => return self.shutdown(),

            // ---------------- edit
            Message::Undo => self.do_undo(),
            Message::Redo => self.do_redo(),
            Message::DeleteSelection => {
                if let Some((t, c)) = self.sel_clip {
                    return self.handle(Message::ClipDelete(t, c));
                }
            }
            Message::Duplicate => {
                if let Some((tid, cid)) = self.sel_clip {
                    self.push_undo();
                    if let Some(t) = self.project.track_mut(tid) {
                        if let Some(c) = t.clip(cid).cloned() {
                            let mut n = c.clone();
                            n.id = new_id();
                            n.start = c.start + c.length;
                            let nid = n.id;
                            t.clips.push(n);
                            self.sel_clip = Some((tid, nid));
                        }
                    }
                    self.sync_track_content(tid);
                }
            }
            Message::Copy => {
                self.clipboard = self.selected_clip().map(|(_, c)| c.clone());
                if self.clipboard.is_some() {
                    self.status = "Clip copied".into();
                }
            }
            Message::Paste => {
                if let (Some(c), Some(tid)) = (self.clipboard.clone(), self.sel_track) {
                    let kind_ok = self.project.track(tid).is_some_and(|t| {
                        matches!((&c.content, t.kind), (ClipContent::Audio(_), TrackKind::Audio) | (ClipContent::Midi(_), TrackKind::Instrument))
                    });
                    if kind_ok {
                        self.push_undo();
                        let mut n = c;
                        n.id = new_id();
                        n.start = self.snap.apply(self.playhead_beats(), self.project.beats_per_bar());
                        let nid = n.id;
                        if let Some(t) = self.project.track_mut(tid) {
                            t.clips.push(n);
                        }
                        self.sel_clip = Some((tid, nid));
                        self.sync_track_content(tid);
                    } else {
                        self.status = "Clip type does not match the selected track".into();
                    }
                }
            }
            Message::SplitAtPlayhead => {
                let beat = self.playhead_beats();
                if let Some((tid, cid)) = self.sel_clip {
                    return self.handle(Message::ClipSplit(tid, cid, beat));
                }
            }
            Message::SetTool(t) => self.tool = t,
            Message::SetSnap(s) => self.snap = s,

            // ---------------- tracks
            Message::AddTrack(kind) => {
                let n = self.project.tracks.len();
                let count = self.project.tracks.iter().filter(|t| t.kind == kind).count() + 1;
                let name = match kind {
                    TrackKind::Audio => format!("Audio {count}"),
                    TrackKind::Instrument => format!("Instrument {count}"),
                };
                let t = Track::new(name, kind, n);
                let id = t.id;
                self.project.tracks.push(t);
                self.rebuild_graph();
                if kind == TrackKind::Instrument {
                    self.add_device(Some(id), &DeviceChoice::Builtin("synth"), true);
                }
                self.sel_track = Some(id);
                self.update_midi_target();
                self.dirty = true;
            }
            Message::AddInstrumentTrack(choice) => {
                self.popup = None;
                let n = self.project.tracks.len();
                let t = Track::new(choice.name(), TrackKind::Instrument, n);
                let id = t.id;
                self.project.tracks.push(t);
                self.rebuild_graph();
                self.add_device(Some(id), &choice, true);
                self.sel_track = Some(id);
                self.update_midi_target();
                self.dirty = true;
            }
            Message::RemoveTrack(id) => {
                if let Some(t) = self.project.track(id) {
                    for s in t.instrument.iter().chain(t.fx.iter()) {
                        if let Some(c) = &s.control {
                            c.close_editor();
                        }
                    }
                }
                self.project.tracks.retain(|t| t.id != id);
                if self.sel_track == Some(id) {
                    self.sel_track = self.project.tracks.first().map(|t| t.id);
                }
                if self.sel_clip.is_some_and(|(t, _)| t == id) {
                    self.sel_clip = None;
                }
                if self.sel_device.is_some_and(|d| d.track == Some(id)) {
                    self.sel_device = None;
                }
                self.undo.clear();
                self.redo.clear();
                self.rebuild_graph();
                self.update_midi_target();
                self.dirty = true;
                return self.close_windows_where(|k| match k {
                    ToolWindow::FxChain { track, .. } => track == Some(id),
                    ToolWindow::Instrument { track } => track == id,
                });
            }
            Message::SelectTrack(id) => {
                self.sel_track = Some(id);
                self.update_midi_target();
            }
            Message::TrackVolume(id, v) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.volume_db = v;
                    t.sync_shared();
                }
                self.dirty = true;
            }
            Message::TrackPan(id, v) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.pan = v;
                    t.sync_shared();
                }
                self.dirty = true;
            }
            Message::TrackMute(id) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.mute = !t.mute;
                    t.sync_shared();
                }
            }
            Message::TrackSolo(id) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.solo = !t.solo;
                    t.sync_shared();
                }
            }
            Message::TrackArm(id) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.armed = !t.armed;
                    t.sync_shared();
                }
                self.update_midi_target();
            }
            Message::TrackMonitor(id) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.monitor = !t.monitor;
                    t.sync_shared();
                }
            }
            Message::TrackRename(id, name) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.name = name;
                }
                self.dirty = true;
            }
            Message::TrackColor(id) => {
                if let Some(t) = self.project.track_mut(id) {
                    let i = TRACK_COLORS.iter().position(|c| *c == t.color).map(|i| i + 1).unwrap_or(0);
                    t.color = TRACK_COLORS[i % TRACK_COLORS.len()];
                }
            }
            Message::TrackMove(id, d) => {
                if let Some(i) = self.project.track_index(id) {
                    let j = i as i32 + d;
                    if j >= 0 && (j as usize) < self.project.tracks.len() {
                        self.project.tracks.swap(i, j as usize);
                        self.rebuild_graph();
                    }
                }
            }
            Message::MasterVolume(v) => {
                self.project.master.volume_db = v;
                self.project.master.sync_shared();
            }
            Message::MasterPan(v) => {
                self.project.master.pan = v;
                self.project.master.sync_shared();
            }

            // ---------------- timeline
            Message::ClipSelect(sel) => {
                self.sel_clip = sel;
                if let Some((t, _)) = sel {
                    self.sel_track = Some(t);
                    self.update_midi_target();
                }
                self.wave_sel = None;
                self.focus_piano_roll();
            }
            Message::ClipEdit(tid, cid, edit) => {
                self.push_undo();
                let bpb = self.project.beats_per_bar();
                match edit {
                    ClipEdit::Move { to_track, start } => {
                        let Some(mut clip) = self.project.track(tid).and_then(|t| t.clip(cid)).cloned() else {
                            return Task::none();
                        };
                        clip.start = start.max(0.0);
                        let compatible = self.project.track(to_track).is_some_and(|t| {
                            matches!((&clip.content, t.kind), (ClipContent::Audio(_), TrackKind::Audio) | (ClipContent::Midi(_), TrackKind::Instrument))
                        });
                        let dest = if compatible { to_track } else { tid };
                        if let Some(t) = self.project.track_mut(tid) {
                            t.clips.retain(|c| c.id != cid);
                        }
                        if let Some(t) = self.project.track_mut(dest) {
                            t.clips.push(clip);
                        }
                        self.sel_clip = Some((dest, cid));
                        self.sync_track_content(tid);
                        if dest != tid {
                            self.sync_track_content(dest);
                        }
                    }
                    ClipEdit::Resize { start, length, offset_delta } => {
                        let bpm = self.project.bpm;
                        if let Some(c) = self.project.track_mut(tid).and_then(|t| t.clip_mut(cid)) {
                            c.start = start.max(0.0);
                            c.length = length.max(1.0 / 64.0);
                            match &mut c.content {
                                ClipContent::Audio(a) => {
                                    // offset is in source seconds; beats -> seconds at clip playback rate
                                    let rate = if a.stretch && a.source_bpm > 0.0 { a.source_bpm } else { bpm };
                                    a.offset_secs = (a.offset_secs + offset_delta * 60.0 / rate).max(0.0);
                                }
                                ClipContent::Midi(m) => {
                                    if offset_delta.abs() > 1e-9 {
                                        // trimming the start of a MIDI clip shifts the notes
                                        for n in &mut m.notes {
                                            n.start -= offset_delta;
                                        }
                                        m.notes.retain(|n| n.start >= -1e-9);
                                    }
                                    let _ = bpb;
                                }
                            }
                        }
                        self.sync_track_content(tid);
                    }
                }
            }
            Message::ClipCreateMidi(tid, beat) => {
                let Some(t) = self.project.track(tid) else { return Task::none() };
                if t.kind != TrackKind::Instrument {
                    self.status = "MIDI clips go on instrument tracks — drop audio files on audio tracks".into();
                    return Task::none();
                }
                self.push_undo();
                let bpb = self.project.beats_per_bar();
                let start = Snap::Bar.floor(beat, bpb);
                let clip = Clip {
                    id: new_id(),
                    name: "Pattern".into(),
                    start,
                    length: bpb,
                    muted: false,
                    content: ClipContent::Midi(MidiClip { notes: vec![], pattern_len: bpb }),
                };
                let cid = clip.id;
                if let Some(t) = self.project.track_mut(tid) {
                    t.clips.push(clip);
                }
                self.sel_clip = Some((tid, cid));
                self.sel_track = Some(tid);
                self.sync_track_content(tid);
            }
            Message::ClipDelete(tid, cid) => {
                self.push_undo();
                if let Some(t) = self.project.track_mut(tid) {
                    t.clips.retain(|c| c.id != cid);
                }
                if self.sel_clip == Some((tid, cid)) {
                    self.sel_clip = None;
                }
                self.sync_track_content(tid);
            }
            Message::ClipSplit(tid, cid, at) => {
                let bpm = self.project.bpm;
                let Some(c) = self.project.track(tid).and_then(|t| t.clip(cid)).cloned() else { return Task::none() };
                if at <= c.start + 1e-6 || at >= c.start + c.length - 1e-6 {
                    return Task::none();
                }
                self.push_undo();
                let left_len = at - c.start;
                let mut right = c.clone();
                right.id = new_id();
                right.start = at;
                right.length = c.length - left_len;
                match &mut right.content {
                    ClipContent::Audio(a) => {
                        let rate = if a.stretch && a.source_bpm > 0.0 { a.source_bpm } else { bpm };
                        a.offset_secs += left_len * 60.0 / rate;
                        a.fade_in = 0.0;
                    }
                    ClipContent::Midi(m) => {
                        // flatten repeats then shift
                        let reps = (c.length / m.pattern_len.max(0.0625)).ceil() as usize;
                        let mut flat = vec![];
                        for k in 0..reps.max(1) {
                            for n in &m.notes {
                                let s = k as f64 * m.pattern_len + n.start;
                                if s >= left_len && s < c.length && n.start < m.pattern_len {
                                    flat.push(Note { start: s - left_len, ..*n });
                                }
                            }
                        }
                        m.notes = flat;
                        m.pattern_len = right.length;
                    }
                }
                if let Some(t) = self.project.track_mut(tid) {
                    if let Some(l) = t.clip_mut(cid) {
                        l.length = left_len;
                        if let ClipContent::Audio(a) = &mut l.content {
                            a.fade_out = 0.0;
                        }
                    }
                    t.clips.push(right);
                }
                self.sync_track_content(tid);
            }
            Message::ClipOpen(tid, cid) => {
                self.sel_clip = Some((tid, cid));
                self.sel_track = Some(tid);
                if let Some((_, c)) = self.selected_clip() {
                    let (dock, top) = match &c.content {
                        ClipContent::Audio(_) => (Dock::AudioEditor, None),
                        ClipContent::Midi(m) => (Dock::PianoRoll, Some(m.notes.iter().map(|n| n.pitch).max())),
                    };
                    self.dock = dock;
                    self.dock_visible = true;
                    if top.is_some() {
                        self.focus_piano_roll();
                    }
                }
                self.update_midi_target();
            }
            Message::ClipToggleLoop => self.edit_selected_audio(|_, a| a.looped = !a.looped),
            Message::ClipToggleStretch => {
                let bpm = self.project.bpm;
                self.edit_selected_audio(|c, a| {
                    a.stretch = !a.stretch;
                    if a.source_bpm <= 0.0 {
                        a.source_bpm = bpm;
                    }
                    // keep the same audio content within the clip
                    let factor = a.source_bpm / bpm;
                    if a.stretch {
                        c.length /= factor;
                    } else {
                        c.length *= factor;
                    }
                });
            }
            Message::ClipToggleReverse => self.edit_selected_audio(|_, a| a.reverse = !a.reverse),
            Message::ClipToggleMute => {
                if let Some((tid, cid)) = self.sel_clip {
                    self.push_undo();
                    if let Some(c) = self.project.track_mut(tid).and_then(|t| t.clip_mut(cid)) {
                        c.muted = !c.muted;
                    }
                    self.sync_track_content(tid);
                }
            }
            Message::ClipSourceBpm(text) => {
                if let Ok(v) = text.trim().parse::<f64>() {
                    if (20.0..=400.0).contains(&v) {
                        self.edit_selected_audio(|c, a| {
                            if a.stretch {
                                c.length *= v / a.source_bpm.max(1.0);
                            }
                            a.source_bpm = v;
                        });
                    }
                }
            }
            Message::ClipPitch(v) => self.edit_selected_audio(|_, a| a.pitch_semis = v.round()),
            Message::ClipGain(v) => {
                if let Some((tid, clip)) = self.selected_audio_clip_mut() {
                    if let ClipContent::Audio(a) = &mut clip.content {
                        a.gain_db = v;
                    }
                    self.sync_track_content(tid);
                }
            }
            Message::ClipFadeIn(v) => {
                if let Some((tid, clip)) = self.selected_audio_clip_mut() {
                    let max = clip.length;
                    if let ClipContent::Audio(a) = &mut clip.content {
                        a.fade_in = (v as f64).min(max);
                    }
                    self.sync_track_content(tid);
                }
            }
            Message::ClipFadeOut(v) => {
                if let Some((tid, clip)) = self.selected_audio_clip_mut() {
                    let max = clip.length;
                    if let ClipContent::Audio(a) = &mut clip.content {
                        a.fade_out = (v as f64).min(max);
                    }
                    self.sync_track_content(tid);
                }
            }
            Message::ClipRename(name) => {
                if let Some((tid, cid)) = self.sel_clip {
                    if let Some(c) = self.project.track_mut(tid).and_then(|t| t.clip_mut(cid)) {
                        c.name = name;
                    }
                }
            }
            Message::Scroll(d) => self.scroll_beats = (self.scroll_beats + d).max(0.0),
            Message::Zoom(f, anchor) => {
                let old = self.px_per_beat;
                self.px_per_beat = (self.px_per_beat * f).clamp(2.0, 400.0);
                // keep the anchor beat under the cursor
                let dx = (anchor - self.scroll_beats) * old as f64;
                self.scroll_beats = (anchor - dx / self.px_per_beat as f64).max(0.0);
            }
            Message::EmptyAreaDoubleClick => return self.handle(Message::AddTrack(TrackKind::Audio)),

            // ---------------- piano roll / step sequencer
            Message::NoteAdd(pitch, start, len) => {
                self.push_undo();
                self.pr.note_len = len;
                if let Some((tid, m)) = self.selected_midi_clip_mut() {
                    m.notes.push(Note { pitch, start: start.max(0.0), length: len.max(1.0 / 64.0), velocity: 100 });
                    self.sync_track_content(tid);
                }
                self.preview_note(pitch);
            }
            Message::NoteEdit(i, pitch, start, len) => {
                self.push_undo();
                self.pr.note_len = len;
                if let Some((tid, m)) = self.selected_midi_clip_mut() {
                    if let Some(n) = m.notes.get_mut(i) {
                        let changed_pitch = n.pitch != pitch;
                        n.pitch = pitch.min(127);
                        n.start = start.max(0.0);
                        n.length = len.max(1.0 / 64.0);
                        self.sync_track_content(tid);
                        if changed_pitch {
                            self.preview_note(pitch);
                        }
                    }
                }
            }
            Message::NoteDelete(i) => {
                self.push_undo();
                if let Some((tid, m)) = self.selected_midi_clip_mut() {
                    if i < m.notes.len() {
                        m.notes.remove(i);
                    }
                    self.sync_track_content(tid);
                }
            }
            Message::NoteVelocity(i, v) => {
                if let Some((tid, m)) = self.selected_midi_clip_mut() {
                    if let Some(n) = m.notes.get_mut(i) {
                        n.velocity = v.clamp(1, 127);
                    }
                    self.sync_track_content(tid);
                }
            }
            Message::NotePreview(p, on) => {
                self.live_note(p, on, 100);
            }
            Message::PrScroll(dx, dy) => {
                self.pr.scroll_beats = (self.pr.scroll_beats + dx).max(0.0);
                self.pr.top_key = (self.pr.top_key + dy).clamp(12.0, 127.0);
            }
            Message::PrZoom(f) => self.pr.px_per_beat = (self.pr.px_per_beat * f).clamp(8.0, 600.0),
            Message::PatternLength(len) => {
                self.push_undo();
                if let Some((tid, cid)) = self.sel_clip {
                    if let Some(c) = self.project.track_mut(tid).and_then(|t| t.clip_mut(cid)) {
                        if let ClipContent::Midi(m) = &mut c.content {
                            let old = m.pattern_len;
                            m.pattern_len = len;
                            if (c.length - old).abs() < 1e-9 || c.length < len {
                                c.length = len;
                            }
                        }
                    }
                    self.sync_track_content(tid);
                }
            }
            Message::Quantize => {
                let bpb = self.project.beats_per_bar();
                let snap = if self.snap == Snap::Off { Snap::Sixteenth } else { self.snap };
                self.push_undo();
                if let Some((tid, m)) = self.selected_midi_clip_mut() {
                    for n in &mut m.notes {
                        n.start = snap.apply(n.start, bpb);
                    }
                    self.sync_track_content(tid);
                    self.status = format!("Quantized to {snap}");
                }
            }
            Message::StepToggle(pitch, step) => {
                self.push_undo();
                if let Some((tid, m)) = self.selected_midi_clip_mut() {
                    let t = step as f64 * 0.25;
                    if let Some(i) = m.notes.iter().position(|n| n.pitch == pitch && (n.start - t).abs() < 0.01) {
                        m.notes.remove(i);
                    } else {
                        m.notes.push(Note { pitch, start: t, length: 0.25, velocity: 100 });
                        self.preview_note(pitch);
                    }
                    self.sync_track_content(tid);
                }
            }
            Message::DefaultNoteLen(l) => self.pr.note_len = l,

            // ---------------- audio editor
            Message::WaveSelect(sel) => self.wave_sel = sel,
            Message::WaveOp(op) => {
                let Some((_, clip)) = self.selected_clip() else { return Task::none() };
                let ClipContent::Audio(a) = &clip.content else { return Task::none() };
                let sid = a.source;
                let Some(src) = self.pool.get(sid).cloned() else { return Task::none() };
                let (s, e) = self.wave_sel.unwrap_or((0, src.len()));
                if e <= s {
                    return Task::none();
                }
                self.push_undo();
                let edited = src.edit(op, s, e);
                self.pool.replace(sid, edited);
                if matches!(op, audio::EditOp::Trim | audio::EditOp::Delete) {
                    self.wave_sel = None;
                }
                let tracks: Vec<Id> = self.project.tracks.iter().map(|t| t.id).collect();
                for t in tracks {
                    self.sync_track_content(t);
                }
                self.status = format!("Applied {op:?}");
            }

            // ---------------- devices
            Message::AddDevice(track, choice, inst) => {
                self.popup = None;
                let Some(slot) = self.add_device(track, &choice, inst) else { return Task::none() };
                // Show the new device in its dedicated window.
                let is_inst = inst && track.and_then(|t| self.project.track(t)).is_some_and(|t| t.kind == TrackKind::Instrument);
                return match (is_inst, track) {
                    (true, Some(t)) => self.open_tool_window(ToolWindow::Instrument { track: t }),
                    _ => self.open_tool_window(ToolWindow::FxChain { track, selected: Some(slot) }),
                };
            }
            Message::RemoveDevice(r) => self.remove_device(r),
            Message::MoveDevice(r, d) => self.move_device(r, d),
            Message::SelectDevice(r) => {
                self.sel_device = Some(r);
                let is_inst = r
                    .track
                    .and_then(|t| self.project.track(t))
                    .and_then(|t| t.instrument.as_ref())
                    .is_some_and(|s| s.id == r.slot);
                return match (is_inst, r.track) {
                    (true, Some(t)) => self.open_tool_window(ToolWindow::Instrument { track: t }),
                    _ => self.open_tool_window(ToolWindow::FxChain { track: r.track, selected: Some(r.slot) }),
                };
            }
            Message::BypassDevice(r) => {
                if let Some(c) = self.device_slot(&r).and_then(|s| s.control.clone()) {
                    c.set_bypassed(!c.bypassed());
                }
            }
            Message::Param(r, i, v) => {
                if let Some(c) = self.device_slot(&r).and_then(|s| s.control.clone()) {
                    c.set_param(i, v);
                    self.dirty = true;
                }
            }
            Message::OpenEditor(r) => {
                if let Some(c) = self.device_slot(&r).and_then(|s| s.control.clone()) {
                    if let Err(e) = c.open_editor() {
                        self.status = format!("Cannot open editor: {e}");
                    }
                }
            }
            Message::CloseEditor(r) => {
                if let Some(c) = self.device_slot(&r).and_then(|s| s.control.clone()) {
                    c.close_editor();
                }
            }
            Message::LoadSample(r) => {
                if let Some(p) = pick_file("Load sample", &[("Audio", AUDIO_EXT)]) {
                    self.load_sampler_sample(r, &p);
                }
            }
            Message::ParamFilter(s) => self.param_filter = s,

            // ---------------- browser
            Message::BrowseDir(p) => {
                self.browser.dir = p;
                self.refresh_browser();
            }
            Message::BrowseUp => {
                if let Some(p) = self.browser.dir.parent() {
                    self.browser.dir = p.to_path_buf();
                    self.refresh_browser();
                }
            }
            Message::BrowserPreview(p) => {
                if audio::is_audio_file(&p) {
                    match audio::load_file(&p) {
                        Ok(src) => {
                            let src = std::sync::Arc::new(src);
                            self.with_graph(|g| g.preview = Some((src, 0.0)));
                        }
                        Err(e) => self.status = e,
                    }
                }
            }
            Message::StopPreview => {
                self.with_graph(|g| g.preview = None);
            }
            Message::BrowserAdd(p) => {
                if audio::is_audio_file(&p) {
                    let beat = self.playhead_beats();
                    self.import_audio_at(&p, self.sel_track, beat);
                } else if audio::is_midi_file(&p) {
                    self.import_midi_file(&p);
                } else if p.extension().is_some_and(|e| e == "wsp") {
                    if let Err(e) = self.open_project(&p) {
                        self.status = e;
                    }
                } else if p.is_dir() {
                    return self.handle(Message::BrowseDir(p));
                }
            }
            Message::SamplesSource(src) => {
                self.samples.source = src.clone();
                self.samples.scanning = true;
                self.samples.loaded = true;
                let needs_factory = src == SampleSource::Factory && !crate::samples::factory_ready();
                if needs_factory {
                    self.samples.generating = true;
                    self.status = "Rendering the factory sample library from the built-in instruments...".into();
                    let (tx, rx) = iced::futures::channel::oneshot::channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::samples::generate_factory());
                    });
                    return Task::perform(async move { rx.await.unwrap_or_else(|_| Err("cancelled".into())) }, Message::SamplesGenerated);
                }
                let favs = self.user.sample_favorites.clone();
                let (tx, rx) = iced::futures::channel::oneshot::channel();
                let s2 = src.clone();
                std::thread::spawn(move || {
                    let list = match &s2 {
                        SampleSource::Factory => crate::samples::scan(&crate::samples::factory_dir()),
                        SampleSource::Favorites => crate::samples::entries_for(&favs),
                        SampleSource::Folder(p) => crate::samples::scan(p),
                    };
                    let _ = tx.send(list);
                });
                return Task::perform(async move { rx.await.unwrap_or_default() }, move |l| Message::SamplesScanned(src.clone(), l));
            }
            Message::SamplesScanned(src, list) => {
                if src == self.samples.source {
                    self.samples.scanning = false;
                    self.samples.entries = list;
                }
            }
            Message::SamplesGenerated(res) => {
                self.samples.generating = false;
                match res {
                    Ok(n) => self.status = format!("Factory sample library ready: {n} samples"),
                    Err(e) => {
                        self.samples.scanning = false;
                        self.status = format!("Could not render the factory samples: {e}");
                        return Task::none();
                    }
                }
                if self.samples.source == SampleSource::Factory {
                    return self.handle(Message::SamplesSource(SampleSource::Factory));
                }
                self.samples.scanning = false;
            }
            Message::SamplesRegenerate => {
                if self.samples.generating {
                    return Task::none();
                }
                let _ = std::fs::remove_file(crate::samples::factory_dir().join(".version"));
                return self.handle(Message::SamplesSource(SampleSource::Factory));
            }
            Message::SamplesSearch(s) => self.samples.search = s,
            Message::SamplesCategory(c) => self.samples.category = c,
            Message::SamplesAutoPreview(on) => {
                self.samples.auto_preview = on;
                if !on {
                    self.with_graph(|g| g.preview = None);
                }
            }
            Message::SamplesClick(p) => {
                let again = self.samples.selected.as_ref() == Some(&p);
                self.samples.selected = Some(p.clone());
                if self.samples.auto_preview || again {
                    return self.handle(Message::BrowserPreview(p));
                }
            }
            Message::SamplesFavorite(p) => {
                let favs = &mut self.user.sample_favorites;
                if let Some(i) = favs.iter().position(|f| *f == p) {
                    favs.remove(i);
                } else {
                    favs.push(p);
                }
                self.user.save();
                if self.samples.source == SampleSource::Favorites {
                    self.samples.entries = crate::samples::entries_for(&self.user.sample_favorites);
                }
            }
            Message::SamplesAddFolder => {
                if let Some(dir) = rfd::FileDialog::new().set_title("Add a sample folder").pick_folder() {
                    if !self.user.sample_folders.contains(&dir) {
                        self.user.sample_folders.push(dir.clone());
                        self.user.save();
                    }
                    return self.handle(Message::SamplesSource(SampleSource::Folder(dir)));
                }
            }
            Message::SamplesRemoveFolder(dir) => {
                self.user.sample_folders.retain(|d| *d != dir);
                self.user.save();
                if self.samples.source == SampleSource::Folder(dir) {
                    return self.handle(Message::SamplesSource(SampleSource::Factory));
                }
            }
            Message::SamplesNewTrack(p) => {
                let beat = self.playhead_beats();
                self.import_audio_at(&p, None, beat);
            }
            Message::RescanPlugins => {
                if self.scanning {
                    return Task::none();
                }
                self.scanning = true;
                self.status = "Scanning plug-ins (each plug-in is probed in a separate process)...".into();
                let (tx, rx) = iced::futures::channel::oneshot::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(plugin::full_scan());
                });
                return Task::perform(async move { rx.await.unwrap_or_default() }, |(l, e)| Message::ScanFinished(l, e));
            }
            Message::ScanFinished(list, errors) => {
                self.scanning = false;
                let n2 = list.iter().filter(|p| p.format == plugin::PluginFormat::Vst2).count();
                let n3 = list.len() - n2;
                self.plugins = list;
                self.status = format!(
                    "Found {n2} VST2 and {n3} VST3 plug-ins{}",
                    if errors.is_empty() { String::new() } else { format!(" ({} failed to load)", errors.len()) }
                );
            }
            Message::PluginFilter(s) => self.plugin_filter = s,

            // ---------------- settings
            Message::OpenSettings => {
                let (outputs, inputs) = crate::engine::list_devices();
                self.settings = Some(Settings { outputs, inputs, midi_ports: crate::midi::MidiInputs::available_ports() });
                self.shortcut_editor = None;
            }
            Message::CloseSettings => {
                self.settings = None;
                self.shortcut_editor = None;
            }
            Message::SetOutputDevice(n) => {
                self.output_device = Some(n);
                self.restart_audio();
                self.user.output_device = self.output_device.clone();
                self.user.save();
            }
            Message::SetInputDevice(n) => {
                self.input_device = Some(n);
                self.restart_audio();
                self.user.input_device = self.input_device.clone();
                self.user.save();
            }
            Message::MidiToggle(name) => {
                if self.midi.is_connected(&name) {
                    self.midi.disconnect(&name);
                } else if let Err(e) = self.midi.connect(&name) {
                    self.status = e;
                }
            }
            Message::ShowAbout(b) => self.about = b,
            // "Keyboard Shortcuts" tab of the Settings dialog (false = back to Audio & MIDI)
            Message::OpenShortcuts(open) => {
                self.menu = None;
                self.about = false;
                if open && self.settings.is_none() {
                    let _ = self.handle(Message::OpenSettings);
                }
                self.shortcut_editor = open.then(ShortcutEditor::default);
            }
            Message::ShortcutCapture(c) => {
                if let Some(ed) = &mut self.shortcut_editor {
                    ed.capture = c;
                    ed.notice = if c.is_some() { "Press the new key (Esc cancels)".into() } else { String::new() };
                }
            }
            Message::ShortcutClear(cmd, slot) => {
                self.keymap.clear(cmd, slot);
                self.keymap.save();
            }
            Message::ShortcutReset(cmd) => {
                self.keymap.reset(cmd);
                self.keymap.save();
            }
            Message::ShortcutResetAll => {
                self.keymap = crate::shortcuts::Keymap::default();
                self.keymap.save();
                if let Some(ed) = &mut self.shortcut_editor {
                    ed.notice = "All shortcuts restored to their defaults".into();
                }
            }
            Message::NudgeCursor(n, bars) => {
                let step = if bars { self.project.beats_per_bar() as f64 } else { 1.0 };
                let now = self.playhead_beats();
                // from between grid lines, the first step lands on the nearest line
                let target = if n < 0 { ((now / step) - 1e-6).ceil() - 1.0 } else { ((now / step) + 1e-6).floor() + 1.0 };
                let target = (target + (n.abs() - 1) as f64 * n.signum() as f64) * step;
                return self.handle(Message::Seek(target.max(0.0)));
            }

            Message::Dock(d) => {
                if self.dock == d && self.dock_visible {
                    self.dock_visible = false;
                } else {
                    self.dock = d;
                    self.dock_visible = true;
                    if d == Dock::PianoRoll {
                        self.focus_piano_roll();
                    }
                    if d == Dock::Samples && !self.samples.loaded && !self.samples.scanning {
                        return self.handle(Message::SamplesSource(self.samples.source.clone()));
                    }
                }
            }
            Message::ToggleDock => self.dock_visible = !self.dock_visible,
            Message::Workflow(w) => {
                let d = w.dock();
                // stay on a window of the same step (e.g. Channel Rack while composing)
                let d = if Workflow::of(self.dock) == Some(w) { self.dock } else { d };
                if !(self.dock == d && self.dock_visible) {
                    return self.handle(Message::Dock(d));
                }
            }
            Message::ToggleWorkflowBar => {
                self.user.workflow_bar = !self.user.workflow_bar;
                self.user.save();
            }

            // ---------------- dedicated windows
            Message::OpenFxChain(track, selected) => return self.open_tool_window(ToolWindow::FxChain { track, selected }),
            Message::OpenInstrument(track) => return self.open_tool_window(ToolWindow::Instrument { track }),
            Message::FxSelect(window, slot) => {
                if let Some(ToolWindow::FxChain { selected, track }) = self.windows.get_mut(&window) {
                    *selected = Some(slot);
                    self.sel_device = Some(DevRef { track: *track, slot });
                }
            }
            Message::ReplaceInstrument(track, choice) => {
                self.popup = None;
                self.add_device(Some(track), &choice, true);
            }
            Message::KeyNote(track, pitch, on) => self.key_note(track, pitch, on),
            Message::KeyGlide(track, from, to) => {
                self.key_note(track, from, false);
                self.key_note(track, to, true);
            }
            Message::PlayFromStart => {
                self.with_graph(|g| {
                    g.seek(0);
                    g.set_playing(true);
                });
                self.scroll_beats = 0.0;
            }
            Message::WindowOpened(_) => {}
            Message::WindowCloseRequested(id) => {
                if Some(id) == self.main_window {
                    return self.shutdown();
                }
                self.windows.remove(&id);
                return iced::window::close(id);
            }
            Message::WindowClosed(id) => {
                if Some(id) == self.main_window {
                    return self.shutdown();
                }
                if self.popup.as_ref().is_some_and(|m| m.window == id) {
                    self.popup = None;
                }
                self.channel_tab.remove(&id);
                self.windows.remove(&id);
            }

            // ---------------- Discord
            // ---------------- presets
            Message::LoadPreset(r, choice) => {
                self.popup = None;
                self.load_preset(r, &choice);
            }
            Message::OpenPopup(window, kind) => {
                // toggle; presets open on the category of the current preset
                if self.popup.as_ref().is_some_and(|m| m.window == window && m.kind == kind) {
                    self.popup = None;
                } else {
                    let category = match kind {
                        PopupKind::Presets(dev) => self
                            .device_slot(&dev)
                            .and_then(|s| s.preset.clone())
                            .and_then(|p| p.split_once(" / ").map(|(c, _)| c.to_string())),
                        _ => None,
                    };
                    self.popup = Some(Popup { window, kind, category });
                }
            }
            Message::ClosePopup => self.popup = None,
            Message::PopupCategory(c) => {
                if let Some(m) = &mut self.popup {
                    m.category = Some(c);
                }
            }
            Message::MenuCategory(c) => self.menu_category = Some(c),
            Message::InstrumentTab(window, channel) => {
                if channel {
                    self.channel_tab.insert(window);
                } else {
                    self.channel_tab.remove(&window);
                }
            }
            Message::ChannelOpt(track, opts) => {
                if let Some(t) = self.project.track_mut(track) {
                    t.channel = opts;
                }
                self.with_graph(|g| {
                    if let Some(t) = g.track_mut(track) {
                        t.channel = opts;
                    }
                });
                self.dirty = true;
            }
            Message::PresetStep(r, delta) => {
                let Some((id, current)) = self.preset_context(&r) else { return Task::none() };
                let list = crate::presets::choices(&id, self.user_presets.get(&id).map(|v| v.as_slice()).unwrap_or(&[]));
                if list.is_empty() {
                    return Task::none();
                }
                let idx = current.and_then(|c| list.iter().position(|p| p.to_string() == c));
                let next = match idx {
                    Some(i) => (i as i32 + delta).rem_euclid(list.len() as i32) as usize,
                    None if delta < 0 => list.len() - 1,
                    None => 0,
                };
                let choice = list[next].clone();
                self.load_preset(r, &choice);
            }
            Message::PresetInit(r) => {
                self.popup = None;
                if let Some(c) = self.device_slot(&r).and_then(|s| s.control.clone()) {
                    crate::presets::apply(c.as_ref(), std::iter::empty());
                }
                if let Some(slot) = self.device_slot_mut(&r) {
                    slot.preset = Some("Init".into());
                }
                self.dirty = true;
            }
            Message::PresetNameText(t) => self.preset_name_text = t,
            Message::SavePreset(r) => {
                let name = self.preset_name_text.trim().to_string();
                let Some((id, _)) = self.preset_context(&r) else { return Task::none() };
                if name.is_empty() {
                    self.status = "Type a name for the preset first".into();
                    return Task::none();
                }
                let Some(ctrl) = self.device_slot(&r).and_then(|s| s.control.clone()) else { return Task::none() };
                let preset = crate::presets::UserPreset { name: name.clone(), values: crate::presets::capture(ctrl.as_ref()) };
                match crate::presets::save_user(&id, &preset) {
                    Ok(()) => {
                        self.user_presets.insert(id.clone(), crate::presets::load_user(&id));
                        if let Some(slot) = self.device_slot_mut(&r) {
                            slot.preset = Some(format!("User / {name}"));
                        }
                        self.preset_name_text.clear();
                        self.status = format!("Saved preset '{name}'");
                    }
                    Err(e) => self.status = format!("Could not save preset: {e}"),
                }
            }
            Message::DeletePreset(r) => {
                let Some((id, current)) = self.preset_context(&r) else { return Task::none() };
                if let Some(name) = current.as_deref().and_then(|c| c.strip_prefix("User / ")) {
                    match crate::presets::delete_user(&id, name) {
                        Ok(()) => {
                            self.status = format!("Deleted preset '{name}'");
                            self.user_presets.insert(id.clone(), crate::presets::load_user(&id));
                            if let Some(slot) = self.device_slot_mut(&r) {
                                slot.preset = None;
                            }
                        }
                        Err(e) => self.status = format!("Could not delete preset: {e}"),
                    }
                }
            }

            Message::ToggleDiscord => {
                self.user.discord_presence = !self.user.discord_presence;
                self.user.save();
                self.restart_presence();
            }
        }
        Task::none()
    }

    /// Scrolls the piano roll so that the selected clip's notes are visible.
    pub fn focus_piano_roll(&mut self) {
        let Some((_, c)) = self.selected_clip() else { return };
        let ClipContent::Midi(m) = &c.content else { return };
        if m.notes.is_empty() {
            return;
        }
        let hi = m.notes.iter().map(|n| n.pitch).max().unwrap_or(60) as f32;
        let lo = m.notes.iter().map(|n| n.pitch).min().unwrap_or(60) as f32;
        // ~16 rows are visible at the default zoom; keep the note range centred
        let visible = 16.0;
        let top = if hi - lo + 2.0 < visible { (hi + lo) / 2.0 + visible / 2.0 } else { hi + 2.0 };
        self.pr.top_key = top.round().clamp(12.0, 127.0);
        self.pr.scroll_beats = 0.0;
    }

    /// Opens (or focuses) a dedicated tool window.
    pub fn open_tool_window(&mut self, kind: ToolWindow) -> Task<Message> {
        let same_target = |a: &ToolWindow, b: &ToolWindow| match (a, b) {
            (ToolWindow::FxChain { track: x, .. }, ToolWindow::FxChain { track: y, .. }) => x == y,
            (ToolWindow::Instrument { track: x }, ToolWindow::Instrument { track: y }) => x == y,
            _ => false,
        };
        if let Some((id, existing)) = self.windows.iter_mut().find(|(_, k)| same_target(k, &kind)) {
            if let (ToolWindow::FxChain { selected: s, .. }, ToolWindow::FxChain { selected: Some(new), .. }) = (existing, kind) {
                *s = Some(new);
            }
            return iced::window::gain_focus(*id);
        }
        let size = match kind {
            ToolWindow::FxChain { .. } => iced::Size::new(860.0, 470.0),
            ToolWindow::Instrument { .. } => iced::Size::new(860.0, 580.0),
        };
        let (id, open) = iced::window::open(crate::branding::window_settings(size, iced::Size::new(520.0, 320.0)));
        self.windows.insert(id, kind);
        open.map(Message::WindowOpened)
    }

    fn close_windows_where(&mut self, f: impl Fn(ToolWindow) -> bool) -> Task<Message> {
        let ids: Vec<iced::window::Id> = self.windows.iter().filter(|(_, k)| f(**k)).map(|(id, _)| *id).collect();
        for id in &ids {
            self.windows.remove(id);
        }
        Task::batch(ids.into_iter().map(iced::window::close))
    }

    /// Closes plug-in editors, stops Discord presence and exits.
    fn shutdown(&mut self) -> Task<Message> {
        for c in self.all_controls() {
            c.close_editor();
        }
        self.presence = None;
        self.user.save();
        iced::exit()
    }

    pub fn restart_presence(&mut self) {
        self.presence = None;
        self.presence = crate::discord::start_if_enabled(self.user.discord_presence);
    }

    /// Built-in device id and current preset name of a slot.
    pub fn preset_context(&self, r: &DevRef) -> Option<(String, Option<String>)> {
        let slot = self.device_slot(r)?;
        match &slot.spec {
            DeviceSpec::Builtin { id } => Some((id.clone(), slot.preset.clone())),
            _ => None,
        }
    }

    fn load_preset(&mut self, r: DevRef, choice: &crate::presets::PresetChoice) {
        let Some((id, _)) = self.preset_context(&r) else { return };
        let Some(ctrl) = self.device_slot(&r).and_then(|s| s.control.clone()) else { return };
        let unknown = if choice.user {
            let Some(p) = self.user_presets.get(&id).and_then(|v| v.iter().find(|p| p.name == choice.name)).cloned() else { return };
            crate::presets::apply(ctrl.as_ref(), p.values.iter().map(|(k, v)| (k.as_str(), *v)))
        } else {
            let Some(p) = crate::presets::factory(&id).iter().find(|p| p.name == choice.name) else { return };
            crate::presets::apply(ctrl.as_ref(), p.values.iter().copied())
        };
        if !unknown.is_empty() {
            self.status = format!("Preset loaded; ignored unknown parameters: {}", unknown.join(", "));
        }
        if let Some(slot) = self.device_slot_mut(&r) {
            slot.preset = Some(choice.to_string());
        }
        self.dirty = true;
    }

    /// Plays a note on a specific track (on-screen keyboard).
    fn key_note(&mut self, track: Id, pitch: u8, on: bool) {
        let data = if on { [0x90, pitch, 100] } else { [0x80, pitch, 0] };
        self.with_graph(|g| {
            if let Some(t) = g.track_mut(track) {
                t.live.push(crate::device::MidiEvent { offset: 0, data });
            }
        });
    }

    fn preview_note(&mut self, pitch: u8) {
        // short audition of edited notes when stopped
        if self.engine.as_ref().is_some_and(|e| e.playing()) {
            return;
        }
        let Some((tid, _)) = self.sel_clip else { return };
        self.with_graph(|g| {
            if let Some(t) = g.track_mut(tid) {
                t.live.push(crate::device::MidiEvent { offset: 0, data: [0x90, pitch, 100] });
            }
        });
        self.preview_notes.push(pitch);
    }

    fn tick(&mut self) {
        let Some(e) = &self.engine else { return };
        self.playhead = e.position();
        self.cpu = e.shared.cpu.get();
        self.input_meter = (self.input_meter * 0.8).max(e.input_peak.take());
        let playing = e.playing();
        // release auditioned notes
        if !self.preview_notes.is_empty() {
            let notes = std::mem::take(&mut self.preview_notes);
            let tid = self.sel_clip.map(|(t, _)| t);
            self.with_graph(|g| {
                if let Some(t) = tid.and_then(|t| g.track_mut(t)) {
                    for p in notes {
                        t.live.push(crate::device::MidiEvent { offset: 0, data: [0x80, p, 0] });
                    }
                }
            });
        }
        // meters (with falloff)
        for t in &self.project.tracks {
            let l = t.shared.peak_l.take();
            let r = t.shared.peak_r.take();
            let m = self.meters.entry(t.id).or_insert((0.0, 0.0));
            m.0 = (m.0 * 0.82).max(l);
            m.1 = (m.1 * 0.82).max(r);
        }
        let ml = self.project.master.shared.peak_l.take();
        let mr = self.project.master.shared.peak_r.take();
        self.master_meter = ((self.master_meter.0 * 0.82).max(ml), (self.master_meter.1 * 0.82).max(mr));

        // recording
        if self.recording.is_some() {
            self.drain_input();
        } else if let Some(e) = &mut self.engine {
            // keep the record ring empty when not recording
            if let Some(rx) = &mut e.rec_rx {
                let n = rx.slots();
                if n > 0 {
                    if let Ok(c) = rx.read_chunk(n) {
                        c.commit_all();
                    }
                }
            }
        }
        // MIDI input -> recording
        let pos_beats = self.playhead_beats();
        while let Ok(m) = self.midi.rx.try_recv() {
            let st = m.data[0] & 0xF0;
            if let Some(rec) = &mut self.recording {
                if st == 0x90 && m.data[2] > 0 {
                    crate::session::record_note(rec, m.data[1], true, m.data[2], pos_beats);
                } else if st == 0x80 || st == 0x90 {
                    crate::session::record_note(rec, m.data[1], false, 0, pos_beats);
                }
            }
        }

        // follow playhead
        if playing {
            let beat = self.playhead_beats();
            let visible = 1400.0 / self.px_per_beat as f64;
            if beat > self.scroll_beats + visible * 0.9 || beat < self.scroll_beats {
                self.scroll_beats = (beat - visible * 0.1).max(0.0);
            }
        }

        // plugin editors
        let closed = crate::plugin::editor_window::pump_events();
        for c in self.all_controls() {
            if c.editor_open() {
                let win = crate::plugin::vst2::editor_window(c.as_ref()).or_else(|| crate::plugin::vst3::editor_window(c.as_ref()));
                if win.is_some_and(|w| closed.contains(&w)) {
                    c.close_editor();
                } else {
                    c.idle();
                }
            }
        }
        let _ = Ordering::Relaxed;
    }

    fn on_key(&mut self, ev: keyboard::Event) -> Task<Message> {
        use crate::shortcuts::Chord;
        match ev {
            keyboard::Event::KeyPressed { key, modifiers, repeat, .. } => {
                let esc = key == Key::Named(Named::Escape);
                // shortcut editor: capture the next key for the selected slot
                if let Some(ed) = &mut self.shortcut_editor {
                    if let Some((cmd, slot)) = ed.capture {
                        if esc {
                            ed.capture = None;
                            ed.notice.clear();
                        } else if let Some(chord) = Chord::from_event(&key, modifiers) {
                            let label = chord.to_string();
                            let taken = self.keymap.assign(cmd, slot, chord);
                            self.keymap.save();
                            let ed = self.shortcut_editor.as_mut().unwrap();
                            ed.capture = None;
                            ed.notice = match taken {
                                Some(t) => format!("{label} moved from \"{}\" to \"{}\"", crate::shortcuts::info(t).label, crate::shortcuts::info(cmd).label),
                                None => format!("{label} → {}", crate::shortcuts::info(cmd).label),
                            };
                        }
                        return Task::none();
                    }
                    if esc {
                        self.shortcut_editor = None;
                        self.settings = None;
                    }
                    return Task::none();
                }
                if self.settings.is_some() {
                    if esc {
                        self.settings = None;
                    }
                    return Task::none();
                }
                // Esc closes whatever is open before acting as a shortcut
                if esc && (self.menu.is_some() || self.popup.is_some() || self.about) {
                    self.menu = None;
                    self.popup = None;
                    self.about = false;
                    return Task::none();
                }
                let Some(chord) = Chord::from_event(&key, modifiers) else { return Task::none() };
                // typing keyboard: plain letters play notes first
                if self.typing_keyboard && chord.is_plain_char() && !chord.shift {
                    if let Some(n) = typing_note(&chord.key) {
                        if !repeat && !self.held_keys.contains(&n) {
                            self.held_keys.push(n);
                            self.live_note(n, true, 100);
                        }
                        return Task::none();
                    }
                }
                if let Some(cmd) = self.keymap.lookup(&chord) {
                    // holding a transport key must not retrigger it
                    if repeat && !matches!(
                        cmd,
                        Cmd::CursorBeatBack | Cmd::CursorBeatForward | Cmd::CursorBarBack | Cmd::CursorBarForward | Cmd::ZoomIn | Cmd::ZoomOut | Cmd::Undo | Cmd::Redo
                    ) {
                        return Task::none();
                    }
                    let msg = self.command_message(cmd);
                    return self.handle(msg);
                }
            }
            keyboard::Event::KeyReleased { key: Key::Character(c), .. } => {
                if self.typing_keyboard {
                    if let Some(n) = typing_note(&c.as_str().to_lowercase()) {
                        self.held_keys.retain(|k| *k != n);
                        self.live_note(n, false, 0);
                    }
                }
            }
            _ => {}
        }
        Task::none()
    }

    /// What a shortcut command does.
    pub fn command_message(&self, cmd: Cmd) -> Message {
        match cmd {
            Cmd::NewProject => Message::NewProject,
            Cmd::OpenProject => Message::OpenProject,
            Cmd::Save => Message::SaveProject,
            Cmd::SaveAs => Message::SaveProjectAs,
            Cmd::ImportAudio => Message::ImportAudio,
            Cmd::ImportMidi => Message::ImportMidi,
            Cmd::ExportAudio => Message::ExportAudio,
            Cmd::ExportMidi => Message::ExportMidi,
            Cmd::Quit => Message::Quit,
            Cmd::Undo => Message::Undo,
            Cmd::Redo => Message::Redo,
            Cmd::Copy => Message::Copy,
            Cmd::Paste => Message::Paste,
            Cmd::Duplicate => Message::Duplicate,
            Cmd::Delete => Message::DeleteSelection,
            Cmd::Split => Message::SplitAtPlayhead,
            Cmd::Quantize => Message::Quantize,
            Cmd::MuteClip => Message::ClipToggleMute,
            Cmd::AddAudioTrack => Message::AddTrack(TrackKind::Audio),
            Cmd::PlayStop => Message::TogglePlay,
            Cmd::Record => Message::Record,
            Cmd::GoToStart => Message::Rewind,
            Cmd::GoToEnd => Message::ToEnd,
            Cmd::CursorBeatBack => Message::NudgeCursor(-1, false),
            Cmd::CursorBeatForward => Message::NudgeCursor(1, false),
            Cmd::CursorBarBack => Message::NudgeCursor(-1, true),
            Cmd::CursorBarForward => Message::NudgeCursor(1, true),
            Cmd::Loop => Message::ToggleLoop,
            Cmd::Metronome => Message::ToggleMetronome,
            Cmd::Panic => Message::Panic,
            Cmd::ToolDraw => Message::SetTool(Tool::Draw),
            Cmd::ToolSelect => Message::SetTool(Tool::Select),
            Cmd::ToolErase => Message::SetTool(Tool::Erase),
            Cmd::ToolSplit => Message::SetTool(Tool::Split),
            Cmd::ZoomIn => Message::Zoom(1.25, self.playhead_beats()),
            Cmd::ZoomOut => Message::Zoom(0.8, self.playhead_beats()),
            Cmd::Explorer => Message::Dock(Dock::Explorer),
            Cmd::Samples => Message::Dock(Dock::Samples),
            Cmd::Mixer => Message::Dock(Dock::Mixer),
            Cmd::PluginManager => Message::Dock(Dock::Plugins),
            Cmd::ClipEditor => Message::Dock(Dock::AudioEditor),
            Cmd::PianoRoll => Message::Dock(Dock::PianoRoll),
            Cmd::ChannelRack => Message::Dock(Dock::ChannelRack),
            Cmd::ToggleDock => Message::ToggleDock,
            Cmd::TypingKeyboard => Message::ToggleTypingKeyboard,
            Cmd::Settings => Message::OpenSettings,
            Cmd::Shortcuts => Message::OpenShortcuts(true),
            Cmd::About => Message::ShowAbout(true),
        }
    }

    /// Rows shown in the channel rack for the selected clip.
    pub fn step_rows(&self) -> Vec<(u8, String)> {
        let kit = self
            .sel_clip
            .and_then(|(t, _)| self.project.track(t))
            .and_then(|t| t.instrument.as_ref())
            .and_then(|s| match &s.spec {
                DeviceSpec::Builtin { id } => Some(id.as_str()),
                _ => None,
            });
        if kit == Some("drums") {
            drums::PADS.iter().map(|(n, name)| (*n, name.to_string())).collect()
        } else if let Some(pads) = kit.and_then(crate::dsp::percussion::pads) {
            pads.into_iter().map(|(n, name)| (n, name.to_string())).collect()
        } else {
            const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
            (48..=72).rev().map(|n: u8| (n, format!("{}{}", NAMES[(n % 12) as usize], n as i32 / 12 - 1))).collect()
        }
    }
}
