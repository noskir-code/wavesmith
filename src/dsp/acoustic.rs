//! Modeled acoustic instruments: pianos, guitars, bass, bowed strings,
//! brass and woodwinds, mallets, and an evolving atmospheric instrument.
//!
//! No samples are used: every instrument is synthesized from a physical or
//! spectral model of how the real instrument produces sound (modal piano
//! strings, Karplus–Strong waveguides with body resonances, bowed-string
//! Helmholtz motion with body formants, dynamics-dependent brass spectra,
//! modal mallet bars). They aim for realistic behaviour rather than
//! sample-library fidelity.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use super::poly::{Poly, Voice, glide_coef};
use super::waveguide::{AirJet, BowedString, Human, ModalBody, ReedBore, Sympathetic};
use super::{Adsr, Biquad, BiquadKind, DelayLine, Osc, Svf, Wave, midi_to_freq, pan_gains, soft_clip};
use crate::device::{BuiltinParam as P, ParamSet, Processor, db_to_gain};

/// Creates a modeled acoustic instrument by id.
pub fn create(id: &str) -> Option<(Box<dyn Processor>, Arc<ParamSet>)> {
    macro_rules! mk {
        ($voice:ty, $params:expr) => {{
            let p = ParamSet::new($params);
            Some((Box::new(Poly::<$voice>::new(p.clone())) as Box<dyn Processor>, p))
        }};
    }
    match id {
        "grandpiano" => mk!(PianoVoice, GRAND_PIANO_PARAMS),
        "uprightpiano" => mk!(PianoVoice, UPRIGHT_PIANO_PARAMS),
        "acgtr" => mk!(StringVoice<0>, ACOUSTIC_GUITAR_PARAMS),
        "elgtr" => mk!(StringVoice<1>, ELECTRIC_GUITAR_PARAMS),
        "bassgtr" => mk!(StringVoice<2>, BASS_GUITAR_PARAMS),
        "violin" => mk!(BowedVoice<0>, VIOLIN_PARAMS),
        "cello" => mk!(BowedVoice<1>, CELLO_PARAMS),
        "strings" => mk!(BowedVoice<2>, STRING_SECTION_PARAMS),
        "trumpet" => mk!(WindVoice<0>, TRUMPET_PARAMS),
        "trombone" => mk!(WindVoice<1>, TROMBONE_PARAMS),
        "clarinet" => mk!(WindVoice<2>, CLARINET_PARAMS),
        "flute" => mk!(WindVoice<3>, FLUTE_PARAMS),
        "woodwinds" => mk!(WindVoice<4>, WOODWIND_SECTION_PARAMS),
        "brass" => mk!(WindVoice<5>, BRASS_SECTION_PARAMS),
        "xylophone" => mk!(MalletVoice, XYLOPHONE_PARAMS),
        "atmos" => mk!(AtmosVoice, ATMOS_PARAMS),
        _ => None,
    }
}

// =============================================================================
// Shared helpers
// =============================================================================

/// Reads a parameter by name (plain value), or `fallback` if absent.
fn pv(p: &ParamSet, name: &str, fallback: f32) -> f32 {
    p.defs.iter().position(|d| d.name == name).map(|i| p.get(i)).unwrap_or(fallback)
}

#[inline]
fn cents(c: f32) -> f32 {
    2f32.powf(c / 1200.0)
}

#[derive(Clone, Copy)]
struct Noise(u32);

impl Default for Noise {
    fn default() -> Self {
        Self(0x6A09_E667)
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
    fn unit(&mut self) -> f32 {
        self.next() * 0.5 + 0.5
    }
}

/// Recursive (rotating phasor) sine oscillator: one complex multiply per sample.
#[derive(Clone, Copy, Default)]
struct Rot {
    c: f32,
    s: f32,
    cw: f32,
    sw: f32,
}

impl Rot {
    fn set(&mut self, freq: f32, sr: f32, phase: f32) {
        let (sw, cw) = (TAU * freq / sr).sin_cos();
        self.cw = cw;
        self.sw = sw;
        self.c = phase.cos();
        self.s = phase.sin();
    }
    #[inline]
    fn next(&mut self) -> f32 {
        let c = self.c * self.cw - self.s * self.sw;
        self.s = self.c * self.sw + self.s * self.cw;
        self.c = c;
        self.s
    }
    fn renorm(&mut self) {
        let m = (self.c * self.c + self.s * self.s).sqrt();
        if m > 1e-9 {
            self.c /= m;
            self.s /= m;
        }
    }
}

/// Small stereo feedback-delay-network reverb (room → hall).
pub struct Room {
    lines: [DelayLine; 4],
    lp: [f32; 4],
}

impl Default for Room {
    fn default() -> Self {
        Self { lines: std::array::from_fn(|_| DelayLine::new(8192)), lp: [0.0; 4] }
    }
}

impl Room {
    const BASE: [f32; 4] = [1031.0, 1327.0, 1523.0, 1801.0];

    /// `size` and `damp` in 0..1; `mix` 0..1.
    pub(crate) fn process(&mut self, l: f32, r: f32, sr: f32, size: f32, damp: f32, mix: f32) -> (f32, f32) {
        if mix <= 0.001 {
            return (l, r);
        }
        let scale = (0.45 + size * 1.0) * sr / 44100.0;
        let g = 0.5 + 0.42 * size.clamp(0.0, 1.0);
        let d = 0.15 + damp.clamp(0.0, 1.0) * 0.7;
        let mut o = [0.0f32; 4];
        for i in 0..4 {
            let x = self.lines[i].read((Self::BASE[i] * scale).min(8000.0));
            self.lp[i] = x * (1.0 - d) + self.lp[i] * d;
            o[i] = self.lp[i];
        }
        let h = [
            (o[0] + o[1] + o[2] + o[3]) * 0.5,
            (o[0] - o[1] + o[2] - o[3]) * 0.5,
            (o[0] + o[1] - o[2] - o[3]) * 0.5,
            (o[0] - o[1] - o[2] + o[3]) * 0.5,
        ];
        let input = [l, r, l, r];
        for i in 0..4 {
            self.lines[i].write(input[i] * 0.35 + h[i] * g);
        }
        let wl = (o[0] + o[2]) * 0.6;
        let wr = (o[1] + o[3]) * 0.6;
        (l * (1.0 - mix * 0.4) + wl * mix, r * (1.0 - mix * 0.4) + wr * mix)
    }
}

fn biquad(kind: BiquadKind, sr: f32, f: f32, q: f32, db: f32) -> Biquad {
    let mut b = Biquad::default();
    b.set(kind, sr, f, q, db);
    b
}

const VOLUME_P: P = P::lin("Volume", -48.0, 6.0, -6.0, "dB");
const VELOCITY_P: P = P::lin("Velocity", 0.0, 100.0, 75.0, "%");
const WIDTH_P: P = P::lin("Stereo Width", 0.0, 100.0, 70.0, "%");

// =============================================================================
// Pianos — modal synthesis
// =============================================================================

macro_rules! piano_params {
    ($model:expr, $hard:expr, $bright:expr, $decay:expr, $detune:expr, $hammer:expr, $room:expr, $width:expr) => {
        &[
            P::choice("Model", &["Grand", "Upright"], $model),
            P::lin("Hammer Hardness", 0.0, 100.0, $hard, "%"),
            P::lin("Brightness", 0.0, 100.0, $bright, "%"),
            P::lin("Decay", 25.0, 200.0, $decay, "%"),
            P::lin("Unison Detune", 0.0, 10.0, $detune, "ct"),
            P::lin("Hammer Noise", 0.0, 100.0, $hammer, "%"),
            P::exp("Damper Release", 0.05, 2.0, 0.15, "s"),
            P::lin("Room", 0.0, 100.0, $room, "%"),
            P::lin("Stereo Width", 0.0, 100.0, $width, "%"),
            VELOCITY_P,
            P::lin("Tune", -100.0, 100.0, 0.0, "ct"),
            VOLUME_P,
            P::lin("Sympathetic", 0.0, 100.0, 35.0, "%"),
            P::lin("Mechanical Noise", 0.0, 100.0, 30.0, "%"),
        ]
    };
}

pub const GRAND_PIANO_PARAMS: &[P] = piano_params!(0, 50.0, 55.0, 100.0, 1.2, 25.0, 25.0, 80.0);
pub const UPRIGHT_PIANO_PARAMS: &[P] = piano_params!(1, 62.0, 60.0, 70.0, 3.0, 45.0, 15.0, 45.0);

pub struct PianoParams {
    upright: bool,
    hard: f32,
    bright: f32,
    decay: f32,
    detune: f32,
    hammer: f32,
    release: f32,
    room: f32,
    width: f32,
    vsens: f32,
    tune: f32,
    vol: f32,
    sympathetic: f32,
    mech: f32,
}

const PK: usize = 48;

pub struct PianoVoice {
    active: bool,
    released: bool,
    count: usize,
    osc: [Rot; PK],
    amp: [f32; PK],
    e1: [f32; PK],
    e2: [f32; PK],
    d1: [f32; PK],
    d2: [f32; PK],
    prompt: f32,
    dampable: bool,
    damp: f32,
    hammer: f32,
    hammer_coef: f32,
    hbp: Biquad,
    noise: Noise,
    pan: (f32, f32),
    gain: f32,
    thump: f32,
    thump_coef: f32,
    thump_lp: f32,
}

impl Default for PianoVoice {
    fn default() -> Self {
        Self {
            active: false,
            released: false,
            count: 0,
            osc: [Rot::default(); PK],
            amp: [0.0; PK],
            e1: [0.0; PK],
            e2: [0.0; PK],
            d1: [0.0; PK],
            d2: [0.0; PK],
            prompt: 0.55,
            dampable: true,
            damp: 1.0,
            hammer: 0.0,
            hammer_coef: 0.0,
            hbp: Biquad::default(),
            noise: Noise::default(),
            pan: (1.0, 1.0),
            gain: 1.0,
            thump: 0.0,
            thump_coef: 0.0,
            thump_lp: 0.0,
        }
    }
}

pub struct RoomPost {
    room: Room,
    board: [ModalBody; 2],
    symp: Sympathetic,
    init: bool,
}

impl Default for RoomPost {
    fn default() -> Self {
        Self { room: Room::default(), board: [ModalBody::default(), ModalBody::default()], symp: Sympathetic::default(), init: false }
    }
}

/// One string per pitch class spread over three octaves: resonates in every key.
const PIANO_SYMPATHETIC: [u8; 12] = [36, 49, 62, 51, 40, 53, 42, 55, 44, 57, 46, 59];

impl Voice for PianoVoice {
    type Params = PianoParams;
    type Post = RoomPost;

    fn read_params(p: &ParamSet, _sr: f32) -> PianoParams {
        PianoParams {
            upright: pv(p, "Model", 0.0) as usize == 1,
            hard: pv(p, "Hammer Hardness", 50.0) / 100.0,
            bright: pv(p, "Brightness", 55.0) / 100.0,
            decay: pv(p, "Decay", 100.0) / 100.0,
            detune: pv(p, "Unison Detune", 1.2),
            hammer: pv(p, "Hammer Noise", 25.0) / 100.0,
            release: pv(p, "Damper Release", 0.15),
            room: pv(p, "Room", 20.0) / 100.0,
            width: pv(p, "Stereo Width", 70.0) / 100.0,
            vsens: pv(p, "Velocity", 75.0) / 100.0,
            tune: pv(p, "Tune", 0.0),
            vol: db_to_gain(pv(p, "Volume", -6.0)),
            sympathetic: pv(p, "Sympathetic", 35.0) / 100.0,
            mech: pv(p, "Mechanical Noise", 30.0) / 100.0,
        }
    }

