//! Acoustic percussion kits — world percussion, orchestral percussion and
//! ethnic drums — built from modal synthesis.
//!
//! Every pad is a recipe: a set of resonant modes (membrane, shell, bar or
//! bell), a band of contact / wire / jingle noise, and an excitation pattern
//! (one strike, a shaker gesture of random grains, a scrape or a roll). Each
//! hit is humanized slightly so repeated notes never sound identical.

use std::f32::consts::TAU;
use std::sync::Arc;

use super::acoustic::Room;
use super::{Biquad, BiquadKind, pan_gains, soft_clip};
use crate::device::{BuiltinParam as P, MidiEvent, ParamSet, ProcessCtx, Processor, db_to_gain};

pub const PARAMS: &[P] = &[
    P::lin("Tune", -12.0, 12.0, 0.0, "st"),
    P::lin("Decay", 25.0, 200.0, 100.0, "%"),
    P::lin("Hardness", 0.0, 100.0, 50.0, "%"),
    P::lin("Humanize", 0.0, 100.0, 40.0, "%"),
    P::lin("Stereo Width", 0.0, 100.0, 70.0, "%"),
    P::lin("Room", 0.0, 100.0, 25.0, "%"),
    P::lin("Velocity", 0.0, 100.0, 80.0, "%"),
    P::lin("Volume", -48.0, 6.0, -3.0, "dB"),
];

/// How a sound is excited over time.
#[derive(Clone, Copy)]
enum Pattern {
    /// One strike.
    Hit,
    /// Random grains during `dur` seconds (shakers, sleigh bells).
    Grains { rate: f32, dur: f32 },
    /// Periodic strokes: guiro scrape, rolls, vibraslap rattle, castanets.
    /// `accel` speeds the strokes up over the gesture, `fade` (1/s) dies away,
    /// `swell` > 0 makes a crescendo roll.
    Pulses { rate: f32, dur: f32, accel: f32, fade: f32, swell: f32 },
}

#[derive(Clone, Copy)]
struct Sound {
    note: u8,
    name: &'static str,
    freq: f32,
    /// (frequency ratio, amplitude, decay seconds)
    modes: &'static [(f32, f32, f32)],
    /// band of noise: (centre Hz, Q, amplitude, decay seconds)
    noise: (f32, f32, f32, f32),
    /// the pitch starts `bend` above (negative: below) and settles in `bend_t` s
    bend: f32,
    bend_t: f32,
    /// slow bloom (tam-tam, soft mallet cymbal), seconds
    bloom: f32,
    pattern: Pattern,
    pan: f32,
    level: f32,
    /// pads in the same non-zero group cut each other off (open / muted triangle)
    choke: u8,
}

const BASE: Sound = Sound {
    note: 0,
    name: "",
    freq: 200.0,
    modes: &[],
    noise: (2000.0, 1.0, 0.0, 0.01),
    bend: 0.0,
    bend_t: 0.03,
    bloom: 0.0,
    pattern: Pattern::Hit,
    pan: 0.0,
    level: 1.0,
    choke: 0,
};

// --- mode tables ------------------------------------------------------------

/// Conga / tumba: the shell and stretched head give a near-harmonic tone.
const CONGA: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.32), (1.52, 0.4, 0.18), (2.02, 0.28, 0.12), (2.6, 0.14, 0.08), (3.2, 0.08, 0.05)];
const CONGA_SLAP: &[(f32, f32, f32)] = &[(1.0, 0.6, 0.05), (1.52, 0.5, 0.04), (2.02, 0.5, 0.03), (2.6, 0.4, 0.025), (3.7, 0.3, 0.02)];
/// Small tight heads: ideal circular-membrane ratios.
const BONGO: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.13), (1.59, 0.55, 0.07), (2.14, 0.38, 0.05), (2.3, 0.2, 0.04), (2.65, 0.18, 0.03)];
/// Timbales ring with their thin steel shells.
const TIMBALE: &[(f32, f32, f32)] =
    &[(1.0, 1.0, 0.32), (1.59, 0.6, 0.28), (2.14, 0.5, 0.24), (2.3, 0.35, 0.22), (2.65, 0.4, 0.2), (3.6, 0.3, 0.16), (5.1, 0.18, 0.12)];
