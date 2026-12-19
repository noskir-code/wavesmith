//! Shared polyphonic voice engine for the built-in instruments.
//!
//! An instrument only implements [`Voice`]: how one note sounds. [`Poly`]
//! handles everything else — MIDI parsing, voice allocation and stealing,
//! mono/legato mode, sustain pedal, pitch bend and per-block parameter reads.

use std::sync::Arc;

use crate::device::{MidiEvent, ParamSet, ProcessCtx, Processor};

pub trait Voice: Default + Send + 'static {
    /// Parameter snapshot, read once per audio block.
    type Params: Send;
    /// State of the instrument-wide effect stage (`()` if unused).
    type Post: Default + Send;

    fn read_params(p: &ParamSet, sr: f32) -> Self::Params;

    /// Maximum simultaneous voices. 1 = monophonic with legato glide.
    fn polyphony(_p: &Self::Params) -> usize {
        16
    }

    /// Starts a note. `legato` is true when a mono voice changes pitch without retriggering.
    fn note_on(&mut self, p: &Self::Params, sr: f32, note: u8, velocity: f32, legato: bool);
    fn note_off(&mut self, p: &Self::Params);
    fn is_active(&self) -> bool;
    fn kill(&mut self);
    /// Renders one stereo sample. `bend` is a frequency multiplier (pitch bend).
    fn render(&mut self, p: &Self::Params, sr: f32, bend: f32) -> (f32, f32);
    /// Called once per block before rendering (envelope/coefficient updates).
    fn update(&mut self, _p: &Self::Params, _sr: f32) {}

    /// Instrument-wide effect applied to the sum of all voices (rotary speaker,
    /// chorus, tremolo...). Identity by default.
    fn post(_state: &mut Self::Post, _p: &Self::Params, _sr: f32, l: f32, r: f32) -> (f32, f32) {
        (l, r)
    }
}

const MAX_VOICES: usize = 24;

pub struct Poly<V: Voice> {
    params: Arc<ParamSet>,
    voices: Vec<V>,
    /// MIDI note each voice is playing (or last played).
    notes: Vec<u8>,
    age: Vec<u64>,
    counter: u64,
    sr: f32,
    bend: f32,
    bend_range: f32,
    sustain: bool,
    held_by_pedal: [bool; 128],
    /// Notes currently held (for mono last-note priority).
    held: Vec<u8>,
    /// Output gain applied to the voice sum.
    pub gain: f32,
    post: V::Post,
}

impl<V: Voice> Poly<V> {
    pub fn new(params: Arc<ParamSet>) -> Self {
        Self {
            params,
            voices: (0..MAX_VOICES).map(|_| V::default()).collect(),
            notes: vec![0; MAX_VOICES],
            age: vec![0; MAX_VOICES],
            counter: 0,
            sr: 48000.0,
            bend: 1.0,
            bend_range: 2.0,
            sustain: false,
            held_by_pedal: [false; 128],
            held: Vec::with_capacity(128),
            gain: 1.0,
            post: V::Post::default(),
        }
    }

    fn note_on(&mut self, p: &V::Params, note: u8, vel: u8) {
        let max = V::polyphony(p).clamp(1, MAX_VOICES);
        let velocity = vel as f32 / 127.0;
        self.counter += 1;
        self.held.retain(|n| *n != note);
        self.held.push(note);
        self.held_by_pedal[note as usize] = false;
        if max == 1 {
            let legato = self.voices[0].is_active() && self.held.len() > 1;
            self.voices[0].note_on(p, self.sr, note, velocity, legato);
            self.notes[0] = note;
            self.age[0] = self.counter;
            return;
        }
        let idx = (0..max)
            .find(|&i| self.voices[i].is_active() && self.notes[i] == note)
            .or_else(|| (0..max).find(|&i| !self.voices[i].is_active()))
            .unwrap_or_else(|| (0..max).min_by_key(|&i| self.age[i]).unwrap_or(0));
        self.voices[idx].note_on(p, self.sr, note, velocity, false);
        self.notes[idx] = note;
        self.age[idx] = self.counter;
    }

    fn note_off(&mut self, p: &V::Params, note: u8) {
        self.held.retain(|n| *n != note);
        if self.sustain {
            self.held_by_pedal[note as usize] = true;
            return;
        }
        let max = V::polyphony(p).clamp(1, MAX_VOICES);
        if max == 1 {
            // Mono: fall back to the previous held note (legato), else release.
            if self.notes[0] == note {
                if let Some(&prev) = self.held.last() {
                    self.voices[0].note_on(p, self.sr, prev, 0.8, true);
                    self.notes[0] = prev;
                } else {
                    self.voices[0].note_off(p);
                }
            }
            return;
        }
        for i in 0..MAX_VOICES {
            if self.notes[i] == note && self.voices[i].is_active() {
                self.voices[i].note_off(p);
            }
        }
    }

    fn handle(&mut self, p: &V::Params, e: &MidiEvent) {
        match e.data[0] & 0xF0 {
            0x90 if e.data[2] > 0 => self.note_on(p, e.data[1], e.data[2]),
            0x80 | 0x90 => self.note_off(p, e.data[1]),
            0xE0 => {
                let v = ((e.data[2] as i32) << 7 | e.data[1] as i32) - 8192;
                self.bend = 2f32.powf(v as f32 / 8192.0 * self.bend_range / 12.0);
            }
            0xB0 => match e.data[1] {
                64 => {
                    self.sustain = e.data[2] >= 64;
                    if !self.sustain {
                        for n in 0..128u8 {
                            if self.held_by_pedal[n as usize] {
                                self.held_by_pedal[n as usize] = false;
                                self.note_off(p, n);
                            }
                        }
                    }
                }
                120 | 123 => self.release_all(p),
                _ => {}
            },
            _ => {}
        }
    }

    fn release_all(&mut self, p: &V::Params) {
        self.sustain = false;
        self.held.clear();
        self.held_by_pedal = [false; 128];
        for v in &mut self.voices {
            if v.is_active() {
                v.note_off(p);
            }
        }
    }
}

impl<V: Voice> Processor for Poly<V> {
    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.sr = sample_rate;
        for v in &mut self.voices {
            v.kill();
        }
    }

    fn all_notes_off(&mut self) {
        let p = V::read_params(&self.params, self.sr);
        self.release_all(&p);
    }

    fn process(&mut self, _ctx: &ProcessCtx, midi: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let p = V::read_params(&self.params, self.sr);
        for v in &mut self.voices {
            if v.is_active() {
                v.update(&p, self.sr);
            }
        }
        let mut ev = 0;
        for i in 0..l.len() {
            while ev < midi.len() && midi[ev].offset as usize <= i {
                let e = midi[ev];
                self.handle(&p, &e);
                ev += 1;
            }
            let (mut sl, mut sr) = (0.0f32, 0.0f32);
            for v in &mut self.voices {
                if v.is_active() {
                    let (a, b) = v.render(&p, self.sr, self.bend);
                    sl += a;
                    sr += b;
                }
            }
            let (pl, pr) = V::post(&mut self.post, &p, self.sr, sl, sr);
            l[i] += super::soft_clip(pl * self.gain);
            r[i] += super::soft_clip(pr * self.gain);
        }
        while ev < midi.len() {
            let e = midi[ev];
            self.handle(&p, &e);
            ev += 1;
        }
    }
}

/// Exponential glide coefficient for a portamento time in seconds.
pub fn glide_coef(secs: f32, sr: f32) -> f32 {
    if secs <= 0.0005 { 0.0 } else { (-1.0 / (secs * sr)).exp() }
}
