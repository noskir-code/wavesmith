//! Docked panels: mixer, channel rack, piano roll, clip editor, export and
//! the browser (samples, files, plug-ins).

use std::path::PathBuf;

use egui::{Align, Align2, Color32, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::style::*;
use super::widgets::*;
use super::{View, db_label};
use crate::app::*;
use crate::audio::EditOp;
use crate::dsp::BUILTINS;
use crate::model::{ClipContent, DeviceSlot, Id, TrackKind};

const NOTE_LENS: [(f64, &str); 7] = [(0.125, "1/32"), (0.25, "1/16"), (0.5, "1/8"), (1.0, "1/4"), (2.0, "1/2"), (4.0, "1 bar"), (8.0, "2 bars")];
const PATTERN_LENS: [(f64, &str); 6] = [(1.0, "1 beat"), (2.0, "2 beats"), (4.0, "1 bar"), (8.0, "2 bars"), (16.0, "4 bars"), (32.0, "8 bars")];

fn closest(list: &[(f64, &'static str)], v: f64) -> &'static str {
    list.iter().min_by(|a, b| (a.0 - v).abs().total_cmp(&(b.0 - v).abs())).map(|x| x.1).unwrap_or("")
}

fn hint(ui: &mut Ui, msg: &str) {
    ui.add_space(16.0);
    ui.label(RichText::new(msg).size(13.0).color(DIM));
}

const STRIP_W: f32 = 104.0;

impl View<'_> {
    fn length_combo(&mut self, ui: &mut Ui, id: &str, list: &'static [(f64, &'static str)], current: f64, msg: fn(f64) -> Message) {
        egui::ComboBox::from_id_salt(id).width(80.0).selected_text(closest(list, current)).show_ui(ui, |ui| {
            for (beats, label) in list {
                if ui.selectable_label((beats - current).abs() < 1e-9, *label).clicked() {
                    self.send(msg(*beats));
                }
            }
        });
    }

    // ------------------------------------------------------------------ mixer (FL Studio-style strips)

    /// Insert slots of a strip: name (select / open chain) and an on/off LED.
    fn fx_slots(&mut self, ui: &mut Ui, track: Option<Id>, fx: &[DeviceSlot]) {
        ScrollArea::vertical().id_salt(("slots", track)).max_height(92.0).show(ui, |ui| {
            for i in 0..8 {
                let slot = fx.get(i);
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::click());
                let p = ui.painter();
                p.rect_filled(rect, 2, if resp.hovered() { PANEL3 } else { hex(0x1b1e21) });
                match slot {
                    Some(s) => {
                        let r = DevRef { track, slot: s.id };
                        let bypassed = s.control.as_ref().is_some_and(|c| c.bypassed());
                        let led = Rect::from_center_size(pos2(rect.right() - 8.0, rect.center().y), vec2(7.0, 7.0));
                        p.circle_filled(led.center(), 3.5, if bypassed { hex(0x3b3f45) } else { PLAY });
                        let sel = self.app.sel_device == Some(r);
                        p.with_clip_rect(rect.shrink(1.0)).text(
                            pos2(rect.left() + 4.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            &s.name,
                            prop(10.5),
                            if bypassed { DIM } else if sel { ACCENT3 } else { TEXT },
                        );
                        if resp.clicked() {
                            let on_led = resp.interact_pointer_pos().is_some_and(|q| q.x > rect.right() - 16.0);
                            if on_led {
                                self.send(Message::BypassDevice(r));
                            } else {
                                self.send(Message::SelectDevice(r));
                                self.send(Message::OpenFxChain(track, Some(s.id)));
                            }
                        }
                        resp.on_hover_text("Click: open in the FX chain window · click the LED: bypass");
                    }
                    None => {
                        p.text(pos2(rect.left() + 4.0, rect.center().y), Align2::LEFT_CENTER, format!("{}", i + 1), prop(9.5), with_alpha(DIM, 0.6));
                        let id = ui.make_persistent_id(("slot_menu", track, i));
                        egui::Popup::menu(&resp).id(id).show(|ui| {
                            ui.label(RichText::new("Insert effect").size(11.0).color(DIM));
                            self.effect_menu(ui, track);
                        });
                    }
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn strip(&mut self, ui: &mut Ui, name: &str, color: Color32, selected: bool, meter_v: (f32, f32), vol: f32, pan: f32, track: Option<Id>, fx: &[DeviceSlot]) {
        let app = self.app;
        let frame = egui::Frame::NONE
            .fill(if selected { mix(PANEL2, color, 0.1) } else { PANEL2 })
            .stroke(Stroke::new(1.0, if selected { ACCENT3 } else { BORDER }))
            .corner_radius(4)
            .inner_margin(egui::Margin::same(4));
        frame.show(ui, |ui| {
            ui.set_width(STRIP_W - 10.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                let head = egui::Button::new(RichText::new(name).size(11.5).color(ON_ACCENT)).fill(color).truncate().min_size(vec2(STRIP_W - 10.0, 20.0));
                let head = ui.add(head);
                if let Some(t) = track.and_then(|t| app.project.track(t)) {
                    let (id, cur) = (t.id, t.color);
                    egui::Popup::context_menu(&head).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                        if let Some(c) = color_palette(ui, cur) {
                            self.send(Message::TrackColor(id, c));
                        }
                    });
                }
                if head.clicked() {
                    match track {
                        Some(t) => self.send(Message::SelectTrack(t)),
                        None => self.send(Message::OpenFxChain(None, None)),
                    }
                }
                match track.and_then(|t| app.project.track(t)) {
                    Some(t) if t.kind == TrackKind::Instrument => {
                        let label = t.instrument.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| "+ Instrument".into());
                        if ui.add(egui::Button::new(RichText::new(label).size(10.5).color(ACCENT)).truncate().min_size(vec2(STRIP_W - 10.0, 18.0))).clicked() {
                            self.send(Message::OpenInstrument(t.id));
                        }
                    }
                    Some(_) => {
                        ui.label(RichText::new("Audio track").size(10.5).color(DIM));
                    }
                    None => {
                        ui.label(RichText::new("Master bus").size(10.5).color(DIM));
                    }
                }
                self.fx_slots(ui, track, fx);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    meter(ui, meter_v.0, meter_v.1, true, vec2(12.0, 120.0));
                    let mut v = vol;
                    let r = ui.add_sized([22.0, 120.0], egui::Slider::new(&mut v, -60.0..=6.0).vertical().show_value(false).step_by(0.1));
                    if r.changed() {
                        self.send(match track {
                            Some(t) => Message::TrackVolume(t, v),
                            None => Message::MasterVolume(v),
                        });
                    }
                    if r.double_clicked() {
                        self.send(match track {
                            Some(t) => Message::TrackVolume(t, 0.0),
                            None => Message::MasterVolume(0.0),
                        });
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (i, l) in ["+6", "0", "-12", "-24", "-60"].iter().enumerate() {
                            if i > 0 {
                                ui.add_space(14.0);
                            }
                            ui.label(RichText::new(*l).size(8.5).color(DIM));
                        }
                    });
                });
                ui.label(RichText::new(format!("{vol:+.1} dB | {}", db_label(meter_v.0.max(meter_v.1)))).font(mono(9.5)).color(DIM));
                ui.horizontal(|ui| {
                    let (resp, nv) = knob_dial(ui, (pan + 1.0) / 2.0, 0.5, ACCENT2, 30.0);
                    resp.on_hover_text("Pan (double-click to center)");
                    if let Some(nv) = nv {
                        let p = (nv * 2.0 - 1.0).clamp(-1.0, 1.0);
                        self.send(match track {
                            Some(t) => Message::TrackPan(t, p),
                            None => Message::MasterPan(p),
                        });
                    }
                    let pan_label = if pan.abs() < 0.005 { "C".to_string() } else if pan < 0.0 { format!("{:.0}L", -pan * 100.0) } else { format!("{:.0}R", pan * 100.0) };
                    ui.label(RichText::new(pan_label).font(mono(10.0)));
                });
                if let Some(t) = track.and_then(|t| app.project.track(t)) {
                    let id = t.id;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if mini(ui, "M", t.mute, MUTE).clicked() {
                            self.send(Message::TrackMute(id));
                        }
                        if mini(ui, "S", t.solo, SOLO).clicked() {
                            self.send(Message::TrackSolo(id));
                        }
                        if mini(ui, "●", t.armed, REC).clicked() {
                            self.send(Message::TrackArm(id));
                        }
                    });
                }
            });
        });
    }

    pub fn mixer_view(&mut self, ui: &mut Ui) {
        let app = self.app;
        ui.horizontal_top(|ui| {
            let master_w = STRIP_W + 8.0;
            let avail = ui.available_width() - master_w;
            ui.allocate_ui_with_layout(vec2(avail, ui.available_height()), Layout::left_to_right(Align::Min), |ui| {
                ScrollArea::horizontal().id_salt("mixer").auto_shrink([false, true]).show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for t in &app.project.tracks {
                            let m = app.meters.get(&t.id).copied().unwrap_or((0.0, 0.0));
                            self.strip(ui, &t.name, rgb(t.color), app.sel_track == Some(t.id), m, t.volume_db, t.pan, Some(t.id), &t.fx);
                        }
                        if tb(ui, "＋").on_hover_text("Add an audio track").clicked() {
                            self.send(Message::AddTrack(TrackKind::Audio));
                        }
                    });
                });
            });
            ui.separator();
            let master = &app.project.master;
            self.strip(ui, "MASTER", ACCENT3, false, app.master_meter, master.volume_db, master.pan, None, &master.fx);
        });
    }

    // ------------------------------------------------------------------ channel rack

    pub fn channel_rack_view(&mut self, ui: &mut Ui) {
        let app = self.app;
        let Some((track, clip)) = app.selected_clip() else {
            return hint(ui, "Select a MIDI clip to edit its pattern here (FL-style step sequencer).");
        };
        let ClipContent::Midi(m) = &clip.content else {
            return hint(ui, "The selected clip is an audio clip — select a MIDI clip to use the step sequencer.");
        };
        let color = rgb(track.color);
        let steps = ((m.pattern_len * 4.0).round() as usize).clamp(1, 128);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} — {}", track.name, clip.name)).size(13.0).color(color));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tb(ui, "Piano Roll ▸").clicked() {
                    self.send(Message::Dock(Dock::PianoRoll));
                }
                self.length_combo(ui, "rack_pat", &PATTERN_LENS, m.pattern_len, Message::PatternLength);
                ui.label(RichText::new("Pattern length").size(11.0).color(DIM));
            });
        });
        ScrollArea::both().id_salt("rack").auto_shrink(false).show(ui, |ui| {
            for (pitch, name) in app.step_rows() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if ui.add(egui::Button::new(RichText::new(&name).size(11.5)).min_size(vec2(96.0, 22.0)).truncate()).clicked() {
                        self.send(Message::NotePreview(pitch, true));
                    }
                    ui.add_space(4.0);
                    for s in 0..steps {
                        let t = s as f64 * 0.25;
                        let on = m.notes.iter().any(|n| n.pitch == pitch && (n.start - t).abs() < 0.01);
                        let group = (s / 4) % 2 == 0;
                        let (rect, resp) = ui.allocate_exact_size(vec2(18.0, 22.0), Sense::click());
                        let off = if group { hex(0x464a52) } else { hex(0x33363b) };
                        let base = if on { color } else { off };
                        let fill = if resp.hovered() { lighten(base, 0.15) } else { base };
                        ui.painter().rect_filled(rect, 3, fill);
                        ui.painter().rect_stroke(rect, 3, Stroke::new(1.0, if on { lighten(color, 0.3) } else { BORDER }), StrokeKind::Inside);
                        if resp.clicked() {
                            self.send(Message::StepToggle(pitch, s));
                        }
                        if s % 4 == 3 {
                            ui.add_space(3.0);
                        }
                    }
                });
            }
        });
    }

    // ------------------------------------------------------------------ piano roll

    pub fn piano_roll_view(&mut self, ui: &mut Ui) {
        let app = self.app;
        if let Some((t, c)) = app.selected_clip() {
            if let ClipContent::Midi(m) = &c.content {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} — {}  ({} notes)", t.name, c.name, m.notes.len())).size(12.5).color(rgb(t.color)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if tb(ui, "+").on_hover_text("Zoom in (Ctrl+Wheel)").clicked() {
                            self.send(Message::PrZoom(1.25));
                        }
                        if tb(ui, "−").on_hover_text("Zoom out").clicked() {
                            self.send(Message::PrZoom(0.8));
                        }
                        if tb(ui, "Quantize").on_hover_text("Quantize note starts to the snap grid").clicked() {
                            self.send(Message::Quantize);
                        }
                        self.length_combo(ui, "pr_pat", &PATTERN_LENS, m.pattern_len, Message::PatternLength);
                        ui.label(RichText::new("Pattern").size(11.0).color(DIM));
                        self.length_combo(ui, "pr_len", &NOTE_LENS, app.pr.note_len, Message::DefaultNoteLen);
                        ui.label(RichText::new("Note length").size(11.0).color(DIM));
                    });
                });
            }
        }
        self.piano_roll_canvas(ui);
    }

    // ------------------------------------------------------------------ clip (audio) editor

    pub fn audio_editor_view(&mut self, ui: &mut Ui) {
        let app = self.app;
        if let Some((_, c)) = app.selected_clip() {
            match &c.content {
                ClipContent::Midi(_) => return hint(ui, "Select an audio clip to edit it (the piano roll edits MIDI clips)."),
                ClipContent::Audio(a) => {
                    let src = app.pool.get(a.source);
                    let len = src.map(|s| s.len()).unwrap_or(0);
                    let sr = src.map(|s| s.sample_rate).unwrap_or(48000) as f64;
                    let sel = match app.wave_sel {
                        Some((s, e)) => format!("Selection {:.3}s – {:.3}s ({:.3}s)", s as f64 / sr, e as f64 / sr, (e - s) as f64 / sr),
                        None => format!("Whole file: {:.3}s — drag to select a range", len as f64 / sr),
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (l, o, t) in [
                            ("Normalize", EditOp::Normalize, "Normalize the selection to -0.2 dBFS"),
                            ("+3 dB", EditOp::Gain(3.0), "Amplify the selection"),
                            ("−3 dB", EditOp::Gain(-3.0), "Attenuate the selection"),
                            ("Fade In", EditOp::FadeIn, "Fade in over the selection"),
                            ("Fade Out", EditOp::FadeOut, "Fade out over the selection"),
                            ("Reverse", EditOp::Reverse, "Reverse the selection"),
                            ("Invert", EditOp::Invert, "Invert polarity"),
                            ("Silence", EditOp::Silence, "Replace the selection with silence"),
                            ("Remove DC", EditOp::RemoveDc, "Remove DC offset"),
                            ("To Mono", EditOp::ToMono, "Mix both channels to mono"),
                            ("Swap L/R", EditOp::SwapChannels, "Swap left and right channels"),
                            ("Delete", EditOp::Delete, "Cut the selection out of the audio"),
                            ("Trim", EditOp::Trim, "Keep only the selection"),
                        ] {
                            if tb(ui, l).on_hover_text(t).clicked() {
                                self.send(Message::WaveOp(o));
                            }
                        }
                        ui.label(RichText::new(sel).size(11.0).color(DIM));
                    });
                }
            }
        }
        self.wave_canvas(ui);
    }

    // ------------------------------------------------------------------ export

    pub fn export_view(&mut self, ui: &mut Ui) {
        let app = self.app;
        let end = app.project.end_beat();
        let secs = app.project.beats_to_secs(end);
        let bars = end / app.project.beats_per_bar();
        ScrollArea::vertical().id_salt("export").show(ui, |ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(app.project_title()).size(20.0));
            ui.label(
                RichText::new(format!(
                    "{:.0}:{:02} long · {:.1} bars · {:.1} BPM · {}/{} · {} tracks",
                    (secs / 60.0).floor(),
                    (secs % 60.0) as u32,
                    bars,
                    app.project.bpm,
                    app.project.sig_num,
                    app.project.sig_den,
                    app.project.tracks.len()
                ))
                .size(13.0)
                .color(DIM),
            );
            ui.label(
                RichText::new(match &app.project_path {
                    Some(p) => format!("Saved as {}", p.display()),
                    None => "Not saved yet".to_string(),
                })
                .size(12.0)
                .color(if app.project_path.is_some() { DIM } else { MUTE }),
            );
            ui.add_space(10.0);
            ui.label(RichText::new("FORMAT").size(10.5).color(DIM));
            ui.horizontal(|ui| {
                for f in crate::audio::ExportFormat::ALL {
                    if btn(ui, f.to_string(), app.export_format == f, PLAY).clicked() {
                        self.send(Message::ExportFormat(f));
                    }
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let (rect, resp) = ui.allocate_exact_size(vec2(250.0, 64.0), Sense::click());
                let fill = if resp.hovered() { lighten(PLAY, 0.1) } else { PLAY };
                ui.painter().rect_filled(rect, 6, fill);
                ui.painter().text(pos2(rect.left() + 30.0, rect.center().y), Align2::CENTER_CENTER, "↑", prop(30.0), ON_ACCENT);
                ui.painter().text(pos2(rect.left() + 58.0, rect.center().y - 9.0), Align2::LEFT_CENTER, "Render Song", prop(18.0), ON_ACCENT);
                ui.painter().text(pos2(rect.left() + 58.0, rect.center().y + 12.0), Align2::LEFT_CENTER, format!("to {}", app.export_format), prop(12.0), with_alpha(ON_ACCENT, 0.75));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.send(Message::ExportAudio);
                }
                ui.add_space(12.0);
                for (icon, label, msg) in [("♫", "Export MIDI", Message::ExportMidi), ("▣", "Save", Message::SaveProject), ("▣", "Save As...", Message::SaveProjectAs)] {
                    if big_btn(ui, icon, label, false, ACCENT).clicked() {
                        self.send(msg);
                    }
                }
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new("The render includes every track, its instrument, effects and the master chain, from the start to the end of the last clip (plus the effect tails).")
                    .size(12.0)
                    .color(DIM),
            );
        });
    }

    // ------------------------------------------------------------------ browser (left panel)

    pub fn browser_panel(&mut self, ui: &mut Ui) {
        let app = self.app;
        ui.horizontal(|ui| {
            let tabs: Vec<(Dock, String)> = Dock::BROWSERS.iter().map(|d| (*d, format!("{} {}", d.icon(), d.label()))).collect();
            if let Some(d) = panel_tabs(ui, &tabs, Some(app.browser_tab)) {
                if d != app.browser_tab {
                    self.send(Message::Dock(d));
                }
            }
        });
        ui.separator();
        match app.browser_tab {
            Dock::Explorer => self.explorer_view(ui),
            Dock::Plugins => self.plugin_browser_view(ui),
            _ => self.samples_view(ui),
        }
    }

    /// One browser row: click = select / preview, double-click = insert at the
    /// cursor, drag onto the timeline = insert there.
    fn file_row(&mut self, ui: &mut Ui, icon: &str, name: &str, detail: &str, path: &PathBuf, selected: bool, draggable: bool) -> egui::Response {
        let h = 24.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), if draggable { Sense::click_and_drag() } else { Sense::click() });
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, 3, with_alpha(ACCENT3, 0.22));
        } else if resp.hovered() {
            p.rect_filled(rect, 3, PANEL3);
        }
        p.text(pos2(rect.left() + 6.0, rect.center().y), Align2::LEFT_CENTER, icon, prop(13.0), if selected { ACCENT3 } else { ACCENT2 });
        let text_rect = Rect::from_min_max(pos2(rect.left() + 26.0, rect.top()), pos2(rect.right() - 4.0, rect.bottom()));
        let pc = p.with_clip_rect(text_rect);
        pc.text(pos2(text_rect.left(), rect.center().y), Align2::LEFT_CENTER, name, prop(12.5), TEXT);
        if !detail.is_empty() {
            pc.text(pos2(text_rect.right(), rect.center().y), Align2::RIGHT_CENTER, detail, prop(10.5), DIM);
        }
        if draggable && resp.drag_started() {
            resp.dnd_set_drag_payload(path.clone());
        }
        if draggable && resp.dragged() {
            if let Some(pos) = ui.ctx().pointer_interact_pos() {
                let tip = Rect::from_min_size(pos + vec2(12.0, 8.0), vec2(200.0, 22.0));
                let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dnd_tip")));
                painter.rect_filled(tip, 4, with_alpha(PANEL3, 0.95));
                painter.with_clip_rect(tip).text(tip.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, format!("{icon} {name}"), prop(12.0), TEXT);
            }
        }
        resp
    }

    pub fn samples_view(&mut self, ui: &mut Ui) {
        use crate::samples::Category;
        let app = self.app;
        let st = &app.samples;
        // sources
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            let mut src_btn = |ui: &mut Ui, label: String, src: SampleSource, tip: String| {
                let on = st.source == src;
                if btn(ui, label, on, ACCENT).on_hover_text(tip).clicked() {
                    self.out.push(Message::SamplesSource(src));
                }
            };
            src_btn(ui, "◆ Factory".into(), SampleSource::Factory, "Samples rendered from the built-in instruments".into());
            src_btn(ui, format!("★ Favorites ({})", app.user.sample_favorites.len()), SampleSource::Favorites, "Starred samples".into());
            for dir in &app.user.sample_folders {
                let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| dir.display().to_string());
                src_btn(ui, format!("▸ {name}"), SampleSource::Folder(dir.clone()), dir.display().to_string());
            }
            ui.menu_button("＋ ▾", |ui| {
                if ui.button("Add Folder...").clicked() {
                    self.send(Message::SamplesAddFolder);
                }
                if let SampleSource::Folder(dir) = &st.source {
                    if ui.button("Remove This Folder from the List").clicked() {
                        self.send(Message::SamplesRemoveFolder(dir.clone()));
                    }
                }
                if ui.button(if st.generating { "Rendering..." } else { "↻ Re-render Factory Library" }).clicked() {
                    self.send(Message::SamplesRegenerate);
                }
            });
        });
        // search + preview
        ui.horizontal(|ui| {
            let mut search = st.search.clone();
            let w = (ui.available_width() - 76.0).max(80.0);
            if ui.add(egui::TextEdit::singleline(&mut search).hint_text("🔍 Search samples...").desired_width(w)).changed() {
                self.send(Message::SamplesSearch(search));
            }
            if btn(ui, if st.auto_preview { "▶" } else { "▷" }, st.auto_preview, PLAY).on_hover_text("Auto-preview: play each sample when you click it").clicked() {
                self.send(Message::SamplesAutoPreview(!st.auto_preview));
            }
            if tb(ui, "■").on_hover_text("Stop the preview").clicked() {
                self.send(Message::StopPreview);
            }
        });
        // category chips
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            let chip = |ui: &mut Ui, label: String, on: bool| {
                let text = RichText::new(label).size(11.0).color(if on { ON_ACCENT } else { DIM });
                ui.add(egui::Button::new(text).fill(if on { ACCENT3 } else { hex(0x1b1e21) }).corner_radius(10).min_size(vec2(0.0, 20.0)))
            };
            if chip(ui, "All".into(), st.category.is_none()).clicked() {
                self.send(Message::SamplesCategory(None));
            }
            for c in Category::ALL {
                let n = st.entries.iter().filter(|e| e.category == c).count();
                if n > 0 && chip(ui, format!("{} {n}", c.label()), st.category == Some(c)).clicked() {
                    self.send(Message::SamplesCategory(Some(c)));
                }
            }
        });
        let search = st.search.to_lowercase();
        let shown: Vec<&crate::samples::SampleEntry> = st
            .entries
            .iter()
            .filter(|e| st.category.is_none_or(|c| e.category == c))
            .filter(|e| search.is_empty() || e.name.to_lowercase().contains(&search) || e.folder.to_lowercase().contains(&search))
            .collect();
        ui.label(
            RichText::new(if st.generating {
                "Rendering factory samples...".to_string()
            } else if st.scanning {
                "Scanning...".to_string()
            } else {
                format!("{} of {} samples · drag onto the timeline or double-click to insert", shown.len(), st.entries.len())
            })
            .size(10.5)
            .color(DIM),
        );
        let wide = ui.available_width() > 420.0;
        ScrollArea::vertical().id_salt("samples").auto_shrink(false).show_rows(ui, 24.0, shown.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for e in &shown[range] {
                let sel = st.selected.as_ref() == Some(&e.path);
                let fav = app.user.sample_favorites.contains(&e.path);
                let detail = if wide { format!("{}  ·  {}", e.category.label(), e.folder) } else { e.category.label().to_string() };
                let name = if fav { format!("★ {}", e.name) } else { e.name.clone() };
                let resp = self.file_row(ui, e.category.icon(), &name, &detail, &e.path, sel, true);
                if resp.double_clicked() {
                    self.send(Message::BrowserAdd(e.path.clone()));
                } else if resp.clicked() {
                    self.send(Message::SamplesClick(e.path.clone()));
                }
                resp.context_menu(|ui| {
                    if ui.button("Insert at Cursor (selected track)").clicked() {
                        self.send(Message::BrowserAdd(e.path.clone()));
                    }
                    if ui.button("Insert on a New Track").clicked() {
                        self.send(Message::SamplesNewTrack(e.path.clone()));
                    }
                    if ui.button(if fav { "☆ Remove from Favorites" } else { "★ Add to Favorites" }).clicked() {
                        self.send(Message::SamplesFavorite(e.path.clone()));
                    }
                    if ui.button("▶ Preview").clicked() {
                        self.send(Message::BrowserPreview(e.path.clone()));
                    }
                });
            }
        });
        if shown.is_empty() && !st.scanning {
            let msg = match &st.source {
                SampleSource::Favorites if st.entries.is_empty() => "No favorites yet: right-click a sample ▸ Add to Favorites.",
                SampleSource::Folder(_) if st.entries.is_empty() => "No audio files in this folder.",
                _ => "Nothing matches this search / category.",
            };
            hint(ui, msg);
        }
    }

    pub fn explorer_view(&mut self, ui: &mut Ui) {
        let app = self.app;
        let home = crate::platform::home_dir();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            if tb(ui, "⬆").on_hover_text("Parent folder").clicked() {
                self.send(Message::BrowseUp);
            }
            for (label, dir) in [("Home", home.clone()), ("Music", home.join("Music")), ("Desktop", home.join("Desktop"))] {
                if tb(ui, label).clicked() {
                    self.send(Message::BrowseDir(dir));
                }
            }
            if tb(ui, "■").on_hover_text("Stop the preview").clicked() {
                self.send(Message::StopPreview);
            }
        });
        ui.add(egui::Label::new(RichText::new(app.browser.dir.display().to_string()).size(11.0).color(DIM)).truncate());
        ScrollArea::vertical().id_salt("files").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (name, path, is_dir) in &app.browser.entries {
                let wsp = path.extension().is_some_and(|e| e == "wsp");
                let icon = if *is_dir {
                    "▸"
                } else if crate::audio::is_midi_file(path) {
                    "♫"
                } else if wsp {
                    "▣"
                } else {
                    "♪"
                };
                let resp = self.file_row(ui, icon, name, "", path, false, !is_dir && !wsp);
                if *is_dir {
                    if resp.clicked() {
                        self.send(Message::BrowseDir(path.clone()));
                    }
                } else if resp.double_clicked() {
                    self.send(Message::BrowserAdd(path.clone()));
                } else if resp.clicked() && !wsp {
                    self.send(Message::BrowserPreview(path.clone()));
                }
                if !is_dir {
                    resp.on_hover_text(if wsp { "Double-click to open the project" } else { "Click: preview · double-click: insert at the cursor · drag onto the timeline" });
                }
            }
            if app.browser.entries.is_empty() {
                hint(ui, "No audio, MIDI or project files here");
            }
        });
    }

    pub fn plugin_browser_view(&mut self, ui: &mut Ui) {
        let app = self.app;
        let filter = app.plugin_filter.to_lowercase();
        let sel = app.sel_track;
        let sel_is_inst = sel.and_then(|t| app.project.track(t)).is_some_and(|t| t.kind == TrackKind::Instrument);
        ui.horizontal(|ui| {
            let mut f = app.plugin_filter.clone();
            let w = (ui.available_width() - 40.0).max(80.0);
            if ui.add(egui::TextEdit::singleline(&mut f).hint_text("🔍 Search plug-ins...").desired_width(w)).changed() {
                self.send(Message::PluginFilter(f));
            }
            if btn(ui, "↻", app.scanning, ACCENT).on_hover_text("Rescan the standard VST2/VST3 folders (plus $VST_PATH / $VST3_PATH)").clicked() {
                self.send(Message::RescanPlugins);
            }
        });
        let n2 = app.plugins.iter().filter(|p| p.format == crate::plugin::PluginFormat::Vst2).count();
        ui.label(
            RichText::new(format!(
                "{} VST2 · {} VST3 · {} built-in · target: {}",
                n2,
                app.plugins.len() - n2,
                BUILTINS.len(),
                sel.and_then(|t| app.project.track(t)).map(|t| t.name.clone()).unwrap_or_else(|| "no track selected".into())
            ))
            .size(10.5)
            .color(DIM),
        );
        ScrollArea::vertical().id_salt("plugins").auto_shrink(false).show(ui, |ui| {
            for (heading, inst) in [("INSTRUMENTS", true), ("EFFECTS", false)] {
                egui::CollapsingHeader::new(RichText::new(heading).size(11.5).color(ACCENT3)).default_open(true).show(ui, |ui| {
                    let mut rows: Vec<(String, String, &'static str, DeviceChoice)> = vec![];
                    for b in BUILTINS.iter().filter(|b| b.instrument == inst) {
                        if filter.is_empty() || b.name.to_lowercase().contains(&filter) {
                            rows.push((b.name.into(), b.category.into(), "Built-in", DeviceChoice::Builtin(b.id)));
                        }
                    }
                    for p in app.plugins.iter().filter(|p| p.instrument == inst) {
                        if filter.is_empty() || p.name.to_lowercase().contains(&filter) || p.vendor.to_lowercase().contains(&filter) {
                            let tag = if p.format == crate::plugin::PluginFormat::Vst2 { "VST2" } else { "VST3" };
                            rows.push((p.name.clone(), p.vendor.clone(), tag, DeviceChoice::Plugin(Box::new(p.clone()))));
                        }
                    }
                    for (name, vendor, tag, choice) in rows {
                        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                        let p = ui.painter();
                        if resp.hovered() {
                            p.rect_filled(rect, 3, PANEL3);
                        }
                        let tag_c = match tag {
                            "VST3" => ACCENT2,
                            "VST2" => ACCENT,
                            _ => PLAY,
                        };
                        let pc = p.with_clip_rect(rect);
                        pc.text(pos2(rect.left() + 6.0, rect.center().y), Align2::LEFT_CENTER, &name, prop(12.5), TEXT);
                        pc.text(pos2(rect.right() - 6.0, rect.center().y), Align2::RIGHT_CENTER, format!("{vendor} · {tag}"), prop(10.0), tag_c);
                        let primary = if inst { Message::AddInstrumentTrack(choice.clone()) } else { Message::AddDevice(sel, choice.clone(), false) };
                        if resp.double_clicked() {
                            self.send(primary);
                        }
                        resp.on_hover_text(if inst { "Double-click: new instrument track · right-click: more" } else { "Double-click: insert on the selected track · right-click: more" })
                            .context_menu(|ui| {
                                if inst {
                                    if ui.button("New Instrument Track").clicked() {
                                        self.send(Message::AddInstrumentTrack(choice.clone()));
                                    }
                                    if sel_is_inst && ui.button("Set on Selected Track").clicked() {
                                        self.send(Message::AddDevice(sel, choice.clone(), true));
                                    }
                                } else {
                                    if sel.is_some() && ui.button("Insert on Selected Track").clicked() {
                                        self.send(Message::AddDevice(sel, choice.clone(), false));
                                    }
                                    if ui.button("Insert on Master").clicked() {
                                        self.send(Message::AddDevice(None, choice.clone(), false));
                                    }
                                }
                            });
                    }
                });
            }
        });
    }
}
