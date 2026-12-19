//! Synthesized drum machine mapped to General MIDI drum notes.

use std::f32::consts::TAU;
use std::sync::Arc;

use super::{Biquad, BiquadKind, soft_clip};
use crate::device::{BuiltinParam as P, MidiEvent, ParamSet, ProcessCtx, Processor, db_to_gain};

/// (GM note, name) of each pad, in step-sequencer row order.
pub const PADS: &[(u8, &str)] = &[
    (36, "Kick"),
    (38, "Snare"),
    (39, "Clap"),
    (42, "Closed Hat"),
    (46, "Open Hat"),
    (45, "Low Tom"),
    (50, "High Tom"),
    (37, "Rim"),
    (56, "Cowbell"),
    (49, "Crash"),
];

pub const PARAMS: &[P] = &[
    P::exp("Kick Tune", 30.0, 120.0, 52.0, "Hz"),
    P::exp("Kick Decay", 0.05, 2.0, 0.45, "s"),
    P::lin("Kick Punch", 0.0, 100.0, 60.0, "%"),
    P::exp("Snare Tune", 120.0, 400.0, 190.0, "Hz"),
    P::lin("Snare Snappy", 0.0, 100.0, 60.0, "%"),
    P::exp("Snare Decay", 0.05, 1.0, 0.2, "s"),
    P::exp("Hat Decay", 0.01, 0.5, 0.06, "s"),
    P::exp("Open Hat Decay", 0.1, 2.0, 0.45, "s"),
    P::exp("Tom Decay", 0.05, 1.5, 0.35, "s"),
    P::lin("Kick Level", -24.0, 6.0, 0.0, "dB"),
    P::lin("Snare Level", -24.0, 6.0, -2.0, "dB"),
    P::lin("Hat Level", -24.0, 6.0, -6.0, "dB"),
    P::lin("Perc Level", -24.0, 6.0, -4.0, "dB"),
    P::lin("Volume", -48.0, 6.0, -3.0, "dB"),
];

#[derive(Clone, Copy, Default)]
struct DrumVoice {
    kind: u8,
    t: f32,
    vel: f32,
    phase: f32,
    phase2: f32,
    active: bool,
    noise: u32,
    hp: Biquad,
    bp: Biquad,
}