    fn note_on(&mut self, p: &PianoParams, sr: f32, note: u8, vel: f32, _legato: bool) {
        let n = note as f32;
        let f0 = midi_to_freq(n + p.tune / 100.0);
        // string inharmonicity grows towards the treble; uprights have shorter, stiffer strings
        let b = 0.00012 * 2f32.powf((n - 21.0) / 22.0) * if p.upright { 1.4 } else { 1.0 };
        let hard = p.hard * (0.35 + 0.65 * vel);
        let slope = 2.5 - 1.5 * hard;
        let fc = 700.0 + p.bright * 6000.0 + vel * 4500.0;
        let strike = if p.upright { 1.0 / 7.2 } else { 1.0 / 8.5 };
        let tau = (26.0 * 2f32.powf(-(n - 21.0) / 20.0) * p.decay * if p.upright { 0.8 } else { 1.0 }).clamp(0.4, 30.0);
        self.noise = Noise(0x9E37_79B9 ^ (note as u32).wrapping_mul(2_654_435_761) ^ (vel * 4093.0) as u32);
        let mut k = 0;
        let mut sum = 0.0;
        for h in 1..=26 {
            if k >= PK - 1 {
                break;
            }
            let hf = h as f32;
            let fh = hf * f0 * (1.0 + b * hf * hf).sqrt();
            if fh > 0.45 * sr {
                break;
            }
            let a = hf.powf(-slope) * (0.25 + 0.75 * (PI * hf * strike).sin().abs()) / (1.0 + (fh / fc).powi(2));
            let tau_h = tau / (1.0 + fh / 1500.0);
            let d1 = (-1.0 / (tau_h * 0.12 * sr)).exp();
            let d2 = (-1.0 / (tau_h * sr)).exp();
            // two (bass) or three strings per note, each slightly mistuned: beating & chorus
            let strings = if note < 34 { 1 } else if note < 48 { 2 } else { 3 };
            let multi = h <= 10 && p.detune > 0.0 && k + strings < PK;
            let parts: &[(f32, f32)] = match (multi, strings) {
                (true, 3) => &[(-1.0, 0.34), (0.0, 0.33), (1.0, 0.33)],
                (true, 2) => &[(-0.5, 0.5), (0.5, 0.5)],
                _ => &[(0.0, 1.0)],
            };
            // every real string is a little different
            let var = 1.0 + self.noise.next() * 0.08;
            for &(dt, share) in parts {
                let jitter = self.noise.next() * 0.35;
                let f = fh * cents(dt * p.detune + jitter);
                self.osc[k].set(f, sr, hf * 1.3 + dt);
                self.amp[k] = a * share * var;
                self.e1[k] = 1.0;
                self.e2[k] = 1.0;
                self.d1[k] = d1;
                self.d2[k] = d2;
                k += 1;
            }
            sum += a;
        }
        self.count = k;
        let norm = 1.0 / sum.max(1e-6);
        for a in &mut self.amp[..k] {
            *a *= norm;
        }
        self.prompt = if p.upright { 0.7 } else { 0.55 };
        self.gain = (1.0 - p.vsens) + p.vsens * vel.powf(1.4);
        self.hammer = p.hammer * vel * 0.6;
        self.hammer_coef = (-1.0 / (0.006 * sr)).exp();
        self.hbp.set(BiquadKind::BandPass, sr, 1500.0 + 3500.0 * vel, 0.8, 0.0);
        // key hitting the key bed
        self.thump = 0.03 * p.mech * vel;
        self.thump_coef = (-1.0 / (0.025 * sr)).exp();
        // the top octave and a half has no dampers on real pianos
        self.dampable = note < 89;
        self.damp = (-1.0 / (p.release * sr)).exp();
        self.pan = pan_gains(((n - 64.0) / 40.0).clamp(-1.0, 1.0) * p.width);
        self.active = true;
        self.released = false;
    }
    fn note_off(&mut self, p: &PianoParams) {
        self.released = true;
        if self.dampable {
            // felt damper landing on the strings
            self.thump = 0.08 * p.mech * self.gain;
        }
    }
    fn is_active(&self) -> bool {
        self.active
    }
    fn kill(&mut self) {
        self.active = false;
    }
    fn update(&mut self, _p: &PianoParams, _sr: f32) {
        for o in &mut self.osc[..self.count] {
            o.renorm();
        }
        let lvl = self.e1[0].max(self.e2[0]);
        if lvl < 2e-5 && self.hammer < 1e-4 && self.thump < 1e-5 {
            self.active = false;
        }
    }
    fn render(&mut self, p: &PianoParams, _sr: f32, _bend: f32) -> (f32, f32) {
        let w = self.prompt;
        let damping = self.released && self.dampable;
        let mut s = 0.0;
        for k in 0..self.count {
            let o = self.osc[k].next();
            s += o * self.amp[k] * (w * self.e1[k] + (1.0 - w) * self.e2[k]);
            self.e1[k] *= self.d1[k];
            self.e2[k] *= self.d2[k];
            if damping {
                self.e1[k] *= self.damp;
                self.e2[k] *= self.damp;
            }
        }
        let h = self.hbp.process(self.noise.next()) * self.hammer;
        self.hammer *= self.hammer_coef;
        self.thump_lp = self.thump_lp * 0.98 + self.noise.next() * 0.02;
        let th = self.thump_lp * self.thump * 6.0;
        self.thump *= self.thump_coef;
        let out = (s * 0.5 + h * 0.7) * self.gain * p.vol + th * p.vol;
        (out * self.pan.0, out * self.pan.1)
    }
    fn post(st: &mut RoomPost, p: &PianoParams, sr: f32, l: f32, r: f32) -> (f32, f32) {
        if !st.init {
            st.init = true;
            // soundboard: dense low-Q resonances between ~90 Hz and 3 kHz
            let main: &[(f32, f32, f32)] = if p.upright {
                &[(110.0, 8.0, 0.8), (245.0, 9.0, 0.7), (480.0, 9.0, 0.6)]
            } else {
                &[(90.0, 8.0, 0.9), (200.0, 9.0, 0.8), (410.0, 9.0, 0.6)]
            };
            for (ch, b) in st.board.iter_mut().enumerate() {
                b.build(sr, main, 21, (100.0, 3200.0), 18.0, 0x51AB + ch as u32 * 0x2F9);
                b.set_mix(0.82, 0.3);
            }
            st.symp.tune(sr, &PIANO_SYMPATHETIC, 4.0);
        }
        // undamped strings ringing along, through the soundboard
        let sy = st.symp.process((l + r) * 0.5) * p.sympathetic;
        let (l, r) = (l + sy, r + sy);
        let l = st.board[0].process(l);
        let r = st.board[1].process(r);
        st.room.process(l, r, sr, 0.55, 0.45, p.room * 0.6)
    }
}

// =============================================================================
// Plucked strings — acoustic guitar (0), electric guitar (1), bass guitar (2)
// =============================================================================

pub const ACOUSTIC_GUITAR_PARAMS: &[P] = &[
    P::choice("Model", &["Nylon", "Steel", "12-String"], 1),
    P::lin("Pluck Hardness", 0.0, 100.0, 50.0, "%"),
    P::lin("Pick Position", 5.0, 50.0, 14.0, "%"),
    P::exp("Decay", 0.3, 12.0, 4.0, "s"),
    P::lin("Damping", 0.0, 100.0, 25.0, "%"),
    P::lin("Body", 0.0, 100.0, 70.0, "%"),
    P::lin("Room", 0.0, 100.0, 15.0, "%"),
    P::lin("Stereo Width", 0.0, 100.0, 60.0, "%"),
    VELOCITY_P,
    P::lin("Volume", -48.0, 6.0, -3.0, "dB"),
    P::lin("Sympathetic", 0.0, 100.0, 30.0, "%"),
    P::lin("String Noise", 0.0, 100.0, 35.0, "%"),
];

pub const ELECTRIC_GUITAR_PARAMS: &[P] = &[
    P::choice("Pickup", &["Neck", "Middle", "Bridge"], 0),
    P::choice("Amp", &["Clean", "Crunch", "Lead", "Metal"], 0),
    P::lin("Drive", 0.0, 100.0, 25.0, "%"),
    P::exp("Tone", 800.0, 9000.0, 4000.0, "Hz"),
    P::lin("Pluck Hardness", 0.0, 100.0, 55.0, "%"),
    P::lin("Pick Position", 5.0, 50.0, 12.0, "%"),
    P::exp("Decay", 0.3, 12.0, 5.0, "s"),
    P::lin("Damping", 0.0, 100.0, 15.0, "%"),
    P::lin("Room", 0.0, 100.0, 15.0, "%"),
    VELOCITY_P,
    P::lin("Volume", -48.0, 6.0, -6.0, "dB"),
    P::lin("Sympathetic", 0.0, 100.0, 12.0, "%"),
    P::lin("String Noise", 0.0, 100.0, 35.0, "%"),
    P::choice("Guitar", &["Single Coil", "Humbucker", "Hollow Body", "12-String"], 0),
    P::lin("Openness", 0.0, 100.0, 50.0, "%"),
    P::lin("Doubling", 0.0, 100.0, 0.0, "%"),
];

pub const BASS_GUITAR_PARAMS: &[P] = &[
    P::choice("Style", &["Finger", "Pick", "Slap", "Fretless"], 0),
    P::choice("Pickup", &["Neck", "Bridge"], 0),
    P::exp("Tone", 300.0, 6000.0, 1800.0, "Hz"),
    P::lin("Pluck Hardness", 0.0, 100.0, 45.0, "%"),
    P::exp("Decay", 0.3, 12.0, 4.5, "s"),
    P::lin("Damping", 0.0, 100.0, 35.0, "%"),
    P::lin("Drive", 0.0, 100.0, 10.0, "%"),
    P::lin("Room", 0.0, 100.0, 0.0, "%"),
    VELOCITY_P,
    P::lin("Volume", -48.0, 12.0, 0.0, "dB"),
    P::lin("Sympathetic", 0.0, 100.0, 20.0, "%"),
    P::lin("String Noise", 0.0, 100.0, 35.0, "%"),
];

pub struct StringParams {
    kind: u8,
    model: usize,
    hard: f32,
    pick: f32,
    decay: f32,
    damping: f32,
    body: f32,
    pickup: usize,
    amp: usize,
    drive: f32,
    tone: f32,
    room: f32,
    width: f32,
    vsens: f32,
    vol: f32,
    sympathetic: f32,
    string_noise: f32,
    guitar: usize,
    openness: f32,
    doubling: f32,
}

const KS_LEN: usize = 8192;

pub struct StringVoice<const K: u8> {
    active: bool,
    released: bool,
    lines: [DelayLine; 2],
    lp: [f32; 2],
    period: [f32; 2],
    gain: [f32; 2],
    level2: f32,
    excite: Vec<f32>,
    pos: usize,
    vel: f32,
    freq: f32,
    energy: f32,
    pickup_tap: f32,
    pickup_tap2: f32,
    pan: (f32, f32),
    noise: Noise,
    rel: f32,
    rel_coef: f32,
    rel_bp: Biquad,
    squeak: f32,
    squeak_f: f32,
    squeak_svf: Svf,
    scrape: f32,
    scrape_hp: Biquad,
    t: f32,
}

impl<const K: u8> Default for StringVoice<K> {
    fn default() -> Self {
        Self {
            active: false,
            released: false,
            lines: [DelayLine::new(KS_LEN), DelayLine::new(KS_LEN)],
            lp: [0.0; 2],
            period: [100.0; 2],
            gain: [0.99; 2],
            level2: 0.0,
            excite: Vec::with_capacity(KS_LEN),
            pos: 0,
            vel: 1.0,
            freq: 110.0,
            energy: 0.0,
            pickup_tap: 0.0,
            pickup_tap2: 0.0,
            pan: (1.0, 1.0),
            noise: Noise::default(),
            rel: 0.0,
            rel_coef: 0.0,
            rel_bp: Biquad::default(),
            squeak: 0.0,
            squeak_f: 3000.0,
            squeak_svf: Svf::default(),
            scrape: 0.0,
            scrape_hp: Biquad::default(),
            t: 0.0,
        }
    }
}

pub struct StringPost {
    symp: Sympathetic,
    body: [ModalBody; 2],
    cab: [[Biquad; 4]; 2],
    tone: [Biquad; 2],
    tight: [Biquad; 2],
    last: (u8, f32, usize, usize, f32),
    dbl: Vec<f32>,
    dbl_pos: usize,
    dbl_lfo: f32,
    dbl_lp: [f32; 2],
    room: Room,
}

impl Default for StringPost {
    fn default() -> Self {
        Self {
            symp: Sympathetic::default(),
            body: [ModalBody::default(), ModalBody::default()],
            cab: Default::default(),
            tone: Default::default(),
            tight: Default::default(),
            last: (255, 0.0, 99, 99, -1.0),
            dbl: vec![0.0; 8192],
            dbl_pos: 0,
            dbl_lfo: 0.0,
            dbl_lp: [0.0; 2],
            room: Room::default(),
        }
    }
}

fn loop_gain(t60: f32, freq: f32) -> f32 {
    10f32.powf(-3.0 / (t60.max(0.02) * freq))
}

impl<const K: u8> StringVoice<K> {
    /// One-pole loop filter coefficient (string damping).
    fn loop_damping(p: &StringParams) -> f32 {
        let fretless = p.kind == 2 && p.model == 3;
        (p.damping * 0.6 + if p.kind == 2 { 0.1 } else { 0.0 } + if fretless { 0.15 } else { 0.0 }).min(0.92)
    }
}

impl<const K: u8> Voice for StringVoice<K> {
    type Params = StringParams;
    type Post = StringPost;

