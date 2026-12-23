//! Instrument presets: factory banks for every built-in instrument, plus
//! user presets saved as JSON in the config directory.
//!
//! A preset lists *plain* parameter values by parameter name; parameters it
//! does not mention are reset to their defaults when it is loaded. All factory
//! sounds are original Wavesmith designs.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::device::{BuiltinControl, DeviceControl};

pub struct Preset {
    pub name: &'static str,
    pub category: &'static str,
    pub values: &'static [(&'static str, f32)],
}

macro_rules! bank {
    ($( $cat:literal / $name:literal : { $( $p:literal = $v:expr ),* $(,)? } ),* $(,)?) => {
        &[ $( Preset { name: $name, category: $cat, values: &[ $( ($p, $v as f32) ),* ] } ),* ]
    };
}

// Wave indices used by the oscillator choice parameters.
const SAW: f32 = 0.0;
const SQUARE: f32 = 1.0;
const TRIANGLE: f32 = 2.0;
const SINE: f32 = 3.0;

/// Factory presets of a built-in instrument (by device id).
pub fn factory(id: &str) -> &'static [Preset] {
    match id {
        "superpad" => SUPER_PAD,
        "synth" => SMITH_SYNTH,
        "trios" => TRI_OSC,
        "ekeys" => E_KEYS,
        "bassbox" => BASS_BOX,
        "fmop" => FM_OPERATOR,
        "organ" => ORGAN,
        "pluck" => PLUCK,
        "drums" => DRUMS,
        "worldperc" | "orchperc" | "ethnicperc" => PERCUSSION,
        "sampler" => SAMPLER,
        "grandpiano" => GRAND_PIANO,
        "uprightpiano" => UPRIGHT_PIANO,
        "acgtr" => ACOUSTIC_GUITAR,
        "elgtr" => ELECTRIC_GUITAR,
        "bassgtr" => BASS_GUITAR,
        "violin" => VIOLIN,
        "cello" => CELLO,
        "strings" => STRING_SECTION,
        "trumpet" => TRUMPET,
        "trombone" => TROMBONE,
        "brass" => BRASS_SECTION,
        "clarinet" => CLARINET,
        "flute" => FLUTE,
        "woodwinds" => WOODWIND_SECTION,
        "xylophone" => MALLETS,
        "atmos" => ATMOS,
        "lofi" => LOFI,
        "wah" => WAH,
        "formant" => FORMANT,
        "ladder" => LADDER,
        _ => &[],
    }
}

// ---------------------------------------------------------------------------
// Super Pad — full bank: pads, strings, sweeps, atmospheres, leads, stabs,
// plucks, basses and keys.
// ---------------------------------------------------------------------------

pub static SUPER_PAD: &[Preset] = bank! {
    "Pads" / "Warm Blanket": { "Detune" = 30, "Unison Mix" = 65, "Stereo Width" = 85, "Sub" = 25, "Cutoff" = 1800, "Resonance" = 10, "Filter Env" = 10, "Attack" = 0.9, "Decay" = 2.0, "Sustain" = 85, "Release" = 2.5, "Chorus" = 45, "Volume" = -12 },
    "Pads" / "Glass Horizon": { "Detune" = 22, "Unison Mix" = 55, "Stereo Width" = 100, "Sub" = 0, "Cutoff" = 7500, "Resonance" = 25, "Filter Env" = 15, "Attack" = 1.2, "Decay" = 3.0, "Sustain" = 75, "Release" = 3.5, "Chorus" = 70, "Volume" = -14 },
    "Pads" / "Velvet Dusk": { "Detune" = 40, "Unison Mix" = 75, "Stereo Width" = 90, "Sub" = 30, "Cutoff" = 1100, "Resonance" = 18, "Filter Env" = 25, "Attack" = 1.6, "Decay" = 2.5, "Sustain" = 80, "Release" = 3.0, "Chorus" = 55, "Volume" = -11 },
    "Pads" / "Analog Cloud": { "Detune" = 45, "Unison Mix" = 80, "Stereo Width" = 95, "Sub" = 15, "Cutoff" = 2600, "Resonance" = 20, "Filter Env" = 0, "Attack" = 0.7, "Decay" = 1.5, "Sustain" = 90, "Release" = 2.2, "Chorus" = 60, "Volume" = -13 },
    "Pads" / "Soft Focus": { "Detune" = 18, "Unison Mix" = 45, "Stereo Width" = 70, "Sub" = 20, "Cutoff" = 900, "Resonance" = 5, "Filter Env" = 20, "Attack" = 0.5, "Decay" = 1.8, "Sustain" = 85, "Release" = 1.8, "Chorus" = 35, "Volume" = -10 },
    "Pads" / "Polar Night": { "Detune" = 55, "Unison Mix" = 90, "Stereo Width" = 100, "Sub" = 35, "Cutoff" = 650, "Resonance" = 30, "Filter Env" = 35, "Attack" = 2.5, "Decay" = 4.0, "Sustain" = 70, "Release" = 5.0, "Chorus" = 65, "Volume" = -11 },
    "Pads" / "Golden Hour": { "Detune" = 28, "Unison Mix" = 60, "Stereo Width" = 80, "Sub" = 10, "Cutoff" = 4200, "Resonance" = 12, "Filter Env" = -15, "Attack" = 0.8, "Decay" = 2.0, "Sustain" = 90, "Release" = 2.8, "Chorus" = 50, "Volume" = -14 },
    "Pads" / "Deep Space": { "Detune" = 65, "Unison Mix" = 85, "Stereo Width" = 100, "Sub" = 45, "Cutoff" = 480, "Resonance" = 40, "Filter Env" = 45, "Attack" = 3.5, "Decay" = 5.0, "Sustain" = 75, "Release" = 7.0, "Chorus" = 80, "Volume" = -10 },
    "Pads" / "Classic Supersaw Pad": { "Detune" = 50, "Unison Mix" = 85, "Stereo Width" = 90, "Sub" = 20, "Cutoff" = 3500, "Resonance" = 15, "Filter Env" = 20, "Attack" = 0.6, "Decay" = 1.5, "Sustain" = 80, "Release" = 2.0, "Chorus" = 40, "Volume" = -13 },

    "Strings" / "Silk Strings": { "Detune" = 20, "Unison Mix" = 60, "Stereo Width" = 80, "Sub" = 0, "Cutoff" = 3200, "Resonance" = 8, "Filter Env" = 15, "Attack" = 0.35, "Decay" = 1.0, "Sustain" = 90, "Release" = 1.2, "Chorus" = 60, "Volume" = -13 },
    "Strings" / "Hall Ensemble": { "Detune" = 25, "Unison Mix" = 70, "Stereo Width" = 100, "Sub" = 10, "Cutoff" = 2400, "Resonance" = 6, "Filter Env" = 10, "Attack" = 0.5, "Decay" = 1.2, "Sustain" = 95, "Release" = 1.8, "Chorus" = 75, "Volume" = -13 },
    "Strings" / "Vintage String Machine": { "Detune" = 35, "Unison Mix" = 80, "Stereo Width" = 75, "Sub" = 0, "Cutoff" = 1900, "Resonance" = 0, "Filter Env" = 0, "Attack" = 0.25, "Decay" = 0.8, "Sustain" = 100, "Release" = 0.9, "Chorus" = 90, "Volume" = -12 },
    "Strings" / "Pizzicato Ensemble": { "Detune" = 15, "Unison Mix" = 50, "Stereo Width" = 80, "Sub" = 0, "Cutoff" = 1500, "Resonance" = 10, "Filter Env" = 55, "Attack" = 0.002, "Decay" = 0.25, "Sustain" = 0, "Release" = 0.25, "Chorus" = 40, "Volume" = -9 },

    "Sweeps" / "Slow Sweep": { "Detune" = 40, "Unison Mix" = 75, "Stereo Width" = 90, "Sub" = 15, "Cutoff" = 250, "Resonance" = 45, "Filter Env" = 80, "Attack" = 3.0, "Decay" = 6.0, "Sustain" = 30, "Release" = 4.0, "Chorus" = 50, "Volume" = -11 },
    "Sweeps" / "Rising Tide": { "Detune" = 35, "Unison Mix" = 70, "Stereo Width" = 100, "Sub" = 25, "Cutoff" = 180, "Resonance" = 55, "Filter Env" = 95, "Attack" = 5.0, "Decay" = 8.0, "Sustain" = 60, "Release" = 4.5, "Chorus" = 55, "Volume" = -11 },
    "Sweeps" / "Filter Bloom": { "Detune" = 30, "Unison Mix" = 65, "Stereo Width" = 85, "Sub" = 10, "Cutoff" = 400, "Resonance" = 60, "Filter Env" = 70, "Attack" = 1.5, "Decay" = 3.0, "Sustain" = 40, "Release" = 2.5, "Chorus" = 45, "Volume" = -12 },
    "Sweeps" / "Closing Door": { "Detune" = 40, "Unison Mix" = 75, "Stereo Width" = 90, "Sub" = 20, "Cutoff" = 9000, "Resonance" = 35, "Filter Env" = -85, "Attack" = 0.5, "Decay" = 5.0, "Sustain" = 20, "Release" = 2.5, "Chorus" = 40, "Volume" = -14 },

    "Atmospheres" / "Nebula": { "Detune" = 80, "Unison Mix" = 95, "Stereo Width" = 100, "Sub" = 20, "Cutoff" = 900, "Resonance" = 50, "Filter Env" = 30, "Attack" = 4.0, "Decay" = 6.0, "Sustain" = 70, "Release" = 8.0, "Chorus" = 100, "Volume" = -12 },
    "Atmospheres" / "Breathing Room": { "Detune" = 25, "Unison Mix" = 50, "Stereo Width" = 100, "Sub" = 0, "Cutoff" = 600, "Resonance" = 70, "Filter Env" = 40, "Attack" = 2.0, "Decay" = 3.5, "Sustain" = 50, "Release" = 6.0, "Chorus" = 85, "Volume" = -13 },
    "Atmospheres" / "Dark Matter": { "Detune" = 90, "Unison Mix" = 100, "Stereo Width" = 100, "Sub" = 60, "Cutoff" = 300, "Resonance" = 35, "Filter Env" = 20, "Attack" = 3.0, "Decay" = 5.0, "Sustain" = 85, "Release" = 7.0, "Chorus" = 70, "Volume" = -10 },
    "Atmospheres" / "Shimmer Veil": { "Detune" = 12, "Unison Mix" = 40, "Stereo Width" = 100, "Sub" = 0, "Cutoff" = 12000, "Resonance" = 20, "Filter Env" = 0, "Attack" = 2.5, "Decay" = 4.0, "Sustain" = 80, "Release" = 6.0, "Chorus" = 100, "Volume" = -17 },

    "Leads" / "Unison Lead": { "Detune" = 35, "Unison Mix" = 70, "Stereo Width" = 60, "Sub" = 15, "Cutoff" = 6000, "Resonance" = 20, "Filter Env" = 25, "Attack" = 0.003, "Decay" = 0.6, "Sustain" = 85, "Release" = 0.25, "Chorus" = 25, "Volume" = -13 },
    "Leads" / "Trance Lead": { "Detune" = 55, "Unison Mix" = 90, "Stereo Width" = 85, "Sub" = 10, "Cutoff" = 5000, "Resonance" = 25, "Filter Env" = 35, "Attack" = 0.002, "Decay" = 0.4, "Sustain" = 75, "Release" = 0.35, "Chorus" = 35, "Volume" = -14 },
    "Leads" / "Bright Saw Lead": { "Detune" = 20, "Unison Mix" = 55, "Stereo Width" = 50, "Sub" = 0, "Cutoff" = 11000, "Resonance" = 15, "Filter Env" = 10, "Attack" = 0.002, "Decay" = 0.5, "Sustain" = 90, "Release" = 0.2, "Chorus" = 15, "Volume" = -15 },
    "Leads" / "Soft Saw Lead": { "Detune" = 18, "Unison Mix" = 45, "Stereo Width" = 40, "Sub" = 20, "Cutoff" = 2200, "Resonance" = 10, "Filter Env" = 20, "Attack" = 0.02, "Decay" = 0.8, "Sustain" = 80, "Release" = 0.4, "Chorus" = 30, "Volume" = -11 },

    "Stabs & Plucks" / "Trance Stab": { "Detune" = 50, "Unison Mix" = 85, "Stereo Width" = 90, "Sub" = 15, "Cutoff" = 1200, "Resonance" = 30, "Filter Env" = 75, "Attack" = 0.002, "Decay" = 0.35, "Sustain" = 0, "Release" = 0.35, "Chorus" = 30, "Volume" = -10 },
    "Stabs & Plucks" / "Big Room Stab": { "Detune" = 60, "Unison Mix" = 95, "Stereo Width" = 100, "Sub" = 30, "Cutoff" = 2500, "Resonance" = 20, "Filter Env" = 50, "Attack" = 0.002, "Decay" = 0.5, "Sustain" = 10, "Release" = 0.4, "Chorus" = 20, "Volume" = -12 },
    "Stabs & Plucks" / "Saw Pluck": { "Detune" = 25, "Unison Mix" = 60, "Stereo Width" = 80, "Sub" = 10, "Cutoff" = 700, "Resonance" = 25, "Filter Env" = 85, "Attack" = 0.001, "Decay" = 0.22, "Sustain" = 0, "Release" = 0.3, "Chorus" = 35, "Volume" = -9 },
    "Stabs & Plucks" / "Hollow Pluck": { "Detune" = 10, "Unison Mix" = 30, "Stereo Width" = 70, "Sub" = 0, "Cutoff" = 1400, "Resonance" = 65, "Filter Env" = 60, "Attack" = 0.001, "Decay" = 0.3, "Sustain" = 0, "Release" = 0.35, "Chorus" = 50, "Volume" = -11 },

    "Bass" / "Sub Saw Bass": { "Detune" = 15, "Unison Mix" = 35, "Stereo Width" = 20, "Sub" = 80, "Cutoff" = 600, "Resonance" = 20, "Filter Env" = 40, "Attack" = 0.002, "Decay" = 0.4, "Sustain" = 70, "Release" = 0.15, "Chorus" = 0, "Volume" = -8 },
    "Bass" / "Wide Reese": { "Detune" = 30, "Unison Mix" = 100, "Stereo Width" = 60, "Sub" = 50, "Cutoff" = 900, "Resonance" = 15, "Filter Env" = 0, "Attack" = 0.005, "Decay" = 1.0, "Sustain" = 100, "Release" = 0.2, "Chorus" = 15, "Volume" = -10 },

    "Keys & Organs" / "Saw Organ": { "Detune" = 8, "Unison Mix" = 40, "Stereo Width" = 60, "Sub" = 40, "Cutoff" = 3000, "Resonance" = 5, "Filter Env" = 0, "Attack" = 0.005, "Decay" = 0.5, "Sustain" = 100, "Release" = 0.1, "Chorus" = 55, "Volume" = -14 },
    "Keys & Organs" / "Detuned Keys": { "Detune" = 30, "Unison Mix" = 55, "Stereo Width" = 85, "Sub" = 15, "Cutoff" = 1600, "Resonance" = 15, "Filter Env" = 45, "Attack" = 0.002, "Decay" = 1.2, "Sustain" = 35, "Release" = 0.6, "Chorus" = 45, "Volume" = -11 },

    "Synthwave" / "Sunset Drive Pad": { "Detune" = 38, "Unison Mix" = 80, "Stereo Width" = 100, "Sub" = 20, "Cutoff" = 2200, "Resonance" = 20, "Filter Env" = 25, "Attack" = 0.4, "Decay" = 2.0, "Sustain" = 85, "Release" = 1.8, "Chorus" = 85, "Volume" = -13 },
    "Synthwave" / "Neon Strings": { "Detune" = 30, "Unison Mix" = 75, "Stereo Width" = 100, "Sub" = 0, "Cutoff" = 3800, "Resonance" = 10, "Filter Env" = 10, "Attack" = 0.3, "Decay" = 1.0, "Sustain" = 95, "Release" = 1.2, "Chorus" = 95, "Volume" = -14 },
    "Synthwave" / "Retro Brass Stab": { "Detune" = 25, "Unison Mix" = 70, "Stereo Width" = 90, "Sub" = 15, "Cutoff" = 900, "Resonance" = 25, "Filter Env" = 65, "Attack" = 0.02, "Decay" = 0.6, "Sustain" = 55, "Release" = 0.4, "Chorus" = 60, "Volume" = -12 },
    "Synthwave" / "Outrun Lead": { "Detune" = 22, "Unison Mix" = 60, "Stereo Width" = 70, "Sub" = 10, "Cutoff" = 5200, "Resonance" = 25, "Filter Env" = 20, "Attack" = 0.005, "Decay" = 0.6, "Sustain" = 85, "Release" = 0.5, "Chorus" = 55, "Volume" = -14 },
    "Synthwave" / "VHS Memories": { "Detune" = 60, "Unison Mix" = 85, "Stereo Width" = 90, "Sub" = 15, "Cutoff" = 1300, "Resonance" = 12, "Filter Env" = 15, "Attack" = 1.2, "Decay" = 3.0, "Sustain" = 80, "Release" = 3.0, "Chorus" = 100, "Volume" = -12 },
    "Darkwave" / "Cold Wave Pad": { "Detune" = 20, "Unison Mix" = 55, "Stereo Width" = 85, "Sub" = 30, "Cutoff" = 750, "Resonance" = 35, "Filter Env" = 20, "Attack" = 1.0, "Decay" = 3.0, "Sustain" = 75, "Release" = 2.5, "Chorus" = 70, "Volume" = -11 },
    "Darkwave" / "Gothic Strings": { "Detune" = 28, "Unison Mix" = 70, "Stereo Width" = 100, "Sub" = 25, "Cutoff" = 1600, "Resonance" = 15, "Filter Env" = 15, "Attack" = 0.6, "Decay" = 2.0, "Sustain" = 90, "Release" = 2.2, "Chorus" = 80, "Volume" = -12 },
    "Darkwave" / "Midnight Pulse": { "Detune" = 15, "Unison Mix" = 45, "Stereo Width" = 80, "Sub" = 20, "Cutoff" = 500, "Resonance" = 45, "Filter Env" = 70, "Attack" = 0.001, "Decay" = 0.25, "Sustain" = 0, "Release" = 0.3, "Chorus" = 55, "Volume" = -9 },
    "Cyberpunk" / "Neon Rain": { "Detune" = 70, "Unison Mix" = 90, "Stereo Width" = 100, "Sub" = 35, "Cutoff" = 1100, "Resonance" = 45, "Filter Env" = 35, "Attack" = 2.0, "Decay" = 4.0, "Sustain" = 70, "Release" = 4.0, "Chorus" = 90, "Volume" = -11 },
    "Cyberpunk" / "Megacity Stab": { "Detune" = 55, "Unison Mix" = 95, "Stereo Width" = 100, "Sub" = 40, "Cutoff" = 1500, "Resonance" = 40, "Filter Env" = 60, "Attack" = 0.002, "Decay" = 0.4, "Sustain" = 5, "Release" = 0.5, "Chorus" = 30, "Volume" = -11 },
    "Cyberpunk" / "Chrome Reese": { "Detune" = 40, "Unison Mix" = 100, "Stereo Width" = 70, "Sub" = 60, "Cutoff" = 700, "Resonance" = 30, "Filter Env" = 10, "Attack" = 0.005, "Decay" = 1.0, "Sustain" = 100, "Release" = 0.3, "Chorus" = 20, "Volume" = -10 },
};

