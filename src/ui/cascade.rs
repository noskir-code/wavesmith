//! Cascading menu with category submenus (FL Studio / Acid Pro style).
//! Used for presets, instrument choice, effect insertion and the Insert menu.

use iced::widget::{Space, button, column, container, mouse_area, row, scrollable, space, stack, text};
use iced::{Alignment, Fill, Padding};

use super::El;
use super::style::*;
use crate::app::*;
use crate::model::Id;
use crate::plugin::PluginFormat;

#[derive(Clone)]
pub struct Entry {
    pub label: String,
    pub detail: String,
    pub checked: bool,
    pub msg: Message,
}

impl Entry {
    pub fn new(label: impl Into<String>, detail: impl Into<String>, msg: Message) -> Self {
        Self { label: label.into(), detail: detail.into(), checked: false, msg }
    }
}

pub struct Group {
    pub label: String,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Copy)]
pub enum Anchor {
    /// Menu's top-left corner at (x, y) of the window.
    Left(f32, f32),
    /// Menu's top-right corner at `x` from the right edge, `y` from the top.
    Right(f32, f32),
}

pub struct Cascade {
    pub top: Vec<Entry>,
    pub groups: Vec<Group>,
    pub footer: Vec<Entry>,
    pub note: Option<String>,
    pub open: Option<String>,
    pub on_hover: fn(String) -> Message,
    pub close: Message,
    pub anchor: Anchor,
}

fn item_style(on: bool) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |t, st| if on { menu_item(true)(t, st) } else { flat(t, st) }
}