    fn read_params(p: &ParamSet, _sr: f32) -> StringParams {
        StringParams {
            kind: K,
            model: if K == 2 { pv(p, "Style", 0.0) as usize } else { pv(p, "Model", 1.0) as usize },
            hard: pv(p, "Pluck Hardness", 50.0) / 100.0,
            pick: pv(p, "Pick Position", 14.0) / 100.0,
            decay: pv(p, "Decay", 4.0),
            damping: pv(p, "Damping", 25.0) / 100.0,
            body: pv(p, "Body", 0.0) / 100.0,
            pickup: pv(p, "Pickup", 0.0) as usize,
            amp: pv(p, "Amp", 0.0) as usize,
            drive: pv(p, "Drive", 0.0) / 100.0,
            tone: pv(p, "Tone", 4000.0),
            room: pv(p, "Room", 0.0) / 100.0,
            width: pv(p, "Stereo Width", 50.0) / 100.0,
            vsens: pv(p, "Velocity", 75.0) / 100.0,
            vol: db_to_gain(pv(p, "Volume", -3.0)),
            sympathetic: pv(p, "Sympathetic", 20.0) / 100.0,
            string_noise: pv(p, "String Noise", 35.0) / 100.0,
            guitar: if K == 1 { pv(p, "Guitar", 0.0) as usize } else { 0 },
            openness: pv(p, "Openness", 50.0) / 100.0,
            doubling: pv(p, "Doubling", 0.0) / 100.0,
        }
    }

    fn note_on(&mut self, p: &StringParams, sr: f32, note: u8, vel: f32, _legato: bool) {
        let f = midi_to_freq(note as f32);
        // every pluck is a little different: tuning, position, hardness
        self.noise = Noise(0x9E37_79B9 ^ (note as u32).wrapping_mul(7919) ^ (vel * 1000.0) as u32 ^ self.noise.0);
        let human_tune = cents(self.noise.next() * 1.2);
        let human_pos = 1.0 + self.noise.next() * 0.15;
        let human_color = 1.0 + self.noise.next() * 0.12;
        let f = f * human_tune;
        self.freq = f;
        let n = note as f32;
        let bass = p.kind == 2;
        // lower notes ring longer
        let t60 = p.decay * 2f32.powf(-(n - if bass { 28.0 } else { 40.0 }) / 24.0);
        // hollow bodies trade sustain for an airy, woody bloom
        let t60 = if p.kind == 1 && p.guitar == 2 { t60 * 0.7 } else { t60 };
        // second line: 12-string octave course, otherwise the string's second
        // polarization (vertical vibration: slightly detuned, decays faster)
        let (ratio2, level2, decay2) = match (p.kind, p.model) {
            (0, 2) => (if note < 64 { 2.0 } else { cents(3.0) }, 0.55, 0.85),
            (0, 0) => (cents(0.6), 0.4, 0.45),
            (0, _) => (cents(0.8), 0.45, 0.5),
            (1, _) if p.guitar == 3 => (if note < 67 { 2.0 } else { cents(2.5) }, 0.6, 0.85),
            (1, _) => (cents(0.5), 0.3, 0.5),
            _ => (cents(0.4), 0.3, 0.4),
        };
        self.level2 = level2;
        // the loop low-pass adds d/(1-d) samples of delay: compensate exactly
        let d = Self::loop_damping(p);
        let lp_delay = d / (1.0 - d);
        for (ch, fr) in [f, f * ratio2].into_iter().enumerate() {
            self.period[ch] = (sr / fr - lp_delay).clamp(2.0, (KS_LEN - 4) as f32);
            self.gain[ch] = loop_gain(t60 * if ch == 1 { decay2 } else { 1.0 }, fr);
            self.lines[ch].clear();
            self.lp[ch] = 0.0;
        }
        // excitation: shaped noise burst, comb-filtered by the pick position
        let style = if bass { p.model } else { 0 };
        let nylon = p.kind == 0 && p.model == 0;
        let color = match (p.kind, style) {
            (2, 0) => 300.0 + p.hard * 1500.0 + vel * 800.0,
            (2, 1) => 1200.0 + p.hard * 4000.0 + vel * 2000.0,
            (2, 2) => 5000.0 + vel * 5000.0,
            (2, _) => 250.0 + p.hard * 900.0,
            _ if nylon => 900.0 + p.hard * 3000.0 + vel * 2000.0,
            _ => 1500.0 + p.hard * 6000.0 + vel * 3500.0,
        } * human_color;
        let len = (self.period[0] as usize).max(2);
        let a = (-TAU * color / sr).exp();
        let (mut y1, mut y2) = (0.0, 0.0);
        self.excite.clear();
        for i in 0..len {
            let x = self.noise.next();
            y1 = x * (1.0 - a) + y1 * a;
            y2 = y1 * (1.0 - a) + y2 * a; // 2-pole: softer finger / nylon attack
            let s = if (p.kind == 2 && style == 0) || nylon || (p.kind == 2 && style == 3) { y2 } else { y1 };
            // slap: an extra percussive pop at the start
            let pop = if p.kind == 2 && style == 2 && i < len / 6 { 0.6 } else { 0.0 };
            self.excite.push(s + pop * x);
        }
        let pick = (if p.kind == 2 { if style == 2 { 0.05 } else { 0.12 } } else { p.pick }) * human_pos;
        let pk = ((pick * len as f32) as usize).max(1);
        for i in (pk..len).rev() {
            self.excite[i] -= self.excite[i - pk];
        }
        let peak = self.excite.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-6);
        for x in &mut self.excite {
            *x /= peak;
        }
        // magnetic pickup position (electric instruments)
        self.pickup_tap = match (p.kind, p.pickup) {
            (1, 0) => 0.25,
            (1, 1) => 0.17,
            (1, _) => 0.09,
            (2, 0) => 0.22,
            (2, _) => 0.08,
            _ => 0.0,
        } * self.period[0];
        // humbucker: two coils side by side sense the string at two points
        self.pickup_tap2 = if p.kind == 1 && p.guitar == 1 { self.pickup_tap * 1.35 } else { 0.0 };
        self.pos = 0;
        self.vel = (1.0 - p.vsens) + p.vsens * vel;
        self.energy = 1.0;
        self.rel = 0.0;
        self.rel_coef = (-1.0 / (0.035 * sr)).exp();
        self.rel_bp.set(BiquadKind::BandPass, sr, if bass { 900.0 } else { 2600.0 }, 1.2, 0.0);
        self.t = 0.0;
        // fingers sliding to a new position squeak on wound strings (not every time)
        self.squeak = if self.noise.unit() < 0.45 { p.string_noise * 0.035 * (0.5 + 0.5 * self.noise.unit()) } else { 0.0 };
        self.squeak_f = if bass { 1800.0 } else { 3400.0 };
        self.squeak_svf = Svf::default();
        // pick / nail scraping the winding
        self.scrape = p.string_noise * (0.3 + 0.7 * p.hard) * vel * if p.kind == 2 && p.model == 2 { 0.12 } else { 0.05 };
        self.scrape_hp.set(BiquadKind::HighPass, sr, 4000.0, 0.7, 0.0);
        self.pan = pan_gains(((n - 52.0) / 30.0).clamp(-1.0, 1.0) * p.width * 0.7);
        self.active = true;
        self.released = false;
    }
    fn note_off(&mut self, p: &StringParams) {
        self.released = true;
        // fingers touching the string to mute it
        self.rel = 0.12 * p.string_noise * self.vel;
        // fingers mute the string
        let g = loop_gain(if p.kind == 2 && p.model == 3 { 0.35 } else { 0.18 }, self.freq);
        self.gain = [self.gain[0].min(g), self.gain[1].min(g)];
    }
    fn is_active(&self) -> bool {
        self.active
    }
    fn kill(&mut self) {
        self.active = false;
    }
    fn render(&mut self, p: &StringParams, _sr: f32, bend: f32) -> (f32, f32) {
        let exc = if self.pos < self.excite.len() {
            let e = self.excite[self.pos] * self.vel;
            self.pos += 1;
            e
        } else {
            0.0
        };
        let d = Self::loop_damping(p);
        let mut out = [0.0f32; 2];
        for ch in 0..2 {
            if ch == 1 && self.level2 <= 0.0 {
                break;
            }
            let delayed = self.lines[ch].read(self.period[ch] / bend);
            self.lp[ch] = delayed * (1.0 - d) + self.lp[ch] * d;
            let s = exc * if ch == 1 { 0.8 } else { 1.0 } + self.lp[ch] * self.gain[ch];
            self.lines[ch].write(s);
            out[ch] = s;
        }
        let mut y = out[0] + out[1] * self.level2;
        if self.rel > 1e-5 {
            y += self.rel_bp.process(self.noise.next()) * self.rel;
            self.rel *= self.rel_coef;
        }
        self.t += 1.0 / _sr;
        if self.squeak > 1e-5 {
            // squeak: a resonance gliding down as the finger slides
            self.squeak_f *= 0.99995;
            self.squeak_svf.set(_sr, self.squeak_f, 0.9);
            y += self.squeak_svf.process(self.noise.next()).bp * self.squeak * (self.t / 0.01).min(1.0);
            self.squeak *= 0.99985;
        }
        if self.scrape > 1e-5 {
            y += self.scrape_hp.process(self.noise.next()) * self.scrape;
            self.scrape *= 0.995;
        }
        if self.pickup_tap > 1.0 {
            // pickup sees the difference of the two travelling waves
            if self.pickup_tap2 > 1.0 {
                // hum-cancelling pair: smoother top, more output
                let a = self.lines[0].read(self.pickup_tap.max(2.0));
                let b = self.lines[0].read(self.pickup_tap2.max(2.0));
                y = y * 1.3 - (a + b) * 0.55;
            } else {
                y -= self.lines[0].read(self.pickup_tap.max(2.0)) * 0.8;
            }
        }
        self.energy = self.energy * 0.9995 + y.abs() * 0.0005;
        if self.pos >= self.excite.len() && self.energy < 1e-5 && self.rel < 1e-5 && self.squeak < 1e-5 {
            self.active = false;
        }
        let y = y * p.vol * 0.5;
        (y * self.pan.0, y * self.pan.1)
    }
    fn post(st: &mut StringPost, p: &StringParams, sr: f32, l: f32, r: f32) -> (f32, f32) {
        let key = (p.kind, p.tone, p.amp, p.guitar, p.openness);
        if st.last != key {
            st.last = key;
            for ch in 0..2 {
                // acoustic guitar body: Helmholtz air mode, top-plate modes and a dense
                // set of higher wood resonances (different per channel)
                st.body[ch].build(
                    sr,
                    &[(98.0, 12.0, 1.3), (205.0, 14.0, 1.0), (240.0, 14.0, 0.7), (395.0, 12.0, 0.6), (2600.0, 5.0, 0.4)],
                    19,
                    (120.0, 4000.0),
                    24.0,
                    0x6C07 + ch as u32 * 0x3D1,
                );
                // amp cabinet (electric) / bass cabinet
                // openness: 0.5 = the classic closed-back voicing; up opens the top,
                // adds presence and removes the boxy mid honk, down closes it in
                let open = p.openness;
                let top = 2f32.powf((open - 0.5) * 2.0);
                let presence = (open - 0.5) * 9.0;
                st.cab[ch] = if p.kind == 1 {
                    [
                        biquad(BiquadKind::HighPass, sr, 90.0 - 30.0 * open, 0.7, 0.0),
                        biquad(BiquadKind::LowPass, sr, (5200.0 * top).min(sr * 0.45), 0.8, 0.0),
                        biquad(BiquadKind::Peak, sr, 1500.0, 1.0, if p.amp > 0 { 4.0 } else { 2.0 } - (open - 0.5) * 5.0),
                        biquad(BiquadKind::Peak, sr, 3600.0, 0.8, presence),
                    ]
                } else {
                    [
                        biquad(BiquadKind::HighPass, sr, 35.0, 0.7, 0.0),
                        biquad(BiquadKind::Peak, sr, 80.0, 1.0, 3.0),
                        biquad(BiquadKind::Peak, sr, 700.0, 1.0, -2.0),
                        biquad(BiquadKind::Peak, sr, 3000.0, 1.0, 0.0),
                    ]
                };
                if p.kind == 1 && p.amp == 3 {
                    // scooped high-gain cabinet
                    st.cab[ch] = [
                        biquad(BiquadKind::HighPass, sr, 80.0, 0.8, 0.0),
                        biquad(BiquadKind::LowPass, sr, (5600.0 * top).min(sr * 0.45), 0.9, 0.0),
                        biquad(BiquadKind::Peak, sr, 750.0, 0.8, -5.0 - (open - 0.5) * 3.0),
                        biquad(BiquadKind::Peak, sr, 3600.0, 0.8, presence),
                    ];
                }
                st.tone[ch] = biquad(BiquadKind::LowPass, sr, p.tone.min(sr * 0.45), 0.7, 0.0);
                // "tube screamer" style tightening before the high-gain stage
                st.tight[ch] = biquad(BiquadKind::HighPass, sr, 650.0, 0.6, 0.0);
            }
            // open strings of the instrument ring along
            if p.kind == 2 {
                st.symp.tune(sr, &[28, 33, 38, 43], 4.0);
            } else {
                st.symp.tune(sr, &[40, 45, 50, 55, 59, 64], 3.0);
            }
        }
        let sy = st.symp.process((l + r) * 0.5) * p.sympathetic;
        let (l, r) = (l + sy, r + sy);
        let mut io = [l, r];
        for (ch, x) in io.iter_mut().enumerate() {
            match p.kind {
                0 => {
                    st.body[ch].set_mix(1.0 - 0.5 * p.body, 0.6 * p.body);
                    *x = st.body[ch].process(*x);
                }
                1 => {
                    if p.guitar == 2 {
                        // hollow body: the wooden box resonates before the pickup's signal hits the amp
                        st.body[ch].set_mix(0.75, 0.45);
                        *x = st.body[ch].process(*x);
                    }
                    let pre = match p.amp {
                        0 => 1.0 + p.drive * 3.0,
                        1 => 3.0 + p.drive * 25.0,
                        2 => 10.0 + p.drive * 60.0,
                        _ => 40.0 + p.drive * 160.0,
                    };
                    let mut t = st.tone[ch].process(*x);
                    if p.amp == 3 {
                        // tight low end: cut lows before clipping, keep a little body
                        t = st.tight[ch].process(t) * 0.85 + t * 0.15;
                    }
                    let d = if p.amp == 1 { soft_clip(t * pre + 0.05) - soft_clip(0.05) } else { soft_clip(t * pre) };
                    // metal runs fully saturated: level is set by the clipper, not the gain
                    let mut y = if p.amp == 3 { d * 0.3 } else { d / pre.sqrt() };
                    for f in &mut st.cab[ch] {
                        y = f.process(y);
                    }
                    *x = y;
                }
                _ => {
                    // gentle at low settings, a growling overdrive at the top
                    let pre = 1.0 + p.drive * 8.0 + p.drive * p.drive * p.drive * 30.0;
                    let mut y = soft_clip(st.tone[ch].process(*x) * pre) / pre.sqrt();
                    for f in &mut st.cab[ch] {
                        y = f.process(y);
                    }
                    *x = y;
                }
            }
        }
        if p.kind == 1 && p.doubling > 0.0 {
            // double-tracking: a second "take" (slightly late, drifting in time and
            // a little darker) on each side opens up the stereo image
            let n = st.dbl.len();
            let mono = (io[0] + io[1]) * 0.5;
            st.dbl[st.dbl_pos] = mono;
            st.dbl_lfo = (st.dbl_lfo + 0.23 / sr) % 1.0;
            let m = (TAU * st.dbl_lfo).sin();
            let taps = [(0.011 + 0.0008 * m) * sr, (0.019 - 0.0011 * m) * sr];
            for (ch, d) in taps.into_iter().enumerate() {
                let rp = (st.dbl_pos as f32 - d + n as f32) % n as f32;
                let i0 = rp as usize;
                let fr = rp - i0 as f32;
                let v = st.dbl[i0] * (1.0 - fr) + st.dbl[(i0 + 1) % n] * fr;
                st.dbl_lp[ch] += (v - st.dbl_lp[ch]) * 0.55;
                // each side gets its own differently-timed take: decorrelated, wide
                io[ch] = io[ch] * (1.0 - 0.3 * p.doubling) + st.dbl_lp[ch] * p.doubling * 0.75;
            }
            st.dbl_pos = (st.dbl_pos + 1) % n;
        }
        st.room.process(io[0], io[1], sr, 0.4, 0.5, p.room * 0.5)
    }
}

