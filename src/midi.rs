//! MIDI input devices (midir) and Standard MIDI File import/export (midly).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;

use crate::device::MidiEvent;
use crate::graph::Graph;
use crate::model::Note;

/// A MIDI message received from a hardware/software port.
#[derive(Clone, Copy, Debug)]
pub struct MidiIn {
    pub data: [u8; 3],
}

pub struct MidiInputs {
    connections: Vec<(String, midir::MidiInputConnection<()>)>,
    pub rx: Receiver<MidiIn>,
    tx: Sender<MidiIn>,
    /// Track receiving live MIDI (0 = none).
    pub target: Arc<AtomicU64>,
    graph: Arc<Mutex<Option<Graph>>>,
}

impl MidiInputs {
    pub fn new(graph: Arc<Mutex<Option<Graph>>>) -> Self {
        let (tx, rx) = crossbeam_channel::bounded(4096);
        Self { connections: vec![], rx, tx, target: Arc::new(AtomicU64::new(0)), graph }
    }

    pub fn set_graph(&mut self, graph: Arc<Mutex<Option<Graph>>>) {
        self.graph = graph;
        // Re-connect so callbacks use the new graph.
        let names: Vec<String> = self.connections.iter().map(|(n, _)| n.clone()).collect();
        self.connections.clear();
        for n in names {
            let _ = self.connect(&n);
        }
    }

    pub fn available_ports() -> Vec<String> {
        let Ok(input) = midir::MidiInput::new("wavesmith-probe") else { return vec![] };
        input.ports().iter().filter_map(|p| input.port_name(p).ok()).filter(|n| !n.contains("Midi Through")).collect()
    }

    #[allow(dead_code)]
    pub fn connected(&self) -> Vec<String> {
        self.connections.iter().map(|(n, _)| n.clone()).collect()
    }

    pub fn is_connected(&self, name: &str) -> bool {
        self.connections.iter().any(|(n, _)| n == name)
    }

    pub fn disconnect(&mut self, name: &str) {
        self.connections.retain(|(n, _)| n != name);
    }

    pub fn connect(&mut self, name: &str) -> Result<(), String> {
        if self.is_connected(name) {
            return Ok(());
        }
        let mut input = midir::MidiInput::new("Wavesmith").map_err(|e| e.to_string())?;
        input.ignore(midir::Ignore::All);
        let ports = input.ports();
        let port = ports
            .iter()
            .find(|p| input.port_name(p).ok().as_deref() == Some(name))
            .ok_or_else(|| format!("MIDI port {name} not found"))?
            .clone();
        let tx = self.tx.clone();
        let target = self.target.clone();
        let graph = self.graph.clone();
        let conn = input
            .connect(
                &port,
                "wavesmith-in",
                move |_ts, msg, _| {
                    if msg.is_empty() || msg[0] < 0x80 || msg[0] >= 0xF0 {
                        return;
                    }
                    let data = [msg[0], *msg.get(1).unwrap_or(&0), *msg.get(2).unwrap_or(&0)];
                    let _ = tx.try_send(MidiIn { data });
                    let t = target.load(Ordering::Relaxed);
                    if t != 0 {
                        if let Some(mut g) = graph.try_lock_for(std::time::Duration::from_millis(5)) {
                            if let Some(tr) = g.as_mut().and_then(|g| g.track_mut(t)) {
                                if tr.live.len() < tr.live.capacity() {
                                    tr.live.push(MidiEvent { offset: 0, data });
                                }
                            }
                        }
                    }
                },
                (),
            )
            .map_err(|e| e.to_string())?;
        self.connections.push((name.to_string(), conn));
        Ok(())
    }

    pub fn connect_all(&mut self) -> Vec<String> {
        let mut errs = vec![];
        for p in Self::available_ports() {
            if let Err(e) = self.connect(&p) {
                errs.push(e);
            }
        }
        errs
    }
}

/// A track imported from a MIDI file.
pub struct ImportedTrack {
    pub name: String,
    pub notes: Vec<Note>,
    pub drums: bool,
}

pub struct ImportedMidi {
    pub tracks: Vec<ImportedTrack>,
    pub bpm: Option<f64>,
}

