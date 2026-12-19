//! Plugin hosting: discovery (out-of-process scanning) and instantiation of
//! VST2 and VST3 plugins.

pub mod vst2;
pub mod vst3;
pub mod editor_window;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::device::{Device, DeviceFormat};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PluginInfo {
    pub name: String,
    pub vendor: String,
    pub format: PluginFormat,
    pub path: PathBuf,
    pub instrument: bool,
    /// VST3 class id (hex) — empty for VST2.
    pub class_id: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum PluginFormat {
    Vst2,
    Vst3,
}

impl From<PluginFormat> for DeviceFormat {
    fn from(f: PluginFormat) -> Self {
        match f {
            PluginFormat::Vst2 => DeviceFormat::Vst2,
            PluginFormat::Vst3 => DeviceFormat::Vst3,
        }
    }
}

/// Transport state published by the audio graph every block so that plugin
/// host callbacks (VST2 `audioMasterGetTime`) can answer from any thread.
pub struct HostTransport {
    pub sample_rate: AtomicU32,
    pub block_size: AtomicU32,
    pub sample_pos: AtomicI64,
    pub tempo_bits: AtomicU64,
    pub ppq_bits: AtomicU64,
    pub playing: AtomicBool,
    pub sig_num: AtomicU32,
    pub sig_den: AtomicU32,
}

pub static HOST_TRANSPORT: HostTransport = HostTransport {
    sample_rate: AtomicU32::new(48000),
    block_size: AtomicU32::new(512),
    sample_pos: AtomicI64::new(0),
    tempo_bits: AtomicU64::new(0x405E000000000000), // 120.0
    ppq_bits: AtomicU64::new(0),
    playing: AtomicBool::new(false),
    sig_num: AtomicU32::new(4),
    sig_den: AtomicU32::new(4),
};

impl HostTransport {
    pub fn tempo(&self) -> f64 {
        f64::from_bits(self.tempo_bits.load(Ordering::Relaxed))
    }
    pub fn ppq(&self) -> f64 {
        f64::from_bits(self.ppq_bits.load(Ordering::Relaxed))
    }
}

/// Instantiates a plugin. `max_block` and `sample_rate` are used to prepare it.
pub fn instantiate(info: &PluginInfo, sample_rate: f32, max_block: usize) -> Result<Device, String> {
    let mut dev = match info.format {
        PluginFormat::Vst2 => vst2::load(&info.path)?,
        PluginFormat::Vst3 => vst3::load(&info.path, &info.class_id)?,
    };
    dev.processor.prepare(sample_rate, max_block);
    Ok(dev)
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

pub use crate::platform::{vst2_dirs, vst3_dirs};

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>, want: &dyn Fn(&Path) -> Option<bool>) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        match want(&p) {
            Some(true) => out.push(p),
            Some(false) => {}
            None => {
                if p.is_dir() {
                    walk(&p, depth + 1, out, want);
                }
            }
        }
    }
}

/// Lists candidate plugin binaries/bundles without loading them.
pub fn find_candidates() -> Vec<(PluginFormat, PathBuf)> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for d in vst2_dirs() {
        let mut found = vec![];
        // .so (Linux), .dll (Windows) or .vst bundles (macOS)
        walk(&d, 0, &mut found, &|p| if crate::platform::is_vst2_candidate(p) { Some(true) } else { None });
        for f in found {
            if seen.insert(f.canonicalize().unwrap_or(f.clone())) {
                out.push((PluginFormat::Vst2, f));
            }
        }
    }
    for d in vst3_dirs() {
        let mut found = vec![];
        walk(&d, 0, &mut found, &|p| if p.extension().is_some_and(|e| e == "vst3") { Some(true) } else { None });
        for f in found {
            if seen.insert(f.canonicalize().unwrap_or(f.clone())) {
                out.push((PluginFormat::Vst3, f));
            }
        }
    }
    out
}

/// Scans one plugin inside the current process. Used by the `--scan-plugin`
/// child process mode so that a crashing plugin cannot take the DAW down.
pub fn scan_in_process(format: PluginFormat, path: &Path) -> Result<Vec<PluginInfo>, String> {
    match format {
        PluginFormat::Vst2 => vst2::scan(path).map(|i| vec![i]),
        PluginFormat::Vst3 => vst3::scan(path),
    }
}

/// Scans one plugin in a child process with a timeout.
pub fn scan_out_of_process(format: PluginFormat, path: &Path) -> Result<Vec<PluginInfo>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let fmt = match format {
        PluginFormat::Vst2 => "vst2",
        PluginFormat::Vst3 => "vst3",
    };
    let mut cmd = std::process::Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .arg("--scan-plugin")
        .arg(fmt)
        .arg(path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() > Duration::from_secs(20) {
                    let _ = child.kill();
                    return Err("scan timed out".into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    let mut out = String::new();
    use std::io::Read;
    if let Some(mut so) = child.stdout.take() {
        let _ = so.read_to_string(&mut out);
    }
    let line = out.lines().rev().find(|l| l.starts_with("WAVESMITH_SCAN:")).ok_or("plugin crashed during scan")?;
    serde_json::from_str(&line["WAVESMITH_SCAN:".len()..]).map_err(|e| e.to_string())
}

/// Entry point for the scanner child process.
pub fn run_scanner_child(format: &str, path: &str) -> i32 {
    let fmt = if format == "vst3" { PluginFormat::Vst3 } else { PluginFormat::Vst2 };
    match scan_in_process(fmt, Path::new(path)) {
        Ok(infos) => {
            println!("WAVESMITH_SCAN:{}", serde_json::to_string(&infos).unwrap_or_else(|_| "[]".into()));
            0
        }
        Err(e) => {
            eprintln!("scan failed: {e}");
            1
        }
    }
}

fn cache_path() -> PathBuf {
    crate::platform::config_dir().join("plugins.json")
}

pub fn load_cache() -> Vec<PluginInfo> {
    std::fs::read_to_string(cache_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_cache(list: &[PluginInfo]) {
    let p = cache_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(s) = serde_json::to_string_pretty(list) {
        let _ = std::fs::write(p, s);
    }
}

/// Full scan of all plugin folders (blocking; run on a worker thread).
pub fn full_scan() -> (Vec<PluginInfo>, Vec<String>) {
    let mut list = Vec::new();
    let mut errors = Vec::new();
    for (fmt, path) in find_candidates() {
        match scan_out_of_process(fmt, &path) {
            Ok(mut v) => list.append(&mut v),
            Err(e) => errors.push(format!("{}: {e}", path.display())),
        }
    }
    list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    save_cache(&list);
    (list, errors)
}

pub fn hex_encode(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len() * 2);
    for b in data {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn hex_decode(s: &str) -> Vec<u8> {
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect()
}
