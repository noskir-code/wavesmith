//! Polyphonic pitched sampler.

use std::sync::Arc;

use parking_lot::Mutex;

use super::{Adsr, Svf};
use crate::audio::AudioSource;
use crate::device::{BuiltinParam as P, MidiEvent, ParamSet, ProcessCtx, Processor, db_to_gain};

pub const PARAMS: &[P] = &[
    P::lin("Root Note", 24.0, 96.0, 60.0, ""),
    P::lin("Tune", -100.0, 100.0, 0.0, "ct"),
    P::exp("Attack", 0.001, 5.0, 0.002, "s"),
    P::exp("Decay", 0.005, 5.0, 0.5, "s"),
    P::lin("Sustain", 0.0, 100.0, 100.0, "%"),
    P::exp("Release", 0.005, 8.0, 0.2, "s"),
    P::choice("Loop", &["Off", "On"], 0),
    P::lin("Start", 0.0, 100.0, 0.0, "%"),
    P::exp("Cutoff", 30.0, 20000.0, 20000.0, "Hz"),
    P::lin("Resonance", 0.0, 100.0, 0.0, "%"),
    P::lin("Velocity Sens", 0.0, 100.0, 70.0, "%"),
    P::lin("Volume", -48.0, 6.0, -3.0, "dB"),
];

/// Shared slot holding the currently loaded sample (UI writes, audio reads).
#[derive(Default)]
pub struct SampleSlot {
    pub sample: Mutex<Option<Arc<AudioSource>>>,
}

#[derive(Clone, Copy, Default)]
struct SVoice {
    note: u8,
    pos: f64,
    step: f64,
    vel: f32,
    env: Adsr,
    filt: [Svf; 2],
}

pub struct Sampler {
    p: Arc<ParamSet>,
    slot: Arc<SampleSlot>,
    current: Option<Arc<AudioSource>>,
    sr: f32,
    voices: [SVoice; 24],
    next: usize,
}

impl Sampler {
    pub fn new(p: Arc<ParamSet>, slot: Arc<SampleSlot>) -> Self {
        Self { p, slot, current: None, sr: 48000.0, voices: [SVoice::default(); 24], next: 0 }
    }
}

impl Processor for Sampler {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
    }
    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.env.gate_off();
        }
    }
    fn process(&mut self, _: &ProcessCtx, midi: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        // Pick up a newly loaded sample without blocking.
        if let Some(guard) = self.slot.sample.try_lock() {
            let changed = match (&*guard, &self.current) {
                (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            };
            if changed {
                self.current = guard.clone();
                for v in &mut self.voices {
                    v.env.kill();
                }
            }
        }
        let Some(sample) = self.current.clone() else { return };
        let len = sample.len();
        if len < 2 {
            return;
        }
        let p = &self.p;
        let root = p.get(0).round();
        let tune = p.get(1) / 100.0;
        let (a, d, s, rel) = (p.get(2), p.get(3), p.get(4) / 100.0, p.get(5));
        let looping = p.get(6) as usize == 1;
        let start = (p.get(7) / 100.0 * len as f32) as f64;
        let cutoff = p.get(8);
        let res = p.get(9) / 100.0;
        let vsens = p.get(10) / 100.0;
        let vol = db_to_gain(p.get(11));
        let rate_ratio = sample.sample_rate as f64 / self.sr as f64;
        let filter_on = cutoff < 19000.0;
        for v in &mut self.voices {
            v.env.set(self.sr, a, d, s, rel);
            if filter_on {
                v.filt[0].set(self.sr, cutoff, res);
                v.filt[1].set(self.sr, cutoff, res);
            }
        }
        let mut ev = 0;
        for i in 0..l.len() {
            while ev < midi.len() && midi[ev].offset as usize <= i {
                let e = midi[ev];
                let st = e.data[0] & 0xF0;
                if st == 0x90 && e.data[2] > 0 {
                    let slot = self.next;
                    self.next = (self.next + 1) % self.voices.len();
                    let v = &mut self.voices[slot];
                    v.note = e.data[1];
                    v.pos = start;
                    v.step = 2f64.powf((e.data[1] as f64 - root as f64 + tune as f64) / 12.0) * rate_ratio;
                    v.vel = 1.0 - vsens + vsens * e.data[2] as f32 / 127.0;
                    v.env.kill();
                    v.env.gate_on();
                    v.filt = [Svf::default(); 2];
                } else if st == 0x80 || st == 0x90 {
                    for v in &mut self.voices {
                        if v.note == e.data[1] {
                            v.env.gate_off();
                        }
                    }
                } else if st == 0xB0 && (e.data[1] == 123 || e.data[1] == 120) {
                    for v in &mut self.voices {
                        v.env.gate_off();
                    }
                }
                ev += 1;
            }
            let (mut ol, mut or) = (0.0, 0.0);
            for v in &mut self.voices {
                if !v.env.active() {
                    continue;
                }
                let mut pos = v.pos;
                if pos >= (len - 1) as f64 {
                    if looping {
                        pos = start + (pos - start) % ((len - 1) as f64 - start).max(1.0);
                    } else {
                        v.env.kill();
                        continue;
                    }
                }
                let idx = pos as usize;
                let frac = (pos - idx as f64) as f32;
                let (sl, sr) = sample.frame_lerp(idx, frac);
                let g = v.env.next() * v.vel;
                let (mut yl, mut yr) = (sl * g, sr * g);
                if filter_on {
                    yl = v.filt[0].process(yl).lp;
                    yr = v.filt[1].process(yr).lp;
                }
                ol += yl;
                or += yr;
                v.pos = pos + v.step;
            }
            l[i] += ol * vol;
            r[i] += or * vol;
        }
    }
}
