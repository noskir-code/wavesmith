//! DSP building blocks and the registry of built-in devices.

pub mod acoustic;
pub mod drums;
pub mod percussion;
pub mod fx;
pub mod instruments;
pub mod poly;
pub mod sampler;
pub mod waveguide;
pub mod synth;

use std::f32::consts::PI;
use std::sync::Arc;

use crate::device::{BuiltinControl, Device, ParamSet};

/// Information about a built-in device for the browser.
#[derive(Clone, Copy, Debug)]
pub struct BuiltinInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub instrument: bool,
    /// Browser / submenu category.
    pub category: &'static str,
}

/// Category order of built-in instruments in menus.
pub const INSTRUMENT_CATEGORIES: &[&str] = &[
    "Synths",
    "Pads & Atmospheres",
    "Pianos & Keys",
    "Guitars & Plucked",
    "Bass",
    "Strings",
    "Brass",
    "Woodwinds",
    "Mallets",
    "Drums",
    "Samplers",
];
/// Category order of built-in effects in menus.
pub const EFFECT_CATEGORIES: &[&str] = &["Dynamics", "EQ & Filter", "Reverb & Delay", "Modulation", "Distortion", "Utility"];

pub const BUILTINS: &[BuiltinInfo] = &[
    BuiltinInfo { id: "synth", name: "Smith Synth", instrument: true, category: "Synths" },
    BuiltinInfo { id: "trios", name: "Tri-Osc", instrument: true, category: "Synths" },
    BuiltinInfo { id: "ekeys", name: "E-Keys", instrument: true, category: "Pianos & Keys" },
    BuiltinInfo { id: "bassbox", name: "Bass Box", instrument: true, category: "Bass" },
    BuiltinInfo { id: "fmop", name: "FM Operator", instrument: true, category: "Synths" },
    BuiltinInfo { id: "organ", name: "Drawbar Organ", instrument: true, category: "Pianos & Keys" },
    BuiltinInfo { id: "superpad", name: "Super Pad", instrument: true, category: "Pads & Atmospheres" },
    BuiltinInfo { id: "pluck", name: "Pluck", instrument: true, category: "Guitars & Plucked" },
    BuiltinInfo { id: "atmos", name: "Atmos", instrument: true, category: "Pads & Atmospheres" },
    BuiltinInfo { id: "grandpiano", name: "Grand Piano", instrument: true, category: "Pianos & Keys" },
    BuiltinInfo { id: "uprightpiano", name: "Upright Piano", instrument: true, category: "Pianos & Keys" },
    BuiltinInfo { id: "acgtr", name: "Acoustic Guitar", instrument: true, category: "Guitars & Plucked" },
    BuiltinInfo { id: "elgtr", name: "Electric Guitar", instrument: true, category: "Guitars & Plucked" },
    BuiltinInfo { id: "bassgtr", name: "Bass Guitar", instrument: true, category: "Bass" },
    BuiltinInfo { id: "violin", name: "Violin", instrument: true, category: "Strings" },
    BuiltinInfo { id: "cello", name: "Cello", instrument: true, category: "Strings" },
    BuiltinInfo { id: "strings", name: "String Section", instrument: true, category: "Strings" },
    BuiltinInfo { id: "trumpet", name: "Trumpet", instrument: true, category: "Brass" },
    BuiltinInfo { id: "trombone", name: "Trombone", instrument: true, category: "Brass" },
    BuiltinInfo { id: "brass", name: "Brass Section", instrument: true, category: "Brass" },
    BuiltinInfo { id: "clarinet", name: "Clarinet", instrument: true, category: "Woodwinds" },
    BuiltinInfo { id: "flute", name: "Flute", instrument: true, category: "Woodwinds" },
    BuiltinInfo { id: "woodwinds", name: "Woodwind Section", instrument: true, category: "Woodwinds" },
    BuiltinInfo { id: "xylophone", name: "Xylophone", instrument: true, category: "Mallets" },
    BuiltinInfo { id: "drums", name: "Drum Machine", instrument: true, category: "Drums" },
    BuiltinInfo { id: "worldperc", name: "World Percussion", instrument: true, category: "Drums" },
    BuiltinInfo { id: "orchperc", name: "Orchestral Percussion", instrument: true, category: "Drums" },
    BuiltinInfo { id: "ethnicperc", name: "Ethnic Drums", instrument: true, category: "Drums" },
    BuiltinInfo { id: "sampler", name: "Sampler", instrument: true, category: "Samplers" },
    BuiltinInfo { id: "eq", name: "Parametric EQ", instrument: false, category: "EQ & Filter" },
    BuiltinInfo { id: "comp", name: "Compressor", instrument: false, category: "Dynamics" },
    BuiltinInfo { id: "limiter", name: "Limiter", instrument: false, category: "Dynamics" },
    BuiltinInfo { id: "gate", name: "Noise Gate", instrument: false, category: "Dynamics" },
    BuiltinInfo { id: "reverb", name: "Reverb", instrument: false, category: "Reverb & Delay" },
    BuiltinInfo { id: "delay", name: "Delay", instrument: false, category: "Reverb & Delay" },
    BuiltinInfo { id: "chorus", name: "Chorus", instrument: false, category: "Modulation" },
    BuiltinInfo { id: "phaser", name: "Phaser", instrument: false, category: "Modulation" },
    BuiltinInfo { id: "dist", name: "Distortion", instrument: false, category: "Distortion" },
    BuiltinInfo { id: "filter", name: "Filter", instrument: false, category: "EQ & Filter" },
    BuiltinInfo { id: "crusher", name: "Bitcrusher", instrument: false, category: "Distortion" },
    BuiltinInfo { id: "lofi", name: "Lo-Fi", instrument: false, category: "EQ & Filter" },
    BuiltinInfo { id: "wah", name: "Wah-Wah", instrument: false, category: "EQ & Filter" },
    BuiltinInfo { id: "formant", name: "Formant Filter", instrument: false, category: "EQ & Filter" },
    BuiltinInfo { id: "ladder", name: "Ladder Filter", instrument: false, category: "EQ & Filter" },
    BuiltinInfo { id: "utility", name: "Gain / Pan", instrument: false, category: "Utility" },
];

