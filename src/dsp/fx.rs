//! Built-in audio effects.

use std::f32::consts::PI;
use std::sync::Arc;

use super::{Biquad, BiquadKind, DelayLine, Smooth, Svf, pan_gains, soft_clip};
use crate::device::{BuiltinParam as P, MidiEvent, ParamSet, ProcessCtx, Processor, db_to_gain};

pub fn create(id: &str) -> Option<(Box<dyn Processor>, Arc<ParamSet>)> {
    macro_rules! mk {
        ($ty:ident, $params:expr) => {{
            let p = ParamSet::new($params);
            Some((Box::new($ty::new(p.clone())) as Box<dyn Processor>, p))
        }};
    }
    match id {
        "eq" => mk!(Eq, EQ_PARAMS),
        "comp" => mk!(Compressor, COMP_PARAMS),
        "limiter" => mk!(Limiter, LIMITER_PARAMS),
        "gate" => mk!(Gate, GATE_PARAMS),
        "reverb" => mk!(Reverb, REVERB_PARAMS),
        "delay" => mk!(Delay, DELAY_PARAMS),
        "chorus" => mk!(Chorus, CHORUS_PARAMS),
        "phaser" => mk!(Phaser, PHASER_PARAMS),
        "dist" => mk!(Distortion, DIST_PARAMS),
        "filter" => mk!(Filter, FILTER_PARAMS),
        "crusher" => mk!(Crusher, CRUSHER_PARAMS),
        "lofi" => mk!(LoFi, LOFI_PARAMS),
        "wah" => mk!(Wah, WAH_PARAMS),
        "formant" => mk!(Formant, FORMANT_PARAMS),
        "ladder" => mk!(Ladder, LADDER_PARAMS),
        "utility" => mk!(Utility, UTILITY_PARAMS),
        _ => None,
    }
}

// ---------------------------------------------------------------- EQ ----

pub const EQ_PARAMS: &[P] = &[
    P::exp("Low Cut", 10.0, 1000.0, 10.0, "Hz"),
    P::exp("Low Freq", 30.0, 1000.0, 100.0, "Hz"),
    P::lin("Low Gain", -18.0, 18.0, 0.0, "dB"),
    P::exp("Mid Freq", 100.0, 10000.0, 1000.0, "Hz"),
    P::lin("Mid Gain", -18.0, 18.0, 0.0, "dB"),
    P::exp("Mid Q", 0.2, 10.0, 0.9, ""),
    P::exp("High Freq", 1000.0, 18000.0, 8000.0, "Hz"),
    P::lin("High Gain", -18.0, 18.0, 0.0, "dB"),
    P::exp("High Cut", 1000.0, 22000.0, 22000.0, "Hz"),
    P::lin("Output", -24.0, 24.0, 0.0, "dB"),
];

pub struct Eq {
    p: Arc<ParamSet>,
    sr: f32,
    bands: [[Biquad; 5]; 2],
    last: [f32; 10],
}

impl Eq {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, bands: Default::default(), last: [f32::NAN; 10] }
    }
}

impl Processor for Eq {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
        self.last = [f32::NAN; 10];
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let v: [f32; 10] = std::array::from_fn(|i| self.p.get(i));
        if v != self.last {
            self.last = v;
            for ch in &mut self.bands {
                ch[0].set(BiquadKind::HighPass, self.sr, v[0], 0.707, 0.0);
                ch[1].set(BiquadKind::LowShelf, self.sr, v[1], 0.707, v[2]);
                ch[2].set(BiquadKind::Peak, self.sr, v[3], v[5], v[4]);
                ch[3].set(BiquadKind::HighShelf, self.sr, v[6], 0.707, v[7]);
                ch[4].set(BiquadKind::LowPass, self.sr, v[8].min(self.sr * 0.45), 0.707, 0.0);
            }
        }
        let out = db_to_gain(v[9]);
        let low_cut = v[0] > 11.0;
        let high_cut = v[8] < 21000.0;
        for (ci, buf) in [l, r].into_iter().enumerate() {
            let b = &mut self.bands[ci];
            for x in buf.iter_mut() {
                let mut s = *x;
                if low_cut {
                    s = b[0].process(s);
                }
                s = b[1].process(s);
                s = b[2].process(s);
                s = b[3].process(s);
                if high_cut {
                    s = b[4].process(s);
                }
                *x = s * out;
            }
        }
    }
}

// --------------------------------------------------------- Compressor ----

pub const COMP_PARAMS: &[P] = &[
    P::lin("Threshold", -60.0, 0.0, -18.0, "dB"),
    P::exp("Ratio", 1.0, 20.0, 4.0, ":1"),
    P::exp("Attack", 0.1, 200.0, 10.0, "ms"),
    P::exp("Release", 5.0, 2000.0, 120.0, "ms"),
    P::lin("Knee", 0.0, 24.0, 6.0, "dB"),
    P::lin("Makeup", 0.0, 36.0, 0.0, "dB"),
    P::lin("Mix", 0.0, 100.0, 100.0, "%"),
];

pub struct Compressor {
    p: Arc<ParamSet>,
    sr: f32,
    env_db: f32,
}

impl Compressor {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, env_db: 0.0 }
    }
}

fn gain_computer(x_db: f32, thr: f32, ratio: f32, knee: f32) -> f32 {
    let over = x_db - thr;
    if knee > 0.0 && over.abs() <= knee / 2.0 {
        let t = over + knee / 2.0;
        (1.0 / ratio - 1.0) * t * t / (2.0 * knee)
    } else if over > 0.0 {
        over * (1.0 / ratio - 1.0)
    } else {
        0.0
    }
}