const COWBELL: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.22), (1.48, 0.85, 0.17), (2.62, 0.3, 0.09), (3.3, 0.22, 0.07), (4.4, 0.1, 0.05)];
const AGOGO: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.45), (2.76, 0.45, 0.22), (5.4, 0.22, 0.1), (8.9, 0.1, 0.05)];
const CLAVES: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.07), (2.71, 0.15, 0.02)];
const WOODBLOCK: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.05), (2.3, 0.45, 0.03), (4.1, 0.18, 0.015)];
/// A steel triangle: a bent rod rings in two planes, so its many partials come in
/// close pairs that beat slowly — the shimmer. The upper partials are weaker and
/// die away much faster than the warm low ones (air and internal damping).
const TRIANGLE: &[(f32, f32, f32)] = &[
    (1.0, 0.2, 3.4),
    (1.0021, 0.16, 3.3),
    (2.23, 0.3, 2.9),
    (2.2347, 0.24, 2.8),
    (3.51, 0.34, 2.2),
    (3.5162, 0.27, 2.1),
    (4.93, 0.34, 1.5),
    (4.9401, 0.27, 1.45),
    (6.46, 0.4, 1.0),
    (6.4733, 0.3, 0.95),
    (8.09, 0.45, 0.7),
    (9.85, 0.42, 0.5),
    (11.71, 0.36, 0.38),
    (13.77, 0.3, 0.28),
    (15.95, 0.22, 0.2),
    (18.3, 0.16, 0.15),
];
/// Muted triangle: the hand stops the rod at once, leaving a short "tick".
const TRIANGLE_MUTE: &[(f32, f32, f32)] = &[
    (1.0, 0.45, 0.09),
    (2.23, 0.45, 0.07),
    (3.51, 0.35, 0.05),
    (4.93, 0.22, 0.04),
    (6.46, 0.14, 0.03),
    (8.09, 0.09, 0.02),
    (9.85, 0.06, 0.015),
];
const JINGLES: &[(f32, f32, f32)] = &[(1.0, 0.6, 0.09), (1.37, 0.5, 0.08), (1.83, 0.45, 0.07), (2.41, 0.35, 0.06)];
const DJEMBE_BASS: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.28), (1.55, 0.3, 0.1), (3.6, 0.12, 0.04)];
const DJEMBE_TONE: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.2), (1.59, 0.55, 0.12), (2.14, 0.35, 0.08), (2.65, 0.2, 0.05)];
const DJEMBE_SLAP: &[(f32, f32, f32)] = &[(1.0, 0.5, 0.05), (1.59, 0.5, 0.04), (2.14, 0.5, 0.035), (2.92, 0.45, 0.03), (3.5, 0.4, 0.025)];
const CAJON_BASS: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.16), (2.25, 0.28, 0.05), (3.4, 0.1, 0.03)];
const CAJON_SLAP: &[(f32, f32, f32)] = &[(1.0, 0.6, 0.05), (1.7, 0.45, 0.04), (2.6, 0.35, 0.03)];
const VIBRASLAP: &[(f32, f32, f32)] = &[(1.0, 0.8, 0.03), (2.3, 0.4, 0.02)];
/// Timpani: the kettle's air loading pulls the modes into a harmonic series.
const TIMPANI: &[(f32, f32, f32)] = &[(1.0, 1.0, 2.2), (1.5, 0.5, 1.4), (1.98, 0.32, 1.0), (2.44, 0.16, 0.7), (2.9, 0.1, 0.5), (0.62, 0.35, 0.18)];
const BASS_DRUM: &[(f32, f32, f32)] = &[(1.0, 1.0, 1.6), (1.59, 0.6, 0.9), (2.14, 0.42, 0.6), (2.3, 0.3, 0.5), (2.65, 0.22, 0.35), (2.92, 0.15, 0.3)];
const SNARE: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.12), (1.59, 0.5, 0.08), (2.14, 0.4, 0.06), (2.65, 0.2, 0.04)];
const CYMBAL: &[(f32, f32, f32)] = &[
    (1.0, 0.3, 2.6),
    (1.47, 0.35, 2.4),
    (2.09, 0.35, 2.2),
    (2.56, 0.4, 2.0),
    (3.37, 0.45, 1.8),
    (4.42, 0.45, 1.6),
    (5.31, 0.4, 1.4),
    (6.87, 0.35, 1.2),
    (8.53, 0.3, 1.0),
    (10.9, 0.25, 0.8),
];
const TAMTAM: &[(f32, f32, f32)] = &[
    (1.0, 0.8, 5.5),
    (1.33, 0.5, 5.0),
    (1.81, 0.55, 4.6),
    (2.27, 0.5, 4.2),
    (2.95, 0.45, 3.8),
    (3.62, 0.45, 3.2),
    (4.71, 0.4, 2.8),
    (5.88, 0.35, 2.3),
    (7.4, 0.3, 1.8),
    (9.6, 0.25, 1.4),
];
const GONG: &[(f32, f32, f32)] = &[(1.0, 1.0, 4.5), (1.52, 0.35, 3.0), (2.0, 0.45, 3.5), (2.7, 0.2, 2.0), (3.94, 0.15, 1.5)];
const SLEIGH: &[(f32, f32, f32)] = &[(1.0, 0.6, 0.12), (1.41, 0.55, 0.1), (1.77, 0.45, 0.09), (2.29, 0.35, 0.07)];
const CASTANETS: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.025), (1.9, 0.5, 0.015), (3.1, 0.3, 0.01)];
const TAIKO: &[(f32, f32, f32)] = &[(1.0, 1.0, 1.1), (1.59, 0.5, 0.55), (2.14, 0.35, 0.35), (2.3, 0.25, 0.3), (2.65, 0.15, 0.2)];
const SHIME: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.18), (1.59, 0.6, 0.1), (2.14, 0.45, 0.07), (2.65, 0.3, 0.05)];
/// Tabla: the black syahi paste tunes the head into a harmonic series.
const TABLA_NA: &[(f32, f32, f32)] = &[(1.0, 0.4, 0.35), (2.0, 0.9, 0.5), (3.0, 0.7, 0.4), (4.0, 0.45, 0.3), (5.0, 0.25, 0.2)];
const TABLA_TIN: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.7), (2.0, 0.35, 0.45), (3.0, 0.15, 0.3), (4.0, 0.08, 0.2)];
const TABLA_TUN: &[(f32, f32, f32)] = &[(1.0, 1.0, 1.2), (2.0, 0.15, 0.5), (3.0, 0.05, 0.3)];
const BAYAN: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.9), (2.0, 0.3, 0.5), (3.0, 0.1, 0.3)];
const BAYAN_KE: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.05), (1.59, 0.4, 0.03)];
const DARBUKA_DOUM: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.4), (1.59, 0.3, 0.2), (2.14, 0.15, 0.1)];
const DARBUKA_TEK: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.09), (1.59, 0.8, 0.07), (2.14, 0.7, 0.06), (2.65, 0.5, 0.05), (3.5, 0.4, 0.04)];
const FRAME: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.45), (1.59, 0.55, 0.25), (2.14, 0.35, 0.18), (2.3, 0.3, 0.15), (2.65, 0.2, 0.1)];
const UDU: &[(f32, f32, f32)] = &[(1.0, 1.0, 0.45), (2.02, 0.18, 0.2), (3.1, 0.05, 0.1)];

