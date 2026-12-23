//! Samples explorer: sample sources, recursive scanning, category guessing
//! from file / folder names, and the factory sample library (one-shots and
//! loops rendered from Wavesmith's own built-in instruments).

use std::path::{Path, PathBuf};

use crate::audio::{self, ExportFormat};
use crate::device::{MidiEvent, ProcessCtx};
use crate::dsp;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Kick,
    Snare,
    HiHat,
    Cymbal,
    Tom,
    Percussion,
    Loop,
    Bass,
    Melodic,
    Vocal,
    Fx,
    Other,
}

impl Category {
    pub const ALL: [Category; 12] = [
        Category::Kick,
        Category::Snare,
        Category::HiHat,
        Category::Cymbal,
        Category::Tom,
        Category::Percussion,
        Category::Loop,
        Category::Bass,
        Category::Melodic,
        Category::Vocal,
        Category::Fx,
        Category::Other,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Category::Kick => "Kicks",
            Category::Snare => "Snares & Claps",
            Category::HiHat => "Hi-Hats",
            Category::Cymbal => "Cymbals",
            Category::Tom => "Toms",
            Category::Percussion => "Percussion",
            Category::Loop => "Loops",
            Category::Bass => "Bass",
            Category::Melodic => "Melodic",
            Category::Vocal => "Vocals",
            Category::Fx => "FX",
            Category::Other => "Other",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Category::Kick | Category::Snare | Category::HiHat | Category::Cymbal | Category::Tom => "●",
            Category::Percussion => "◍",
            Category::Loop => "⟲",
            Category::Bass | Category::Melodic => "♪",
            Category::Vocal => "♬",
            Category::Fx => "✶",
            Category::Other => "♪",
        }
    }
}

/// Guesses a category from the path (file and folder names), the way sample
/// packs are usually organised: "Kicks/kick_01.wav", "Loops/funk 98bpm.wav"...
pub fn classify(rel: &str) -> Category {
    let s = rel.to_lowercase().replace(['_', '-', '.', '/', '\\'], " ");
    // short tokens ("bd", "tam", "fx") must match whole words; longer ones may be prefixes ("kicks")
    let has = |words: &[&str]| words.iter().any(|w| s.split_whitespace().any(|t| if w.len() <= 3 { t == *w } else { t.starts_with(w) }));
    // a tempo in the name nearly always means a loop
    if has(&["loop", "groove", "beat", "break", "fill"]) || audio::guess_bpm_from_name(rel).is_some() {
        return Category::Loop;
    }
    if has(&["vox", "vocal", "voice", "choir", "acapella", "adlib", "chant"]) {
        return Category::Vocal;
    }
    if has(&["kick", "kik", "bd", "bassdrum", "808kick", "taiko", "timpani"]) {
        return Category::Kick;
    }
    if has(&["snare", "snr", "sd", "clap", "rim", "rimshot", "snap", "slapstick"]) {
        return Category::Snare;
    }
    if has(&["hat", "hats", "hihat", "hh", "chh", "ohh"]) {
        return Category::HiHat;
    }
    if has(&["cymbal", "crash", "ride", "splash", "china", "gong", "tam"]) {
        return Category::Cymbal;
    }
    if has(&["tom", "floor"]) {
        return Category::Tom;
    }
    if has(&[
        "perc", "conga", "bongo", "tumba", "timbale", "cowbell", "agogo", "clave", "wood", "block", "guiro", "triangle", "tambourine", "shaker", "cabasa", "maraca",
        "djembe", "cajon", "tabla", "darbuka", "udu", "bodhran", "frame", "shime", "riq", "castanet", "sleigh", "vibraslap", "bell",
    ]) {
        return Category::Percussion;
    }
    if has(&["bass", "sub", "808"]) {
        return Category::Bass;
    }
    if has(&["fx", "sfx", "riser", "sweep", "impact", "whoosh", "noise", "drone", "atmos", "texture", "transition", "uplifter", "downlifter"]) {
        return Category::Fx;
    }
    if has(&[
        "piano", "keys", "synth", "pad", "lead", "pluck", "chord", "stab", "guitar", "gtr", "string", "violin", "cello", "brass", "horn",
        "trumpet", "flute", "sax", "organ", "bell", "mallet", "marimba", "xylo", "arp", "melod", "note", "pads", "winds",
    ]) {
        return Category::Melodic;
    }
    Category::Other
}