impl Processor for Compressor {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
        self.env_db = 0.0;
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let thr = self.p.get(0);
        let ratio = self.p.get(1);
        let att = (-1.0 / (self.p.get(2) * 0.001 * self.sr)).exp();
        let rel = (-1.0 / (self.p.get(3) * 0.001 * self.sr)).exp();
        let knee = self.p.get(4);
        let makeup = db_to_gain(self.p.get(5));
        let mix = self.p.get(6) / 100.0;
        for i in 0..l.len() {
            let peak = l[i].abs().max(r[i].abs()).max(1e-9);
            let x_db = 20.0 * peak.log10();
            let target = gain_computer(x_db, thr, ratio, knee); // <= 0
            let coef = if target < self.env_db { att } else { rel };
            self.env_db = target + (self.env_db - target) * coef;
            let g = db_to_gain(self.env_db) * makeup;
            l[i] = l[i] * (1.0 - mix) + l[i] * g * mix;
            r[i] = r[i] * (1.0 - mix) + r[i] * g * mix;
        }
    }
}

// ------------------------------------------------------------ Limiter ----

pub const LIMITER_PARAMS: &[P] = &[
    P::lin("Input Gain", 0.0, 24.0, 0.0, "dB"),
    P::lin("Ceiling", -12.0, 0.0, -0.3, "dB"),
    P::exp("Release", 1.0, 1000.0, 60.0, "ms"),
];

pub struct Limiter {
    p: Arc<ParamSet>,
    sr: f32,
    gain: f32,
    look: [DelayLine; 2],
}

const LOOKAHEAD_MS: f32 = 1.5;

impl Limiter {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, gain: 1.0, look: [DelayLine::new(16), DelayLine::new(16)] }
    }
}

impl Processor for Limiter {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
        let n = (sr * LOOKAHEAD_MS * 0.001) as usize + 4;
        self.look = [DelayLine::new(n), DelayLine::new(n)];
        self.gain = 1.0;
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let input = db_to_gain(self.p.get(0));
        let ceiling = db_to_gain(self.p.get(1));
        let rel = (-1.0 / (self.p.get(2) * 0.001 * self.sr)).exp();
        let att = (-1.0 / (LOOKAHEAD_MS * 0.0005 * self.sr)).exp();
        let delay = self.sr * LOOKAHEAD_MS * 0.001;
        for i in 0..l.len() {
            let a = l[i] * input;
            let b = r[i] * input;
            let peak = a.abs().max(b.abs());
            let target = if peak > ceiling { ceiling / peak } else { 1.0 };
            let coef = if target < self.gain { att } else { rel };
            self.gain = target + (self.gain - target) * coef;
            self.look[0].write(a);
            self.look[1].write(b);
            l[i] = (self.look[0].read(delay) * self.gain).clamp(-ceiling, ceiling);
            r[i] = (self.look[1].read(delay) * self.gain).clamp(-ceiling, ceiling);
        }
    }
}

// --------------------------------------------------------------- Gate ----

pub const GATE_PARAMS: &[P] = &[
    P::lin("Threshold", -80.0, 0.0, -45.0, "dB"),
    P::exp("Attack", 0.1, 50.0, 1.0, "ms"),
    P::exp("Hold", 1.0, 500.0, 30.0, "ms"),
    P::exp("Release", 5.0, 2000.0, 150.0, "ms"),
    P::lin("Range", -80.0, 0.0, -80.0, "dB"),
];

pub struct Gate {
    p: Arc<ParamSet>,
    sr: f32,
    gain: f32,
    hold: f32,
}

impl Gate {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, gain: 0.0, hold: 0.0 }
    }
}

impl Processor for Gate {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let thr = db_to_gain(self.p.get(0));
        let att = (-1.0 / (self.p.get(1) * 0.001 * self.sr)).exp();
        let hold = self.p.get(2) * 0.001 * self.sr;
        let rel = (-1.0 / (self.p.get(3) * 0.001 * self.sr)).exp();
        let floor = db_to_gain(self.p.get(4));
        for i in 0..l.len() {
            let peak = l[i].abs().max(r[i].abs());
            let open = if peak > thr {
                self.hold = hold;
                true
            } else if self.hold > 0.0 {
                self.hold -= 1.0;
                true
            } else {
                false
            };
            let target = if open { 1.0 } else { floor };
            let coef = if target > self.gain { att } else { rel };
            self.gain = target + (self.gain - target) * coef;
            l[i] *= self.gain;
            r[i] *= self.gain;
        }
    }
}

// ------------------------------------------------------------- Reverb ----
// Freeverb-style: 8 parallel comb filters + 4 series allpasses per channel.

pub const REVERB_PARAMS: &[P] = &[
    P::lin("Room Size", 0.0, 100.0, 70.0, "%"),
    P::lin("Damping", 0.0, 100.0, 40.0, "%"),
    P::lin("Width", 0.0, 100.0, 100.0, "%"),
    P::exp("Pre-delay", 1.0, 200.0, 10.0, "ms"),
    P::exp("Low Cut", 20.0, 1000.0, 120.0, "Hz"),
    P::lin("Mix", 0.0, 100.0, 25.0, "%"),
];

const COMB_TUNING: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNING: [usize; 4] = [556, 441, 341, 225];
const STEREO_SPREAD: usize = 23;

#[derive(Clone)]
struct Comb {
    buf: Vec<f32>,
    pos: usize,
    store: f32,
}

impl Comb {
    #[inline]
    fn process(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf[self.pos];
        self.store = out * (1.0 - damp) + self.store * damp;
        self.buf[self.pos] = x + self.store * feedback;
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
}

#[derive(Clone)]
struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let b = self.buf[self.pos];
        let out = -x + b;
        self.buf[self.pos] = x + b * 0.5;
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
}

