//! Built-in instruments inspired by the classic FL Studio and Acid Pro
//! instrument line-ups (original designs, no copied presets or samples):
//!
//! | Wavesmith     | inspired by                            |
//! |---------------|----------------------------------------|
//! | Tri-Osc       | FL 3x Osc (three-oscillator synth)     |
//! | E-Keys        | FL Keys (electric piano)               |
//! | Bass Box      | FL BooBass (simple tone-knob bass)     |
//! | FM Operator   | Sytrus / Acid DNA (4-operator FM)      |
//! | Drawbar Organ | tonewheel organ with rotary speaker    |
//! | Super Pad     | Acid Revolta / Vita (supersaw pads)    |
//! | Pluck         | FL Plucked! (Karplus–Strong strings)   |

use std::f32::consts::TAU;
use std::sync::Arc;

use super::poly::{Poly, Voice, glide_coef};
use super::{Adsr, DelayLine, Osc, Svf, Wave, midi_to_freq, pan_gains, soft_clip};
use crate::device::{BuiltinParam as P, ParamSet, Processor, db_to_gain};

/// Creates a built-in instrument by id.
pub fn create(id: &str) -> Option<(Box<dyn Processor>, Arc<ParamSet>)> {
    macro_rules! mk {
        ($voice:ty, $params:expr) => {{
            let p = ParamSet::new($params);
            Some((Box::new(Poly::<$voice>::new(p.clone())) as Box<dyn Processor>, p))
        }};
    }
    match id {
        "trios" => mk!(TriOscVoice, TRIOSC_PARAMS),
        "ekeys" => mk!(EKeysVoice, EKEYS_PARAMS),
        "bassbox" => mk!(BassVoice, BASS_PARAMS),
        "fmop" => mk!(FmVoice, FM_PARAMS),
        "organ" => mk!(OrganVoice, ORGAN_PARAMS),
        "superpad" => mk!(PadVoice, PAD_PARAMS),
        "pluck" => mk!(PluckVoice, PLUCK_PARAMS),
        _ => None,
    }
}

const WAVES: &[&str] = &["Saw", "Square", "Triangle", "Sine", "Noise"];

#[inline]
fn semis(s: f32) -> f32 {
    2f32.powf(s / 12.0)
}

/// Cheap white noise (xorshift).
#[derive(Clone, Copy)]
struct Noise(u32);

impl Default for Noise {
    fn default() -> Self {
        Self(0x2545_F491)
    }
}

impl Noise {
    #[inline]
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

// =============================================================================
// Tri-Osc — three oscillators with coarse/fine/level/pan, ADSR and filter
// =============================================================================

pub const TRIOSC_PARAMS: &[P] = &[
    P::choice("Osc 1 Wave", WAVES, 0),
    P::lin("Osc 1 Coarse", -24.0, 24.0, 0.0, "st"),
    P::lin("Osc 1 Fine", -100.0, 100.0, 0.0, "ct"),
    P::lin("Osc 1 Level", 0.0, 100.0, 80.0, "%"),
    P::lin("Osc 1 Pan", -100.0, 100.0, 0.0, ""),
    P::choice("Osc 2 Wave", WAVES, 1),
    P::lin("Osc 2 Coarse", -24.0, 24.0, 0.0, "st"),
    P::lin("Osc 2 Fine", -100.0, 100.0, 8.0, "ct"),
    P::lin("Osc 2 Level", 0.0, 100.0, 55.0, "%"),
    P::lin("Osc 2 Pan", -100.0, 100.0, -35.0, ""),
    P::choice("Osc 3 Wave", WAVES, 3),
    P::lin("Osc 3 Coarse", -24.0, 24.0, -12.0, "st"),
    P::lin("Osc 3 Fine", -100.0, 100.0, -6.0, "ct"),
    P::lin("Osc 3 Level", 0.0, 100.0, 45.0, "%"),
    P::lin("Osc 3 Pan", -100.0, 100.0, 35.0, ""),
    P::exp("Attack", 0.001, 5.0, 0.003, "s"),
    P::exp("Decay", 0.005, 5.0, 0.4, "s"),
    P::lin("Sustain", 0.0, 100.0, 75.0, "%"),
    P::exp("Release", 0.005, 8.0, 0.3, "s"),
    P::exp("Cutoff", 30.0, 20000.0, 12000.0, "Hz"),
    P::lin("Resonance", 0.0, 100.0, 10.0, "%"),
    P::lin("Volume", -48.0, 6.0, -10.0, "dB"),
];

pub struct TriOscParams {
    wave: [Wave; 3],
    ratio: [f32; 3],
    level: [f32; 3],
    pan: [(f32, f32); 3],
    adsr: (f32, f32, f32, f32),
    cutoff: f32,
    res: f32,
    vol: f32,
}

#[derive(Default)]
pub struct TriOscVoice {
    osc: [Osc; 3],
    env: Adsr,
    filt: [Svf; 2],
    freq: f32,
    vel: f32,
}

impl Voice for TriOscVoice {
    type Params = TriOscParams;
    type Post = ();