pub fn import_file(path: &Path) -> Result<ImportedMidi, String> {
    use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let smf = Smf::parse(&bytes).map_err(|e| e.to_string())?;
    let tpb = match smf.header.timing {
        Timing::Metrical(t) => t.as_int() as f64,
        Timing::Timecode(..) => return Err("SMPTE-timed MIDI files are not supported".into()),
    };
    let mut bpm = None;
    let mut out = Vec::new();
    for (ti, track) in smf.tracks.iter().enumerate() {
        let mut name = format!("MIDI {}", ti + 1);
        let mut tick: u64 = 0;
        // (channel, key) -> (start tick, velocity)
        let mut open: std::collections::HashMap<(u8, u8), (u64, u8)> = Default::default();
        let mut notes = Vec::new();
        let mut drums = false;
        for ev in track {
            tick += ev.delta.as_int() as u64;
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::Tempo(t)) => {
                    if bpm.is_none() {
                        bpm = Some(60_000_000.0 / t.as_int() as f64);
                    }
                }
                TrackEventKind::Meta(MetaMessage::TrackName(n)) => {
                    let s = String::from_utf8_lossy(n).trim().to_string();
                    if !s.is_empty() {
                        name = s;
                    }
                }
                TrackEventKind::Midi { channel, message } => {
                    let ch = channel.as_int();
                    if ch == 9 {
                        drums = true;
                    }
                    let (key, on, vel) = match message {
                        MidiMessage::NoteOn { key, vel } => (key.as_int(), vel.as_int() > 0, vel.as_int()),
                        MidiMessage::NoteOff { key, .. } => (key.as_int(), false, 0),
                        _ => continue,
                    };
                    if on {
                        open.insert((ch, key), (tick, vel));
                    } else if let Some((start, v)) = open.remove(&(ch, key)) {
                        notes.push(Note {
                            pitch: key,
                            start: start as f64 / tpb,
                            length: ((tick - start) as f64 / tpb).max(1.0 / 64.0),
                            velocity: v,
                        });
                    }
                }
                _ => {}
            }
        }
        if !notes.is_empty() {
            notes.sort_by(|a, b| a.start.total_cmp(&b.start));
            out.push(ImportedTrack { name, notes, drums });
        }
    }
    Ok(ImportedMidi { tracks: out, bpm })
}

/// Exports note lists (one per track) to a type-1 Standard MIDI File.
pub fn export_file(path: &Path, bpm: f64, tracks: &[(String, Vec<Note>)]) -> Result<(), String> {
    use midly::num::{u4, u7, u15, u24, u28};
    use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};
    const TPB: f64 = 480.0;
    let mut smf = Smf::new(Header::new(Format::Parallel, Timing::Metrical(u15::new(TPB as u16))));
    let tempo = TrackEvent {
        delta: u28::new(0),
        kind: TrackEventKind::Meta(MetaMessage::Tempo(u24::new((60_000_000.0 / bpm) as u32))),
    };
    smf.tracks.push(vec![tempo, TrackEvent { delta: u28::new(0), kind: TrackEventKind::Meta(MetaMessage::EndOfTrack) }]);
    let names: Vec<Vec<u8>> = tracks.iter().map(|(n, _)| n.as_bytes().to_vec()).collect();
    for (i, (_, notes)) in tracks.iter().enumerate() {
        let mut evs: Vec<(u64, bool, u8, u8)> = Vec::new();
        for n in notes {
            let s = (n.start * TPB).round().max(0.0) as u64;
            let e = ((n.start + n.length) * TPB).round().max(s as f64 + 1.0) as u64;
            evs.push((s, true, n.pitch, n.velocity));
            evs.push((e, false, n.pitch, 0));
        }
        // note-offs before note-ons at the same tick
        evs.sort_by_key(|e| (e.0, e.1));
        let mut track = vec![TrackEvent { delta: u28::new(0), kind: TrackEventKind::Meta(MetaMessage::TrackName(&names[i])) }];
        let mut last = 0u64;
        for (t, on, key, vel) in evs {
            let message = if on {
                MidiMessage::NoteOn { key: u7::new(key.min(127)), vel: u7::new(vel.clamp(1, 127)) }
            } else {
                MidiMessage::NoteOff { key: u7::new(key.min(127)), vel: u7::new(0) }
            };
            track.push(TrackEvent { delta: u28::new((t - last) as u32), kind: TrackEventKind::Midi { channel: u4::new(0), message } });
            last = t;
        }
        track.push(TrackEvent { delta: u28::new(0), kind: TrackEventKind::Meta(MetaMessage::EndOfTrack) });
        smf.tracks.push(track);
    }
    smf.save(path).map_err(|e| e.to_string())
}
