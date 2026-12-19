//! The realtime audio graph: plays clips, drives instruments and effect
//! chains, mixes tracks into the master bus and handles the transport.
//!
//! The graph lives inside `Arc<Mutex<Option<Graph>>>`; the audio callback
//! only ever uses `try_lock`, the UI thread locks briefly to edit it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};

use crate::audio::AudioSource;
use crate::device::{AtomicF32, Device, MidiEvent, ProcessCtx};
use crate::dsp::pan_gains;
use crate::model::{Id, TrackKind, TrackShared};
use crate::plugin::HOST_TRANSPORT;

/// State published by the audio thread for the UI.
pub struct EngineShared {
    pub pos: AtomicI64,
    pub playing: AtomicBool,
    pub cpu: AtomicF32,
    pub sample_rate: AtomicU32,
    pub xruns: AtomicU32,
}

impl Default for EngineShared {
    fn default() -> Self {
        Self {
            pos: AtomicI64::new(0),
            playing: AtomicBool::new(false),
            cpu: AtomicF32::new(0.0),
            sample_rate: AtomicU32::new(48000),
            xruns: AtomicU32::new(0),
        }
    }
}

#[derive(Clone)]
pub struct RtAudioClip {
    pub start: i64,
    pub len: i64,
    pub src: Arc<AudioSource>,
    /// Offset into `src`, in samples of `src`.
    pub offset: f64,
    pub looped: bool,
    pub gain: f32,
    pub fade_in: i64,
    pub fade_out: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct RtEvent {
    pub time: i64,
    pub data: [u8; 3],
}

pub struct RtDevice {
    pub id: Id,
    pub dev: Device,
}

#[allow(dead_code)]
pub struct RtTrack {
    pub id: Id,
    pub kind: TrackKind,
    pub shared: Arc<TrackShared>,
    pub audio: Arc<Vec<RtAudioClip>>,
    /// Sorted MIDI events (absolute sample times) from all MIDI clips.
    pub events: Arc<Vec<RtEvent>>,
    pub instrument: Option<RtDevice>,
    pub fx: Vec<RtDevice>,
    pub live: Vec<MidiEvent>,
    pub channel: crate::midifx::ChannelOptions,
    midifx: crate::midifx::MidiFx,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    midi: Vec<MidiEvent>,
}

impl RtTrack {
    pub fn new(id: Id, kind: TrackKind, shared: Arc<TrackShared>, max_block: usize) -> Self {
        Self {
            id,
            kind,
            shared,
            audio: Arc::new(vec![]),
            events: Arc::new(vec![]),
            instrument: None,
            fx: vec![],
            live: Vec::with_capacity(512),
            channel: Default::default(),
            midifx: Default::default(),
            buf_l: vec![0.0; max_block],
            buf_r: vec![0.0; max_block],
            midi: Vec::with_capacity(1024),
        }
    }
}

pub struct Graph {
    pub sr: f32,
    pub max_block: usize,
    pub tracks: Vec<RtTrack>,
    pub master_fx: Vec<RtDevice>,
    pub master: Arc<TrackShared>,
    pub playing: bool,
    pub pos: i64,
    pub tempo: f64,
    pub sig_num: u32,
    pub sig_den: u32,
    pub loop_on: bool,
    pub loop_start: i64,
    pub loop_end: i64,
    pub metronome: bool,
    pub preview: Option<(Arc<AudioSource>, f64)>,
    pub shared: Arc<EngineShared>,
    pub input: Option<rtrb::Consumer<f32>>,
    notes_off: bool,
    click_t: f32,
    click_freq: f32,
    click_on: bool,
    in_l: Vec<f32>,
    in_r: Vec<f32>,
    mix_l: Vec<f32>,
    mix_r: Vec<f32>,
}

impl Graph {
    pub fn new(sr: f32, max_block: usize, master: Arc<TrackShared>, shared: Arc<EngineShared>) -> Self {
        Self {
            sr,
            max_block,
            tracks: vec![],
            master_fx: vec![],
            master,
            playing: false,
            pos: 0,
            tempo: 120.0,
            sig_num: 4,
            sig_den: 4,
            loop_on: false,
            loop_start: 0,
            loop_end: 0,
            metronome: false,
            preview: None,
            shared,
            input: None,
            notes_off: false,
            click_t: 1.0,
            click_freq: 1000.0,
            click_on: false,
            in_l: vec![0.0; max_block],
            in_r: vec![0.0; max_block],
            mix_l: vec![0.0; max_block],
            mix_r: vec![0.0; max_block],
        }
    }

