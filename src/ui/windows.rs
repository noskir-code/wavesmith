//! Dedicated floating windows: track/master plug-in chains (Acid's "Track FX"
//! window) and instrument properties (Acid's "Soft Synth Properties").

use iced::mouse::{self, Button, Cursor};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Stroke, Text};
use iced::widget::{Space, button, canvas::Canvas, column, container, pick_list, row, scrollable, space, stack, text, text_input};
use iced::{Alignment, Color, Fill, Pixels, Point, Rectangle, Renderer, Size, Theme};

use super::cascade::{Anchor, Cascade};
use super::knob::knob;
use crate::midifx::{ARP_MODES, ARP_RATES, CHORDS, ChannelOptions, VELOCITY_CURVES};
use super::style::*;
use super::{El, tb, tbo, tip};
use crate::app::*;
use crate::device::DeviceControl;
use crate::model::{DeviceSlot, DeviceSpec, Id, TrackKind};

impl App {
    pub fn tool_window_view(&self, window: iced::window::Id, kind: ToolWindow) -> El<'_> {
        let content = match kind {
            ToolWindow::FxChain { track, selected } => self.fx_chain_window(window, track, selected),
            ToolWindow::Instrument { track } => self.instrument_window(window, track),
        };
        let base: El = container(content).style(bg).width(Fill).height(Fill).into();
        match &self.popup {
            Some(m) if m.window == window => match self.popup_view(m) {
                Some(menu) => stack![base, menu].into(),
                None => base,
            },
            _ => base,
        }
    }

    fn window_header<'a>(&'a self, title: String, subtitle: String, color: Color) -> El<'a> {
        column![
            container(
                row![
                    container(Space::new().width(6).height(30)).style(colored(color)),
                    column![text(title).size(15).color(TEXT), text(subtitle).size(10).color(DIM)].spacing(0),
                    space::horizontal(),
                    super::app_logo(26.0),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding([6, 10])
            .style(panel2)
            .width(Fill),
            super::brand_rule(),
        ]
        .into()
    }

    /// Knob grid for every parameter of a device (with text filter).
    fn param_knobs<'a>(&'a self, r: DevRef, ctrl: &dyn DeviceControl, color: Color) -> El<'a> {
        let count = ctrl.param_count();
        let filter = self.param_filter.to_lowercase();
        let per_row = 8;
        let mut grid = column![].spacing(10);
        let mut line = row![].spacing(6);
        let mut in_line = 0;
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
            line = line.push(knob(info.name, ctrl.param_display(i), ctrl.get_param(i), info.default, color, move |v| Message::Param(r, i, v)));
            in_line += 1;
            if in_line == per_row {
                grid = grid.push(line);
                line = row![].spacing(6);
                in_line = 0;
            }
        }
        if in_line > 0 {
            grid = grid.push(line);
        }
        if count == 0 {
            grid = grid.push(text("This plug-in exposes no parameters — use its own editor.").size(12).color(DIM));
        }
        let filter_row = row![
            text(format!("{count} parameters · drag knobs vertically (Shift = fine), double-click resets")).size(10).color(DIM),
            space::horizontal(),
            text_input("Filter parameters...", &self.param_filter).on_input(Message::ParamFilter).size(11).padding([2, 6]).width(200).style(input),
        ]
        .align_y(Alignment::Center);
        column![filter_row, scrollable(container(grid).padding([6, 2])).height(Fill)].spacing(6).into()
    }

    fn device_toolbar<'a>(&'a self, r: DevRef, slot: &'a DeviceSlot, ctrl: &dyn DeviceControl, movable: bool) -> El<'a> {
        let mut bar = row![
            text(ctrl.name()).size(14).color(ACCENT),
            text(format!("[{}]", ctrl.format())).size(11).color(DIM),
            space::horizontal(),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        if matches!(&slot.spec, DeviceSpec::Builtin { id } if id == "sampler") {
            let name = slot
                .sample_path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "no sample loaded".into());
            bar = bar.push(text(name).size(11).color(DIM)).push(tb("Load Sample...", Message::LoadSample(r)));
        }
        if ctrl.has_editor() {
            bar = bar.push(if ctrl.editor_open() {
                El::from(tbo("Close Editor", Message::CloseEditor(r), true, ACCENT2))
            } else {
                tip(tbo("Plug-in Editor...", Message::OpenEditor(r), false, ACCENT2), "Open the plug-in's own interface")
            });
        }
        if movable {
            bar = bar
                .push(tip(tb("◀", Message::MoveDevice(r, -1)), "Move earlier in the chain"))
                .push(tip(tb("▶", Message::MoveDevice(r, 1)), "Move later in the chain"));
        }
        bar = bar
            .push(tbo(if ctrl.bypassed() { "Bypassed" } else { "Active" }, Message::BypassDevice(r), !ctrl.bypassed(), PLAY))
            .push(tbo("Remove", Message::RemoveDevice(r), false, REC));
        container(bar).padding([6, 10]).style(panel).width(Fill).into()
    }

    /// Preset bar for built-in devices: picker, previous/next, init, save, delete.
    fn preset_bar<'a>(&'a self, window: iced::window::Id, r: DevRef, slot: &'a DeviceSlot) -> El<'a> {
        let DeviceSpec::Builtin { id } = &slot.spec else { return Space::new().into() };
        let user = self.user_presets.get(id).map(|v| v.as_slice()).unwrap_or(&[]);
        let list = crate::presets::choices(id, user);
        let selected = slot.preset.as_ref().and_then(|cur| list.iter().find(|c| &c.to_string() == cur).cloned());
        let is_user = selected.as_ref().is_some_and(|c| c.user);
        let menu_open = self.popup.as_ref().is_some_and(|m| m.window == window && m.kind == PopupKind::Presets(r));
        let factory_count = crate::presets::factory(id).len();
        let mut bar = row![
            text("Preset").size(11).color(DIM),
            tip(tb("◀", Message::PresetStep(r, -1)), "Previous preset"),
            button(
                row![
                    text(slot.preset.clone().unwrap_or_else(|| "Choose a preset...".into())).size(12),
                    space::horizontal(),
                    text("▾").size(11).color(DIM),
                ]
                .align_y(Alignment::Center),
            )
            .padding([4, 10])
            .width(300)
            .style(menu_item(menu_open))
            .on_press(Message::OpenPopup(window, PopupKind::Presets(r))),
            tip(tb("▶", Message::PresetStep(r, 1)), "Next preset"),
            tip(tb("Init", Message::PresetInit(r)), "Reset every parameter to its default"),
            text(format!("{factory_count} factory · {} user", user.len())).size(10).color(DIM),
            space::horizontal(),
            text_input("New preset name", &self.preset_name_text)
                .on_input(Message::PresetNameText)
                .on_submit(Message::SavePreset(r))
                .size(11)
                .padding([3, 6])
                .width(170)
                .style(input),
            tip(tb("Save", Message::SavePreset(r)), "Save the current settings as a user preset"),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        if is_user {
            bar = bar.push(tip(tbo("Delete", Message::DeletePreset(r), false, REC), "Delete this user preset"));
        }
        container(bar).padding([5, 10]).style(panel2).width(Fill).into()
    }

    /// Cascading popup menu of a tool window (presets, instruments, effects).
    fn popup_view<'a>(&'a self, m: &'a Popup) -> Option<El<'a>> {
        let (top, groups, note, anchor) = match m.kind {
            PopupKind::Presets(r) => {
                let (top, groups, note) = self.preset_cascade(r)?;
                (top, groups, note, Anchor::Left(80.0, 152.0))
            }
            PopupKind::Instruments(target) => (vec![], self.instrument_groups(target), None, Anchor::Left(10.0, 88.0)),
            PopupKind::Effects(track) => (vec![], self.effect_groups(track), None, Anchor::Right(10.0, 90.0)),
        };
        let note = note.or_else(|| {
            (self.plugins.is_empty() && !matches!(m.kind, PopupKind::Presets(_)))
                .then(|| "No VST plug-ins scanned — Options → Rescan Plug-ins".to_string())
        });
        Some(
            Cascade {
                top,
                groups,
                footer: vec![],
                note,
                open: m.category.clone(),
                on_hover: Message::PopupCategory,
                close: Message::ClosePopup,
                anchor,
            }
            .view(),
        )
    }

    /// FL-style channel settings: note processing, velocity, arpeggiator.
    fn channel_options_view<'a>(&'a self, track: Id, o: ChannelOptions, color: Color) -> El<'a> {
        let edit = move |f: fn(&mut ChannelOptions, f32), v: f32| {
            let mut n = o;
            f(&mut n, v);
            Message::ChannelOpt(track, n)
        };
        let section = |title: &'static str, content: El<'a>| -> El<'a> {
            container(column![text(title).size(12).color(TEXT), content].spacing(8))
                .padding(10)
                .style(panel2)
                .into()
        };
        let pick = |opts: Vec<Opt>, cur: u8, f: fn(&mut ChannelOptions, u8)| {
            let sel = opts.iter().find(|x| x.i == cur).cloned();
            pick_list(opts, sel, move |x: Opt| {
                let mut n = o;
                f(&mut n, x.i);
                Message::ChannelOpt(track, n)
            })
            .text_size(12)
            .padding([3, 8])
            .width(140)
        };
        let opts = |list: &[&'static str]| list.iter().enumerate().map(|(i, l)| Opt { i: i as u8, label: l }).collect::<Vec<_>>();

        let note = section(
            "Note",
            column![
                row![
                    knob("Transpose".into(), format!("{:+} st", o.transpose), (o.transpose as f32 + 24.0) / 48.0, 0.5, color, move |v| edit(
                        |n, v| n.transpose = (v * 48.0 - 24.0).round() as i8,
                        v
                    )),
                    knob("Key Low".into(), note_name(o.key_low), o.key_low as f32 / 127.0, 0.0, color, move |v| edit(
                        |n, v| n.key_low = ((v * 127.0).round() as u8).min(n.key_high),
                        v
                    )),
                    knob("Key High".into(), note_name(o.key_high), o.key_high as f32 / 127.0, 1.0, color, move |v| edit(
                        |n, v| n.key_high = ((v * 127.0).round() as u8).max(n.key_low),
                        v
                    )),
                ]
                .spacing(4),
                row![text("Chord").size(11).color(DIM).width(60), pick(opts(&CHORDS.iter().map(|c| c.0).collect::<Vec<_>>()), o.chord, |n, i| n.chord = i)]
                    .align_y(Alignment::Center),
                row![
                    text("Mono").size(11).color(DIM).width(60),
                    tbo(if o.mono { "On" } else { "Off" }, { let mut n = o; n.mono = !o.mono; Message::ChannelOpt(track, n) }, o.mono, ACCENT2),
                    text("last note priority").size(10).color(DIM),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .spacing(8)
            .into(),
        );
        let velocity = section(
            "Velocity",
            column![
                row![text("Curve").size(11).color(DIM).width(60), pick(opts(VELOCITY_CURVES), o.vel_curve, |n, i| n.vel_curve = i)]
                    .align_y(Alignment::Center),
                row![
                    knob("Fixed".into(), o.vel_fixed.to_string(), (o.vel_fixed as f32 - 1.0) / 126.0, 99.0 / 126.0, color, move |v| edit(
                        |n, v| n.vel_fixed = (1.0 + v * 126.0).round() as u8,
                        v
                    )),
                    knob("Humanize".into(), format!("{} %", o.humanize), o.humanize as f32 / 100.0, 0.0, color, move |v| edit(
                        |n, v| n.humanize = (v * 100.0).round() as u8,
                        v
                    )),
                ]
                .spacing(4),
            ]
            .spacing(8)
            .into(),
        );
        let rates: Vec<&'static str> = ARP_RATES.iter().map(|r| r.0).collect();
        let arp = section(
            "Arpeggiator",
            column![
                row![text("Mode").size(11).color(DIM).width(60), pick(opts(ARP_MODES), o.arp, |n, i| n.arp = i)].align_y(Alignment::Center),
                row![text("Rate").size(11).color(DIM).width(60), pick(opts(&rates), o.arp_rate, |n, i| n.arp_rate = i)].align_y(Alignment::Center),
                row![
                    text("Octaves").size(11).color(DIM).width(60),
                    pick(opts(&["1", "2", "3", "4"]), o.arp_octaves.clamp(1, 4) - 1, |n, i| n.arp_octaves = i + 1)
                ]
                .align_y(Alignment::Center),
                row![
                    knob("Gate".into(), format!("{} %", o.arp_gate), (o.arp_gate as f32 - 5.0) / 95.0, 45.0 / 95.0, color, move |v| edit(
                        |n, v| n.arp_gate = (5.0 + v * 95.0).round() as u8,
                        v
                    )),
                    knob("Swing".into(), format!("{} %", o.arp_swing), o.arp_swing as f32 / 100.0, 0.0, color, move |v| edit(
                        |n, v| n.arp_swing = (v * 100.0).round() as u8,
                        v
                    )),
                ]
                .spacing(4),
            ]
            .spacing(8)
            .into(),
        );
        let reset = {
            let n = ChannelOptions::default();
            tbo("Reset", Message::ChannelOpt(track, n), false, ACCENT)
        };
        column![
            container(
                row![
                    text("Channel options are applied to incoming notes before the instrument — they work with built-in and VST instruments.")
                        .size(10)
                        .color(DIM),
                    space::horizontal(),
                    reset,
                ]
                .align_y(Alignment::Center),
            )
            .padding([6, 10]),
            scrollable(row![note, velocity, arp].spacing(10).padding([0, 10])).height(Fill),
        ]
        .spacing(4)
        .height(Fill)
        .into()
    }

    // ------------------------------------------------------------------ FX chain

    fn fx_chain_window(&self, window: iced::window::Id, track: Option<Id>, selected: Option<Id>) -> El<'_> {
        let (title, color, fx): (String, Color, &[DeviceSlot]) = match track {
            Some(t) => match self.project.track(t) {
                Some(tr) => (format!("Track FX — {}", tr.name), rgb(tr.color), &tr.fx),
                None => return text("This track no longer exists.").size(13).color(DIM).into(),
            },
            None => ("Master FX — Master Bus".into(), ACCENT, &self.project.master.fx),
        };
        let header = self.window_header(title, "Plug-in chain: audio flows from left to right".into(), color);

        // Acid-style chain strip: [Track] → [Plug-in] → ... → [Out]
        let node = |label: &str| -> El {
            container(text(label.to_string()).size(11).color(DIM)).padding([4, 10]).style(panel2).into()
        };
        let arrow = || text("→").size(14).color(DIM);
        let mut chain = row![node(if track.is_some() { "Track In" } else { "Mix" })].spacing(6).align_y(Alignment::Center);
        let sel = selected.filter(|s| fx.iter().any(|f| f.id == *s)).or_else(|| fx.first().map(|f| f.id));
        for s in fx {
            let r = DevRef { track, slot: s.id };
            let bypassed = s.control.as_ref().is_some_and(|c| c.bypassed());
            let is_sel = sel == Some(s.id);
            chain = chain.push(arrow()).push(
                row![
                    button(text(s.name.clone()).size(12).color(if bypassed && !is_sel { DIM } else { TEXT_ON(is_sel) }))
                        .padding([4, 10])
                        .style(btn(is_sel, ACCENT))
                        .on_press(Message::FxSelect(window, s.id)),
                    tip(
                        button(text("⏻").size(10)).padding([4, 5]).style(btn(!bypassed, PLAY)).on_press(Message::BypassDevice(r)),
                        "Bypass on/off"
                    ),
                ]
                .spacing(1),
            );
        }
        chain = chain.push(arrow()).push(node("Out"));
        let add_open = self.popup.as_ref().is_some_and(|m| m.window == window && m.kind == PopupKind::Effects(track));
        let add = button(row![text("+ Add Plug-in").size(12), space::horizontal(), text("▾").size(11).color(DIM)].align_y(Alignment::Center))
            .padding([4, 10])
            .width(220)
            .style(menu_item(add_open))
            .on_press(Message::OpenPopup(window, PopupKind::Effects(track)));
        let strip = container(
            row![
                scrollable(chain).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(4).scroller_width(4))).width(Fill),
                add,
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([8, 10])
        .style(panel)
        .width(Fill);

        let body: El = match sel.and_then(|id| fx.iter().find(|f| f.id == id)) {
            Some(slot) => match slot.control.clone() {
                Some(ctrl) => {
                    let r = DevRef { track, slot: slot.id };
                    column![
                        self.device_toolbar(r, slot, ctrl.as_ref(), true),
                        self.preset_bar(window, r, slot),
                        container(self.param_knobs(r, ctrl.as_ref(), color)).padding([6, 10])
                    ]
                    .spacing(0)
                    .into()
                }
                None => text("Plug-in not loaded").size(12).color(DIM).into(),
            },
            None => container(
                column![
                    text("This chain is empty.").size(14),
                    text("Use '+ Add Plug-in' to insert built-in effects or VST2/VST3 plug-ins.").size(12).color(DIM),
                ]
                .spacing(6),
            )
            .padding(24)
            .into(),
        };
        column![header, strip, body].into()
    }

    // ------------------------------------------------------------------ instrument

    fn instrument_window(&self, window: iced::window::Id, track: Id) -> El<'_> {
        let Some(t) = self.project.track(track) else {
            return text("This track no longer exists.").size(13).color(DIM).into();
        };
        let color = rgb(t.color);
        let subtitle = match &t.instrument {
            Some(s) => format!("Soft synth properties — {}", s.name),
            None => "No instrument loaded".into(),
        };
        let header = self.window_header(format!("Instrument — {}", t.name), subtitle, color);
        let replace_open =
            self.popup.as_ref().is_some_and(|m| m.window == window && m.kind == PopupKind::Instruments(InstTarget::Replace(track)));
        let replace = button(
            row![
                text(if t.instrument.is_some() { "Replace instrument..." } else { "Choose instrument..." }).size(12),
                space::horizontal(),
                text("▾").size(11).color(DIM),
            ]
            .align_y(Alignment::Center),
        )
        .padding([4, 10])
        .width(240)
        .style(menu_item(replace_open))
        .on_press(Message::OpenPopup(window, PopupKind::Instruments(InstTarget::Replace(track))));
        let channel_tab = self.channel_tab.contains(&window);
        let summary = t.channel.summary();
        let fx_label = if t.fx.is_empty() { "Track FX...".to_string() } else { format!("Track FX ({})...", t.fx.len()) };
        let top = container(
            row![
                replace,
                tip(tb(fx_label, Message::OpenFxChain(Some(track), None)), "Open the track's plug-in chain window"),
                space::horizontal(),
                button(text("Instrument").size(12)).padding([4, 12]).style(tab(!channel_tab)).on_press(Message::InstrumentTab(window, false)),
                button(text(if summary.is_empty() { "Channel Options".to_string() } else { format!("Channel Options · {summary}") }).size(12))
                    .padding([4, 12])
                    .style(tab(channel_tab))
                    .on_press(Message::InstrumentTab(window, true)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([8, 10])
        .style(panel)
        .width(Fill);
        let body: El = if channel_tab {
            self.channel_options_view(track, t.channel, color)
        } else {
            match &t.instrument {
            Some(slot) => match slot.control.clone() {
                Some(ctrl) => {
                    let r = DevRef { track: Some(track), slot: slot.id };
                    column![
                        self.device_toolbar(r, slot, ctrl.as_ref(), false),
                        self.preset_bar(window, r, slot),
                        container(self.param_knobs(r, ctrl.as_ref(), color)).padding([6, 10]).height(Fill)
                    ]
                    .into()
                }
                None => text("Instrument not loaded").size(12).color(DIM).into(),
            },
            None => container(text("Pick an instrument above (built-in or VST2/VST3).").size(13).color(DIM)).padding(24).height(Fill).into(),
        }
        };
        let keys: El = if t.kind == TrackKind::Instrument {
            container(Canvas::new(Keyboard { track, color }).width(Fill).height(90)).padding([6, 10]).style(panel2).into()
        } else {
            Space::new().into()
        };
        column![header, top, body, keys].into()
    }
}

/// Labelled option for pick lists.
#[derive(Clone, Debug, PartialEq)]
struct Opt {
    i: u8,
    label: &'static str,
}

impl std::fmt::Display for Opt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label)
    }
}

