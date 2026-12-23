//! User interface (egui).
//!
//! Layout: a menu bar with Premiere Pro / Pinnacle Studio-style workspace
//! tabs (Import · Compose · Edit · Mix · Export), an FL Studio-style transport
//! bar with LCD displays, then docked panels in the Premiere / After Effects
//! arrangement: the browser on the left (FL browser / Premiere project panel),
//! the editor "monitor" on top (mixer, piano roll, channel rack, clip editor,
//! export), the timeline below it with a tools strip and audio meters, and an
//! inspector on the right showing the selected track's settings (Flowave /
//! After Effects "Effect Controls"). Instruments and FX chains open in their
//! own OS windows.

pub mod inspector;
pub mod menus;
pub mod panels;
pub mod pianoroll;
pub mod style;
pub mod timeline;
pub mod waveedit;
pub mod widgets;
pub mod windows;

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui::{Align, CentralPanel, Color32, Layout, Margin, Panel, RichText, Ui, vec2};

use crate::app::*;
use crate::device::gain_to_db;
use crate::model::TrackKind;
use crate::shortcuts::{Chord, Cmd, KeyInput};
use style::*;
use widgets::*;

/// UI-only state that lives across frames (drags, scroll positions).
#[derive(Default)]
pub struct ViewState {
    /// A text field had keyboard focus during the last frame.
    pub text_focus: bool,
    pub ruler_drag: timeline::RulerDrag,
    pub tl_drag: Option<timeline::Drag>,
    pub tl_last_click: Option<(Instant, egui::Pos2)>,
    pub pr_drag: Option<pianoroll::PrDrag>,
    pub wave: waveedit::WeState,
    /// Held note of the on-screen keyboard, per tool window.
    pub kb_held: HashMap<WinId, u8>,
    /// Tempo being dragged in the BPM display (applied on release).
    pub bpm_drag: Option<f64>,
    pub title: String,
}

/// One frame of UI: reads the app, collects messages.
pub struct View<'a> {
    pub app: &'a App,
    pub st: &'a mut ViewState,
    pub out: Vec<Message>,
}

impl View<'_> {
    pub fn send(&mut self, m: Message) {
        self.out.push(m);
    }

    /// Tooltip text with the command's current shortcut, e.g. "Save project (Ctrl+S)".
    pub fn sc_tip(&self, label: &str, cmd: Cmd) -> String {
        match self.app.keymap.label(cmd) {
            k if k.is_empty() => label.to_string(),
            k => format!("{label} ({k})"),
        }
    }
}

pub fn wordmark(ui: &mut Ui, height: f32) {
    ui.add(egui::Image::new(egui::include_image!("../../assets/wavesmith-logo-on-dark.svg")).fit_to_exact_size(vec2(height * 5.3, height)));
}

pub fn app_logo(ui: &mut Ui, size: f32) {
    ui.add(egui::Image::new(egui::include_image!("../../assets/wavesmith-app-icon.svg")).fit_to_exact_size(vec2(size, size)));
}

pub fn db_label(g: f32) -> String {
    let db = gain_to_db(g);
    if db <= -60.0 { "-inf".into() } else { format!("{db:+.1}") }
}

// ---------------------------------------------------------------------------
// Shell: eframe app around `App`
// ---------------------------------------------------------------------------

pub struct Shell {
    app: App,
    st: ViewState,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    shut_down: bool,
}

impl Shell {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        style::apply_theme(&cc.egui_ctx);
        crate::branding::set_dock_icon();
        let (tx, rx) = channel();
        let mut shell = Self { app: App::new(), st: ViewState::default(), tx, rx, shut_down: false };
        // the browser opens on the sample library: load it right away
        if shell.app.browser_visible && shell.app.browser_tab == Dock::Samples {
            let src = shell.app.samples.source.clone();
            shell.dispatch(&cc.egui_ctx, Message::SamplesSource(src));
        }
        shell
    }

    fn dispatch(&mut self, ctx: &egui::Context, msg: Message) {
        let task = self.app.update(msg);
        let c = ctx.clone();
        task.run(&self.tx, &move || c.request_repaint());
    }
}