    fn read_params(p: &ParamSet, _sr: f32) -> TriOscParams {
        let osc = |k: usize| k * 5;
        TriOscParams {
            wave: std::array::from_fn(|k| Wave::from_index(p.get(osc(k)) as usize)),
            ratio: std::array::from_fn(|k| semis(p.get(osc(k) + 1).round() + p.get(osc(k) + 2) / 100.0)),
            level: std::array::from_fn(|k| p.get(osc(k) + 3) / 100.0),
            pan: std::array::from_fn(|k| pan_gains(p.get(osc(k) + 4) / 100.0)),
            adsr: (p.get(15), p.get(16), p.get(17) / 100.0, p.get(18)),
            cutoff: p.get(19),
            res: p.get(20) / 100.0,
            vol: db_to_gain(p.get(21)),
        }
    }

    fn note_on(&mut self, p: &TriOscParams, sr: f32, note: u8, velocity: f32, _legato: bool) {
        self.freq = midi_to_freq(note as f32);
        self.vel = 0.35 + 0.65 * velocity;
        if !self.env.active() {
            for (k, o) in self.osc.iter_mut().enumerate() {
                o.phase = k as f32 * 0.21;
            }
            self.filt = [Svf::default(); 2];
        }
        let (a, d, s, r) = p.adsr;
        self.env.set(sr, a, d, s, r);
        self.env.gate_on();
    }
    fn note_off(&mut self, _p: &TriOscParams) {
        self.env.gate_off();
    }
    fn is_active(&self) -> bool {
        self.env.active()
    }
    fn kill(&mut self) {
        self.env.kill();
    }
    fn update(&mut self, p: &TriOscParams, sr: f32) {
        let (a, d, s, r) = p.adsr;
        self.env.set(sr, a, d, s, r);
        for f in &mut self.filt {
            f.set(sr, p.cutoff, p.res);
        }
    }
    fn render(&mut self, p: &TriOscParams, sr: f32, bend: f32) -> (f32, f32) {
        let f = self.freq * bend;
        let (mut l, mut r) = (0.0, 0.0);
        for k in 0..3 {
            if p.level[k] <= 0.0 {
                continue;
            }
            let s = self.osc[k].next(p.wave[k], (f * p.ratio[k] / sr).min(0.45)) * p.level[k];
            l += s * p.pan[k].0;
            r += s * p.pan[k].1;
        }
        if p.cutoff < 19000.0 {
            l = self.filt[0].process(l).lp;
            r = self.filt[1].process(r).lp;
        }
        let g = self.env.next() * self.vel * p.vol * 0.5;
        (l * g, r * g)
    }
}

// =============================================================================
// E-Keys — FM electric piano with tine, bark and stereo tremolo
// =============================================================================

pub const EKEYS_PARAMS: &[P] = &[
    P::lin("Tone", 0.0, 100.0, 45.0, "%"),
    P::lin("Bark", 0.0, 100.0, 50.0, "%"),
    P::lin("Tine", 0.0, 100.0, 35.0, "%"),
    P::exp("Decay", 0.5, 12.0, 3.5, "s"),
    P::exp("Release", 0.02, 2.0, 0.25, "s"),
    P::lin("Velocity", 0.0, 100.0, 70.0, "%"),
    P::exp("Tremolo Rate", 0.5, 10.0, 4.5, "Hz"),
    P::lin("Tremolo Depth", 0.0, 100.0, 30.0, "%"),
    P::lin("Stereo Width", 0.0, 100.0, 70.0, "%"),
    P::lin("Tune", -100.0, 100.0, 0.0, "ct"),
    P::lin("Volume", -48.0, 6.0, -6.0, "dB"),
];

pub struct EKeysParams {
    tone: f32,
    bark: f32,
    tine: f32,
    decay: f32,
    release: f32,
    vsens: f32,
    trem_rate: f32,
    trem_depth: f32,
    width: f32,
    tune: f32,
    vol: f32,
}

#[derive(Default)]
pub struct EKeysVoice {
    active: bool,
    released: bool,
    note: u8,
    freq: f32,
    vel: f32,
    cp: f32,
    mp: f32,
    tp: f32,
    amp: f32,
    modenv: f32,
    tineenv: f32,
    attack: f32,
    dcoef: f32,
    rcoef: f32,
    mcoef: f32,
    tcoef: f32,
}

#[derive(Default)]
pub struct TremoloState {
    phase: f32,
}

impl Voice for EKeysVoice {
    type Params = EKeysParams;
    type Post = TremoloState;

    fn read_params(p: &ParamSet, _sr: f32) -> EKeysParams {
        EKeysParams {
            tone: p.get(0) / 100.0,
            bark: p.get(1) / 100.0,
            tine: p.get(2) / 100.0,
            decay: p.get(3),
            release: p.get(4),
            vsens: p.get(5) / 100.0,
            trem_rate: p.get(6),
            trem_depth: p.get(7) / 100.0,
            width: p.get(8) / 100.0,
            tune: p.get(9) / 100.0,
            vol: db_to_gain(p.get(10)),
        }
    }