fn note_name(n: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[(n % 12) as usize], n as i32 / 12 - 1)
}

#[allow(non_snake_case)]
fn TEXT_ON(selected: bool) -> Color {
    if selected { ON_ACCENT } else { TEXT }
}

// ---------------------------------------------------------------------------
// On-screen keyboard (3 octaves from C3)
// ---------------------------------------------------------------------------

const LOW: u8 = 48;
const OCTAVES: u8 = 4;

struct Keyboard {
    track: Id,
    color: Color,
}

#[derive(Default)]
struct KbState {
    held: Option<u8>,
}

fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

impl Keyboard {
    fn white_count() -> usize {
        OCTAVES as usize * 7 + 1
    }
    /// Key under a point (black keys take priority).
    fn key_at(&self, p: Point, b: Rectangle) -> Option<u8> {
        let ww = b.width / Self::white_count() as f32;
        let high = LOW + OCTAVES * 12;
        if p.y < b.height * 0.6 {
            for k in LOW..=high {
                if is_black(k) {
                    let x = self.key_x(k, ww);
                    if p.x >= x && p.x <= x + ww * 0.6 {
                        return Some(k);
                    }
                }
            }
        }
        let wi = (p.x / ww).floor() as usize;
        (LOW..=high).filter(|k| !is_black(*k)).nth(wi)
    }
    fn key_x(&self, k: u8, ww: f32) -> f32 {
        let whites_before = (LOW..k).filter(|x| !is_black(*x)).count() as f32;
        if is_black(k) { whites_before * ww - ww * 0.3 } else { whites_before * ww }
    }
}

