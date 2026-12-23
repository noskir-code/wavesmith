//! Menu bar and nested menus (instruments, effects, presets) with category
//! submenus, FL Studio / Acid Pro style.

use egui::{RichText, Ui};

use super::View;
use super::style::*;
use crate::app::*;
use crate::model::{Id, TrackKind};
use crate::plugin::PluginFormat;
use crate::shortcuts::Cmd;

/// Scrollable body for long submenus.
fn scroll_list(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical().max_height(480.0).show(ui, add);
}

fn checked_label(label: &str, checked: bool) -> RichText {
    if checked { RichText::new(format!("✓ {label}")).color(ACCENT3) } else { RichText::new(format!("   {label}")) }
}

impl View<'_> {
    fn item(&mut self, ui: &mut Ui, label: &str, cmd: Cmd) {
        let sc = self.app.keymap.label(cmd);
        if ui.add(egui::Button::new(label).shortcut_text(RichText::new(sc).color(DIM))).clicked() {
            let m = self.app.command_message(cmd);
            self.send(m);
        }
    }

    fn plain(&mut self, ui: &mut Ui, label: &str, msg: Message) {
        if ui.button(label).clicked() {
            self.send(msg);
        }
    }

    fn toggle(&mut self, ui: &mut Ui, label: &str, on: bool, msg: Message) {
        if ui.add(egui::Button::new(checked_label(label, on))).clicked() {
            self.send(msg);
        }
    }

    pub fn menus(&mut self, ui: &mut Ui) {
        let app = self.app;
        ui.menu_button("File", |ui| {
            self.item(ui, "New Project", Cmd::NewProject);
            self.item(ui, "Open Project...", Cmd::OpenProject);
            self.item(ui, "Save", Cmd::Save);
            self.item(ui, "Save As...", Cmd::SaveAs);
            ui.separator();
            self.item(ui, "Import Audio...", Cmd::ImportAudio);
            self.item(ui, "Import MIDI File...", Cmd::ImportMidi);
            ui.separator();
            self.item(ui, "Render / Export Audio...", Cmd::ExportAudio);
            self.item(ui, "Export MIDI File...", Cmd::ExportMidi);
            ui.separator();
            self.item(ui, "Quit", Cmd::Quit);
        });
        ui.menu_button("Edit", |ui| {
            self.item(ui, "Undo", Cmd::Undo);
            self.item(ui, "Redo", Cmd::Redo);
            ui.separator();
            self.item(ui, "Copy Clip", Cmd::Copy);
            self.item(ui, "Paste Clip at Cursor", Cmd::Paste);
            self.item(ui, "Duplicate Clip", Cmd::Duplicate);
            self.item(ui, "Delete Clip", Cmd::Delete);
            self.item(ui, "Split at Cursor", Cmd::Split);
            ui.separator();
            self.item(ui, "Quantize Notes", Cmd::Quantize);
            self.item(ui, "Mute/Unmute Clip", Cmd::MuteClip);
        });
        ui.menu_button("Insert", |ui| {
            self.item(ui, "Audio Track", Cmd::AddAudioTrack);
            self.plain(ui, "Instrument Track (Synth)", Message::AddTrack(TrackKind::Instrument));
            ui.separator();
            ui.label(RichText::new("Instrument track with...").size(11.0).color(DIM));
            self.instrument_menu(ui, InstTarget::NewTrack);
            ui.separator();
            self.plain(ui, "Plug-in Browser", Message::Dock(Dock::Plugins));
            self.plain(ui, "Master FX Chain...", Message::OpenFxChain(None, None));
        });
        ui.menu_button("Transport", |ui| {
            self.item(ui, "Play / Stop", Cmd::PlayStop);
            self.plain(ui, "Play from Start", Message::PlayFromStart);
            self.item(ui, "Record", Cmd::Record);
            self.item(ui, "Go to Start", Cmd::GoToStart);
            self.item(ui, "Go to End", Cmd::GoToEnd);
            self.item(ui, "Loop Playback", Cmd::Loop);
            self.item(ui, "Metronome", Cmd::Metronome);
            ui.separator();
            self.item(ui, "All Notes Off (Panic)", Cmd::Panic);
        });
        ui.menu_button("View", |ui| {
            ui.label(RichText::new("Workspaces").size(11.0).color(DIM));
            for w in Workflow::ALL {
                self.toggle(ui, &format!("{} {}", w.icon(), w.label()), app.workspace == w, Message::Workflow(w));
            }
            ui.separator();
            self.toggle(ui, "Browser", app.browser_visible, Message::ToggleBrowser);
            self.toggle(ui, "Inspector", app.inspector_visible, Message::ToggleInspector);
            self.toggle(ui, "Editor Panel", app.dock_visible, Message::ToggleDock);
            self.toggle(ui, "Action Bar (Easy Mode)", app.user.workflow_bar, Message::ToggleWorkflowBar);
            ui.separator();
            for (label, cmd) in [
                ("Mixer", Cmd::Mixer),
                ("Piano Roll", Cmd::PianoRoll),
                ("Channel Rack", Cmd::ChannelRack),
                ("Clip Editor", Cmd::ClipEditor),
                ("Samples", Cmd::Samples),
                ("Files", Cmd::Explorer),
                ("Plug-ins", Cmd::PluginManager),
            ] {
                self.item(ui, label, cmd);
            }
        });
        ui.menu_button("Options", |ui| {
            self.item(ui, "Settings...", Cmd::Settings);
            self.item(ui, "Keyboard Shortcuts...", Cmd::Shortcuts);
            self.toggle(ui, "Typing Keyboard to Piano", app.typing_keyboard, Message::ToggleTypingKeyboard);
            self.plain(ui, "Rescan Plug-ins", Message::RescanPlugins);
            self.toggle(ui, "Discord Rich Presence", app.user.discord_presence, Message::ToggleDiscord);
        });
        ui.menu_button("Help", |ui| {
            self.item(ui, "About Wavesmith", Cmd::About);
        });
    }

    /// Instrument categories as submenus; built-ins first, then VST3 / VST2.
    pub fn instrument_menu(&mut self, ui: &mut Ui, target: InstTarget) {
        let app = self.app;
        let current = match target {
            InstTarget::Replace(t) => app.project.track(t).and_then(|t| t.instrument.as_ref()).map(|s| s.name.clone()),
            InstTarget::NewTrack => None,
        };
        let msg = |c: DeviceChoice| match target {
            InstTarget::NewTrack => Message::AddInstrumentTrack(c),
            InstTarget::Replace(t) => Message::ReplaceInstrument(t, c),
        };
        for cat in crate::dsp::INSTRUMENT_CATEGORIES {
            let list: Vec<_> = crate::dsp::BUILTINS.iter().filter(|b| b.instrument && b.category == *cat).collect();
            if list.is_empty() {
                continue;
            }
            let has = list.iter().any(|b| current.as_deref() == Some(b.name));
            ui.menu_button(checked_label(cat, has), |ui| {
                scroll_list(ui, |ui| {
                    for b in list {
                        if ui.add(egui::Button::new(checked_label(b.name, current.as_deref() == Some(b.name)))).clicked() {
                            self.send(msg(DeviceChoice::Builtin(b.id)));
                        }
                    }
                });
            });
        }
        self.plugin_menus(ui, true, current.as_deref(), &msg);
    }

    /// Effect categories as submenus, inserting on `track` (None = master).
    pub fn effect_menu(&mut self, ui: &mut Ui, track: Option<Id>) {
        let msg = move |c: DeviceChoice| Message::AddDevice(track, c, false);
        for cat in crate::dsp::EFFECT_CATEGORIES {
            let list: Vec<_> = crate::dsp::BUILTINS.iter().filter(|b| !b.instrument && b.category == *cat).collect();
            if list.is_empty() {
                continue;
            }
            ui.menu_button(*cat, |ui| {
                scroll_list(ui, |ui| {
                    for b in list {
                        if ui.button(b.name).clicked() {
                            self.send(msg(DeviceChoice::Builtin(b.id)));
                        }
                    }
                });
            });
        }
        self.plugin_menus(ui, false, None, &msg);
    }

    fn plugin_menus(&mut self, ui: &mut Ui, instrument: bool, current: Option<&str>, msg: &dyn Fn(DeviceChoice) -> Message) {
        let app = self.app;
        let kind = if instrument { "Instruments" } else { "Effects" };
        let mut any = false;
        for (fmt, label) in [(PluginFormat::Vst3, "VST3"), (PluginFormat::Vst2, "VST2")] {
            let mut list: Vec<&crate::plugin::PluginInfo> = app.plugins.iter().filter(|p| p.format == fmt && p.instrument == instrument).collect();
            if list.is_empty() {
                continue;
            }
            if !any {
                ui.separator();
                any = true;
            }
            list.sort_by(|a, b| a.vendor.to_lowercase().cmp(&b.vendor.to_lowercase()).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
            ui.menu_button(format!("{label} {kind}"), |ui| {
                scroll_list(ui, |ui| {
                    for p in list {
                        let b = egui::Button::new(checked_label(&p.name, current == Some(p.name.as_str()))).shortcut_text(RichText::new(&p.vendor).color(DIM));
                        if ui.add(b).clicked() {
                            self.send(msg(DeviceChoice::Plugin(Box::new(p.clone()))));
                        }
                    }
                });
            });
        }
        if !any {
            ui.label(RichText::new("No VST plug-ins scanned — Options ▸ Rescan Plug-ins").size(11.0).color(DIM));
        }
    }

    /// Preset menu of a built-in device: Init, then one submenu per category.
    pub fn preset_menu(&mut self, ui: &mut Ui, r: DevRef) {
        let app = self.app;
        let Some((id, current)) = app.preset_context(&r) else { return };
        if ui.button("Init (defaults)").clicked() {
            self.send(Message::PresetInit(r));
        }
        ui.separator();
        let user = app.user_presets.get(&id).map(|v| v.as_slice()).unwrap_or(&[]);
        let mut groups: Vec<(String, Vec<crate::presets::PresetChoice>)> = vec![];
        for c in crate::presets::choices(&id, user) {
            match groups.iter_mut().find(|g| g.0 == c.category) {
                Some(g) => g.1.push(c),
                None => groups.push((c.category.clone(), vec![c])),
            }
        }
        for (cat, list) in groups {
            let has = list.iter().any(|c| current.as_deref() == Some(c.to_string().as_str()));
            ui.menu_button(checked_label(&format!("{cat}  ({})", list.len()), has), |ui| {
                scroll_list(ui, |ui| {
                    for c in list {
                        let on = current.as_deref() == Some(c.to_string().as_str());
                        if ui.add(egui::Button::new(checked_label(&c.name, on))).clicked() {
                            self.send(Message::LoadPreset(r, c.clone()));
                        }
                    }
                });
            });
        }
        if user.is_empty() {
            ui.label(RichText::new("No user presets yet — use Save").size(11.0).color(DIM));
        }
    }
}