    fn note_on(&mut self, p: &EKeysParams, sr: f32, note: u8, velocity: f32, _legato: bool) {
        self.note = note;
        self.freq = midi_to_freq(note as f32 + p.tune);
        self.vel = 1.0 - p.vsens + p.vsens * velocity;
        self.active = true;
        self.released = false;
        self.amp = 1.0;
        self.modenv = 1.0;
        self.tineenv = 1.0;
        self.attack = 0.0;
        self.cp = 0.0;
        self.mp = 0.0;
        self.tp = 0.0;
        // higher notes decay faster, like real tines
        let decay = p.decay * 2f32.powf(-(note as f32 - 60.0) / 30.0);
        self.dcoef = (-6.9 / (decay * sr)).exp();
        self.rcoef = (-6.9 / (p.release * sr)).exp();
        self.mcoef = (-6.9 / (decay * 0.25 * sr)).exp();
        self.tcoef = (-6.9 / (0.12 * sr)).exp();
    }
    fn note_off(&mut self, _p: &EKeysParams) {
        self.released = true;
    }
    fn is_active(&self) -> bool {
        self.active
    }
    fn kill(&mut self) {
        self.active = false;
    }
    fn render(&mut self, p: &EKeysParams, sr: f32, bend: f32) -> (f32, f32) {
        let f = self.freq * bend;
        self.cp = (self.cp + f / sr) % 1.0;
        self.mp = (self.mp + f / sr) % 1.0;
        let tine_f = f * 14.0;
        if tine_f < sr * 0.45 {
            self.tp = (self.tp + tine_f / sr) % 1.0;
        }
        let index = (p.tone * 1.6 + p.bark * self.vel * 2.2) * self.modenv;
        let car = (TAU * self.cp + index * (TAU * self.mp).sin()).sin();
        let tine = (TAU * self.tp).sin() * p.tine * self.tineenv * 0.35;
        self.attack = (self.attack + 1.0 / (0.002 * sr)).min(1.0);
        let out = (car + tine) * self.amp * self.attack * self.vel * p.vol * 0.4;
        self.amp *= if self.released { self.rcoef } else { self.dcoef };
        self.modenv *= self.mcoef;
        self.tineenv *= self.tcoef;
        if self.amp < 1e-4 {
            self.active = false;
        }
        // spread notes across the stereo field by pitch
        let pan = ((self.note as f32 - 60.0) / 30.0).clamp(-1.0, 1.0) * p.width * 0.6;
        let (pl, pr) = pan_gains(pan);
        (out * pl, out * pr)
    }
    fn post(st: &mut TremoloState, p: &EKeysParams, sr: f32, l: f32, r: f32) -> (f32, f32) {
        if p.trem_depth <= 0.0 {
            return (l, r);
        }
        st.phase = (st.phase + p.trem_rate / sr) % 1.0;
        let s = (TAU * st.phase).sin();
        // stereo auto-pan tremolo
        let gl = 1.0 - p.trem_depth * 0.5 * (1.0 + s * p.width.max(0.2));
        let gr = 1.0 - p.trem_depth * 0.5 * (1.0 - s * p.width.max(0.2));
        (l * gl, r * gr)
    }
}

// =============================================================================
// Bass Box — simple bass with Bass / Mid / Treble knobs and mono glide
// =============================================================================

pub const BASS_PARAMS: &[P] = &[
    P::lin("Bass", 0.0, 100.0, 80.0, "%"),
    P::lin("Mid", 0.0, 100.0, 40.0, "%"),
    P::lin("Treble", 0.0, 100.0, 35.0, "%"),
    P::exp("Pluck Decay", 0.02, 2.0, 0.25, "s"),
    P::lin("Sustain", 0.0, 100.0, 70.0, "%"),
    P::exp("Release", 0.01, 2.0, 0.12, "s"),
    P::exp("Glide", 0.0001, 1.0, 0.04, "s"),
    P::choice("Mode", &["Mono", "Poly"], 0),
    P::lin("Drive", 0.0, 24.0, 3.0, "dB"),
    P::choice("Octave", &["-2", "-1", "0"], 1),
    P::lin("Volume", -48.0, 12.0, 4.0, "dB"),
];

pub struct BassParams {
    bass: f32,
    mid: f32,
    treble: f32,
    pluck: f32,
    sustain: f32,
    release: f32,
    glide: f32,
    poly: bool,
    drive: f32,
    octave: f32,
    vol: f32,
}

#[derive(Default)]
pub struct BassVoice {
    sine: Osc,
    tri: Osc,
    saw: Osc,
    filt: Svf,
    env: Adsr,
    pluck: f32,
    pcoef: f32,
    freq: f32,
    target: f32,
    vel: f32,
}

impl Voice for BassVoice {
    type Params = BassParams;
    type Post = ();