impl DrumVoice {
    fn rand(&mut self) -> f32 {
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        (self.noise as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

pub struct Drums {
    p: Arc<ParamSet>,
    sr: f32,
    voices: [DrumVoice; 16],
    next: usize,
}

impl Drums {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, voices: [DrumVoice::default(); 16], next: 0 }
    }

    fn trigger(&mut self, note: u8, vel: u8) {
        // Closed hat chokes open hat.
        if note == 42 || note == 44 {
            for v in &mut self.voices {
                if v.kind == 46 {
                    v.active = false;
                }
            }
        }
        let sr = self.sr;
        let slot = self.next;
        self.next = (self.next + 1) % self.voices.len();
        let v = &mut self.voices[slot];
        *v = DrumVoice {
            kind: note,
            t: 0.0,
            vel: vel as f32 / 127.0,
            phase: 0.0,
            phase2: 0.0,
            active: true,
            noise: 0x9E37_79B9 ^ (note as u32 * 7919),
            hp: Biquad::default(),
            bp: Biquad::default(),
        };
        match note {
            42 | 44 | 46 | 49 | 51 => {
                v.hp.set(BiquadKind::HighPass, sr, 7000.0, 0.8, 0.0);
                v.bp.set(BiquadKind::BandPass, sr, 10000.0, 1.0, 0.0);
            }
            38 | 40 | 39 => {
                v.hp.set(BiquadKind::HighPass, sr, 1200.0, 0.7, 0.0);
                v.bp.set(BiquadKind::BandPass, sr, if note == 39 { 1200.0 } else { 3500.0 }, 1.2, 0.0);
            }
            _ => {}
        }
    }

    fn render(&self, v: &mut DrumVoice) -> f32 {
        let p = &self.p;
        let sr = self.sr;
        let t = v.t;
        v.t += 1.0 / sr;
        let out;
        match v.kind {
            35 | 36 => {
                let decay = p.get(1);
                let punch = p.get(2) / 100.0;
                let f = p.get(0) * (1.0 + 3.0 * punch * (-t * 40.0).exp());
                v.phase = (v.phase + f / sr) % 1.0;
                let env = (-t * 5.0 / decay).exp();
                let click = v.rand() * (-t * 600.0).exp() * 0.3 * punch;
                out = (soft_clip((v.phase * TAU).sin() * 1.6) * env + click) * db_to_gain(p.get(9));
                if env < 0.001 {
                    v.active = false;
                }
            }
            38 | 40 => {
                let f = p.get(3);
                let snappy = p.get(4) / 100.0;
                let decay = p.get(5);
                v.phase = (v.phase + f / sr) % 1.0;
                v.phase2 = (v.phase2 + f * 1.48 / sr) % 1.0;
                let tone = ((v.phase * TAU).sin() + 0.5 * (v.phase2 * TAU).sin()) * (-t * 18.0).exp();
                let n = v.rand();
                let noise = v.bp.process(v.hp.process(n)) * (-t * 4.0 / decay).exp();
                out = (tone * (1.0 - snappy * 0.6) + noise * snappy * 2.5) * db_to_gain(p.get(10));
                if t > decay * 2.5 {
                    v.active = false;
                }
            }
            39 => {
                // clap: 3 quick bursts then a tail
                let n = v.rand();
                let f = v.bp.process(n);
                let burst = [0.0, 0.011, 0.022].iter().map(|&s| if t >= s { (-(t - s) * 180.0).exp() } else { 0.0 }).sum::<f32>();
                let tail = if t > 0.03 { (-(t - 0.03) * 14.0).exp() } else { 0.0 };
                out = f * (burst + tail * 0.8) * 2.0 * db_to_gain(p.get(10));
                if t > 0.5 {
                    v.active = false;
                }
            }
            42 | 44 | 46 | 49 | 51 => {
                let decay = match v.kind {
                    42 | 44 => p.get(6),
                    46 => p.get(7),
                    _ => 1.4,
                };
                // metallic: sum of square oscillators + noise
                let mut m = 0.0;
                for (k, ratio) in [2.0f32, 3.0, 4.16, 5.43, 6.79, 8.21].iter().enumerate() {
                    let ph = (t * 340.0 * ratio + k as f32 * 0.13) % 1.0;
                    m += if ph < 0.5 { 1.0 } else { -1.0 };
                }
                let n = v.rand();
                let s = v.bp.process(v.hp.process(m * 0.15 + n * 0.6));
                let env = (-t * 4.6 / decay).exp();
                out = s * env * 1.5 * db_to_gain(p.get(11));
                if env < 0.001 {
                    v.active = false;
                }
            }
            41 | 43 | 45 | 47 | 48 | 50 => {
                let base = match v.kind {
                    41 | 43 => 80.0,
                    45 | 47 => 110.0,
                    _ => 160.0,
                };
                let decay = p.get(8);
                let f = base * (1.0 + 0.6 * (-t * 20.0).exp());
                v.phase = (v.phase + f / sr) % 1.0;
                let env = (-t * 5.0 / decay).exp();
                out = (v.phase * TAU).sin() * env * db_to_gain(p.get(12));
                if env < 0.001 {
                    v.active = false;
                }
            }
            37 => {
                v.phase = (v.phase + 1700.0 / sr) % 1.0;
                let env = (-t * 80.0).exp();
                out = ((v.phase * TAU).sin() + v.rand() * 0.3) * env * db_to_gain(p.get(12));
                if env < 0.001 {
                    v.active = false;
                }
            }
            56 => {
                v.phase = (v.phase + 562.0 / sr) % 1.0;
                v.phase2 = (v.phase2 + 845.0 / sr) % 1.0;
                let sq = |ph: f32| if ph < 0.5 { 1.0 } else { -1.0 };
                let env = (-t * 12.0).exp();
                out = (sq(v.phase) + sq(v.phase2)) * 0.3 * env * db_to_gain(p.get(12));
                if env < 0.001 {
                    v.active = false;
                }
            }
            _ => {
                // any other note: pitched blip
                let f = super::midi_to_freq(v.kind as f32);
                v.phase = (v.phase + f / sr) % 1.0;
                let env = (-t * 10.0).exp();
                out = (v.phase * TAU).sin() * env * db_to_gain(p.get(12));
                if env < 0.001 {
                    v.active = false;
                }
            }
        }
        out * (0.25 + 0.75 * v.vel)
    }
}

impl Processor for Drums {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
    }
    fn all_notes_off(&mut self) {}
    fn process(&mut self, _: &ProcessCtx, midi: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let vol = db_to_gain(self.p.get(13));
        let mut ev = 0;
        for i in 0..l.len() {
            while ev < midi.len() && midi[ev].offset as usize <= i {
                let e = midi[ev];
                if e.data[0] & 0xF0 == 0x90 && e.data[2] > 0 {
                    self.trigger(e.data[1], e.data[2]);
                }
                ev += 1;
            }
            let mut s = 0.0;
            for vi in 0..self.voices.len() {
                if self.voices[vi].active {
                    let mut v = self.voices[vi];
                    s += self.render(&mut v);
                    self.voices[vi] = v;
                }
            }
            let s = soft_clip(s * vol);
            l[i] += s;
            r[i] += s;
        }
    }
}