pub struct Reverb {
    p: Arc<ParamSet>,
    sr: f32,
    combs: [Vec<Comb>; 2],
    allpasses: [Vec<Allpass>; 2],
    pre: [DelayLine; 2],
    hp: [Biquad; 2],
    last_hp: f32,
}

impl Reverb {
    pub fn new(p: Arc<ParamSet>) -> Self {
        let mut s = Self {
            p,
            sr: 0.0,
            combs: [vec![], vec![]],
            allpasses: [vec![], vec![]],
            pre: [DelayLine::new(16), DelayLine::new(16)],
            hp: [Biquad::default(); 2],
            last_hp: -1.0,
        };
        s.prepare(48000.0, 512);
        s
    }
}

impl Processor for Reverb {
    fn prepare(&mut self, sr: f32, _: usize) {
        if sr == self.sr {
            return;
        }
        self.sr = sr;
        let scale = sr / 44100.0;
        for ch in 0..2 {
            let spread = if ch == 1 { STEREO_SPREAD } else { 0 };
            self.combs[ch] = COMB_TUNING
                .iter()
                .map(|&t| Comb { buf: vec![0.0; ((t + spread) as f32 * scale) as usize], pos: 0, store: 0.0 })
                .collect();
            self.allpasses[ch] = ALLPASS_TUNING
                .iter()
                .map(|&t| Allpass { buf: vec![0.0; ((t + spread) as f32 * scale) as usize], pos: 0 })
                .collect();
            self.pre[ch] = DelayLine::new((sr * 0.25) as usize);
        }
        self.last_hp = -1.0;
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let room = self.p.get(0) / 100.0;
        let feedback = 0.7 + room * 0.28;
        let damp = self.p.get(1) / 100.0 * 0.4;
        let width = self.p.get(2) / 100.0;
        let pre = self.p.get(3) * 0.001 * self.sr;
        let hpf = self.p.get(4);
        let mix = self.p.get(5) / 100.0;
        if hpf != self.last_hp {
            self.last_hp = hpf;
            for h in &mut self.hp {
                h.set(BiquadKind::HighPass, self.sr, hpf, 0.707, 0.0);
            }
        }
        let wet1 = width / 2.0 + 0.5;
        let wet2 = (1.0 - width) / 2.0;
        for i in 0..l.len() {
            let input = (l[i] + r[i]) * 0.015;
            let mut outs = [0.0f32; 2];
            for ch in 0..2 {
                self.pre[ch].write(input);
                let x = self.hp[ch].process(self.pre[ch].read(pre));
                let mut acc = 0.0;
                for c in &mut self.combs[ch] {
                    acc += c.process(x, feedback, damp);
                }
                for a in &mut self.allpasses[ch] {
                    acc = a.process(acc);
                }
                outs[ch] = acc;
            }
            let wl = outs[0] * wet1 + outs[1] * wet2;
            let wr = outs[1] * wet1 + outs[0] * wet2;
            l[i] = l[i] * (1.0 - mix) + wl * mix * 3.0;
            r[i] = r[i] * (1.0 - mix) + wr * mix * 3.0;
        }
    }
}

// -------------------------------------------------------------- Delay ----

pub const DELAY_PARAMS: &[P] = &[
    P::choice("Sync", &["Free", "1/4", "1/8", "1/8 dot", "1/16", "1/4 dot", "1/2"], 2),
    P::exp("Time", 10.0, 2000.0, 350.0, "ms"),
    P::lin("Feedback", 0.0, 95.0, 40.0, "%"),
    P::choice("Mode", &["Stereo", "Ping-Pong"], 1),
    P::exp("Tone", 500.0, 20000.0, 6000.0, "Hz"),
    P::lin("Mix", 0.0, 100.0, 30.0, "%"),
];

pub struct Delay {
    p: Arc<ParamSet>,
    sr: f32,
    lines: [DelayLine; 2],
    lp: [Biquad; 2],
    time: Smooth,
    last_tone: f32,
}

impl Delay {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self {
            p,
            sr: 48000.0,
            lines: [DelayLine::new(16), DelayLine::new(16)],
            lp: [Biquad::default(); 2],
            time: Smooth::default(),
            last_tone: -1.0,
        }
    }
}

impl Processor for Delay {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
        self.lines = [DelayLine::new((sr * 4.2) as usize), DelayLine::new((sr * 4.2) as usize)];
        self.time = Smooth::new(sr, 60.0);
        self.time.value = sr * 0.35;
        self.last_tone = -1.0;
    }
    fn process(&mut self, ctx: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let beat = 60.0 / ctx.tempo.max(1.0) as f32;
        let secs = match self.p.get(0) as usize {
            1 => beat,
            2 => beat / 2.0,
            3 => beat * 0.75,
            4 => beat / 4.0,
            5 => beat * 1.5,
            6 => beat * 2.0,
            _ => self.p.get(1) * 0.001,
        };
        let target = (secs * self.sr).min(self.sr * 4.0);
        let fb = self.p.get(2) / 100.0;
        let ping = self.p.get(3) as usize == 1;
        let tone = self.p.get(4);
        let mix = self.p.get(5) / 100.0;
        if tone != self.last_tone {
            self.last_tone = tone;
            for f in &mut self.lp {
                f.set(BiquadKind::LowPass, self.sr, tone, 0.707, 0.0);
            }
        }
        for i in 0..l.len() {
            let d = self.time.next(target);
            let dl = self.lines[0].read(d);
            let dr = self.lines[1].read(d);
            let fl = self.lp[0].process(dl);
            let fr = self.lp[1].process(dr);
            if ping {
                let mono = (l[i] + r[i]) * 0.5;
                self.lines[0].write(mono + fr * fb);
                self.lines[1].write(fl * fb);
            } else {
                self.lines[0].write(l[i] + fl * fb);
                self.lines[1].write(r[i] + fr * fb);
            }
            l[i] = l[i] * (1.0 - mix * 0.5) + dl * mix;
            r[i] = r[i] * (1.0 - mix * 0.5) + dr * mix;
        }
    }
}