macro_rules! sound {
    ($note:expr, $name:expr, $freq:expr, $modes:expr $(, $k:ident : $v:expr)* $(,)?) => {
        Sound { note: $note, name: $name, freq: $freq, modes: $modes $(, $k: $v)*, ..BASE }
    };
}

static WORLD: &[Sound] = &[
    sound!(63, "Conga Open", 330.0, CONGA, noise: (2600.0, 0.9, 0.25, 0.012), bend: 0.04, pan: 0.25),
    sound!(62, "Conga Slap", 345.0, CONGA_SLAP, noise: (2900.0, 0.8, 1.1, 0.035), bend: 0.03, pan: 0.25, level: 0.9),
    sound!(64, "Tumba", 225.0, CONGA, noise: (2200.0, 0.9, 0.22, 0.012), bend: 0.05, pan: 0.45),
    sound!(60, "Bongo High", 440.0, BONGO, noise: (3400.0, 1.0, 0.3, 0.008), bend: 0.06, bend_t: 0.02, pan: -0.2),
    sound!(61, "Bongo Low", 305.0, BONGO, noise: (3000.0, 1.0, 0.3, 0.008), bend: 0.06, bend_t: 0.02, pan: -0.1),
    sound!(65, "Timbale High", 520.0, TIMBALE, noise: (4200.0, 0.7, 0.5, 0.02), bend: 0.02, pan: -0.45, level: 0.7),
    sound!(66, "Timbale Low", 385.0, TIMBALE, noise: (3800.0, 0.7, 0.5, 0.02), bend: 0.02, pan: -0.55, level: 0.7),
    sound!(56, "Cowbell", 545.0, COWBELL, noise: (3500.0, 1.0, 0.2, 0.006), pan: -0.3, level: 0.55),
    sound!(67, "Agogo High", 930.0, AGOGO, noise: (5000.0, 1.0, 0.15, 0.004), pan: 0.5, level: 0.8),
    sound!(68, "Agogo Low", 660.0, AGOGO, noise: (4500.0, 1.0, 0.15, 0.004), pan: 0.5, level: 0.8),
    sound!(75, "Claves", 2500.0, CLAVES, noise: (4000.0, 1.0, 0.15, 0.003), pan: 0.35, level: 1.0),
    sound!(76, "Wood Block High", 1150.0, WOODBLOCK, noise: (3000.0, 1.0, 0.2, 0.004), pan: -0.35, level: 0.9),
    sound!(77, "Wood Block Low", 820.0, WOODBLOCK, noise: (2600.0, 1.0, 0.2, 0.004), pan: -0.35, level: 0.9),
    sound!(70, "Maracas", 0.0, &[], noise: (5200.0, 1.2, 0.5, 0.005), pattern: Pattern::Grains { rate: 900.0, dur: 0.09 }, pan: 0.6, level: 0.45),
    sound!(82, "Shaker", 0.0, &[], noise: (6500.0, 0.9, 0.45, 0.006), pattern: Pattern::Grains { rate: 1400.0, dur: 0.14 }, pan: -0.6, level: 0.25),
    sound!(69, "Cabasa", 0.0, &[], noise: (8000.0, 1.4, 0.45, 0.004), pattern: Pattern::Grains { rate: 1800.0, dur: 0.1 }, pan: 0.65, level: 0.4),
    sound!(54, "Tambourine", 5300.0, JINGLES, noise: (8500.0, 1.2, 0.5, 0.02),
        pattern: Pattern::Grains { rate: 380.0, dur: 0.07 }, pan: -0.5, level: 0.15),
    sound!(73, "Guiro Short", 0.0, &[], noise: (2700.0, 3.0, 1.2, 0.006),
        pattern: Pattern::Pulses { rate: 55.0, dur: 0.12, accel: 0.4, fade: 0.0, swell: 0.0 }, pan: 0.4),
    sound!(74, "Guiro Long", 0.0, &[], noise: (2500.0, 3.0, 1.2, 0.006),
        pattern: Pattern::Pulses { rate: 42.0, dur: 0.42, accel: 0.8, fade: 0.0, swell: 0.0 }, pan: 0.4),
    sound!(81, "Triangle Open", 610.0, TRIANGLE, noise: (6500.0, 0.8, 0.05, 0.002), pan: 0.7, level: 0.5, choke: 1),
    sound!(80, "Triangle Mute", 610.0, TRIANGLE_MUTE, noise: (6500.0, 0.8, 0.05, 0.002), pan: 0.7, level: 0.7, choke: 1),
    sound!(58, "Vibraslap", 2100.0, VIBRASLAP, noise: (3200.0, 3.0, 0.4, 0.008),
        pattern: Pattern::Pulses { rate: 27.0, dur: 0.9, accel: 0.15, fade: 4.0, swell: 0.0 }, pan: -0.4, level: 0.8),
    sound!(84, "Djembe Bass", 78.0, DJEMBE_BASS, noise: (900.0, 0.7, 0.25, 0.015), bend: 0.12, bend_t: 0.04),
    sound!(85, "Djembe Tone", 330.0, DJEMBE_TONE, noise: (2400.0, 0.8, 0.35, 0.01), bend: 0.05),
    sound!(86, "Djembe Slap", 390.0, DJEMBE_SLAP, noise: (3300.0, 0.7, 1.3, 0.04), bend: 0.04, level: 0.85),
    sound!(87, "Cajon Bass", 92.0, CAJON_BASS, noise: (4200.0, 0.6, 0.12, 0.09), bend: 0.08, bend_t: 0.03),
    sound!(88, "Cajon Slap", 265.0, CAJON_SLAP, noise: (3600.0, 0.6, 1.0, 0.11), bend: 0.03, level: 0.85),
];