// =============================================================================
// Bowed strings — violin (0), cello (1), string section (2)
// =============================================================================

const ARTICULATIONS: &[&str] = &["Sustain", "Staccato", "Tremolo", "Pizzicato"];

macro_rules! bowed_params {
    ($attack:expr, $vib:expr, $noise:expr, $room:expr, $extra:expr) => {
        &[
            P::choice("Articulation", ARTICULATIONS, 0),
            P::lin("Bow Pressure", 0.0, 100.0, 55.0, "%"),
            P::exp("Attack", 0.01, 2.0, $attack, "s"),
            P::exp("Release", 0.02, 3.0, 0.3, "s"),
            P::lin("Vibrato Depth", 0.0, 100.0, $vib, "%"),
            P::exp("Vibrato Rate", 3.0, 8.0, 5.6, "Hz"),
            P::lin("Vibrato Delay", 0.0, 1.0, 0.3, "s"),
            P::lin("Bow Noise", 0.0, 100.0, $noise, "%"),
            P::lin("Body", 0.0, 100.0, 75.0, "%"),
            P::lin("Room", 0.0, 100.0, $room, "%"),
            VELOCITY_P,
            P::lin("Volume", -48.0, 6.0, -6.0, "dB"),
            $extra,
            P::lin("Sympathetic", 0.0, 100.0, 30.0, "%"),
        ]
    };
}

pub const VIOLIN_PARAMS: &[P] = bowed_params!(0.07, 45.0, 25.0, 25.0, P::lin("Stereo Width", 0.0, 100.0, 20.0, "%"));
pub const CELLO_PARAMS: &[P] = bowed_params!(0.11, 40.0, 30.0, 25.0, P::lin("Stereo Width", 0.0, 100.0, 20.0, "%"));
pub const STRING_SECTION_PARAMS: &[P] = &[
    P::choice("Articulation", ARTICULATIONS, 0),
    P::lin("Bow Pressure", 0.0, 100.0, 45.0, "%"),
    P::exp("Attack", 0.01, 2.0, 0.18, "s"),
    P::exp("Release", 0.02, 3.0, 0.45, "s"),
    P::lin("Vibrato Depth", 0.0, 100.0, 35.0, "%"),
    P::exp("Vibrato Rate", 3.0, 8.0, 5.4, "Hz"),
    P::lin("Vibrato Delay", 0.0, 1.0, 0.25, "s"),
    P::lin("Bow Noise", 0.0, 100.0, 18.0, "%"),
    P::lin("Body", 0.0, 100.0, 65.0, "%"),
    P::lin("Room", 0.0, 100.0, 40.0, "%"),
    VELOCITY_P,
    P::lin("Volume", -48.0, 6.0, -8.0, "dB"),
    P::lin("Players", 2.0, 8.0, 8.0, ""),
    P::lin("Ensemble Spread", 0.0, 30.0, 9.0, "ct"),
    P::lin("Stereo Width", 0.0, 100.0, 85.0, "%"),
    P::lin("Sympathetic", 0.0, 100.0, 25.0, "%"),
];

pub struct BowedParams {
    kind: u8,
    art: usize,
    pressure: f32,
    attack: f32,
    release: f32,
    vib_depth: f32,
    vib_rate: f32,
    vib_delay: f32,
    bow_noise: f32,
    body: f32,
    room: f32,
    vsens: f32,
    vol: f32,
    players: usize,
    spread: f32,
    width: f32,
    sympathetic: f32,
}

/// Highest note played by the bowed waveguide; above it the spectral engine is used.
const BOWED_MAX_NOTE: u8 = 93;
const MAX_PLAYERS: usize = 8;

/// One string player: a bowed waveguide string plus personal imperfections.
struct Player {
    string: BowedString,
    human: Human,
    osc: Osc,
    detune: f32,
    delay: f32,
    pan: (f32, f32),
    bow_scale: f32,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            string: BowedString::default(),
            human: Human::default(),
            osc: Osc::default(),
            detune: 1.0,
            delay: 0.0,
            pan: (1.0, 1.0),
            bow_scale: 1.0,
        }
    }
}

pub struct BowedVoice<const K: u8> {
    players: Vec<Player>,
    n: usize,
    env: Adsr,
    filt: [Svf; 2],
    noise: Noise,
    nhp: Biquad,
    freq: f32,
    vel: f32,
    t: f32,
    staccato_done: bool,
    /// Note above the waveguide's range: spectral fallback.
    spectral: bool,
}

impl<const K: u8> Default for BowedVoice<K> {
    fn default() -> Self {
        Self {
            players: (0..MAX_PLAYERS).map(|_| Player::default()).collect(),
            n: 1,
            env: Adsr::default(),
            filt: [Svf::default(); 2],
            noise: Noise::default(),
            nhp: Biquad::default(),
            freq: 440.0,
            vel: 1.0,
            t: 0.0,
            staccato_done: false,
            spectral: false,
        }
    }
}

pub struct BowedPost {
    body: [ModalBody; 2],
    symp: Sympathetic,
    init: bool,
    room: Room,
}

impl Default for BowedPost {
    fn default() -> Self {
        Self { body: [ModalBody::default(), ModalBody::default()], symp: Sympathetic::default(), init: false, room: Room::default() }
    }
}

impl<const K: u8> Voice for BowedVoice<K> {
    type Params = BowedParams;
    type Post = BowedPost;