// ------------------------------------------------------------- Chorus ----

pub const CHORUS_PARAMS: &[P] = &[
    P::exp("Rate", 0.05, 8.0, 0.8, "Hz"),
    P::lin("Depth", 0.0, 100.0, 50.0, "%"),
    P::exp("Delay", 2.0, 30.0, 12.0, "ms"),
    P::lin("Feedback", 0.0, 90.0, 10.0, "%"),
    P::lin("Mix", 0.0, 100.0, 50.0, "%"),
];

pub struct Chorus {
    p: Arc<ParamSet>,
    sr: f32,
    lines: [DelayLine; 2],
    phase: f32,
}

impl Chorus {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, lines: [DelayLine::new(16), DelayLine::new(16)], phase: 0.0 }
    }
}

impl Processor for Chorus {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
        self.lines = [DelayLine::new((sr * 0.08) as usize), DelayLine::new((sr * 0.08) as usize)];
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let rate = self.p.get(0) / self.sr;
        let depth = self.p.get(1) / 100.0;
        let base = self.p.get(2) * 0.001 * self.sr;
        let fb = self.p.get(3) / 100.0;
        let mix = self.p.get(4) / 100.0;
        for i in 0..l.len() {
            self.phase = (self.phase + rate) % 1.0;
            let ml = (self.phase * 2.0 * PI).sin();
            let mr = ((self.phase + 0.25) * 2.0 * PI).sin();
            let dl = base * (1.0 + ml * depth * 0.9);
            let dr = base * (1.0 + mr * depth * 0.9);
            let wl = self.lines[0].read(dl);
            let wr = self.lines[1].read(dr);
            self.lines[0].write(l[i] + wl * fb);
            self.lines[1].write(r[i] + wr * fb);
            l[i] = l[i] * (1.0 - mix * 0.5) + wl * mix;
            r[i] = r[i] * (1.0 - mix * 0.5) + wr * mix;
        }
    }
}

// ------------------------------------------------------------- Phaser ----

pub const PHASER_PARAMS: &[P] = &[
    P::exp("Rate", 0.02, 8.0, 0.4, "Hz"),
    P::lin("Depth", 0.0, 100.0, 70.0, "%"),
    P::exp("Center", 200.0, 4000.0, 900.0, "Hz"),
    P::lin("Feedback", 0.0, 90.0, 50.0, "%"),
    P::choice("Stages", &["2", "4", "6", "8"], 2),
    P::lin("Mix", 0.0, 100.0, 50.0, "%"),
];

pub struct Phaser {
    p: Arc<ParamSet>,
    sr: f32,
    phase: f32,
    z: [[f32; 8]; 2],
    fb: [f32; 2],
}

impl Phaser {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, phase: 0.0, z: [[0.0; 8]; 2], fb: [0.0; 2] }
    }
}

impl Processor for Phaser {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let rate = self.p.get(0) / self.sr;
        let depth = self.p.get(1) / 100.0;
        let center = self.p.get(2);
        let feedback = self.p.get(3) / 100.0;
        let stages = (self.p.get(4) as usize + 1) * 2;
        let mix = self.p.get(5) / 100.0;
        for i in 0..l.len() {
            self.phase = (self.phase + rate) % 1.0;
            for (ch, buf) in [&mut *l, &mut *r].into_iter().enumerate() {
                let lfo = ((self.phase + ch as f32 * 0.25) * 2.0 * PI).sin();
                let f = (center * 2f32.powf(lfo * depth * 2.0)).clamp(40.0, self.sr * 0.45);
                let t = (PI * f / self.sr).tan();
                let a = (t - 1.0) / (t + 1.0);
                let x = buf[i];
                let mut y = x + self.fb[ch] * feedback;
                for s in 0..stages {
                    let z = &mut self.z[ch][s];
                    let out = a * y + *z;
                    *z = y - a * out;
                    y = out;
                }
                self.fb[ch] = y;
                buf[i] = x * (1.0 - mix * 0.5) + y * mix;
            }
        }
    }
}

// --------------------------------------------------------- Distortion ----

pub const DIST_PARAMS: &[P] = &[
    P::choice("Type", &["Soft", "Hard", "Fuzz", "Foldback", "Tube"], 0),
    P::lin("Drive", 0.0, 48.0, 12.0, "dB"),
    P::exp("Tone", 500.0, 20000.0, 8000.0, "Hz"),
    P::lin("Output", -24.0, 12.0, -6.0, "dB"),
    P::lin("Mix", 0.0, 100.0, 100.0, "%"),
];

pub struct Distortion {
    p: Arc<ParamSet>,
    sr: f32,
    lp: [Biquad; 2],
    dc: [Biquad; 2],
    last_tone: f32,
}

impl Distortion {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, lp: [Biquad::default(); 2], dc: [Biquad::default(); 2], last_tone: -1.0 }
    }
}