static ORCHESTRAL: &[Sound] = &[
    sound!(41, "Timpani D", 73.4, TIMPANI, noise: (420.0, 0.7, 0.35, 0.03), bend: 0.015, bend_t: 0.08, pan: -0.35),
    sound!(43, "Timpani G", 98.0, TIMPANI, noise: (460.0, 0.7, 0.35, 0.03), bend: 0.015, bend_t: 0.08, pan: -0.25),
    sound!(45, "Timpani C", 130.8, TIMPANI, noise: (520.0, 0.7, 0.35, 0.03), bend: 0.015, bend_t: 0.08, pan: -0.15),
    sound!(47, "Timpani F", 174.6, TIMPANI, noise: (600.0, 0.7, 0.35, 0.03), bend: 0.015, bend_t: 0.08, pan: -0.05),
    sound!(39, "Timpani Roll", 98.0, TIMPANI, noise: (460.0, 0.7, 0.2, 0.02),
        pattern: Pattern::Pulses { rate: 16.0, dur: 2.2, accel: 0.1, fade: 0.0, swell: 3.0 }, pan: -0.25, level: 0.17),
    sound!(35, "Concert Bass Drum", 52.0, BASS_DRUM, noise: (260.0, 0.7, 0.5, 0.05), bend: 0.03, bend_t: 0.06, pan: 0.3),
    sound!(38, "Concert Snare", 215.0, SNARE, noise: (4800.0, 0.5, 1.2, 0.22), bend: 0.02, pan: 0.1, level: 0.8),
    sound!(40, "Snare Roll", 215.0, SNARE, noise: (4800.0, 0.5, 0.6, 0.15),
        pattern: Pattern::Pulses { rate: 24.0, dur: 1.8, accel: 0.0, fade: 0.0, swell: 2.0 }, pan: 0.1, level: 0.35),
    sound!(49, "Clash Cymbals", 410.0, CYMBAL, noise: (6500.0, 0.5, 0.9, 1.2), pan: 0.45, level: 0.45),
    sound!(51, "Suspended Cymbal", 380.0, CYMBAL, noise: (5500.0, 0.5, 0.3, 0.8), bloom: 0.08, pan: 0.5, level: 0.45),
    sound!(57, "Cymbal Swell", 380.0, CYMBAL, noise: (5500.0, 0.5, 0.15, 0.4),
        pattern: Pattern::Pulses { rate: 20.0, dur: 2.5, accel: 0.0, fade: 0.0, swell: 6.0 }, pan: 0.5, level: 0.07),
    sound!(52, "Tam-Tam", 62.0, TAMTAM, noise: (900.0, 0.6, 0.4, 0.08), bloom: 0.35, pan: -0.5, level: 0.4),
    sound!(55, "Chinese Gong", 260.0, GONG, noise: (1500.0, 0.6, 0.3, 0.03), bend: -0.06, bend_t: 0.5, pan: -0.45, level: 0.5),
    sound!(81, "Triangle", 610.0, TRIANGLE, noise: (6500.0, 0.8, 0.05, 0.002), pan: 0.6, level: 0.5),
    sound!(54, "Tambourine", 5300.0, JINGLES, noise: (8500.0, 1.2, 0.5, 0.02),
        pattern: Pattern::Grains { rate: 380.0, dur: 0.07 }, pan: 0.35, level: 0.15),
    sound!(83, "Sleigh Bells", 3900.0, SLEIGH, noise: (8000.0, 1.0, 0.3, 0.02),
        pattern: Pattern::Grains { rate: 300.0, dur: 0.35 }, pan: 0.55, level: 0.09),
    sound!(76, "Wood Block", 1000.0, WOODBLOCK, noise: (2800.0, 1.0, 0.2, 0.004), pan: 0.2, level: 0.9),
    sound!(85, "Castanets", 2300.0, CASTANETS, noise: (3500.0, 1.0, 0.4, 0.004),
        pattern: Pattern::Pulses { rate: 32.0, dur: 0.05, accel: 0.0, fade: 0.0, swell: 0.0 }, pan: -0.3, level: 0.6),
    sound!(86, "Slapstick", 1400.0, CASTANETS, noise: (2500.0, 0.8, 1.4, 0.012),
        pattern: Pattern::Pulses { rate: 70.0, dur: 0.02, accel: 0.0, fade: 0.0, swell: 0.0 }, pan: -0.15, level: 0.7),
];

