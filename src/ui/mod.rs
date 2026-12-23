//! User interface (iced). Layout inspired by Acid Pro 8: time display above
//! the track list, beat/time rulers, transport bar under the track list,
//! a tabbed window docking area and dedicated floating windows for
//! instruments and plug-in chains. The channel rack and LCD nod to FL Studio.

pub mod cascade;
pub mod knob;
pub mod panels;
pub mod pianoroll;
pub mod style;
pub mod timeline;
pub mod waveedit;
pub mod widgets;
pub mod windows;

use iced::widget::{
    Space, button, canvas, checkbox, column, container, mouse_area, pick_list, row, scrollable, slider, space, stack, svg, text,
    text_input, tooltip,
};
use iced::{Alignment, Color, Element, Fill, Font, Length, Padding};

use crate::app::*;
use crate::shortcuts::Cmd;
use crate::device::gain_to_db;
use crate::model::{Track, TrackKind};
use style::*;
use timeline::{RULER_H, TRACK_H};

pub const HEADER_W: f32 = 300.0;
const DOCK_H: f32 = 300.0;

pub type El<'a> = Element<'a, Message>;

/// The Wavesmith wordmark (SVG from assets) at the given height.
pub fn wordmark<'a>(height: f32) -> El<'a> {
    // wavesmith-logo-on-dark.svg has a ~5.3:1 aspect ratio
    svg(svg::Handle::from_memory(crate::branding::WORDMARK_SVG)).height(height).width(height * 5.3).into()
}

pub fn app_logo<'a>(size: f32) -> El<'a> {
    svg(svg::Handle::from_memory(crate::branding::ICON_SVG)).width(size).height(size).into()
}

/// 2-px brand gradient line.
pub fn brand_rule<'a>() -> El<'a> {
    container(Space::new().width(Fill).height(2)).style(gradient_rule).width(Fill).into()
}

/// Large Pinnacle Studio-style button: an icon over a label.
pub fn big_btn<'a>(icon: &'static str, label: &'static str, msg: Message, on: bool, accent: Color) -> button::Button<'a, Message> {
    button(column![text(icon).size(20), text(label).size(12)].spacing(2).align_x(Alignment::Center))
        .padding([6, 12])
        .width(Length::Shrink)
        .style(btn(on, accent))
        .on_press(msg)
}

/// Small text button.
pub fn tb<'a>(label: impl Into<String>, msg: Message) -> button::Button<'a, Message> {
    button(text(label.into()).size(13)).padding([5, 11]).style(btn(false, ACCENT)).on_press(msg)
}

pub fn tbo<'a>(label: impl Into<String>, msg: Message, on: bool, accent: Color) -> button::Button<'a, Message> {
    button(text(label.into()).size(13)).padding([5, 11]).style(btn(on, accent)).on_press(msg)
}

pub fn tip<'a>(content: impl Into<El<'a>>, tip_text: impl Into<String>) -> El<'a> {
    tooltip(content, container(text(tip_text.into()).size(12)).padding(6).style(menu_box), tooltip::Position::Bottom).into()
}

fn sep<'a>() -> El<'a> {
    container(Space::new().width(1).height(22)).style(colored(Color::from_rgb8(0x48, 0x4a, 0x50))).into()
}

