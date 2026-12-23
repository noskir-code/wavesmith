//! Inspector panel (right side): settings of the selected track, its
//! instrument and effects, and the selected clip — like Flowave's track
//! settings or After Effects' "Effect Controls".

use egui::{Align, Layout, RichText, ScrollArea, Stroke, Ui, vec2};

use super::View;
use super::style::*;
use super::widgets::*;
use crate::app::*;
use crate::model::{ClipContent, DeviceSpec, Id, TrackKind};

fn section(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    egui::CollapsingHeader::new(RichText::new(title).size(12.5).color(TEXT).strong()).default_open(true).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        add(ui)
    });
}

fn row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized([62.0, 20.0], egui::Label::new(RichText::new(label).size(11.5).color(DIM)));
        add(ui)
    });
}

impl View<'_> {
    pub fn inspector(&mut self, ui: &mut Ui) {
        // Lay the content out in a child UI bounded (and clipped) to the panel,
        // then claim exactly the panel's rect: wide rows can no longer push the
        // panel wider, so its size stays the same whatever is selected.
        let rect = ui.available_rect_before_wrap();
        let mut body = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
        body.set_clip_rect(rect.intersect(ui.clip_rect()));
        self.inspector_body(&mut body);
        ui.allocate_rect(rect, egui::Sense::hover());
    }

    fn inspector_body(&mut self, ui: &mut Ui) {
        let app = self.app;
        ui.horizontal(|ui| {
            let tabs = vec![((), "☰ Inspector".to_string())];
            panel_tabs(ui, &tabs, Some(()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, "✕", 12.0).on_hover_text("Hide the inspector").clicked() {
                    self.send(Message::ToggleInspector);
                }
            });
        });
        ui.separator();
        ScrollArea::vertical().id_salt("inspector").auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            match app.sel_track.and_then(|t| app.project.track(t)) {
                Some(t) => self.track_inspector(ui, t.id),
                None => {
                    ui.label(RichText::new("Select a track to see its settings here.").size(12.0).color(DIM));
                }
            }
            if app.selected_clip().is_some() {
                ui.add_space(4.0);
                self.clip_inspector(ui);
            }
            ui.add_space(4.0);
            self.master_inspector(ui);
        });
    }

    fn track_inspector(&mut self, ui: &mut Ui, id: Id) {
        let app = self.app;
        let Some(t) = app.project.track(id) else { return };
        let color = rgb(t.color);
        // title card
        egui::Frame::NONE.fill(mix(PANEL2, color, 0.15)).corner_radius(5).stroke(Stroke::new(1.0, color)).inner_margin(8).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, bar) = ui.allocate_exact_size(vec2(10.0, 34.0), egui::Sense::click());
                ui.painter().rect_filled(r, 2, color);
                let bar = bar.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Choose the track color");
                egui::Popup::menu(&bar).id(ui.make_persistent_id(("insp_color", id))).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    if let Some(c) = super::widgets::color_palette(ui, t.color) {
                        self.send(Message::TrackColor(id, c));
                    }
                });
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let mut name = t.name.clone();
                    if ui.add(egui::TextEdit::singleline(&mut name).font(prop(15.0)).desired_width(ui.available_width())).changed() {
                        self.send(Message::TrackRename(id, name));
                    }
                    ui.label(
                        RichText::new(match t.kind {
                            TrackKind::Audio => format!("♒ Audio track · {} clips", t.clips.len()),
                            TrackKind::Instrument => format!("♫ Instrument track · {} clips", t.clips.len()),
                        })
                        .size(11.0)
                        .color(DIM),
                    );
                });
            });
        });
        section(ui, "Track", |ui| {
            row(ui, "Volume", |ui| {
                let mut v = t.volume_db;
                ui.spacing_mut().slider_width = (ui.available_width() - 84.0).max(60.0);
                if ui.add(egui::Slider::new(&mut v, -60.0..=6.0).step_by(0.1).suffix(" dB").fixed_decimals(1)).changed() {
                    self.send(Message::TrackVolume(id, v));
                }
            });
            row(ui, "Pan", |ui| {
                let mut p = t.pan * 100.0;
                ui.spacing_mut().slider_width = (ui.available_width() - 84.0).max(60.0);
                if ui.add(egui::Slider::new(&mut p, -100.0..=100.0).step_by(1.0).fixed_decimals(0)).changed() {
                    self.send(Message::TrackPan(id, p / 100.0));
                }
            });
            // Wraps onto a second line when the panel is narrow.
            ui.horizontal_wrapped(|ui| {
                for (label, on, c, msg) in [
                    ("Mute", t.mute, MUTE, Message::TrackMute(id)),
                    ("Solo", t.solo, SOLO, Message::TrackSolo(id)),
                    ("● Arm", t.armed, REC, Message::TrackArm(id)),
                    ("◉ Mon", t.monitor, PLAY, Message::TrackMonitor(id)),
                ] {
                    if mini(ui, label, on, c).clicked() {
                        self.send(msg);
                    }
                }
            });
            let m = app.meters.get(&id).copied().unwrap_or((0.0, 0.0));
            row(ui, "Level", |ui| {
                let w = ui.available_width();
                meter(ui, m.0, m.1, false, vec2(w, 10.0));
            });
        });

        if t.kind == TrackKind::Instrument {
            section(ui, "Instrument", |ui| {
                ui.horizontal(|ui| {
                    let label = t.instrument.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| "Choose...".into());
                    ui.menu_button(RichText::new(format!("{label} ▾")).color(ACCENT), |ui| self.instrument_menu(ui, InstTarget::Replace(id)))
                        .response
                        .on_hover_text("Replace the instrument");
                    if tb(ui, "Open ↗").on_hover_text("Open the instrument window (knobs, keyboard, channel options)").clicked() {
                        self.send(Message::OpenInstrument(id));
                    }
                });
                if let Some(slot) = &t.instrument {
                    let r = DevRef { track: Some(id), slot: slot.id };
                    if matches!(slot.spec, DeviceSpec::Builtin { .. }) {
                        ui.horizontal(|ui| {
                            if tb(ui, "◀").on_hover_text("Previous preset").clicked() {
                                self.send(Message::PresetStep(r, -1));
                            }
                            let name = slot.preset.clone().unwrap_or_else(|| "Preset...".into());
                            ui.menu_button(RichText::new(format!("{name} ▾")).size(12.0), |ui| self.preset_menu(ui, r));
                            if tb(ui, "▶").on_hover_text("Next preset").clicked() {
                                self.send(Message::PresetStep(r, 1));
                            }
                        });
                    }
                    let summary = t.channel.summary();
                    if !summary.is_empty() {
                        ui.label(RichText::new(format!("Channel options: {summary}")).size(11.0).color(ACCENT2));
                    }
                }
            });
        }

        section(ui, &format!("Effects ({})", t.fx.len()), |ui| {
            self.device_list(ui, Some(id));
        });
    }

    /// Effect chain as a list (After Effects "Effect Controls" style).
    fn device_list(&mut self, ui: &mut Ui, track: Option<Id>) {
        let app = self.app;
        let fx = match track {
            Some(t) => app.project.track(t).map(|t| t.fx.as_slice()).unwrap_or(&[]),
            None => app.project.master.fx.as_slice(),
        };
        if fx.is_empty() {
            ui.label(RichText::new("No effects yet").size(11.5).color(DIM));
        }
        for (i, s) in fx.iter().enumerate() {
            let r = DevRef { track, slot: s.id };
            let bypassed = s.control.as_ref().is_some_and(|c| c.bypassed());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if mini(ui, "⏻", !bypassed, PLAY).on_hover_text("Bypass on/off").clicked() {
                    self.send(Message::BypassDevice(r));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if mini(ui, "✕", false, REC).on_hover_text("Remove").clicked() {
                        self.send(Message::RemoveDevice(r));
                    }
                    if mini(ui, "▼", false, ACCENT).on_hover_text("Move later in the chain").clicked() {
                        self.send(Message::MoveDevice(r, 1));
                    }
                    if mini(ui, "▲", false, ACCENT).on_hover_text("Move earlier in the chain").clicked() {
                        self.send(Message::MoveDevice(r, -1));
                    }
                    let w = ui.available_width();
                    let name = egui::Button::new(RichText::new(format!("{}. {}", i + 1, s.name)).color(if bypassed { DIM } else { TEXT })).truncate();
                    if ui.add_sized([w, 20.0], name).on_hover_text("Open in the FX chain window").clicked() {
                        self.send(Message::SelectDevice(r));
                        self.send(Message::OpenFxChain(track, Some(s.id)));
                    }
                });
            });
        }
        ui.horizontal(|ui| {
            ui.menu_button(RichText::new("＋ Add Effect ▾").color(ACCENT2), |ui| self.effect_menu(ui, track));
            if tb(ui, "Chain ↗").on_hover_text("Open the FX chain window").clicked() {
                self.send(Message::OpenFxChain(track, None));
            }
        });
    }

    fn clip_inspector(&mut self, ui: &mut Ui) {
        let app = self.app;
        let Some((t, c)) = app.selected_clip() else { return };
        let color = rgb(t.color);
        section(ui, "Clip", |ui| {
            row(ui, "Name", |ui| {
                let mut name = c.name.clone();
                if ui.add(egui::TextEdit::singleline(&mut name).desired_width(ui.available_width())).changed() {
                    self.send(Message::ClipRename(name));
                }
            });
            row(ui, "Position", |ui| {
                let bpb = app.project.beats_per_bar();
                ui.label(RichText::new(format!("bar {:.2} · {:.2} beats long", c.start / bpb + 1.0, c.length)).size(11.5).color(color));
            });
            let slider_w = |ui: &mut Ui| ui.spacing_mut().slider_width = (ui.available_width() - 84.0).max(60.0);
            match &c.content {
                ClipContent::Audio(a) => {
                    row(ui, "Gain", |ui| {
                        slider_w(ui);
                        let mut v = a.gain_db;
                        if ui.add(egui::Slider::new(&mut v, -24.0..=24.0).step_by(0.1).suffix(" dB").fixed_decimals(1)).changed() {
                            self.send(Message::ClipGain(v));
                        }
                    });
                    row(ui, "Pitch", |ui| {
                        slider_w(ui);
                        let mut v = a.pitch_semis;
                        if ui.add(egui::Slider::new(&mut v, -12.0..=12.0).step_by(1.0).suffix(" st").fixed_decimals(0)).changed() {
                            self.send(Message::ClipPitch(v));
                        }
                    });
                    row(ui, "Src BPM", |ui| {
                        slider_w(ui);
                        let mut v = a.source_bpm as f32;
                        if ui.add(egui::Slider::new(&mut v, 40.0..=240.0).step_by(0.5).fixed_decimals(1)).changed() {
                            self.send(Message::ClipSourceBpm(format!("{v}")));
                        }
                    });
                    row(ui, "Fades", |ui| {
                        ui.spacing_mut().slider_width = ((ui.available_width() - 20.0) / 2.0 - 34.0).max(30.0);
                        let mut fi = a.fade_in as f32;
                        if ui.add(egui::Slider::new(&mut fi, 0.0..=4.0).step_by(0.0625).show_value(false)).on_hover_text("Fade in (beats)").changed() {
                            self.send(Message::ClipFadeIn(fi));
                        }
                        let mut fo = a.fade_out as f32;
                        if ui.add(egui::Slider::new(&mut fo, 0.0..=4.0).step_by(0.0625).show_value(false)).on_hover_text("Fade out (beats)").changed() {
                            self.send(Message::ClipFadeOut(fo));
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                        for (label, on, c2, msg, tip) in [
                            ("Stretch", a.stretch, ACCENT2, Message::ClipToggleStretch, "Acid-style tempo sync: stretch from the source BPM to the project tempo"),
                            ("Loop", a.looped, ACCENT, Message::ClipToggleLoop, "Repeat the audio when the clip is extended"),
                            ("Reverse", a.reverse, ACCENT, Message::ClipToggleReverse, "Play the clip backwards"),
                            ("Mute", c.muted, MUTE, Message::ClipToggleMute, "Mute this clip"),
                        ] {
                            if btn(ui, label, on, c2).on_hover_text(tip).clicked() {
                                self.send(msg);
                            }
                        }
                    });
                    if tb(ui, "✄ Edit in Clip Editor").clicked() {
                        self.send(Message::Dock(Dock::AudioEditor));
                    }
                }
                ClipContent::Midi(m) => {
                    row(ui, "Notes", |ui| {
                        ui.label(RichText::new(format!("{} notes · pattern {:.2} beats", m.notes.len(), m.pattern_len)).size(11.5));
                    });
                    ui.horizontal_wrapped(|ui| {
                        if btn(ui, "Mute", c.muted, MUTE).clicked() {
                            self.send(Message::ClipToggleMute);
                        }
                        if tb(ui, "Quantize").clicked() {
                            self.send(Message::Quantize);
                        }
                        if tb(ui, "♫ Piano Roll").clicked() {
                            self.send(Message::Dock(Dock::PianoRoll));
                        }
                        if tb(ui, "▦ Steps").clicked() {
                            self.send(Message::Dock(Dock::ChannelRack));
                        }
                    });
                }
            }
        });
    }

    fn master_inspector(&mut self, ui: &mut Ui) {
        let app = self.app;
        section(ui, "Master Bus", |ui| {
            row(ui, "Volume", |ui| {
                let mut v = app.project.master.volume_db;
                ui.spacing_mut().slider_width = (ui.available_width() - 84.0).max(60.0);
                if ui.add(egui::Slider::new(&mut v, -60.0..=6.0).step_by(0.1).suffix(" dB").fixed_decimals(1)).changed() {
                    self.send(Message::MasterVolume(v));
                }
            });
            row(ui, "Level", |ui| {
                let w = ui.available_width();
                meter(ui, app.master_meter.0, app.master_meter.1, false, vec2(w, 10.0));
            });
            ui.label(RichText::new(format!("Effects ({})", app.project.master.fx.len())).size(11.5).color(DIM));
            self.device_list(ui, None);
        });
    }
}