    fn read_params(p: &ParamSet, _sr: f32) -> BassParams {
        BassParams {
            bass: p.get(0) / 100.0,
            mid: p.get(1) / 100.0,
            treble: p.get(2) / 100.0,
            pluck: p.get(3),
            sustain: p.get(4) / 100.0,
            release: p.get(5),
            glide: p.get(6),
            poly: p.get(7) as usize == 1,
            drive: db_to_gain(p.get(8)),
            octave: (p.get(9) - 2.0) * 12.0,
            vol: db_to_gain(p.get(10)),
        }
    }
    fn polyphony(p: &BassParams) -> usize {
        if p.poly { 8 } else { 1 }
    }
    fn note_on(&mut self, p: &BassParams, sr: f32, note: u8, velocity: f32, legato: bool) {
        self.target = midi_to_freq(note as f32 + p.octave);
        if legato {
            return; // glide to the new pitch, keep envelopes running
        }
        self.freq = self.target;
        self.vel = 0.4 + 0.6 * velocity;
        self.pluck = 1.0;
        self.pcoef = (-6.9 / (p.pluck * sr)).exp();
        self.env.set(sr, 0.002, 0.6, p.sustain, p.release);
        self.env.gate_on();
    }
    fn note_off(&mut self, _p: &BassParams) {
        self.env.gate_off();
    }
    fn is_active(&self) -> bool {
        self.env.active()
    }
    fn kill(&mut self) {
        self.env.kill();
    }
    fn update(&mut self, p: &BassParams, sr: f32) {
        self.env.set(sr, 0.002, 0.6, p.sustain, p.release);
    }
    fn render(&mut self, p: &BassParams, sr: f32, bend: f32) -> (f32, f32) {
        let g = glide_coef(p.glide, sr);
        self.freq = self.target + (self.freq - self.target) * g;
        let f = self.freq * bend;
        let dt = (f / sr).min(0.45);
        let sine = self.sine.next(Wave::Sine, dt);
        let tri = self.tri.next(Wave::Triangle, dt);
        let saw = self.saw.next(Wave::Saw, dt);
        self.filt.set(sr, f * (1.5 + p.treble * 24.0 * self.pluck), 0.25);
        let bright = self.filt.process(saw).lp * p.treble * (0.3 + 0.7 * self.pluck);
        self.pluck *= self.pcoef;
        let x = sine * p.bass + tri * p.mid * 0.7 + bright;
        let y = soft_clip(x * p.drive) / p.drive.sqrt();
        let out = y * self.env.next() * self.vel * p.vol * 0.6;
        (out, out)
    }
}

// =============================================================================
// FM Operator — 4-operator FM synthesizer with six algorithms
// =============================================================================

pub const FM_ALGORITHMS: &[&str] = &[
    "1: 4>3>2>1",
    "2: (3+4)>2>1",
    "3: 4>3 + 2>1",
    "4: (2+3+4)>1",
    "5: 4>(1,2,3)",
    "6: 1+2+3+4",
];

pub const FM_PARAMS: &[P] = &[
    P::choice("Algorithm", FM_ALGORITHMS, 0),
    P::lin("Op 1 Ratio", 0.5, 16.0, 1.0, "x"),
    P::lin("Op 2 Ratio", 0.5, 16.0, 2.0, "x"),
    P::lin("Op 3 Ratio", 0.5, 16.0, 3.0, "x"),
    P::lin("Op 4 Ratio", 0.5, 16.0, 1.0, "x"),
    P::lin("Op 2 Level", 0.0, 100.0, 55.0, "%"),
    P::lin("Op 3 Level", 0.0, 100.0, 30.0, "%"),
    P::lin("Op 4 Level", 0.0, 100.0, 20.0, "%"),
    P::lin("Feedback", 0.0, 100.0, 0.0, "%"),
    P::exp("Mod Decay", 0.01, 5.0, 0.6, "s"),
    P::lin("Mod Sustain", 0.0, 100.0, 30.0, "%"),
    P::lin("Velocity > Mod", 0.0, 100.0, 50.0, "%"),
    P::exp("Attack", 0.001, 5.0, 0.003, "s"),
    P::exp("Decay", 0.005, 5.0, 0.8, "s"),
    P::lin("Sustain", 0.0, 100.0, 60.0, "%"),
    P::exp("Release", 0.005, 8.0, 0.35, "s"),
    P::lin("Detune", 0.0, 50.0, 4.0, "ct"),
    P::lin("Volume", -48.0, 6.0, -8.0, "dB"),
];

pub struct FmParams {
    alg: usize,
    ratio: [f32; 4],
    level: [f32; 4],
    feedback: f32,
    mod_d: f32,
    mod_s: f32,
    vmod: f32,
    adsr: (f32, f32, f32, f32),
    detune: f32,
    vol: f32,
}

#[derive(Default)]
pub struct FmVoice {
    phase: [f32; 4],
    fb: [f32; 2],
    env: Adsr,
    menv: Adsr,
    freq: f32,
    vel: f32,
}

impl Voice for FmVoice {
    type Params = FmParams;
    type Post = ();

