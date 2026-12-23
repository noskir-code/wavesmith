//! Docked panels: mixer, channel rack, piano roll, audio editor, plug-in
//! parameters, file explorer and plug-in browser.

use iced::widget::{
    Space, button, canvas, column, container, pick_list, row, scrollable, slider, space, text, text_input, vertical_slider,
};
use iced::{Alignment, Color, Fill, Length};

use super::style::*;
use super::{El, db_label, tb, tbo, tip, widgets};
use crate::app::*;
use crate::audio::EditOp;
use crate::dsp::BUILTINS;
use crate::model::{ClipContent, DeviceSlot, Id, TrackKind};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LenChoice {
    pub beats: f64,
    pub label: &'static str,
}

impl std::fmt::Display for LenChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label)
    }
}

const NOTE_LENS: [LenChoice; 7] = [
    LenChoice { beats: 0.125, label: "1/32" },
    LenChoice { beats: 0.25, label: "1/16" },
    LenChoice { beats: 0.5, label: "1/8" },
    LenChoice { beats: 1.0, label: "1/4" },
    LenChoice { beats: 2.0, label: "1/2" },
    LenChoice { beats: 4.0, label: "1 bar" },
    LenChoice { beats: 8.0, label: "2 bars" },
];

const PATTERN_LENS: [LenChoice; 6] = [
    LenChoice { beats: 1.0, label: "1 beat" },
    LenChoice { beats: 2.0, label: "2 beats" },
    LenChoice { beats: 4.0, label: "1 bar" },
    LenChoice { beats: 8.0, label: "2 bars" },
    LenChoice { beats: 16.0, label: "4 bars" },
    LenChoice { beats: 32.0, label: "8 bars" },
];

fn closest(list: &[LenChoice], v: f64) -> Option<LenChoice> {
    list.iter().copied().min_by(|a, b| (a.beats - v).abs().total_cmp(&(b.beats - v).abs()))
}

impl App {
    pub fn fx_choices(&self) -> Vec<DeviceChoice> {
        let mut v: Vec<DeviceChoice> = BUILTINS.iter().filter(|b| !b.instrument).map(|b| DeviceChoice::Builtin(b.id)).collect();
        v.extend(self.plugins.iter().filter(|p| !p.instrument).map(|p| DeviceChoice::Plugin(Box::new(p.clone()))));
        v
    }

    #[allow(dead_code)]
    pub fn instrument_choices(&self) -> Vec<DeviceChoice> {
        let mut v: Vec<DeviceChoice> = BUILTINS.iter().filter(|b| b.instrument).map(|b| DeviceChoice::Builtin(b.id)).collect();
        v.extend(self.plugins.iter().filter(|p| p.instrument).map(|p| DeviceChoice::Plugin(Box::new(p.clone()))));
        v
    }

    // ------------------------------------------------------------------ mixer

    fn fx_slots<'a>(&'a self, track: Option<Id>, fx: &'a [DeviceSlot]) -> El<'a> {
        let mut col = column![
            row![
                text("Insert FX").size(9).color(DIM),
                space::horizontal(),
                button(text("Chain...").size(9)).padding([1, 4]).style(btn(false, ACCENT2)).on_press(Message::OpenFxChain(track, None)),
            ]
            .align_y(Alignment::Center)
        ]
        .spacing(2);
        for s in fx {
            let r = DevRef { track, slot: s.id };
            let bypassed = s.control.as_ref().is_some_and(|c| c.bypassed());
            let selected = self.sel_device == Some(r);
            col = col.push(
                row![
                    button(text(s.name.clone()).size(10).color(if bypassed { DIM } else { TEXT }))
                        .padding([2, 4])
                        .width(Fill)
                        .style(btn(selected, ACCENT2))
                        .on_press(Message::SelectDevice(r)),
                    button(text("on").size(9)).padding([2, 3]).style(btn(!bypassed, PLAY)).on_press(Message::BypassDevice(r)),
                ]
                .spacing(1),
            );
        }
        col = col.push(
            pick_list(self.fx_choices(), None::<DeviceChoice>, move |c| Message::AddDevice(track, c, false))
                .placeholder("+ Insert FX")
                .text_size(10)
                .padding([2, 4])
                .width(Fill),
        );
        scrollable(col).height(66).into()
    }

