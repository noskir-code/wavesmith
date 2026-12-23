//! Timeline panel: Premiere-style tools strip, track headers, ruler, lanes
//! with clips and audio meters on the right.

use std::path::PathBuf;
use std::time::Instant;

use egui::{Align, Align2, Color32, CursorIcon, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use super::View;
use super::style::*;
use super::widgets::*;
use crate::app::{ClipEdit, Message, Tool};
use crate::model::{Clip, ClipContent, Id, Track, TrackKind};
use crate::shortcuts::Cmd;

pub const TRACK_H: f32 = 84.0;
pub const RULER_H: f32 = 40.0;
pub const HEADER_W: f32 = 272.0;
const TOOLS_W: f32 = 42.0;
const METERS_W: f32 = 58.0;
const HSCROLL_H: f32 = 12.0;
const EDGE: f32 = 7.0;
const CLIP_HEADER: f32 = 15.0;
const LOOP_H: f32 = 14.0;

/// Chooses a grid step (in beats) so that lines are at least `min_px` apart.
pub fn grid_step(px_per_beat: f32, bpb: f64, min_px: f32) -> f64 {
    for s in [0.125, 0.25, 0.5, 1.0] {
        if s as f32 * px_per_beat >= min_px {
            return s;
        }
    }
    let mut bars = 1.0;
    while (bars * bpb) as f32 * px_per_beat < min_px {
        bars *= 2.0;
    }
    bars * bpb
}

#[derive(Default)]
pub enum RulerDrag {
    #[default]
    None,
    Seek,
    Loop(f64, f64),
}

#[derive(Clone, Copy)]
pub enum DragKind {
    Move { grab: f64 },
    Left,
    Right,
}

#[derive(Clone, Copy)]
pub struct Drag {
    kind: DragKind,
    track: Id,
    clip: Id,
    orig_start: f64,
    orig_len: f64,
    cur_start: f64,
    cur_len: f64,
    cur_track: usize,
    moved: bool,
    origin: Pos2,
}

enum Hit<'a> {
    Clip { track: Id, clip: &'a Clip, edge: Option<bool> },
    Track(Id),
    Empty,
}

/// Geometry of the lane area for one frame.
#[derive(Clone, Copy)]
struct Lanes {
    rect: Rect,
    scroll: f64,
    ppb: f32,
}

impl Lanes {
    fn beat_at(&self, x: f32) -> f64 {
        self.scroll + (x - self.rect.left()) as f64 / self.ppb as f64
    }
    fn x_of(&self, b: f64) -> f32 {
        self.rect.left() + ((b - self.scroll) * self.ppb as f64) as f32
    }
    fn track_at(&self, y: f32) -> usize {
        ((y - self.rect.top()) / TRACK_H).floor().max(0.0) as usize
    }
}

impl View<'_> {
    pub fn timeline_panel(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let tools = Rect::from_min_max(full.min, pos2(full.left() + TOOLS_W, full.bottom()));
        let meters = Rect::from_min_max(pos2(full.right() - METERS_W, full.top()), full.max);
        let main = Rect::from_min_max(pos2(tools.right(), full.top()), pos2(meters.left(), full.bottom()));
        ui.painter().rect_filled(tools, 0, PANEL2);
        ui.painter().rect_filled(meters, 0, PANEL2);
        ui.scope_builder(UiBuilder::new().max_rect(tools.shrink2(vec2(4.0, 6.0))), |ui| self.tools_strip(ui));
        ui.scope_builder(UiBuilder::new().max_rect(meters.shrink2(vec2(4.0, 6.0))), |ui| self.meter_strip(ui));

        let corner = Rect::from_min_size(main.min, vec2(HEADER_W, RULER_H));
        let ruler = Rect::from_min_max(pos2(main.left() + HEADER_W, main.top()), pos2(main.right(), main.top() + RULER_H));
        let body = Rect::from_min_max(pos2(main.left(), ruler.bottom()), pos2(main.right(), main.bottom() - HSCROLL_H));
        let hscroll = Rect::from_min_max(pos2(ruler.left(), body.bottom()), main.max);
        let lanes = Lanes { rect: Rect::from_min_max(pos2(ruler.left(), body.top()), body.max), scroll: self.app.scroll_beats, ppb: self.app.px_per_beat };
        self.app.timeline_w.set(lanes.rect.width());

        ui.scope_builder(UiBuilder::new().max_rect(corner.shrink2(vec2(6.0, 4.0))), |ui| self.corner(ui));
        self.ruler(ui, ruler, lanes);
        self.hscroll(ui, hscroll, lanes);
        let body_ui = UiBuilder::new().max_rect(body);
        ui.scope_builder(body_ui, |ui| {
            egui::ScrollArea::vertical().id_salt("tracks").auto_shrink(false).show(ui, |ui| {
                let n = self.app.project.tracks.len();
                let total_h = (n as f32 * TRACK_H + 140.0).max(ui.available_height());
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), total_h), Sense::hover());
                let lane_rect = Rect::from_min_max(pos2(rect.left() + HEADER_W, rect.top()), rect.max);
                let l = Lanes { rect: lane_rect, ..lanes };
                self.lanes(ui, l);
                for (i, t) in self.app.project.tracks.iter().enumerate() {
                    let r = Rect::from_min_size(pos2(rect.left(), rect.top() + i as f32 * TRACK_H), vec2(HEADER_W, TRACK_H));
                    if ui.is_rect_visible(r) {
                        self.track_header(ui, r, i, t);
                    }
                }
                let below = Rect::from_min_max(pos2(rect.left(), rect.top() + n as f32 * TRACK_H), pos2(rect.left() + HEADER_W, rect.bottom()));
                ui.scope_builder(UiBuilder::new().max_rect(below.shrink(8.0)), |ui| {
                    ui.horizontal(|ui| {
                        if tb(ui, "＋ Audio").on_hover_text(self.sc_tip("Add an audio track", Cmd::AddAudioTrack)).clicked() {
                            self.send(Message::AddTrack(TrackKind::Audio));
                        }
                        ui.menu_button(RichText::new("＋ Instrument ▾"), |ui| {
                            if ui.button("Synth (default)").clicked() {
                                self.send(Message::AddTrack(TrackKind::Instrument));
                            }
                            ui.separator();
                            self.instrument_menu(ui, crate::app::InstTarget::NewTrack);
                        });
                    });
                });
            });
        });
    }

    fn corner(&mut self, ui: &mut Ui) {
        let app = self.app;
        ui.horizontal_centered(|ui| {
            ui.label(RichText::new("▤ Timeline").size(13.0).color(TEXT));
            ui.label(RichText::new(format!("{} tracks", app.project.tracks.len())).size(11.0).color(DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tb(ui, "+").on_hover_text("Zoom in (Ctrl+Wheel)").clicked() {
                    self.send(Message::Zoom(1.25, app.scroll_beats));
                }
                if tb(ui, "−").on_hover_text("Zoom out (Ctrl+Wheel)").clicked() {
                    self.send(Message::Zoom(0.8, app.scroll_beats));
                }
            });
        });
    }

    /// Premiere-style vertical tools panel.
    fn tools_strip(&mut self, ui: &mut Ui) {
        let app = self.app;
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (icon, t, tip, cmd) in [
                ("✎", Tool::Draw, "Draw tool: click instrument lanes to create MIDI clips", Cmd::ToolDraw),
                ("⬚", Tool::Select, "Selection tool: move and trim clips", Cmd::ToolSelect),
                ("⌫", Tool::Erase, "Erase tool: click clips to delete them", Cmd::ToolErase),
                ("✄", Tool::Split, "Razor tool: click a clip to split it", Cmd::ToolSplit),
            ] {
                let on = app.tool == t;
                let text = RichText::new(icon).size(16.0).color(if on { ON_ACCENT } else { TEXT });
                if ui.add(egui::Button::new(text).fill(if on { ACCENT3 } else { PANEL3 }).min_size(vec2(32.0, 32.0))).on_hover_text(self.sc_tip(tip, cmd)).clicked() {
                    self.send(Message::SetTool(t));
                }
            }
            ui.add_space(8.0);
            for (icon, tip, msg) in [
                ("✄", "Split the selected clip at the cursor", Message::SplitAtPlayhead),
                ("❐", "Duplicate the selected clip", Message::Duplicate),
                ("✕", "Delete the selected clip", Message::DeleteSelection),
            ] {
                if ui.add(egui::Button::new(RichText::new(icon).size(14.0)).frame(false).min_size(vec2(32.0, 26.0))).on_hover_text(tip).clicked() {
                    self.send(msg);
                }
            }
        });
    }

    /// Premiere-style audio meters next to the timeline (master bus).
    fn meter_strip(&mut self, ui: &mut Ui) {
        let app = self.app;
        let r = ui.max_rect();
        let label = Rect::from_min_size(r.min, vec2(r.width(), 14.0));
        ui.painter().text(label.center(), Align2::CENTER_CENTER, "MASTER", prop(9.5), DIM);
        let m = Rect::from_min_max(pos2(r.left() + 2.0, r.top() + 18.0), pos2(r.left() + 22.0, r.bottom() - 16.0));
        paint_meter(ui, m, app.master_meter.0, app.master_meter.1, true);
        for db in [6.0f32, 0.0, -6.0, -12.0, -24.0, -40.0, -60.0] {
            let t = ((db + 60.0) / 66.0).clamp(0.0, 1.0);
            let y = m.bottom() - 1.0 - t * (m.height() - 2.0);
            ui.painter().text(pos2(m.right() + 4.0, y), Align2::LEFT_CENTER, format!("{db:+.0}").replace("+0", "0"), prop(9.0), DIM);
        }
        ui.painter().text(pos2(r.center().x, r.bottom() - 6.0), Align2::CENTER_CENTER, super::db_label(app.master_meter.0.max(app.master_meter.1)), mono(9.5), TEXT);
    }

    // ------------------------------------------------------------------ track header

    /// Track header: color badge, name, instrument / FX, M S R I, volume and pan.
    fn track_header(&mut self, ui: &mut Ui, rect: Rect, index: usize, t: &Track) {
        let app = self.app;
        let id = t.id;
        let selected = app.sel_track == Some(id);
        let color = rgb(t.color);
        let bg = ui.interact(rect, ui.make_persistent_id(("th", id)), Sense::click());
        if bg.clicked() {
            self.send(Message::SelectTrack(id));
        }
        let p = ui.painter();
        p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 3, if selected { mix(PANEL2, color, 0.12) } else { PANEL2 });
        p.rect_filled(Rect::from_min_size(rect.min + vec2(0.0, 1.0), vec2(5.0, rect.height() - 2.0)), 0, color);
        if selected {
            p.rect_stroke(rect.shrink2(vec2(0.0, 1.0)), 3, Stroke::new(1.0, ACCENT3), StrokeKind::Inside);
        }
        let inner = Rect::from_min_max(rect.min + vec2(10.0, 5.0), rect.max - vec2(6.0, 4.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
            ui.horizontal(|ui| {
                let badge = egui::Button::new(RichText::new(format!("{}", index + 1)).size(11.0).color(ON_ACCENT)).fill(color).min_size(vec2(22.0, 20.0));
                let badge = ui.add(badge).on_hover_text("Choose the track color");
                egui::Popup::menu(&badge).id(ui.make_persistent_id(("track_color", id))).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    if let Some(c) = color_palette(ui, t.color) {
                        self.send(Message::TrackColor(id, c));
                    }
                });
                ui.label(RichText::new(if t.kind == TrackKind::Audio { "♒" } else { "♫" }).color(color));
                let mut name = t.name.clone();
                let name_w = if t.kind == TrackKind::Instrument { 92.0 } else { 128.0 };
                let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(name_w).font(prop(12.5)));
                if r.changed() {
                    self.send(Message::TrackRename(id, name));
                }
                if t.kind == TrackKind::Instrument {
                    let summary = t.channel.summary();
                    let tip = if summary.is_empty() {
                        "Open the instrument window".to_string()
                    } else {
                        format!("Open the instrument window — channel options: {summary}")
                    };
                    if mini(ui, if summary.is_empty() { "Inst" } else { "Inst+" }, t.instrument.is_some(), ACCENT).on_hover_text(tip).clicked() {
                        self.send(Message::OpenInstrument(id));
                    }
                }
                let fx = t.fx.len();
                if mini(ui, if fx > 0 { format!("FX {fx}") } else { "FX".into() }, fx > 0, ACCENT2).on_hover_text("Open the track's plug-in chain window").clicked() {
                    self.send(Message::OpenFxChain(Some(id), None));
                }
                let menu = ui.menu_button(RichText::new("⋮").size(14.0), |ui| {
                    if ui.button("▲ Move Up").clicked() {
                        self.send(Message::TrackMove(id, -1));
                    }
                    if ui.button("▼ Move Down").clicked() {
                        self.send(Message::TrackMove(id, 1));
                    }
                    egui::containers::menu::SubMenuButton::new("● Color").config(egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)).ui(ui, |ui| {
                        if let Some(c) = color_palette(ui, t.color) {
                            self.send(Message::TrackColor(id, c));
                        }
                    });
                    ui.separator();
                    if ui.button(RichText::new("✕ Delete Track").color(REC)).clicked() {
                        self.send(Message::RemoveTrack(id));
                    }
                });
                menu.response.on_hover_text("Track options");
            });
            ui.horizontal(|ui| {
                for (label, on, c, msg, tip) in [
                    ("M", t.mute, MUTE, Message::TrackMute(id), "Mute"),
                    ("S", t.solo, SOLO, Message::TrackSolo(id), "Solo"),
                    ("●", t.armed, REC, Message::TrackArm(id), "Arm for recording / live MIDI input"),
                    ("◉", t.monitor, PLAY, Message::TrackMonitor(id), "Input monitoring"),
                ] {
                    if mini(ui, label, on, c).on_hover_text(tip).clicked() {
                        self.send(msg);
                    }
                }
                let mut v = t.volume_db;
                ui.spacing_mut().slider_width = (ui.available_width() - 48.0).max(30.0);
                if ui.add(egui::Slider::new(&mut v, -60.0..=6.0).show_value(false).step_by(0.1)).on_hover_text("Volume (dB)").changed() {
                    self.send(Message::TrackVolume(id, v));
                }
                ui.label(RichText::new(format!("{:+.1}", t.volume_db)).font(mono(10.5)).color(DIM));
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Pan").size(10.5).color(DIM));
                let mut pan = t.pan;
                ui.spacing_mut().slider_width = 70.0;
                if ui.add(egui::Slider::new(&mut pan, -1.0..=1.0).show_value(false).step_by(0.01)).on_hover_text("Pan (double-click the label in the inspector to center)").changed() {
                    self.send(Message::TrackPan(id, pan));
                }
                let pan_label = if t.pan.abs() < 0.005 {
                    "C".to_string()
                } else if t.pan < 0.0 {
                    format!("{:.0}L", -t.pan * 100.0)
                } else {
                    format!("{:.0}R", t.pan * 100.0)
                };
                ui.label(RichText::new(pan_label).font(mono(10.5)).color(DIM));
                let m = app.meters.get(&id).copied().unwrap_or((0.0, 0.0));
                let w = ui.available_width().max(10.0);
                meter(ui, m.0, m.1, false, vec2(w, 9.0));
            });
        });
    }

    // ------------------------------------------------------------------ ruler

    fn ruler(&mut self, ui: &mut Ui, rect: Rect, l: Lanes) {
        let app = self.app;
        let bpb = app.project.beats_per_bar();
        let resp = ui.interact(rect, ui.make_persistent_id("ruler"), Sense::click_and_drag());
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let shift = ui.input(|i| i.modifiers.shift);
        let pressed = ui.input(|i| i.pointer.primary_pressed());
        if pressed && resp.hovered() {
            if let Some(p) = pointer {
                let beat = l.beat_at(p.x);
                if p.y < rect.top() + LOOP_H + 2.0 {
                    let b = app.snap.apply(beat, bpb);
                    self.st.ruler_drag = RulerDrag::Loop(b, b);
                } else {
                    self.st.ruler_drag = RulerDrag::Seek;
                    // free positioning anywhere; Shift snaps to the grid
                    let b = if shift { app.snap.apply(beat, bpb) } else { beat.max(0.0) };
                    self.send(Message::Seek(b));
                }
            }
        } else if ui.input(|i| i.pointer.primary_down()) {
            if let Some(p) = pointer {
                let beat = l.beat_at(p.x).max(0.0);
                match &mut self.st.ruler_drag {
                    RulerDrag::Seek => {
                        let b = if shift { app.snap.apply(beat, bpb) } else { beat };
                        self.out.push(Message::Seek(b));
                    }
                    RulerDrag::Loop(_, e) => *e = app.snap.apply(beat, bpb),
                    RulerDrag::None => {}
                }
            }
        } else if let RulerDrag::Loop(a, b) = std::mem::take(&mut self.st.ruler_drag) {
            self.send(Message::SetLoop(a, b));
        }
        if resp.hovered() {
            self.wheel(ui, l, pointer);
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0, PANEL);
        p.rect_filled(Rect::from_min_size(rect.min, vec2(rect.width(), LOOP_H)), 0, hex(0x1a1c1f));
        let (ls, le) = (l.x_of(app.project.loop_start), l.x_of(app.project.loop_end));
        let lc = if app.project.loop_on { ACCENT2 } else { with_alpha(DIM, 0.5) };
        p.rect_filled(Rect::from_min_max(pos2(ls, rect.top() + 2.0), pos2(le.max(ls + 1.0), rect.top() + LOOP_H - 2.0)), 2, with_alpha(lc, 0.6));
        let step = grid_step(l.ppb, bpb, 10.0);
        let label_every = grid_step(l.ppb, bpb, 50.0).max(bpb);
        let mut b = (l.scroll / step).floor() * step;
        let end = l.scroll + rect.width() as f64 / l.ppb as f64;
        while b <= end {
            let x = l.x_of(b);
            let is_bar = (b / bpb - (b / bpb).round()).abs() < 1e-6;
            let h = if is_bar { rect.height() - LOOP_H } else { 6.0 };
            p.vline(x, (rect.bottom() - h)..=rect.bottom(), Stroke::new(1.0, if is_bar { DIM } else { GRID_BAR }));
            if (b / label_every - (b / label_every).round()).abs() < 1e-6 {
                let bar = (b / bpb).round() as i64 + 1;
                p.text(pos2(x + 3.0, rect.top() + LOOP_H + 1.0), Align2::LEFT_TOP, format!("{bar}"), prop(11.5), TEXT);
                let secs = app.project.beats_to_secs(b);
                p.text(pos2(x + 3.0, rect.top() + LOOP_H + 14.0), Align2::LEFT_TOP, format!("{}:{:04.1}", (secs / 60.0) as i64, secs % 60.0), prop(9.5), DIM);
            }
            b += step;
        }
        p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, BORDER));
        if let RulerDrag::Loop(a, b) = self.st.ruler_drag {
            let (a, b) = (l.x_of(a.min(b)), l.x_of(a.max(b)));
            p.rect_filled(Rect::from_min_max(pos2(a, rect.top() + 2.0), pos2(b.max(a + 1.0), rect.top() + LOOP_H - 2.0)), 2, with_alpha(ACCENT, 0.6));
        }
        let px = l.x_of(app.playhead_beats());
        p.add(Shape::convex_polygon(
            vec![pos2(px - 6.0, rect.bottom() - 10.0), pos2(px + 6.0, rect.bottom() - 10.0), pos2(px, rect.bottom())],
            ACCENT3,
            Stroke::NONE,
        ));
    }

    /// Mouse wheel over the ruler or lanes: Ctrl = zoom, horizontal / Shift = scroll.
    fn wheel(&mut self, ui: &Ui, l: Lanes, pointer: Option<Pos2>) {
        let (zoom, dx) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta.x));
        if (zoom - 1.0).abs() > 1e-4 {
            let anchor = pointer.map(|p| l.beat_at(p.x)).unwrap_or(l.scroll);
            self.send(Message::Zoom(zoom, anchor));
        } else if dx.abs() > 0.1 {
            self.send(Message::Scroll(-(dx as f64) / l.ppb as f64));
        }
    }

    /// Horizontal scroll bar under the lanes.
    fn hscroll(&mut self, ui: &mut Ui, rect: Rect, l: Lanes) {
        let app = self.app;
        let visible = rect.width() as f64 / l.ppb as f64;
        let total = (app.project.end_beat() + visible * 0.5).max(l.scroll + visible).max(visible * 1.5);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0, hex(0x15171a));
        let x0 = rect.left() + (l.scroll / total) as f32 * rect.width();
        let w = ((visible / total) as f32 * rect.width()).max(24.0);
        let thumb = Rect::from_min_size(pos2(x0, rect.top() + 2.0), vec2(w, rect.height() - 4.0));
        let resp = ui.interact(rect, ui.make_persistent_id("hscroll"), Sense::click_and_drag());
        p.rect_filled(thumb, 4, if resp.dragged() || resp.hovered() { lighten(PANEL3, 0.2) } else { PANEL3 });
        if resp.dragged() {
            let d = resp.drag_delta().x as f64 / rect.width() as f64 * total;
            if d != 0.0 {
                self.send(Message::Scroll(d));
            }
        } else if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let target = ((pos.x - rect.left()) as f64 / rect.width() as f64 * total - visible / 2.0).max(0.0);
                self.send(Message::Scroll(target - l.scroll));
            }
        }
    }

    // ------------------------------------------------------------------ lanes

    fn hit<'a>(&self, tracks: &'a [Track], l: &Lanes, p: Pos2) -> Hit<'a> {
        let idx = l.track_at(p.y);
        let Some(track) = tracks.get(idx) else { return Hit::Empty };
        let beat = l.beat_at(p.x);
        for c in track.clips.iter().rev() {
            if beat >= c.start && beat <= c.start + c.length {
                let x0 = l.x_of(c.start);
                let x1 = l.x_of(c.start + c.length);
                let edge = if p.x - x0 < EDGE && x1 - x0 > EDGE * 3.0 {
                    Some(false)
                } else if x1 - p.x < EDGE {
                    Some(true)
                } else {
                    None
                };
                return Hit::Clip { track: track.id, clip: c, edge };
            }
        }
        Hit::Track(track.id)
    }

    fn lanes(&mut self, ui: &mut Ui, l: Lanes) {
        let app = self.app;
        let tracks = &app.project.tracks;
        let bpb = app.project.beats_per_bar();
        let rect = l.rect;
        let resp = ui.interact(rect, ui.make_persistent_id("lanes"), Sense::click_and_drag());
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let shift = ui.input(|i| i.modifiers.shift);
        let (pressed, secondary, down, released) =
            ui.input(|i| (i.pointer.primary_pressed(), i.pointer.secondary_pressed(), i.pointer.primary_down(), i.pointer.primary_released()));

        // drop from the browser
        if let Some(path) = resp.dnd_release_payload::<PathBuf>() {
            if let Some(p) = pointer {
                let track = tracks.get(l.track_at(p.y)).map(|t| t.id);
                let beat = if shift { l.beat_at(p.x) } else { app.snap.apply(l.beat_at(p.x), bpb) };
                self.send(Message::InsertFileAt((*path).clone(), track, beat.max(0.0)));
            }
        }

        if pressed && resp.hovered() {
            if let Some(p) = pointer {
                let now = Instant::now();
                let double = self
                    .st
                    .tl_last_click
                    .is_some_and(|(t, q)| now.duration_since(t).as_millis() < 350 && (q.x - p.x).abs() < 5.0 && (q.y - p.y).abs() < 5.0);
                self.st.tl_last_click = Some((now, p));
                let beat = l.beat_at(p.x);
                match self.hit(tracks, &l, p) {
                    Hit::Clip { track, clip, edge } => {
                        if app.tool == Tool::Erase {
                            self.send(Message::ClipDelete(track, clip.id));
                        } else if app.tool == Tool::Split {
                            let at = if shift { beat } else { app.snap.apply(beat, bpb) };
                            self.send(Message::ClipSplit(track, clip.id, at));
                        } else if double {
                            self.send(Message::ClipOpen(track, clip.id));
                        } else {
                            let kind = match edge {
                                Some(false) => DragKind::Left,
                                Some(true) => DragKind::Right,
                                None => DragKind::Move { grab: beat - clip.start },
                            };
                            self.st.tl_drag = Some(Drag {
                                kind,
                                track,
                                clip: clip.id,
                                orig_start: clip.start,
                                orig_len: clip.length,
                                cur_start: clip.start,
                                cur_len: clip.length,
                                cur_track: l.track_at(p.y),
                                moved: false,
                                origin: p,
                            });
                            self.send(Message::ClipSelect(Some((track, clip.id))));
                        }
                    }
                    Hit::Track(tid) => {
                        let kind = app.project.track(tid).map(|t| t.kind);
                        if (double || app.tool == Tool::Draw) && kind == Some(TrackKind::Instrument) {
                            self.send(Message::ClipCreateMidi(tid, beat));
                        } else {
                            let at = if shift { app.snap.apply(beat, bpb) } else { beat.max(0.0) };
                            self.send(Message::PlaceCursor(Some(tid), at));
                        }
                    }
                    Hit::Empty => {
                        if double {
                            self.send(Message::EmptyAreaDoubleClick);
                        } else {
                            let at = if shift { app.snap.apply(beat, bpb) } else { beat.max(0.0) };
                            self.send(Message::PlaceCursor(None, at));
                        }
                    }
                }
            }
        } else if secondary && resp.hovered() {
            if let Some(p) = pointer {
                if let Hit::Clip { track, clip, .. } = self.hit(tracks, &l, p) {
                    self.send(Message::ClipDelete(track, clip.id));
                }
            }
        }
        if down {
            if let (Some(d), Some(p)) = (self.st.tl_drag.as_mut(), pointer) {
                if d.moved || (p.x - d.origin.x).abs() >= 3.0 || (p.y - d.origin.y).abs() >= 3.0 {
                    d.moved = true;
                    let beat = l.beat_at(p.x);
                    let snap = |b: f64| if shift { b } else { app.snap.apply(b, bpb) };
                    match d.kind {
                        DragKind::Move { grab } => {
                            d.cur_start = snap(beat - grab).max(0.0);
                            d.cur_track = l.track_at(p.y).min(tracks.len().saturating_sub(1));
                        }
                        DragKind::Right => {
                            let end = snap(beat).max(d.orig_start + 1.0 / 16.0);
                            d.cur_len = end - d.orig_start;
                        }
                        DragKind::Left => {
                            let end = d.orig_start + d.orig_len;
                            let s = snap(beat).clamp(0.0, end - 1.0 / 16.0);
                            d.cur_start = s;
                            d.cur_len = end - s;
                        }
                    }
                }
            }
        }
        if released {
            if let Some(d) = self.st.tl_drag.take().filter(|d| d.moved) {
                let edit = match d.kind {
                    DragKind::Move { .. } => {
                        let to_track = tracks.get(d.cur_track).map(|t| t.id).unwrap_or(d.track);
                        ClipEdit::Move { to_track, start: d.cur_start }
                    }
                    DragKind::Right => ClipEdit::Resize { start: d.orig_start, length: d.cur_len, offset_delta: 0.0 },
                    DragKind::Left => ClipEdit::Resize { start: d.cur_start, length: d.cur_len, offset_delta: d.cur_start - d.orig_start },
                };
                self.send(Message::ClipEdit(d.track, d.clip, edit));
            }
        }
        if resp.hovered() {
            self.wheel(ui, l, pointer);
            let icon = match (&self.st.tl_drag, pointer) {
                (Some(d), _) => match d.kind {
                    DragKind::Move { .. } => CursorIcon::Grabbing,
                    _ => CursorIcon::ResizeHorizontal,
                },
                (None, Some(p)) => match self.hit(tracks, &l, p) {
                    Hit::Clip { edge: Some(_), .. } if matches!(app.tool, Tool::Draw | Tool::Select) => CursorIcon::ResizeHorizontal,
                    Hit::Clip { .. } => match app.tool {
                        Tool::Erase => CursorIcon::NotAllowed,
                        Tool::Split => CursorIcon::Text,
                        _ => CursorIcon::Grab,
                    },
                    Hit::Track(_) if app.tool == Tool::Draw => CursorIcon::Crosshair,
                    _ => CursorIcon::Default,
                },
                _ => CursorIcon::Default,
            };
            ui.ctx().set_cursor_icon(icon);
        }

        // ---- painting
        let clip_rect = rect.intersect(ui.clip_rect());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0, BG);
        for (i, t) in tracks.iter().enumerate() {
            let y = rect.top() + i as f32 * TRACK_H;
            let sel = app.sel_track == Some(t.id);
            let c = if sel { hex(0x262a2f) } else if i % 2 == 0 { hex(0x1b1e21) } else { hex(0x181a1d) };
            p.rect_filled(Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), TRACK_H)), 0, c);
        }
        let step = grid_step(l.ppb, bpb, 12.0);
        let mut b = (l.scroll / step).floor() * step;
        let end = l.scroll + rect.width() as f64 / l.ppb as f64;
        while b <= end {
            let x = l.x_of(b);
            let is_bar = (b / bpb - (b / bpb).round()).abs() < 1e-6;
            p.vline(x, clip_rect.y_range(), Stroke::new(1.0, if is_bar { GRID_BAR } else { GRID }));
            b += step;
        }
        if app.project.loop_on {
            let (a, e) = (l.x_of(app.project.loop_start), l.x_of(app.project.loop_end));
            p.rect_filled(Rect::from_min_max(pos2(a, rect.top()), pos2(e.max(a), rect.bottom())), 0, with_alpha(ACCENT2, 0.06));
        }
        let dragging = self.st.tl_drag.filter(|d| d.moved);
        for (i, t) in tracks.iter().enumerate() {
            let y = rect.top() + i as f32 * TRACK_H;
            p.hline(rect.x_range(), y + TRACK_H - 0.5, Stroke::new(1.0, BORDER));
            if y > clip_rect.bottom() || y + TRACK_H < clip_rect.top() {
                continue;
            }
            for c in &t.clips {
                let x0 = l.x_of(c.start);
                let x1 = l.x_of(c.start + c.length);
                if x1 < rect.left() || x0 > rect.right() {
                    continue;
                }
                let selected = app.sel_clip == Some((t.id, c.id));
                let ghost = dragging.is_some_and(|d| d.clip == c.id);
                let r = Rect::from_min_max(pos2(x0, y + 2.0), pos2(x1, y + TRACK_H - 3.0));
                draw_clip(&p, app, c, rgb(t.color), r, selected, rect, if ghost { 0.45 } else { 1.0 });
            }
        }
        if tracks.is_empty() {
            p.text(rect.min + vec2(20.0, 20.0), Align2::LEFT_TOP, "Drop audio / MIDI files here or add a track below", prop(14.0), DIM);
        }
        // drag preview
        if let Some(d) = dragging {
            if let Some((track, clip)) = app.project.track(d.track).and_then(|t| t.clip(d.clip).map(|c| (t, c))) {
                let idx = match d.kind {
                    DragKind::Move { .. } => d.cur_track,
                    _ => app.project.track_index(d.track).unwrap_or(0),
                };
                let y = rect.top() + idx as f32 * TRACK_H;
                let r = Rect::from_min_max(pos2(l.x_of(d.cur_start), y + 2.0), pos2(l.x_of(d.cur_start + d.cur_len), y + TRACK_H - 3.0));
                p.rect_filled(r, 3, with_alpha(rgb(track.color), 0.35));
                p.rect_stroke(r, 3, Stroke::new(1.5, TEXT), StrokeKind::Inside);
                p.text(r.min + vec2(4.0, 2.0), Align2::LEFT_TOP, format!("{}  {:.2}", clip.name, d.cur_start / bpb + 1.0), prop(11.0), TEXT);
            }
        }
        // drop target highlight
        if resp.dnd_hover_payload::<PathBuf>().is_some() {
            if let Some(pp) = pointer {
                let idx = l.track_at(pp.y);
                let y = rect.top() + idx as f32 * TRACK_H;
                let r = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), TRACK_H));
                p.rect_stroke(r, 2, Stroke::new(2.0, ACCENT3), StrokeKind::Inside);
                p.vline(pp.x, r.y_range(), Stroke::new(2.0, ACCENT3));
                let label = if idx < tracks.len() { "Drop to insert here" } else { "Drop to insert on a new track" };
                p.text(pos2(pp.x + 6.0, y + 4.0), Align2::LEFT_TOP, label, prop(11.0), ACCENT3);
            }
        }
        // playhead and recording
        let px = l.x_of(app.playhead_beats());
        if let Some(rec) = &app.recording {
            let a = l.x_of(rec.start_beat);
            for (i, t) in tracks.iter().enumerate() {
                if rec.audio_tracks.contains(&t.id) || rec.midi_tracks.contains(&t.id) {
                    let y = rect.top() + i as f32 * TRACK_H;
                    p.rect_filled(Rect::from_min_max(pos2(a, y + 2.0), pos2(px.max(a), y + TRACK_H - 3.0)), 2, with_alpha(REC, 0.35));
                }
            }
        }
        p.vline(px, clip_rect.y_range(), Stroke::new(1.5, ACCENT3));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_clip(p: &egui::Painter, app: &crate::app::App, c: &Clip, color: Color32, r: Rect, selected: bool, view: Rect, alpha: f32) {
    let fade = |c: Color32| with_alpha(c, alpha);
    let body = if c.muted { with_alpha(darken(color, 0.6), 0.6 * alpha) } else { fade(darken(color, 0.5)) };
    p.rect_filled(r, 3, body);
    let head = Rect::from_min_size(r.min, vec2(r.width(), CLIP_HEADER));
    p.rect_filled(head, egui::CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, fade(if c.muted { darken(color, 0.5) } else { color }));
    let content = Rect::from_min_max(pos2(r.left(), r.top() + CLIP_HEADER), r.max);
    let ppb = app.px_per_beat as f64;
    let vis_x0 = r.left().max(view.left());
    let vis_x1 = r.right().min(view.right());
    match &c.content {
        ClipContent::Audio(a) => {
            if let Some(src) = app.clip_renders.get(&c.id) {
                let sr = src.sample_rate as f64;
                let factor = if a.stretch && a.source_bpm > 0.0 { a.source_bpm / app.project.bpm } else { 1.0 };
                let offset = a.offset_secs * factor * sr;
                let secs_per_px = 60.0 / app.project.bpm / ppb;
                let len = src.len() as f64;
                let mid = content.center().y;
                let half = content.height() / 2.0 - 2.0;
                let wave = fade(lighten(color, 0.55));
                let mut shapes = Vec::with_capacity((vis_x1 - vis_x0).max(0.0) as usize);
                let mut x = vis_x0.floor();
                while x < vis_x1 {
                    let t0 = ((x - r.left()) as f64) * secs_per_px * sr + offset;
                    let t1 = t0 + secs_per_px * sr;
                    let (mut s0, mut s1) = (t0, t1);
                    if a.looped && len > 0.0 {
                        s0 = s0.rem_euclid(len);
                        s1 = s0 + (t1 - t0);
                    }
                    if s0 >= 0.0 && s0 < len {
                        let (mn, mx) = src.range_peak(s0 as usize, (s1.ceil() as usize).max(s0 as usize + 1));
                        shapes.push(Shape::line_segment(
                            [pos2(x, mid - mx.clamp(-1.0, 1.0) * half), pos2(x, mid - mn.clamp(-1.0, 1.0) * half + 0.5)],
                            Stroke::new(1.0, wave),
                        ));
                    }
                    x += 1.0;
                }
                p.extend(shapes);
                if a.looped && len > 0.0 {
                    let loop_px = (len / sr / secs_per_px) as f32;
                    if loop_px > 6.0 {
                        let first = ((-offset / sr) / secs_per_px) as f32;
                        let mut x = r.left() + first + loop_px;
                        while x < r.right() {
                            if x > vis_x0 && x < vis_x1 {
                                p.add(Shape::convex_polygon(
                                    vec![pos2(x - 4.0, content.top()), pos2(x + 4.0, content.top()), pos2(x, content.top() + 6.0)],
                                    TEXT,
                                    Stroke::NONE,
                                ));
                            }
                            x += loop_px;
                        }
                    }
                }
                let fi = (a.fade_in * ppb) as f32;
                let fo = (a.fade_out * ppb) as f32;
                if fi > 1.0 {
                    p.add(Shape::convex_polygon(
                        vec![pos2(r.left(), content.top()), pos2(r.left() + fi, content.top()), pos2(r.left(), content.bottom())],
                        with_alpha(BG, 0.5),
                        Stroke::NONE,
                    ));
                }
                if fo > 1.0 {
                    p.add(Shape::convex_polygon(
                        vec![pos2(r.right() - fo, content.top()), pos2(r.right(), content.top()), pos2(r.right(), content.bottom())],
                        with_alpha(BG, 0.5),
                        Stroke::NONE,
                    ));
                }
            }
        }
        ClipContent::Midi(m) => {
            if !m.notes.is_empty() {
                let lo = m.notes.iter().map(|n| n.pitch).min().unwrap_or(60) as f32;
                let hi = m.notes.iter().map(|n| n.pitch).max().unwrap_or(60) as f32;
                let range = (hi - lo).max(8.0);
                let nh = (content.height() - 6.0) / (range + 1.0);
                let pat = m.pattern_len.max(0.0625);
                let reps = (c.length / pat).ceil() as usize;
                let note_color = fade(lighten(color, 0.6));
                for k in 0..reps.max(1) {
                    let base = c.start + k as f64 * pat;
                    let bx = r.left() + (k as f64 * pat * ppb) as f32;
                    if bx > vis_x1 {
                        break;
                    }
                    if k > 0 {
                        p.vline(bx, content.y_range(), Stroke::new(1.0, with_alpha(color, 0.5)));
                    }
                    for n in &m.notes {
                        if n.start >= pat || base + n.start >= c.start + c.length {
                            continue;
                        }
                        let x = bx + (n.start * ppb) as f32;
                        let w = ((n.length.min(c.start + c.length - base - n.start)) * ppb).max(1.5) as f32;
                        let y = content.top() + 3.0 + (hi - n.pitch as f32 + (range - (hi - lo)) / 2.0) * nh;
                        p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(w, nh.max(1.5))), 1, note_color);
                    }
                }
            }
        }
    }
    let label = match &c.content {
        ClipContent::Audio(a) if a.stretch => format!("{}  ♩{:.0}", c.name, a.source_bpm),
        _ => c.name.clone(),
    };
    if r.width() > 24.0 {
        let x = r.left().max(view.left()) + 4.0;
        let text_clip = Rect::from_min_max(pos2(x, r.top()), pos2(r.right() - 3.0, r.top() + CLIP_HEADER));
        p.with_clip_rect(text_clip.intersect(view)).text(pos2(x, r.top() + 1.0), Align2::LEFT_TOP, label, prop(11.0), hex(0x121316));
    }
    let border = if selected { Stroke::new(2.0, TEXT) } else { Stroke::new(1.0, BORDER) };
    p.rect_stroke(r, 3, border, StrokeKind::Inside);
}