static ETHNIC: &[Sound] = &[
    sound!(36, "Taiko Don", 58.0, TAIKO, noise: (320.0, 0.7, 0.6, 0.04), bend: 0.08, bend_t: 0.06),
    sound!(37, "Taiko Ka (Rim)", 1500.0, WOODBLOCK, noise: (3000.0, 1.0, 0.4, 0.005), pan: -0.2, level: 0.9),
    sound!(38, "Shime-daiko", 430.0, SHIME, noise: (3200.0, 0.8, 0.5, 0.012), bend: 0.03, pan: 0.3, level: 0.85),
    sound!(41, "Tabla Ge (Bayan)", 98.0, BAYAN, noise: (700.0, 0.8, 0.2, 0.015), bend: -0.14, bend_t: 0.12, pan: -0.25),
    sound!(42, "Tabla Ke", 140.0, BAYAN_KE, noise: (1800.0, 0.8, 0.6, 0.015), pan: -0.25, level: 0.8),
    sound!(43, "Tabla Na", 290.0, TABLA_NA, noise: (4500.0, 1.0, 0.3, 0.006), pan: 0.25, level: 0.7),
    sound!(44, "Tabla Tin", 290.0, TABLA_TIN, noise: (4000.0, 1.0, 0.2, 0.005), pan: 0.25, level: 0.75),
    sound!(45, "Tabla Tun", 290.0, TABLA_TUN, noise: (3000.0, 1.0, 0.15, 0.005), pan: 0.25),
    sound!(46, "Darbuka Doum", 105.0, DARBUKA_DOUM, noise: (800.0, 0.8, 0.3, 0.015), bend: 0.06, pan: 0.1),
    sound!(47, "Darbuka Tek", 620.0, DARBUKA_TEK, noise: (5200.0, 0.8, 0.8, 0.012), pan: 0.15, level: 0.6),
    sound!(48, "Darbuka Ka", 560.0, DARBUKA_TEK, noise: (4200.0, 0.8, 0.5, 0.008), pan: 0.05, level: 0.45),
    sound!(49, "Frame Drum", 110.0, FRAME, noise: (1100.0, 0.7, 0.35, 0.02), bend: 0.04, pan: -0.35),
    sound!(50, "Bodhran", 95.0, FRAME, noise: (1600.0, 0.7, 0.6, 0.025), bend: 0.05, pan: -0.4),
    sound!(51, "Udu", 118.0, UDU, noise: (900.0, 0.8, 0.15, 0.01), bend: -0.12, bend_t: 0.09, pan: 0.35),
    sound!(52, "Riq Jingles", 5800.0, JINGLES, noise: (9000.0, 1.2, 0.45, 0.015),
        pattern: Pattern::Grains { rate: 420.0, dur: 0.05 }, pan: 0.5, level: 0.18),
    sound!(53, "Talking Drum", 180.0, DJEMBE_TONE, noise: (2000.0, 0.8, 0.25, 0.01), bend: -0.18, bend_t: 0.16, pan: -0.1),
];