    #[allow(clippy::too_many_arguments)]
    fn strip<'a>(
        &'a self,
        name: String,
        color: Color,
        selected: bool,
        meter: (f32, f32),
        vol: f32,
        pan: f32,
        on_vol: impl Fn(f32) -> Message + 'a,
        on_pan: impl Fn(f32) -> Message + 'a,
        top: El<'a>,
        fx: El<'a>,
        bottom: El<'a>,
        on_select: Message,
    ) -> El<'a> {
        let header = button(text(name).size(11).color(ON_ACCENT))
            .padding([3, 4])
            .width(Fill)
            .style(move |t, s| btn(true, color)(t, s))
            .on_press(on_select);
        let fader_row = row![
            widgets::meter(meter.0, meter.1, true, 12, 100),
            vertical_slider(-60.0..=6.0, vol, on_vol).step(0.1f32).height(100).width(18),
            column![
                text("+6").size(8).color(DIM),
                space::vertical(),
                text("0").size(8).color(DIM),
                space::vertical(),
                text("-20").size(8).color(DIM),
                space::vertical(),
                text("-60").size(8).color(DIM),
            ]
            .height(100),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        container(
            column![
                header,
                top,
                fx,
                fader_row,
                text(format!("{:+.1} dB  |  {}", vol, db_label(meter.0.max(meter.1)))).size(9).color(DIM),
                slider(-1.0..=1.0, pan, on_pan).step(0.01f32).height(12).style(fader(ACCENT2)),
                bottom,
            ]
            .spacing(3)
            .padding(4),
        )
        .width(118)
        .height(Fill)
        .style(track_header(selected))
        .into()
    }

    pub fn mixer_view(&self) -> El<'_> {
        let mut strips = row![].spacing(3);
        for t in &self.project.tracks {
            let id = t.id;
            let m = self.meters.get(&id).copied().unwrap_or((0.0, 0.0));
            let top: El = match t.kind {
                TrackKind::Instrument => {
                    let label = t.instrument.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| "+ Instrument".into());
                    let msg = match &t.instrument {
                        Some(s) => Message::SelectDevice(DevRef { track: Some(id), slot: s.id }),
                        None => Message::Dock(Dock::Plugins),
                    };
                    button(text(label).size(10).color(ACCENT)).padding([2, 4]).width(Fill).style(btn(false, ACCENT)).on_press(msg).into()
                }
                TrackKind::Audio => text("Audio track").size(10).color(DIM).into(),
            };
            let bottom = row![
                tbo("M", Message::TrackMute(id), t.mute, MUTE),
                tbo("S", Message::TrackSolo(id), t.solo, SOLO),
                tbo("●", Message::TrackArm(id), t.armed, REC),
            ]
            .spacing(2)
            .into();
            strips = strips.push(self.strip(
                t.name.clone(),
                rgb(t.color),
                self.sel_track == Some(id),
                m,
                t.volume_db,
                t.pan,
                move |v| Message::TrackVolume(id, v),
                move |v| Message::TrackPan(id, v),
                top,
                self.fx_slots(Some(id), &t.fx),
                bottom,
                Message::SelectTrack(id),
            ));
        }
        let master = self.strip(
            "MASTER".into(),
            ACCENT,
            false,
            self.master_meter,
            self.project.master.volume_db,
            self.project.master.pan,
            Message::MasterVolume,
            Message::MasterPan,
            text("Master bus").size(10).color(DIM).into(),
            self.fx_slots(None, &self.project.master.fx),
            Space::new().into(),
            Message::Noop,
        );
        row![
            scrollable(strips).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new())).width(Fill),
            container(master).padding([0, 4]),
        ]
        .padding(4)
        .into()
    }

    // ------------------------------------------------------------------ channel rack

    pub fn channel_rack_view(&self) -> El<'_> {
        let Some((track, clip)) = self.selected_clip() else {
            return self.empty_hint("Select a MIDI clip to edit its pattern here (FL-style step sequencer).");
        };
        let ClipContent::Midi(m) = &clip.content else {
            return self.empty_hint("The selected clip is an audio clip — select a MIDI clip to use the step sequencer.");
        };
        let color = rgb(track.color);
        let steps = ((m.pattern_len * 4.0).round() as usize).clamp(1, 128);
        let header = row![
            text(format!("{} — {}", track.name, clip.name)).size(13).color(color),
            space::horizontal(),
            text("Pattern length").size(11).color(DIM),
            pick_list(&PATTERN_LENS[..], closest(&PATTERN_LENS, m.pattern_len), |c| Message::PatternLength(c.beats))
                .text_size(11)
                .padding([2, 6]),
            tb("Piano Roll ▸", Message::Dock(Dock::PianoRoll)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let mut rows = column![].spacing(2);
        for (pitch, name) in self.step_rows() {
            let mut r = row![
                button(text(name).size(11)).padding([3, 6]).width(92).style(btn(false, ACCENT)).on_press(Message::NotePreview(pitch, true)),
            ]
            .spacing(2)
            .align_y(Alignment::Center);
            for s in 0..steps {
                let t = s as f64 * 0.25;
                let on = m.notes.iter().any(|n| n.pitch == pitch && (n.start - t).abs() < 0.01);
                let group = (s / 4) % 2 == 0;
                r = r.push(
                    button(Space::new().width(14).height(16))
                        .padding(2)
                        .style(step(on, group, color))
                        .on_press(Message::StepToggle(pitch, s)),
                );
            }
            rows = rows.push(r);
        }
        column![
            header,
            scrollable(rows).direction(scrollable::Direction::Both {
                vertical: scrollable::Scrollbar::new(),
                horizontal: scrollable::Scrollbar::new()
            })
        ]
        .spacing(6)
        .padding(8)
        .into()
    }

    fn empty_hint<'a>(&'a self, msg: &'a str) -> El<'a> {
        container(text(msg).size(13).color(DIM)).padding(20).into()
    }

    // ------------------------------------------------------------------ piano roll

    pub fn piano_roll_view(&self) -> El<'_> {
        let info: El = match self.selected_clip() {
            Some((t, c)) => match &c.content {
                ClipContent::Midi(m) => row![
                    text(format!("{} — {}  ({} notes)", t.name, c.name, m.notes.len())).size(12).color(rgb(t.color)),
                    space::horizontal(),
                    text("Note length").size(11).color(DIM),
                    pick_list(&NOTE_LENS[..], closest(&NOTE_LENS, self.pr.note_len), |c| Message::DefaultNoteLen(c.beats))
                        .text_size(11)
                        .padding([2, 6]),
                    text("Pattern").size(11).color(DIM),
                    pick_list(&PATTERN_LENS[..], closest(&PATTERN_LENS, m.pattern_len), |c| Message::PatternLength(c.beats))
                        .text_size(11)
                        .padding([2, 6]),
                    tip(tb("Quantize", Message::Quantize), "Quantize note starts to the snap grid"),
                    tb("−", Message::PrZoom(0.8)),
                    tb("+", Message::PrZoom(1.25)),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .into(),
                _ => text("Audio clip selected").size(12).color(DIM).into(),
            },
            None => text("No clip selected").size(12).color(DIM).into(),
        };
        column![
            container(info).padding([4, 8]),
            canvas::Canvas::new(super::pianoroll::PianoRoll { app: self }).width(Fill).height(Fill),
        ]
        .into()
    }

    // ------------------------------------------------------------------ audio editor

    pub fn audio_editor_view(&self) -> El<'_> {
        let Some((t, c)) = self.selected_clip() else {
            return column![canvas::Canvas::new(super::waveedit::WaveEditor { app: self }).width(Fill).height(Fill)].into();
        };
        let ClipContent::Audio(a) = &c.content else {
            return self.empty_hint("Select an audio clip to edit it (the piano roll edits MIDI clips).");
        };
        let src = self.pool.get(a.source);
        let len = src.map(|s| s.len()).unwrap_or(0);
        let sr = src.map(|s| s.sample_rate).unwrap_or(48000) as f64;
        let sel = match self.wave_sel {
            Some((s, e)) => format!("Selection {:.3}s – {:.3}s ({:.3}s)", s as f64 / sr, e as f64 / sr, (e - s) as f64 / sr),
            None => format!("Whole file: {:.3}s — drag to select a range", len as f64 / sr),
        };
        let lbl = |s: &'static str| text(s).size(10).color(DIM);
        let inspector = row![
            text(format!("{} ▸ ", t.name)).size(12).color(rgb(t.color)),
            text_input("Clip name", &c.name).on_input(Message::ClipRename).size(12).padding([2, 4]).width(140).style(input),
            lbl("Gain"),
            slider(-24.0..=24.0, a.gain_db, Message::ClipGain).step(0.1f32).width(80).height(14).style(fader(ACCENT)),
            text(format!("{:+.1}dB", a.gain_db)).size(10).width(44),
            lbl("Pitch"),
            slider(-12.0..=12.0, a.pitch_semis, Message::ClipPitch).step(1.0f32).width(70).height(14).style(fader(ACCENT2)),
            text(format!("{:+} st", a.pitch_semis as i32)).size(10).width(36),
            tip(tbo("Stretch", Message::ClipToggleStretch, a.stretch, ACCENT2), "Acid-style tempo sync: stretch the clip from its source BPM to the project tempo"),
            lbl("Src BPM"),
            slider(40.0..=240.0, a.source_bpm as f32, |v| Message::ClipSourceBpm(format!("{v}"))).step(0.5f32).width(80).height(14).style(fader(ACCENT2)),
            text(format!("{:.1}", a.source_bpm)).size(10).width(36),
            tip(tbo("Loop", Message::ClipToggleLoop, a.looped, ACCENT), "Repeat the audio when the clip is extended"),
            tbo("Rev", Message::ClipToggleReverse, a.reverse, ACCENT),
            tbo("Mute", Message::ClipToggleMute, c.muted, MUTE),
            lbl("Fades"),
            slider(0.0..=4.0, a.fade_in as f32, Message::ClipFadeIn).step(0.0625f32).width(50).height(14).style(fader(DIM)),
            slider(0.0..=4.0, a.fade_out as f32, Message::ClipFadeOut).step(0.0625f32).width(50).height(14).style(fader(DIM)),
        ]
        .spacing(5)
        .align_y(Alignment::Center);
        let op = |l: &'static str, o: EditOp, t: &'static str| -> El { tip(tb(l, Message::WaveOp(o)), t) };
        let ops = row![
            op("Normalize", EditOp::Normalize, "Normalize the selection to -0.2 dBFS"),
            op("+3 dB", EditOp::Gain(3.0), "Amplify the selection"),
            op("−3 dB", EditOp::Gain(-3.0), "Attenuate the selection"),
            op("Fade In", EditOp::FadeIn, "Fade in over the selection"),
            op("Fade Out", EditOp::FadeOut, "Fade out over the selection"),
            op("Reverse", EditOp::Reverse, "Reverse the selection"),
            op("Invert", EditOp::Invert, "Invert polarity"),
            op("Silence", EditOp::Silence, "Replace the selection with silence"),
            op("Remove DC", EditOp::RemoveDc, "Remove DC offset"),
            op("To Mono", EditOp::ToMono, "Mix both channels to mono"),
            op("Swap L/R", EditOp::SwapChannels, "Swap left and right channels"),
            op("Delete", EditOp::Delete, "Cut the selection out of the audio"),
            op("Trim", EditOp::Trim, "Keep only the selection"),
            space::horizontal(),
            text(sel).size(11).color(DIM),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        column![
            container(column![scrollable(inspector).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(4).scroller_width(4))), ops].spacing(4)).padding([4, 8]),
            canvas::Canvas::new(super::waveedit::WaveEditor { app: self }).width(Fill).height(Fill),
        ]
        .into()
    }

    // ------------------------------------------------------------------ explorer

    pub fn explorer_view(&self) -> El<'_> {
        let home = crate::platform::home_dir();
        let places = row![
            tb("⬆ Up", Message::BrowseUp),
            tb("Home", Message::BrowseDir(home.clone())),
            tb("Music", Message::BrowseDir(home.join("Music"))),
            tb("Desktop", Message::BrowseDir(home.join("Desktop"))),
            tb("■ Stop preview", Message::StopPreview),
            text(self.browser.dir.display().to_string()).size(12).color(DIM),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        let mut list = column![].spacing(1);
        for (name, path, is_dir) in &self.browser.entries {
            let icon = if *is_dir {
                "▸"
            } else if crate::audio::is_midi_file(path) {
                "♫"
            } else if path.extension().is_some_and(|e| e == "wsp") {
                "▣"
            } else {
                "♪"
            };
            let main_msg = if *is_dir { Message::BrowseDir(path.clone()) } else { Message::BrowserPreview(path.clone()) };
            let mut r = row![
                button(row![text(icon).size(12).width(22), text(name.clone()).size(12)].spacing(4)).padding([2, 6]).width(Fill).style(flat).on_press(main_msg),
            ]
            .spacing(4)
            .align_y(Alignment::Center);
            if !is_dir {
                let label = if path.extension().is_some_and(|e| e == "wsp") { "Open" } else { "Add ▸" };
                r = r.push(tip(tb(label, Message::BrowserAdd(path.clone())), "Insert at the cursor on the selected track"));
            }
            list = list.push(r);
        }
        if self.browser.entries.is_empty() {
            list = list.push(text("No audio, MIDI or project files here").size(12).color(DIM));
        }
        column![
            places,
            text("Click a file to preview it; 'Add' inserts it at the cursor (loops with BPM in the name or a bar-length are auto-stretched). You can also drag files onto the window.").size(10).color(DIM),
            scrollable(list).height(Fill),
        ]
        .spacing(6)
        .padding(8)
        .into()
    }

    // ------------------------------------------------------------------ export (workflow step 5)

    pub fn export_view(&self) -> El<'_> {
        let end = self.project.end_beat();
        let secs = self.project.beats_to_secs(end);
        let bars = end / self.project.beats_per_bar();
        let name = self.project_title();
        let info = column![
            text(name).size(20),
            text(format!(
                "{:.0}:{:02} long · {:.1} bars · {:.1} BPM · {}/{} · {} tracks",
                (secs / 60.0).floor(),
                (secs % 60.0) as u32,
                bars,
                self.project.bpm,
                self.project.sig_num,
                self.project.sig_den,
                self.project.tracks.len()
            ))
            .size(13)
            .color(DIM),
            text(match &self.project_path {
                Some(p) => format!("Saved as {}", p.display()),
                None => "Not saved yet".to_string(),
            })
            .size(12)
            .color(if self.project_path.is_some() { DIM } else { MUTE }),
        ]
        .spacing(4);
        let mut formats = row![].spacing(4);
        for f in crate::audio::ExportFormat::ALL {
            formats = formats.push(tbo(f.to_string(), Message::ExportFormat(f), self.export_format == f, PLAY));
        }
        let render = button(
            row![text("↑").size(30), column![text("Render Song").size(18), text(format!("to {}", self.export_format)).size(12).color(with_alpha(ON_ACCENT, 0.75))]]
                .spacing(12)
                .align_y(Alignment::Center),
        )
        .padding([12, 26])
        .style(btn(true, PLAY))
        .on_press(Message::ExportAudio);
        let others = row![
            super::big_btn("♫", "Export MIDI", Message::ExportMidi, false, ACCENT),
            super::big_btn("▣", "Save", Message::SaveProject, false, ACCENT),
            super::big_btn("▣", "Save As...", Message::SaveProjectAs, false, ACCENT),
        ]
        .spacing(6);
        column![
            info,
            column![text("FORMAT").size(10).color(DIM), formats].spacing(4),
            row![render, others].spacing(16).align_y(Alignment::Center),
            text("The render includes every track, its instrument, effects and the master chain, from the start to the end of the last clip (plus the effect tails).")
                .size(12)
                .color(DIM),
        ]
        .spacing(16)
        .padding(16)
        .into()
    }

    // ------------------------------------------------------------------ samples explorer

    pub fn samples_view(&self) -> El<'_> {
        use crate::samples::Category;
        let st = &self.samples;
        // sources
        let source_btn = |label: String, src: SampleSource| -> El {
            let on = st.source == src;
            button(text(label).size(12)).padding([5, 8]).width(Fill).style(menu_item(on)).on_press(Message::SamplesSource(src)).into()
        };
        let mut sources = column![
            text("SOURCES").size(10).color(DIM),
            source_btn(format!("★  Favorites ({})", self.user.sample_favorites.len()), SampleSource::Favorites),
            source_btn("◆  Factory Library".into(), SampleSource::Factory),
        ]
        .spacing(2);
        for dir in &self.user.sample_folders {
            let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| dir.display().to_string());
            sources = sources.push(
                row![
                    tip(source_btn(format!("▸  {name}"), SampleSource::Folder(dir.clone())), dir.display().to_string()),
                    tip(button(text("✕").size(11)).padding([4, 6]).style(flat).on_press(Message::SamplesRemoveFolder(dir.clone())), "Remove this folder from the list"),
                ]
                .align_y(Alignment::Center),
            );
        }
        sources = sources.push(Space::new().height(6));
        sources = sources.push(tip(tb("＋ Add Folder...", Message::SamplesAddFolder).width(Fill), "Add a folder of samples (it is scanned with all its sub-folders)"));
        if st.source == SampleSource::Factory {
            sources = sources.push(tip(
                tb(if st.generating { "Rendering..." } else { "↻ Re-render Library" }, Message::SamplesRegenerate).width(Fill),
                "Renders the factory one-shots and loops again from the built-in instruments",
            ));
        }
        let sources = container(scrollable(sources.padding([0, 4]))).width(200).height(Fill);

        // filters
        let search = st.search.to_lowercase();
        let shown: Vec<&crate::samples::SampleEntry> = st
            .entries
            .iter()
            .filter(|e| st.category.is_none_or(|c| e.category == c))
            .filter(|e| search.is_empty() || e.name.to_lowercase().contains(&search) || e.folder.to_lowercase().contains(&search))
            .collect();
        let chip = |label: String, c: Option<Category>| -> El {
            button(text(label).size(11)).padding([3, 8]).style(tab(st.category == c)).on_press(Message::SamplesCategory(c)).into()
        };
        let mut chips = row![chip("All".into(), None)].spacing(3);
        for c in Category::ALL {
            let n = st.entries.iter().filter(|e| e.category == c).count();
            if n > 0 {
                chips = chips.push(chip(format!("{} {}", c.label(), n), Some(c)));
            }
        }
        let top = row![
            text_input("Search samples...", &st.search).on_input(Message::SamplesSearch).size(13).padding([5, 8]).width(240).style(input),
            tip(
                tbo(if st.auto_preview { "▶ Auto-preview: On" } else { "▷ Auto-preview: Off" }, Message::SamplesAutoPreview(!st.auto_preview), st.auto_preview, PLAY),
                "Play each sample as soon as you click it (click again to replay)"
            ),
            tb("■ Stop", Message::StopPreview),
            space::horizontal(),
            text(if st.generating {
                "Rendering factory samples...".to_string()
            } else if st.scanning {
                "Scanning...".to_string()
            } else {
                format!("{} of {} samples", shown.len(), st.entries.len())
            })
            .size(11)
            .color(DIM),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        // list
        let mut list = column![].spacing(1);
        const MAX_ROWS: usize = 600;
        for e in shown.iter().take(MAX_ROWS) {
            let sel = st.selected.as_ref() == Some(&e.path);
            let fav = self.user.sample_favorites.contains(&e.path);
            let main = button(
                row![
                    text(e.category.icon()).size(13).width(24),
                    text(e.name.clone()).size(13).width(Length::FillPortion(4)),
                    text(e.category.label()).size(11).color(ACCENT2).width(Length::FillPortion(1)),
                    text(e.folder.clone()).size(11).color(DIM).width(Length::FillPortion(2)),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([4, 8])
            .width(Fill)
            .style(menu_item(sel))
            .on_press(Message::SamplesClick(e.path.clone()));
            let star = tip(
                button(text(if fav { "★" } else { "☆" }).size(14).color(if fav { MUTE } else { DIM }))
                    .padding([2, 6])
                    .style(flat)
                    .on_press(Message::SamplesFavorite(e.path.clone())),
                if fav { "Remove from favorites" } else { "Add to favorites" },
            );
            list = list.push(
                row![
                    main,
                    star,
                    tip(tb("Add ▸", Message::BrowserAdd(e.path.clone())), "Insert at the cursor on the selected audio track"),
                    tip(tb("＋ Track", Message::SamplesNewTrack(e.path.clone())), "Insert at the cursor on a new audio track"),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }
        if shown.len() > MAX_ROWS {
            list = list.push(text(format!("... {} more — refine the search", shown.len() - MAX_ROWS)).size(11).color(DIM));
        }
        if shown.is_empty() && !st.scanning {
            let msg = match &st.source {
                SampleSource::Favorites if st.entries.is_empty() => "No favorites yet: click ☆ on any sample to star it.",
                SampleSource::Folder(_) if st.entries.is_empty() => "No audio files in this folder.",
                _ => "Nothing matches this search / category.",
            };
            list = list.push(text(msg).size(12).color(DIM));
        }
        let right = column![
            top,
            scrollable(chips).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(4).scroller_width(4))),
            scrollable(list).height(Fill),
        ]
        .spacing(6)
        .width(Fill);
        row![sources, container(Space::new().width(1).height(Fill)).style(colored(BORDER)), right].spacing(8).padding(8).into()
    }

    // ------------------------------------------------------------------ plug-in browser

    pub fn plugin_browser_view(&self) -> El<'_> {
        let filter = self.plugin_filter.to_lowercase();
        let sel = self.sel_track;
        let sel_is_inst = sel.and_then(|t| self.project.track(t)).is_some_and(|t| t.kind == TrackKind::Instrument);
        let entry = |name: String, vendor: String, tag: &'static str, choice: DeviceChoice, instrument: bool| -> El {
            let mut r = row![
                text(name).size(12).width(Length::FillPortion(3)),
                text(vendor).size(11).color(DIM).width(Length::FillPortion(2)),
                text(tag).size(10).color(if tag == "VST3" { ACCENT2 } else if tag == "VST2" { ACCENT } else { PLAY }).width(50),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if instrument {
                r = r.push(tb("New Track", Message::AddInstrumentTrack(choice.clone())));
                if sel_is_inst {
                    r = r.push(tb("Set on Track", Message::AddDevice(sel, choice, true)));
                }
            } else {
                if sel.is_some() {
                    r = r.push(tb("Insert on Track", Message::AddDevice(sel, choice.clone(), false)));
                }
                r = r.push(tb("Insert on Master", Message::AddDevice(None, choice, false)));
            }
            container(r).padding([2, 6]).into()
        };
        let mut list = column![].spacing(1);
        for (heading, inst) in [("INSTRUMENTS", true), ("EFFECTS", false)] {
            list = list.push(text(heading).size(11).color(ACCENT));
            for b in BUILTINS.iter().filter(|b| b.instrument == inst) {
                if filter.is_empty() || b.name.to_lowercase().contains(&filter) {
                    list = list.push(entry(b.name.into(), "Wavesmith".into(), "Built-in", DeviceChoice::Builtin(b.id), inst));
                }
            }
            for p in self.plugins.iter().filter(|p| p.instrument == inst) {
                if filter.is_empty() || p.name.to_lowercase().contains(&filter) || p.vendor.to_lowercase().contains(&filter) {
                    let tag = if p.format == crate::plugin::PluginFormat::Vst2 { "VST2" } else { "VST3" };
                    list = list.push(entry(p.name.clone(), p.vendor.clone(), tag, DeviceChoice::Plugin(Box::new(p.clone())), inst));
                }
            }
        }
        let n2 = self.plugins.iter().filter(|p| p.format == crate::plugin::PluginFormat::Vst2).count();
        column![
            row![
                text_input("Search plug-ins...", &self.plugin_filter).on_input(Message::PluginFilter).size(12).padding([3, 6]).width(260).style(input),
                tip(
                    tbo(if self.scanning { "Scanning..." } else { "Rescan Plug-ins" }, Message::RescanPlugins, self.scanning, ACCENT),
                    "Scans the standard VST2/VST3 folders of this OS (plus $VST_PATH / $VST3_PATH)"
                ),
                text(format!("{} VST2 · {} VST3 · {} built-in", n2, self.plugins.len() - n2, BUILTINS.len())).size(11).color(DIM),
                space::horizontal(),
                text(match sel.and_then(|t| self.project.track(t)) {
                    Some(t) => format!("Selected track: {}", t.name),
                    None => "No track selected".into(),
                })
                .size(11)
                .color(DIM),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            scrollable(list).height(Fill),
        ]
        .spacing(6)
        .padding(8)
        .into()
    }
}