    fn read_params(p: &ParamSet, _sr: f32) -> BowedParams {
        BowedParams {
            kind: K,
            art: pv(p, "Articulation", 0.0) as usize,
            pressure: pv(p, "Bow Pressure", 55.0) / 100.0,
            attack: pv(p, "Attack", 0.08),
            release: pv(p, "Release", 0.3),
            vib_depth: pv(p, "Vibrato Depth", 40.0) / 100.0,
            vib_rate: pv(p, "Vibrato Rate", 5.6),
            vib_delay: pv(p, "Vibrato Delay", 0.3),
            bow_noise: pv(p, "Bow Noise", 25.0) / 100.0,
            body: pv(p, "Body", 75.0) / 100.0,
            room: pv(p, "Room", 25.0) / 100.0,
            vsens: pv(p, "Velocity", 75.0) / 100.0,
            vol: db_to_gain(pv(p, "Volume", -6.0)),
            players: pv(p, "Players", 1.0).round().clamp(1.0, MAX_PLAYERS as f32) as usize,
            spread: pv(p, "Ensemble Spread", 0.0),
            width: pv(p, "Stereo Width", 20.0) / 100.0,
            sympathetic: pv(p, "Sympathetic", 30.0) / 100.0,
        }
    }
    fn polyphony(_p: &BowedParams) -> usize {
        if K == 2 { 12 } else { 8 }
    }
    fn note_on(&mut self, p: &BowedParams, sr: f32, note: u8, vel: f32, _legato: bool) {
        self.freq = midi_to_freq(note as f32);
        self.vel = (1.0 - p.vsens) + p.vsens * vel;
        self.t = 0.0;
        self.staccato_done = false;
        self.spectral = note > BOWED_MAX_NOTE;
        self.noise = Noise(0x51ED_270B ^ (note as u32).wrapping_mul(97) ^ (vel * 977.0) as u32);
        self.n = if K == 2 { p.players } else { 1 };
        let mut rng = self.noise;
        let base_pan = ((note as f32 - 60.0) / 36.0).clamp(-1.0, 1.0) * p.width * 0.5;
        // the friction model is stable at high bow force: map the user range onto it
        let pressure = 0.88 + 0.12 * p.pressure;
        let pizz = p.art == 3;
        for i in 0..self.n {
            let pl = &mut self.players[i];
            let off = if self.n > 1 { i as f32 / (self.n - 1) as f32 * 2.0 - 1.0 } else { 0.0 };
            pl.detune = cents(off * p.spread + rng.next() * (p.spread * 0.3 + 1.5));
            pl.delay = if self.n > 1 { rng.unit() * 0.035 * sr } else { 0.0 };
            pl.pan = pan_gains((base_pan + off * p.width * 0.8).clamp(-1.0, 1.0));
            pl.bow_scale = 0.9 + 0.2 * rng.unit();
            pl.human = Human::new(rng.0 ^ i as u32 * 7919);
            pl.osc.phase = rng.unit();
            let s = &mut pl.string;
            s.reset();
            // each player bows at a slightly different point
            s.set(self.freq * pl.detune, sr, 0.35 + 0.15 * rng.unit(), pressure);
            if pizz {
                s.set_loss(0.9985);
                let len = (sr / self.freq) as usize;
                let shape: Vec<f32> = (0..len)
                    .map(|k| {
                        let x = k as f32 / len as f32;
                        let tri = if x < 0.2 { x / 0.2 } else { (1.0 - x) / 0.8 };
                        tri * (0.4 + 0.6 * self.vel) * 0.6
                    })
                    .collect();
                s.pluck(&shape);
            } else {
                s.set_loss(0.95);
            }
        }
        let (a, d, s) = match p.art {
            1 => (0.012, 0.12, 0.3),
            3 => (0.001, 0.05, 1.0),
            _ => (p.attack, 0.4, 0.92),
        };
        self.env.set(sr, a, d, s, if pizz { 0.35 } else { p.release });
        self.env.gate_on();
        self.nhp.set(BiquadKind::HighPass, sr, 2500.0, 0.7, 0.0);
        self.filt = [Svf::default(); 2];
    }
    fn note_off(&mut self, _p: &BowedParams) {
        self.env.gate_off();
    }
    fn is_active(&self) -> bool {
        self.env.active()
    }
    fn kill(&mut self) {
        self.env.kill();
    }
    fn render(&mut self, p: &BowedParams, sr: f32, bend: f32) -> (f32, f32) {
        self.t += 1.0 / sr;
        if p.art == 1 && !self.staccato_done && self.t > 0.13 {
            self.env.gate_off();
            self.staccato_done = true;
        }
        let env = self.env.next();
        let dynamic = env * self.vel;
        let vib_cents = ((self.t - p.vib_delay) / 0.45).clamp(0.0, 1.0) * p.vib_depth * 28.0;
        // bow velocity follows dynamics; tremolo reverses the bow ~13 times a second
        let mut bow = (0.06 + 0.16 * dynamic) * if env > 0.0005 { 1.0 } else { 0.0 };
        if p.art == 2 {
            bow *= if (TAU * 6.5 * self.t).sin() >= 0.0 { 1.0 } else { -1.0 };
        }
        if p.art == 3 {
            bow = 0.0; // pizzicato: the string rings freely
        }
        let samples = self.t * sr;
        let (mut l, mut r) = (0.0, 0.0);
        for i in 0..self.n {
            let pl = &mut self.players[i];
            if samples < pl.delay {
                continue;
            }
            let pitch = pl.human.tick(sr, p.vib_rate, if p.art == 3 { 0.0 } else { vib_cents }, 3.0) * bend;
            let s = if self.spectral {
                let f = self.freq * pl.detune * pitch;
                pl.osc.next(Wave::Saw, (f / sr).min(0.45)) * 0.3
            } else {
                pl.string.tick(bow * pl.bow_scale, pitch) * 0.5
            };
            l += s * pl.pan.0;
            r += s * pl.pan.1;
        }
        let norm = 1.0 / (self.n as f32).sqrt();
        l *= norm;
        r *= norm;
        if self.spectral {
            let cutoff = (self.freq * (3.0 + 10.0 * dynamic)).min(sr * 0.45);
            for f in &mut self.filt {
                f.set(sr, cutoff, 0.1);
            }
            l = self.filt[0].process(l).lp;
            r = self.filt[1].process(r).lp;
        }
        // rosin noise, proportional to bow speed (stronger at the attack)
        let attack = (1.0 - self.t / 0.12).max(0.0);
        let nz = if p.art == 3 { 0.0 } else { self.nhp.process(self.noise.next()) * p.bow_noise * bow.abs() * (0.15 + 0.6 * attack) };
        let g = env * p.vol * 0.55;
        ((l + nz) * g, (r + nz) * g)
    }
    fn post(st: &mut BowedPost, p: &BowedParams, sr: f32, l: f32, r: f32) -> (f32, f32) {
        if !st.init {
            st.init = true;
            // characteristic body modes (air / wood / bridge-hill) + dense random modes
            let (main, range): (&[(f32, f32, f32)], (f32, f32)) = match p.kind {
                0 => (&[(275.0, 14.0, 1.3), (460.0, 16.0, 1.0), (530.0, 16.0, 0.9), (2800.0, 5.0, 0.8)], (300.0, 4800.0)),
                1 => (&[(105.0, 12.0, 1.3), (195.0, 14.0, 1.0), (230.0, 14.0, 0.9), (600.0, 10.0, 0.7)], (120.0, 2800.0)),
                _ => (&[(240.0, 9.0, 1.0), (450.0, 10.0, 0.8), (2600.0, 4.0, 0.6)], (150.0, 4200.0)),
            };
            for (ch, b) in st.body.iter_mut().enumerate() {
                b.build(sr, main, 20, range, 28.0, 0x9E37 + ch as u32 * 0x5BD1);
            }
            // open strings: violin G D A E, cello C G D A, section both
            let open: &[u8] = match p.kind {
                0 => &[55, 62, 69, 76],
                1 => &[36, 43, 50, 57],
                _ => &[36, 43, 50, 57, 55, 62, 69, 76],
            };
            st.symp.tune(sr, open, 2.5);
        }
        let sy = st.symp.process((l + r) * 0.5) * p.sympathetic;
        let (l, r) = (l + sy, r + sy);
        for b in &mut st.body {
            b.set_mix(1.0 - 0.55 * p.body, 0.55 * p.body);
        }
        let l = st.body[0].process(l);
        let r = st.body[1].process(r);
        st.room.process(l, r, sr, if p.kind == 2 { 0.8 } else { 0.55 }, 0.4, p.room * 0.7)
    }
}

// =============================================================================
// Winds — trumpet (0), trombone (1), clarinet (2), flute (3),
//         woodwind section (4), brass section (5)
// =============================================================================

macro_rules! wind_common {
    ($breath:expr, $bright:expr, $attack:expr, $vib:expr, $room:expr) => {
        [
            P::lin("Breath", 0.0, 100.0, $breath, "%"),
            P::lin("Brightness", 0.0, 100.0, $bright, "%"),
            P::exp("Attack", 0.005, 1.0, $attack, "s"),
            P::exp("Release", 0.02, 2.0, 0.15, "s"),
            P::lin("Vibrato Depth", 0.0, 100.0, $vib, "%"),
            P::exp("Vibrato Rate", 3.0, 8.0, 5.2, "Hz"),
            P::lin("Vibrato Delay", 0.0, 1.0, 0.35, "s"),
            P::lin("Room", 0.0, 100.0, $room, "%"),
            VELOCITY_P,
            P::lin("Volume", -48.0, 6.0, -6.0, "dB"),
        ]
    };
}

const fn concat<const A: usize, const B: usize, const N: usize>(a: [P; A], b: [P; B]) -> [P; N] {
    let mut out = [VOLUME_P; N];
    let mut i = 0;
    while i < A {
        out[i] = a[i];
        i += 1;
    }
    let mut j = 0;
    while j < B {
        out[A + j] = b[j];
        j += 1;
    }
    out
}

pub const TRUMPET_PARAMS: &[P] = &concat::<10, 2, 12>(
    wind_common!(12.0, 60.0, 0.03, 25.0, 25.0),
    [P::choice("Mute", &["Open", "Straight", "Harmon", "Cup"], 0), P::lin("Lip Scoop", 0.0, 100.0, 40.0, "%")],
);
pub const TROMBONE_PARAMS: &[P] = &concat::<10, 3, 13>(
    wind_common!(12.0, 50.0, 0.05, 15.0, 25.0),
    [
        P::choice("Mode", &["Mono", "Poly"], 0),
        P::exp("Slide Glide", 0.0001, 0.6, 0.08, "s"),
        P::lin("Lip Scoop", 0.0, 100.0, 50.0, "%"),
    ],
);
pub const CLARINET_PARAMS: &[P] = &concat::<10, 1, 11>(
    wind_common!(15.0, 45.0, 0.04, 8.0, 25.0),
    [P::lin("Key Noise", 0.0, 100.0, 30.0, "%")],
);
pub const FLUTE_PARAMS: &[P] = &concat::<10, 3, 13>(
    wind_common!(35.0, 50.0, 0.05, 40.0, 25.0),
    [
        P::lin("Chiff", 0.0, 100.0, 45.0, "%"),
        P::lin("Key Noise", 0.0, 100.0, 30.0, "%"),
        P::choice("Instrument", &["Concert Flute", "Pan Flute", "Andean Pan Pipes"], 0),
    ],
);
pub const WOODWIND_SECTION_PARAMS: &[P] = &concat::<10, 5, 15>(
    wind_common!(18.0, 45.0, 0.08, 25.0, 40.0),
    [
        P::lin("Flute", 0.0, 100.0, 70.0, "%"),
        P::lin("Oboe", 0.0, 100.0, 50.0, "%"),
        P::lin("Clarinet", 0.0, 100.0, 60.0, "%"),
        P::lin("Bassoon", 0.0, 100.0, 40.0, "%"),
        P::lin("Key Noise", 0.0, 100.0, 25.0, "%"),
    ],
);
pub const BRASS_SECTION_PARAMS: &[P] = &concat::<10, 3, 13>(
    wind_common!(10.0, 55.0, 0.06, 15.0, 40.0),
    [
        P::lin("Trumpets", 0.0, 100.0, 70.0, "%"),
        P::lin("Horns", 0.0, 100.0, 70.0, "%"),
        P::lin("Trombones", 0.0, 100.0, 60.0, "%"),
    ],
);

pub struct WindParams {
    kind: u8,
    breath: f32,
    bright: f32,
    attack: f32,
    release: f32,
    vib_depth: f32,
    vib_rate: f32,
    vib_delay: f32,
    room: f32,
    vsens: f32,
    vol: f32,
    mute: usize,
    scoop: f32,
    mono: bool,
    glide: f32,
    chiff: f32,
    mix: [f32; 4],
    key_noise: f32,
    /// flute only: 0 concert flute, 1 pan flute (nai), 2 andean pan pipes (siku)
    instrument: usize,
}

#[derive(Default)]
pub struct WindVoice<const K: u8> {
    osc: [Osc; 6],
    sines: [Osc; 3],
    env: Adsr,
    lp: [Svf; 6],
    reeds: [ReedBore; 4],
    jet: AirJet,
    humans: [Human; 6],
    model_freq: f32,
    spectral: bool,
    flutter: f32,
    air_bp: Biquad,
    air_lp: Biquad,
    key_click: f32,
    key_coef: f32,
    key_hp: Biquad,
    formant: [Biquad; 3],
    mute: [Biquad; 2],
    noise: Noise,
    nbp: Biquad,
    freq: f32,
    target: f32,
    vel: f32,
    t: f32,
    /// pan pipe: slow breath swell and the pressure-driven pitch
    pan_swell: f32,
}

#[derive(Default)]
pub struct WindPost {
    room: Room,
}

impl<const K: u8> WindVoice<K> {
    fn setup_filters(&mut self, p: &WindParams, sr: f32) {
        match K {
            0 => self.formant[0] = biquad(BiquadKind::Peak, sr, 1250.0, 1.2, 7.0),
            1 => self.formant[0] = biquad(BiquadKind::Peak, sr, 520.0, 1.0, 7.0),
            2 => self.formant[0] = biquad(BiquadKind::Peak, sr, 1500.0, 1.0, 3.0),
            3 => self.formant[0] = biquad(BiquadKind::HighPass, sr, 200.0, 0.7, 0.0),
            4 => {
                self.formant[0] = biquad(BiquadKind::BandPass, sr, 1150.0, 2.0, 0.0); // oboe nasal formant
                self.formant[1] = biquad(BiquadKind::Peak, sr, 2800.0, 1.5, 6.0);
            }
            _ => {
                self.formant[0] = biquad(BiquadKind::Peak, sr, 1200.0, 1.0, 5.0); // trumpets
                self.formant[1] = biquad(BiquadKind::Peak, sr, 420.0, 1.0, 5.0); // horns
                self.formant[2] = biquad(BiquadKind::Peak, sr, 550.0, 1.0, 5.0); // trombones
            }
        }
        // trumpet mutes
        let (a, b) = match p.mute {
            1 => (biquad(BiquadKind::HighPass, sr, 900.0, 0.7, 0.0), biquad(BiquadKind::Peak, sr, 1800.0, 1.5, 6.0)),
            2 => (biquad(BiquadKind::BandPass, sr, 1700.0, 2.5, 0.0), biquad(BiquadKind::Peak, sr, 3000.0, 2.0, 4.0)),
            3 => (biquad(BiquadKind::LowPass, sr, 2300.0, 0.8, 0.0), biquad(BiquadKind::Peak, sr, 800.0, 1.0, 4.0)),
            _ => (Biquad::default(), Biquad::default()),
        };
        self.mute = [a, b];
    }
}

impl<const K: u8> Voice for WindVoice<K> {
    type Params = WindParams;
    type Post = WindPost;