/// Pad rows (note, name) for the channel rack, for any percussion kit id.
pub fn pads(id: &str) -> Option<Vec<(u8, &'static str)>> {
    kit(id).map(|k| k.iter().map(|s| (s.note, s.name)).collect())
}

fn kit(id: &str) -> Option<&'static [Sound]> {
    match id {
        "worldperc" => Some(WORLD),
        "orchperc" => Some(ORCHESTRAL),
        "ethnicperc" => Some(ETHNIC),
        _ => None,
    }
}

pub fn create(id: &str) -> Option<(Box<dyn Processor>, Arc<ParamSet>)> {
    let sounds = kit(id)?;
    let p = ParamSet::new(PARAMS);
    Some((Box::new(Percussion::new(p.clone(), sounds)), p))
}

// --- engine -------------------------------------------------------------------

const MAX_MODES: usize = 16;

#[derive(Clone, Copy, Default)]
struct ModeState {
    inc: f32,
    phase: f32,
    amp: f32,
    gain: f32,
    coef: f32,
}

#[derive(Clone, Copy, Default)]
struct Voice {
    sound: usize,
    active: bool,
    t: f32,
    vel: f32,
    modes: [ModeState; MAX_MODES],
    n_modes: usize,
    noise_env: f32,
    noise_gain: f32,
    noise_coef: f32,
    bp: Biquad,
    hp: Biquad,
    next_pulse: f32,
    pulses: u32,
    pan: (f32, f32),
    rng: u32,
}