    fn read_params(p: &ParamSet, _sr: f32) -> FmParams {
        let ratio = |i: usize| (p.get(i) * 4.0).round() / 4.0; // quarter-step ratios
        FmParams {
            alg: p.get(0) as usize,
            ratio: [ratio(1), ratio(2), ratio(3), ratio(4)],
            level: [1.0, p.get(5) / 100.0, p.get(6) / 100.0, p.get(7) / 100.0],
            feedback: p.get(8) / 100.0,
            mod_d: p.get(9),
            mod_s: p.get(10) / 100.0,
            vmod: p.get(11) / 100.0,
            adsr: (p.get(12), p.get(13), p.get(14) / 100.0, p.get(15)),
            detune: semis(p.get(16) / 100.0),
            vol: db_to_gain(p.get(17)),
        }
    }
    fn note_on(&mut self, p: &FmParams, sr: f32, note: u8, velocity: f32, _legato: bool) {
        self.freq = midi_to_freq(note as f32);
        self.vel = velocity;
        if !self.env.active() {
            self.phase = [0.0; 4];
            self.fb = [0.0; 2];
        }
        let (a, d, s, r) = p.adsr;
        self.env.set(sr, a, d, s, r);
        self.menv.set(sr, 0.001, p.mod_d, p.mod_s, r);
        self.env.gate_on();
        self.menv.gate_on();
    }
    fn note_off(&mut self, _p: &FmParams) {
        self.env.gate_off();
        self.menv.gate_off();
    }
    fn is_active(&self) -> bool {
        self.env.active()
    }
    fn kill(&mut self) {
        self.env.kill();
        self.menv.kill();
    }
    fn update(&mut self, p: &FmParams, sr: f32) {
        let (a, d, s, r) = p.adsr;
        self.env.set(sr, a, d, s, r);
        self.menv.set(sr, 0.001, p.mod_d, p.mod_s, r);
    }
    fn render(&mut self, p: &FmParams, sr: f32, bend: f32) -> (f32, f32) {
        let f = self.freq * bend;
        for k in 0..4 {
            let mut fr = f * p.ratio[k];
            if k == 1 {
                fr *= p.detune;
            }
            self.phase[k] = (self.phase[k] + fr / sr) % 1.0;
        }
        let m = self.menv.next() * (1.0 - p.vmod + p.vmod * self.vel);
        let idx = |k: usize| p.level[k] * 4.0 * m;
        let ph = |k: usize| TAU * self.phase[k];
        let fbk = p.feedback * 1.5 * (self.fb[0] + self.fb[1]) * 0.5;
        let o4 = (ph(3) + fbk).sin();
        self.fb[1] = self.fb[0];
        self.fb[0] = o4;
        let out = match p.alg {
            0 => {
                let o3 = (ph(2) + idx(3) * o4).sin();
                let o2 = (ph(1) + idx(2) * o3).sin();
                (ph(0) + idx(1) * o2).sin()
            }
            1 => {
                let o3 = ph(2).sin();
                let o2 = (ph(1) + idx(2) * o3 + idx(3) * o4).sin();
                (ph(0) + idx(1) * o2).sin()
            }
            2 => {
                let o3 = (ph(2) + idx(3) * o4).sin();
                let o2 = ph(1).sin();
                let o1 = (ph(0) + idx(1) * o2).sin();
                (o1 + o3 * p.level[2]) / (1.0 + p.level[2])
            }
            3 => {
                let o2 = ph(1).sin();
                let o3 = ph(2).sin();
                (ph(0) + idx(1) * o2 + idx(2) * o3 + idx(3) * o4).sin()
            }
            4 => {
                let i4 = idx(3);
                let o1 = (ph(0) + i4 * o4).sin();
                let o2 = (ph(1) + i4 * o4).sin();
                let o3 = (ph(2) + i4 * o4).sin();
                (o1 + o2 * p.level[1] + o3 * p.level[2]) / (1.0 + p.level[1] + p.level[2])
            }
            _ => {
                let s = ph(0).sin() + ph(1).sin() * p.level[1] + ph(2).sin() * p.level[2] + o4 * p.level[3];
                s / (1.0 + p.level[1] + p.level[2] + p.level[3])
            }
        };
        let y = out * self.env.next() * (0.4 + 0.6 * self.vel) * p.vol * 0.5;
        (y, y)
    }
}

// =============================================================================
// Drawbar Organ — 9 drawbars, percussion, key click, vibrato, rotary speaker
// =============================================================================

const DRAWBAR_RATIOS: [f32; 9] = [0.5, 1.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];

pub const ORGAN_PARAMS: &[P] = &[
    P::lin("16'", 0.0, 8.0, 8.0, ""),
    P::lin("5 1/3'", 0.0, 8.0, 8.0, ""),
    P::lin("8'", 0.0, 8.0, 8.0, ""),
    P::lin("4'", 0.0, 8.0, 0.0, ""),
    P::lin("2 2/3'", 0.0, 8.0, 0.0, ""),
    P::lin("2'", 0.0, 8.0, 0.0, ""),
    P::lin("1 3/5'", 0.0, 8.0, 0.0, ""),
    P::lin("1 1/3'", 0.0, 8.0, 0.0, ""),
    P::lin("1'", 0.0, 8.0, 0.0, ""),
    P::choice("Percussion", &["Off", "2nd", "3rd"], 1),
    P::choice("Perc Decay", &["Fast", "Slow"], 0),
    P::lin("Key Click", 0.0, 100.0, 30.0, "%"),
    P::lin("Vibrato", 0.0, 100.0, 0.0, "%"),
    P::choice("Rotary", &["Off", "Slow", "Fast"], 1),
    P::lin("Drive", 0.0, 24.0, 4.0, "dB"),
    P::lin("Volume", -48.0, 6.0, -10.0, "dB"),
];

pub struct OrganParams {
    bars: [f32; 9],
    perc: usize,
    perc_decay: f32,
    click: f32,
    vibrato: f32,
    rotary: usize,
    drive: f32,
    vol: f32,
}

#[derive(Default)]
pub struct OrganVoice {
    active: bool,
    released: bool,
    phase: [f32; 9],
    perc_phase: f32,
    perc: f32,
    click: f32,
    gate: f32,
    vib: f32,
    freq: f32,
    noise: Noise,
}

/// Rotary speaker: separate horn/drum rotors with acceleration, AM + doppler.
pub struct RotaryState {
    lp: f32,
    horn_phase: f32,
    drum_phase: f32,
    horn_speed: f32,
    drum_speed: f32,
    delay: [DelayLine; 2],
}

impl Default for RotaryState {
    fn default() -> Self {
        Self {
            lp: 0.0,
            horn_phase: 0.0,
            drum_phase: 0.0,
            horn_speed: 0.8,
            drum_speed: 0.7,
            delay: [DelayLine::new(2048), DelayLine::new(2048)],
        }
    }
}

impl Voice for OrganVoice {
    type Params = OrganParams;
    type Post = RotaryState;