    fn read_params(p: &ParamSet, _sr: f32) -> WindParams {
        let mix = match K {
            4 => [pv(p, "Flute", 70.0), pv(p, "Oboe", 50.0), pv(p, "Clarinet", 60.0), pv(p, "Bassoon", 40.0)],
            5 => [pv(p, "Trumpets", 70.0), pv(p, "Horns", 70.0), pv(p, "Trombones", 60.0), 0.0],
            _ => [100.0, 0.0, 0.0, 0.0],
        };
        WindParams {
            kind: K,
            breath: pv(p, "Breath", 15.0) / 100.0,
            bright: pv(p, "Brightness", 50.0) / 100.0,
            attack: pv(p, "Attack", 0.04),
            release: pv(p, "Release", 0.15),
            vib_depth: pv(p, "Vibrato Depth", 20.0) / 100.0,
            vib_rate: pv(p, "Vibrato Rate", 5.2),
            vib_delay: pv(p, "Vibrato Delay", 0.35),
            room: pv(p, "Room", 25.0) / 100.0,
            vsens: pv(p, "Velocity", 75.0) / 100.0,
            vol: db_to_gain(pv(p, "Volume", -6.0)),
            mute: pv(p, "Mute", 0.0) as usize,
            scoop: pv(p, "Lip Scoop", 0.0) / 100.0,
            mono: pv(p, "Mode", 1.0) as usize == 0,
            glide: pv(p, "Slide Glide", 0.0001),
            chiff: pv(p, "Chiff", 0.0) / 100.0,
            mix: mix.map(|v| v / 100.0),
            key_noise: pv(p, "Key Noise", 0.0) / 100.0,
            instrument: if K == 3 { pv(p, "Instrument", 0.0) as usize } else { 0 },
        }
    }
    fn polyphony(p: &WindParams) -> usize {
        if p.mono { 1 } else { 16 }
    }
    fn note_on(&mut self, p: &WindParams, sr: f32, note: u8, vel: f32, legato: bool) {
        self.target = midi_to_freq(note as f32);
        if legato {
            return; // trombone slide: glide to the new pitch
        }
        self.freq = self.target;
        self.vel = (1.0 - p.vsens) + p.vsens * vel;
        self.t = 0.0;
        self.noise = Noise(0x2545_F491 ^ (note as u32).wrapping_mul(131));
        self.setup_filters(p, sr);
        self.nbp.set(BiquadKind::BandPass, sr, (self.target * 2.0).clamp(300.0, 8000.0), 2.5, 0.0);
        if !self.env.active() {
            for (i, o) in self.osc.iter_mut().enumerate() {
                o.phase = i as f32 * 0.27;
            }
            self.lp = [Svf::default(); 6];
        }
        // physical models are built for this note; glides bend them from here
        let f = self.target;
        self.model_freq = f;
        self.flutter = 0.0;
        for (i, h) in self.humans.iter_mut().enumerate() {
            *h = Human::new(self.noise.0 ^ (i as u32 + 1).wrapping_mul(0x9E37_79B9));
        }
        // flute: the player shortens the jet in the upper register
        let jet_ratio = 0.55;
        self.spectral = note > 84;
        match K {
            2 => {
                self.reeds[0].reset();
                self.reeds[0].set(f, sr, false, p.bright);
            }
            3 => {
                self.jet.reset();
                self.jet.set(f, sr, jet_ratio);
            }
            4 => {
                self.jet.reset();
                self.jet.set(f, sr, jet_ratio);
                for r in &mut self.reeds[1..] {
                    r.reset();
                }
                self.reeds[1].set(f, sr, true, 0.6); // oboe: conical double reed
                self.reeds[2].set(f, sr, false, 0.5); // clarinet
                self.reeds[3].set(f * 0.5, sr, true, 0.4); // bassoon, octave below
            }
            _ => {}
        }
        // the air column's own noise colour
        let (air_f, air_q) = match K {
            3 => (4200.0, 0.6), // flute: airy, broadband
            2 => (2200.0, 0.9), // clarinet: reedy
            4 => (3000.0, 0.7),
            0 => (3600.0, 0.9), // trumpet mouthpiece hiss
            1 => (2400.0, 0.9),
            _ => (3000.0, 0.8),
        };
        self.air_bp.set(BiquadKind::BandPass, sr, air_f, air_q, 0.0);
        self.air_lp.set(BiquadKind::LowPass, sr, 9000.0, 0.7, 0.0);
        // key pads closing (woodwinds)
        if K == 3 && p.instrument > 0 {
            // stopped pipe: the closed bottom makes it ring at the odd partials,
            // and the breath noise is filtered by the pipe itself (pitched air)
            let q = if p.instrument == 2 { 6.0 } else { 10.0 };
            self.formant[1] = biquad(BiquadKind::BandPass, sr, f.min(sr * 0.4), q, 0.0);
            self.formant[2] = biquad(BiquadKind::BandPass, sr, (3.0 * f).min(sr * 0.4), q * 0.8, 0.0);
            self.mute[0] = biquad(BiquadKind::HighPass, sr, 2200.0, 0.7, 0.0); // tongued "tu"
            self.mute[1] = biquad(BiquadKind::LowPass, sr, 7000.0, 0.7, 0.0);
            self.formant[0] = biquad(BiquadKind::HighPass, sr, 120.0, 0.7, 0.0);
            self.pan_swell = 0.0;
        }
        let pipes = K == 3 && p.instrument > 0;
        self.key_click = if matches!(K, 2 | 3 | 4) && !pipes { p.key_noise * 0.05 * (0.6 + 0.4 * vel) } else { 0.0 };
        self.key_coef = (-1.0 / (0.004 * sr)).exp();
        self.key_hp.set(BiquadKind::BandPass, sr, 1800.0, 1.5, 0.0);
        // low flute notes bloom and die away slowly; the top register speaks short
        let release = if matches!(K, 3 | 4) {
            let below = ((76.0 - note as f32) / 12.0).max(0.0);
            p.release * (1.0 + 1.6 * below + 0.8 * below * below)
        } else {
            p.release
        };
        self.env.set(sr, p.attack, 0.3, 0.85, release);
        self.env.gate_on();
    }
    fn note_off(&mut self, _p: &WindParams) {
        self.env.gate_off();
    }
    fn is_active(&self) -> bool {
        self.env.active()
    }
    fn kill(&mut self) {
        self.env.kill();
    }
    fn render(&mut self, p: &WindParams, sr: f32, bend: f32) -> (f32, f32) {
        self.t += 1.0 / sr;
        self.freq = self.target + (self.freq - self.target) * glide_coef(p.glide, sr);
        let vib_amt = ((self.t - p.vib_delay) / 0.4).clamp(0.0, 1.0) * p.vib_depth * 25.0;
        // lip scoop: brass notes start slightly flat
        let scoop = if K == 0 || K == 1 || K == 5 {
            cents(-p.scoop * 60.0 * (1.0 - 0.5 * self.vel) * (-self.t / 0.035).exp())
        } else {
            1.0
        };
        let env = self.env.next();
        let noise = self.noise.next();
        // breath is never perfectly steady
        self.flutter = (self.flutter * 0.9995 + noise * 0.0012).clamp(-0.06, 0.06);
        let b = env * self.vel * (1.0 + self.flutter);
        let glide = self.freq / self.model_freq.max(1.0);
        let mut pitch = [0.0f32; 6];
        let n_players = if K == 5 { 6 } else { 4 };
        for (i, h) in self.humans.iter_mut().enumerate().take(n_players) {
            pitch[i] = h.tick(sr, p.vib_rate, vib_amt, 2.5) * bend * glide * scoop;
        }
        let f = self.model_freq;
        // waveguide paths shape their own amplitude from breath pressure
        let mut shaped = true;
        let s = match K {
            0 | 1 => {
                shaped = false;
                // brass: brightness grows strongly with dynamics
                let fp = f * pitch[0];
                let raw = self.osc[0].next(Wave::Saw, (fp / sr).min(0.45));
                let cut = fp * (1.2 + 18.0 * b.powf(1.5) * (0.4 + p.bright));
                self.lp[0].set(sr, cut.min(sr * 0.45), 0.2);
                let mut y = self.lp[0].process(raw).lp;
                y = soft_clip(y * (1.0 + 2.5 * b)) * 0.8;
                y = self.formant[0].process(y);
                if p.mute > 0 {
                    let m = self.mute[0].process(y);
                    y = self.mute[1].process(m) * 1.6;
                }
                y + self.nbp.process(noise) * p.breath * 0.05 * b
            }
            2 => {
                // clarinet: reed against a closed cylindrical bore
                let breath = env * (0.5 + 0.35 * self.vel) * (1.0 + self.flutter + noise * 0.12 * p.breath);
                let y = self.reeds[0].tick(breath, pitch[0]);
                self.lp[0].set(sr, (f * (4.0 + 14.0 * p.bright * (0.4 + 0.6 * b))).min(sr * 0.45), 0.1);
                let y = self.formant[0].process(self.lp[0].process(y).lp);
                (y + self.nbp.process(noise) * p.breath * 0.06 * b) * 0.9
            }
            3 if p.instrument > 0 => {
                // pan pipes: a stopped tube blown across its rim
                let andean = p.instrument == 2;
                // the breath swells into the note rather than speaking at once
                let swell_rate = 1.0 / (sr * (0.06 + p.attack * 0.6));
                self.pan_swell += (1.0 - self.pan_swell) * swell_rate;
                let press = env * self.vel * (1.0 + self.flutter * 2.0) * (0.75 + 0.25 * self.pan_swell);
                // players lip into the pitch from below; harder blowing goes sharp
                let scoop_c = if andean { 55.0 } else { 35.0 };
                let scoop = cents(-scoop_c * (1.0 - 0.4 * self.vel) * (-self.t / 0.08).exp());
                let press_c = cents((press - 0.7) * if andean { 22.0 } else { 14.0 });
                // breath vibrato: the nai's wide, throaty vibrato pulses the air as well
                let fp = f * pitch[0] * scoop * press_c;
                let breath_vib = 1.0 + (pitch[0] / (bend * glide).max(1e-6) - 1.0) * 35.0;
                let a = press * breath_vib.clamp(0.6, 1.4);
                let dt = |m: f32| (m * fp / sr).min(0.45);
                let h1 = self.osc[0].next(Wave::Sine, dt(1.0));
                let h2 = self.osc[1].next(Wave::Sine, dt(2.0));
                let h3 = self.osc[2].next(Wave::Sine, dt(3.0));
                let h5 = self.osc[3].next(Wave::Sine, dt(5.0));
                // pressure brightens: the 3rd and 5th partials grow when blown hard
                let o = (0.08 + 0.3 * p.bright) * a.powf(1.5) * if andean { 1.5 } else { 1.0 };
                let tone = h1 + h2 * 0.03 + h3 * o + h5 * o * 0.35 * a;
                // the tone takes a few cycles to build up from the edge-tone
                let build = (self.t * f / 6.0).min(1.0);
                // pipe-filtered breath: hollow, pitched air
                let air_amt = (0.25 + 0.9 * p.breath) * if andean { 1.8 } else { 1.0 };
                let pitched = (self.formant[1].process(noise) * 1.6 + self.formant[2].process(noise) * 0.6) * air_amt;
                // the "tu" of the tongue, plus the edge-tone chiff
                let tu = (-self.t / 0.018).exp() * (0.3 + 0.7 * self.vel);
                let hp = self.mute[0].process(noise);
                let tongue = self.mute[1].process(hp) * tu * (0.15 + 0.5 * p.chiff);
                let chiff = (-self.t / 0.05).exp() * p.chiff;
                let edge = self.nbp.process(noise) * chiff * 0.6;
                let y = (tone * build * 0.55 + pitched * 0.5) * a + (tongue + edge * env) * self.vel;
                self.formant[0].process(y) * 1.5
            }
            3 if !self.spectral => {
                // flute: air jet against the embouchure hole
                let breath = env * (0.82 + 0.13 * self.vel) * (1.0 + self.flutter);
                let chiff = (-self.t / 0.04).exp() * p.chiff;
                let turb = noise * breath * (0.015 + 0.06 * p.breath) + noise * chiff * 0.25;
                self.jet.tick(breath, turb, pitch[0]) * 2.2
            }
            3 => {
                shaped = false;
                // top register: almost a pure tone
                let fp = f * pitch[0];
                let y = self.sines[0].next(Wave::Sine, (fp / sr).min(0.45))
                    + self.sines[1].next(Wave::Sine, (2.0 * fp / sr).min(0.45)) * (0.1 + 0.2 * p.bright * b);
                let chiff = (-self.t / 0.04).exp() * p.chiff * 0.6;
                let breath = self.nbp.process(noise) * (p.breath * 0.25 + chiff);
                self.formant[0].process(y * 0.8 + breath)
            }
            4 => {
                // woodwind section: four modeled players
                let fl = if self.spectral {
                    self.sines[0].next(Wave::Sine, (f * pitch[0] / sr).min(0.45)) * env * 0.5
                } else {
                    let br = env * (0.82 + 0.13 * self.vel) * (1.0 + self.flutter);
                    self.jet.tick(br, noise * br * (0.02 + 0.05 * p.breath), pitch[0]) * 1.5
                };
                let reed_breath = env * (0.5 + 0.35 * self.vel) * (1.0 + self.flutter + noise * 0.1 * p.breath);
                let ob_raw = self.reeds[1].tick(reed_breath, pitch[1]);
                let ob_f = self.formant[0].process(ob_raw);
                let ob = self.formant[1].process(ob_raw * 0.4 + ob_f * 0.6) * 0.7;
                let cl_raw = self.reeds[2].tick(reed_breath, pitch[2]);
                self.lp[1].set(sr, (f * (4.0 + 10.0 * b)).min(sr * 0.45), 0.1);
                let cl = self.lp[1].process(cl_raw).lp;
                let bn_raw = self.reeds[3].tick(reed_breath * 0.95, pitch[3]);
                self.lp[2].set(sr, (f * 0.5 * (3.0 + 6.0 * b)).min(sr * 0.45), 0.15);
                let bn = self.lp[2].process(bn_raw).lp;
                let y = fl * p.mix[0] + ob * p.mix[1] + cl * p.mix[2] * 0.8 + bn * p.mix[3] * 0.9;
                y / (0.6 + p.mix.iter().sum::<f32>() * 0.5) * 1.8
            }
            _ => {
                shaped = false;
                // brass section: 2 trumpets, 2 horns (octave below, darker), 2 trombones (octave below)
                let mut y = 0.0;
                for i in 0..6 {
                    let role = i % 3;
                    let fp = f * pitch[i] * if role == 0 { 1.0 } else { 0.5 };
                    let raw = self.osc[i].next(Wave::Saw, (fp / sr).min(0.45));
                    let (cut, drive) = match role {
                        0 => (fp * (1.5 + 16.0 * b.powf(1.5) * (0.4 + p.bright)), 2.0),
                        1 => (fp * (1.5 + 6.0 * b), 0.5),
                        _ => (fp * (1.5 + 12.0 * b.powf(1.5)), 2.0),
                    };
                    self.lp[i].set(sr, cut.min(sr * 0.45), 0.15);
                    let v = soft_clip(self.lp[i].process(raw).lp * (1.0 + drive * b));
                    y += self.formant[role].process(v) * p.mix[role] * 0.6;
                }
                y / (0.6 + (p.mix[0] + p.mix[1] + p.mix[2]) * 0.5)
            }
        };
        let out = if shaped { s * p.vol * 0.5 } else { s * env * self.vel * p.vol * 0.5 };
        // natural air: steady breath turbulence, a tongued puff at the start, and
        // breath that carries on briefly while the tone dies away on release
        let puff = (-self.t / 0.06).exp() * self.vel;
        let air_amt = p.breath * (0.10 * env + 0.22 * puff * env.max(0.2));
        let air = self.air_lp.process(self.air_bp.process(self.noise.next())) * air_amt;
        let mut extra = air;
        if self.key_click > 1e-5 {
            extra += self.key_hp.process(self.noise.next()) * self.key_click;
            self.key_click *= self.key_coef;
        }
        let out = out + extra * p.vol;
        (out, out)
    }
    fn post(st: &mut WindPost, p: &WindParams, sr: f32, l: f32, r: f32) -> (f32, f32) {
        let size = if p.kind >= 4 { 0.8 } else { 0.55 };
        st.room.process(l, r, sr, size, 0.4, p.room * 0.7)
    }
}