impl Processor for Distortion {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
        self.last_tone = -1.0;
        for d in &mut self.dc {
            d.set(BiquadKind::HighPass, sr, 15.0, 0.707, 0.0);
        }
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let kind = self.p.get(0) as usize;
        let drive = db_to_gain(self.p.get(1));
        let tone = self.p.get(2);
        let out = db_to_gain(self.p.get(3));
        let mix = self.p.get(4) / 100.0;
        if tone != self.last_tone {
            self.last_tone = tone;
            for f in &mut self.lp {
                f.set(BiquadKind::LowPass, self.sr, tone, 0.707, 0.0);
            }
        }
        for (ch, buf) in [l, r].into_iter().enumerate() {
            for x in buf.iter_mut() {
                let d = *x * drive;
                let y = match kind {
                    0 => soft_clip(d),
                    1 => d.clamp(-1.0, 1.0),
                    2 => d.signum() * (1.0 - (-d.abs() * 2.0).exp()),
                    3 => {
                        let mut v = d;
                        for _ in 0..4 {
                            if v > 1.0 {
                                v = 2.0 - v;
                            } else if v < -1.0 {
                                v = -2.0 - v;
                            } else {
                                break;
                            }
                        }
                        v
                    }
                    _ => {
                        // asymmetric tube-ish curve
                        if d >= 0.0 { soft_clip(d) } else { soft_clip(d * 0.7) / 0.7 * 0.9 }
                    }
                };
                let y = self.dc[ch].process(self.lp[ch].process(y)) * out;
                *x = *x * (1.0 - mix) + y * mix;
            }
        }
    }
}

// ------------------------------------------------------------- Filter ----

pub const FILTER_PARAMS: &[P] = &[
    P::choice("Mode", &["Low Pass", "High Pass", "Band Pass", "Notch"], 0),
    P::exp("Cutoff", 20.0, 20000.0, 2000.0, "Hz"),
    P::lin("Resonance", 0.0, 100.0, 20.0, "%"),
    P::exp("LFO Rate", 0.01, 20.0, 1.0, "Hz"),
    P::lin("LFO Depth", 0.0, 100.0, 0.0, "%"),
    P::lin("Drive", 0.0, 24.0, 0.0, "dB"),
];

pub struct Filter {
    p: Arc<ParamSet>,
    sr: f32,
    svf: [Svf; 2],
    phase: f32,
    cutoff: Smooth,
}

impl Filter {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, svf: [Svf::default(); 2], phase: 0.0, cutoff: Smooth::default() }
    }
}

impl Processor for Filter {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
        self.cutoff = Smooth::new(sr, 20.0);
        self.cutoff.value = 2000.0;
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let mode = self.p.get(0) as usize;
        let base = self.p.get(1);
        let res = self.p.get(2) / 100.0;
        let rate = self.p.get(3) / self.sr;
        let depth = self.p.get(4) / 100.0;
        let drive = db_to_gain(self.p.get(5));
        for i in 0..l.len() {
            self.phase = (self.phase + rate) % 1.0;
            let lfo = (self.phase * 2.0 * PI).sin();
            let c = self.cutoff.next(base * 2f32.powf(lfo * depth * 3.0));
            for (ch, buf) in [&mut *l, &mut *r].into_iter().enumerate() {
                self.svf[ch].set(self.sr, c, res);
                let o = self.svf[ch].process(soft_clip(buf[i] * drive) / drive.max(1.0).sqrt());
                buf[i] = match mode {
                    0 => o.lp,
                    1 => o.hp,
                    2 => o.bp,
                    _ => o.lp + o.hp,
                };
            }
        }
    }
}

// ---------------------------------------------------------- Bitcrusher ----

pub const CRUSHER_PARAMS: &[P] = &[
    P::lin("Bits", 1.0, 16.0, 8.0, "bit"),
    P::exp("Downsample", 1.0, 64.0, 4.0, "x"),
    P::lin("Mix", 0.0, 100.0, 100.0, "%"),
];

pub struct Crusher {
    p: Arc<ParamSet>,
    hold: [f32; 2],
    counter: f32,
}

impl Crusher {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, hold: [0.0; 2], counter: 0.0 }
    }
}

impl Processor for Crusher {
    fn prepare(&mut self, _: f32, _: usize) {}
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let levels = 2f32.powf(self.p.get(0).round() - 1.0);
        let ds = self.p.get(1);
        let mix = self.p.get(2) / 100.0;
        for i in 0..l.len() {
            self.counter += 1.0;
            if self.counter >= ds {
                self.counter -= ds;
                self.hold[0] = (l[i] * levels).round() / levels;
                self.hold[1] = (r[i] * levels).round() / levels;
            }
            l[i] = l[i] * (1.0 - mix) + self.hold[0] * mix;
            r[i] = r[i] * (1.0 - mix) + self.hold[1] * mix;
        }
    }
}

// ------------------------------------------------------------ Utility ----

pub const UTILITY_PARAMS: &[P] = &[
    P::lin("Gain", -48.0, 24.0, 0.0, "dB"),
    P::lin("Pan", -100.0, 100.0, 0.0, ""),
    P::lin("Width", 0.0, 200.0, 100.0, "%"),
    P::choice("Phase L", &["Normal", "Invert"], 0),
    P::choice("Phase R", &["Normal", "Invert"], 0),
    P::choice("Mono", &["Off", "On"], 0),
];

pub struct Utility {
    p: Arc<ParamSet>,
    gain: Smooth,
}

impl Utility {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, gain: Smooth::default() }
    }
}

impl Processor for Utility {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.gain = Smooth::new(sr, 10.0);
        self.gain.value = 1.0;
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let g = db_to_gain(self.p.get(0));
        let (pl, pr) = pan_gains(self.p.get(1) / 100.0);
        let width = self.p.get(2) / 100.0;
        let inv_l = if self.p.get(3) as usize == 1 { -1.0 } else { 1.0 };
        let inv_r = if self.p.get(4) as usize == 1 { -1.0 } else { 1.0 };
        let mono = self.p.get(5) as usize == 1;
        for i in 0..l.len() {
            let gg = self.gain.next(g);
            let a = l[i] * inv_l;
            let b = r[i] * inv_r;
            let m = (a + b) * 0.5;
            let s = (a - b) * 0.5 * if mono { 0.0 } else { width };
            l[i] = (m + s) * gg * pl;
            r[i] = (m - s) * gg * pr;
        }
    }
}

