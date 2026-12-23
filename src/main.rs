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
mod ui;
mod update;

fn main() -> iced::Result {
    let args: Vec<String> = std::env::args().collect();
    // Plug-in scanning runs in a child process so a crashing plug-in can't take the DAW down.
    if args.len() >= 4 && args[1] == "--scan-plugin" {
        std::process::exit(plugin::run_scanner_child(&args[2], &args[3]));
    }
    // Taskbar/launcher icon integration (desktop entry on Linux).
    branding::integrate();
    // A daemon: the main window plus dedicated instrument / FX chain windows.
    iced::daemon(app::App::boot, app::App::update, app::App::view)
        .title(app::App::title)
        .subscription(app::App::subscription)
        .theme(app::App::theme)
        .antialiasing(true)
        .run()
}

#[cfg(test)]
mod tests;
