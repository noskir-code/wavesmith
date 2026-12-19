//! "Smith Synth": a 16-voice polyphonic subtractive synthesizer.

use std::sync::Arc;

use super::{Adsr, Osc, Svf, Wave, midi_to_freq, soft_clip};
use crate::device::{BuiltinParam as P, MidiEvent, ParamSet, ProcessCtx, Processor, db_to_gain};

const WAVES: &[&str] = &["Saw", "Square", "Triangle", "Sine", "Noise"];

pub const PARAMS: &[P] = &[
    P::choice("Osc 1 Wave", WAVES, 0),
    P::choice("Osc 2 Wave", WAVES, 1),
    P::lin("Osc 2 Semi", -24.0, 24.0, 0.0, "st"),
    P::lin("Osc 2 Detune", -100.0, 100.0, 8.0, "ct"),
    P::lin("Osc Mix", 0.0, 100.0, 40.0, "%"),
    P::lin("Sub Level", 0.0, 100.0, 0.0, "%"),
    P::exp("Cutoff", 30.0, 20000.0, 3500.0, "Hz"),
    P::lin("Resonance", 0.0, 100.0, 25.0, "%"),
    P::lin("Filter Env", -100.0, 100.0, 40.0, "%"),
    P::lin("Key Track", 0.0, 100.0, 30.0, "%"),
    P::exp("Amp Attack", 0.001, 5.0, 0.005, "s"),
    P::exp("Amp Decay", 0.005, 5.0, 0.3, "s"),
    P::lin("Amp Sustain", 0.0, 100.0, 70.0, "%"),
    P::exp("Amp Release", 0.005, 8.0, 0.25, "s"),
    P::exp("Flt Attack", 0.001, 5.0, 0.005, "s"),
    P::exp("Flt Decay", 0.005, 5.0, 0.4, "s"),
    P::lin("Flt Sustain", 0.0, 100.0, 20.0, "%"),
    P::exp("Flt Release", 0.005, 8.0, 0.3, "s"),
    P::exp("LFO Rate", 0.05, 20.0, 5.0, "Hz"),
    P::lin("LFO > Pitch", 0.0, 100.0, 0.0, "ct"),
    P::lin("LFO > Cutoff", 0.0, 100.0, 0.0, "%"),
    P::exp("Glide", 0.0001, 1.0, 0.0001, "s"),
    P::lin("Voices", 1.0, 16.0, 16.0, ""),
    P::lin("Volume", -48.0, 6.0, -8.0, "dB"),
];

const MAX_VOICES: usize = 16;

#[derive(Clone, Copy)]
struct Voice {
    note: u8,
    velocity: f32,
    freq: f32,
    target_freq: f32,
    osc1: Osc,
    osc2: Osc,
    sub: Osc,
    filter: [Svf; 1],
    amp_env: Adsr,
    flt_env: Adsr,
    age: u64,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            note: 0,
            velocity: 0.0,
            freq: 440.0,
            target_freq: 440.0,
            osc1: Osc::default(),
            osc2: Osc::default(),
            sub: Osc::default(),
            filter: [Svf::default()],
            amp_env: Adsr::default(),
            flt_env: Adsr::default(),
            age: 0,
        }
    }
}

pub struct Synth {
    p: Arc<ParamSet>,
    sr: f32,
    voices: [Voice; MAX_VOICES],
    counter: u64,
    lfo: f32,
    pitch_bend: f32,
    last_freq: f32,
    sustain_pedal: bool,
    held_by_pedal: [bool; 128],
}