// ---------------------------------------------------------------------------
// Other instruments
// ---------------------------------------------------------------------------

pub static SMITH_SYNTH: &[Preset] = bank! {
    "Bass" / "Acid Line": { "Osc 1 Wave" = SAW, "Osc Mix" = 0, "Cutoff" = 450, "Resonance" = 75, "Filter Env" = 70, "Key Track" = 20, "Amp Attack" = 0.002, "Amp Decay" = 0.3, "Amp Sustain" = 60, "Amp Release" = 0.08, "Flt Decay" = 0.18, "Flt Sustain" = 5, "Glide" = 0.06, "Voices" = 1, "Volume" = -8 },
    "Bass" / "Fat Square Bass": { "Osc 1 Wave" = SQUARE, "Osc 2 Wave" = SAW, "Osc 2 Semi" = -12, "Osc Mix" = 40, "Sub Level" = 50, "Cutoff" = 700, "Resonance" = 20, "Filter Env" = 45, "Amp Release" = 0.1, "Flt Decay" = 0.25, "Voices" = 1, "Volume" = -9 },
    "Lead" / "Sync-ish Lead": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SAW, "Osc 2 Semi" = 7, "Osc 2 Detune" = 5, "Osc Mix" = 45, "Cutoff" = 4500, "Resonance" = 30, "Filter Env" = 30, "LFO Rate" = 5.5, "LFO > Pitch" = 12, "Glide" = 0.03, "Volume" = -12 },
    "Lead" / "Square Whistle": { "Osc 1 Wave" = SQUARE, "Osc 2 Wave" = SINE, "Osc 2 Semi" = 12, "Osc Mix" = 30, "Cutoff" = 6000, "Resonance" = 10, "Filter Env" = 10, "LFO Rate" = 6, "LFO > Pitch" = 18, "Volume" = -12 },
    "Pad" / "Analog Brass": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SAW, "Osc 2 Detune" = 12, "Osc Mix" = 50, "Cutoff" = 1200, "Resonance" = 15, "Filter Env" = 55, "Amp Attack" = 0.06, "Flt Attack" = 0.08, "Flt Decay" = 0.6, "Flt Sustain" = 40, "Amp Release" = 0.4, "Volume" = -12 },
    "Pad" / "Wobble Pad": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SQUARE, "Osc Mix" = 50, "Cutoff" = 900, "Resonance" = 45, "Filter Env" = 10, "LFO Rate" = 2.0, "LFO > Cutoff" = 70, "Amp Attack" = 0.4, "Amp Release" = 1.2, "Volume" = -12 },
    "Keys" / "Poly Keys": { "Osc 1 Wave" = TRIANGLE, "Osc 2 Wave" = SAW, "Osc 2 Detune" = 6, "Osc Mix" = 30, "Cutoff" = 2600, "Filter Env" = 35, "Amp Decay" = 1.0, "Amp Sustain" = 30, "Amp Release" = 0.5, "Volume" = -10 },
    "FX" / "Laser Zap": { "Osc 1 Wave" = SQUARE, "Osc Mix" = 0, "Cutoff" = 8000, "Resonance" = 60, "Filter Env" = -80, "Flt Decay" = 0.15, "Amp Decay" = 0.2, "Amp Sustain" = 0, "Glide" = 0.25, "Volume" = -12 },
    "Synthwave" / "Outrun Bass": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SAW, "Osc 2 Semi" = -12, "Osc 2 Detune" = 6, "Osc Mix" = 45, "Sub Level" = 30, "Cutoff" = 800, "Resonance" = 25, "Filter Env" = 50, "Amp Decay" = 0.3, "Amp Sustain" = 50, "Amp Release" = 0.08, "Flt Decay" = 0.2, "Flt Sustain" = 10, "Voices" = 1, "Volume" = -6 },
    "Synthwave" / "Arcade Arp Pluck": { "Osc 1 Wave" = SQUARE, "Osc 2 Wave" = SAW, "Osc 2 Semi" = 12, "Osc 2 Detune" = 4, "Osc Mix" = 35, "Cutoff" = 1400, "Resonance" = 35, "Filter Env" = 70, "Amp Decay" = 0.25, "Amp Sustain" = 0, "Amp Release" = 0.2, "Flt Decay" = 0.15, "Flt Sustain" = 0, "Volume" = -10 },
    "Synthwave" / "Synthwave Lead": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SQUARE, "Osc 2 Detune" = 10, "Osc Mix" = 45, "Cutoff" = 3800, "Resonance" = 25, "Filter Env" = 25, "Amp Release" = 0.4, "LFO Rate" = 5.5, "LFO > Pitch" = 10, "Glide" = 0.05, "Voices" = 1, "Volume" = -6 },
    "Synthwave" / "Retro Poly Brass": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SAW, "Osc 2 Detune" = 14, "Osc Mix" = 50, "Cutoff" = 1000, "Resonance" = 20, "Filter Env" = 60, "Amp Attack" = 0.03, "Flt Attack" = 0.05, "Flt Decay" = 0.5, "Flt Sustain" = 35, "Amp Release" = 0.5, "Volume" = -12 },
    "Darkwave" / "Coldwave Bass": { "Osc 1 Wave" = SQUARE, "Osc 2 Wave" = SAW, "Osc 2 Semi" = -12, "Osc Mix" = 30, "Sub Level" = 40, "Cutoff" = 450, "Resonance" = 30, "Filter Env" = 35, "Amp Decay" = 0.4, "Amp Sustain" = 60, "Amp Release" = 0.1, "Flt Decay" = 0.3, "Voices" = 1, "Volume" = -8 },
    "Darkwave" / "Post-Punk Lead": { "Osc 1 Wave" = SQUARE, "Osc 2 Wave" = SQUARE, "Osc 2 Semi" = 12, "Osc 2 Detune" = 7, "Osc Mix" = 35, "Cutoff" = 2400, "Resonance" = 15, "Filter Env" = 15, "Amp Release" = 0.6, "LFO Rate" = 4.5, "LFO > Pitch" = 8, "Volume" = -13 },
    "Darkwave" / "Minimal Wave Arp": { "Osc 1 Wave" = SAW, "Osc Mix" = 0, "Cutoff" = 600, "Resonance" = 60, "Filter Env" = 55, "Key Track" = 50, "Amp Decay" = 0.18, "Amp Sustain" = 0, "Amp Release" = 0.15, "Flt Decay" = 0.12, "Flt Sustain" = 0, "Volume" = -9 },
    "Cyberpunk" / "Cyber Growl Bass": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SQUARE, "Osc 2 Semi" = -12, "Osc 2 Detune" = 15, "Osc Mix" = 50, "Sub Level" = 40, "Cutoff" = 500, "Resonance" = 65, "Filter Env" = 20, "LFO Rate" = 4.0, "LFO > Cutoff" = 75, "Amp Release" = 0.1, "Voices" = 1, "Volume" = -9 },
    "Cyberpunk" / "Netrunner Lead": { "Osc 1 Wave" = SQUARE, "Osc 2 Wave" = SAW, "Osc 2 Semi" = 7, "Osc 2 Detune" = 12, "Osc Mix" = 40, "Cutoff" = 3000, "Resonance" = 55, "Filter Env" = 45, "Flt Decay" = 0.3, "Flt Sustain" = 30, "Glide" = 0.08, "Voices" = 1, "Volume" = -7 },
    "Cyberpunk" / "Industrial Bass": { "Osc 1 Wave" = SQUARE, "Osc 2 Wave" = SQUARE, "Osc 2 Semi" = -12, "Osc 2 Detune" = 25, "Osc Mix" = 50, "Sub Level" = 25, "Cutoff" = 1200, "Resonance" = 50, "Filter Env" = 55, "Amp Decay" = 0.2, "Amp Sustain" = 40, "Amp Release" = 0.06, "Flt Decay" = 0.1, "Flt Sustain" = 10, "Voices" = 1, "Volume" = -8 },
    "Cyberpunk" / "Glitch Zap": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SQUARE, "Osc 2 Semi" = 19, "Osc Mix" = 50, "Cutoff" = 9000, "Resonance" = 70, "Filter Env" = -90, "Flt Decay" = 0.08, "Amp Decay" = 0.12, "Amp Sustain" = 0, "LFO Rate" = 18, "LFO > Pitch" = 60, "Volume" = -13 },
};