impl App {
    /// View of any window: the main window or a dedicated tool window.
    pub fn view(&self, window: iced::window::Id) -> El<'_> {
        match self.windows.get(&window) {
            Some(kind) => self.tool_window_view(window, *kind),
            None => self.main_view(),
        }
    }

    fn main_view(&self) -> El<'_> {
        let mut main = column![self.menubar(), brand_rule()];
        if self.user.workflow_bar {
            main = main.push(self.workflow_bar());
        }
        let mut main = main.push(self.toolbar()).push(self.arrangement()).push(self.transport_bar());
        if self.dock_visible {
            main = main.push(self.dock_view());
        } else {
            main = main.push(self.dock_tabs());
        }
        main = main.push(self.statusbar());
        let main: El = container(main).style(bg).width(Fill).height(Fill).into();

        let mut layers: Vec<El> = vec![main];
        if let Some(m) = self.menu {
            layers.push(self.menu_overlay(m));
        }
        if let Some(s) = &self.settings {
            layers.push(modal(self.settings_view(s)));
        }
        if self.about {
            layers.push(modal(about_view()));
        }
        if self.exporting {
            layers.push(modal(
                container(column![text("Rendering...").size(18), text(self.status.clone()).size(12).color(DIM)].spacing(8))
                    .padding(24)
                    .style(menu_box)
                    .into(),
            ));
        }
        stack(layers).into()
    }

    // ------------------------------------------------------------------ menus

    fn menubar(&self) -> El<'_> {
        let item = |label: &'static str, m: Menu| -> El {
            let open = self.menu == Some(m);
            button(text(label).size(13))
                .padding([3, 10])
                .style(move |t, s| if open { btn(true, PANEL3)(t, s) } else { flat(t, s) })
                .on_press(Message::Menu(Some(m)))
                .into()
        };
        let logo = wordmark(16.0);
        container(
            row![
                logo,
                Space::new().width(10),
                item("File", Menu::File),
                item("Edit", Menu::Edit),
                item("Insert", Menu::Insert),
                item("Transport", Menu::Transport),
                item("Options", Menu::Options),
                item("Help", Menu::Help),
                space::horizontal(),
                text(self.project_title()).size(12).color(DIM),
            ]
            .spacing(2)
            .align_y(Alignment::Center),
        )
        .padding([2, 8])
        .style(panel)
        .width(Fill)
        .into()
    }

    fn menu_overlay(&self, m: Menu) -> El<'_> {
        if m == Menu::Insert {
            // Insert menu: instrument categories open submenus (FL "Add" / Acid "Insert Soft Synth")
            return cascade::Cascade {
                top: vec![cascade::Entry::new("Audio Track", self.keymap.label(Cmd::AddAudioTrack), Message::AddTrack(TrackKind::Audio))],
                groups: self.instrument_groups(InstTarget::NewTrack),
                footer: vec![
                    cascade::Entry::new("Plug-In Manager...", "", Message::Dock(Dock::Plugins)),
                    cascade::Entry::new("Master FX Chain...", "", Message::OpenFxChain(None, None)),
                ],
                note: Some("Pick an instrument to create a track".into()),
                open: self.menu_category.clone(),
                on_hover: Message::MenuCategory,
                close: Message::Menu(None),
                anchor: cascade::Anchor::Left(184.0, 28.0),
            }
            .view();
        }
        type Item = Option<(&'static str, String, Message)>;
        let it = |label: &'static str, cmd: Cmd| -> Item { Some((label, self.keymap.label(cmd), self.command_message(cmd))) };
        let items: Vec<Item> = match m {
            Menu::File => vec![
                it("New Project", Cmd::NewProject),
                it("Open Project...", Cmd::OpenProject),
                it("Save", Cmd::Save),
                it("Save As...", Cmd::SaveAs),
                None,
                it("Import Audio...", Cmd::ImportAudio),
                it("Import MIDI File...", Cmd::ImportMidi),
                None,
                it("Render / Export Audio...", Cmd::ExportAudio),
                it("Export MIDI File...", Cmd::ExportMidi),
                None,
                it("Quit", Cmd::Quit),
            ],
            Menu::Edit => vec![
                it("Undo", Cmd::Undo),
                it("Redo", Cmd::Redo),
                None,
                it("Copy Clip", Cmd::Copy),
                it("Paste Clip at Cursor", Cmd::Paste),
                it("Duplicate Clip", Cmd::Duplicate),
                it("Delete Clip", Cmd::Delete),
                it("Split at Cursor", Cmd::Split),
                None,
                it("Quantize Notes", Cmd::Quantize),
                it("Mute/Unmute Clip", Cmd::MuteClip),
            ],
            Menu::Insert => vec![], // rendered as a cascading menu below
            Menu::Transport => vec![
                it("Play / Stop", Cmd::PlayStop),
                it("Record", Cmd::Record),
                it("Go to Start", Cmd::GoToStart),
                it("Go to End", Cmd::GoToEnd),
                it("Loop Playback", Cmd::Loop),
                it("Metronome", Cmd::Metronome),
                None,
                it("All Notes Off (Panic)", Cmd::Panic),
            ],
            Menu::Options => vec![
                it("Settings...", Cmd::Settings),
                it("Typing Keyboard to Piano", Cmd::TypingKeyboard),
                Some(("Rescan Plug-ins", String::new(), Message::RescanPlugins)),
                Some(("Discord Rich Presence On/Off", String::new(), Message::ToggleDiscord)),
                None,
                it("Show/Hide Docked Windows", Cmd::ToggleDock),
                Some((
                    if self.user.workflow_bar { "Hide Workflow Bar (Easy Mode)" } else { "Show Workflow Bar (Easy Mode)" },
                    String::new(),
                    Message::ToggleWorkflowBar,
                )),
            ],
            Menu::Help => vec![it("About Wavesmith", Cmd::About)],
        };
        let col = items.into_iter().fold(column![].spacing(1), |c, it| match it {
            Some((label, sc, msg)) => c.push(
                button(row![text(label).size(14), space::horizontal(), text(sc).size(12).color(DIM)].spacing(20).width(300))
                    .padding([6, 12])
                    .style(flat)
                    .width(Fill)
                    .on_press(msg),
            ),
            None => c.push(container(Space::new().height(1).width(Fill)).style(colored(PANEL3)).padding([2, 0])),
        });
        let x = 92.0
            + match m {
                Menu::File => 0.0,
                Menu::Edit => 46.0,
                Menu::Insert => 92.0,
                Menu::Transport => 150.0,
                Menu::Options => 236.0,
                Menu::Help => 310.0,
            };
        let menu = container(col).padding(4).style(menu_box).width(330);
        let backdrop = mouse_area(container(Space::new().width(Fill).height(Fill)).width(Fill).height(Fill)).on_press(Message::Menu(None));
        stack![backdrop, container(menu).padding(Padding { top: 28.0, left: x, right: 0.0, bottom: 0.0 })].into()
    }

    // ------------------------------------------------------------------ workflow (easy mode)

    /// Pinnacle Studio-style step tabs (Import → Compose → Edit → Mix → Export)
    /// with big, labelled quick actions for the current step.
    fn workflow_bar(&self) -> El<'_> {
        let current = Workflow::of(self.dock);
        let mut steps = row![].spacing(4).align_y(Alignment::Center);
        for (i, w) in Workflow::ALL.iter().enumerate() {
            let on = current == Some(*w) && self.dock_visible;
            steps = steps.push(tip(
                button(row![text(w.icon()).size(18), text(format!("{}. {}", i + 1, w.label())).size(15)].spacing(8).align_y(Alignment::Center))
                    .padding([8, 16])
                    .style(tab(on))
                    .on_press(Message::Workflow(*w)),
                w.hint(),
            ));
        }
        let actions: Vec<El> = match current.filter(|_| self.dock_visible) {
            Some(Workflow::Import) => vec![
                tip(big_btn("↓", "Import Audio", Message::ImportAudio, false, ACCENT), self.sc_tip("Import audio files", Cmd::ImportAudio)),
                tip(big_btn("♫", "Import MIDI", Message::ImportMidi, false, ACCENT), self.sc_tip("Import a MIDI file", Cmd::ImportMidi)),
                tip(big_btn("●", "Record", Message::Record, self.recording.is_some(), REC), "Record armed tracks (arm a track with ● first)"),
                tip(big_btn("▤", "Open Project", Message::OpenProject, false, ACCENT), self.sc_tip("Open a project", Cmd::OpenProject)),
            ],
            Some(Workflow::Compose) => vec![
                tip(big_btn("＋", "New Instrument", Message::AddTrack(TrackKind::Instrument), false, ACCENT), "Add an instrument (MIDI) track"),
                tip(big_btn("♪", "Piano Roll", Message::Dock(Dock::PianoRoll), self.dock == Dock::PianoRoll, ACCENT2), self.sc_tip("Piano roll", Cmd::PianoRoll)),
                tip(big_btn("▦", "Step Sequencer", Message::Dock(Dock::ChannelRack), self.dock == Dock::ChannelRack, ACCENT2), self.sc_tip("Channel rack", Cmd::ChannelRack)),
                tip(big_btn("◈", "Instruments", Message::Dock(Dock::Plugins), self.dock == Dock::Plugins, ACCENT2), "Browse instruments and effects"),
                tip(big_btn("♫", "Typing Keys", Message::ToggleTypingKeyboard, self.typing_keyboard, ACCENT), "Play notes with the computer keyboard"),
            ],
            Some(Workflow::Edit) => vec![
                tip(big_btn("✄", "Split", Message::SplitAtPlayhead, false, ACCENT), self.sc_tip("Split the selected clip at the cursor", Cmd::Split)),
                tip(big_btn("❐", "Duplicate", Message::Duplicate, false, ACCENT), self.sc_tip("Duplicate the selected clip", Cmd::Duplicate)),
                tip(big_btn("✕", "Delete", Message::DeleteSelection, false, ACCENT), self.sc_tip("Delete the selected clip", Cmd::Delete)),
                tip(big_btn("↶", "Undo", Message::Undo, false, ACCENT), self.sc_tip("Undo", Cmd::Undo)),
                tip(big_btn("↷", "Redo", Message::Redo, false, ACCENT), self.sc_tip("Redo", Cmd::Redo)),
            ],
            Some(Workflow::Mix) => vec![
                tip(big_btn("◈", "Master FX", Message::OpenFxChain(None, None), false, ACCENT2), "Effects on the whole song (master bus)"),
                tip(big_btn("＋", "Audio Track", Message::AddTrack(TrackKind::Audio), false, ACCENT), self.sc_tip("Add an audio track", Cmd::AddAudioTrack)),
                tip(big_btn("♩", "Metronome", Message::ToggleMetronome, self.project.metronome, ACCENT), self.sc_tip("Metronome", Cmd::Metronome)),
                tip(big_btn("⊘", "Panic", Message::Panic, false, ACCENT), self.sc_tip("Silence every hanging note", Cmd::Panic)),
            ],
            Some(Workflow::Export) => vec![
                tip(big_btn("▣", "Save", Message::SaveProject, false, ACCENT), self.sc_tip("Save the project", Cmd::Save)),
                tip(big_btn("↑", "Render Song", Message::ExportAudio, false, PLAY), self.sc_tip("Render the song to an audio file", Cmd::ExportAudio)),
                tip(big_btn("♫", "Export MIDI", Message::ExportMidi, false, ACCENT), "Export the MIDI clips to a .mid file"),
            ],
            None => vec![],
        };
        let actions = actions.into_iter().fold(row![].spacing(4).align_y(Alignment::Center), |r, a| r.push(a));
        container(
            row![
                steps,
                space::horizontal(),
                actions,
                tip(
                    button(text("✕").size(12)).padding([4, 6]).style(flat).on_press(Message::ToggleWorkflowBar),
                    "Hide the workflow bar (Options ▸ Workflow Bar shows it again)"
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([5, 8])
        .style(panel)
        .width(Fill)
        .into()
    }

    // ------------------------------------------------------------------ toolbar

    fn toolbar(&self) -> El<'_> {
        let tool_btn = |label: &'static str, t: Tool, tipt: &'static str| -> El {
            tip(button(text(label).size(14)).padding([5, 12]).style(style::tool(self.tool == t)).on_press(Message::SetTool(t)), tipt)
        };
        let files = row![
            tip(tb("New", Message::NewProject), self.sc_tip("New project", Cmd::NewProject)),
            tip(tb("Open", Message::OpenProject), self.sc_tip("Open project", Cmd::OpenProject)),
            tip(tb("Save", Message::SaveProject), self.sc_tip("Save project", Cmd::Save)),
            tip(tb("↓ Import", Message::ImportAudio), self.sc_tip("Import audio files", Cmd::ImportAudio)),
            tip(tb("↑ Render", Message::ExportAudio), self.sc_tip("Render the song to WAV/FLAC", Cmd::ExportAudio)),
            pick_list(&crate::audio::ExportFormat::ALL[..], Some(self.export_format), Message::ExportFormat).text_size(12).padding([5, 6]),
        ]
        .spacing(3)
        .align_y(Alignment::Center);
        let edit = row![tip(tb("↶ Undo", Message::Undo), self.sc_tip("Undo", Cmd::Undo)), tip(tb("↷ Redo", Message::Redo), self.sc_tip("Redo", Cmd::Redo))].spacing(3);
        let tools = row![
            tool_btn("✎ Draw", Tool::Draw, "Draw tool (1): click lanes to create MIDI clips"),
            tool_btn("⬚ Select", Tool::Select, "Selection tool (2)"),
            tool_btn("⌫ Erase", Tool::Erase, "Erase tool (3)"),
            tool_btn("✄ Split", Tool::Split, "Split tool (4)"),
        ]
        .spacing(2);
        let windows = row![
            tip(tb("◈ Master FX", Message::OpenFxChain(None, None)), "Open the master bus plug-in chain window"),
            tip(tbo("♫ Keys", Message::ToggleTypingKeyboard, self.typing_keyboard, ACCENT), "Typing keyboard to piano (Z..M, Q..P)"),
            tip(tb("⚙ Settings", Message::OpenSettings), "Audio and MIDI settings"),
        ]
        .spacing(3);
        container(
            row![files, sep(), edit, sep(), tools, sep(), windows, space::horizontal()]
                .spacing(8)
                .align_y(Alignment::Center),
        )
        .padding([4, 8])
        .style(panel2)
        .width(Fill)
        .into()
    }

    /// Acid-style time display above the track list.
    fn time_display(&self) -> El<'_> {
        let beat = self.playhead_beats();
        let bpb = self.project.beats_per_bar();
        let bar = (beat / bpb).floor() as i64 + 1;
        let b_in = beat - (bar - 1) as f64 * bpb;
        let tick = (b_in.fract() * 960.0) as i64;
        let secs = self.project.beats_to_secs(beat);
        let mono = Font::MONOSPACE;
        let state = if self.recording.is_some() {
            text("● REC").size(11).color(REC)
        } else if self.engine.as_ref().is_some_and(|e| e.playing()) {
            text("▶ PLAY").size(11).color(LCD_FG)
        } else {
            text("■ STOP").size(11).color(with_alpha(LCD_FG, 0.6))
        };
        container(
            row![
                column![
                    text(format!("{}.{}.{:03}", bar, b_in.floor() as i64 + 1, tick)).size(24).font(mono).color(LCD_FG),
                    text(format!(
                        "{:02}:{:02}:{:02}.{:03}",
                        (secs / 3600.0) as i64,
                        ((secs / 60.0) as i64) % 60,
                        (secs % 60.0) as i64,
                        (secs.fract() * 1000.0) as i64
                    ))
                    .size(11)
                    .font(mono)
                    .color(with_alpha(LCD_FG, 0.75)),
                ]
                .spacing(0),
                space::horizontal(),
                column![
                    state,
                    text(format!("{:.2} BPM", self.project.bpm)).size(11).font(mono).color(with_alpha(LCD_FG, 0.8)),
                    text(format!("CPU {:>3.0}%", self.cpu * 100.0)).size(10).font(mono).color(with_alpha(LCD_FG, 0.6)),
                ]
                .spacing(1)
                .align_x(Alignment::End),
            ]
            .align_y(Alignment::Center),
        )
        .padding([2, 10])
        .width(HEADER_W)
        .height(RULER_H)
        .style(lcd)
        .into()
    }

    // ------------------------------------------------------------------ arrangement

    fn arrangement(&self) -> El<'_> {
        let ruler = canvas::Canvas::new(timeline::Ruler { app: self }).width(Fill).height(RULER_H);
        let headers = self.project.tracks.iter().enumerate().fold(column![], |c, (i, t)| c.push(self.track_header(i, t)));
        let total_h = self.project.tracks.len() as f32 * TRACK_H + 220.0;
        let lanes = canvas::Canvas::new(timeline::Timeline { app: self }).width(Fill).height(total_h);
        let body = scrollable(row![container(headers).width(HEADER_W).style(panel), lanes]).height(Fill);
        column![row![self.time_display(), ruler], body].height(Fill).into()
    }

    /// Acid Pro-style track header: number badge, name, FX/instrument buttons,
    /// M/S/arm, volume and pan faders and a horizontal meter.
    fn track_header<'a>(&'a self, index: usize, t: &'a Track) -> El<'a> {
        let selected = self.sel_track == Some(t.id);
        let id = t.id;
        let color = rgb(t.color);
        let mini = |label: &'static str, on: bool, c: Color, msg: Message, tipt: &'static str| -> El {
            tip(button(text(label).size(11)).padding([2, 7]).style(btn(on, c)).on_press(msg), tipt)
        };
        let m = self.meters.get(&t.id).copied().unwrap_or((0.0, 0.0));
        let badge = mouse_area(
            container(text(format!("{}", index + 1)).size(11).color(ON_ACCENT))
                .width(22)
                .height(20)
                .center_x(22)
                .center_y(20)
                .style(colored(color)),
        )
        .on_press(Message::TrackColor(id));
        let kind = match t.kind {
            TrackKind::Audio => "♒",
            TrackKind::Instrument => "♫",
        };
        let fx_count = t.fx.len();
        let mut top = row![
            badge,
            text(kind).size(12).color(color),
            text_input("Track", &t.name).on_input(move |s| Message::TrackRename(id, s)).size(12).padding([1, 4]).style(input),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        if t.kind == TrackKind::Instrument {
            let summary = t.channel.summary();
            let label = if summary.is_empty() { "Inst" } else { "Inst+" };
            let tip_text: El = container(
                text(if summary.is_empty() {
                    "Open the instrument window (Soft Synth Properties / Channel Options)".to_string()
                } else {
                    format!("Open the instrument window — channel options active: {summary}")
                })
                .size(12),
            )
            .padding(6)
            .style(menu_box)
            .into();
            top = top.push(tooltip(
                button(text(label).size(11)).padding([2, 7]).style(btn(t.instrument.is_some(), ACCENT)).on_press(Message::OpenInstrument(id)),
                tip_text,
                tooltip::Position::Bottom,
            ));
        }
        top = top
            .push(tip(
                button(text(if fx_count > 0 { format!("FX {fx_count}") } else { "FX".into() }).size(11))
                    .padding([2, 7])
                    .style(btn(fx_count > 0, ACCENT2))
                    .on_press(Message::OpenFxChain(Some(id), None)),
                "Open the track's plug-in chain window",
            ))
            .push(button(text("▲").size(10)).padding([2, 4]).style(flat).on_press(Message::TrackMove(id, -1)))
            .push(button(text("▼").size(10)).padding([2, 4]).style(flat).on_press(Message::TrackMove(id, 1)))
            .push(tip(button(text("✕").size(12)).padding([2, 5]).style(flat).on_press(Message::RemoveTrack(id)), "Delete track"));
        let vol = row![
            mini("M", t.mute, MUTE, Message::TrackMute(id), "Mute"),
            mini("S", t.solo, SOLO, Message::TrackSolo(id), "Solo"),
            mini("●", t.armed, REC, Message::TrackArm(id), "Arm for recording / live MIDI input"),
            mini("◉", t.monitor, PLAY, Message::TrackMonitor(id), "Input monitoring"),
            text("Vol").size(10).color(DIM),
            slider(-60.0..=6.0, t.volume_db, move |v| Message::TrackVolume(id, v)).step(0.1f32).height(14).style(fader(ACCENT)),
            text(format!("{:+.1} dB", t.volume_db)).size(10).width(50),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        let pan_label = if t.pan.abs() < 0.005 {
            "Center".to_string()
        } else if t.pan < 0.0 {
            format!("{:.0}% L", -t.pan * 100.0)
        } else {
            format!("{:.0}% R", t.pan * 100.0)
        };
        let pan = row![
            text("Pan").size(10).color(DIM).width(22),
            slider(-1.0..=1.0, t.pan, move |v| Message::TrackPan(id, v)).step(0.01f32).width(110).height(14).style(fader(ACCENT2)),
            text(pan_label).size(10).width(50),
            widgets::meter(m.0, m.1, false, Length::Fill, 9),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        let content = row![
            container(Space::new().width(4).height(Fill)).style(colored(color)),
            column![top, vol, pan].spacing(3).padding([4, 6]).width(Fill),
        ];
        mouse_area(container(content).height(TRACK_H).width(HEADER_W).style(track_header(selected)))
            .on_press(Message::SelectTrack(id))
            .into()
    }

    /// Acid-style transport bar under the track list, with tempo/sig/snap on the right.
    fn transport_bar(&self) -> El<'_> {
        let playing = self.engine.as_ref().is_some_and(|e| e.playing());
        let tr = |label: &'static str, msg: Message, on: bool, c: Color, tipt: &'static str| -> El {
            tip(button(text(label).size(17)).padding([5, 11]).style(btn(on, c)).on_press(msg), tipt)
        };
        let transport = row![
            tr("●", Message::Record, self.recording.is_some(), REC, "Record (R): records armed tracks"),
            tr("⟲", Message::ToggleLoop, self.project.loop_on, ACCENT2, "Loop playback (L) — drag in the marker bar to set the region"),
            tr("|▶", Message::PlayFromStart, false, PLAY, "Play from start"),
            tr("▶", Message::TogglePlay, playing, PLAY, "Play / stop (Space)"),
            tr("■", Message::Stop, false, ACCENT, "Stop (twice: return to start)"),
            tr("|◀", Message::Rewind, false, ACCENT, "Go to start (Home)"),
            tr("▶|", Message::ToEnd, false, ACCENT, "Go to end (End)"),
            tr("♩", Message::ToggleMetronome, self.project.metronome, ACCENT, "Metronome (M)"),
        ]
        .spacing(4);
        let mono = Font::MONOSPACE;
        const SIGS: [u32; 7] = [2, 3, 4, 5, 6, 7, 9];
        let tempo = container(
            row![
                text("Tempo").size(10).color(with_alpha(LCD_FG, 0.7)),
                text_input("BPM", &self.bpm_text)
                    .on_input(Message::BpmText)
                    .on_submit(Message::BpmSubmit)
                    .size(14)
                    .font(mono)
                    .width(70)
                    .padding(1)
                    .style(lcd_input),
                column![
                    button(text("▲").size(7)).padding([0, 3]).style(flat).on_press(Message::BpmNudge(1.0)),
                    button(text("▼").size(7)).padding([0, 3]).style(flat).on_press(Message::BpmNudge(-1.0)),
                ],
                text("Time sig.").size(10).color(with_alpha(LCD_FG, 0.7)),
                pick_list(&SIGS[..], Some(self.project.sig_num), Message::SigNum).text_size(11).padding([1, 4]),
                text(format!("/{}", self.project.sig_den)).size(12).color(LCD_FG),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([1, 8])
        .style(lcd);
        let right = row![
            tempo,
            pick_list(&Snap::ALL[..], Some(self.snap), Message::SetSnap).text_size(11).padding([2, 6]),
            tip(tb("−", Message::Zoom(0.8, self.scroll_beats)), "Zoom out (Ctrl+Wheel)"),
            tip(tb("+", Message::Zoom(1.25, self.scroll_beats)), "Zoom in (Ctrl+Wheel)"),
            text("+ Track").size(10).color(DIM),
            tip(tb("Audio", Message::AddTrack(TrackKind::Audio)), self.sc_tip("Add an audio track", Cmd::AddAudioTrack)),
            tip(tb("MIDI", Message::AddTrack(TrackKind::Instrument)), "Add an instrument (MIDI) track"),
            space::horizontal(),
            text("MASTER").size(9).color(DIM),
            widgets::meter(self.master_meter.0, self.master_meter.1, false, 160, 12),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        container(row![container(transport).width(HEADER_W).padding([0, 4]), right].align_y(Alignment::Center))
            .padding([4, 4])
            .style(panel2)
            .width(Fill)
            .into()
    }

    // ------------------------------------------------------------------ dock

    fn dock_tabs(&self) -> El<'_> {
        let tabs = Dock::ALL.iter().fold(row![].spacing(2), |r, d| {
            let on = self.dock == *d && self.dock_visible;
            r.push(button(text(d.label()).size(13)).padding([6, 14]).style(tab(on)).on_press(Message::Dock(*d)))
        });
        container(
            row![
                tabs,
                space::horizontal(),
                tip(tb(if self.dock_visible { "▾" } else { "▴" }, Message::ToggleDock), "Show / hide the window docking area"),
            ]
            .align_y(Alignment::End),
        )
        .padding(Padding { top: 4.0, left: 6.0, right: 6.0, bottom: 0.0 })
        .style(panel2)
        .width(Fill)
        .into()
    }

    fn dock_view(&self) -> El<'_> {
        let content: El = match self.dock {
            Dock::Mixer => self.mixer_view(),
            Dock::ChannelRack => self.channel_rack_view(),
            Dock::PianoRoll => self.piano_roll_view(),
            Dock::AudioEditor => self.audio_editor_view(),
            Dock::Explorer => self.explorer_view(),
            Dock::Samples => self.samples_view(),
            Dock::Export => self.export_view(),
            Dock::Plugins => self.plugin_browser_view(),
        };
        column![self.dock_tabs(), container(content).height(DOCK_H).width(Fill).style(panel)].into()
    }

    fn statusbar(&self) -> El<'_> {
        let info = match &self.engine {
            Some(e) => format!(
                "{} Hz | {} | in: {} | xruns {}",
                e.sample_rate,
                e.output_name,
                if e.input_name.is_empty() { "none" } else { &e.input_name },
                e.shared.xruns.load(std::sync::atomic::Ordering::Relaxed)
            ),
            None => "Audio engine offline".into(),
        };
        let discord: El = {
            use crate::discord::Status;
            // Fully automatic: only a discreet indicator while it is live.
            let (label, color) = match &self.presence {
                Some(p) if p.status() == Status::Connected => ("Discord ●".to_string(), SOLO),
                _ => (String::new(), DIM),
            };
            if label.is_empty() {
                Space::new().into()
            } else {
                button(text(label).size(11).color(color)).padding([0, 4]).style(flat).on_press(Message::OpenSettings).into()
            }
        };
        container(
            row![
                text(self.status.clone()).size(12),
                space::horizontal(),
                discord,
                text("IN").size(10).color(DIM),
                widgets::meter(self.input_meter, self.input_meter, false, 80, 8),
                text(info).size(11).color(DIM),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([3, 8])
        .style(panel2)
        .width(Fill)
        .into()
    }

    fn settings_view<'a>(&'a self, s: &'a Settings) -> El<'a> {
        let on_keys = self.shortcut_editor.is_some();
        let tabs = row![
            text("Settings").size(18),
            Space::new().width(16),
            tbo("Audio & MIDI", Message::OpenShortcuts(false), !on_keys, ACCENT),
            tbo("Keyboard Shortcuts", Message::OpenShortcuts(true), on_keys, ACCENT),
            space::horizontal(),
            tb("Close", Message::CloseSettings),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        let (body, width) = match &self.shortcut_editor {
            Some(ed) => (self.shortcuts_panel(ed), 700),
            None => (self.audio_settings_panel(s), 520),
        };
        container(column![tabs, container(Space::new().height(1).width(Fill)).style(colored(PANEL3)), body].spacing(10))
            .padding(20)
            .width(width)
            .style(menu_box)
            .into()
    }

    fn audio_settings_panel<'a>(&'a self, s: &'a Settings) -> El<'a> {
        let (out, inp) = match &self.engine {
            Some(e) => (Some(e.output_name.clone()), Some(e.input_name.clone())),
            None => (None, None),
        };
        let midi = s.midi_ports.iter().fold(column![].spacing(4), |c, p| {
            let on = self.midi.is_connected(p);
            c.push(
                row![tbo(if on { "Connected" } else { "Connect" }, Message::MidiToggle(p.clone()), on, PLAY), text(p.clone()).size(12)]
                    .spacing(8)
                    .align_y(Alignment::Center),
            )
        });
        let mut inputs = s.inputs.clone();
        inputs.insert(0, String::new());
        let info = self.engine.as_ref().map(|e| {
            format!(
                "Sample rate: {} Hz   Engine block: {} frames   Input rate: {}",
                e.sample_rate,
                crate::engine::MAX_BLOCK,
                if e.input_rate > 0 { format!("{} Hz", e.input_rate) } else { "-".into() }
            )
        });
        let discord_status = match (&self.presence, self.user.discord_presence) {
            (_, false) => "Off".to_string(),
            (Some(p), true) => p.status().describe(),
            (None, true) => "Unavailable in this build".to_string(),
        };
        column![
                text("Audio output").size(12).color(DIM),
                pick_list(s.outputs.clone(), out, Message::SetOutputDevice).width(440).text_size(13),
                text("Audio input (microphone / line in) — empty = none").size(12).color(DIM),
                pick_list(inputs, inp, Message::SetInputDevice).width(440).text_size(13),
                text(info.unwrap_or_default()).size(11).color(DIM),
                text("MIDI inputs").size(12).color(DIM),
                if s.midi_ports.is_empty() { El::from(text("No MIDI input ports found").size(12).color(DIM)) } else { midi.into() },
                text(format!("Plug-in editors: {}", crate::plugin::editor_window::description())).size(11).color(DIM),
                container(Space::new().height(1).width(Fill)).style(colored(PANEL3)),
                row![
                    checkbox(self.user.discord_presence)
                        .label("Show Wavesmith on Discord (name and logo only)")
                        .on_toggle(|_| Message::ToggleDiscord)
                        .text_size(12),
                    space::horizontal(),
                    text(discord_status).size(11).color(DIM),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(8)
            .into()
    }
}

fn modal<'a>(content: El<'a>) -> El<'a> {
    let backdrop = container(Space::new().width(Fill).height(Fill)).style(modal_backdrop).width(Fill).height(Fill);
    stack![mouse_area(backdrop).on_press(Message::Noop), container(content).center(Fill)].into()
}

fn about_view<'a>() -> El<'a> {
    let about = crate::about::get();
    let details = about.details().fold(column![].spacing(3), |c, (k, v)| {
        c.push(row![text(k.as_str()).size(12).color(DIM).width(120), text(v.as_str()).size(12)].spacing(10))
    });
    let mut head = column![wordmark(34.0), text(about.version_line()).size(12).color(ACCENT)].spacing(6);
    if !about.name().eq_ignore_ascii_case("wavesmith") {
        head = head.push(text(about.name()).size(14));
    }
    container(
        column![
            row![app_logo(72.0), head].spacing(16).align_y(Alignment::Center),
            text(about.get("Description").unwrap_or_default()).size(12),
            container(Space::new().height(1).width(Fill)).style(colored(PANEL3)),
            details,
            Space::new().height(4),
            row![space::horizontal(), tb("Close", Message::ShowAbout(false))],
        ]
        .spacing(8),
    )
    .padding(20)
    .width(560)
    .style(menu_box)
    .into()
}

pub fn db_label(g: f32) -> String {
    let db = gain_to_db(g);
    if db <= -60.0 { "-inf".into() } else { format!("{db:+.1}") }
}

impl App {
    /// Tooltip text with the command's current shortcut, e.g. "Save project (Ctrl+S)".
    fn sc_tip(&self, label: &str, cmd: Cmd) -> String {
        match self.keymap.label(cmd) {
            k if k.is_empty() => label.to_string(),
            k => format!("{label} ({k})"),
        }
    }

    fn shortcuts_panel<'a>(&'a self, ed: &'a ShortcutEditor) -> El<'a> {
        use crate::shortcuts::{CATEGORIES, COMMANDS, MOUSE_HINTS, SLOTS};
        let mut list = column![].spacing(2);
        for cat in CATEGORIES {
            list = list.push(Space::new().height(4)).push(text(*cat).size(13).color(ACCENT));
            for info in COMMANDS.iter().filter(|i| i.category == *cat) {
                let mut r = row![text(info.label).size(12).width(220)].spacing(6).align_y(Alignment::Center);
                for slot in 0..SLOTS {
                    let capturing = ed.capture == Some((info.cmd, slot));
                    let label = if capturing {
                        "Press a key...".to_string()
                    } else {
                        self.keymap.get(info.cmd, slot).map(|c| c.to_string()).unwrap_or_else(|| "—".into())
                    };
                    let msg = if capturing { Message::ShortcutCapture(None) } else { Message::ShortcutCapture(Some((info.cmd, slot))) };
                    r = r.push(
                        button(text(label).size(12).width(Fill).align_x(Alignment::Center))
                            .padding([3, 6])
                            .width(130)
                            .style(btn(capturing, ACCENT3))
                            .on_press(msg),
                    );
                    let has = self.keymap.get(info.cmd, slot).is_some();
                    r = r.push(
                        button(text("×").size(12))
                            .padding([3, 6])
                            .style(flat)
                            .on_press_maybe(has.then_some(Message::ShortcutClear(info.cmd, slot))),
                    );
                }
                if !self.keymap.is_default(info.cmd) {
                    r = r.push(tip(tb("Reset", Message::ShortcutReset(info.cmd)), "Restore the default keys"));
                }
                list = list.push(r);
            }
        }
        list = list.push(Space::new().height(6)).push(text("Mouse").size(13).color(ACCENT));
        for (k, v) in MOUSE_HINTS {
            list = list.push(row![text(*k).size(12).color(DIM).width(220), text(*v).size(12)].spacing(6));
        }
        column![
            text("Click a key slot, then press the new key combination. A key already in use moves to the new command.")
                .size(11)
                .color(DIM),
            scrollable(container(list).padding(Padding { top: 0.0, right: 14.0, bottom: 0.0, left: 0.0 })).height(440),
            row![tb("Reset All", Message::ShortcutResetAll), space::horizontal(), text(ed.notice.clone()).size(12).color(ACCENT3)]
                .align_y(Alignment::Center),
        ]
        .spacing(8)
        .into()
    }
}
