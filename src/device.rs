//! Common abstraction for everything that processes audio inside a track:
//! built-in instruments/effects, VST2 plugins and VST3 plugins.
//!
//! A device is split in two halves:
//! * a [`Processor`], owned by the realtime audio graph,
//! * a [`DeviceControl`], shared with the UI thread (parameters, editor, state).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Transport/timing information handed to processors every block.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProcessCtx {
    pub sample_rate: f32,
    pub tempo: f64,
    pub playing: bool,
    pub pos_samples: i64,
    pub pos_beats: f64,
    pub sig_num: u32,
    pub sig_den: u32,
}

/// A short MIDI message positioned inside the current block.
#[derive(Clone, Copy, Debug)]
pub struct MidiEvent {
    pub offset: u32,
    pub data: [u8; 3],
}

#[allow(dead_code)]
impl MidiEvent {
    pub fn note_on(offset: u32, ch: u8, key: u8, vel: u8) -> Self {
        Self { offset, data: [0x90 | (ch & 15), key & 127, vel & 127] }
    }
    pub fn note_off(offset: u32, ch: u8, key: u8) -> Self {
        Self { offset, data: [0x80 | (ch & 15), key & 127, 0] }
    }
    pub fn all_notes_off(offset: u32) -> Self {
        Self { offset, data: [0xB0, 123, 0] }
    }
}

/// Realtime half of a device.
pub trait Processor: Send {
    /// Called (outside the audio thread) before processing starts or when the
    /// sample rate changes.
    fn prepare(&mut self, sample_rate: f32, max_block: usize);
    /// Process stereo audio in place. Instruments add their output to the
    /// buffers, effects transform them.
    fn process(&mut self, ctx: &ProcessCtx, midi: &[MidiEvent], left: &mut [f32], right: &mut [f32]);
    /// Silence all sounding voices (transport stop / seek / loop wrap).
    fn all_notes_off(&mut self) {}
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ParamInfo {
    pub name: String,
    pub default: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceFormat {
    Builtin,
    Vst2,
    Vst3,
}

impl std::fmt::Display for DeviceFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            DeviceFormat::Builtin => "Built-in",
            DeviceFormat::Vst2 => "VST2",
            DeviceFormat::Vst3 => "VST3",
        })
    }
}

/// UI-side half of a device. All parameter values are normalized to 0..1.
pub trait DeviceControl: Send + Sync {
    fn name(&self) -> String;
    fn format(&self) -> DeviceFormat;
    #[allow(dead_code)]
    fn is_instrument(&self) -> bool;
    fn param_count(&self) -> usize;
    fn param_info(&self, index: usize) -> ParamInfo;
    fn get_param(&self, index: usize) -> f32;
    fn set_param(&self, index: usize, value: f32);
    fn param_display(&self, index: usize) -> String;
    fn bypassed(&self) -> bool;
    fn set_bypassed(&self, bypass: bool);
    fn save_state(&self) -> Vec<u8>;
    fn load_state(&self, data: &[u8]);
    fn has_editor(&self) -> bool {
        false
    }
    /// Opens the native plugin editor. Must be called from the UI thread.
    fn open_editor(&self) -> Result<(), String> {
        Err("This device has no native editor".into())
    }
    fn close_editor(&self) {}
    fn editor_open(&self) -> bool {
        false
    }
    /// Periodic UI-thread idle call (editor redraws, run loops, ...).
    fn idle(&self) {}
    /// Downcasting support for device-specific features (e.g. sampler sample loading).
    fn as_any(&self) -> &dyn std::any::Any;
}

/// A complete device instance.
pub struct Device {
    pub processor: Box<dyn Processor>,
    pub control: Arc<dyn DeviceControl>,
}

/// Lock-free f32 cell.
#[derive(Default)]
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    #[inline]
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    #[inline]
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed)
    }
    /// Stores the maximum of the current and given value.
    #[inline]
    pub fn max(&self, v: f32) {
        let mut cur = self.0.load(Ordering::Relaxed);
        while v > f32::from_bits(cur) {
            match self.0.compare_exchange_weak(cur, v.to_bits(), Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => break,
                Err(x) => cur = x,
            }
        }
    }
    #[inline]
    pub fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0f32.to_bits(), Ordering::Relaxed))
    }
}

/// Describes one parameter of a built-in device, with a mapping from the
/// normalized value to a plain value for display and DSP.
#[derive(Clone, Copy, Debug)]
pub struct BuiltinParam {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
    pub curve: Curve,
}

#[derive(Clone, Copy, Debug)]
pub enum Curve {
    Linear,
    /// Exponential mapping (frequencies, times). Requires min > 0.
    Exp,
    /// Discrete choices: the plain value is rounded to an integer index.
    Choice(&'static [&'static str]),
}