pub static TRI_OSC: &[Preset] = bank! {
    "Classic" / "Three Saws": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SAW, "Osc 2 Fine" = 9, "Osc 2 Pan" = -40, "Osc 3 Wave" = SAW, "Osc 3 Coarse" = 0, "Osc 3 Fine" = -9, "Osc 3 Pan" = 40, "Osc 3 Level" = 55, "Cutoff" = 5000, "Volume" = -12 },
    "Classic" / "Octave Stack": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SQUARE, "Osc 2 Coarse" = 12, "Osc 2 Level" = 40, "Osc 3 Wave" = SINE, "Osc 3 Coarse" = -12, "Osc 3 Level" = 60, "Cutoff" = 7000, "Volume" = -11 },
    "Bass" / "Sub Bass": { "Osc 1 Wave" = SINE, "Osc 1 Coarse" = -12, "Osc 1 Level" = 100, "Osc 2 Wave" = TRIANGLE, "Osc 2 Coarse" = -12, "Osc 2 Level" = 25, "Osc 2 Pan" = 0, "Osc 3 Level" = 0, "Attack" = 0.002, "Release" = 0.08, "Cutoff" = 2000, "Volume" = -6 },
    "Bass" / "Hollow Bass": { "Osc 1 Wave" = SQUARE, "Osc 1 Coarse" = -12, "Osc 2 Wave" = SQUARE, "Osc 2 Coarse" = -12, "Osc 2 Fine" = 12, "Osc 3 Wave" = SINE, "Osc 3 Coarse" = -24, "Cutoff" = 900, "Resonance" = 25, "Release" = 0.1, "Volume" = -9 },
    "Lead" / "Fifth Lead": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SAW, "Osc 2 Coarse" = 7, "Osc 2 Level" = 45, "Osc 3 Wave" = SQUARE, "Osc 3 Coarse" = 12, "Osc 3 Level" = 25, "Cutoff" = 6500, "Resonance" = 20, "Volume" = -13 },
    "Lead" / "Chip Lead": { "Osc 1 Wave" = SQUARE, "Osc 2 Wave" = SQUARE, "Osc 2 Coarse" = 12, "Osc 2 Level" = 30, "Osc 2 Pan" = 0, "Osc 3 Level" = 0, "Attack" = 0.001, "Release" = 0.05, "Cutoff" = 20000, "Volume" = -14 },
    "Pad" / "Soft Pad": { "Osc 1 Wave" = TRIANGLE, "Osc 2 Wave" = SAW, "Osc 2 Fine" = 10, "Osc 2 Level" = 35, "Osc 3 Wave" = SINE, "Osc 3 Coarse" = 12, "Attack" = 0.9, "Decay" = 2.0, "Sustain" = 85, "Release" = 2.0, "Cutoff" = 2200, "Volume" = -11 },
    "Pluck" / "Bell Pluck": { "Osc 1 Wave" = SINE, "Osc 2 Wave" = TRIANGLE, "Osc 2 Coarse" = 19, "Osc 2 Level" = 35, "Osc 3 Wave" = SINE, "Osc 3 Coarse" = 24, "Osc 3 Level" = 25, "Attack" = 0.001, "Decay" = 0.6, "Sustain" = 0, "Release" = 0.6, "Volume" = -8 },
    "Synthwave" / "Night Drive Bass": { "Osc 1 Wave" = SAW, "Osc 1 Coarse" = -12, "Osc 2 Wave" = SQUARE, "Osc 2 Coarse" = -12, "Osc 2 Fine" = 10, "Osc 2 Pan" = 0, "Osc 3 Wave" = SINE, "Osc 3 Coarse" = -24, "Osc 3 Pan" = 0, "Attack" = 0.002, "Decay" = 0.3, "Sustain" = 60, "Release" = 0.08, "Cutoff" = 1100, "Resonance" = 25, "Volume" = -10 },
    "Synthwave" / "Retro Poly": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SAW, "Osc 2 Fine" = 14, "Osc 2 Pan" = -60, "Osc 3 Wave" = SAW, "Osc 3 Coarse" = 0, "Osc 3 Fine" = -14, "Osc 3 Pan" = 60, "Osc 3 Level" = 55, "Attack" = 0.01, "Decay" = 1.0, "Sustain" = 70, "Release" = 0.6, "Cutoff" = 2600, "Resonance" = 15, "Volume" = -13 },
    "Darkwave" / "Minimal Wave Lead": { "Osc 1 Wave" = SQUARE, "Osc 2 Wave" = SQUARE, "Osc 2 Coarse" = -12, "Osc 2 Fine" = 6, "Osc 2 Level" = 40, "Osc 3 Level" = 0, "Attack" = 0.01, "Release" = 0.4, "Cutoff" = 1800, "Resonance" = 30, "Volume" = -12 },
    "Darkwave" / "Hollow Cathedral": { "Osc 1 Wave" = TRIANGLE, "Osc 2 Wave" = SQUARE, "Osc 2 Coarse" = 7, "Osc 2 Level" = 30, "Osc 3 Wave" = TRIANGLE, "Osc 3 Coarse" = -12, "Osc 3 Level" = 55, "Attack" = 0.8, "Decay" = 2.0, "Sustain" = 85, "Release" = 2.5, "Cutoff" = 1500, "Volume" = -11 },
    "Cyberpunk" / "Neon Saw Stack": { "Osc 1 Wave" = SAW, "Osc 2 Wave" = SAW, "Osc 2 Coarse" = 7, "Osc 2 Fine" = 12, "Osc 2 Pan" = -50, "Osc 3 Wave" = SAW, "Osc 3 Coarse" = 12, "Osc 3 Fine" = -12, "Osc 3 Pan" = 50, "Osc 3 Level" = 45, "Attack" = 0.002, "Decay" = 0.5, "Sustain" = 40, "Release" = 0.4, "Cutoff" = 3500, "Resonance" = 35, "Volume" = -14 },
};

pub static E_KEYS: &[Preset] = bank! {
    "Electric Piano" / "Classic Tines": { "Tone" = 45, "Bark" = 50, "Tine" = 35, "Decay" = 3.5, "Tremolo Depth" = 0 },
    "Electric Piano" / "Suitcase Tremolo": { "Tone" = 40, "Bark" = 45, "Tine" = 30, "Decay" = 4.0, "Tremolo Rate" = 5.0, "Tremolo Depth" = 65, "Stereo Width" = 90 },
    "Electric Piano" / "Barky Stage": { "Tone" = 60, "Bark" = 90, "Tine" = 40, "Decay" = 3.0, "Velocity" = 90, "Tremolo Depth" = 0 },
    "Electric Piano" / "Mellow Ballad": { "Tone" = 20, "Bark" = 20, "Tine" = 15, "Decay" = 5.0, "Release" = 0.5, "Tremolo Rate" = 3.0, "Tremolo Depth" = 20 },
    "Electric Piano" / "Bell Piano": { "Tone" = 35, "Bark" = 35, "Tine" = 85, "Decay" = 4.5, "Tremolo Depth" = 15 },
    "Electric Piano" / "Lo-Fi Keys": { "Tone" = 30, "Bark" = 25, "Tine" = 10, "Decay" = 2.0, "Tune" = -12, "Tremolo Rate" = 1.2, "Tremolo Depth" = 25, "Stereo Width" = 40 },
    "Electric Piano" / "Glassy DX-Style": { "Tone" = 75, "Bark" = 60, "Tine" = 70, "Decay" = 2.5, "Velocity" = 85, "Tremolo Depth" = 0 },
};