#[derive(Clone, Debug)]
pub struct SampleEntry {
    pub name: String,
    pub path: PathBuf,
    /// Folder path relative to the scanned root ("" at the top).
    pub folder: String,
    pub category: Category,
}

const MAX_FILES: usize = 20_000;

/// Recursively lists the audio files below `root`.
pub fn scan(root: &Path) -> Vec<SampleEntry> {
    let mut out = vec![];
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut items: Vec<_> = rd.flatten().collect();
        items.sort_by_key(|e| e.file_name());
        for e in items {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let p = e.path();
            if p.is_dir() {
                if depth < 10 {
                    stack.push((p, depth + 1));
                }
            } else if audio::is_audio_file(&p) {
                let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().to_string();
                let folder = p.parent().and_then(|d| d.strip_prefix(root).ok()).map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or(name);
                out.push(SampleEntry { name: stem, category: classify(&rel), folder, path: p });
                if out.len() >= MAX_FILES {
                    return out;
                }
            }
        }
    }
    out.sort_by(|a, b| (a.folder.to_lowercase(), a.name.to_lowercase()).cmp(&(b.folder.to_lowercase(), b.name.to_lowercase())));
    out
}

/// Scans several files (favourites) that may live anywhere.
pub fn entries_for(paths: &[PathBuf]) -> Vec<SampleEntry> {
    paths
        .iter()
        .filter(|p| p.is_file())
        .map(|p| {
            let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let folder = p.parent().and_then(|d| d.file_name()).map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
            SampleEntry { category: classify(&p.to_string_lossy()), name, folder, path: p.clone() }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Factory library
// ---------------------------------------------------------------------------

/// Bump to re-render the factory library after sound changes.
const FACTORY_VERSION: u32 = 2;
const SR: u32 = 48_000;

pub fn factory_dir() -> PathBuf {
    crate::platform::config_dir().join("Samples").join("Factory")
}

pub fn factory_ready() -> bool {
    std::fs::read_to_string(factory_dir().join(".version")).is_ok_and(|v| v.trim() == FACTORY_VERSION.to_string())
}

fn ctx(bpm: f64) -> ProcessCtx {
    ProcessCtx { sample_rate: SR as f32, tempo: bpm, playing: true, pos_samples: 0, pos_beats: 0.0, sig_num: 4, sig_den: 4 }
}

/// Renders `(time s, note, velocity, length s)` events through a built-in instrument.
fn render(id: &str, preset: Option<&str>, events: &[(f32, u8, u8, f32)], secs: f32, bpm: f64) -> Option<(Vec<f32>, Vec<f32>)> {
    let mut dev = dsp::create_builtin(id)?;
    if let Some(name) = preset {
        if let Some(p) = crate::presets::factory(id).iter().find(|p| p.name == name) {
            crate::presets::apply(dev.control.as_ref(), p.values.iter().copied());
        }
    }
    dev.processor.prepare(SR as f32, 512);
    let total = (secs * SR as f32) as usize;
    let mut ev: Vec<(usize, MidiEvent)> = vec![];
    for &(t, n, v, len) in events {
        ev.push(((t * SR as f32) as usize, MidiEvent::note_on(0, 0, n, v)));
        ev.push((((t + len) * SR as f32) as usize, MidiEvent::note_off(0, 0, n)));
    }
    ev.sort_by_key(|e| e.0);
    let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
    let mut e = 0;
    let c = ctx(bpm);
    for (k, (cl, cr)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
        let pos = k * 512;
        let mut block = vec![];
        while e < ev.len() && ev[e].0 < pos + cl.len() {
            let mut m = ev[e].1;
            m.offset = ev[e].0.saturating_sub(pos) as u32;
            block.push(m);
            e += 1;
        }
        dev.processor.process(&c, &block, cl, cr);
    }
    Some((l, r))
}

/// Trims trailing silence, adds a tiny fade and normalises one-shots to -1 dBFS.
fn finish(l: &mut Vec<f32>, r: &mut Vec<f32>, trim: bool) {
    if trim {
        let end = l.iter().zip(r.iter()).rposition(|(a, b)| a.abs().max(b.abs()) > 1e-4).map(|i| i + 1).unwrap_or(0);
        let end = (end + SR as usize / 50).min(l.len());
        l.truncate(end);
        r.truncate(end);
        let fade = (SR as usize / 100).min(l.len());
        let n = l.len();
        for i in 0..fade {
            let g = i as f32 / fade as f32;
            l[n - 1 - i] *= g;
            r[n - 1 - i] *= g;
        }
    }
    let pk = l.iter().chain(r.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
    if pk > 1e-6 {
        let g = 0.89 / pk;
        l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= g);
    }
}

fn file_name(s: &str) -> String {
    s.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect()
}

/// A step pattern: one string per pad, 16 steps a bar, `x` loud, `o` soft.
fn pattern(rows: &[(u8, &str)], bpm: f64, bars: usize) -> Vec<(f32, u8, u8, f32)> {
    let step = 60.0 / bpm as f32 / 4.0;
    let mut ev = vec![];
    for bar in 0..bars {
        for (note, steps) in rows {
            for (i, c) in steps.chars().filter(|c| !c.is_whitespace()).enumerate() {
                let vel = match c {
                    'x' => 115,
                    'o' => 70,
                    _ => continue,
                };
                ev.push(((bar * 16 + i) as f32 * step, *note, vel, step * 0.9));
            }
        }
    }
    ev
}

/// Renders the factory library to [`factory_dir`]. Returns the number of files.
pub fn generate_factory() -> Result<usize, String> {
    generate_into(&factory_dir())
}

pub fn generate_into(root: &Path) -> Result<usize, String> {
    let root = root.to_path_buf();
    let _ = std::fs::remove_dir_all(&root);
    let mut count = 0;
    let mut write = |rel: String, l: Vec<f32>, r: Vec<f32>| -> Result<(), String> {
        let path = root.join(rel);
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        audio::write_file(&path, ExportFormat::Wav24, SR, &l, &r)?;
        count += 1;
        Ok(())
    };

    // drum machine one-shots
    for (note, name) in dsp::drums::PADS {
        let folder = match *note {
            36 => "Kicks",
            38 | 39 | 37 => "Snares & Claps",
            42 | 46 => "Hi-Hats",
            49 => "Cymbals",
            45 | 50 => "Toms",
            _ => "Percussion",
        };
        if let Some((mut l, mut r)) = render("drums", None, &[(0.0, *note, 112, 0.1)], 3.0, 120.0) {
            finish(&mut l, &mut r, true);
            write(format!("Drum Machine/{folder}/DM {}.wav", file_name(name)), l, r)?;
        }
    }
    // acoustic percussion one-shots
    for (id, kit) in [("worldperc", "World Percussion"), ("orchperc", "Orchestral Percussion"), ("ethnicperc", "Ethnic Drums")] {
        for (note, name) in dsp::percussion::pads(id).unwrap_or_default() {
            let secs = if id == "orchperc" { 9.0 } else { 4.0 };
            if let Some((mut l, mut r)) = render(id, Some("Dry & Close"), &[(0.0, note, 105, 0.1)], secs, 120.0) {
                finish(&mut l, &mut r, true);
                write(format!("Percussion/{kit}/{}.wav", file_name(name)), l, r)?;
            }
        }
    }
    // loops (the tempo in the name lets Wavesmith stretch them to the project)
    let loops: Vec<(&str, &str, Option<&str>, f64, Vec<(u8, &str)>)> = vec![
        (
            "Loops/Drums/Four On The Floor 120bpm.wav",
            "drums",
            None,
            120.0,
            vec![(36, "x...x...x...x..."), (39, "....x.......x..."), (42, "..x...x...x...x."), (46, "..............x.")],
        ),
        (
            "Loops/Drums/Boom Bap 90bpm.wav",
            "drums",
            None,
            90.0,
            vec![(36, "x......x..x....."), (38, "....x.......x..."), (42, "x.x.x.x.x.x.x.xo")],
        ),
        (
            "Loops/Drums/Breakbeat 128bpm.wav",
            "drums",
            None,
            128.0,
            vec![(36, "x.........x....."), (38, "....x..o.o..x..."), (42, "x.xox.x.x.xox.x.")],
        ),
        (
            "Loops/Percussion/Conga Tumbao 100bpm.wav",
            "worldperc",
            Some("Natural"),
            100.0,
            vec![(62, "..x.......x....."), (63, "......xx......xx"), (64, ".............x.."), (82, "xoxoxoxoxoxoxoxo")],
        ),
        (
            "Loops/Percussion/Latin Bell & Clave 105bpm.wav",
            "worldperc",
            Some("Natural"),
            105.0,
            vec![(75, "x..x...x..x.x..."), (56, "x.x.xx.xx.x.xx.x"), (70, "o.o.o.o.o.o.o.o.")],
        ),
        (
            "Loops/Percussion/Shaker 16ths 120bpm.wav",
            "worldperc",
            Some("Natural"),
            120.0,
            vec![(82, "xoooxoooxoooxooo")],
        ),
        (
            "Loops/Percussion/Djembe Groove 110bpm.wav",
            "worldperc",
            Some("Live Room"),
            110.0,
            vec![(84, "x.....x...x....."), (85, "..xx......xx...."), (86, "....x.x.....x.x.")],
        ),
        (
            "Loops/Percussion/Cajon Groove 95bpm.wav",
            "worldperc",
            Some("Natural"),
            95.0,
            vec![(87, "x.....x...x....."), (88, "....x.......x..o"), (82, "o.o.o.o.o.o.o.o.")],
        ),
        (
            "Loops/World/Taiko Ensemble 90bpm.wav",
            "ethnicperc",
            Some("Live Room"),
            90.0,
            vec![(36, "x..x..x...x.x..."), (38, "..x.x..x.xx..xxx"), (37, "x...x...x...x...")],
        ),
        (
            "Loops/World/Tabla Theka 95bpm.wav",
            "ethnicperc",
            Some("Natural"),
            95.0,
            vec![(41, "x.....x...x....."), (43, "..x.x...x...x.x."), (44, "...........x...."), (42, "......x.......x.")],
        ),
        (
            "Loops/World/Darbuka Maqsum 100bpm.wav",
            "ethnicperc",
            Some("Natural"),
            100.0,
            vec![(46, "x.....x.....x..."), (47, "...x.....x.x..x."), (48, ".o.o.o.o.o.o.o.o")],
        ),
    ];
    for (rel, id, preset, bpm, rows) in loops {
        let bars = 2;
        let ev = pattern(&rows, bpm, bars);
        let secs = (bars as f64 * 4.0 * 60.0 / bpm) as f32;
        // render one bar extra and fold the ring-out back onto the start so the loop is seamless
        if let Some((mut l, mut r)) = render(id, preset, &ev, secs + 2.0, bpm) {
            let n = (secs * SR as f32) as usize;
            for i in n..l.len() {
                l[i - n] += l[i];
                r[i - n] += r[i];
            }
            l.truncate(n);
            r.truncate(n);
            finish(&mut l, &mut r, false);
            write(rel.to_string(), l, r)?;
        }
    }
    // melodic one-shots (C, so they are easy to retune)
    let shots: &[(&str, &str, Option<&str>, &[u8], f32)] = &[
        ("Melodic/Piano", "grandpiano", None, &[48, 60], 2.5),
        ("Melodic/Piano", "uprightpiano", None, &[60], 2.5),
        ("Melodic/Guitar", "acgtr", None, &[48, 60], 2.0),
        ("Melodic/Guitar", "elgtr", None, &[48], 1.5),
        ("Bass", "bassgtr", None, &[36, 43], 1.2),
        ("Bass", "bassbox", None, &[36], 0.8),
        ("Melodic/Strings", "strings", None, &[48, 60], 2.0),
        ("Melodic/Brass & Winds", "trumpet", None, &[60], 1.2),
        ("Melodic/Brass & Winds", "flute", None, &[72], 1.2),
        ("Melodic/Brass & Winds", "flute", Some("Pan Flute"), &[72], 1.2),
        ("Melodic/Mallets", "xylophone", None, &[72], 0.5),
        ("Melodic/Synth", "superpad", None, &[48, 60], 3.0),
        ("Melodic/Synth", "synth", None, &[48, 60], 1.0),
        ("FX/Atmos", "atmos", None, &[48], 4.0),
    ];
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    for (folder, id, preset, notes, len) in shots {
        let Some(info) = dsp::builtin_info(id) else { continue };
        for n in *notes {
            let label = preset.unwrap_or(info.name);
            let name = format!("{label} {}{}", NAMES[(*n % 12) as usize], *n as i32 / 12 - 1);
            if let Some((mut l, mut r)) = render(id, *preset, &[(0.0, *n, 100, *len)], len + 6.0, 120.0) {
                finish(&mut l, &mut r, true);
                write(format!("{folder}/{}.wav", file_name(&name)), l, r)?;
            }
        }
    }
    std::fs::write(root.join(".version"), FACTORY_VERSION.to_string()).map_err(|e| e.to_string())?;
    Ok(count)
}
