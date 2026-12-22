//! Build script: embeds the application icon, the project-file icon and
//! version info into the Windows executable. No-op on other platforms.

fn main() {
    println!("cargo:rerun-if-changed=assets/wavesmith.ico");
    println!("cargo:rerun-if-changed=assets/wavesmith-file-icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/wavesmith.ico");
            // icon resource 2: Wavesmith project files (.wsp), used by the
            // file association registered at startup (src/branding.rs)
            res.set_icon_with_id("assets/wavesmith-file-icon.ico", "2");
            res.set("ProductName", "Wavesmith");
            res.set("FileDescription", "Wavesmith DAW");
            if let Err(e) = res.compile() {
                println!("cargo:warning=could not embed the Windows icon: {e}");
            }
        }
    }
}