pub static BASS_BOX: &[Preset] = bank! {
    "Bass" / "Round Finger": { "Bass" = 85, "Mid" = 40, "Treble" = 25, "Pluck Decay" = 0.2, "Sustain" = 70 },
    "Bass" / "Picked Bass": { "Bass" = 70, "Mid" = 55, "Treble" = 70, "Pluck Decay" = 0.12, "Sustain" = 60, "Drive" = 6 },
    "Bass" / "Deep Sub": { "Bass" = 100, "Mid" = 10, "Treble" = 0, "Sustain" = 90, "Octave" = 0 },
    "Bass" / "Slap-ish": { "Bass" = 60, "Mid" = 70, "Treble" = 95, "Pluck Decay" = 0.06, "Sustain" = 45, "Drive" = 10 },
    "Bass" / "Gliding Mono": { "Bass" = 80, "Mid" = 45, "Treble" = 45, "Glide" = 0.12, "Mode" = 0 },
    "Bass" / "Poly Keys Bass": { "Bass" = 75, "Mid" = 50, "Treble" = 40, "Mode" = 1, "Octave" = 2 },
    "Bass" / "Overdriven": { "Bass" = 70, "Mid" = 80, "Treble" = 60, "Drive" = 20, "Volume" = 0 },
};

pub static FM_OPERATOR: &[Preset] = bank! {
    "Keys" / "FM Electric Piano": { "Algorithm" = 1, "Op 1 Ratio" = 1, "Op 2 Ratio" = 1, "Op 3 Ratio" = 14, "Op 2 Level" = 45, "Op 3 Level" = 20, "Op 4 Level" = 0, "Mod Decay" = 0.9, "Mod Sustain" = 10, "Decay" = 2.5, "Sustain" = 0, "Release" = 0.4 },
    "Keys" / "Glass Bells": { "Algorithm" = 0, "Op 1 Ratio" = 1, "Op 2 Ratio" = 3.5, "Op 3 Ratio" = 7, "Op 4 Ratio" = 1, "Op 2 Level" = 60, "Op 3 Level" = 25, "Op 4 Level" = 0, "Mod Decay" = 2.0, "Mod Sustain" = 0, "Decay" = 3.0, "Sustain" = 0, "Release" = 2.0 },
    "Bass" / "FM Bass": { "Algorithm" = 0, "Op 1 Ratio" = 0.5, "Op 2 Ratio" = 1, "Op 3 Ratio" = 1, "Op 2 Level" = 70, "Op 3 Level" = 30, "Op 4 Level" = 0, "Mod Decay" = 0.25, "Mod Sustain" = 15, "Decay" = 0.6, "Sustain" = 60, "Release" = 0.12, "Volume" = -6 },
    "Bass" / "Metal Pluck Bass": { "Algorithm" = 3, "Op 1 Ratio" = 1, "Op 2 Ratio" = 2, "Op 3 Ratio" = 3, "Op 4 Ratio" = 5, "Op 2 Level" = 60, "Op 3 Level" = 30, "Op 4 Level" = 20, "Mod Decay" = 0.15, "Mod Sustain" = 0, "Decay" = 0.5, "Sustain" = 40, "Release" = 0.1 },
    "Lead" / "Brass Section": { "Algorithm" = 0, "Op 1 Ratio" = 1, "Op 2 Ratio" = 1, "Op 3 Ratio" = 1, "Op 2 Level" = 55, "Op 3 Level" = 40, "Op 4 Level" = 0, "Mod Decay" = 0.5, "Mod Sustain" = 60, "Attack" = 0.04, "Release" = 0.3 },
    "Lead" / "Feedback Lead": { "Algorithm" = 0, "Op 2 Level" = 40, "Op 3 Level" = 35, "Op 4 Level" = 50, "Feedback" = 60, "Mod Sustain" = 70, "Attack" = 0.005, "Release" = 0.25, "Volume" = -10 },
    "Organ" / "Additive Organ": { "Algorithm" = 5, "Op 1 Ratio" = 1, "Op 2 Ratio" = 2, "Op 3 Ratio" = 3, "Op 4 Ratio" = 4, "Op 2 Level" = 70, "Op 3 Level" = 50, "Op 4 Level" = 35, "Attack" = 0.005, "Sustain" = 100, "Release" = 0.08 },
    "Pad" / "Choir Pad": { "Algorithm" = 4, "Op 1 Ratio" = 1, "Op 2 Ratio" = 2, "Op 3 Ratio" = 3, "Op 4 Ratio" = 1, "Op 2 Level" = 50, "Op 3 Level" = 30, "Op 4 Level" = 25, "Detune" = 15, "Attack" = 0.8, "Decay" = 2.0, "Sustain" = 80, "Release" = 1.5 },
    "Percussion" / "Marimba": { "Algorithm" = 0, "Op 1 Ratio" = 1, "Op 2 Ratio" = 4, "Op 2 Level" = 45, "Op 3 Level" = 0, "Op 4 Level" = 0, "Mod Decay" = 0.08, "Mod Sustain" = 0, "Attack" = 0.001, "Decay" = 0.5, "Sustain" = 0, "Release" = 0.3 },
    "Synthwave" / "Synthwave EP": { "Algorithm" = 1, "Op 1 Ratio" = 1, "Op 2 Ratio" = 1, "Op 3 Ratio" = 14, "Op 2 Level" = 55, "Op 3 Level" = 30, "Op 4 Level" = 0, "Mod Decay" = 0.7, "Mod Sustain" = 15, "Detune" = 12, "Decay" = 2.0, "Sustain" = 10, "Release" = 0.6 },
    "Synthwave" / "Digital Bell Arp": { "Algorithm" = 0, "Op 1 Ratio" = 1, "Op 2 Ratio" = 3.5, "Op 2 Level" = 55, "Op 3 Level" = 0, "Op 4 Level" = 0, "Mod Decay" = 0.4, "Mod Sustain" = 0, "Attack" = 0.001, "Decay" = 0.7, "Sustain" = 0, "Release" = 0.5, "Detune" = 8 },
    "Synthwave" / "FM Slap Bass": { "Algorithm" = 0, "Op 1 Ratio" = 0.5, "Op 2 Ratio" = 1, "Op 2 Level" = 75, "Op 3 Level" = 25, "Op 4 Level" = 0, "Mod Decay" = 0.12, "Mod Sustain" = 10, "Decay" = 0.4, "Sustain" = 50, "Release" = 0.08, "Volume" = -6 },
    "Darkwave" / "Cold Bell": { "Algorithm" = 0, "Op 1 Ratio" = 1, "Op 2 Ratio" = 1.41, "Op 3 Ratio" = 5.2, "Op 2 Level" = 50, "Op 3 Level" = 20, "Op 4 Level" = 0, "Mod Decay" = 1.5, "Mod Sustain" = 5, "Decay" = 3.0, "Sustain" = 0, "Release" = 2.5 },
    "Darkwave" / "Gothic Organ": { "Algorithm" = 5, "Op 1 Ratio" = 0.5, "Op 2 Ratio" = 1, "Op 3 Ratio" = 1.5, "Op 4 Ratio" = 2, "Op 2 Level" = 70, "Op 3 Level" = 45, "Op 4 Level" = 40, "Detune" = 10, "Attack" = 0.05, "Sustain" = 100, "Release" = 0.8, "Volume" = -10 },
    "Cyberpunk" / "Data Stream": { "Algorithm" = 3, "Op 1 Ratio" = 1, "Op 2 Ratio" = 7, "Op 3 Ratio" = 11, "Op 4 Ratio" = 2.5, "Op 2 Level" = 50, "Op 3 Level" = 35, "Op 4 Level" = 30, "Feedback" = 40, "Mod Decay" = 0.08, "Mod Sustain" = 0, "Attack" = 0.001, "Decay" = 0.15, "Sustain" = 0, "Release" = 0.1, "Volume" = -10 },
    "Cyberpunk" / "Chrome FM Bass": { "Algorithm" = 0, "Op 1 Ratio" = 0.5, "Op 2 Ratio" = 1.5, "Op 3 Ratio" = 1, "Op 2 Level" = 80, "Op 3 Level" = 40, "Op 4 Level" = 30, "Feedback" = 55, "Mod Decay" = 0.3, "Mod Sustain" = 40, "Decay" = 0.5, "Sustain" = 70, "Release" = 0.1, "Volume" = -8 },
    "Cyberpunk" / "Hologram Pad": { "Algorithm" = 4, "Op 1 Ratio" = 1, "Op 2 Ratio" = 2.01, "Op 3 Ratio" = 3.99, "Op 4 Ratio" = 0.5, "Op 2 Level" = 45, "Op 3 Level" = 35, "Op 4 Level" = 30, "Feedback" = 20, "Detune" = 25, "Attack" = 1.2, "Decay" = 2.5, "Sustain" = 75, "Release" = 2.5, "Volume" = -10 },
};

pub static ORGAN: &[Preset] = bank! {
    "Organ" / "Full Jazz (888)": { "16'" = 8, "5 1/3'" = 8, "8'" = 8, "Percussion" = 1, "Rotary" = 1 },
    "Organ" / "Gospel Full Stops": { "16'" = 8, "5 1/3'" = 8, "8'" = 8, "4'" = 8, "2 2/3'" = 8, "2'" = 8, "1 3/5'" = 8, "1 1/3'" = 8, "1'" = 8, "Percussion" = 0, "Rotary" = 2, "Drive" = 8 },
    "Organ" / "Soft Ballad": { "16'" = 0, "5 1/3'" = 0, "8'" = 8, "4'" = 6, "Percussion" = 0, "Key Click" = 10, "Vibrato" = 40, "Rotary" = 1, "Drive" = 0 },
    "Organ" / "Rock Organ": { "16'" = 8, "5 1/3'" = 8, "8'" = 8, "4'" = 8, "Percussion" = 2, "Key Click" = 60, "Rotary" = 2, "Drive" = 16 },
    "Organ" / "Percussive Bop": { "16'" = 8, "5 1/3'" = 8, "8'" = 8, "Percussion" = 2, "Perc Decay" = 0, "Key Click" = 45, "Rotary" = 1 },
    "Organ" / "Flute Stop": { "16'" = 0, "5 1/3'" = 0, "8'" = 8, "4'" = 3, "Percussion" = 0, "Key Click" = 0, "Vibrato" = 25, "Rotary" = 0, "Drive" = 0 },
    "Organ" / "Church Plenum": { "16'" = 6, "5 1/3'" = 4, "8'" = 8, "4'" = 7, "2 2/3'" = 4, "2'" = 6, "1'" = 4, "Percussion" = 0, "Key Click" = 0, "Rotary" = 0, "Drive" = 0 },
    "Organ" / "Reggae Bubble": { "16'" = 0, "5 1/3'" = 0, "8'" = 8, "4'" = 8, "2'" = 4, "Percussion" = 1, "Key Click" = 50, "Rotary" = 1, "Drive" = 4 },
};

pub static PLUCK: &[Preset] = bank! {
    "Strings" / "Nylon Guitar": { "Color" = 2200, "Damping" = 45, "Decay" = 3.0, "Pick Position" = 30 },
    "Strings" / "Steel Guitar": { "Color" = 7000, "Damping" = 15, "Decay" = 5.0, "Pick Position" = 18 },
    "Strings" / "Harp": { "Color" = 3500, "Damping" = 25, "Decay" = 7.0, "Pick Position" = 50, "Stereo" = 70 },
    "Strings" / "Koto": { "Color" = 9000, "Damping" = 10, "Decay" = 2.5, "Pick Position" = 10 },
    "Strings" / "Muted Pluck": { "Color" = 1200, "Damping" = 80, "Decay" = 0.6, "Release" = 0.08 },
    "Strings" / "Pizzicato": { "Color" = 1800, "Damping" = 55, "Decay" = 1.0, "Pick Position" = 40 },
    "Strings" / "Dulcimer": { "Color" = 10000, "Damping" = 5, "Decay" = 9.0, "Pick Position" = 22, "Stereo" = 90 },
};