pub fn builtin_info(id: &str) -> Option<&'static BuiltinInfo> {
    BUILTINS.iter().find(|b| b.id == id)
}

/// Instantiates a built-in device by id.
pub fn create_builtin(id: &str) -> Option<Device> {
    let info = builtin_info(id)?;
    let (processor, params, extra): (Box<dyn crate::device::Processor>, Arc<ParamSet>, Option<Arc<dyn std::any::Any + Send + Sync>>) =
        match id {
            "synth" => {
                let p = ParamSet::new(synth::PARAMS);
                (Box::new(synth::Synth::new(p.clone())), p, None)
            }
            "drums" => {
                let p = ParamSet::new(drums::PARAMS);
                (Box::new(drums::Drums::new(p.clone())), p, None)
            }
            "sampler" => {
                let p = ParamSet::new(sampler::PARAMS);
                let slot = Arc::new(sampler::SampleSlot::default());
                (Box::new(sampler::Sampler::new(p.clone(), slot.clone())), p, Some(slot as _))
            }
            other => {
                let (proc, p) = instruments::create(other).or_else(|| acoustic::create(other)).or_else(|| percussion::create(other)).or_else(|| fx::create(other))?;
                (proc, p, None)
            }
        };
    Some(Device {
        processor,
        control: Arc::new(BuiltinControl { name: info.name.to_string(), instrument: info.instrument, params, extra }),
    })
}

// ---------------------------------------------------------------------------
// Building blocks
// ---------------------------------------------------------------------------

/// One-pole parameter smoother.
#[derive(Clone, Copy, Default)]
pub struct Smooth {
    pub value: f32,
    coef: f32,
}

impl Smooth {
    pub fn new(sr: f32, ms: f32) -> Self {
        Self { value: 0.0, coef: (-1.0 / (sr * ms * 0.001)).exp() }
    }
    #[inline]
    pub fn next(&mut self, target: f32) -> f32 {
        self.value = target + (self.value - target) * self.coef;
        self.value
    }
}

/// Biquad filter (RBJ cookbook), transposed direct form II.
#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

#[derive(Clone, Copy, PartialEq)]
#[allow(dead_code)]
pub enum BiquadKind {
    LowPass,
    HighPass,
    BandPass,
    Peak,
    LowShelf,
    HighShelf,
    Notch,
}

#[allow(dead_code)]
impl Biquad {
    pub fn set(&mut self, kind: BiquadKind, sr: f32, freq: f32, q: f32, gain_db: f32) {
        let freq = freq.clamp(10.0, sr * 0.49);
        let w0 = 2.0 * PI * freq / sr;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q.max(0.05));
        let a = 10f32.powf(gain_db / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            BiquadKind::LowPass => ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            BiquadKind::HighPass => ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            BiquadKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            BiquadKind::Notch => (1.0, -2.0 * cos, 1.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            BiquadKind::Peak => (1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a),
            BiquadKind::LowShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos + s),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - s),
                    (a + 1.0) + (a - 1.0) * cos + s,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - s,
                )
            }
            BiquadKind::HighShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos + s),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - s),
                    (a + 1.0) - (a - 1.0) * cos + s,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - s,
                )
            }
        };
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// Topology-preserving-transform state variable filter (Zavalishin).
#[derive(Clone, Copy, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
    g: f32,
    k: f32,
}

pub struct SvfOut {
    pub lp: f32,
    pub bp: f32,
    pub hp: f32,
}