fn entry_button<'a>(e: Entry) -> El<'a> {
    button(
        row![
            text(if e.checked { "✓" } else { "" }).size(11).color(ACCENT3).width(14),
            text(e.label).size(12),
            space::horizontal(),
            text(e.detail).size(10).color(DIM),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([4, 10])
    .width(Fill)
    .style(item_style(e.checked))
    .on_press(e.msg)
    .into()
}

fn separator<'a>() -> El<'a> {
    container(Space::new().height(1).width(Fill)).style(colored(PANEL3)).padding([2, 0]).into()
}

impl Cascade {
    pub fn view<'a>(self) -> El<'a> {
        let mut left = column![].spacing(1);
        let has_top = !self.top.is_empty();
        for e in self.top {
            left = left.push(entry_button(e));
        }
        if has_top {
            left = left.push(separator());
        }
        let mut submenu: Option<Vec<Entry>> = None;
        for g in self.groups {
            let open = self.open.as_deref() == Some(g.label.as_str());
            let has_current = g.entries.iter().any(|e| e.checked);
            let label = row![
                text(if has_current { "●" } else { " " }).size(9).color(ACCENT3).width(10),
                text(g.label.clone()).size(12),
                space::horizontal(),
                text(g.entries.len().to_string()).size(10).color(DIM),
                text("▸").size(11).color(if open { TEXT } else { DIM }),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Fill);
            let hover = (self.on_hover)(g.label.clone());
            left = left.push(
                mouse_area(button(label).padding([4, 10]).width(Fill).style(item_style(open)).on_press(hover.clone())).on_enter(hover),
            );
            if open {
                submenu = Some(g.entries);
            }
        }
        if let Some(n) = self.note {
            left = left.push(container(text(n).size(10).color(DIM)).padding([4, 10]));
        }
        if !self.footer.is_empty() {
            left = left.push(separator());
            for e in self.footer {
                left = left.push(entry_button(e));
            }
        }
        let left = container(scrollable(left).height(iced::Length::Shrink)).padding(4).style(menu_box).width(240).max_height(460);
        let right = submenu.map(|entries| {
            let col = entries.into_iter().fold(column![].spacing(1), |c, e| c.push(entry_button(e)));
            container(scrollable(col).height(iced::Length::Shrink)).padding(4).style(menu_box).width(290).max_height(460)
        });
        let backdrop = mouse_area(container(Space::new().width(Fill).height(Fill)).width(Fill).height(Fill)).on_press(self.close);
        let menus: El = match (self.anchor, right) {
            // submenu opens towards the free side
            (Anchor::Left(..), Some(r)) => row![left, r].spacing(2).into(),
            (Anchor::Right(..), Some(r)) => row![r, left].spacing(2).into(),
            (_, None) => left.into(),
        };
        let placed: El = match self.anchor {
            Anchor::Left(x, y) => container(menus).padding(Padding { top: y, left: x, right: 0.0, bottom: 0.0 }).into(),
            Anchor::Right(x, y) => container(menus)
                .padding(Padding { top: y, left: 0.0, right: x, bottom: 0.0 })
                .width(Fill)
                .align_x(iced::alignment::Horizontal::Right)
                .into(),
        };
        stack![backdrop, placed].into()
    }
}

impl App {
    /// Instrument choices grouped by category (built-ins, then VST3 / VST2).
    pub fn instrument_groups(&self, target: InstTarget) -> Vec<Group> {
        let current = match target {
            InstTarget::Replace(t) => self.project.track(t).and_then(|t| t.instrument.as_ref()).map(|s| s.name.clone()),
            InstTarget::NewTrack => None,
        };
        let msg = |c: DeviceChoice| match target {
            InstTarget::NewTrack => Message::AddInstrumentTrack(c),
            InstTarget::Replace(t) => Message::ReplaceInstrument(t, c),
        };
        let mut groups: Vec<Group> = crate::dsp::INSTRUMENT_CATEGORIES
            .iter()
            .map(|cat| Group {
                label: cat.to_string(),
                entries: crate::dsp::BUILTINS
                    .iter()
                    .filter(|b| b.instrument && b.category == *cat)
                    .map(|b| Entry {
                        checked: current.as_deref() == Some(b.name),
                        ..Entry::new(b.name, "Built-in", msg(DeviceChoice::Builtin(b.id)))
                    })
                    .collect(),
            })
            .filter(|g| !g.entries.is_empty())
            .collect();
        groups.extend(self.plugin_groups(true, current.as_deref(), &msg));
        groups
    }

    /// Effects grouped by category, inserting on `track` (None = master).
    pub fn effect_groups(&self, track: Option<Id>) -> Vec<Group> {
        let msg = move |c: DeviceChoice| Message::AddDevice(track, c, false);
        let mut groups: Vec<Group> = crate::dsp::EFFECT_CATEGORIES
            .iter()
            .map(|cat| Group {
                label: cat.to_string(),
                entries: crate::dsp::BUILTINS
                    .iter()
                    .filter(|b| !b.instrument && b.category == *cat)
                    .map(|b| Entry::new(b.name, "Built-in", msg(DeviceChoice::Builtin(b.id))))
                    .collect(),
            })
            .filter(|g| !g.entries.is_empty())
            .collect();
        groups.extend(self.plugin_groups(false, None, &msg));
        groups
    }

    fn plugin_groups(&self, instrument: bool, current: Option<&str>, msg: &dyn Fn(DeviceChoice) -> Message) -> Vec<Group> {
        let kind = if instrument { "Instruments" } else { "Effects" };
        [(PluginFormat::Vst3, "VST3"), (PluginFormat::Vst2, "VST2")]
            .into_iter()
            .filter_map(|(fmt, label)| {
                let mut list: Vec<&crate::plugin::PluginInfo> =
                    self.plugins.iter().filter(|p| p.format == fmt && p.instrument == instrument).collect();
                if list.is_empty() {
                    return None;
                }
                list.sort_by(|a, b| a.vendor.to_lowercase().cmp(&b.vendor.to_lowercase()).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
                Some(Group {
                    label: format!("{label} {kind}"),
                    entries: list
                        .into_iter()
                        .map(|p| Entry {
                            checked: current == Some(p.name.as_str()),
                            ..Entry::new(p.name.clone(), p.vendor.clone(), msg(DeviceChoice::Plugin(Box::new(p.clone()))))
                        })
                        .collect(),
                })
            })
            .collect()
    }

    /// Preset groups of a device: one submenu per category.
    pub fn preset_cascade(&self, r: DevRef) -> Option<(Vec<Entry>, Vec<Group>, Option<String>)> {
        let (id, current) = self.preset_context(&r)?;
        let user = self.user_presets.get(&id).map(|v| v.as_slice()).unwrap_or(&[]);
        let mut groups: Vec<Group> = vec![];
        for c in crate::presets::choices(&id, user) {
            let entry = Entry {
                checked: current.as_deref() == Some(c.to_string().as_str()),
                ..Entry::new(c.name.clone(), "", Message::LoadPreset(r, c.clone()))
            };
            match groups.iter_mut().find(|g| g.label == c.category) {
                Some(g) => g.entries.push(entry),
                None => groups.push(Group { label: c.category.clone(), entries: vec![entry] }),
            }
        }
        let top = vec![Entry::new("Init", "defaults", Message::PresetInit(r))];
        let note = user.is_empty().then(|| "No user presets yet — use Save".to_string());
        Some((top, groups, note))
    }
}