pub static DRUMS: &[Preset] = bank! {
    "Kits" / "Classic 808": { "Kick Tune" = 45, "Kick Decay" = 0.9, "Kick Punch" = 30, "Snare Tune" = 180, "Snare Snappy" = 55, "Hat Decay" = 0.05 },
    "Kits" / "Punchy 909": { "Kick Tune" = 55, "Kick Decay" = 0.35, "Kick Punch" = 85, "Snare Tune" = 210, "Snare Snappy" = 75, "Snare Decay" = 0.25, "Hat Decay" = 0.07 },
    "Kits" / "Tight House": { "Kick Tune" = 52, "Kick Decay" = 0.3, "Kick Punch" = 70, "Snare Snappy" = 65, "Hat Decay" = 0.035, "Open Hat Decay" = 0.3 },
    "Kits" / "Boom Bap": { "Kick Tune" = 48, "Kick Decay" = 0.5, "Kick Punch" = 55, "Snare Tune" = 160, "Snare Snappy" = 40, "Snare Decay" = 0.3, "Hat Decay" = 0.08, "Hat Level" = -9 },
    "Kits" / "Trap Sub": { "Kick Tune" = 38, "Kick Decay" = 1.6, "Kick Punch" = 25, "Snare Tune" = 230, "Snare Snappy" = 80, "Hat Decay" = 0.025 },
    "Kits" / "Lo-Fi Dusty": { "Kick Tune" = 50, "Kick Decay" = 0.4, "Kick Punch" = 35, "Snare Tune" = 150, "Snare Snappy" = 30, "Hat Decay" = 0.1, "Hat Level" = -12, "Volume" = -5 },
};

pub static SAMPLER: &[Preset] = bank! {
    "Envelopes" / "One-Shot": { "Attack" = 0.001, "Decay" = 5.0, "Sustain" = 100, "Release" = 2.0, "Loop" = 0 },
    "Envelopes" / "Looped Pad": { "Attack" = 0.6, "Decay" = 1.0, "Sustain" = 90, "Release" = 1.5, "Loop" = 1, "Cutoff" = 6000 },
    "Envelopes" / "Short Pluck": { "Attack" = 0.001, "Decay" = 0.25, "Sustain" = 0, "Release" = 0.15 },
    "Envelopes" / "Lo-Fi Filtered": { "Cutoff" = 2500, "Resonance" = 25, "Tune" = -15 },
};

// ---------------------------------------------------------------------------
// Modeled acoustic instruments
// ---------------------------------------------------------------------------

pub static GRAND_PIANO: &[Preset] = bank! {
    "Grand" / "Concert Grand": { "Hammer Hardness" = 55, "Brightness" = 60, "Decay" = 110, "Unison Detune" = 1.0, "Hammer Noise" = 25, "Room" = 30, "Stereo Width" = 85 },
    "Grand" / "Studio Grand (Bright)": { "Hammer Hardness" = 75, "Brightness" = 80, "Decay" = 100, "Unison Detune" = 1.2, "Hammer Noise" = 30, "Room" = 15, "Stereo Width" = 75 },
    "Grand" / "Mellow Felt Grand": { "Hammer Hardness" = 20, "Brightness" = 25, "Decay" = 90, "Hammer Noise" = 15, "Room" = 35 },
    "Grand" / "Jazz Club Grand": { "Hammer Hardness" = 50, "Brightness" = 50, "Decay" = 85, "Unison Detune" = 2.0, "Room" = 20, "Stereo Width" = 60 },
    "Grand" / "Pop Ballad Piano": { "Hammer Hardness" = 60, "Brightness" = 70, "Decay" = 120, "Room" = 40, "Stereo Width" = 90 },
    "Grand" / "Concert Hall": { "Hammer Hardness" = 55, "Brightness" = 55, "Decay" = 130, "Room" = 70, "Stereo Width" = 90 },
};

pub static UPRIGHT_PIANO: &[Preset] = bank! {
    "Upright" / "Parlour Upright": { "Model" = 1, "Hammer Hardness" = 60, "Brightness" = 55, "Decay" = 70, "Unison Detune" = 3.0, "Hammer Noise" = 45 },
    "Upright" / "Honky Tonk": { "Model" = 1, "Hammer Hardness" = 70, "Brightness" = 75, "Decay" = 60, "Unison Detune" = 9.0, "Hammer Noise" = 50 },
    "Upright" / "Felt Upright (Lo-Fi)": { "Model" = 1, "Hammer Hardness" = 10, "Brightness" = 20, "Decay" = 60, "Unison Detune" = 2.5, "Hammer Noise" = 60, "Room" = 15 },
    "Upright" / "Old School Room": { "Model" = 1, "Hammer Hardness" = 55, "Unison Detune" = 5.0, "Room" = 35 },
    "Upright" / "Bright Rock Upright": { "Model" = 1, "Hammer Hardness" = 85, "Brightness" = 85, "Decay" = 75, "Stereo Width" = 55 },
};

pub static ACOUSTIC_GUITAR: &[Preset] = bank! {
    "Nylon" / "Classical Nylon": { "Model" = 0, "Pluck Hardness" = 35, "Pick Position" = 18, "Decay" = 3.5, "Damping" = 35, "Body" = 80 },
    "Nylon" / "Bossa Nylon": { "Model" = 0, "Pluck Hardness" = 25, "Pick Position" = 25, "Decay" = 2.5, "Damping" = 45, "Body" = 80, "Room" = 25 },
    "Steel" / "Steel Dreadnought": { "Model" = 1, "Pluck Hardness" = 55, "Pick Position" = 12, "Decay" = 5.0, "Damping" = 20, "Body" = 75 },
    "Steel" / "Bright Strummer": { "Model" = 1, "Pluck Hardness" = 80, "Pick Position" = 9, "Decay" = 4.0, "Damping" = 10, "Body" = 60 },
    "Steel" / "Fingerstyle Warm": { "Model" = 1, "Pluck Hardness" = 30, "Pick Position" = 22, "Decay" = 4.5, "Damping" = 35, "Body" = 85 },
    "12-String" / "Twelve-String Shimmer": { "Model" = 2, "Pluck Hardness" = 60, "Pick Position" = 12, "Decay" = 5.0, "Damping" = 18, "Body" = 70, "Stereo Width" = 80 },
};

pub static ELECTRIC_GUITAR: &[Preset] = bank! {
    "Clean" / "Clean Neck Jazz": { "Guitar" = 2, "Pickup" = 0, "Amp" = 0, "Drive" = 10, "Tone" = 2500, "Pluck Hardness" = 40, "Damping" = 25, "Room" = 20, "Openness" = 35 },
    "Clean" / "Glassy Clean": { "Pickup" = 1, "Amp" = 0, "Drive" = 20, "Tone" = 6000, "Pluck Hardness" = 60, "Damping" = 10, "Room" = 25, "Openness" = 75 },
    "Clean" / "Funk Bridge": { "Pickup" = 2, "Amp" = 0, "Drive" = 15, "Tone" = 7000, "Pluck Hardness" = 75, "Decay" = 2.0, "Damping" = 20, "Openness" = 65 },
    "Clean" / "Open Sparkle": { "Pickup" = 1, "Amp" = 0, "Drive" = 8, "Tone" = 8500, "Pluck Hardness" = 55, "Damping" = 5, "Room" = 30, "Openness" = 95, "Doubling" = 35 },
    "Clean" / "Warm Humbucker Clean": { "Guitar" = 1, "Pickup" = 0, "Amp" = 0, "Drive" = 12, "Tone" = 3500, "Pluck Hardness" = 45, "Damping" = 20, "Room" = 25, "Openness" = 45 },
    "Clean" / "Surf Twang": { "Pickup" = 2, "Amp" = 0, "Drive" = 18, "Tone" = 8000, "Pluck Hardness" = 80, "Decay" = 3.5, "Damping" = 10, "Room" = 70, "Openness" = 85 },
    "Clean" / "Country Picker": { "Pickup" = 2, "Amp" = 0, "Drive" = 25, "Tone" = 7500, "Pluck Hardness" = 85, "Pick Position" = 8, "Decay" = 2.5, "Damping" = 15, "Room" = 15, "Openness" = 80 },
    "Clean" / "Neo-Soul Neck": { "Pickup" = 0, "Amp" = 0, "Drive" = 5, "Tone" = 4000, "Pluck Hardness" = 35, "Damping" = 25, "Room" = 30, "Openness" = 60, "Doubling" = 20 },
    "Clean" / "Archtop Ballad": { "Guitar" = 2, "Pickup" = 0, "Amp" = 0, "Drive" = 5, "Tone" = 3000, "Pluck Hardness" = 30, "Damping" = 30, "Room" = 35, "Openness" = 50 },
    "Jangle" / "Twelve-String Jangle": { "Guitar" = 3, "Pickup" = 2, "Amp" = 0, "Drive" = 15, "Tone" = 8000, "Pluck Hardness" = 65, "Damping" = 8, "Room" = 30, "Openness" = 85 },
    "Jangle" / "Chiming Arpeggios": { "Guitar" = 3, "Pickup" = 1, "Amp" = 0, "Drive" = 10, "Tone" = 9000, "Pluck Hardness" = 55, "Damping" = 5, "Room" = 45, "Openness" = 90, "Doubling" = 40 },
    "Jangle" / "Indie Jangle Drive": { "Pickup" = 1, "Amp" = 1, "Drive" = 30, "Tone" = 7000, "Pluck Hardness" = 60, "Room" = 30, "Openness" = 75, "Doubling" = 30 },
    "Drive" / "Crunch Rhythm": { "Pickup" = 2, "Amp" = 1, "Drive" = 50, "Tone" = 4500, "Pluck Hardness" = 65, "Openness" = 55 },
    "Drive" / "Blues Lead": { "Pickup" = 0, "Amp" = 1, "Drive" = 70, "Tone" = 3500, "Decay" = 7.0, "Room" = 30, "Openness" = 50 },
    "Drive" / "Blues Humbucker": { "Guitar" = 1, "Pickup" = 0, "Amp" = 1, "Drive" = 60, "Tone" = 3200, "Decay" = 7.0, "Room" = 30, "Openness" = 45 },
    "Drive" / "Hollow Body Crunch": { "Guitar" = 2, "Pickup" = 2, "Amp" = 1, "Drive" = 45, "Tone" = 4200, "Pluck Hardness" = 60, "Room" = 20, "Openness" = 55 },
    "Drive" / "High Gain Lead": { "Guitar" = 1, "Pickup" = 2, "Amp" = 2, "Drive" = 80, "Tone" = 4000, "Decay" = 9.0, "Room" = 25, "Volume" = -10 },
    "Rock" / "Classic Rock Crunch": { "Guitar" = 1, "Pickup" = 2, "Amp" = 1, "Drive" = 65, "Tone" = 4800, "Pluck Hardness" = 70, "Decay" = 5.0, "Room" = 20, "Openness" = 60, "Volume" = -8 },
    "Rock" / "Arena Rock Rhythm": { "Guitar" = 1, "Pickup" = 2, "Amp" = 2, "Drive" = 40, "Tone" = 4500, "Pluck Hardness" = 70, "Room" = 30, "Openness" = 65, "Doubling" = 70, "Volume" = -9 },
    "Rock" / "Hard Rock Lead": { "Guitar" = 1, "Pickup" = 2, "Amp" = 2, "Drive" = 75, "Tone" = 5000, "Decay" = 10.0, "Room" = 35, "Openness" = 55, "Volume" = -10 },
    "Rock" / "Grunge Rhythm": { "Guitar" = 1, "Pickup" = 2, "Amp" = 2, "Drive" = 60, "Tone" = 3000, "Damping" = 30, "Pluck Hardness" = 65, "Openness" = 40, "Doubling" = 50, "Volume" = -9 },
    "Rock" / "Punk Power Chords": { "Guitar" = 1, "Pickup" = 2, "Amp" = 1, "Drive" = 90, "Tone" = 5500, "Pluck Hardness" = 85, "Decay" = 3.0, "Openness" = 60, "Doubling" = 60, "Volume" = -8 },
    "Rock" / "Southern Neck Lead": { "Pickup" = 0, "Amp" = 2, "Drive" = 55, "Tone" = 3800, "Decay" = 9.0, "Room" = 35, "Openness" = 50, "Volume" = -9 },
    "Rock" / "Open Stadium Chords": { "Guitar" = 1, "Pickup" = 1, "Amp" = 1, "Drive" = 45, "Tone" = 6500, "Pluck Hardness" = 60, "Room" = 45, "Openness" = 85, "Doubling" = 80, "Volume" = -9 },
    "Rock" / "Garage Single Coil": { "Pickup" = 2, "Amp" = 1, "Drive" = 80, "Tone" = 6000, "Pluck Hardness" = 80, "Decay" = 3.0, "Room" = 10, "Openness" = 70, "Volume" = -8 },
    "Ambient" / "Shoegaze Wall": { "Guitar" = 1, "Pickup" = 0, "Amp" = 2, "Drive" = 55, "Tone" = 3500, "Decay" = 12.0, "Damping" = 15, "Room" = 95, "Openness" = 70, "Doubling" = 100, "Volume" = -11 },
    "Ambient" / "Dreamy Doubled Clean": { "Pickup" = 1, "Amp" = 0, "Drive" = 10, "Tone" = 7000, "Pluck Hardness" = 40, "Decay" = 9.0, "Damping" = 8, "Room" = 80, "Openness" = 80, "Doubling" = 85 },
    "Ambient" / "Post-Rock Swell": { "Guitar" = 3, "Pickup" = 1, "Amp" = 1, "Drive" = 25, "Tone" = 6000, "Pluck Hardness" = 35, "Decay" = 12.0, "Damping" = 10, "Room" = 90, "Openness" = 75, "Doubling" = 70 },
    "Lead" / "Fusion Lead": { "Guitar" = 1, "Pickup" = 0, "Amp" = 2, "Drive" = 50, "Tone" = 3200, "Pluck Hardness" = 45, "Decay" = 10.0, "Room" = 35, "Openness" = 40, "Volume" = -10 },
    "Lead" / "Singing Sustain": { "Guitar" = 1, "Pickup" = 2, "Amp" = 2, "Drive" = 85, "Tone" = 4500, "Decay" = 12.0, "Damping" = 10, "Room" = 50, "Openness" = 60, "Volume" = -11 },
    "Lead" / "Vintage Strat Lead": { "Pickup" = 1, "Amp" = 1, "Drive" = 75, "Tone" = 5000, "Decay" = 8.0, "Room" = 35, "Openness" = 65, "Volume" = -9 },
    "Metal" / "Metal Rhythm": { "Guitar" = 1, "Pickup" = 2, "Amp" = 3, "Drive" = 60, "Tone" = 5500, "Pluck Hardness" = 80, "Decay" = 4.0, "Damping" = 20, "Openness" = 55, "Doubling" = 80, "Volume" = -11 },
    "Metal" / "Palm-Muted Chug": { "Guitar" = 1, "Pickup" = 2, "Amp" = 3, "Drive" = 70, "Tone" = 5000, "Pluck Hardness" = 85, "Decay" = 0.5, "Damping" = 75, "String Noise" = 10, "Openness" = 50, "Doubling" = 70, "Volume" = -8 },
    "Metal" / "Djent Tight": { "Guitar" = 1, "Pickup" = 2, "Amp" = 3, "Drive" = 85, "Tone" = 6500, "Pluck Hardness" = 95, "Pick Position" = 8, "Decay" = 0.4, "Damping" = 80, "Room" = 5, "Openness" = 65, "Volume" = -8 },
    "Metal" / "Thrash Rhythm": { "Guitar" = 1, "Pickup" = 2, "Amp" = 3, "Drive" = 75, "Tone" = 6000, "Pluck Hardness" = 90, "Decay" = 2.0, "Damping" = 40, "Openness" = 60, "Doubling" = 75, "Volume" = -10 },
    "Metal" / "Doom Sludge": { "Guitar" = 1, "Pickup" = 0, "Amp" = 3, "Drive" = 100, "Tone" = 2200, "Pluck Hardness" = 60, "Decay" = 10.0, "Damping" = 30, "Room" = 30, "Openness" = 30, "Doubling" = 60, "Volume" = -14 },
    "Metal" / "Shred Lead": { "Guitar" = 1, "Pickup" = 2, "Amp" = 3, "Drive" = 80, "Tone" = 4500, "Pluck Hardness" = 70, "Decay" = 11.0, "Room" = 40, "Openness" = 55, "Volume" = -13 },
    "Metal" / "Black Metal Tremolo": { "Pickup" = 2, "Amp" = 3, "Drive" = 90, "Tone" = 7500, "Pluck Hardness" = 75, "Decay" = 3.0, "Room" = 60, "Openness" = 75, "Doubling" = 90, "Volume" = -11 },
    "Metal" / "Melodic Neck Lead": { "Guitar" = 1, "Pickup" = 0, "Amp" = 3, "Drive" = 55, "Tone" = 3500, "Decay" = 11.0, "Room" = 45, "Openness" = 50, "Volume" = -13 },
    "Metal" / "Modern Wide Rhythm": { "Guitar" = 1, "Pickup" = 2, "Amp" = 3, "Drive" = 65, "Tone" = 6000, "Pluck Hardness" = 85, "Decay" = 3.0, "Damping" = 30, "Openness" = 70, "Doubling" = 100, "Volume" = -10 },
};