// ------------------------------------------------------- shared helpers ----

/// Small xorshift noise source for effects (hiss, crackle, random drift).
#[derive(Clone, Copy)]
struct FxNoise(u32);

impl FxNoise {
    #[inline]
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
    #[inline]
    fn unit(&mut self) -> f32 {
        self.next() * 0.5 + 0.5
    }
}

// --------------------------------------------------------------- Lo-Fi ----

pub const LOFI_PARAMS: &[P] = &[
    P::exp("Low Cut", 20.0, 1500.0, 80.0, "Hz"),
    P::exp("High Cut", 800.0, 20000.0, 9000.0, "Hz"),
    P::lin("Bits", 3.0, 16.0, 12.0, "bit"),
    P::exp("Sample Rate", 2000.0, 48000.0, 26000.0, "Hz"),
    P::lin("Saturation", 0.0, 100.0, 30.0, "%"),
    P::lin("Wow", 0.0, 100.0, 25.0, "%"),
    P::lin("Flutter", 0.0, 100.0, 15.0, "%"),
    P::lin("Hiss", 0.0, 100.0, 15.0, "%"),
    P::lin("Crackle", 0.0, 100.0, 10.0, "%"),
    P::lin("Width", 0.0, 100.0, 70.0, "%"),
    P::lin("Mix", 0.0, 100.0, 100.0, "%"),
    P::lin("Output", -24.0, 12.0, 0.0, "dB"),
];

/// Cassette / vinyl / sampler / radio degradation in one box.
pub struct LoFi {
    p: Arc<ParamSet>,
    sr: f32,
    delay: [DelayLine; 2],
    cut: [[Biquad; 4]; 2],
    last_cut: (f32, f32),
    hold: [f32; 2],
    counter: f32,
    wow_phase: f32,
    flutter_phase: f32,
    wow_drift: f32,
    noise: FxNoise,
    hiss_lp: [f32; 2],
    crackle: f32,
    crackle_lp: f32,
}

impl LoFi {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self {
            p,
            sr: 48000.0,
            delay: [DelayLine::new(4096), DelayLine::new(4096)],
            cut: Default::default(),
            last_cut: (f32::NAN, f32::NAN),
            hold: [0.0; 2],
            counter: 0.0,
            wow_phase: 0.0,
            flutter_phase: 0.0,
            wow_drift: 0.0,
            noise: FxNoise(0x1F2E_3D4C),
            hiss_lp: [0.0; 2],
            crackle: 0.0,
            crackle_lp: 0.0,
        }
    }
}

impl Processor for LoFi {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
        let len = (sr * 0.06) as usize + 8;
        self.delay = [DelayLine::new(len), DelayLine::new(len)];
        self.last_cut = (f32::NAN, f32::NAN);
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let (lo, hi) = (self.p.get(0), self.p.get(1).min(sr * 0.45));
        if (lo, hi) != self.last_cut {
            self.last_cut = (lo, hi);
            for ch in &mut self.cut {
                // 24 dB/oct on both sides: a narrow, "small speaker" band
                ch[0].set(BiquadKind::HighPass, sr, lo, 0.54, 0.0);
                ch[1].set(BiquadKind::HighPass, sr, lo, 1.31, 0.0);
                ch[2].set(BiquadKind::LowPass, sr, hi, 0.54, 0.0);
                ch[3].set(BiquadKind::LowPass, sr, hi, 1.31, 0.0);
            }
        }
        let bits = self.p.get(2);
        let levels = 2f32.powf(bits - 1.0);
        let quantize = bits < 15.9;
        let hold_step = (sr / self.p.get(3).max(100.0)).max(1.0);
        let sat = self.p.get(4) / 100.0;
        let drive = 1.0 + sat * 6.0;
        let wow = self.p.get(5) / 100.0;
        let flutter = self.p.get(6) / 100.0;
        let hiss = self.p.get(7) / 100.0;
        let crackle = self.p.get(8) / 100.0;
        let width = self.p.get(9) / 100.0;
        let mix = self.p.get(10) / 100.0;
        let out = db_to_gain(self.p.get(11));
        let base = 0.012 * sr;
        for i in 0..l.len() {
            let (dl, dr) = (l[i], r[i]);
            // tape transport: slow wandering wow + fast flutter (shared by both channels)
            self.wow_phase = (self.wow_phase + 0.55 / sr) % 1.0;
            self.flutter_phase = (self.flutter_phase + 6.3 / sr) % 1.0;
            self.wow_drift = (self.wow_drift * 0.9998 + self.noise.next() * 0.0004).clamp(-1.0, 1.0);
            let wobble = wow * (0.004 * sr) * (0.7 * (self.wow_phase * 2.0 * PI).sin() + 0.6 * self.wow_drift)
                + flutter * (0.00035 * sr) * (self.flutter_phase * 2.0 * PI).sin();
            // vinyl crackle: sparse random clicks, softened
            if crackle > 0.0 && self.noise.unit() < crackle * crackle * 40.0 / sr {
                self.crackle = self.noise.next() * (0.15 + 0.5 * self.noise.unit());
            }
            self.crackle_lp += (self.crackle - self.crackle_lp) * 0.45;
            self.crackle *= 0.6;
            let pop = self.crackle_lp * crackle;
            self.counter += 1.0;
            let sample_now = self.counter >= hold_step;
            if sample_now {
                self.counter -= hold_step;
            }
            let mut ys = [0.0f32; 2];
            for (ch, x) in [dl, dr].into_iter().enumerate() {
                // saturation (tape compression, normalized)
                let x = if sat > 0.0 { soft_clip(x * drive) / drive.powf(0.6) } else { x };
                self.delay[ch].write(x);
                let mut y = self.delay[ch].read(base + wobble);
                for f in &mut self.cut[ch] {
                    y = f.process(y);
                }
                // sampler: sample-rate reduction and bit depth
                if sample_now {
                    self.hold[ch] = if quantize {
                        let dither = self.noise.next() * 0.5 / levels;
                        ((y + dither) * levels).round() / levels
                    } else {
                        y
                    };
                }
                y = if hold_step > 1.01 || quantize { self.hold[ch] } else { y };
                // hiss: soft, slightly dark noise
                let n = self.noise.next();
                self.hiss_lp[ch] += (n - self.hiss_lp[ch]) * 0.35;
                y += self.hiss_lp[ch] * hiss * 0.02 + pop;
                ys[ch] = y;
            }
            let m = (ys[0] + ys[1]) * 0.5;
            let s = (ys[0] - ys[1]) * 0.5 * width;
            l[i] = (dl * (1.0 - mix) + (m + s) * mix) * out;
            r[i] = (dr * (1.0 - mix) + (m - s) * mix) * out;
        }
    }
}

