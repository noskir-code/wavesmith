//! Dedicated OS windows (egui viewports): track/master plug-in chains and
//! instrument properties with an on-screen keyboard.

use egui::{Align, Align2, Color32, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::style::*;
use super::widgets::*;
use super::{View, app_logo};
use crate::app::*;
use crate::device::DeviceControl;
use crate::midifx::{ARP_MODES, ARP_RATES, CHORDS, ChannelOptions, VELOCITY_CURVES};
use crate::model::{DeviceSlot, DeviceSpec, Id, TrackKind};

pub fn viewport_id(id: WinId) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("wavesmith-tool-window", id))
}

fn note_name(n: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[(n % 12) as usize], n as i32 / 12 - 1)
}

impl View<'_> {
    /// Shows every open tool window in its own viewport.
    pub fn tool_windows(&mut self, ctx: &egui::Context) {
        let app = self.app;
        let mut list: Vec<(WinId, ToolWindow)> = app.windows.iter().map(|(k, v)| (*k, *v)).collect();
        list.sort_by_key(|(k, _)| *k);
        for (id, kind) in list {
            let size = match kind {
                ToolWindow::FxChain { .. } => [880.0, 500.0],
                ToolWindow::Instrument { .. } => [880.0, 620.0],
            };
            let builder = crate::branding::viewport(app.title(id), size, [520.0, 320.0]);
            ctx.show_viewport_immediate(viewport_id(id), builder, |ui, _class| {
                ui.painter().rect_filled(ui.max_rect(), 0, BG);
                egui::CentralPanel::no_frame().show(ui, |ui| match kind {
                    ToolWindow::FxChain { track, selected } => self.fx_chain_window(ui, id, track, selected),
                    ToolWindow::Instrument { track } => self.instrument_window(ui, id, track),
                });
                if ui.input(|i| i.viewport().close_requested()) {
                    self.send(Message::WindowClosed(id));
                }
            });
        }
    }

    fn window_header(&mut self, ui: &mut Ui, title: &str, subtitle: &str, color: Color32) {
        egui::Frame::NONE.fill(PANEL2).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(6.0, 30.0), Sense::hover());
                ui.painter().rect_filled(r, 2, color);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new(title).size(15.0).color(TEXT));
                    ui.label(RichText::new(subtitle).size(10.5).color(DIM));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| app_logo(ui, 26.0));
            });
        });
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
        brand_rule(ui, r);
    }

    /// Knob grid for every parameter of a device (with text filter).
    fn param_knobs(&mut self, ui: &mut Ui, r: DevRef, ctrl: &dyn DeviceControl, color: Color32) {
        let count = ctrl.param_count();
        let filter = self.app.param_filter.to_lowercase();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{count} parameters · drag knobs vertically (Shift = fine), double-click resets")).size(10.5).color(DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut f = self.app.param_filter.clone();
                if ui.add(egui::TextEdit::singleline(&mut f).hint_text("Filter parameters...").desired_width(200.0)).changed() {
                    self.send(Message::ParamFilter(f));
                }
            });
        });
        ScrollArea::vertical().id_salt(("knobs", r.slot)).auto_shrink(false).show(ui, |ui| {
            if count == 0 {
                ui.label(RichText::new("This plug-in exposes no parameters — use its own editor.").size(12.0).color(DIM));
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 8.0);
                let mut shown = 0;
                for i in 0..count {
                    if shown >= 512 {
                        break;
                    }
                    let info = ctrl.param_info(i);
                    if !filter.is_empty() && !info.name.to_lowercase().contains(&filter) {
                        continue;
                    }
                    shown += 1;
                    if let Some(v) = knob(ui, &info.name, &ctrl.param_display(i), ctrl.get_param(i), info.default, color) {
                        self.send(Message::Param(r, i, v));
                    }
                }
            });
        });
    }

    fn device_toolbar(&mut self, ui: &mut Ui, r: DevRef, slot: &DeviceSlot, ctrl: &dyn DeviceControl, movable: bool) {
        egui::Frame::NONE.fill(PANEL).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(ctrl.name()).size(14.0).color(ACCENT3));
                ui.label(RichText::new(format!("[{}]", ctrl.format())).size(11.0).color(DIM));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if btn(ui, "Remove", false, REC).clicked() {
                        self.send(Message::RemoveDevice(r));
                    }
                    if btn(ui, if ctrl.bypassed() { "Bypassed" } else { "Active" }, !ctrl.bypassed(), PLAY).clicked() {
                        self.send(Message::BypassDevice(r));
                    }
                    if movable {
                        if tb(ui, "▶").on_hover_text("Move later in the chain").clicked() {
                            self.send(Message::MoveDevice(r, 1));
                        }
                        if tb(ui, "◀").on_hover_text("Move earlier in the chain").clicked() {
                            self.send(Message::MoveDevice(r, -1));
                        }
                    }
                    if ctrl.has_editor() {
                        if ctrl.editor_open() {
                            if btn(ui, "Close Editor", true, ACCENT2).clicked() {
                                self.send(Message::CloseEditor(r));
                            }
                        } else if btn(ui, "Plug-in Editor...", false, ACCENT2).on_hover_text("Open the plug-in's own interface").clicked() {
                            self.send(Message::OpenEditor(r));
                        }
                    }
                    if matches!(&slot.spec, DeviceSpec::Builtin { id } if id == "sampler") {
                        if tb(ui, "Load Sample...").clicked() {
                            self.send(Message::LoadSample(r));
                        }
                        let name = slot
                            .sample_path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| "no sample loaded".into());
                        ui.label(RichText::new(name).size(11.0).color(DIM));
                    }
                });
            });
        });
    }

    /// Preset bar for built-in devices: picker, previous/next, init, save, delete.
    fn preset_bar(&mut self, ui: &mut Ui, r: DevRef, slot: &DeviceSlot) {
        let DeviceSpec::Builtin { id } = &slot.spec else { return };
        let app = self.app;
        let user = app.user_presets.get(id).map(|v| v.as_slice()).unwrap_or(&[]);
        let is_user = slot.preset.as_deref().is_some_and(|p| p.starts_with("User / "));
        let factory_count = crate::presets::factory(id).len();
        egui::Frame::NONE.fill(PANEL2).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Preset").size(11.0).color(DIM));
                if tb(ui, "◀").on_hover_text("Previous preset").clicked() {
                    self.send(Message::PresetStep(r, -1));
                }
                let label = slot.preset.clone().unwrap_or_else(|| "Choose a preset...".into());
                let b = egui::Button::new(RichText::new(format!("{label}  ▾")).size(12.5)).min_size(vec2(280.0, 26.0)).truncate();
                egui::containers::menu::MenuButton::from_button(b).ui(ui, |ui| self.preset_menu(ui, r));
                if tb(ui, "▶").on_hover_text("Next preset").clicked() {
                    self.send(Message::PresetStep(r, 1));
                }
                if tb(ui, "Init").on_hover_text("Reset every parameter to its default").clicked() {
                    self.send(Message::PresetInit(r));
                }
                ui.label(RichText::new(format!("{factory_count} factory · {} user", user.len())).size(10.5).color(DIM));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if is_user && btn(ui, "Delete", false, REC).on_hover_text("Delete this user preset").clicked() {
                        self.send(Message::DeletePreset(r));
                    }
                    if tb(ui, "Save").on_hover_text("Save the current settings as a user preset").clicked() {
                        self.send(Message::SavePreset(r));
                    }
                    let mut name = app.preset_name_text.clone();
                    let resp = ui.add(egui::TextEdit::singleline(&mut name).hint_text("New preset name").desired_width(160.0));
                    if resp.changed() {
                        self.send(Message::PresetNameText(name));
                    }
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        self.send(Message::SavePreset(r));
                    }
                });
            });
        });
    }

    // ------------------------------------------------------------------ FX chain

    fn fx_chain_window(&mut self, ui: &mut Ui, window: WinId, track: Option<Id>, selected: Option<Id>) {
        let app = self.app;
        let (title, color, fx): (String, Color32, &[DeviceSlot]) = match track {
            Some(t) => match app.project.track(t) {
                Some(tr) => (format!("Track FX — {}", tr.name), rgb(tr.color), &tr.fx),
                None => {
                    ui.label(RichText::new("This track no longer exists.").color(DIM));
                    return;
                }
            },
            None => ("Master FX — Master Bus".into(), ACCENT3, &app.project.master.fx),
        };
        self.window_header(ui, &title, "Plug-in chain: audio flows from left to right", color);
        let sel = selected.filter(|s| fx.iter().any(|f| f.id == *s)).or_else(|| fx.first().map(|f| f.id));
        egui::Frame::NONE.fill(PANEL).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let add_w = 200.0;
                ScrollArea::horizontal().id_salt("chain").max_width(ui.available_width() - add_w - 10.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let node = |ui: &mut Ui, label: &str| {
                            egui::Frame::NONE.fill(PANEL2).corner_radius(4).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                                ui.label(RichText::new(label).size(11.0).color(DIM));
                            });
                        };
                        node(ui, if track.is_some() { "Track In" } else { "Mix" });
                        for s in fx {
                            ui.label(RichText::new("→").color(DIM));
                            let r = DevRef { track, slot: s.id };
                            let bypassed = s.control.as_ref().is_some_and(|c| c.bypassed());
                            let is_sel = sel == Some(s.id);
                            if btn(ui, &s.name, is_sel, ACCENT3).clicked() {
                                self.send(Message::FxSelect(window, s.id));
                            }
                            if mini(ui, "⏻", !bypassed, PLAY).on_hover_text("Bypass on/off").clicked() {
                                self.send(Message::BypassDevice(r));
                            }
                        }
                        ui.label(RichText::new("→").color(DIM));
                        node(ui, "Out");
                    });
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.menu_button(RichText::new("＋ Add Plug-in ▾").color(ACCENT2), |ui| self.effect_menu(ui, track));
                });
            });
        });
        match sel.and_then(|id| fx.iter().find(|f| f.id == id)) {
            Some(slot) => match slot.control.clone() {
                Some(ctrl) => {
                    let r = DevRef { track, slot: slot.id };
                    self.device_toolbar(ui, r, slot, ctrl.as_ref(), true);
                    self.preset_bar(ui, r, slot);
                    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| self.param_knobs(ui, r, ctrl.as_ref(), color));
                }
                None => {
                    ui.label(RichText::new("Plug-in not loaded").color(DIM));
                }
            },
            None => {
                egui::Frame::NONE.inner_margin(24).show(ui, |ui| {
                    ui.label(RichText::new("This chain is empty.").size(14.0));
                    ui.label(RichText::new("Use '+ Add Plug-in' to insert built-in effects or VST2/VST3 plug-ins.").size(12.0).color(DIM));
                });
            }
        }
    }

    // ------------------------------------------------------------------ instrument

    fn instrument_window(&mut self, ui: &mut Ui, window: WinId, track: Id) {
        let app = self.app;
        let Some(t) = app.project.track(track) else {
            ui.label(RichText::new("This track no longer exists.").color(DIM));
            return;
        };
        let color = rgb(t.color);
        let subtitle = match &t.instrument {
            Some(s) => format!("Soft synth properties — {}", s.name),
            None => "No instrument loaded".into(),
        };
        self.window_header(ui, &format!("Instrument — {}", t.name), &subtitle, color);
        let channel_tab = app.channel_tab.contains(&window);
        egui::Frame::NONE.fill(PANEL).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let label = if t.instrument.is_some() { "Replace instrument ▾" } else { "Choose instrument ▾" };
                ui.menu_button(RichText::new(label).color(ACCENT), |ui| self.instrument_menu(ui, InstTarget::Replace(track)));
                let fx_label = if t.fx.is_empty() { "Track FX...".to_string() } else { format!("Track FX ({})...", t.fx.len()) };
                if tb(ui, fx_label).on_hover_text("Open the track's plug-in chain window").clicked() {
                    self.send(Message::OpenFxChain(Some(track), None));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let summary = t.channel.summary();
                    let tabs = vec![
                        (false, "Instrument".to_string()),
                        (true, if summary.is_empty() { "Channel Options".to_string() } else { format!("Channel Options · {summary}") }),
                    ];
                    // right-to-left layout: draw the tab strip in its own left-to-right scope
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        if let Some(c) = panel_tabs(ui, &tabs, Some(channel_tab)) {
                            self.send(Message::InstrumentTab(window, c));
                        }
                    });
                });
            });
        });
        let kb_h = if t.kind == TrackKind::Instrument { 104.0 } else { 0.0 };
        let body_h = (ui.available_height() - kb_h).max(80.0);
        ui.allocate_ui(vec2(ui.available_width(), body_h), |ui| {
            if channel_tab {
                self.channel_options_view(ui, track, t.channel, color);
            } else {
                match &t.instrument {
                    Some(slot) => match slot.control.clone() {
                        Some(ctrl) => {
                            let r = DevRef { track: Some(track), slot: slot.id };
                            self.device_toolbar(ui, r, slot, ctrl.as_ref(), false);
                            self.preset_bar(ui, r, slot);
                            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| self.param_knobs(ui, r, ctrl.as_ref(), color));
                        }
                        None => {
                            ui.label(RichText::new("Instrument not loaded").color(DIM));
                        }
                    },
                    None => {
                        egui::Frame::NONE.inner_margin(24).show(ui, |ui| {
                            ui.label(RichText::new("Pick an instrument above (built-in or VST2/VST3).").size(13.0).color(DIM));
                        });
                    }
                }
            }
        });
        if kb_h > 0.0 {
            egui::Frame::NONE.fill(PANEL2).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| self.keyboard(ui, window, track, color));
        }
    }

    /// FL-style channel settings: note processing, velocity, arpeggiator.
    fn channel_options_view(&mut self, ui: &mut Ui, track: Id, o: ChannelOptions, color: Color32) {
        let send = |out: &mut Vec<Message>, f: &dyn Fn(&mut ChannelOptions)| {
            let mut n = o;
            f(&mut n);
            out.push(Message::ChannelOpt(track, n));
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Channel options are applied to incoming notes before the instrument — they work with built-in and VST instruments.").size(10.5).color(DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tb(ui, "Reset").clicked() {
                    self.send(Message::ChannelOpt(track, ChannelOptions::default()));
                }
            });
        });
        let pick = |ui: &mut Ui, out: &mut Vec<Message>, id: &str, opts: &[&str], cur: u8, f: fn(&mut ChannelOptions, u8)| {
            egui::ComboBox::from_id_salt(id).width(140.0).selected_text(opts.get(cur as usize).copied().unwrap_or("")).show_ui(ui, |ui| {
                for (i, l) in opts.iter().enumerate() {
                    if ui.selectable_label(i as u8 == cur, *l).clicked() {
                        let mut n = o;
                        f(&mut n, i as u8);
                        out.push(Message::ChannelOpt(track, n));
                    }
                }
            });
        };
        let card = |ui: &mut Ui, title: &str, add: &mut dyn FnMut(&mut Ui)| {
            egui::Frame::NONE.fill(PANEL2).corner_radius(5).inner_margin(10).show(ui, |ui| {
                ui.set_min_width(250.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).size(12.5).color(TEXT).strong());
                    add(ui);
                });
            });
        };
        let mut out = vec![];
        ScrollArea::vertical().id_salt("chan_opts").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                card(ui, "Note", &mut |ui| {
                    ui.horizontal(|ui| {
                        if let Some(v) = knob(ui, "Transpose", &format!("{:+} st", o.transpose), (o.transpose as f32 + 24.0) / 48.0, 0.5, color) {
                            send(&mut out, &|n| n.transpose = (v * 48.0 - 24.0).round() as i8);
                        }
                        if let Some(v) = knob(ui, "Key Low", &note_name(o.key_low), o.key_low as f32 / 127.0, 0.0, color) {
                            send(&mut out, &|n| n.key_low = ((v * 127.0).round() as u8).min(n.key_high));
                        }
                        if let Some(v) = knob(ui, "Key High", &note_name(o.key_high), o.key_high as f32 / 127.0, 1.0, color) {
                            send(&mut out, &|n| n.key_high = ((v * 127.0).round() as u8).max(n.key_low));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.add_sized([60.0, 20.0], egui::Label::new(RichText::new("Chord").size(11.0).color(DIM)));
                        let names: Vec<&str> = CHORDS.iter().map(|c| c.0).collect();
                        pick(ui, &mut out, "chord", &names, o.chord, |n, i| n.chord = i);
                    });
                    ui.horizontal(|ui| {
                        ui.add_sized([60.0, 20.0], egui::Label::new(RichText::new("Mono").size(11.0).color(DIM)));
                        if btn(ui, if o.mono { "On" } else { "Off" }, o.mono, ACCENT2).clicked() {
                            send(&mut out, &|n| n.mono = !o.mono);
                        }
                        ui.label(RichText::new("last note priority").size(10.5).color(DIM));
                    });
                });
                card(ui, "Velocity", &mut |ui| {
                    ui.horizontal(|ui| {
                        ui.add_sized([60.0, 20.0], egui::Label::new(RichText::new("Curve").size(11.0).color(DIM)));
                        pick(ui, &mut out, "vel_curve", VELOCITY_CURVES, o.vel_curve, |n, i| n.vel_curve = i);
                    });
                    ui.horizontal(|ui| {
                        if let Some(v) = knob(ui, "Fixed", &o.vel_fixed.to_string(), (o.vel_fixed as f32 - 1.0) / 126.0, 99.0 / 126.0, color) {
                            send(&mut out, &|n| n.vel_fixed = (1.0 + v * 126.0).round() as u8);
                        }
                        if let Some(v) = knob(ui, "Humanize", &format!("{} %", o.humanize), o.humanize as f32 / 100.0, 0.0, color) {
                            send(&mut out, &|n| n.humanize = (v * 100.0).round() as u8);
                        }
                    });
                });
                card(ui, "Arpeggiator", &mut |ui| {
                    let rates: Vec<&str> = ARP_RATES.iter().map(|r| r.0).collect();
                    for (label, id, opts, cur, f) in [
                        ("Mode", "arp_mode", ARP_MODES.to_vec(), o.arp, (|n: &mut ChannelOptions, i: u8| n.arp = i) as fn(&mut ChannelOptions, u8)),
                        ("Rate", "arp_rate", rates.clone(), o.arp_rate, |n, i| n.arp_rate = i),
                        ("Octaves", "arp_oct", vec!["1", "2", "3", "4"], o.arp_octaves.clamp(1, 4) - 1, |n, i| n.arp_octaves = i + 1),
                    ] {
                        ui.horizontal(|ui| {
                            ui.add_sized([60.0, 20.0], egui::Label::new(RichText::new(label).size(11.0).color(DIM)));
                            pick(ui, &mut out, id, &opts, cur, f);
                        });
                    }
                    ui.horizontal(|ui| {
                        if let Some(v) = knob(ui, "Gate", &format!("{} %", o.arp_gate), (o.arp_gate as f32 - 5.0) / 95.0, 45.0 / 95.0, color) {
                            send(&mut out, &|n| n.arp_gate = (5.0 + v * 95.0).round() as u8);
                        }
                        if let Some(v) = knob(ui, "Swing", &format!("{} %", o.arp_swing), o.arp_swing as f32 / 100.0, 0.0, color) {
                            send(&mut out, &|n| n.arp_swing = (v * 100.0).round() as u8);
                        }
                    });
                });
            });
        });
        self.out.extend(out);
    }

    /// On-screen keyboard (4 octaves from C3).
    fn keyboard(&mut self, ui: &mut Ui, window: WinId, track: Id, color: Color32) {
        const LOW: u8 = 48;
        const OCTAVES: u8 = 4;
        let is_black = |p: u8| matches!(p % 12, 1 | 3 | 6 | 8 | 10);
        let high = LOW + OCTAVES * 12;
        let whites = OCTAVES as usize * 7 + 1;
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 90.0), Sense::click_and_drag());
        let ww = rect.width() / whites as f32;
        let key_x = |k: u8| {
            let before = (LOW..k).filter(|x| !is_black(*x)).count() as f32;
            if is_black(k) { rect.left() + before * ww - ww * 0.3 } else { rect.left() + before * ww }
        };
        let key_at = |p: egui::Pos2| -> Option<u8> {
            if !rect.contains(p) {
                return None;
            }
            if p.y < rect.top() + rect.height() * 0.6 {
                for k in LOW..=high {
                    if is_black(k) {
                        let x = key_x(k);
                        if p.x >= x && p.x <= x + ww * 0.6 {
                            return Some(k);
                        }
                    }
                }
            }
            let wi = ((p.x - rect.left()) / ww).floor() as usize;
            (LOW..=high).filter(|k| !is_black(*k)).nth(wi)
        };
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let held = self.st.kb_held.get(&window).copied();
        if resp.is_pointer_button_down_on() {
            if let Some(k) = pointer.and_then(key_at) {
                match held {
                    None => {
                        self.st.kb_held.insert(window, k);
                        self.send(Message::KeyNote(track, k, true));
                    }
                    Some(h) if h != k => {
                        self.st.kb_held.insert(window, k);
                        self.send(Message::KeyGlide(track, h, k));
                    }
                    _ => {}
                }
            }
        } else if let Some(h) = held {
            self.st.kb_held.remove(&window);
            self.send(Message::KeyNote(track, h, false));
        }
        let held = self.st.kb_held.get(&window).copied();
        let p = ui.painter_at(rect);
        for k in (LOW..=high).filter(|k| !is_black(*k)) {
            let r = Rect::from_min_size(pos2(key_x(k), rect.top()), vec2(ww - 1.0, rect.height()));
            p.rect_filled(r, 2, if held == Some(k) { color } else { hex(0xeeeff1) });
            p.rect_stroke(r, 2, Stroke::new(1.0, hex(0x555555)), StrokeKind::Inside);
            if k % 12 == 0 {
                p.text(pos2(r.left() + 3.0, r.bottom() - 4.0), Align2::LEFT_BOTTOM, format!("C{}", k as i32 / 12 - 1), prop(10.0), hex(0x505050));
            }
        }
        for k in (LOW..=high).filter(|k| is_black(*k)) {
            let r = Rect::from_min_size(pos2(key_x(k), rect.top()), vec2(ww * 0.6, rect.height() * 0.6));
            p.rect_filled(r, 2, if held == Some(k) { color } else { hex(0x1a1b1e) });
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
}