impl Voice {
    #[inline]
    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
    /// Feeds energy into the modes and the noise band.
    fn excite(&mut self, g: f32) {
        for m in &mut self.modes[..self.n_modes] {
            m.amp += m.gain * g;
        }
        self.noise_env += self.noise_gain * g;
    }
}

pub struct Percussion {
    p: Arc<ParamSet>,
    sounds: &'static [Sound],
    sr: f32,
    voices: [Voice; 24],
    next: usize,
    seed: u32,
    room: Room,
}

impl Percussion {
    fn new(p: Arc<ParamSet>, sounds: &'static [Sound]) -> Self {
        Self { p, sounds, sr: 48000.0, voices: [Voice::default(); 24], next: 0, seed: 0x1234_5678, room: Room::default() }
    }

    fn rand(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    fn trigger(&mut self, note: u8, vel: u8) {
        // notes outside the kit still play something: wrap them onto the pads
        let idx = self.sounds.iter().position(|s| s.note == note).unwrap_or(note as usize % self.sounds.len());
        let s = self.sounds[idx];
        if s.choke != 0 {
            for v in &mut self.voices {
                if v.active && self.sounds[v.sound].choke == s.choke {
                    v.active = false;
                }
            }
        }
        let sr = self.sr;
        let p = &self.p;
        let tune = 2f32.powf(p.get(0) / 12.0);
        let decay = p.get(1) / 100.0;
        let hard = p.get(2) / 100.0;
        let human = p.get(3) / 100.0;
        let width = p.get(4) / 100.0;
        let vsens = p.get(6) / 100.0;
        let vel = vel as f32 / 127.0;
        let r = [self.rand(), self.rand(), self.rand()];
        let vel_h = (vel * (1.0 + r[0] * 0.12 * human)).clamp(0.05, 1.0);
        let amp = (1.0 - vsens) + vsens * vel_h;
        // the hit is never quite the same pitch: head tension, where it is struck
        let detune = 2f32.powf(r[1] * human * 12.0 / 1200.0);
        // harder mallets and harder strikes excite the upper modes more
        let tilt = (hard - 0.5) * 1.4 + (vel_h - 0.75) * 0.9;
        let slot = self.next;
        self.next = (self.next + 1) % self.voices.len();
        let mut v = Voice {
            sound: idx,
            active: true,
            vel: amp,
            rng: self.seed ^ (note as u32).wrapping_mul(0x9E37_79B9),
            ..Voice::default()
        };
        let base = s.freq * tune * detune;
        let mut n = 0;
        for &(ratio, a, d) in s.modes.iter().take(MAX_MODES) {
            let f = base * ratio;
            if f <= 0.0 || f > sr * 0.45 {
                continue;
            }
            let jitter = 1.0 + self.rand() * 0.25 * human;
            // hard mallets shorten the upper modes a little (never to nothing)
            let d = (d * decay * (1.0 - 0.12 * (ratio - 1.0).max(0.0) * hard.min(0.5)).max(0.4)).clamp(0.005, 7.0);
            // brightening by mallet / velocity saturates after two octaves, so the
            // top partials of metals can't turn piercing
            let bright = ratio.min(4.0).powf(tilt);
            // the ear is most sensitive around 3–4 kHz: metals are pulled back there a little
            let ear = if s.modes.len() > 8 { 1.0 / (1.0 + 1.3 * (-((f / 3300.0).ln()).powi(2) * 2.5).exp()) } else { 1.0 };
            v.modes[n] = ModeState {
                inc: f / sr,
                phase: self.rand().abs(),
                amp: 0.0,
                gain: a * bright * ear * jitter,
                coef: (-1.0 / (d * sr)).exp(),
            };
            n += 1;
        }
        v.n_modes = n;
        let (nf, nq, na, nd) = s.noise;
        v.noise_gain = na * (0.5 + hard) * (0.6 + 0.6 * vel_h);
        v.noise_coef = (-1.0 / ((nd * (0.5 + 0.5 * decay)).max(0.001) * sr)).exp();
        let nf = (nf * tune.sqrt() * (0.85 + 0.3 * hard)).min(sr * 0.45);
        v.bp.set(BiquadKind::BandPass, sr, nf, nq, 0.0);
        v.hp.set(BiquadKind::HighPass, sr, (nf * 0.25).max(40.0), 0.7, 0.0);
        let pan = (s.pan + r[2] * 0.05 * human) * width;
        v.pan = pan_gains(pan);
        let first = match s.pattern {
            Pattern::Hit => 1.0,
            Pattern::Grains { .. } => 0.0,
            Pattern::Pulses { swell, .. } => 1.0 / (1.0 + swell),
        };
        if first > 0.0 {
            v.excite(first);
        }
        self.voices[slot] = v;
    }

    fn render(&self, v: &mut Voice, sr: f32) -> f32 {
        let s = &self.sounds[v.sound];
        let t = v.t;
        v.t += 1.0 / sr;
        let mut gesture_on = false;
        match s.pattern {
            Pattern::Hit => {}
            Pattern::Grains { rate, dur } => {
                if t < dur {
                    gesture_on = true;
                    // the shaker's beads: a swell of random collisions
                    let shape = (std::f32::consts::PI * t / dur).sin();
                    if v.rand().abs() < rate / sr * shape * 2.0 {
                        let g = 0.25 + 0.5 * v.rand().abs();
                        v.excite(g * shape);
                    }
                }
            }
            Pattern::Pulses { rate, dur, accel, fade, swell } => {
                if t < dur {
                    gesture_on = true;
                    if t >= v.next_pulse {
                        let x = t / dur;
                        let g = (-fade * t).exp() * (1.0 + swell * x) / (1.0 + swell);
                        let j = 0.85 + 0.15 * v.rand();
                        v.excite(g * j);
                        v.pulses += 1;
                        let r = rate * (1.0 + accel * x);
                        v.next_pulse = t + (1.0 / r) * (1.0 + 0.08 * v.rand());
                    }
                }
            }
        }
        let bend = 1.0 + s.bend * (-t / s.bend_t.max(1e-3)).exp() * (0.5 + 0.5 * v.vel);
        let mut y = 0.0;
        let mut energy = 0.0;
        for m in &mut v.modes[..v.n_modes] {
            m.phase += m.inc * bend;
            if m.phase >= 1.0 {
                m.phase -= 1.0;
            }
            y += (m.phase * TAU).sin() * m.amp;
            energy += m.amp;
            m.amp *= m.coef;
        }
        let nz = v.rand();
        let n = v.bp.process(v.hp.process(nz)) * v.noise_env;
        energy += v.noise_env;
        v.noise_env *= v.noise_coef;
        let bloom = if s.bloom > 0.0 { 1.0 - (-t / s.bloom).exp() } else { 1.0 };
        if !gesture_on && energy < 1e-4 {
            v.active = false;
        }
        (y * 0.35 * bloom + n * 0.9) * s.level * v.vel
    }
}

impl Processor for Percussion {
    fn prepare(&mut self, sr: f32, _: usize) {
        self.sr = sr;
    }
    fn all_notes_off(&mut self) {}
    fn process(&mut self, _: &ProcessCtx, midi: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
        let vol = db_to_gain(self.p.get(7));
        let room = self.p.get(5) / 100.0;
        let sr = self.sr;
        let mut ev = 0;
        for i in 0..l.len() {
            while ev < midi.len() && midi[ev].offset as usize <= i {
                let e = midi[ev];
                if e.data[0] & 0xF0 == 0x90 && e.data[2] > 0 {
                    self.trigger(e.data[1], e.data[2]);
                }
                ev += 1;
            }
            let (mut sl, mut sr_) = (0.0, 0.0);
            for vi in 0..self.voices.len() {
                if self.voices[vi].active {
                    let mut v = self.voices[vi];
                    let y = self.render(&mut v, sr);
                    sl += y * v.pan.0;
                    sr_ += y * v.pan.1;
                    self.voices[vi] = v;
                }
            }
            let (a, b) = self.room.process(sl, sr_, sr, 0.5, 0.45, room * 0.6);
            l[i] += soft_clip(a * vol);
            r[i] += soft_clip(b * vol);
        }
    }
}
