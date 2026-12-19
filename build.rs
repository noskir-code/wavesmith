//! Build script: embeds the application icon and version info into the
//! Windows executable. No-op on other platforms.

fn main() {
    println!("cargo:rerun-if-changed=assets/wavesmith.ico");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/wavesmith.ico");
            res.set("ProductName", "Wavesmith");
            res.set("FileDescription", "Wavesmith DAW");
            if let Err(e) = res.compile() {
                println!("cargo:warning=could not embed the Windows icon: {e}");
            }
        }
    }
}