    fn read_params(p: &ParamSet, _sr: f32) -> OrganParams {
        OrganParams {
            bars: std::array::from_fn(|k| p.get(k) / 8.0),
            perc: p.get(9) as usize,
            perc_decay: if p.get(10) as usize == 0 { 0.2 } else { 1.0 },
            click: p.get(11) / 100.0,
            vibrato: p.get(12) / 100.0,
            rotary: p.get(13) as usize,
            drive: db_to_gain(p.get(14)),
            vol: db_to_gain(p.get(15)),
        }
    }
    fn note_on(&mut self, _p: &OrganParams, _sr: f32, note: u8, _velocity: f32, _legato: bool) {
        // organs are not velocity sensitive
        self.freq = midi_to_freq(note as f32);
        if !self.active {
            for (k, ph) in self.phase.iter_mut().enumerate() {
                *ph = k as f32 * 0.137 % 1.0;
            }
            self.gate = 0.0;
        }
        self.active = true;
        self.released = false;
        self.perc = 1.0;
        self.perc_phase = 0.0;
        self.click = 1.0;
        self.noise = Noise(0x1234_5678 ^ (note as u32).wrapping_mul(2_654_435_761));
    }
    fn note_off(&mut self, _p: &OrganParams) {
        self.released = true;
    }
    fn is_active(&self) -> bool {
        self.active
    }
    fn kill(&mut self) {
        self.active = false;
    }
    fn render(&mut self, p: &OrganParams, sr: f32, bend: f32) -> (f32, f32) {
        // fast linear gate: 5 ms attack, 30 ms release
        if self.released {
            self.gate -= 1.0 / (0.03 * sr);
            if self.gate <= 0.0 {
                self.active = false;
                return (0.0, 0.0);
            }
        } else {
            self.gate = (self.gate + 1.0 / (0.005 * sr)).min(1.0);
        }
        self.vib = (self.vib + 6.8 / sr) % 1.0;
        let f = self.freq * bend * (1.0 + (TAU * self.vib).sin() * 0.006 * p.vibrato);
        let mut s = 0.0;
        for k in 0..9 {
            if p.bars[k] <= 0.0 {
                continue;
            }
            let fr = f * DRAWBAR_RATIOS[k];
            if fr > sr * 0.45 {
                continue;
            }
            self.phase[k] = (self.phase[k] + fr / sr) % 1.0;
            s += (TAU * self.phase[k]).sin() * p.bars[k];
        }
        s *= 0.18;
        if p.perc > 0 {
            let ratio = if p.perc == 1 { 2.0 } else { 3.0 };
            self.perc_phase = (self.perc_phase + f * ratio / sr) % 1.0;
            s += (TAU * self.perc_phase).sin() * self.perc * 0.35;
            self.perc *= (-6.9 / (p.perc_decay * sr)).exp();
        }
        if self.click > 0.001 && p.click > 0.0 {
            s += self.noise.next() * self.click * p.click * 0.15;
            self.click *= (-1.0 / (0.002 * sr)).exp();
        }
        let y = s * self.gate * p.vol;
        (y, y)
    }
    fn post(st: &mut RotaryState, p: &OrganParams, sr: f32, l: f32, _r: f32) -> (f32, f32) {
        let x = soft_clip(l * p.drive) / p.drive.sqrt();
        if p.rotary == 0 {
            return (x, x);
        }
        let (horn_t, drum_t) = if p.rotary == 2 { (6.7, 5.9) } else { (0.8, 0.7) };
        // rotors accelerate / brake smoothly (horn faster than drum)
        st.horn_speed += (horn_t - st.horn_speed) * (1.0 / (0.6 * sr));
        st.drum_speed += (drum_t - st.drum_speed) * (1.0 / (2.5 * sr));
        st.horn_phase = (st.horn_phase + st.horn_speed / sr) % 1.0;
        st.drum_phase = (st.drum_phase + st.drum_speed / sr) % 1.0;
        // 800 Hz crossover
        let a = (-TAU * 800.0 / sr).exp();
        st.lp = x * (1.0 - a) + st.lp * a;
        let low = st.lp;
        let high = x - low;
        let (hs, hc) = (TAU * st.horn_phase).sin_cos();
        let (ds, dc) = (TAU * st.drum_phase).sin_cos();
        // doppler on the horn through a modulated delay
        let base = 0.0015 * sr;
        st.delay[0].write(high);
        st.delay[1].write(high);
        let hl = st.delay[0].read(base * (1.0 + 0.45 * hs));
        let hr = st.delay[1].read(base * (1.0 - 0.45 * hs));
        let horn_l = hl * (0.75 + 0.25 * hc);
        let horn_r = hr * (0.75 - 0.25 * hc);
        let drum_l = low * (0.85 + 0.15 * ds);
        let drum_r = low * (0.85 - 0.15 * dc);
        (horn_l + drum_l, horn_r + drum_r)
    }
}

// =============================================================================
// Super Pad — 7-voice unison supersaw with sub, filter envelope and chorus
// =============================================================================

pub const PAD_PARAMS: &[P] = &[
    P::lin("Detune", 0.0, 100.0, 35.0, "%"),
    P::lin("Unison Mix", 0.0, 100.0, 70.0, "%"),
    P::lin("Stereo Width", 0.0, 100.0, 80.0, "%"),
    P::lin("Sub", 0.0, 100.0, 20.0, "%"),
    P::exp("Cutoff", 50.0, 20000.0, 3500.0, "Hz"),
    P::lin("Resonance", 0.0, 100.0, 15.0, "%"),
    P::lin("Filter Env", -100.0, 100.0, 20.0, "%"),
    P::exp("Attack", 0.001, 8.0, 0.6, "s"),
    P::exp("Decay", 0.005, 8.0, 1.5, "s"),
    P::lin("Sustain", 0.0, 100.0, 80.0, "%"),
    P::exp("Release", 0.005, 10.0, 2.0, "s"),
    P::lin("Chorus", 0.0, 100.0, 40.0, "%"),
    P::lin("Volume", -48.0, 6.0, -12.0, "dB"),
];

const UNISON: usize = 7;
const UNISON_SPREAD: [f32; UNISON] = [-1.0, -0.62, -0.3, 0.0, 0.3, 0.62, 1.0];

pub struct PadParams {
    detune: f32,
    mix: f32,
    width: f32,
    sub: f32,
    cutoff: f32,
    res: f32,
    fenv: f32,
    adsr: (f32, f32, f32, f32),
    chorus: f32,
    vol: f32,
}

#[derive(Default)]
pub struct PadVoice {
    saws: [Osc; UNISON],
    sub: Osc,
    filt: [Svf; 2],
    env: Adsr,
    fenv: Adsr,
    freq: f32,
    vel: f32,
}

pub struct ChorusState {
    lines: [DelayLine; 2],
    phase: f32,
}

impl Default for ChorusState {
    fn default() -> Self {
        Self { lines: [DelayLine::new(4096), DelayLine::new(4096)], phase: 0.0 }
    }
}

impl Voice for PadVoice {
    type Params = PadParams;
    type Post = ChorusState;

