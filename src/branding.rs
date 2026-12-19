//! Application identity: window/taskbar icons on every platform.
//!
//! * Windows: the window icon is shown in the taskbar; `build.rs` also embeds
//!   `assets/wavesmith.ico` into the executable (Explorer, pinned taskbar).
//! * Linux: X11 taskbars use the window icon. Wayland compositors (KDE, GNOME)
//!   ignore window icons and look up the `.desktop` file matching the window's
//!   application id, so we register a per-user desktop entry and icon theme
//!   icons in `~/.local/share` (only rewritten when something changed).
//! * macOS: the Dock icon is set at runtime through `NSApplication`.

/// Application id (Wayland app_id / X11 WM_CLASS / desktop file name).
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub const APP_ID: &str = "wavesmith";

const ICON_256_RGBA: &[u8] = include_bytes!("../assets/icon-256.rgba");
/// Wordmark for dark backgrounds (menu bar, About).
pub const WORDMARK_SVG: &[u8] = include_bytes!("../assets/wavesmith-logo-on-dark.svg");
/// App icon (About dialog).
pub const ICON_SVG: &[u8] = include_bytes!("../assets/wavesmith-app-icon.svg");

pub fn window_icon() -> Option<iced::window::Icon> {
    iced::window::icon::from_rgba(ICON_256_RGBA.to_vec(), 256, 256).ok()
}

/// Window settings with the Wavesmith icon and application id applied.
pub fn window_settings(size: iced::Size, min_size: iced::Size) -> iced::window::Settings {
    #[allow(unused_mut)]
    let mut s = iced::window::Settings {
        size,
        min_size: Some(min_size),
        icon: window_icon(),
        exit_on_close_request: false,
        ..Default::default()
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        s.platform_specific.application_id = APP_ID.to_string();
    }
    s
}

/// Platform integration performed once at startup (before windows open).
pub fn integrate() {
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Err(e) = linux::install_desktop_entry() {
        eprintln!("desktop integration skipped: {e}");
    }
}

/// Sets the Dock icon. Must run on the main thread once the app is running.
pub fn set_dock_icon() {
    #[cfg(target_os = "macos")]
    macos::set_dock_icon();
}

#[cfg(all(unix, not(target_os = "macos")))]
mod linux {
    use std::path::{Path, PathBuf};

    const ICONS: &[(u32, &[u8])] = &[
        (16, include_bytes!("../assets/icons/wavesmith-16.png")),
        (24, include_bytes!("../assets/icons/wavesmith-24.png")),
        (32, include_bytes!("../assets/icons/wavesmith-32.png")),
        (48, include_bytes!("../assets/icons/wavesmith-48.png")),
        (64, include_bytes!("../assets/icons/wavesmith-64.png")),
        (128, include_bytes!("../assets/icons/wavesmith-128.png")),
        (256, include_bytes!("../assets/icons/wavesmith-256.png")),
        (512, include_bytes!("../assets/icons/wavesmith-512.png")),
    ];

    fn data_home() -> PathBuf {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::platform::home_dir().join(".local").join("share"))
    }

    /// Writes `data` to `path` only if the content differs. Returns true if written.
    fn write_if_changed(path: &Path, data: &[u8]) -> std::io::Result<bool> {
        if std::fs::read(path).is_ok_and(|cur| cur == data) {
            return Ok(false);
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, data)?;
        Ok(true)
    }

    pub fn install_desktop_entry() -> std::io::Result<()> {
        let base = data_home();
        let mut changed = false;
        let hicolor = base.join("icons").join("hicolor");
        for (size, png) in ICONS {
            let p = hicolor.join(format!("{size}x{size}")).join("apps").join(format!("{}.png", super::APP_ID));
            changed |= write_if_changed(&p, png)?;
        }
        let svg = hicolor.join("scalable").join("apps").join(format!("{}.svg", super::APP_ID));
        changed |= write_if_changed(&svg, super::ICON_SVG)?;

        // inside an AppImage the binary lives on a temporary mount: point the
        // launcher at the .AppImage file itself (set by the AppImage runtime)
        let exe = match std::env::var_os("APPIMAGE") {
            Some(p) if !p.is_empty() => std::path::PathBuf::from(p),
            _ => std::env::current_exe()?,
        };
        let exe = exe.to_string_lossy().replace('"', "\\\"");
        let entry = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Wavesmith\n\
             GenericName=Digital Audio Workstation\n\
             Comment=DAW and audio recorder with VST2/VST3 hosting\n\
             Exec=\"{exe}\" %F\n\
             Icon={id}\n\
             Terminal=false\n\
             Categories=AudioVideo;Audio;Midi;Recorder;Sequencer;\n\
             Keywords=DAW;audio;music;recorder;MIDI;VST;\n\
             StartupWMClass={id}\n\
             StartupNotify=true\n",
            id = super::APP_ID
        );
        let desktop = base.join("applications").join(format!("{}.desktop", super::APP_ID));
        changed |= write_if_changed(&desktop, entry.as_bytes())?;

        if changed {
            // Ask desktops to refresh their caches (best effort, all optional).
            for cmd in [
                vec!["update-desktop-database".to_string(), base.join("applications").to_string_lossy().to_string()],
                vec!["gtk-update-icon-cache".to_string(), "-f".to_string(), "-t".to_string(), hicolor.to_string_lossy().to_string()],
                vec!["kbuildsycoca6".to_string()],
            ] {
                let _ = std::process::Command::new(&cmd[0])
                    .args(&cmd[1..])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    const ICON_PNG: &[u8] = include_bytes!("../assets/icons/wavesmith-512.png");

    pub fn set_dock_icon() {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let data = NSData::with_bytes(ICON_PNG);
        if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
            let app = NSApplication::sharedApplication(mtm);
            unsafe { app.setApplicationIconImage(Some(&image)) };
        }
    }
}