impl eframe::App for Shell {
    /// Keyboard routing: unless a text field is focused, key presses go to
    /// Wavesmith's shortcut map (and the typing keyboard) instead of egui, so
    /// Space never "clicks" a focused button.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let mut msgs = vec![];
        for f in raw.dropped_files.drain(..) {
            msgs.push(Message::FileDropped(f.path().to_path_buf()));
        }
        if !self.st.text_focus {
            let mods = ctx.input(|i| i.modifiers);
            raw.events.retain(|ev| {
                let (key, pressed, repeat, m) = match ev {
                    egui::Event::Key { key, pressed, repeat, modifiers, .. } => (*key, *pressed, *repeat, *modifiers),
                    // egui turns Ctrl+C / X / V into clipboard events
                    egui::Event::Copy => (egui::Key::C, true, false, mods),
                    egui::Event::Cut => (egui::Key::X, true, false, mods),
                    egui::Event::Paste(_) => (egui::Key::V, true, false, mods),
                    _ => return true,
                };
                if let Some(chord) = Chord::from_event(key, m) {
                    msgs.push(Message::Key(KeyInput { chord, pressed, repeat }));
                }
                // Esc still closes egui menus and popups
                key == egui::Key::Escape
            });
        }
        for m in msgs {
            self.dispatch(ctx, m);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(m) = self.rx.try_recv() {
            self.dispatch(ctx, m);
        }
        self.dispatch(ctx, Message::Tick);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mut view = View { app: &self.app, st: &mut self.st, out: vec![] };
        view.main(ui);
        view.tool_windows(&ctx);
        let out = std::mem::take(&mut view.out);
        for m in out {
            self.dispatch(&ctx, m);
        }
        self.st.text_focus = ctx.text_edit_focused();

        let title = self.app.project_title();
        if title != self.st.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.st.title = title;
        }
        if let Some(id) = self.app.focus_window.take() {
            ctx.send_viewport_cmd_to(windows::viewport_id(id), egui::ViewportCommand::Focus);
        }
        if self.app.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // meters, playhead and plug-in editors need a steady refresh
        let busy = self.app.engine.as_ref().is_some_and(|e| e.playing())
            || self.app.recording.is_some()
            || self.app.master_meter.0.max(self.app.master_meter.1) > 1e-4
            || self.app.has_open_editor();
        ctx.request_repaint_after(Duration::from_millis(if busy { 30 } else { 150 }));
    }

    fn on_exit(&mut self) {
        if !self.shut_down {
            self.shut_down = true;
            self.app.shutdown();
        }
    }
}

// ---------------------------------------------------------------------------
// Main window
// ---------------------------------------------------------------------------

fn browser_default(w: Workflow) -> f32 {
    match w {
        Workflow::Import => 520.0,
        Workflow::Export => 240.0,
        _ => 290.0,
    }
}

fn editor_default(w: Workflow) -> f32 {
    match w {
        Workflow::Mix => 360.0,
        Workflow::Compose => 380.0,
        Workflow::Export => 300.0,
        Workflow::Import | Workflow::Edit => 250.0,
    }
}