    pub fn track_mut(&mut self, id: Id) -> Option<&mut RtTrack> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    pub fn set_playing(&mut self, playing: bool) {
        if self.playing && !playing {
            self.notes_off = true;
        }
        self.playing = playing;
        self.shared.playing.store(playing, Ordering::Relaxed);
    }

    pub fn seek(&mut self, pos: i64) {
        self.pos = pos.max(0);
        self.notes_off = true;
        self.shared.pos.store(self.pos, Ordering::Relaxed);
    }

    pub fn panic(&mut self) {
        self.notes_off = true;
    }

    /// Re-prepares every device (sample rate or block size change).
    pub fn prepare_all(&mut self) {
        let (sr, mb) = (self.sr, self.max_block);
        for t in &mut self.tracks {
            if let Some(i) = &mut t.instrument {
                i.dev.processor.prepare(sr, mb);
            }
            for f in &mut t.fx {
                f.dev.processor.prepare(sr, mb);
            }
            t.buf_l.resize(mb, 0.0);
            t.buf_r.resize(mb, 0.0);
        }
        for f in &mut self.master_fx {
            f.dev.processor.prepare(sr, mb);
        }
        for b in [&mut self.in_l, &mut self.in_r, &mut self.mix_l, &mut self.mix_r] {
            b.resize(mb, 0.0);
        }
    }

    /// Renders interleaved output for an audio callback.
    pub fn render_interleaved(&mut self, data: &mut [f32], channels: usize) {
        let frames = data.len() / channels.max(1);
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(self.max_block);
            self.render_chunk(n);
            for i in 0..n {
                let base = (done + i) * channels;
                if channels == 1 {
                    data[base] = (self.mix_l[i] + self.mix_r[i]) * 0.5;
                } else {
                    data[base] = self.mix_l[i];
                    data[base + 1] = self.mix_r[i];
                    for c in 2..channels {
                        data[base + c] = 0.0;
                    }
                }
            }
            done += n;
        }
    }