impl canvas::Program<Message> for Keyboard {
    type State = KbState;

    fn update(&self, state: &mut KbState, event: &Event, bounds: Rectangle, cursor: Cursor) -> Option<Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let k = self.key_at(p, bounds)?;
                state.held = Some(k);
                Some(Action::publish(Message::KeyNote(self.track, k, true)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let held = state.held?;
                let p = cursor.position_in(bounds)?;
                let k = self.key_at(p, bounds)?;
                if k != held {
                    state.held = Some(k);
                    return Some(Action::publish(Message::KeyGlide(self.track, held, k)));
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => {
                let k = state.held.take()?;
                Some(Action::publish(Message::KeyNote(self.track, k, false)))
            }
            _ => None,
        }
    }

    fn draw(&self, state: &KbState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let ww = bounds.width / Self::white_count() as f32;
        let high = LOW + OCTAVES * 12;
        for k in (LOW..=high).filter(|k| !is_black(*k)) {
            let x = self.key_x(k, ww);
            let held = state.held == Some(k);
            f.fill_rectangle(Point::new(x, 0.0), Size::new(ww - 1.0, bounds.height), if held { self.color } else { Color::from_rgb8(0xee, 0xef, 0xf1) });
            f.stroke_rectangle(Point::new(x, 0.0), Size::new(ww - 1.0, bounds.height), Stroke::default().with_color(Color::from_rgb8(0x55, 0x55, 0x55)));
            if k % 12 == 0 {
                f.fill_text(Text {
                    content: format!("C{}", k as i32 / 12 - 1),
                    position: Point::new(x + 3.0, bounds.height - 14.0),
                    color: Color::from_rgb8(0x50, 0x50, 0x50),
                    size: Pixels(10.0),
                    ..Text::default()
                });
            }
        }
        for k in (LOW..=high).filter(|k| is_black(*k)) {
            let x = self.key_x(k, ww);
            let held = state.held == Some(k);
            f.fill_rectangle(Point::new(x, 0.0), Size::new(ww * 0.6, bounds.height * 0.6), if held { self.color } else { Color::from_rgb8(0x1a, 0x1b, 0x1e) });
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _: &KbState, bounds: Rectangle, cursor: Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}