// =============================================================================
// Mallets — xylophone, marimba, vibraphone, glockenspiel (modal bars)
// =============================================================================

pub const XYLOPHONE_PARAMS: &[P] = &[
    P::choice("Model", &["Xylophone", "Marimba", "Vibraphone", "Glockenspiel"], 0),
    P::lin("Mallet Hardness", 0.0, 100.0, 70.0, "%"),
    P::lin("Decay", 10.0, 300.0, 100.0, "%"),
    P::lin("Resonator", 0.0, 100.0, 60.0, "%"),
    P::choice("Tremolo", &["Off", "Slow", "Fast"], 0),
    P::lin("Room", 0.0, 100.0, 25.0, "%"),
    P::lin("Stereo Width", 0.0, 100.0, 70.0, "%"),
    VELOCITY_P,
    P::lin("Volume", -48.0, 6.0, -6.0, "dB"),
];

pub struct MalletParams {
    model: usize,
    hard: f32,
    decay: f32,
    resonator: f32,
    tremolo: usize,
    room: f32,
    width: f32,
    vsens: f32,
    vol: f32,
}

#[derive(Default)]
pub struct MalletVoice {
    active: bool,
    released: bool,
    osc: [Rot; 4],
    amp: [f32; 4],
    e: [f32; 4],
    d: [f32; 4],
    damp: f32,
    dampable: bool,
    click: f32,
    click_coef: f32,
    hp: Biquad,
    noise: Noise,
    pan: (f32, f32),
    gain: f32,
}

#[derive(Default)]
pub struct MalletPost {
    room: Room,
    phase: f32,
}

impl Voice for MalletVoice {
    type Params = MalletParams;
    type Post = MalletPost;

    fn read_params(p: &ParamSet, _sr: f32) -> MalletParams {
        MalletParams {
            model: pv(p, "Model", 0.0) as usize,
            hard: pv(p, "Mallet Hardness", 70.0) / 100.0,
            decay: pv(p, "Decay", 100.0) / 100.0,
            resonator: pv(p, "Resonator", 60.0) / 100.0,
            tremolo: pv(p, "Tremolo", 0.0) as usize,
            room: pv(p, "Room", 25.0) / 100.0,
            width: pv(p, "Stereo Width", 70.0) / 100.0,
            vsens: pv(p, "Velocity", 75.0) / 100.0,
            vol: db_to_gain(pv(p, "Volume", -6.0)),
        }
    }
    fn note_on(&mut self, p: &MalletParams, sr: f32, note: u8, vel: f32, _legato: bool) {
        let f0 = midi_to_freq(note as f32);
        // measured modal frequency ratios of tuned bars
        let (ratios, base_tau): ([f32; 4], f32) = match p.model {
            // e-folding times (T60 ≈ 6.9 × tau): marimba ~2.8 s, vibes ~8 s, glock ~5.5 s, xylo ~1 s
            1 => ([1.0, 3.99, 9.9, 17.2], 0.4),
            2 => ([1.0, 4.0, 10.1, 17.6], 1.2),
            3 => ([1.0, 2.76, 5.40, 8.93], 0.8),
            _ => ([1.0, 3.0, 6.03, 9.86], 0.15),
        };
        let hard = p.hard * (0.4 + 0.6 * vel);
        let shape = [1.0, 0.18 + 0.45 * hard, 0.06 + 0.3 * hard, 0.02 + 0.18 * hard];
        // lower bars ring longer, within realistic limits
        let pitch_scale = 2f32.powf(-(note as f32 - 72.0) / 24.0).min(1.4);
        // without a damper the bar can't be stopped: keep its decay natural
        let max_tau = if p.model == 2 { 3.0 } else { 0.9 };
        let res = if p.model == 3 { 0.0 } else { p.resonator };
        for i in 0..4 {
            let f = f0 * ratios[i];
            self.amp[i] = if f < sr * 0.45 { shape[i] } else { 0.0 };
            self.amp[0] *= 1.0 + if i == 0 { res * 0.6 } else { 0.0 };
            let tau = (base_tau * p.decay * pitch_scale / (1.0 + 0.9 * i as f32) * if i == 0 { 1.0 + res * 0.5 } else { 1.0 })
                .clamp(0.03, max_tau);
            self.d[i] = (-1.0 / (tau * sr)).exp();
            self.e[i] = 1.0;
            self.osc[i].set(f, sr, 0.0);
        }
        let sum: f32 = self.amp.iter().sum();
        for a in &mut self.amp {
            *a /= sum.max(1e-6);
        }
        self.click = hard * vel * 0.5;
        self.click_coef = (-1.0 / (0.002 * sr)).exp();
        self.hp.set(BiquadKind::HighPass, sr, 2500.0 + 3000.0 * hard, 0.7, 0.0);
        self.noise = Noise(0x3C6E_F372 ^ (note as u32).wrapping_mul(613));
        self.gain = (1.0 - p.vsens) + p.vsens * vel;
        self.pan = pan_gains(((note as f32 - 72.0) / 30.0).clamp(-1.0, 1.0) * p.width);
        // vibraphones have a damper pedal; bars without one just ring out
        self.dampable = p.model == 2;
        self.damp = (-1.0 / (0.15 * sr)).exp();
        self.active = true;
        self.released = false;
    }
    fn note_off(&mut self, _p: &MalletParams) {
        self.released = true;
    }
    fn is_active(&self) -> bool {
        self.active
    }
    fn kill(&mut self) {
        self.active = false;
    }
    fn update(&mut self, _p: &MalletParams, _sr: f32) {
        for o in &mut self.osc {
            o.renorm();
        }
        if self.e[0] < 2e-5 {
            self.active = false;
        }
    }
    fn render(&mut self, p: &MalletParams, _sr: f32, _bend: f32) -> (f32, f32) {
        let damping = self.released && self.dampable;
        let mut s = 0.0;
        for i in 0..4 {
            s += self.osc[i].next() * self.amp[i] * self.e[i];
            self.e[i] *= self.d[i];
            if damping {
                self.e[i] *= self.damp;
            }
        }
        let c = self.hp.process(self.noise.next()) * self.click;
        self.click *= self.click_coef;
        let out = (s + c) * self.gain * p.vol * 0.9;
        (out * self.pan.0, out * self.pan.1)
    }
    fn post(st: &mut MalletPost, p: &MalletParams, sr: f32, l: f32, r: f32) -> (f32, f32) {
        let (l, r) = if p.tremolo > 0 {
            // vibraphone motor: rotating discs in the resonators
            let rate = if p.tremolo == 1 { 3.5 } else { 7.0 };
            st.phase = (st.phase + rate / sr) % 1.0;
            let g = 1.0 - 0.4 * (0.5 + 0.5 * (TAU * st.phase).sin());
            (l * g, r * g)
        } else {
            (l, r)
        };
        st.room.process(l, r, sr, 0.6, 0.35, p.room * 0.6)
    }
}

// =============================================================================
// Atmos — evolving atmospheric textures with a large built-in space
// =============================================================================

pub const ATMOS_TEXTURES: &[&str] =
    &["Glass", "Choir", "Wind", "Drone", "Shimmer", "Sci-Fi", "Space", "Horror", "Mystery", "Deep Choir"];

pub const ATMOS_PARAMS: &[P] = &[
    P::choice("Texture", ATMOS_TEXTURES, 0),
    P::lin("Evolution", 0.0, 100.0, 50.0, "%"),
    P::exp("Speed", 0.02, 2.0, 0.15, "Hz"),
    P::lin("Brightness", 0.0, 100.0, 50.0, "%"),
    P::lin("Detune", 0.0, 100.0, 30.0, "%"),
    P::lin("Shimmer", 0.0, 100.0, 35.0, "%"),
    P::lin("Noise", 0.0, 100.0, 15.0, "%"),
    P::lin("Space", 0.0, 100.0, 60.0, "%"),
    P::exp("Attack", 0.01, 8.0, 1.5, "s"),
    P::exp("Release", 0.05, 6.0, 3.0, "s"),
    WIDTH_P,
    P::lin("Volume", -48.0, 6.0, -8.0, "dB"),
];

pub struct AtmosParams {
    texture: usize,
    evolution: f32,
    speed: f32,
    bright: f32,
    detune: f32,
    shimmer: f32,
    noise: f32,
    space: f32,
    attack: f32,
    release: f32,
    width: f32,
    vol: f32,
}

#[derive(Default)]
pub struct AtmosVoice {
    osc: [Osc; 6],
    env: Adsr,
    filt: [Svf; 2],
    form: [Svf; 4],
    wind: [Svf; 2],
    noise: Noise,
    freq: f32,
    vel: f32,
    t: f32,
    lfo: f32,
    lfo_mul: f32,
    ext: [Osc; 4],
    star: f32,
    star_mul: f32,
    star_pan: f32,
    drift: [f32; 2],
}

#[derive(Default)]
pub struct AtmosPost {
    room: Room,
}