    fn read_params(p: &ParamSet, _sr: f32) -> PadParams {
        PadParams {
            detune: p.get(0) / 100.0,
            mix: p.get(1) / 100.0,
            width: p.get(2) / 100.0,
            sub: p.get(3) / 100.0,
            cutoff: p.get(4),
            res: p.get(5) / 100.0,
            fenv: p.get(6) / 100.0,
            adsr: (p.get(7), p.get(8), p.get(9) / 100.0, p.get(10)),
            chorus: p.get(11) / 100.0,
            vol: db_to_gain(p.get(12)),
        }
    }
    fn polyphony(_p: &PadParams) -> usize {
        12
    }
    fn note_on(&mut self, p: &PadParams, sr: f32, note: u8, velocity: f32, _legato: bool) {
        self.freq = midi_to_freq(note as f32);
        self.vel = 0.5 + 0.5 * velocity;
        if !self.env.active() {
            // free-running phases give the classic unison shimmer
            for (k, o) in self.saws.iter_mut().enumerate() {
                o.phase = (k as f32 * 0.3819 + note as f32 * 0.071) % 1.0;
            }
            self.filt = [Svf::default(); 2];
        }
        let (a, d, s, r) = p.adsr;
        self.env.set(sr, a, d, s, r);
        self.fenv.set(sr, a * 0.8, d, s * 0.6, r);
        self.env.gate_on();
        self.fenv.gate_on();
    }
    fn note_off(&mut self, _p: &PadParams) {
        self.env.gate_off();
        self.fenv.gate_off();
    }
    fn is_active(&self) -> bool {
        self.env.active()
    }
    fn kill(&mut self) {
        self.env.kill();
        self.fenv.kill();
    }
    fn update(&mut self, p: &PadParams, sr: f32) {
        let (a, d, s, r) = p.adsr;
        self.env.set(sr, a, d, s, r);
        self.fenv.set(sr, a * 0.8, d, s * 0.6, r);
    }
    fn render(&mut self, p: &PadParams, sr: f32, bend: f32) -> (f32, f32) {
        let f = self.freq * bend;
        let (mut l, mut r) = (0.0, 0.0);
        for k in 0..UNISON {
            let cents = UNISON_SPREAD[k] * p.detune * 45.0;
            let s = self.saws[k].next(Wave::Saw, (f * semis(cents / 100.0) / sr).min(0.45));
            let lvl = if k == UNISON / 2 { 1.0 } else { p.mix };
            let (pl, pr) = pan_gains(UNISON_SPREAD[k] * p.width);
            l += s * lvl * pl;
            r += s * lvl * pr;
        }
        let sub = self.sub.next(Wave::Sine, (f * 0.5 / sr).min(0.45)) * p.sub * 1.5;
        l += sub;
        r += sub;
        let fe = self.fenv.next();
        let c = (p.cutoff * 2f32.powf(fe * p.fenv * 5.0)).clamp(30.0, sr * 0.45);
        for flt in &mut self.filt {
            flt.set(sr, c, p.res);
        }
        l = self.filt[0].process(l).lp;
        r = self.filt[1].process(r).lp;
        let g = self.env.next() * self.vel * p.vol * 0.22;
        (l * g, r * g)
    }
    fn post(st: &mut ChorusState, p: &PadParams, sr: f32, l: f32, r: f32) -> (f32, f32) {
        if p.chorus <= 0.0 {
            return (l, r);
        }
        st.phase = (st.phase + 0.35 / sr) % 1.0;
        let base = 0.012 * sr;
        let dl = base * (1.0 + 0.35 * (TAU * st.phase).sin());
        let dr = base * (1.0 + 0.35 * (TAU * (st.phase + 0.25)).sin());
        st.lines[0].write(l);
        st.lines[1].write(r);
        let wl = st.lines[1].read(dr);
        let wr = st.lines[0].read(dl);
        (l + wl * p.chorus * 0.7, r + wr * p.chorus * 0.7)
    }
}

// =============================================================================
// Pluck — Karplus–Strong plucked string, slightly detuned per channel
// =============================================================================

pub const PLUCK_PARAMS: &[P] = &[
    P::exp("Color", 200.0, 12000.0, 3500.0, "Hz"),
    P::lin("Damping", 0.0, 100.0, 30.0, "%"),
    P::exp("Decay", 0.1, 20.0, 4.0, "s"),
    P::lin("Pick Position", 0.0, 100.0, 25.0, "%"),
    P::exp("Release", 0.01, 2.0, 0.15, "s"),
    P::lin("Stereo", 0.0, 100.0, 50.0, "%"),
    P::lin("Velocity", 0.0, 100.0, 70.0, "%"),
    P::lin("Volume", -48.0, 6.0, -4.0, "dB"),
];

pub struct PluckParams {
    color: f32,
    damping: f32,
    decay: f32,
    pick: f32,
    release: f32,
    stereo: f32,
    vsens: f32,
    vol: f32,
}

const KS_MAX: usize = 8192;

pub struct PluckVoice {
    active: bool,
    released: bool,
    line: [DelayLine; 2],
    lp: [f32; 2],
    period: [f32; 2],
    gain: [f32; 2],
    excite: Vec<f32>,
    pos: usize,
    level: f32,
    vel: f32,
    freq: f32,
    noise: Noise,
}

impl Default for PluckVoice {
    fn default() -> Self {
        Self {
            active: false,
            released: false,
            line: [DelayLine::new(KS_MAX), DelayLine::new(KS_MAX)],
            lp: [0.0; 2],
            period: [100.0; 2],
            gain: [0.99; 2],
            excite: Vec::with_capacity(KS_MAX),
            pos: 0,
            level: 0.0,
            vel: 1.0,
            freq: 440.0,
            noise: Noise::default(),
        }
    }
}

impl PluckVoice {
    fn loop_gain(decay: f32, freq: f32) -> f32 {
        // reach -60 dB after `decay` seconds
        10f32.powf(-3.0 / (decay.max(0.01) * freq))
    }
}

impl Voice for PluckVoice {
    type Params = PluckParams;
    type Post = ();