impl View<'_> {
    pub fn main(&mut self, ui: &mut Ui) {
        let app = self.app;
        ui.painter().rect_filled(ui.max_rect(), 0, BG);
        Panel::top("menubar").frame(bar_frame(PANEL)).show_separator_line(false).show(ui, |ui| self.menu_bar(ui));
        Panel::top("brand").exact_size(2.0).frame(egui::Frame::NONE).show_separator_line(false).show(ui, |ui| {
            let r = ui.max_rect();
            brand_rule(ui, r);
        });
        Panel::top("transport").frame(bar_frame(PANEL2).inner_margin(Margin::symmetric(8, 5))).show_separator_line(false).show(ui, |ui| {
            self.transport_bar(ui)
        });
        if app.user.workflow_bar {
            Panel::top("actions").frame(bar_frame(PANEL).inner_margin(Margin::symmetric(8, 4))).show_separator_line(false).show(ui, |ui| {
                self.actions_bar(ui)
            });
        }
        Panel::bottom("status").frame(bar_frame(PANEL2).inner_margin(Margin::symmetric(8, 3))).show_separator_line(false).show(ui, |ui| {
            self.statusbar(ui)
        });
        let ws = app.workspace;
        if app.browser_visible {
            Panel::left(("browser", ws))
                .resizable(true)
                .default_size(browser_default(ws))
                .size_range(220.0..=760.0)
                .frame(panel_frame())
                .show_separator_line(false)
                .show(ui, |ui| self.browser_panel(ui));
        }
        if app.inspector_visible {
            // One width for every workspace (only the user resizes it).
            Panel::right("inspector")
                .resizable(true)
                .default_size(300.0)
                .size_range(250.0..=520.0)
                .frame(panel_frame())
                .show_separator_line(false)
                .show(ui, |ui| self.inspector(ui));
        }
        CentralPanel::no_frame().show(ui, |ui| {
            if app.dock_visible {
                Panel::top(("editor", ws))
                    .resizable(true)
                    .default_size(editor_default(ws))
                    .size_range(150.0..=1000.0)
                    .frame(panel_frame())
                    .show_separator_line(false)
                    .show(ui, |ui| self.editor_panel(ui));
            }
            CentralPanel::default().frame(panel_frame().inner_margin(Margin::same(0))).show(ui, |ui| self.timeline_panel(ui));
        });

        let ctx = ui.ctx().clone();
        if app.settings.is_some() {
            self.settings_modal(&ctx);
        }
        if app.about {
            self.about_modal(&ctx);
        }
        if app.exporting {
            egui::Modal::new(egui::Id::unique("exporting")).show(&ctx, |ui| {
                ui.set_min_width(320.0);
                ui.heading("Rendering...");
                ui.label(RichText::new(&app.status).color(DIM));
                ui.add(egui::Spinner::new());
            });
        }
    }

    // ------------------------------------------------------------------ menu bar + workspaces

    fn menu_bar(&mut self, ui: &mut Ui) {
        // MenuBar takes the whole row: the workspace tabs live inside it
        egui::MenuBar::new().ui(ui, |ui| {
            wordmark(ui, 15.0);
            ui.add_space(6.0);
            self.menus(ui);
            ui.add_space(24.0);
            // Premiere Pro header / Pinnacle Studio steps: one workspace per task
            let tabs: Vec<(Workflow, String)> =
                Workflow::ALL.iter().map(|w| (*w, format!("{}  {}", w.icon(), w.label()))).collect();
            if let Some(w) = panel_tabs(ui, &tabs, Some(self.app.workspace)) {
                self.send(Message::Workflow(w));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(self.app.project_title()).size(12.0).color(DIM));
            });
        });
    }

    // ------------------------------------------------------------------ transport (FL Studio top bar)

    fn transport_bar(&mut self, ui: &mut Ui) {
        let app = self.app;
        let playing = app.engine.as_ref().is_some_and(|e| e.playing());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let tr = |ui: &mut Ui, label: &str, on: bool, c: Color32, tip: String| {
                let text = RichText::new(label).size(18.0).color(if on { ON_ACCENT } else { TEXT });
                ui.add(egui::Button::new(text).fill(if on { c } else { PANEL3 }).min_size(vec2(40.0, 34.0))).on_hover_text(tip)
            };
            if tr(ui, if playing { "⏸" } else { "▶" }, playing, PLAY, self.sc_tip("Play / pause", Cmd::PlayStop)).clicked() {
                self.send(Message::TogglePlay);
            }
            if tr(ui, "■", false, ACCENT, "Stop (twice: return to start)".into()).clicked() {
                self.send(Message::Stop);
            }
            if tr(ui, "●", app.recording.is_some(), REC, self.sc_tip("Record armed tracks", Cmd::Record)).clicked() {
                self.send(Message::Record);
            }
            if tr(ui, "|◀", false, ACCENT, self.sc_tip("Go to start", Cmd::GoToStart)).clicked() {
                self.send(Message::Rewind);
            }
            if tr(ui, "▶|", false, ACCENT, self.sc_tip("Go to end", Cmd::GoToEnd)).clicked() {
                self.send(Message::ToEnd);
            }
            if tr(ui, "⟲", app.project.loop_on, ACCENT2, self.sc_tip("Loop playback — drag in the ruler's top strip to set the region", Cmd::Loop))
                .clicked()
            {
                self.send(Message::ToggleLoop);
            }
            if tr(ui, "♩", app.project.metronome, ACCENT, self.sc_tip("Metronome", Cmd::Metronome)).clicked() {
                self.send(Message::ToggleMetronome);
            }
            ui.add_space(8.0);
            self.lcd_time(ui);
            self.lcd_tempo(ui);
            self.lcd_cpu(ui);
            ui.add_space(8.0);

            // tools
            let tools = [
                ("✎", Tool::Draw, "Draw tool: click lanes to create MIDI clips", Cmd::ToolDraw),
                ("⬚", Tool::Select, "Selection tool", Cmd::ToolSelect),
                ("⌫", Tool::Erase, "Erase tool", Cmd::ToolErase),
                ("✄", Tool::Split, "Split tool", Cmd::ToolSplit),
            ];
            for (icon, t, tip, cmd) in tools {
                let on = app.tool == t;
                let text = RichText::new(icon).size(16.0).color(if on { ON_ACCENT } else { TEXT });
                if ui.add(egui::Button::new(text).fill(if on { ACCENT3 } else { PANEL3 }).min_size(vec2(34.0, 34.0))).on_hover_text(self.sc_tip(tip, cmd)).clicked() {
                    self.send(Message::SetTool(t));
                }
            }
            egui::ComboBox::from_id_salt("snap").width(112.0).selected_text(app.snap.to_string()).show_ui(ui, |ui| {
                for s in Snap::ALL {
                    if ui.selectable_label(app.snap == s, s.to_string()).clicked() {
                        self.send(Message::SetSnap(s));
                    }
                }
            });

            // FL Studio-style window buttons, right-aligned
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tb(ui, "⚙").on_hover_text("Settings: audio, MIDI and keyboard shortcuts").clicked() {
                    self.send(Message::OpenSettings);
                }
                if btn(ui, "♫ Keys", app.typing_keyboard, ACCENT3).on_hover_text(self.sc_tip("Typing keyboard to piano (Z..M, Q..P)", Cmd::TypingKeyboard)).clicked() {
                    self.send(Message::ToggleTypingKeyboard);
                }
                ui.add_space(8.0);
                let win = |ui: &mut Ui, icon: &str, on: bool, tip: &str| {
                    let text = RichText::new(icon).size(16.0).color(if on { ON_ACCENT } else { TEXT });
                    ui.add(egui::Button::new(text).fill(if on { ACCENT } else { PANEL3 }).min_size(vec2(34.0, 34.0))).on_hover_text(tip)
                };
                if win(ui, "☰", app.inspector_visible, "Inspector: selected track, clip and effects").clicked() {
                    self.send(Message::ToggleInspector);
                }
                for d in Dock::EDITORS.iter().rev() {
                    let on = app.dock_visible && app.dock == *d;
                    if win(ui, d.icon(), on, d.label()).clicked() {
                        self.send(Message::Dock(*d));
                    }
                }
                if win(ui, "▤", app.browser_visible, "Browser: samples, files and plug-ins").clicked() {
                    self.send(Message::ToggleBrowser);
                }
            });
        });
    }

    fn lcd(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
        egui::Frame::NONE
            .fill(LCD_BG)
            .stroke(egui::Stroke::new(1.0, hex(0x3b4047)))
            .corner_radius(4)
            .inner_margin(Margin::symmetric(10, 2))
            .show(ui, |ui| {
                ui.set_height(34.0);
                add(ui)
            });
    }

    fn lcd_time(&mut self, ui: &mut Ui) {
        let app = self.app;
        let beat = app.playhead_beats();
        let bpb = app.project.beats_per_bar();
        let bar = (beat / bpb).floor() as i64 + 1;
        let b_in = beat - (bar - 1) as f64 * bpb;
        let tick = (b_in.fract() * 960.0) as i64;
        let secs = app.project.beats_to_secs(beat);
        let (state, sc) = if app.recording.is_some() {
            ("● REC", REC)
        } else if app.engine.as_ref().is_some_and(|e| e.playing()) {
            ("▶ PLAY", PLAY)
        } else {
            ("■ STOP", with_alpha(LCD_FG, 0.6))
        };
        Self::lcd(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(RichText::new(format!("{}:{}:{:03}", bar, b_in.floor() as i64 + 1, tick)).font(mono(22.0)).color(LCD_FG));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new(state).size(10.0).color(sc));
                    ui.label(
                        RichText::new(format!(
                            "{:02}:{:02}.{:03}",
                            ((secs / 60.0) as i64),
                            (secs % 60.0) as i64,
                            (secs.fract() * 1000.0) as i64
                        ))
                        .font(mono(11.0))
                        .color(with_alpha(LCD_FG, 0.75)),
                    );
                });
            });
        });
    }

    fn lcd_tempo(&mut self, ui: &mut Ui) {
        let app = self.app;
        Self::lcd(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new("TEMPO").size(9.0).color(with_alpha(LCD_FG, 0.6)));
                    let mut bpm = self.st.bpm_drag.unwrap_or(app.project.bpm);
                    let r = ui.add(
                        egui::DragValue::new(&mut bpm)
                            .range(20.0..=300.0)
                            .speed(0.2)
                            .fixed_decimals(2)
                            .custom_formatter(|v, _| format!("{v:.2}")),
                    );
                    let r = r.on_hover_text("Drag or type the tempo (BPM)");
                    if r.changed() {
                        self.st.bpm_drag = Some(bpm);
                    }
                    if (r.drag_stopped() || r.lost_focus() || (r.changed() && !r.dragged() && !r.has_focus())) && self.st.bpm_drag.is_some() {
                        let v = self.st.bpm_drag.take().unwrap();
                        self.send(Message::BpmText(format!("{v:.2}")));
                        self.send(Message::BpmSubmit);
                    }
                });
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if ui.add(egui::Button::new(RichText::new("▲").size(8.0)).frame(false)).clicked() {
                        self.send(Message::BpmNudge(1.0));
                    }
                    if ui.add(egui::Button::new(RichText::new("▼").size(8.0)).frame(false)).clicked() {
                        self.send(Message::BpmNudge(-1.0));
                    }
                });
                const SIGS: [u32; 7] = [2, 3, 4, 5, 6, 7, 9];
                egui::ComboBox::from_id_salt("sig")
                    .width(54.0)
                    .selected_text(format!("{}/{}", app.project.sig_num, app.project.sig_den))
                    .show_ui(ui, |ui| {
                        for n in SIGS {
                            if ui.selectable_label(app.project.sig_num == n, format!("{n}/{}", app.project.sig_den)).clicked() {
                                self.send(Message::SigNum(n));
                            }
                        }
                    });
            });
        });
    }

    fn lcd_cpu(&mut self, ui: &mut Ui) {
        let app = self.app;
        Self::lcd(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new(format!("CPU {:>3.0}%", app.cpu * 100.0)).font(mono(10.0)).color(with_alpha(LCD_FG, 0.75)));
                    meter(ui, app.master_meter.0, app.master_meter.1, false, vec2(110.0, 10.0));
                    ui.label(RichText::new(format!("OUT {} dB", db_label(app.master_meter.0.max(app.master_meter.1)))).font(mono(10.0)).color(with_alpha(LCD_FG, 0.6)));
                });
            });
        });
    }

    // ------------------------------------------------------------------ workspace actions (Pinnacle Studio)

    fn actions_bar(&mut self, ui: &mut Ui) {
        let app = self.app;
        ui.horizontal(|ui| {
            let w = app.workspace;
            ui.vertical(|ui| {
                ui.label(RichText::new(format!("{}  {}", w.icon(), w.label())).size(16.0).color(ACCENT3));
                ui.label(RichText::new(w.hint()).size(11.5).color(DIM));
            });
            ui.add_space(16.0);
            let mut big = |ui: &mut Ui, icon: &str, label: &str, on: bool, accent: Color32, tip: String, msg: Message| {
                if big_btn(ui, icon, label, on, accent).on_hover_text(tip).clicked() {
                    self.out.push(msg);
                }
            };
            match w {
                Workflow::Import => {
                    big(ui, "↓", "Import Audio", false, ACCENT, "Import audio files".into(), Message::ImportAudio);
                    big(ui, "♫", "Import MIDI", false, ACCENT, "Import a MIDI file".into(), Message::ImportMidi);
                    big(ui, "●", "Record", app.recording.is_some(), REC, "Record armed tracks (arm a track with ● first)".into(), Message::Record);
                    big(ui, "＋", "Add Folder", false, ACCENT, "Add a folder of samples to the browser".into(), Message::SamplesAddFolder);
                    big(ui, "▤", "Open Project", false, ACCENT, "Open a project".into(), Message::OpenProject);
                }
                Workflow::Compose => {
                    big(ui, "＋", "Instrument", false, ACCENT, "Add an instrument (MIDI) track".into(), Message::AddTrack(TrackKind::Instrument));
                    big(ui, "♫", "Piano Roll", app.dock == Dock::PianoRoll && app.dock_visible, ACCENT3, "Piano roll".into(), Message::Dock(Dock::PianoRoll));
                    big(ui, "▦", "Step Sequencer", app.dock == Dock::ChannelRack && app.dock_visible, ACCENT3, "Channel rack".into(), Message::Dock(Dock::ChannelRack));
                    big(ui, "♪", "Typing Keys", app.typing_keyboard, ACCENT3, "Play notes with the computer keyboard".into(), Message::ToggleTypingKeyboard);
                    big(ui, "⊘", "Quantize", false, ACCENT, "Quantize note starts to the snap grid".into(), Message::Quantize);
                }
                Workflow::Edit => {
                    big(ui, "✄", "Split", false, ACCENT, "Split the selected clip at the cursor".into(), Message::SplitAtPlayhead);
                    big(ui, "❐", "Duplicate", false, ACCENT, "Duplicate the selected clip".into(), Message::Duplicate);
                    big(ui, "✕", "Delete", false, ACCENT, "Delete the selected clip".into(), Message::DeleteSelection);
                    big(ui, "↶", "Undo", false, ACCENT, "Undo".into(), Message::Undo);
                    big(ui, "↷", "Redo", false, ACCENT, "Redo".into(), Message::Redo);
                }
                Workflow::Mix => {
                    big(ui, "◈", "Master FX", false, ACCENT2, "Effects on the whole song (master bus)".into(), Message::OpenFxChain(None, None));
                    big(ui, "＋", "Audio Track", false, ACCENT, "Add an audio track".into(), Message::AddTrack(TrackKind::Audio));
                    big(ui, "♩", "Metronome", app.project.metronome, ACCENT, "Metronome".into(), Message::ToggleMetronome);
                    big(ui, "⊘", "Panic", false, ACCENT, "Silence every hanging note".into(), Message::Panic);
                }
                Workflow::Export => {
                    big(ui, "▣", "Save", false, ACCENT, "Save the project".into(), Message::SaveProject);
                    big(ui, "↑", "Render Song", false, PLAY, "Render the song to an audio file".into(), Message::ExportAudio);
                    big(ui, "♫", "Export MIDI", false, ACCENT, "Export the MIDI clips to a .mid file".into(), Message::ExportMidi);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, "✕", 13.0).on_hover_text("Hide the action bar (View ▸ Action Bar shows it again)").clicked() {
                    self.send(Message::ToggleWorkflowBar);
                }
            });
        });
    }

    // ------------------------------------------------------------------ editor panel (monitor area)

    fn editor_panel(&mut self, ui: &mut Ui) {
        let app = self.app;
        ui.horizontal(|ui| {
            let tabs: Vec<(Dock, String)> = Dock::EDITORS.iter().map(|d| (*d, format!("{} {}", d.icon(), d.label()))).collect();
            if let Some(d) = panel_tabs(ui, &tabs, Some(app.dock)) {
                if d != app.dock {
                    self.send(Message::Dock(d));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, "▾", 14.0).on_hover_text(self.sc_tip("Hide the editor panel", Cmd::ToggleDock)).clicked() {
                    self.send(Message::ToggleDock);
                }
            });
        });
        ui.separator();
        match app.dock {
            Dock::Mixer => self.mixer_view(ui),
            Dock::ChannelRack => self.channel_rack_view(ui),
            Dock::PianoRoll => self.piano_roll_view(ui),
            Dock::AudioEditor => self.audio_editor_view(ui),
            Dock::Export => self.export_view(ui),
            Dock::Samples | Dock::Explorer | Dock::Plugins => {}
        }
    }

    // ------------------------------------------------------------------ status bar

    fn statusbar(&mut self, ui: &mut Ui) {
        let app = self.app;
        ui.horizontal(|ui| {
            ui.label(RichText::new(&app.status).size(12.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let info = match &app.engine {
                    Some(e) => format!(
                        "{} Hz | {} | in: {} | xruns {}",
                        e.sample_rate,
                        e.output_name,
                        if e.input_name.is_empty() { "none" } else { &e.input_name },
                        e.shared.xruns.load(std::sync::atomic::Ordering::Relaxed)
                    ),
                    None => "Audio engine offline".into(),
                };
                ui.label(RichText::new(info).size(11.0).color(DIM));
                meter(ui, app.input_meter, app.input_meter, false, vec2(80.0, 8.0));
                ui.label(RichText::new("IN").size(10.0).color(DIM));
                use crate::discord::Status;
                if app.presence.as_ref().is_some_and(|p| p.status() == Status::Connected)
                    && ui.add(egui::Button::new(RichText::new("Discord ●").size(11.0).color(SOLO)).frame(false)).clicked()
                {
                    self.send(Message::OpenSettings);
                }
            });
        });
    }

    // ------------------------------------------------------------------ modals

    fn settings_modal(&mut self, ctx: &egui::Context) {
        let app = self.app;
        let Some(s) = &app.settings else { return };
        let resp = egui::Modal::new(egui::Id::unique("settings")).show(ctx, |ui| {
            let on_keys = app.shortcut_editor.is_some();
            ui.set_width(if on_keys { 720.0 } else { 540.0 });
            ui.horizontal(|ui| {
                ui.heading("Settings");
                ui.add_space(16.0);
                if btn(ui, "Audio & MIDI", !on_keys, ACCENT).clicked() {
                    self.send(Message::OpenShortcuts(false));
                }
                if btn(ui, "Keyboard Shortcuts", on_keys, ACCENT).clicked() {
                    self.send(Message::OpenShortcuts(true));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if tb(ui, "Close").clicked() {
                        self.send(Message::CloseSettings);
                    }
                });
            });
            ui.separator();
            match &app.shortcut_editor {
                Some(ed) => self.shortcuts_panel(ui, ed),
                None => self.audio_settings_panel(ui, s),
            }
        });
        if resp.should_close() && app.shortcut_editor.as_ref().is_none_or(|e| e.capture.is_none()) {
            self.send(Message::CloseSettings);
        }
    }

    fn audio_settings_panel(&mut self, ui: &mut Ui, s: &Settings) {
        let app = self.app;
        let (out, inp) = match &app.engine {
            Some(e) => (e.output_name.clone(), e.input_name.clone()),
            None => (String::new(), String::new()),
        };
        ui.label(RichText::new("Audio output").size(12.0).color(DIM));
        egui::ComboBox::from_id_salt("out_dev").width(460.0).selected_text(&out).show_ui(ui, |ui| {
            for o in &s.outputs {
                if ui.selectable_label(*o == out, o).clicked() {
                    self.send(Message::SetOutputDevice(o.clone()));
                }
            }
        });
        ui.label(RichText::new("Audio input (microphone / line in)").size(12.0).color(DIM));
        egui::ComboBox::from_id_salt("in_dev").width(460.0).selected_text(if inp.is_empty() { "None" } else { &inp }).show_ui(ui, |ui| {
            if ui.selectable_label(inp.is_empty(), "None").clicked() {
                self.send(Message::SetInputDevice(String::new()));
            }
            for i in &s.inputs {
                if ui.selectable_label(*i == inp, i).clicked() {
                    self.send(Message::SetInputDevice(i.clone()));
                }
            }
        });
        if let Some(e) = &app.engine {
            ui.label(
                RichText::new(format!(
                    "Sample rate: {} Hz   Engine block: {} frames   Input rate: {}",
                    e.sample_rate,
                    crate::engine::MAX_BLOCK,
                    if e.input_rate > 0 { format!("{} Hz", e.input_rate) } else { "-".into() }
                ))
                .size(11.0)
                .color(DIM),
            );
        }
        ui.add_space(4.0);
        ui.label(RichText::new("MIDI inputs").size(12.0).color(DIM));
        if s.midi_ports.is_empty() {
            ui.label(RichText::new("No MIDI input ports found").size(12.0).color(DIM));
        }
        for p in &s.midi_ports {
            let on = app.midi.is_connected(p);
            ui.horizontal(|ui| {
                if btn(ui, if on { "Connected" } else { "Connect" }, on, PLAY).clicked() {
                    self.send(Message::MidiToggle(p.clone()));
                }
                ui.label(p);
            });
        }
        ui.label(RichText::new(format!("Plug-in editors: {}", crate::plugin::editor_window::description())).size(11.0).color(DIM));
        ui.separator();
        let discord_status = match (&app.presence, app.user.discord_presence) {
            (_, false) => "Off".to_string(),
            (Some(p), true) => p.status().describe(),
            (None, true) => "Unavailable in this build".to_string(),
        };
        ui.horizontal(|ui| {
            let mut on = app.user.discord_presence;
            if ui.checkbox(&mut on, "Show Wavesmith on Discord (name and logo only)").changed() {
                self.send(Message::ToggleDiscord);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(discord_status).size(11.0).color(DIM));
            });
        });
    }

    fn shortcuts_panel(&mut self, ui: &mut Ui, ed: &ShortcutEditor) {
        use crate::shortcuts::{CATEGORIES, COMMANDS, MOUSE_HINTS, SLOTS};
        let app = self.app;
        ui.label(RichText::new("Click a key slot, then press the new key combination. A key already in use moves to the new command.").size(11.5).color(DIM));
        egui::ScrollArea::vertical().max_height(440.0).show(ui, |ui| {
            for cat in CATEGORIES {
                ui.add_space(4.0);
                ui.label(RichText::new(*cat).size(13.0).color(ACCENT3));
                for info in COMMANDS.iter().filter(|i| i.category == *cat) {
                    ui.horizontal(|ui| {
                        ui.add_sized([230.0, 22.0], egui::Label::new(RichText::new(info.label).size(12.0)).truncate());
                        for slot in 0..SLOTS {
                            let capturing = ed.capture == Some((info.cmd, slot));
                            let label = if capturing {
                                "Press a key...".to_string()
                            } else {
                                app.keymap.get(info.cmd, slot).map(|c| c.to_string()).unwrap_or_else(|| "—".into())
                            };
                            let b = egui::Button::new(RichText::new(label).size(12.0).color(if capturing { ON_ACCENT } else { TEXT }))
                                .fill(if capturing { ACCENT3 } else { PANEL3 })
                                .min_size(vec2(130.0, 22.0));
                            if ui.add(b).clicked() {
                                self.send(Message::ShortcutCapture(if capturing { None } else { Some((info.cmd, slot)) }));
                            }
                            let has = app.keymap.get(info.cmd, slot).is_some();
                            if ui.add_enabled(has, egui::Button::new("×").frame(false)).clicked() {
                                self.send(Message::ShortcutClear(info.cmd, slot));
                            }
                        }
                        if !app.keymap.is_default(info.cmd) && tb(ui, "Reset").on_hover_text("Restore the default keys").clicked() {
                            self.send(Message::ShortcutReset(info.cmd));
                        }
                    });
                }
            }
            ui.add_space(6.0);
            ui.label(RichText::new("Mouse").size(13.0).color(ACCENT3));
            for (k, v) in MOUSE_HINTS {
                ui.horizontal(|ui| {
                    ui.add_sized([230.0, 18.0], egui::Label::new(RichText::new(*k).size(12.0).color(DIM)));
                    ui.label(RichText::new(*v).size(12.0));
                });
            }
        });
        ui.horizontal(|ui| {
            if tb(ui, "Reset All").clicked() {
                self.send(Message::ShortcutResetAll);
            }
            ui.label(RichText::new(&ed.notice).size(12.0).color(ACCENT3));
        });
    }

    fn about_modal(&mut self, ctx: &egui::Context) {
        let resp = egui::Modal::new(egui::Id::unique("about")).show(ctx, |ui| {
            let about = crate::about::get();
            ui.set_width(560.0);
            ui.horizontal(|ui| {
                app_logo(ui, 72.0);
                ui.vertical(|ui| {
                    wordmark(ui, 34.0);
                    ui.label(RichText::new(about.version_line()).size(12.0).color(ACCENT3));
                    if !about.name().eq_ignore_ascii_case("wavesmith") {
                        ui.label(RichText::new(about.name()).size(14.0));
                    }
                });
            });
            ui.label(about.get("Description").unwrap_or_default());
            ui.separator();
            egui::Grid::new("about_details").num_columns(2).spacing([14.0, 3.0]).show(ui, |ui| {
                for (k, v) in about.details() {
                    ui.label(RichText::new(k.as_str()).size(12.0).color(DIM));
                    ui.label(RichText::new(v.as_str()).size(12.0));
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tb(ui, "Close").clicked() {
                    self.send(Message::ShowAbout(false));
                }
            });
        });
        if resp.should_close() {
            self.send(Message::ShowAbout(false));
        }
    }
}