impl BuiltinParam {
    pub const fn lin(name: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> Self {
        Self { name, min, max, default, unit, curve: Curve::Linear }
    }
    pub const fn exp(name: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> Self {
        Self { name, min, max, default, unit, curve: Curve::Exp }
    }
    pub const fn choice(name: &'static str, options: &'static [&'static str], default: usize) -> Self {
        Self {
            name,
            min: 0.0,
            max: (options.len() - 1) as f32,
            default: default as f32,
            unit: "",
            curve: Curve::Choice(options),
        }
    }
    pub fn to_plain(&self, n: f32) -> f32 {
        let n = n.clamp(0.0, 1.0);
        match self.curve {
            Curve::Linear => self.min + (self.max - self.min) * n,
            Curve::Exp => self.min * (self.max / self.min).powf(n),
            Curve::Choice(_) => (self.min + (self.max - self.min) * n).round(),
        }
    }
    pub fn to_norm(&self, p: f32) -> f32 {
        let v = match self.curve {
            Curve::Linear | Curve::Choice(_) => (p - self.min) / (self.max - self.min),
            Curve::Exp => (p / self.min).ln() / (self.max / self.min).ln(),
        };
        if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
    }
    pub fn display(&self, n: f32) -> String {
        let p = self.to_plain(n);
        match self.curve {
            Curve::Choice(opts) => opts.get(p as usize).copied().unwrap_or("?").to_string(),
            _ => {
                if p.abs() >= 1000.0 && self.unit == "Hz" {
                    format!("{:.2} kHz", p / 1000.0)
                } else if p.abs() >= 100.0 {
                    format!("{:.0} {}", p, self.unit)
                } else if p.abs() >= 10.0 {
                    format!("{:.1} {}", p, self.unit)
                } else {
                    format!("{:.2} {}", p, self.unit)
                }
            }
        }
    }
}

/// Parameter storage for built-in devices: shared between the UI and the
/// realtime processor through atomics.
pub struct ParamSet {
    pub defs: &'static [BuiltinParam],
    values: Vec<AtomicF32>,
    pub bypass: AtomicBool,
}

impl ParamSet {
    pub fn new(defs: &'static [BuiltinParam]) -> Arc<Self> {
        Arc::new(Self {
            defs,
            values: defs.iter().map(|d| AtomicF32::new(d.to_norm(d.default))).collect(),
            bypass: AtomicBool::new(false),
        })
    }
    #[inline]
    pub fn norm(&self, i: usize) -> f32 {
        self.values[i].get()
    }
    /// Plain (denormalized) value of parameter `i`.
    #[inline]
    pub fn get(&self, i: usize) -> f32 {
        self.defs[i].to_plain(self.values[i].get())
    }
    pub fn set_norm(&self, i: usize, v: f32) {
        if let Some(a) = self.values.get(i) {
            a.set(v.clamp(0.0, 1.0));
        }
    }
    pub fn save(&self) -> Vec<u8> {
        self.values.iter().flat_map(|v| v.get().to_le_bytes()).collect()
    }
    pub fn load(&self, data: &[u8]) {
        for (i, chunk) in data.chunks_exact(4).enumerate() {
            if i < self.values.len() {
                self.values[i].set(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            }
        }
    }
}

/// Generic [`DeviceControl`] implementation for built-in devices.
#[allow(dead_code)]
pub struct BuiltinControl {
    pub name: String,
    pub instrument: bool,
    pub params: Arc<ParamSet>,
    /// Extra device-specific shared data (e.g. sampler sample slot).
    pub extra: Option<Arc<dyn std::any::Any + Send + Sync>>,
}

impl DeviceControl for BuiltinControl {
    fn name(&self) -> String {
        self.name.clone()
    }
    fn format(&self) -> DeviceFormat {
        DeviceFormat::Builtin
    }
    fn is_instrument(&self) -> bool {
        self.instrument
    }
    fn param_count(&self) -> usize {
        self.params.defs.len()
    }
    fn param_info(&self, index: usize) -> ParamInfo {
        let d = &self.params.defs[index];
        ParamInfo { name: d.name.to_string(), default: d.to_norm(d.default) }
    }
    fn get_param(&self, index: usize) -> f32 {
        self.params.norm(index)
    }
    fn set_param(&self, index: usize, value: f32) {
        self.params.set_norm(index, value)
    }
    fn param_display(&self, index: usize) -> String {
        self.params.defs[index].display(self.params.norm(index))
    }
    fn bypassed(&self) -> bool {
        self.params.bypass.load(Ordering::Relaxed)
    }
    fn set_bypassed(&self, bypass: bool) {
        self.params.bypass.store(bypass, Ordering::Relaxed)
    }
    fn save_state(&self) -> Vec<u8> {
        self.params.save()
    }
    fn load_state(&self, data: &[u8]) {
        self.params.load(data)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub fn db_to_gain(db: f32) -> f32 {
    if db <= -96.0 { 0.0 } else { 10f32.powf(db / 20.0) }
}

pub fn gain_to_db(g: f32) -> f32 {
    if g <= 0.0000159 { -96.0 } else { 20.0 * g.log10() }
}