// ------------------------------------------------------------ Wah-Wah ----

pub const WAH_PARAMS: &[P] = &[
    P::choice("Mode", &["Auto (Envelope)", "LFO", "Pedal"], 0),
    P::lin("Pedal", 0.0, 100.0, 50.0, "%"),
    P::exp("Low Freq", 150.0, 1200.0, 350.0, "Hz"),
    P::exp("High Freq", 800.0, 5000.0, 2200.0, "Hz"),
    P::lin("Resonance", 0.0, 100.0, 70.0, "%"),
    P::lin("Sensitivity", 0.0, 100.0, 60.0, "%"),
    P::exp("Attack", 1.0, 200.0, 8.0, "ms"),
    P::exp("Release", 10.0, 1000.0, 120.0, "ms"),
    P::exp("LFO Rate", 0.05, 12.0, 1.5, "Hz"),
    P::lin("Drive", 0.0, 24.0, 0.0, "dB"),
    P::lin("Mix", 0.0, 100.0, 100.0, "%"),
];

/// Classic wah: a resonant band-pass swept by the playing level, an LFO or a pedal.
pub struct Wah {
    p: Arc<ParamSet>,
    sr: f32,
    svf: [Svf; 2],
    env: f32,
    phase: f32,
    pos: Smooth,
}

impl Wah {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, svf: [Svf::default(); 2], env: 0.0, phase: 0.0, pos: Smooth::default() }
    }
}

impl Processor for Wah {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
        self.pos = Smooth::new(sr, 15.0);
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let mode = self.p.get(0) as usize;
        let pedal = self.p.get(1) / 100.0;
        let lo = self.p.get(2);
        let hi = self.p.get(3).max(lo * 1.2);
        let res = 0.55 + 0.43 * self.p.get(4) / 100.0;
        let sens = self.p.get(5) / 100.0;
        let att = (-1.0 / (self.p.get(6) * 0.001 * sr)).exp();
        let rel = (-1.0 / (self.p.get(7) * 0.001 * sr)).exp();
        let rate = self.p.get(8) / sr;
        let drive = db_to_gain(self.p.get(9));
        let mix = self.p.get(10) / 100.0;
        // a resonant peak gets louder as Q rises: keep the level steady
        let comp = 1.0 + 1.6 * self.p.get(4) / 100.0;
        for i in 0..l.len() {
            let (dl, dr) = (l[i], r[i]);
            let target = match mode {
                0 => {
                    let lvl = (dl.abs() + dr.abs()) * 0.5;
                    let c = if lvl > self.env { att } else { rel };
                    self.env = lvl + (self.env - lvl) * c;
                    (self.env * (2.0 + 30.0 * sens * sens)).min(1.0)
                }
                1 => {
                    self.phase = (self.phase + rate) % 1.0;
                    0.5 - 0.5 * (self.phase * 2.0 * PI).cos()
                }
                _ => pedal,
            };
            let pos = self.pos.next(target);
            let f = lo * (hi / lo).powf(pos);
            for (ch, (buf, dry)) in [(&mut *l, dl), (&mut *r, dr)].into_iter().enumerate() {
                self.svf[ch].set(sr, f, res);
                let x = if drive > 1.0 { soft_clip(dry * drive) / drive.sqrt() } else { dry };
                let o = self.svf[ch].process(x);
                // mostly band-pass with a little low end, like the real pedal
                let wet = (o.bp * 1.4 + o.lp * 0.25) / comp * 1.6;
                buf[i] = dry * (1.0 - mix) + wet * mix;
            }
        }
    }
}

// ------------------------------------------------------ Formant Filter ----

const VOWELS: &[&str] = &["A", "E", "I", "O", "U"];
/// First three formants (Hz) and their relative gains.
const VOWEL_FORMANTS: [[(f32, f32); 3]; 5] = [
    [(800.0, 1.0), (1150.0, 0.5), (2900.0, 0.25)],
    [(400.0, 1.0), (1700.0, 0.4), (2600.0, 0.25)],
    [(300.0, 1.0), (2200.0, 0.3), (3000.0, 0.2)],
    [(450.0, 1.0), (800.0, 0.55), (2830.0, 0.15)],
    [(325.0, 1.0), (700.0, 0.35), (2530.0, 0.1)],
];