impl Synth {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self {
            p,
            sr: 48000.0,
            voices: [Voice::default(); MAX_VOICES],
            counter: 0,
            lfo: 0.0,
            pitch_bend: 0.0,
            last_freq: 0.0,
            sustain_pedal: false,
            held_by_pedal: [false; 128],
        }
    }

    fn note_on(&mut self, note: u8, vel: u8) {
        let max = (self.p.get(22) as usize).clamp(1, MAX_VOICES);
        self.counter += 1;
        // Pick: same note, a free voice, or steal the oldest.
        let idx = (0..max)
            .find(|&i| self.voices[i].amp_env.active() && self.voices[i].note == note)
            .or_else(|| (0..max).find(|&i| !self.voices[i].amp_env.active()))
            .unwrap_or_else(|| (0..max).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        let f = midi_to_freq(note as f32);
        let v = &mut self.voices[idx];
        v.note = note;
        v.velocity = vel as f32 / 127.0;
        v.target_freq = f;
        v.freq = if self.last_freq > 0.0 && self.p.get(21) > 0.001 { self.last_freq } else { f };
        v.age = self.counter;
        if !v.amp_env.active() {
            v.osc1.phase = 0.0;
            v.osc2.phase = 0.3;
            v.sub.phase = 0.0;
            v.filter[0].reset();
        }
        v.amp_env.gate_on();
        v.flt_env.gate_on();
        self.last_freq = f;
        self.held_by_pedal[note as usize] = false;
    }

    fn note_off(&mut self, note: u8) {
        if self.sustain_pedal {
            self.held_by_pedal[note as usize] = true;
            return;
        }
        for v in &mut self.voices {
            if v.note == note && v.amp_env.active() && !v.amp_env.releasing() {
                v.amp_env.gate_off();
                v.flt_env.gate_off();
            }
        }
    }

    fn handle(&mut self, e: &MidiEvent) {
        let status = e.data[0] & 0xF0;
        match status {
            0x90 if e.data[2] > 0 => self.note_on(e.data[1], e.data[2]),
            0x80 | 0x90 => self.note_off(e.data[1]),
            0xE0 => {
                let v = ((e.data[2] as i32) << 7 | e.data[1] as i32) - 8192;
                self.pitch_bend = v as f32 / 8192.0 * 2.0;
            }
            0xB0 => match e.data[1] {
                64 => {
                    self.sustain_pedal = e.data[2] >= 64;
                    if !self.sustain_pedal {
                        for n in 0..128u8 {
                            if self.held_by_pedal[n as usize] {
                                self.held_by_pedal[n as usize] = false;
                                self.note_off(n);
                            }
                        }
                    }
                }
                120 | 123 => self.all_notes_off(),
                _ => {}
            },
            _ => {}
        }
    }
}

impl Processor for Synth {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.amp_env.gate_off();
            v.flt_env.gate_off();
        }
        self.held_by_pedal = [false; 128];
        self.sustain_pedal = false;
    }

    fn process(&mut self, _: &ProcessCtx, midi: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let p = &self.p;
        let w1 = Wave::from_index(p.get(0) as usize);
        let w2 = Wave::from_index(p.get(1) as usize);
        let semi2 = p.get(2).round();
        let det2 = p.get(3);
        let mix = p.get(4) / 100.0;
        let sub = p.get(5) / 100.0;
        let cutoff = p.get(6);
        let res = p.get(7) / 100.0;
        let fenv = p.get(8) / 100.0;
        let ktrack = p.get(9) / 100.0;
        let (aa, ad, as_, ar) = (p.get(10), p.get(11), p.get(12) / 100.0, p.get(13));
        let (fa, fd, fs, fr) = (p.get(14), p.get(15), p.get(16) / 100.0, p.get(17));
        let lfo_rate = p.get(18);
        let lfo_pitch = p.get(19);
        let lfo_cut = p.get(20) / 100.0;
        let glide = p.get(21);
        let vol = db_to_gain(p.get(23));
        let ratio2 = 2f32.powf((semi2 + det2 / 100.0) / 12.0);
        let glide_coef = if glide <= 0.001 { 0.0 } else { (-1.0 / (glide * self.sr)).exp() };
        for v in &mut self.voices {
            v.amp_env.set(self.sr, aa, ad, as_, ar);
            v.flt_env.set(self.sr, fa, fd, fs, fr);
        }

        let mut ev = 0;
        let n = l.len();
        for i in 0..n {
            while ev < midi.len() && midi[ev].offset as usize <= i {
                let e = midi[ev];
                self.handle(&e);
                ev += 1;
            }
            self.lfo = (self.lfo + lfo_rate / self.sr) % 1.0;
            let lfo = (self.lfo * std::f32::consts::TAU).sin();
            let pitch_mod = 2f32.powf((self.pitch_bend + lfo * lfo_pitch / 100.0) / 12.0);
            let mut out = 0.0;
            for v in self.voices.iter_mut() {
                if !v.amp_env.active() {
                    continue;
                }
                v.freq = v.target_freq + (v.freq - v.target_freq) * glide_coef;
                let f = v.freq * pitch_mod;
                let dt1 = f / self.sr;
                let s1 = v.osc1.next(w1, dt1);
                let s2 = v.osc2.next(w2, (dt1 * ratio2).min(0.45));
                let ss = v.sub.next(Wave::Square, dt1 * 0.5);
                let osc = s1 * (1.0 - mix) + s2 * mix + ss * sub;
                let fe = v.flt_env.next();
                let key = (v.target_freq / 261.6).powf(ktrack);
                let c = cutoff * key * 2f32.powf(fe * fenv * 6.0 + lfo * lfo_cut * 2.0);
                v.filter[0].set(self.sr, c, res);
                let y = v.filter[0].process(osc).lp;
                let a = v.amp_env.next();
                out += y * a * (0.3 + 0.7 * v.velocity);
            }
            let s = soft_clip(out * vol * 0.5);
            l[i] += s;
            r[i] += s;
        }
        while ev < midi.len() {
            let e = midi[ev];
            self.handle(&e);
            ev += 1;
        }
    }
}