    /// Renders into planar buffers (offline export).
    pub fn render_planar(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        let frames = out_l.len();
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(self.max_block);
            self.render_chunk(n);
            out_l[done..done + n].copy_from_slice(&self.mix_l[..n]);
            out_r[done..done + n].copy_from_slice(&self.mix_r[..n]);
            done += n;
        }
    }

    /// Renders `n` frames into `mix_l/mix_r`, splitting at loop boundaries.
    fn render_chunk(&mut self, n: usize) {
        let mut done = 0;
        while done < n {
            let mut len = n - done;
            if self.playing && self.loop_on && self.loop_end > self.loop_start {
                if self.pos >= self.loop_end {
                    self.pos = self.loop_start;
                    self.notes_off = true;
                }
                len = len.min((self.loop_end - self.pos).max(1) as usize);
            }
            self.process(done, len);
            done += len;
        }
        self.shared.pos.store(self.pos, Ordering::Relaxed);
    }

    /// Core processing of `n` frames written at `mix[off..off+n]`.
    fn process(&mut self, off: usize, n: usize) {
        let p0 = self.pos;
        let p1 = p0 + n as i64;
        let beats_per_sample = self.tempo / 60.0 / self.sr as f64;
        let ctx = ProcessCtx {
            sample_rate: self.sr,
            tempo: self.tempo,
            playing: self.playing,
            pos_samples: p0,
            pos_beats: p0 as f64 * beats_per_sample,
            sig_num: self.sig_num,
            sig_den: self.sig_den,
        };
        HOST_TRANSPORT.sample_pos.store(p0, Ordering::Relaxed);
        HOST_TRANSPORT.ppq_bits.store(ctx.pos_beats.to_bits(), Ordering::Relaxed);
        HOST_TRANSPORT.tempo_bits.store(self.tempo.to_bits(), Ordering::Relaxed);
        HOST_TRANSPORT.playing.store(self.playing, Ordering::Relaxed);
        HOST_TRANSPORT.sig_num.store(self.sig_num, Ordering::Relaxed);
        HOST_TRANSPORT.sig_den.store(self.sig_den, Ordering::Relaxed);

        // Monitoring input
        let mut have_input = false;
        if let Some(inp) = &mut self.input {
            // Keep latency bounded: drop anything older than ~2 blocks.
            let avail = inp.slots() / 2;
            if avail > n * 4 {
                let skip = (avail - n * 2) * 2;
                if let Ok(chunk) = inp.read_chunk(skip) {
                    chunk.commit_all();
                }
            }
            if inp.slots() >= n * 2 {
                if let Ok(chunk) = inp.read_chunk(n * 2) {
                    let (a, b) = chunk.as_slices();
                    for (k, s) in a.iter().chain(b.iter()).enumerate() {
                        if k % 2 == 0 {
                            self.in_l[k / 2] = *s;
                        } else {
                            self.in_r[k / 2] = *s;
                        }
                    }
                    chunk.commit_all();
                    have_input = true;
                }
            }
        }

        let any_solo = self.tracks.iter().any(|t| t.shared.solo.load(Ordering::Relaxed));
        let notes_off = std::mem::take(&mut self.notes_off);
        let (ml, mr) = (&mut self.mix_l[off..off + n], &mut self.mix_r[off..off + n]);
        ml.iter_mut().for_each(|x| *x = 0.0);
        mr.iter_mut().for_each(|x| *x = 0.0);

        for t in &mut self.tracks {
            let (l, r) = (&mut t.buf_l[..n], &mut t.buf_r[..n]);
            l.iter_mut().for_each(|x| *x = 0.0);
            r.iter_mut().for_each(|x| *x = 0.0);

            // MIDI from clips + live input
            t.midi.clear();
            if notes_off {
                t.midi.push(MidiEvent::all_notes_off(0));
            }
            if self.playing {
                let ev = &t.events;
                let start = ev.partition_point(|e| e.time < p0);
                for e in ev[start..].iter().take_while(|e| e.time < p1) {
                    if t.midi.len() < t.midi.capacity() {
                        t.midi.push(MidiEvent { offset: (e.time - p0) as u32, data: e.data });
                    }
                }
            }
            for e in t.live.drain(..) {
                if t.midi.len() < t.midi.capacity() {
                    t.midi.push(MidiEvent { offset: 0, data: e.data });
                }
            }
            t.midi.sort_by_key(|e| e.offset);

            if let Some(inst) = &mut t.instrument {
                if notes_off {
                    inst.dev.processor.all_notes_off();
                }
                if !inst.dev.control.bypassed() {
                    // channel options: transpose, chord, arpeggiator, velocity...
                    let midi = t.midifx.process(&t.channel, &t.midi, n, self.sr, self.tempo);
                    inst.dev.processor.process(&ctx, midi, l, r);
                }
            }

            if self.playing {
                for c in t.audio.iter() {
                    if c.start >= p1 || c.start + c.len <= p0 {
                        continue;
                    }
                    let src = &c.src;
                    let src_len = src.len() as f64;
                    if src_len < 2.0 {
                        continue;
                    }
                    let step = src.sample_rate as f64 / self.sr as f64;
                    let a = c.start.max(p0);
                    let b = (c.start + c.len).min(p1);
                    for p in a..b {
                        let tt = p - c.start;
                        let mut idx = c.offset + tt as f64 * step;
                        if c.looped {
                            idx %= src_len;
                        } else if idx >= src_len - 1.0 {
                            break;
                        }
                        let i = idx as usize;
                        let (sl, sr) = src.frame_lerp(i, (idx - i as f64) as f32);
                        let mut g = c.gain;
                        if c.fade_in > 0 && tt < c.fade_in {
                            g *= tt as f32 / c.fade_in as f32;
                        }
                        let remain = c.len - tt;
                        if c.fade_out > 0 && remain < c.fade_out {
                            g *= remain as f32 / c.fade_out as f32;
                        }
                        let k = (p - p0) as usize;
                        l[k] += sl * g;
                        r[k] += sr * g;
                    }
                }
            }

            if have_input && t.shared.armed.load(Ordering::Relaxed) && t.shared.monitor.load(Ordering::Relaxed) {
                for k in 0..n {
                    l[k] += self.in_l[k];
                    r[k] += self.in_r[k];
                }
            }

            for f in &mut t.fx {
                if notes_off {
                    f.dev.processor.all_notes_off();
                }
                if !f.dev.control.bypassed() {
                    f.dev.processor.process(&ctx, &[], l, r);
                }
            }

            let gain = t.shared.gain.get();
            let (pl, pr) = pan_gains(t.shared.pan.get());
            let audible = !t.shared.mute.load(Ordering::Relaxed) && (!any_solo || t.shared.solo.load(Ordering::Relaxed));
            let (mut pkl, mut pkr) = (0.0f32, 0.0f32);
            if audible {
                for k in 0..n {
                    let a = l[k] * gain * pl;
                    let b = r[k] * gain * pr;
                    pkl = pkl.max(a.abs());
                    pkr = pkr.max(b.abs());
                    ml[k] += a;
                    mr[k] += b;
                }
            }
            t.shared.peak_l.max(pkl);
            t.shared.peak_r.max(pkr);
        }

        for f in &mut self.master_fx {
            if notes_off {
                f.dev.processor.all_notes_off();
            }
            if !f.dev.control.bypassed() {
                f.dev.processor.process(&ctx, &[], ml, mr);
            }
        }

        // Metronome
        if self.playing && self.metronome {
            let beat_len = self.sr as f64 * 60.0 / self.tempo;
            let beats_per_bar = (self.sig_num as f64 * 4.0 / self.sig_den.max(1) as f64).max(1.0);
            let first = (p0 as f64 / beat_len).ceil() as i64;
            let mut next_beat = first;
            for k in 0..n {
                let p = p0 + k as i64;
                let target = (next_beat as f64 * beat_len).round() as i64;
                if p == target {
                    let bar_beat = (next_beat as f64) % beats_per_bar;
                    self.click_freq = if bar_beat.abs() < 1e-6 { 1760.0 } else { 1320.0 };
                    self.click_t = 0.0;
                    self.click_on = true;
                    next_beat += 1;
                }
                if self.click_on {
                    let env = (-self.click_t * 90.0).exp();
                    let s = (self.click_t * self.click_freq * std::f32::consts::TAU).sin() * env * 0.35;
                    ml[k] += s;
                    mr[k] += s;
                    self.click_t += 1.0 / self.sr;
                    if env < 0.001 {
                        self.click_on = false;
                    }
                }
            }
        }

        let gain = self.master.gain.get();
        let (pl, pr) = pan_gains(self.master.pan.get());
        let (mut pkl, mut pkr) = (0.0f32, 0.0f32);
        for k in 0..n {
            ml[k] *= gain * pl;
            mr[k] *= gain * pr;
            pkl = pkl.max(ml[k].abs());
            pkr = pkr.max(mr[k].abs());
        }
        self.master.peak_l.max(pkl);
        self.master.peak_r.max(pkr);

        // File browser preview (not affected by master fader)
        if let Some((src, pos)) = &mut self.preview {
            let step = src.sample_rate as f64 / self.sr as f64;
            let mut finished = false;
            for k in 0..n {
                let i = *pos as usize;
                if i + 1 >= src.len() {
                    finished = true;
                    break;
                }
                let (a, b) = src.frame_lerp(i, (*pos - i as f64) as f32);
                ml[k] += a * 0.8;
                mr[k] += b * 0.8;
                *pos += step;
            }
            if finished {
                self.preview = None;
            }
        }

        if self.playing {
            self.pos = p1;
        }
    }
}