impl Svf {
    #[inline]
    pub fn set(&mut self, sr: f32, cutoff: f32, resonance: f32) {
        let c = cutoff.clamp(20.0, sr * 0.45);
        self.g = (PI * c / sr).tan();
        // resonance 0..1 -> k 2..0.05
        self.k = 2.0 - 1.95 * resonance.clamp(0.0, 1.0);
    }
    #[inline]
    pub fn process(&mut self, x: f32) -> SvfOut {
        let a1 = 1.0 / (1.0 + self.g * (self.g + self.k));
        let a2 = self.g * a1;
        let a3 = self.g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        SvfOut { lp: v2, bp: v1, hp: x - self.k * v1 - v2 }
    }
    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wave {
    Saw,
    Square,
    Triangle,
    Sine,
    Noise,
}

impl Wave {
    pub fn from_index(i: usize) -> Self {
        match i {
            0 => Wave::Saw,
            1 => Wave::Square,
            2 => Wave::Triangle,
            3 => Wave::Sine,
            _ => Wave::Noise,
        }
    }
}

#[inline]
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let t = t / dt;
        t + t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

/// Band-limited (PolyBLEP) oscillator.
#[derive(Clone, Copy)]
pub struct Osc {
    pub phase: f32,
    tri: f32,
    rng: u32,
}

impl Default for Osc {
    fn default() -> Self {
        Self { phase: 0.0, tri: 0.0, rng: 0x1234_5678 }
    }
}

impl Osc {
    #[inline]
    pub fn next(&mut self, wave: Wave, dt: f32) -> f32 {
        let t = self.phase;
        let out = match wave {
            Wave::Saw => 2.0 * t - 1.0 - poly_blep(t, dt),
            Wave::Square => {
                let mut v = if t < 0.5 { 1.0 } else { -1.0 };
                v += poly_blep(t, dt);
                v -= poly_blep((t + 0.5) % 1.0, dt);
                v
            }
            Wave::Triangle => {
                let mut sq = if t < 0.5 { 1.0 } else { -1.0 };
                sq += poly_blep(t, dt);
                sq -= poly_blep((t + 0.5) % 1.0, dt);
                self.tri = dt * 4.0 * sq + (1.0 - dt * 0.5) * self.tri;
                self.tri
            }
            Wave::Sine => (t * 2.0 * PI).sin(),
            Wave::Noise => {
                self.rng ^= self.rng << 13;
                self.rng ^= self.rng >> 17;
                self.rng ^= self.rng << 5;
                (self.rng as f32 / u32::MAX as f32) * 2.0 - 1.0
            }
        };
        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        out
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// Linear-attack / exponential-decay ADSR envelope.
#[derive(Clone, Copy)]
pub struct Adsr {
    stage: Stage,
    pub level: f32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
}

impl Default for Adsr {
    fn default() -> Self {
        Self { stage: Stage::Idle, level: 0.0, attack: 0.01, decay: 0.01, sustain: 1.0, release: 0.01 }
    }
}

impl Adsr {
    /// Times in seconds.
    pub fn set(&mut self, sr: f32, a: f32, d: f32, s: f32, r: f32) {
        self.attack = 1.0 / (a.max(0.0005) * sr);
        self.decay = 1.0 - (-4.6 / (d.max(0.001) * sr)).exp();
        self.sustain = s.clamp(0.0, 1.0);
        self.release = 1.0 - (-4.6 / (r.max(0.001) * sr)).exp();
    }
    pub fn gate_on(&mut self) {
        self.stage = Stage::Attack;
    }
    pub fn gate_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }
    pub fn kill(&mut self) {
        self.stage = Stage::Idle;
        self.level = 0.0;
    }
    pub fn active(&self) -> bool {
        self.stage != Stage::Idle
    }
    pub fn releasing(&self) -> bool {
        self.stage == Stage::Release
    }
    #[inline]
    pub fn next(&mut self) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.level += self.attack;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.level += (self.sustain - self.level) * self.decay;
                if (self.level - self.sustain).abs() < 0.0005 {
                    self.level = self.sustain;
                    self.stage = Stage::Sustain;
                }
            }
            Stage::Sustain => self.level = self.sustain,
            Stage::Release => {
                self.level -= self.level * self.release;
                if self.level < 0.0002 {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.level
    }
}

/// Simple circular delay line with fractional read.
#[derive(Clone, Default)]
pub struct DelayLine {
    buf: Vec<f32>,
    pos: usize,
}

#[allow(dead_code)]
impl DelayLine {
    pub fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(4)], pos: 0 }
    }
    pub fn len(&self) -> usize {
        self.buf.len()
    }
    #[inline]
    pub fn write(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos += 1;
        if self.pos >= self.buf.len() {
            self.pos = 0;
        }
    }
    /// Read `delay` samples behind the last written sample (linear interpolation).
    #[inline]
    pub fn read(&self, delay: f32) -> f32 {
        let len = self.buf.len();
        let d = delay.clamp(1.0, (len - 2) as f32);
        let rp = self.pos as f32 - d;
        let rp = if rp < 0.0 { rp + len as f32 } else { rp };
        let i = rp as usize;
        let f = rp - i as f32;
        let a = self.buf[i % len];
        let b = self.buf[(i + 1) % len];
        a + (b - a) * f
    }
    pub fn clear(&mut self) {
        self.buf.iter_mut().for_each(|x| *x = 0.0);
    }
}

#[inline]
pub fn midi_to_freq(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

/// Fast tanh-like soft clipper.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Equal-power pan law. `pan` in -1..1.
#[inline]
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * PI;
    (a.cos() * std::f32::consts::SQRT_2, a.sin() * std::f32::consts::SQRT_2)
}
