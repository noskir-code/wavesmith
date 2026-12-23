// No console window for release builds on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! Wavesmith — a DAW and audio recorder with VST2/VST3 hosting, MIDI,
//! microphone recording and built-in instruments and effects.

mod app;
mod audio;
mod branding;
mod device;
mod discord;
mod dsp;
mod engine;
mod graph;
mod midi;
mod midifx;
mod model;
mod platform;
mod presets;
mod plugin;
mod session;
mod settings;
mod shortcuts;
mod about;
mod samples;
mod task;
mod ui;
mod update;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    // Plug-in scanning runs in a child process so a crashing plug-in can't take the DAW down.
    if args.len() >= 4 && args[1] == "--scan-plugin" {
        std::process::exit(plugin::run_scanner_child(&args[2], &args[3]));
    }
    // Taskbar/launcher icon integration (desktop entry on Linux).
    branding::integrate();
    let options = eframe::NativeOptions {
        viewport: branding::viewport("Wavesmith", [1560.0, 960.0], [1080.0, 680.0]),
        ..Default::default()
    };
    // The main window; instrument / FX chain windows are extra viewports.
    eframe::run_native("Wavesmith", options, Box::new(|cc| Ok(Box::new(ui::Shell::new(cc)))))
}

#[cfg(test)]
mod tests;
