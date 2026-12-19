//! Operating-system specific locations and conventions (Linux, macOS, Windows).

use std::path::PathBuf;

/// The user's home directory.
pub fn home_dir() -> PathBuf {
    #[allow(deprecated)]
    std::env::home_dir().unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" }))
}

/// Per-user configuration directory for Wavesmith.
pub fn config_dir() -> PathBuf {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        env("APPDATA").unwrap_or_else(|| home_dir().join("AppData").join("Roaming")).join("Wavesmith")
    } else if cfg!(target_os = "macos") {
        home_dir().join("Library").join("Application Support").join("Wavesmith")
    } else {
        env("XDG_CONFIG_HOME").unwrap_or_else(|| home_dir().join(".config")).join("wavesmith")
    }
}

/// Paths listed in a PATH-style environment variable (`:` on Unix, `;` on Windows).
pub fn env_paths(var: &str) -> Vec<PathBuf> {
    std::env::var_os(var).map(|v| std::env::split_paths(&v).filter(|p| !p.as_os_str().is_empty()).collect()).unwrap_or_default()
}

/// Standard VST2 plug-in folders.
pub fn vst2_dirs() -> Vec<PathBuf> {
    let mut v = env_paths("VST_PATH");
    let home = home_dir();
    if cfg!(windows) {
        let pf = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Program Files"));
        let common = std::env::var_os("CommonProgramFiles").map(PathBuf::from).unwrap_or_else(|| pf.join("Common Files"));
        v.extend([
            pf.join("VSTPlugins"),
            pf.join("Steinberg").join("VSTPlugins"),
            common.join("VST2"),
            common.join("Steinberg").join("VST2"),
        ]);
    } else if cfg!(target_os = "macos") {
        v.extend([home.join("Library/Audio/Plug-Ins/VST"), PathBuf::from("/Library/Audio/Plug-Ins/VST")]);
    } else {
        v.extend(env_paths("LXVST_PATH"));
        v.extend([
            home.join(".vst"),
            home.join(".lxvst"),
            PathBuf::from("/usr/lib/vst"),
            PathBuf::from("/usr/lib64/vst"),
            PathBuf::from("/usr/local/lib/vst"),
            PathBuf::from("/usr/lib/lxvst"),
            PathBuf::from("/usr/local/lib/lxvst"),
        ]);
    }
    v
}

/// Standard VST3 plug-in folders (as defined by the VST3 SDK).
pub fn vst3_dirs() -> Vec<PathBuf> {
    let mut v = env_paths("VST3_PATH");
    let home = home_dir();
    if cfg!(windows) {
        let common = std::env::var_os("CommonProgramFiles")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\Program Files\\Common Files"));
        v.push(common.join("VST3"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            v.push(PathBuf::from(local).join("Programs").join("Common").join("VST3"));
        }
    } else if cfg!(target_os = "macos") {
        v.extend([home.join("Library/Audio/Plug-Ins/VST3"), PathBuf::from("/Library/Audio/Plug-Ins/VST3")]);
    } else {
        v.extend([
            home.join(".vst3"),
            PathBuf::from("/usr/lib/vst3"),
            PathBuf::from("/usr/lib64/vst3"),
            PathBuf::from("/usr/local/lib/vst3"),
        ]);
    }
    v
}

/// Whether `path` looks like a VST2 plug-in for this platform.
pub fn is_vst2_candidate(path: &std::path::Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
    if cfg!(windows) {
        ext.as_deref() == Some("dll") && path.is_file()
    } else if cfg!(target_os = "macos") {
        ext.as_deref() == Some("vst") && path.is_dir()
    } else {
        ext.as_deref() == Some("so") && path.is_file()
    }
}

/// Folder name of the VST3 bundle architecture for this build.
pub fn vst3_arch_folder() -> &'static str {
    if cfg!(target_os = "macos") {
        "MacOS"
    } else if cfg!(windows) {
        if cfg!(target_arch = "aarch64") { "arm64-win" } else { "x86_64-win" }
    } else if cfg!(target_arch = "aarch64") {
        "aarch64-linux"
    } else {
        "x86_64-linux"
    }
}