pub const FORMANT_PARAMS: &[P] = &[
    P::choice("Vowel A", VOWELS, 0),
    P::choice("Vowel B", VOWELS, 3),
    P::lin("Morph", 0.0, 100.0, 0.0, "%"),
    P::exp("LFO Rate", 0.02, 10.0, 0.5, "Hz"),
    P::lin("LFO Depth", 0.0, 100.0, 0.0, "%"),
    P::lin("Shift", -12.0, 12.0, 0.0, "st"),
    P::lin("Resonance", 0.0, 100.0, 70.0, "%"),
    P::lin("Mix", 0.0, 100.0, 100.0, "%"),
    P::lin("Output", -24.0, 12.0, 0.0, "dB"),
];

/// Talking filter: three band-passes on vowel formants, morphing between two vowels.
pub struct Formant {
    p: Arc<ParamSet>,
    sr: f32,
    bands: [[Svf; 3]; 2],
    phase: f32,
    morph: Smooth,
}

impl Formant {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, bands: [[Svf::default(); 3]; 2], phase: 0.0, morph: Smooth::default() }
    }
}

impl Processor for Formant {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
        self.morph = Smooth::new(sr, 20.0);
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let va = VOWEL_FORMANTS[(self.p.get(0) as usize).min(4)];
        let vb = VOWEL_FORMANTS[(self.p.get(1) as usize).min(4)];
        let morph = self.p.get(2) / 100.0;
        let rate = self.p.get(3) / sr;
        let depth = self.p.get(4) / 100.0;
        let shift = 2f32.powf(self.p.get(5) / 12.0);
        let res = 0.6 + 0.37 * self.p.get(6) / 100.0;
        let mix = self.p.get(7) / 100.0;
        let out = db_to_gain(self.p.get(8));
        for i in 0..l.len() {
            self.phase = (self.phase + rate) % 1.0;
            let lfo = 0.5 - 0.5 * (self.phase * 2.0 * PI).cos();
            let m = self.morph.next((morph + depth * lfo).clamp(0.0, 1.0));
            for (ch, buf) in [&mut *l, &mut *r].into_iter().enumerate() {
                let x = buf[i];
                let mut wet = 0.0;
                for k in 0..3 {
                    let f = (va[k].0 * (vb[k].0 / va[k].0).powf(m)) * shift;
                    let g = va[k].1 + (vb[k].1 - va[k].1) * m;
                    self.bands[ch][k].set(sr, f, res);
                    wet += self.bands[ch][k].process(x).bp * g;
                }
                buf[i] = (x * (1.0 - mix) + wet * 2.2 * mix) * out;
            }
        }
    }
}

// ------------------------------------------------------- Ladder Filter ----

pub const LADDER_PARAMS: &[P] = &[
    P::choice("Mode", &["Low Pass 24", "Low Pass 12", "Band Pass", "High Pass"], 0),
    P::exp("Cutoff", 30.0, 18000.0, 1500.0, "Hz"),
    P::lin("Resonance", 0.0, 100.0, 30.0, "%"),
    P::lin("Drive", 0.0, 24.0, 6.0, "dB"),
    P::exp("LFO Rate", 0.01, 20.0, 0.5, "Hz"),
    P::lin("LFO Depth", 0.0, 100.0, 0.0, "%"),
    P::lin("Mix", 0.0, 100.0, 100.0, "%"),
    P::lin("Output", -24.0, 12.0, 0.0, "dB"),
];

/// Warm 4-pole transistor-ladder style filter (tanh stages, resonance feedback).
pub struct Ladder {
    p: Arc<ParamSet>,
    sr: f32,
    s: [[f32; 4]; 2],
    phase: f32,
    cutoff: Smooth,
}

impl Ladder {
    pub fn new(p: Arc<ParamSet>) -> Self {
        Self { p, sr: 48000.0, s: [[0.0; 4]; 2], phase: 0.0, cutoff: Smooth::default() }
    }
}

impl Processor for Ladder {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
        self.cutoff = Smooth::new(sr, 20.0);
        self.cutoff.value = 1500.0;
    }
    fn process(&mut self, _: &ProcessCtx, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let mode = self.p.get(0) as usize;
        let base = self.p.get(1);
        let k = 3.9 * self.p.get(2) / 100.0;
        let drive = db_to_gain(self.p.get(3));
        let rate = self.p.get(4) / sr;
        let depth = self.p.get(5) / 100.0;
        let mix = self.p.get(6) / 100.0;
        let out = db_to_gain(self.p.get(7));
        for i in 0..l.len() {
            self.phase = (self.phase + rate) % 1.0;
            let lfo = (self.phase * 2.0 * PI).sin();
            let fc = self.cutoff.next((base * 2f32.powf(lfo * depth * 3.0)).clamp(20.0, sr * 0.42));
            // one-pole coefficient with frequency warping
            let g = 1.0 - (-2.0 * PI * fc / sr).exp();
            for (ch, buf) in [&mut *l, &mut *r].into_iter().enumerate() {
                let x = buf[i];
                let st = &mut self.s[ch];
                // passband gain compensation keeps the level up as resonance rises
                let input = (x * drive * (1.0 + 0.5 * k) - k * st[3]).tanh();
                st[0] += g * (input - st[0]);
                st[1] += g * (st[0].tanh() - st[1]);
                st[2] += g * (st[1].tanh() - st[2]);
                st[3] += g * (st[2].tanh() - st[3]);
                let y = match mode {
                    0 => st[3],
                    1 => st[1],
                    2 => (st[1] - st[3]) * 2.0,
                    _ => input - st[3],
                } / drive.sqrt();
                buf[i] = (x * (1.0 - mix) + y * mix) * out;
            }
        }
    }
}