pub static BASS_GUITAR: &[Preset] = bank! {
    "Bass" / "Fingered Vintage": { "Style" = 0, "Pickup" = 0, "Tone" = 1600, "Pluck Hardness" = 45, "Decay" = 4.5, "Damping" = 35 },
    "Bass" / "Picked Rock": { "Style" = 1, "Pickup" = 1, "Tone" = 3500, "Pluck Hardness" = 70, "Drive" = 25 },
    "Bass" / "Slap Funk": { "Style" = 2, "Pickup" = 1, "Tone" = 5000, "Pluck Hardness" = 90, "Decay" = 3.0, "Damping" = 20 },
    "Bass" / "Fretless Singing": { "Style" = 3, "Pickup" = 1, "Tone" = 2500, "Pluck Hardness" = 30, "Decay" = 6.0, "Damping" = 30 },
    "Bass" / "Dub Sub": { "Style" = 0, "Pickup" = 0, "Tone" = 500, "Pluck Hardness" = 20, "Decay" = 5.0, "Damping" = 60 },
    "Rock" / "Rock Pick Growl": { "Style" = 1, "Pickup" = 1, "Tone" = 3800, "Pluck Hardness" = 75, "Drive" = 45, "Decay" = 4.0 },
    "Rock" / "Classic Rock Finger": { "Style" = 0, "Pickup" = 0, "Tone" = 2200, "Pluck Hardness" = 55, "Drive" = 25 },
    "Rock" / "Punk Pick Drive": { "Style" = 1, "Pickup" = 1, "Tone" = 4500, "Pluck Hardness" = 85, "Drive" = 65, "Decay" = 3.0, "Volume" = -2 },
    "Rock" / "Stoner Fuzz": { "Style" = 0, "Pickup" = 0, "Tone" = 1500, "Pluck Hardness" = 60, "Drive" = 90, "Decay" = 6.0, "Volume" = -4 },
    "Metal" / "Metal Pick Clank": { "Style" = 1, "Pickup" = 1, "Tone" = 5500, "Pluck Hardness" = 90, "Drive" = 55, "Damping" = 20, "Decay" = 3.5, "Volume" = -2 },
    "Metal" / "Djent Bass": { "Style" = 1, "Pickup" = 1, "Tone" = 5000, "Pluck Hardness" = 95, "Drive" = 70, "Decay" = 1.0, "Damping" = 50, "Volume" = 0 },
    "Metal" / "Doom Bass": { "Style" = 0, "Pickup" = 0, "Tone" = 900, "Pluck Hardness" = 50, "Drive" = 85, "Decay" = 8.0, "Volume" = -4 },
    "Metal" / "Thrash Gallop": { "Style" = 1, "Pickup" = 1, "Tone" = 4800, "Pluck Hardness" = 90, "Drive" = 60, "Decay" = 0.8, "Damping" = 55, "Volume" = 1 },
    "Metal" / "Prog Metal Slap": { "Style" = 2, "Pickup" = 1, "Tone" = 5500, "Pluck Hardness" = 85, "Drive" = 30 },
};

pub static VIOLIN: &[Preset] = bank! {
    "Solo" / "Solo Expressive": { "Bow Pressure" = 60, "Attack" = 0.08, "Vibrato Depth" = 50, "Vibrato Rate" = 5.8, "Vibrato Delay" = 0.25, "Bow Noise" = 25, "Room" = 30 },
    "Solo" / "Romantic Legato": { "Bow Pressure" = 50, "Attack" = 0.2, "Release" = 0.6, "Vibrato Depth" = 60, "Vibrato Rate" = 5.4, "Vibrato Delay" = 0.15, "Room" = 45 },
    "Solo" / "Baroque (Senza Vibrato)": { "Bow Pressure" = 55, "Attack" = 0.06, "Vibrato Depth" = 5, "Bow Noise" = 35, "Room" = 35 },
    "Articulations" / "Spiccato": { "Articulation" = 1, "Bow Pressure" = 70, "Bow Noise" = 40, "Room" = 30 },
    "Articulations" / "Tremolo": { "Articulation" = 2, "Bow Pressure" = 60, "Vibrato Depth" = 20, "Room" = 35 },
    "Articulations" / "Pizzicato": { "Articulation" = 3, "Room" = 30 },
};

pub static CELLO: &[Preset] = bank! {
    "Solo" / "Solo Cello": { "Bow Pressure" = 60, "Attack" = 0.1, "Vibrato Depth" = 45, "Vibrato Rate" = 5.3, "Room" = 30 },
    "Solo" / "Warm Legato Cello": { "Bow Pressure" = 45, "Attack" = 0.25, "Release" = 0.7, "Vibrato Depth" = 55, "Room" = 45 },
    "Solo" / "Suite (Light Vibrato)": { "Bow Pressure" = 55, "Attack" = 0.08, "Vibrato Depth" = 15, "Bow Noise" = 35, "Room" = 35 },
    "Articulations" / "Staccato Cello": { "Articulation" = 1, "Bow Pressure" = 70, "Room" = 30 },
    "Articulations" / "Tremolo Cello": { "Articulation" = 2, "Vibrato Depth" = 15, "Room" = 35 },
    "Articulations" / "Pizzicato Cello": { "Articulation" = 3, "Room" = 35 },
};

pub static STRING_SECTION: &[Preset] = bank! {
    "Ensemble" / "Full Orchestra Strings": { "Players" = 6, "Ensemble Spread" = 9, "Attack" = 0.2, "Room" = 50 },
    "Ensemble" / "Cinematic Slow Strings": { "Attack" = 0.8, "Release" = 1.2, "Vibrato Depth" = 30, "Room" = 70 },
    "Ensemble" / "Chamber Strings": { "Players" = 3, "Ensemble Spread" = 5, "Room" = 35, "Stereo Width" = 70 },
    "Ensemble" / "Dark Low Strings": { "Bow Pressure" = 30, "Attack" = 0.35, "Body" = 80, "Room" = 55 },
    "Articulations" / "Staccato Ensemble": { "Articulation" = 1, "Room" = 40 },
    "Articulations" / "Tremolo Tension": { "Articulation" = 2, "Room" = 55 },
    "Articulations" / "Pizzicato Section": { "Articulation" = 3, "Room" = 45 },
};

