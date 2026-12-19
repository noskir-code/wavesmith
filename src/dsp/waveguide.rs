//! Digital-waveguide physical models (after Smith, McIntyre/Schumacher/
//! Woodhouse and Cook's Synthesis ToolKit): self-oscillating bowed strings,
//! reed woodwinds and air-jet flutes, plus a modal body
//! resonator and per-player humanization.
//!
//! Each model is driven by a physical control signal (bow velocity, breath
//! pressure) and *produces* its own tone; the timbre, attack transients and
//! tiny irregularities come from the physics rather than from oscillators.

use std::f32::consts::{PI, TAU};

use super::DelayLine;

const WG_LEN: usize = 8192;

#[derive(Clone, Copy)]
pub struct Rng(pub u32);

impl Rng {
    #[inline]
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

impl Default for Rng {
    fn default() -> Self {
        Rng(0xA341_316C)
    }
}

/// One-pole DC blocker.
#[derive(Clone, Copy, Default)]
struct DcBlock {
    x1: f32,
    y1: f32,
}

impl DcBlock {
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + 0.995 * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

// ---------------------------------------------------------------------------
// Bowed string
// ---------------------------------------------------------------------------

/// Bowed string: two delay lines (nut side / bridge side of the bow) and a
/// stick–slip friction table. Produces Helmholtz motion with natural scratch,
/// pressure-dependent brightness and realistic attack transients.
pub struct BowedString {
    neck: DelayLine,
    bridge: DelayLine,
    lp: f32,
    pole: f32,
    base: f32,
    beta: f32,
    slope: f32,
    loss: f32,
}

impl Default for BowedString {
    fn default() -> Self {
        Self { neck: DelayLine::new(WG_LEN), bridge: DelayLine::new(WG_LEN), lp: 0.0, pole: 0.6, base: 100.0, beta: 0.127, slope: 3.0, loss: 0.95 }
    }
}

impl BowedString {
    /// `position` 0..1 (bow position along the string), `pressure` 0..1.
    pub fn set(&mut self, freq: f32, sr: f32, position: f32, pressure: f32) {
        self.pole = (0.75 - 0.2 * 22050.0 / sr).max(0.05);
        // loop delay minus the delay of the string filter
        // loop delay minus the string filter's delay (+1.2 samples measured junction correction)
        let period = sr / freq;
        self.base = (period + 0.2 + 12.0 / period - self.pole / (1.0 - self.pole)).max(4.0);
        self.beta = 0.08 + position.clamp(0.0, 1.0) * 0.12;
        self.set_pressure(pressure);
    }
    /// Loop loss per round trip (0.95 bowed; close to 1 for a free pizzicato string).
    pub fn set_loss(&mut self, loss: f32) {
        self.loss = loss.clamp(0.5, 0.9999);
    }
    pub fn set_pressure(&mut self, pressure: f32) {
        self.slope = 5.0 - 4.0 * pressure.clamp(0.0, 1.0);
    }
    pub fn reset(&mut self) {
        self.neck.clear();
        self.bridge.clear();
        self.lp = 0.0;
    }
    /// Injects a pluck (pizzicato) displacement into the string.
    pub fn pluck(&mut self, shape: &[f32]) {
        for &x in shape {
            self.neck.write(x * 0.5);
            self.bridge.write(x * 0.5);
        }
    }
    /// `bow_vel`: bow velocity (signed); `pitch`: frequency multiplier.
    #[inline]
    pub fn tick(&mut self, bow_vel: f32, pitch: f32) -> f32 {
        let total = self.base / pitch;
        let nut_out = self.neck.read((total * (1.0 - self.beta)).max(1.0));
        let bridge_out = self.bridge.read((total * self.beta).max(1.0));
        self.lp = self.loss * (1.0 - self.pole) * bridge_out + self.pole * self.lp;
        let bridge_refl = -self.lp;
        let nut_refl = -nut_out;
        let string_vel = bridge_refl + nut_refl;
        let dv = bow_vel - string_vel;
        // friction curve: sticks at low relative velocity, slips above
        let f = ((dv * self.slope).abs() + 0.75).powi(-4).min(1.0);
        let new_vel = if bow_vel != 0.0 { dv * f } else { 0.0 };
        self.neck.write(bridge_refl + new_vel);
        self.bridge.write(nut_refl + new_vel);
        bridge_out
    }
}

// ---------------------------------------------------------------------------
// Reed woodwinds
// ---------------------------------------------------------------------------

/// Single/double reed coupled to a bore. `conical = false` gives a closed
/// cylinder (clarinet: odd harmonics); `true` approximates a conical bore
/// (oboe, bassoon: all harmonics).
pub struct ReedBore {
    bore: DelayLine,
    z1: f32,
    len: f32,
    conical: bool,
    offset: f32,
    slope: f32,
    dc: DcBlock,
}

impl Default for ReedBore {
    fn default() -> Self {
        Self { bore: DelayLine::new(WG_LEN), z1: 0.0, len: 100.0, conical: false, offset: 0.7, slope: -0.3, dc: DcBlock::default() }
    }
}

impl ReedBore {
    pub fn set(&mut self, freq: f32, sr: f32, conical: bool, stiffness: f32) {
        self.conical = conical;
        // round trip: closed cylinder needs half the period (with inversion)
        // one-zero loop filter adds half a sample of delay
        self.len = if conical { sr / freq - 0.5 } else { 0.5 * sr / freq - 0.5 };
        self.len = self.len.max(2.0);
        self.offset = 0.7;
        self.slope = -0.25 - 0.15 * stiffness.clamp(0.0, 1.0);
    }
    pub fn reset(&mut self) {
        self.bore.clear();
        self.z1 = 0.0;
        self.dc = DcBlock::default();
    }
    /// `breath`: mouth pressure (0..~1).
    #[inline]
    pub fn tick(&mut self, breath: f32, pitch: f32) -> f32 {
        let out = self.bore.read((self.len / pitch).max(1.0));
        let filtered = 0.5 * (out + self.z1);
        self.z1 = out;
        let refl = if self.conical { 0.95 } else { -0.95 };
        let pdiff = refl * filtered - breath;
        let reed = (self.offset + self.slope * pdiff).clamp(-1.0, 1.0);
        let x = breath + pdiff * reed;
        self.bore.write(if self.conical { self.dc.tick(x) } else { x });
        out
    }
}

// ---------------------------------------------------------------------------
// Flute (air jet)
// ---------------------------------------------------------------------------

pub struct AirJet {
    bore: DelayLine,
    jet: DelayLine,
    lp: f32,
    pole: f32,
    dc: DcBlock,
    len: f32,
    jet_ratio: f32,
}

impl Default for AirJet {
    fn default() -> Self {
        Self { bore: DelayLine::new(WG_LEN), jet: DelayLine::new(WG_LEN), lp: 0.0, pole: 0.6, dc: DcBlock::default(), len: 100.0, jet_ratio: 0.32 }
    }
}

impl AirJet {
    pub fn set(&mut self, freq: f32, sr: f32, jet_ratio: f32) {
        self.pole = (0.7 - 0.1 * 22050.0 / sr).max(0.05);
        // measured tuning error of the jet/bore interaction (cents vs note)
        let note = 69.0 + 12.0 * (freq / 440.0).log2();
        let err = if note <= 72.0 { -13.0 + (note - 60.0) * 0.92 } else { -2.0 + (note - 72.0) * 2.75 };
        let corr = 2f32.powf(err / 1200.0);
        self.len = ((sr / freq - self.pole / (1.0 - self.pole) - 1.0) * corr).max(4.0);
        self.jet_ratio = jet_ratio.clamp(0.08, 0.6);
    }
    pub fn reset(&mut self) {
        self.bore.clear();
        self.jet.clear();
        self.lp = 0.0;
        self.dc = DcBlock::default();
    }
    /// `breath`: jet pressure; `turbulence`: noise added to the jet.
    #[inline]
    pub fn tick(&mut self, breath: f32, turbulence: f32, pitch: f32) -> f32 {
        let len = self.len / pitch;
        let out = self.bore.read(len.max(1.0));
        self.lp = (1.0 - self.pole) * out + self.pole * self.lp;
        let temp = self.dc.tick(self.lp);
        let pd = breath + turbulence - 0.5 * temp;
        let jd = self.jet.read((len * self.jet_ratio).max(1.0));
        self.jet.write(pd);
        let jt = (jd * (jd * jd - 1.0)).clamp(-1.0, 1.0);
        self.bore.write(jt + 0.5 * temp);
        out * 0.3
    }
}

// ---------------------------------------------------------------------------
// Modal body
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct Mode {
    b0: f32,
    a1: f32,
    a2: f32,
    y1: f32,
    y2: f32,
}

/// Instrument body / soundboard as a bank of damped resonances. The
/// characteristic modes are given; extra modes are spread pseudo-randomly
/// (different seed per channel gives natural stereo decorrelation).
pub struct ModalBody {
    modes: [Mode; 24],
    n: usize,
    direct: f32,
    wet: f32,
    norm: f32,
}

impl Default for ModalBody {
    fn default() -> Self {
        Self { modes: [Mode::default(); 24], n: 0, direct: 1.0, wet: 0.0, norm: 1.0 }
    }
}

impl ModalBody {
    /// `main`: (freq, Q, gain). `extra`: number of random modes in `range` Hz.
    pub fn build(&mut self, sr: f32, main: &[(f32, f32, f32)], extra: usize, range: (f32, f32), q: f32, seed: u32) {
        let mut rng = Rng(seed | 1);
        let mut n = 0;
        let add = |f: f32, q: f32, g: f32, n: &mut usize, modes: &mut [Mode; 24]| {
            if *n >= 24 || f >= sr * 0.45 {
                return;
            }
            let r = (-PI * f / (q * sr)).exp();
            let w = TAU * f / sr;
            modes[*n] = Mode { b0: (1.0 - r * r) * g, a1: -2.0 * r * w.cos(), a2: r * r, y1: 0.0, y2: 0.0 };
            *n += 1;
        };
        for &(f, q, g) in main {
            add(f, q, g, &mut n, &mut self.modes);
        }
        for _ in 0..extra {
            let t = rng.next() * 0.5 + 0.5;
            let f = range.0 * (range.1 / range.0).powf(t);
            let g = 0.25 + 0.5 * (rng.next() * 0.5 + 0.5);
            add(f, q * (0.7 + 0.6 * (rng.next() * 0.5 + 0.5)), g, &mut n, &mut self.modes);
        }
        self.n = n;
        self.norm = 2.0 / (n.max(1) as f32).sqrt();
    }
    pub fn set_mix(&mut self, direct: f32, wet: f32) {
        self.direct = direct;
        self.wet = wet;
    }
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let mut s = 0.0;
        for m in &mut self.modes[..self.n] {
            let y = m.b0 * x - m.a1 * m.y1 - m.a2 * m.y2;
            m.y2 = m.y1;
            m.y1 = y;
            s += y;
        }
        // modes add up near their peaks: normalize so the body colours the
        // sound without overpowering it
        x * self.direct + s * self.wet * self.norm
    }
}

// ---------------------------------------------------------------------------
// Humanization
// ---------------------------------------------------------------------------

/// Per-player imperfections: slow pitch drift, irregular vibrato rate and depth.
#[derive(Clone, Copy, Default)]
pub struct Human {
    rng: Rng,
    drift: f32,
    vib_phase: f32,
    rate_wander: f32,
    depth_wander: f32,
}

impl Human {
    pub fn new(seed: u32) -> Self {
        let mut rng = Rng(seed | 1);
        let p = rng.next() * 0.5 + 0.5;
        Self { rng, drift: rng.next() * 2.0, vib_phase: p, rate_wander: 0.0, depth_wander: 0.0 }
    }
    /// Returns a pitch multiplier. `vib_cents`: current vibrato depth.
    #[inline]
    pub fn tick(&mut self, sr: f32, vib_rate: f32, vib_cents: f32, drift_cents: f32) -> f32 {
        // slow random walks (stay bounded)
        self.drift = (self.drift * 0.99998 + self.rng.next() * 0.004).clamp(-1.0, 1.0);
        self.rate_wander = (self.rate_wander * 0.9999 + self.rng.next() * 0.0015).clamp(-0.15, 0.15);
        self.depth_wander = (self.depth_wander * 0.9999 + self.rng.next() * 0.002).clamp(-0.3, 0.3);
        self.vib_phase = (self.vib_phase + vib_rate * (1.0 + self.rate_wander) / sr) % 1.0;
        let vib = (TAU * self.vib_phase).sin() * vib_cents * (1.0 + self.depth_wander);
        2f32.powf((vib + self.drift * drift_cents) / 1200.0)
    }
}

// ---------------------------------------------------------------------------
// Sympathetic strings
// ---------------------------------------------------------------------------

const SYMP_MAX: usize = 12;

/// Undamped strings that resonate with what is played (open strings of a
/// violin/guitar, the undamped strings of a piano). Each string is a lossy
/// tuned comb excited weakly through the bridge.
pub struct Sympathetic {
    combs: Vec<DelayLine>,
    len: [f32; SYMP_MAX],
    gain: [f32; SYMP_MAX],
    lp: [f32; SYMP_MAX],
    n: usize,
}

impl Default for Sympathetic {
    fn default() -> Self {
        Self { combs: (0..SYMP_MAX).map(|_| DelayLine::new(4096)).collect(), len: [100.0; SYMP_MAX], gain: [0.0; SYMP_MAX], lp: [0.0; SYMP_MAX], n: 0 }
    }
}

impl Sympathetic {
    /// Tunes the strings to MIDI notes; `t60` = ring time in seconds.
    pub fn tune(&mut self, sr: f32, notes: &[u8], t60: f32) {
        self.n = notes.len().min(SYMP_MAX);
        for (i, &n) in notes.iter().take(SYMP_MAX).enumerate() {
            let f = 440.0 * 2f32.powf((n as f32 - 69.0) / 12.0);
            // the loop low-pass adds ~0.43 samples of delay
            self.len[i] = (sr / f - 0.43).clamp(2.0, 4000.0);
            self.gain[i] = 10f32.powf(-3.0 / (t60.max(0.1) * f));
            self.combs[i].clear();
            self.lp[i] = 0.0;
        }
    }
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        if self.n == 0 {
            return 0.0;
        }
        // only a small part of the bridge motion reaches the other strings
        let input = x * 0.04;
        let mut sum = 0.0;
        for i in 0..self.n {
            let y = self.combs[i].read(self.len[i]);
            self.lp[i] = y * 0.7 + self.lp[i] * 0.3;
            self.combs[i].write(input + self.lp[i] * self.gain[i]);
            sum += y;
        }
        sum * 2.5 / (self.n as f32).sqrt()
    }
}
