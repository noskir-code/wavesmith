//! Application identity: window/taskbar icons on every platform.
//!
//! * Windows: the window icon is shown in the taskbar; `build.rs` also embeds
//!   `assets/wavesmith.ico` into the executable (Explorer, pinned taskbar).
//! * Linux: X11 taskbars use the window icon. Wayland compositors (KDE, GNOME)
//!   ignore window icons and look up the `.desktop` file matching the window's
//!   application id, so we register a per-user desktop entry and icon theme
//!   icons in `~/.local/share` (only rewritten when something changed).
//! * macOS: the Dock icon is set at runtime through `NSApplication`.
//!
//! Project files (`.wsp`) get their own icon (`assets/wavesmith-file-icon.*`):
//! a shared-mime-info type on Linux, per-user registry entries on Windows, and
//! a document type in the app bundle's Info.plist on macOS.

/// Application id (Wayland app_id / X11 WM_CLASS / desktop file name).
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub const APP_ID: &str = "wavesmith";

const ICON_256_RGBA: &[u8] = include_bytes!("../assets/icon-256.rgba");
/// Wordmark for dark backgrounds (menu bar, About).
pub const WORDMARK_SVG: &[u8] = include_bytes!("../assets/wavesmith-logo-on-dark.svg");
/// App icon (About dialog).
pub const ICON_SVG: &[u8] = include_bytes!("../assets/wavesmith-app-icon.svg");

/// File extension of Wavesmith projects.
pub const PROJECT_EXT: &str = "wsp";
/// MIME type of Wavesmith projects (Linux desktops).
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub const PROJECT_MIME: &str = "application/x-wavesmith-project";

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
    #[cfg(windows)]
    if let Err(e) = windows::register_project_files() {
        eprintln!("file association skipped: {e}");
    }
}

/// A project file given on the command line (double-clicked `.wsp`), if any.
pub fn project_from_args() -> Option<std::path::PathBuf> {
    std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(PROJECT_EXT)) && p.is_file())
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

    /// Project file icon (`mimetypes` context of the icon theme).
    const FILE_ICONS: &[(u32, &[u8])] = &[
        (16, include_bytes!("../assets/file-icons/wavesmith-file-16.png")),
        (24, include_bytes!("../assets/file-icons/wavesmith-file-24.png")),
        (32, include_bytes!("../assets/file-icons/wavesmith-file-32.png")),
        (48, include_bytes!("../assets/file-icons/wavesmith-file-48.png")),
        (64, include_bytes!("../assets/file-icons/wavesmith-file-64.png")),
        (128, include_bytes!("../assets/file-icons/wavesmith-file-128.png")),
        (256, include_bytes!("../assets/file-icons/wavesmith-file-256.png")),
        (512, include_bytes!("../assets/file-icons/wavesmith-file-512.png")),
    ];
    const FILE_ICON_SVG: &[u8] = include_bytes!("../assets/wavesmith-file-icon.svg");

    /// Icon name of the project MIME type ("application/x-…" -> "application-x-…").
    fn mime_icon_name() -> String {
        super::PROJECT_MIME.replace('/', "-")
    }

    /// shared-mime-info definition of `.wsp` project files.
    fn mime_xml() -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\">\n\
             \x20 <mime-type type=\"{mime}\">\n\
             \x20   <comment>Wavesmith project</comment>\n\
             \x20   <icon name=\"{icon}\"/>\n\
             \x20   <glob pattern=\"*.{ext}\"/>\n\
             \x20 </mime-type>\n\
             </mime-info>\n",
            mime = super::PROJECT_MIME,
            icon = mime_icon_name(),
            ext = super::PROJECT_EXT
        )
    }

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

        // project files: MIME type + its icon
        let file_icon = mime_icon_name();
        for (size, png) in FILE_ICONS {
            let p = hicolor.join(format!("{size}x{size}")).join("mimetypes").join(format!("{file_icon}.png"));
            changed |= write_if_changed(&p, png)?;
        }
        let p = hicolor.join("scalable").join("mimetypes").join(format!("{file_icon}.svg"));
        changed |= write_if_changed(&p, FILE_ICON_SVG)?;
        let mime_dir = base.join("mime");
        let mime_changed = write_if_changed(&mime_dir.join("packages").join(format!("{}.xml", super::APP_ID)), mime_xml().as_bytes())?;
        changed |= mime_changed;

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
             MimeType={mime};\n\
             Keywords=DAW;audio;music;recorder;MIDI;VST;\n\
             StartupWMClass={id}\n\
             StartupNotify=true\n",
            id = super::APP_ID,
            mime = super::PROJECT_MIME
        );
        let desktop = base.join("applications").join(format!("{}.desktop", super::APP_ID));
        changed |= write_if_changed(&desktop, entry.as_bytes())?;

        if mime_changed || !mime_dir.join("mime.cache").exists() {
            let _ = std::process::Command::new("update-mime-database")
                .arg(&mime_dir)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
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

#[cfg(windows)]
mod windows {
    //! Per-user file association for `.wsp` (HKEY_CURRENT_USER, no admin rights):
    //! the icon is the second icon resource of wavesmith.exe (see build.rs).
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegQueryValueExW,
        RegSetValueExW,
    };
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

    /// ProgID of Wavesmith projects.
    const PROG_ID: &str = "Wavesmith.Project";
    /// Resource id of the project icon embedded by build.rs.
    const FILE_ICON_ID: u32 = 2;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Sets the default value of `HKCU\Software\Classes\<key>`; true if it changed.
    fn set_default(key: &str, value: &str) -> std::io::Result<bool> {
        let path = wide(&format!("Software\\Classes\\{key}"));
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(std::io::Error::from_raw_os_error(rc as i32));
        }
        let want = wide(value);
        // current value (if any)
        let mut buf = vec![0u16; want.len() + 8];
        let mut size = (buf.len() * 2) as u32;
        let mut kind = 0u32;
        let rc = unsafe { RegQueryValueExW(hkey, std::ptr::null(), std::ptr::null(), &mut kind, buf.as_mut_ptr() as *mut u8, &mut size) };
        let same = rc == ERROR_SUCCESS && kind == REG_SZ && size as usize == want.len() * 2 && buf[..want.len()] == want[..];
        let result = if same {
            Ok(false)
        } else {
            let rc = unsafe { RegSetValueExW(hkey, std::ptr::null(), 0, REG_SZ, want.as_ptr() as *const u8, (want.len() * 2) as u32) };
            if rc == ERROR_SUCCESS { Ok(true) } else { Err(std::io::Error::from_raw_os_error(rc as i32)) }
        };
        unsafe { RegCloseKey(hkey) };
        result
    }

    pub fn register_project_files() -> std::io::Result<()> {
        let exe = std::env::current_exe()?;
        let exe = exe.to_string_lossy();
        let mut changed = false;
        changed |= set_default(&format!(".{}", super::PROJECT_EXT), PROG_ID)?;
        changed |= set_default(PROG_ID, "Wavesmith project")?;
        changed |= set_default(&format!("{PROG_ID}\\DefaultIcon"), &format!("\"{exe}\",-{FILE_ICON_ID}"))?;
        changed |= set_default(&format!("{PROG_ID}\\shell\\open\\command"), &format!("\"{exe}\" \"%1\""))?;
        if changed {
            // tell Explorer to refresh file icons
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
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