pub static TRUMPET: &[Preset] = bank! {
    "Open" / "Classical Trumpet": { "Brightness" = 60, "Vibrato Depth" = 20, "Lip Scoop" = 30, "Room" = 35 },
    "Open" / "Jazz Trumpet": { "Brightness" = 70, "Vibrato Depth" = 35, "Lip Scoop" = 60, "Room" = 25 },
    "Open" / "Fanfare": { "Brightness" = 90, "Attack" = 0.015, "Vibrato Depth" = 10, "Room" = 45 },
    "Muted" / "Harmon Mute": { "Mute" = 2, "Brightness" = 55, "Vibrato Depth" = 15 },
    "Muted" / "Straight Mute": { "Mute" = 1, "Brightness" = 60 },
    "Muted" / "Cup Mute Ballad": { "Mute" = 3, "Attack" = 0.06, "Vibrato Depth" = 25, "Room" = 35 },
};

pub static TROMBONE: &[Preset] = bank! {
    "Trombone" / "Mellow Trombone": { "Brightness" = 40, "Mode" = 0, "Slide Glide" = 0.08, "Room" = 30 },
    "Trombone" / "Jazz Slide": { "Brightness" = 55, "Mode" = 0, "Slide Glide" = 0.2, "Lip Scoop" = 70 },
    "Trombone" / "Brassy Bone": { "Brightness" = 85, "Attack" = 0.03, "Mode" = 1 },
    "Trombone" / "Poly Chords": { "Mode" = 1, "Slide Glide" = 0.0001, "Room" = 35 },
};

pub static BRASS_SECTION: &[Preset] = bank! {
    "Section" / "Full Brass": { "Trumpets" = 70, "Horns" = 70, "Trombones" = 60, "Room" = 45 },
    "Section" / "French Horns": { "Trumpets" = 0, "Horns" = 100, "Trombones" = 20, "Brightness" = 35, "Attack" = 0.12, "Room" = 55 },
    "Section" / "Big Band Hits": { "Trumpets" = 90, "Horns" = 30, "Trombones" = 80, "Brightness" = 85, "Attack" = 0.02, "Room" = 30 },
    "Section" / "Soft Brass Chorale": { "Brightness" = 25, "Attack" = 0.25, "Release" = 0.6, "Room" = 60 },
};

pub static CLARINET: &[Preset] = bank! {
    "Clarinet" / "Classical Clarinet": { "Brightness" = 45, "Vibrato Depth" = 5 },
    "Clarinet" / "Jazz Clarinet": { "Brightness" = 60, "Vibrato Depth" = 35, "Breath" = 25 },
    "Clarinet" / "Dark Chalumeau": { "Brightness" = 20, "Breath" = 10 },
    "Clarinet" / "Breathy Ballad": { "Breath" = 40, "Attack" = 0.1, "Vibrato Depth" = 15, "Room" = 40 },
};

pub static FLUTE: &[Preset] = bank! {
    "Flute" / "Concert Flute": { "Breath" = 30, "Vibrato Depth" = 40, "Chiff" = 40 },
    "Flute" / "Pure Flute": { "Breath" = 10, "Chiff" = 20, "Vibrato Depth" = 30, "Brightness" = 40 },
    "Flute" / "Baroque Flute": { "Breath" = 40, "Vibrato Depth" = 5, "Chiff" = 50, "Brightness" = 35 },
    "Pan Pipes" / "Pan Flute": { "Instrument" = 1, "Breath" = 35, "Chiff" = 50, "Brightness" = 40, "Vibrato Depth" = 35, "Vibrato Rate" = 5.4, "Vibrato Delay" = 0.3, "Room" = 35 },
    "Pan Pipes" / "Breathy Pan Flute": { "Instrument" = 1, "Breath" = 70, "Chiff" = 70, "Brightness" = 30, "Vibrato Depth" = 25, "Room" = 35 },
    "Pan Pipes" / "Romanian Nai": { "Instrument" = 1, "Breath" = 30, "Chiff" = 45, "Brightness" = 55, "Vibrato Depth" = 60, "Vibrato Rate" = 6.0, "Vibrato Delay" = 0.15, "Room" = 45, "Release" = 0.3 },
    "Pan Pipes" / "Andean Siku": { "Instrument" = 2, "Breath" = 65, "Chiff" = 75, "Brightness" = 50, "Vibrato Depth" = 15, "Room" = 30 },
    "Pan Pipes" / "Andes Mountain Air": { "Instrument" = 2, "Breath" = 85, "Chiff" = 60, "Brightness" = 35, "Vibrato Depth" = 25, "Attack" = 0.12, "Room" = 70, "Release" = 0.5 },
    "Pan Pipes" / "Soft Pan Pad": { "Instrument" = 1, "Breath" = 45, "Chiff" = 15, "Brightness" = 20, "Vibrato Depth" = 20, "Attack" = 0.25, "Release" = 0.8, "Room" = 80 },
};

pub static WOODWIND_SECTION: &[Preset] = bank! {
    "Section" / "Full Woodwinds": { "Room" = 45 },
    "Section" / "Pastoral Flutes & Oboe": { "Flute" = 90, "Oboe" = 70, "Clarinet" = 20, "Bassoon" = 0 },
    "Section" / "Low Reeds": { "Flute" = 0, "Oboe" = 30, "Clarinet" = 80, "Bassoon" = 90 },
    "Section" / "Soft Chorale Winds": { "Attack" = 0.25, "Release" = 0.5, "Room" = 60, "Brightness" = 30 },
};

pub static MALLETS: &[Preset] = bank! {
    "Xylophone" / "Concert Xylophone": { "Model" = 0, "Mallet Hardness" = 75 },
    "Xylophone" / "Soft Rubber Xylophone": { "Model" = 0, "Mallet Hardness" = 35, "Room" = 30 },
    "Marimba" / "Soft Marimba": { "Model" = 1, "Mallet Hardness" = 35, "Resonator" = 80 },
    "Marimba" / "Bright Marimba": { "Model" = 1, "Mallet Hardness" = 70, "Resonator" = 60 },
    "Vibraphone" / "Jazz Vibraphone": { "Model" = 2, "Mallet Hardness" = 45, "Tremolo" = 1, "Room" = 30 },
    "Vibraphone" / "Vibes (No Motor)": { "Model" = 2, "Mallet Hardness" = 55, "Tremolo" = 0 },
    "Glockenspiel" / "Glockenspiel": { "Model" = 3, "Mallet Hardness" = 85, "Decay" = 120 },
};

pub static ATMOS: &[Preset] = bank! {
    "Ambient" / "Frozen Glass": { "Texture" = 0, "Evolution" = 60, "Speed" = 0.1, "Shimmer" = 50, "Space" = 70 },
    "Ambient" / "Underwater Dream": { "Texture" = 0, "Brightness" = 15, "Evolution" = 90, "Speed" = 0.3, "Space" = 70 },
    "Ambient" / "Desert Wind": { "Texture" = 2, "Evolution" = 80, "Speed" = 0.2, "Noise" = 30, "Space" = 60 },
    "Ambient" / "Deep Drone": { "Texture" = 3, "Evolution" = 40, "Speed" = 0.05, "Brightness" = 25, "Detune" = 50, "Space" = 55, "Attack" = 3.0 },
    "Ambient" / "Shimmer Haze": { "Texture" = 4, "Shimmer" = 80, "Space" = 80, "Attack" = 2.0 },
    "Ambient" / "Morning Haze": { "Texture" = 4, "Shimmer" = 50, "Brightness" = 35, "Space" = 80, "Attack" = 3.0 },
    "Ambient" / "Ocean Breath": { "Texture" = 2, "Evolution" = 60, "Speed" = 0.07, "Brightness" = 30, "Noise" = 20, "Space" = 75, "Attack" = 2.5 },
    "Ambient" / "Lo-Fi Drift": { "Texture" = 3, "Brightness" = 30, "Detune" = 70, "Evolution" = 50, "Speed" = 0.1, "Space" = 50 },
    "Ambient" / "Warm Glass Bed": { "Texture" = 0, "Brightness" = 30, "Evolution" = 35, "Speed" = 0.06, "Shimmer" = 20, "Space" = 65, "Attack" = 2.0 },
    "Choir" / "Angel Choir": { "Texture" = 1, "Evolution" = 70, "Speed" = 0.08, "Brightness" = 45, "Space" = 75, "Attack" = 2.5 },
    "Choir" / "Northern Lights": { "Texture" = 1, "Shimmer" = 60, "Detune" = 60, "Space" = 85, "Release" = 5.0 },
    "Choir" / "Cathedral Choir": { "Texture" = 1, "Evolution" = 40, "Speed" = 0.05, "Space" = 95, "Attack" = 1.5, "Release" = 5.0 },
    "Choir" / "Ethereal Voices": { "Texture" = 1, "Shimmer" = 70, "Detune" = 45, "Brightness" = 60, "Space" = 90, "Attack" = 3.0, "Release" = 6.0 },
    "Choir" / "Monks": { "Texture" = 9, "Evolution" = 30, "Speed" = 0.05, "Brightness" = 35, "Space" = 80, "Attack" = 1.5 },
    "Choir" / "Dark Chant": { "Texture" = 9, "Brightness" = 20, "Detune" = 50, "Evolution" = 60, "Speed" = 0.04, "Space" = 85, "Attack" = 2.5 },
    "Choir" / "Requiem": { "Texture" = 9, "Shimmer" = 25, "Brightness" = 45, "Space" = 90, "Attack" = 2.0, "Release" = 5.0 },
    "Sci-Fi" / "Starship Bridge": { "Texture" = 5, "Evolution" = 40, "Speed" = 0.2, "Brightness" = 45, "Space" = 55 },
    "Sci-Fi" / "Alien Signal": { "Texture" = 5, "Evolution" = 85, "Speed" = 0.6, "Brightness" = 70, "Space" = 60, "Attack" = 0.3 },
    "Sci-Fi" / "Laser Grid": { "Texture" = 5, "Evolution" = 100, "Speed" = 1.2, "Brightness" = 80, "Space" = 40, "Attack" = 0.05, "Release" = 1.0 },
    "Sci-Fi" / "Cyber Hum": { "Texture" = 5, "Evolution" = 20, "Speed" = 0.08, "Brightness" = 25, "Detune" = 60, "Space" = 45 },
    "Space" / "Deep Space": { "Texture" = 6, "Evolution" = 50, "Speed" = 0.05, "Brightness" = 25, "Space" = 95, "Attack" = 4.0, "Release" = 6.0 },
    "Space" / "Nebula": { "Texture" = 6, "Evolution" = 80, "Shimmer" = 60, "Brightness" = 45, "Space" = 90, "Attack" = 3.0 },
    "Space" / "Orbit": { "Texture" = 6, "Evolution" = 30, "Speed" = 0.25, "Detune" = 50, "Space" = 80 },
    "Space" / "Event Horizon": { "Texture" = 3, "Brightness" = 10, "Detune" = 80, "Speed" = 0.03, "Evolution" = 70, "Space" = 95, "Attack" = 5.0 },
    "Horror" / "Haunted House": { "Texture" = 7, "Evolution" = 60, "Speed" = 0.15, "Brightness" = 35, "Space" = 80, "Attack" = 2.0 },
    "Horror" / "Nightmare": { "Texture" = 7, "Evolution" = 100, "Speed" = 0.4, "Brightness" = 55, "Noise" = 30, "Space" = 85, "Attack" = 1.0 },
    "Horror" / "Creeping Dread": { "Texture" = 7, "Evolution" = 40, "Speed" = 0.04, "Brightness" = 15, "Space" = 70, "Attack" = 6.0 },
    "Horror" / "Ghost Whispers": { "Texture" = 2, "Evolution" = 90, "Speed" = 0.5, "Noise" = 60, "Brightness" = 40, "Space" = 90, "Attack" = 1.5 },
    "Mystery" / "Theremin Mystery": { "Texture" = 8, "Evolution" = 40, "Brightness" = 50, "Space" = 70, "Attack" = 0.8 },
    "Mystery" / "Detective Noir": { "Texture" = 8, "Evolution" = 20, "Speed" = 0.1, "Brightness" = 30, "Space" = 55, "Attack" = 0.5 },
    "Mystery" / "Secret Passage": { "Texture" = 8, "Evolution" = 80, "Shimmer" = 30, "Space" = 85, "Attack" = 2.5 },
    "Mystery" / "Enigma Glass": { "Texture" = 0, "Evolution" = 80, "Detune" = 60, "Speed" = 0.2, "Brightness" = 35, "Space" = 80 },
};