    fn read_params(p: &ParamSet, _sr: f32) -> PluckParams {
        PluckParams {
            color: p.get(0),
            damping: p.get(1) / 100.0,
            decay: p.get(2),
            pick: p.get(3) / 100.0,
            release: p.get(4),
            stereo: p.get(5) / 100.0,
            vsens: p.get(6) / 100.0,
            vol: db_to_gain(p.get(7)),
        }
    }
    fn note_on(&mut self, p: &PluckParams, sr: f32, note: u8, velocity: f32, _legato: bool) {
        let f = midi_to_freq(note as f32);
        self.freq = f;
        let spread = semis(p.stereo * 0.08); // up to 8 cents between channels
        for (ch, fr) in [f / spread.sqrt(), f * spread.sqrt()].into_iter().enumerate() {
            self.period[ch] = (sr / fr - 0.5).clamp(2.0, (KS_MAX - 4) as f32);
            self.gain[ch] = Self::loop_gain(p.decay, fr);
            self.line[ch].clear();
            self.lp[ch] = 0.0;
        }
        // excitation: low-passed noise burst, comb-filtered by the pick position
        self.noise = Noise(0x9E37_79B9 ^ (note as u32).wrapping_mul(7919));
        let n = (self.period[0] as usize).max(2);
        let a = (-TAU * p.color / sr).exp();
        let mut y = 0.0;
        self.excite.clear();
        for _ in 0..n {
            y = self.noise.next() * (1.0 - a) + y * a;
            self.excite.push(y);
        }
        let pick = ((p.pick * 0.5) * n as f32) as usize;
        if pick > 0 {
            for i in (pick..n).rev() {
                self.excite[i] -= self.excite[i - pick];
            }
        }
        let peak = self.excite.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-6);
        for x in &mut self.excite {
            *x /= peak;
        }
        self.pos = 0;
        self.vel = 1.0 - p.vsens + p.vsens * velocity;
        self.active = true;
        self.released = false;
        self.level = 1.0;
    }
    fn note_off(&mut self, p: &PluckParams) {
        self.released = true;
        // shorten the decay: damp the strings
        let g = Self::loop_gain(p.release, self.freq);
        self.gain = [self.gain[0].min(g), self.gain[1].min(g)];
    }
    fn is_active(&self) -> bool {
        self.active
    }
    fn kill(&mut self) {
        self.active = false;
    }
    fn render(&mut self, p: &PluckParams, _sr: f32, bend: f32) -> (f32, f32) {
        let exc = if self.pos < self.excite.len() {
            let e = self.excite[self.pos] * self.vel;
            self.pos += 1;
            e
        } else {
            0.0
        };
        let d = p.damping * 0.7;
        let mut out = [0.0f32; 2];
        for ch in 0..2 {
            let delayed = self.line[ch].read(self.period[ch] / bend);
            self.lp[ch] = delayed * (1.0 - d) + self.lp[ch] * d;
            let s = exc + self.lp[ch] * self.gain[ch];
            self.line[ch].write(s);
            out[ch] = s;
        }
        self.level = self.level * 0.9995 + (out[0].abs() + out[1].abs()) * 0.0005;
        if self.pos >= self.excite.len() && self.level < 1e-5 {
            self.active = false;
        }
        (out[0] * p.vol * 0.5, out[1] * p.vol * 0.5)
    }
}