impl Voice for AtmosVoice {
    type Params = AtmosParams;
    type Post = AtmosPost;

    fn read_params(p: &ParamSet, _sr: f32) -> AtmosParams {
        AtmosParams {
            texture: pv(p, "Texture", 0.0) as usize,
            evolution: pv(p, "Evolution", 50.0) / 100.0,
            speed: pv(p, "Speed", 0.15),
            bright: pv(p, "Brightness", 50.0) / 100.0,
            detune: pv(p, "Detune", 30.0) / 100.0,
            shimmer: pv(p, "Shimmer", 35.0) / 100.0,
            noise: pv(p, "Noise", 15.0) / 100.0,
            space: pv(p, "Space", 60.0) / 100.0,
            attack: pv(p, "Attack", 1.5),
            release: pv(p, "Release", 3.0),
            width: pv(p, "Stereo Width", 70.0) / 100.0,
            vol: db_to_gain(pv(p, "Volume", -8.0)),
        }
    }
    fn polyphony(_p: &AtmosParams) -> usize {
        10
    }
    fn note_on(&mut self, p: &AtmosParams, sr: f32, note: u8, vel: f32, _legato: bool) {
        self.freq = midi_to_freq(note as f32);
        self.vel = 0.5 + 0.5 * vel;
        self.t = 0.0;
        self.noise = Noise(0x7F4A_7C15 ^ (note as u32).wrapping_mul(977));
        if !self.env.active() {
            for (i, o) in self.osc.iter_mut().enumerate() {
                o.phase = (i as f32 * 0.37 + note as f32 * 0.11) % 1.0;
            }
            self.lfo = (note as f32 * 0.137) % 1.0;
            self.lfo_mul = 0.8 + (note % 7) as f32 * 0.07;
            self.filt = [Svf::default(); 2];
            self.form = [Svf::default(); 4];
            self.wind = [Svf::default(); 2];
            for (i, o) in self.ext.iter_mut().enumerate() {
                o.phase = (i as f32 * 0.61 + note as f32 * 0.07) % 1.0;
            }
            self.star = 0.0;
            self.drift = [0.0; 2];
        }
        self.env.set(sr, p.attack, 1.0, 0.9, p.release);
        self.env.gate_on();
    }
    fn note_off(&mut self, _p: &AtmosParams) {
        self.env.gate_off();
    }
    fn is_active(&self) -> bool {
        self.env.active()
    }
    fn kill(&mut self) {
        self.env.kill();
    }
    fn render(&mut self, p: &AtmosParams, sr: f32, bend: f32) -> (f32, f32) {
        self.t += 1.0 / sr;
        self.lfo = (self.lfo + p.speed * self.lfo_mul / sr) % 1.0;
        let lfo = (TAU * self.lfo).sin();
        let lfo2 = (TAU * (self.lfo * 1.618 + 0.3)).sin();
        let f = self.freq * bend;
        let det = cents(p.detune * 18.0);
        let dt = |m: f32| (f * m / sr).min(0.45);
        let (mut l, mut r) = match p.texture {
            1 => {
                // choir: two saws through morphing vowel formants ("ah" <-> "oo")
                let a = self.osc[0].next(Wave::Saw, dt(1.0 / det));
                let b = self.osc[1].next(Wave::Saw, dt(det));
                let m = 0.5 + 0.5 * lfo * p.evolution;
                let (f1, f2) = (350.0 + 400.0 * m, 800.0 + 450.0 * m);
                for (i, fr) in [f1, f2, f1 * 1.04, f2 * 0.97].into_iter().enumerate() {
                    self.form[i].set(sr, fr, 0.92);
                }
                let la = self.form[0].process(a).bp + self.form[1].process(a).bp * 0.7;
                let rb = self.form[2].process(b).bp + self.form[3].process(b).bp * 0.7;
                (la * 0.7, rb * 0.7)
            }
            2 => {
                // wind: resonant noise tuned to the note
                let n1 = self.noise.next();
                let n2 = self.noise.next();
                self.wind[0].set(sr, (f * (1.0 + 0.02 * lfo)).min(sr * 0.45), 0.985);
                self.wind[1].set(sr, (f * 2.0 * (1.0 + 0.02 * lfo2)).min(sr * 0.45), 0.97);
                let a = self.wind[0].process(n1).bp;
                let b = self.wind[1].process(n2).bp;
                (a * 2.1 + b * 0.7, b * 1.05 + a * 1.4)
            }
            3 => {
                // drone: detuned saw stack with a sub
                let a = self.osc[0].next(Wave::Saw, dt(1.0 / det)) + self.osc[2].next(Wave::Saw, dt(0.5));
                let b = self.osc[1].next(Wave::Saw, dt(det)) + self.osc[3].next(Wave::Sine, dt(0.5)) * 0.8;
                (a * 0.5, b * 0.5)
            }
            4 => {
                // shimmer: octave-stacked sines
                let a = self.osc[0].next(Wave::Sine, dt(1.0)) + self.osc[1].next(Wave::Sine, dt(2.0 * det)) * 0.5;
                let b = self.osc[2].next(Wave::Sine, dt(1.0 / det)) + self.osc[3].next(Wave::Sine, dt(4.0)) * 0.25;
                (a * 0.8, b * 0.8)
            }
            5 => {
                // sci-fi: wandering FM, a ring-modulated metallic layer and a
                // "laser" chirp falling onto the note
                let chirp = 1.0 + 3.0 * (-self.t / 0.09).exp() * p.evolution;
                let ratio = 1.5 + 0.5 * p.evolution * lfo2;
                let m = self.ext[0].next(Wave::Sine, dt(ratio * chirp));
                let idx = (0.15 + 0.6 * p.evolution * (0.5 + 0.5 * lfo)).min(0.8);
                let a = self.osc[0].next(Wave::Sine, dt(chirp * (1.0 + idx * m) / det));
                let b = self.osc[1].next(Wave::Sine, dt(chirp * (1.0 - idx * m) * det));
                let ring = self.osc[2].next(Wave::Triangle, dt(det)) * self.ext[1].next(Wave::Square, dt(2.414));
                let ring = ring * (0.25 + 0.25 * lfo2);
                (a * 0.8 + ring * 0.5, b * 0.8 - ring * 0.5)
            }
            6 => {
                // space: dark weightless pad with distant twinkling stars
                let swell = 0.85 + 0.15 * lfo;
                let a = self.osc[0].next(Wave::Triangle, dt(1.0 / det)) + self.osc[2].next(Wave::Sine, dt(0.5)) * 0.7;
                let b = self.osc[1].next(Wave::Triangle, dt(det)) + self.osc[3].next(Wave::Sine, dt(1.5)) * 0.25;
                let rate = 0.6 + 3.0 * p.evolution;
                if self.star < 1e-3 && (self.noise.next() * 0.5 + 0.5) < rate / sr {
                    self.star = 1.0;
                    let pick = self.noise.next() * 0.5 + 0.5;
                    self.star_mul = [4.0, 6.0, 8.0, 12.0][((pick * 4.0) as usize).min(3)];
                    self.star_pan = self.noise.next();
                }
                let mut sl = 0.0;
                let mut sr_ = 0.0;
                if self.star > 1e-4 {
                    let st = self.ext[0].next(Wave::Sine, dt(self.star_mul)) * self.star * 0.18;
                    sl = st * (1.0 - self.star_pan) * 0.5;
                    sr_ = st * (1.0 + self.star_pan) * 0.5;
                    self.star *= 1.0 - 4.0 / sr;
                }
                (a * 0.75 * swell + sl * 1.3, b * 0.75 * swell + sr_ * 1.3)
            }
            7 => {
                // horror: drifting dissonant cluster (minor 2nd + tritone), a sub and
                // a creaking metallic ring
                for d in &mut self.drift {
                    *d = (*d * 0.99995 + self.noise.next() * 0.0006).clamp(-1.0, 1.0);
                }
                let wob = 1.0 + p.evolution * 0.6;
                let d0 = cents(self.drift[0] * 40.0 * wob);
                let d1 = cents(self.drift[1] * 40.0 * wob);
                let a = self.osc[0].next(Wave::Saw, dt(d0 / det)) + self.osc[1].next(Wave::Saw, dt(16.0 / 15.0 * d1)) * 0.7;
                let b = self.osc[2].next(Wave::Saw, dt(std::f32::consts::SQRT_2 * d1 * det)) * 0.6
                    + self.osc[3].next(Wave::Sine, dt(0.5 * d0)) * 0.8;
                let ring = self.ext[0].next(Wave::Sine, dt(2.76 * d1)) * self.ext[1].next(Wave::Sine, dt(5.43 * d0));
                let creak = ring * 0.35 * (0.5 + 0.5 * lfo2);
                let pulse = 0.8 + 0.2 * (TAU * self.t * (0.7 + 0.5 * self.drift[0])).sin();
                ((a * 0.7 + creak * 1.6) * pulse, (b * 0.8 - creak * 1.6) * pulse)
            }
            8 => {
                // mystery: theremin-like vibrato over a minor-third / fifth haze
                let vib = cents(22.0 * (TAU * self.t * 5.3).sin() * (self.t / 1.5).min(1.0));
                let trem = 0.75 + 0.25 * lfo;
                let a = self.osc[0].next(Wave::Sine, dt(vib)) + self.osc[1].next(Wave::Triangle, dt(1.189 * det)) * 0.4;
                let b = self.osc[2].next(Wave::Sine, dt(1.498 / det)) * 0.45
                    + self.ext[0].next(Wave::Sine, dt(2.0 * 1.414 * vib)) * 0.15 * p.evolution;
                ((a + b * 0.5) * trem * 0.75, (b + a * 0.6) * trem * 0.75)
            }
            9 => {
                // deep choir: four male voices on dark "oh" / "uh" vowels with an
                // octave-below bass voice
                let d2 = det.sqrt();
                let a = self.osc[0].next(Wave::Saw, dt(1.0 / det)) + self.osc[2].next(Wave::Saw, dt(d2));
                let b = self.osc[1].next(Wave::Saw, dt(det)) + self.osc[3].next(Wave::Saw, dt(1.0 / d2));
                let bass = self.ext[0].next(Wave::Saw, dt(0.5 * d2));
                let m = 0.5 + 0.5 * lfo * p.evolution;
                let (f1, f2) = (380.0 + 140.0 * m, 720.0 + 260.0 * m);
                for (i, fr) in [f1, f2, f1 * 1.03, f2 * 0.96].into_iter().enumerate() {
                    self.form[i].set(sr, fr, 0.93);
                }
                let (a, b) = (a + bass * 0.6, b + bass * 0.6);
                let la = self.form[0].process(a).bp + self.form[1].process(a).bp * 0.55;
                let rb = self.form[2].process(b).bp + self.form[3].process(b).bp * 0.55;
                (la * 0.5, rb * 0.5)
            }
            _ => {
                // glass: slightly inharmonic bell partials with slow beating
                let a = self.osc[0].next(Wave::Sine, dt(1.0)) + self.osc[1].next(Wave::Sine, dt(3.01 * det)) * 0.3;
                let b = self.osc[2].next(Wave::Sine, dt(2.0 / det)) * 0.45 + self.osc[3].next(Wave::Sine, dt(4.98)) * 0.15;
                let am = 0.8 + 0.2 * lfo2 * p.evolution;
                ((a + b * 0.6) * am, (b + a * 0.6) * am)
            }
        };
        // slowly appearing octave + fifth shimmer layer
        let sh_env = (self.t / 3.0).min(1.0) * p.shimmer;
        if sh_env > 0.0 {
            let s = self.osc[4].next(Wave::Sine, dt(2.0)) * 0.6 + self.osc[5].next(Wave::Sine, dt(3.0)) * 0.4;
            l += s * sh_env * 0.35;
            r += s * sh_env * 0.35 * (0.6 + 0.4 * lfo);
        }
        let nz = self.noise.next() * p.noise * 0.06;
        let cutoff = (f * (2.0 + p.bright * 24.0) * 2f32.powf(lfo * p.evolution * 1.5)).clamp(60.0, sr * 0.45);
        for flt in &mut self.filt {
            flt.set(sr, cutoff, 0.2);
        }
        l = self.filt[0].process(l + nz).lp;
        r = self.filt[1].process(r + nz).lp;
        let mid = (l + r) * 0.5;
        let side = (l - r) * 0.5 * p.width;
        let g = self.env.next() * self.vel * p.vol * 1.1;
        ((mid + side) * g, (mid - side) * g)
    }
    fn post(st: &mut AtmosPost, p: &AtmosParams, sr: f32, l: f32, r: f32) -> (f32, f32) {
        st.room.process(l, r, sr, 0.95, 0.3, p.space)
    }
}