// ---------------------------------------------------------------------------
// Percussion kits (shared by World Percussion, Orchestral Percussion, Ethnic Drums)
// ---------------------------------------------------------------------------

pub static PERCUSSION: &[Preset] = bank! {
    "Studio" / "Natural": { "Tune" = 0, "Decay" = 100, "Hardness" = 50, "Humanize" = 40, "Stereo Width" = 70, "Room" = 25 },
    "Studio" / "Dry & Close": { "Tune" = 0, "Decay" = 80, "Hardness" = 55, "Humanize" = 35, "Stereo Width" = 50, "Room" = 0 },
    "Studio" / "Bright Sticks": { "Tune" = 1, "Decay" = 90, "Hardness" = 85, "Humanize" = 30, "Stereo Width" = 70, "Room" = 20 },
    "Studio" / "Soft Hands": { "Tune" = -1, "Decay" = 110, "Hardness" = 15, "Humanize" = 50, "Stereo Width" = 70, "Room" = 30 },
    "Space" / "Live Room": { "Tune" = 0, "Decay" = 110, "Hardness" = 55, "Humanize" = 55, "Stereo Width" = 85, "Room" = 55 },
    "Space" / "Concert Hall": { "Tune" = 0, "Decay" = 130, "Hardness" = 45, "Humanize" = 45, "Stereo Width" = 100, "Room" = 80 },
    "Space" / "Cinematic Big": { "Tune" = -3, "Decay" = 150, "Hardness" = 60, "Humanize" = 40, "Stereo Width" = 100, "Room" = 90, "Volume" = -1 },
    "Tuning" / "Tuned Up": { "Tune" = 4, "Decay" = 85, "Hardness" = 60, "Humanize" = 40, "Room" = 25 },
    "Tuning" / "Tuned Down": { "Tune" = -4, "Decay" = 120, "Hardness" = 45, "Humanize" = 40, "Room" = 25 },
    "Tuning" / "Machine Tight": { "Tune" = 0, "Decay" = 70, "Hardness" = 60, "Humanize" = 0, "Stereo Width" = 40, "Room" = 10 },
};

// ---------------------------------------------------------------------------
// Effects
// ---------------------------------------------------------------------------

pub static LOFI: &[Preset] = bank! {
    "Tape" / "Worn Cassette": { "Low Cut" = 60, "High Cut" = 8000, "Bits" = 16, "Sample Rate" = 48000, "Saturation" = 45, "Wow" = 40, "Flutter" = 30, "Hiss" = 30, "Crackle" = 0, "Width" = 80 },
    "Tape" / "Broken Walkman": { "Low Cut" = 150, "High Cut" = 5000, "Bits" = 16, "Sample Rate" = 48000, "Saturation" = 60, "Wow" = 90, "Flutter" = 60, "Hiss" = 45, "Crackle" = 0, "Width" = 50 },
    "Vinyl" / "Dusty Vinyl": { "Low Cut" = 40, "High Cut" = 11000, "Bits" = 16, "Sample Rate" = 48000, "Saturation" = 20, "Wow" = 15, "Flutter" = 5, "Hiss" = 10, "Crackle" = 55, "Width" = 85 },
    "Vinyl" / "Lo-Fi Hip-Hop": { "Low Cut" = 90, "High Cut" = 6500, "Bits" = 12, "Sample Rate" = 22000, "Saturation" = 35, "Wow" = 30, "Flutter" = 10, "Hiss" = 20, "Crackle" = 45, "Width" = 60 },
    "Vinyl" / "Old 78 RPM": { "Low Cut" = 300, "High Cut" = 4000, "Bits" = 16, "Sample Rate" = 48000, "Saturation" = 50, "Wow" = 20, "Flutter" = 15, "Hiss" = 50, "Crackle" = 90, "Width" = 0 },
    "Sampler" / "12-bit Sampler": { "Low Cut" = 20, "High Cut" = 12000, "Bits" = 12, "Sample Rate" = 26000, "Saturation" = 15, "Wow" = 0, "Flutter" = 0, "Hiss" = 0, "Crackle" = 0, "Width" = 100 },
    "Sampler" / "8-bit Console": { "Low Cut" = 20, "High Cut" = 9000, "Bits" = 8, "Sample Rate" = 11000, "Saturation" = 0, "Wow" = 0, "Flutter" = 0, "Hiss" = 0, "Crackle" = 0, "Width" = 100 },
    "Speaker" / "AM Radio": { "Low Cut" = 450, "High Cut" = 3500, "Bits" = 16, "Sample Rate" = 48000, "Saturation" = 55, "Wow" = 0, "Flutter" = 5, "Hiss" = 40, "Crackle" = 15, "Width" = 0 },
    "Speaker" / "Telephone": { "Low Cut" = 320, "High Cut" = 3400, "Bits" = 8, "Sample Rate" = 8000, "Saturation" = 40, "Wow" = 0, "Flutter" = 0, "Hiss" = 15, "Crackle" = 0, "Width" = 0 },
    "Speaker" / "Laptop Speaker": { "Low Cut" = 700, "High Cut" = 14000, "Bits" = 16, "Sample Rate" = 48000, "Saturation" = 25, "Wow" = 0, "Flutter" = 0, "Hiss" = 0, "Crackle" = 0, "Width" = 40 },
};

pub static WAH: &[Preset] = bank! {
    "Auto" / "Funk Auto-Wah": { "Mode" = 0, "Low Freq" = 350, "High Freq" = 2200, "Resonance" = 75, "Sensitivity" = 65, "Attack" = 6, "Release" = 110 },
    "Auto" / "Bass Envelope Filter": { "Mode" = 0, "Low Freq" = 180, "High Freq" = 1400, "Resonance" = 80, "Sensitivity" = 75, "Attack" = 10, "Release" = 180, "Drive" = 4 },
    "Auto" / "Quacky Clav": { "Mode" = 0, "Low Freq" = 450, "High Freq" = 3200, "Resonance" = 85, "Sensitivity" = 80, "Attack" = 3, "Release" = 70 },
    "LFO" / "Slow Sweep Wah": { "Mode" = 1, "Low Freq" = 300, "High Freq" = 2500, "Resonance" = 70, "LFO Rate" = 0.5 },
    "LFO" / "Eighth-Note Wah": { "Mode" = 1, "Low Freq" = 350, "High Freq" = 2200, "Resonance" = 75, "LFO Rate" = 4.0 },
    "Pedal" / "Half-Cocked Wah": { "Mode" = 2, "Pedal" = 45, "Low Freq" = 350, "High Freq" = 2200, "Resonance" = 80, "Drive" = 6 },
    "Pedal" / "Wah Pedal (automate)": { "Mode" = 2, "Pedal" = 0, "Low Freq" = 400, "High Freq" = 2300, "Resonance" = 72 },
};

pub static FORMANT: &[Preset] = bank! {
    "Talk" / "Talk Box A-O": { "Vowel A" = 0, "Vowel B" = 3, "LFO Rate" = 0.6, "LFO Depth" = 100, "Resonance" = 75 },
    "Talk" / "Yeah-Yeah (E-A)": { "Vowel A" = 1, "Vowel B" = 0, "LFO Rate" = 2.0, "LFO Depth" = 100, "Resonance" = 70 },
    "Talk" / "Robot I-U": { "Vowel A" = 2, "Vowel B" = 4, "LFO Rate" = 4.0, "LFO Depth" = 100, "Resonance" = 85 },
    "Static" / "Choir Ooh": { "Vowel A" = 4, "Vowel B" = 4, "Resonance" = 65, "Mix" = 80 },
    "Static" / "Open Aah": { "Vowel A" = 0, "Vowel B" = 0, "Resonance" = 65, "Mix" = 80 },
};

pub static LADDER: &[Preset] = bank! {
    "Low Pass" / "Warm Low Pass": { "Mode" = 0, "Cutoff" = 1800, "Resonance" = 20, "Drive" = 6 },
    "Low Pass" / "Acid Squelch": { "Mode" = 0, "Cutoff" = 600, "Resonance" = 85, "Drive" = 12, "LFO Rate" = 0.25, "LFO Depth" = 60 },
    "Low Pass" / "Dark Pad Filter": { "Mode" = 0, "Cutoff" = 500, "Resonance" = 35, "Drive" = 3 },
    "Sweeps" / "Slow Filter Sweep": { "Mode" = 0, "Cutoff" = 800, "Resonance" = 55, "Drive" = 6, "LFO Rate" = 0.08, "LFO Depth" = 90 },
    "Other" / "Resonant Band Pass": { "Mode" = 2, "Cutoff" = 1200, "Resonance" = 60, "Drive" = 4 },
    "Other" / "Thin High Pass": { "Mode" = 3, "Cutoff" = 400, "Resonance" = 25, "Drive" = 0 },
};

// ---------------------------------------------------------------------------
// Applying / capturing / user presets
// ---------------------------------------------------------------------------

/// Applies a set of plain values (by parameter name) to a built-in device;
/// unspecified parameters return to their defaults. Returns unknown names.
pub fn apply<'a>(ctrl: &dyn DeviceControl, values: impl IntoIterator<Item = (&'a str, f32)>) -> Vec<String> {
    let Some(bc) = ctrl.as_any().downcast_ref::<BuiltinControl>() else { return vec![] };
    let defs = bc.params.defs;
    for (i, d) in defs.iter().enumerate() {
        bc.params.set_norm(i, d.to_norm(d.default));
    }
    let mut unknown = vec![];
    for (name, v) in values {
        match defs.iter().position(|d| d.name == name) {
            Some(i) => bc.params.set_norm(i, defs[i].to_norm(v)),
            None => unknown.push(name.to_string()),
        }
    }
    unknown
}

/// Current plain values of a built-in device, by parameter name.
pub fn capture(ctrl: &dyn DeviceControl) -> BTreeMap<String, f32> {
    let Some(bc) = ctrl.as_any().downcast_ref::<BuiltinControl>() else { return BTreeMap::new() };
    bc.params.defs.iter().enumerate().map(|(i, d)| (d.name.to_string(), bc.params.get(i))).collect()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserPreset {
    pub name: String,
    pub values: BTreeMap<String, f32>,
}

fn user_dir(id: &str) -> std::path::PathBuf {
    crate::platform::config_dir().join("presets").join(id)
}

fn file_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' }).collect();
    format!("{}.json", s.trim())
}

pub fn load_user(id: &str) -> Vec<UserPreset> {
    let mut v: Vec<UserPreset> = std::fs::read_dir(user_dir(id))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .filter_map(|e| std::fs::read_to_string(e.path()).ok())
                .filter_map(|t| serde_json::from_str(&t).ok())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    v
}

pub fn save_user(id: &str, preset: &UserPreset) -> Result<(), String> {
    let dir = user_dir(id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(preset).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(file_name(&preset.name)), json).map_err(|e| e.to_string())
}

pub fn delete_user(id: &str, name: &str) -> Result<(), String> {
    std::fs::remove_file(user_dir(id).join(file_name(name))).map_err(|e| e.to_string())
}

/// Entry of the preset picker.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetChoice {
    pub user: bool,
    pub category: String,
    pub name: String,
}

impl std::fmt::Display for PresetChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} / {}", self.category, self.name)
    }
}

/// All presets available for a built-in instrument: factory first, then user.
pub fn choices(id: &str, user: &[UserPreset]) -> Vec<PresetChoice> {
    let mut v: Vec<PresetChoice> = factory(id)
        .iter()
        .map(|p| PresetChoice { user: false, category: p.category.to_string(), name: p.name.to_string() })
        .collect();
    v.extend(user.iter().map(|p| PresetChoice { user: true, category: "User".into(), name: p.name.clone() }));
    v
}
