//! Piano roll editor for MIDI clips (FL Studio-style: keyboard on the left,
//! velocity lane at the bottom).

use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::View;
use super::style::*;
use super::timeline::grid_step;
use crate::app::{App, Message, Tool};
use crate::model::{ClipContent, MidiClip, Note};

const KEYS_W: f32 = 58.0;
const HEAD_H: f32 = 20.0;
const VEL_H: f32 = 64.0;

#[derive(Clone, Copy)]
pub enum PrDrag {
    Move { index: usize, grab: f64, pitch: u8, start: f64, len: f64, moved: bool },
    Resize { index: usize, pitch: u8, start: f64, len: f64 },
    Key(u8),
    Velocity,
}

fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// Coordinate mapping for one frame.
#[derive(Clone, Copy)]
struct Geo {
    r: Rect,
    scroll: f64,
    ppb: f32,
    kh: f32,
    top_key: f32,
}

impl Geo {
    fn new(app: &App, r: Rect) -> Self {
        Self { r, scroll: app.pr.scroll_beats, ppb: app.pr.px_per_beat, kh: app.pr.key_height, top_key: app.pr.top_key }
    }
    fn vel_top(&self) -> f32 {
        self.r.bottom() - VEL_H
    }
    fn beat_at(&self, x: f32) -> f64 {
        self.scroll + (x - self.r.left() - KEYS_W) as f64 / self.ppb as f64
    }
    fn x_of(&self, b: f64) -> f32 {
        self.r.left() + KEYS_W + ((b - self.scroll) * self.ppb as f64) as f32
    }
    fn pitch_at(&self, y: f32) -> u8 {
        let p = self.top_key - ((y - self.r.top() - HEAD_H) / self.kh).floor();
        p.clamp(0.0, 127.0) as u8
    }
    fn y_of(&self, pitch: u8) -> f32 {
        self.r.top() + HEAD_H + (self.top_key - pitch as f32) * self.kh
    }
    fn hit(&self, m: &MidiClip, p: Pos2) -> Option<(usize, bool)> {
        let beat = self.beat_at(p.x);
        let pitch = self.pitch_at(p.y);
        m.notes.iter().enumerate().rev().find_map(|(i, n)| {
            if n.pitch == pitch && beat >= n.start && beat <= n.start + n.length {
                Some((i, self.x_of(n.start + n.length) - p.x < 6.0))
            } else {
                None
            }
        })
    }
}

fn selected_midi(app: &App) -> Option<(&MidiClip, [u8; 3])> {
    let (t, c) = app.selected_clip()?;
    match &c.content {
        ClipContent::Midi(m) => Some((m, t.color)),
        _ => None,
    }
}

impl View<'_> {
    pub fn piano_roll_canvas(&mut self, ui: &mut Ui) {
        let app = self.app;
        let size = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let p = ui.painter_at(rect);
        let Some((m, tcolor)) = selected_midi(app) else {
            p.rect_filled(rect, 0, BG);
            p.text(
                rect.min + vec2(20.0, 20.0),
                Align2::LEFT_TOP,
                "Select a MIDI clip (or click an instrument lane with the Draw tool) to edit notes here.",
                prop(14.0),
                DIM,
            );
            return;
        };
        let g = Geo::new(app, rect);
        let vel_top = g.vel_top();
        let bpb = app.project.beats_per_bar();
        let color = rgb(tcolor);
        self.piano_roll_input(ui, &resp, g, m);

        // ---- painting
        p.rect_filled(rect, 0, BG);
        let rows = ((vel_top - rect.top() - HEAD_H) / g.kh).ceil() as i32 + 1;
        for r in 0..rows {
            let pitch = g.top_key as i32 - r;
            if !(0..=127).contains(&pitch) {
                continue;
            }
            let y = rect.top() + HEAD_H + r as f32 * g.kh;
            let c = if is_black(pitch as u8) { hex(0x1a1c1f) } else { hex(0x222529) };
            p.rect_filled(Rect::from_min_size(pos2(rect.left() + KEYS_W, y), vec2(rect.width(), g.kh)), 0, c);
            if pitch % 12 == 0 {
                p.hline((rect.left() + KEYS_W)..=rect.right(), y + g.kh - 0.5, Stroke::new(1.0, GRID_BAR));
            }
        }
        let pend = g.x_of(m.pattern_len);
        if pend < rect.right() {
            let x = pend.max(rect.left() + KEYS_W);
            p.rect_filled(Rect::from_min_max(pos2(x, rect.top() + HEAD_H), pos2(rect.right(), vel_top)), 0, with_alpha(Color32::BLACK, 0.35));
        }
        let step = grid_step(g.ppb, bpb, 14.0);
        let mut b = (g.scroll / step).floor() * step;
        let end = g.scroll + (rect.width() - KEYS_W) as f64 / g.ppb as f64;
        while b <= end {
            let x = g.x_of(b);
            if x >= rect.left() + KEYS_W {
                let is_bar = (b / bpb - (b / bpb).round()).abs() < 1e-6;
                let is_beat = (b - b.round()).abs() < 1e-6;
                let c = if is_bar { DIM } else if is_beat { GRID_BAR } else { GRID };
                p.vline(x, (rect.top() + HEAD_H)..=vel_top, Stroke::new(1.0, c));
                p.vline(x, vel_top..=rect.bottom(), Stroke::new(1.0, GRID));
                if is_bar {
                    p.text(pos2(x + 3.0, rect.top() + 3.0), Align2::LEFT_TOP, format!("{}", (b / bpb).round() as i64 + 1), prop(11.0), TEXT);
                }
            }
            b += step;
        }
        p.hline(rect.x_range(), rect.top() + HEAD_H - 0.5, Stroke::new(1.0, BORDER));
        let dragged_index = match self.st.pr_drag {
            Some(PrDrag::Move { index, moved: true, .. } | PrDrag::Resize { index, .. }) => Some(index),
            _ => None,
        };
        let notes_painter = p.with_clip_rect(Rect::from_min_max(pos2(rect.left() + KEYS_W, rect.top() + HEAD_H), rect.max));
        for (i, n) in m.notes.iter().enumerate() {
            if dragged_index != Some(i) {
                draw_note(&notes_painter, g, n, color);
            }
        }
        match self.st.pr_drag {
            Some(PrDrag::Move { pitch, start, len, moved: true, index, .. }) | Some(PrDrag::Resize { pitch, start, len, index }) => {
                let vel = m.notes.get(index).map(|n| n.velocity).unwrap_or(100);
                draw_note(&notes_painter, g, &Note { pitch, start, length: len, velocity: vel }, lighten(color, 0.2));
            }
            _ => {}
        }
        // keyboard
        let keys = p.with_clip_rect(Rect::from_min_max(pos2(rect.left(), rect.top() + HEAD_H), pos2(rect.left() + KEYS_W, vel_top)));
        for r in 0..rows {
            let pitch = g.top_key as i32 - r;
            if !(0..=127).contains(&pitch) {
                continue;
            }
            let y = rect.top() + HEAD_H + r as f32 * g.kh;
            let black = is_black(pitch as u8);
            let held = matches!(self.st.pr_drag, Some(PrDrag::Key(k)) if k as i32 == pitch);
            let fill = if held { ACCENT3 } else if black { hex(0x1a1b1e) } else { hex(0xeeeff1) };
            keys.rect_filled(Rect::from_min_size(pos2(rect.left(), y), vec2(KEYS_W, g.kh)), 0, fill);
            keys.hline(rect.left()..=rect.left() + KEYS_W, y + g.kh - 0.5, Stroke::new(1.0, hex(0x888888)));
            if pitch % 12 == 0 || g.kh >= 14.0 {
                keys.text(
                    pos2(rect.left() + KEYS_W - 4.0, y + g.kh / 2.0),
                    Align2::RIGHT_CENTER,
                    format!("{}{}", NAMES[(pitch % 12) as usize], pitch / 12 - 1),
                    prop(9.5),
                    if black { hex(0xbbbbbb) } else { hex(0x303030) },
                );
            }
        }
        // velocity lane
        p.hline(rect.x_range(), vel_top, Stroke::new(1.0, BORDER));
        p.rect_filled(Rect::from_min_max(pos2(rect.left(), vel_top + 1.0), pos2(rect.left() + KEYS_W, rect.bottom())), 0, PANEL);
        p.text(pos2(rect.left() + 4.0, vel_top + 6.0), Align2::LEFT_TOP, "Velocity", prop(10.0), DIM);
        // playhead within the clip
        if let Some((_, c)) = app.selected_clip() {
            let rel = app.playhead_beats() - c.start;
            if rel >= 0.0 && rel <= c.length {
                let x = g.x_of(rel % m.pattern_len.max(0.0625));
                if x >= rect.left() + KEYS_W {
                    p.vline(x, (rect.top() + HEAD_H)..=vel_top, Stroke::new(1.5, ACCENT3));
                }
            }
        }
    }

    fn piano_roll_input(&mut self, ui: &Ui, resp: &egui::Response, g: Geo, m: &MidiClip) {
        let app = self.app;
        let bpb = app.project.beats_per_bar();
        let vel_top = g.vel_top();
        let rect = g.r;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let shift = ui.input(|i| i.modifiers.shift);
        let (pressed, secondary, down, released) =
            ui.input(|i| (i.pointer.primary_pressed(), i.pointer.secondary_pressed(), i.pointer.primary_down(), i.pointer.primary_released()));
        if pressed && resp.hovered() {
            if let Some(p) = pointer.filter(|p| p.y >= rect.top() + HEAD_H) {
                if p.x < rect.left() + KEYS_W && p.y < vel_top {
                    let k = g.pitch_at(p.y);
                    self.st.pr_drag = Some(PrDrag::Key(k));
                    self.send(Message::NotePreview(k, true));
                } else if p.y >= vel_top {
                    self.st.pr_drag = Some(PrDrag::Velocity);
                    self.velocity_at(m, p, g);
                } else {
                    match g.hit(m, p) {
                        Some((i, _)) if app.tool == Tool::Erase => self.send(Message::NoteDelete(i)),
                        Some((i, edge)) => {
                            let n = m.notes[i];
                            self.st.pr_drag = Some(if edge {
                                PrDrag::Resize { index: i, pitch: n.pitch, start: n.start, len: n.length }
                            } else {
                                PrDrag::Move { index: i, grab: g.beat_at(p.x) - n.start, pitch: n.pitch, start: n.start, len: n.length, moved: false }
                            });
                        }
                        None if app.tool != Tool::Erase => {
                            let beat = g.beat_at(p.x);
                            let start = if shift { beat } else { app.snap.floor(beat, bpb) };
                            let len = app.pr.note_len.max(app.snap.step(bpb).unwrap_or(0.25).min(1.0));
                            self.send(Message::NoteAdd(g.pitch_at(p.y), start.max(0.0), len));
                        }
                        None => {}
                    }
                }
            }
        } else if secondary && resp.hovered() {
            if let Some((i, _)) = pointer.and_then(|p| g.hit(m, p)) {
                self.send(Message::NoteDelete(i));
            }
        }
        if down {
            if let Some(p) = pointer {
                let snap = |b: f64| if shift { b } else { app.snap.apply(b, bpb) };
                match self.st.pr_drag {
                    Some(PrDrag::Move { index, grab, len, .. }) => {
                        let start = snap(g.beat_at(p.x) - grab).max(0.0);
                        let pitch = g.pitch_at(p.y.clamp(rect.top() + HEAD_H, vel_top - 1.0));
                        self.st.pr_drag = Some(PrDrag::Move { index, grab, pitch, start, len, moved: true });
                    }
                    Some(PrDrag::Resize { index, pitch, start, .. }) => {
                        let len = (snap(g.beat_at(p.x)) - start).max(1.0 / 32.0);
                        self.st.pr_drag = Some(PrDrag::Resize { index, pitch, start, len });
                    }
                    Some(PrDrag::Velocity) => self.velocity_at(m, p, g),
                    Some(PrDrag::Key(k)) => {
                        if p.x < rect.left() + KEYS_W && p.y > rect.top() + HEAD_H && p.y < vel_top {
                            let nk = g.pitch_at(p.y);
                            if nk != k {
                                self.st.pr_drag = Some(PrDrag::Key(nk));
                                self.send(Message::NotePreview(k, false));
                                self.send(Message::NotePreview(nk, true));
                            }
                        }
                    }
                    None => {}
                }
            }
        }
        if released {
            match self.st.pr_drag.take() {
                Some(PrDrag::Move { index, pitch, start, len, moved: true, .. }) | Some(PrDrag::Resize { index, pitch, start, len }) => {
                    self.send(Message::NoteEdit(index, pitch, start, len));
                }
                Some(PrDrag::Key(k)) => self.send(Message::NotePreview(k, false)),
                _ => {}
            }
        }
        if resp.hovered() {
            let (zoom, delta) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if (zoom - 1.0).abs() > 1e-4 {
                self.send(Message::PrZoom(zoom));
            } else if delta.x.abs() > 0.1 {
                self.send(Message::PrScroll(-(delta.x as f64) / g.ppb as f64, 0.0));
            } else if delta.y.abs() > 0.1 {
                self.send(Message::PrScroll(0.0, delta.y / g.kh));
            }
            let icon = match (self.st.pr_drag, pointer) {
                (Some(PrDrag::Move { .. }), _) => CursorIcon::Grabbing,
                (Some(PrDrag::Resize { .. }), _) => CursorIcon::ResizeHorizontal,
                (None, Some(p)) if p.x < rect.left() + KEYS_W => CursorIcon::PointingHand,
                (None, Some(p)) => match g.hit(m, p) {
                    Some((_, true)) => CursorIcon::ResizeHorizontal,
                    Some(_) => CursorIcon::Grab,
                    None => CursorIcon::Crosshair,
                },
                _ => CursorIcon::Default,
            };
            ui.ctx().set_cursor_icon(icon);
        }
    }

    fn velocity_at(&mut self, m: &MidiClip, p: Pos2, g: Geo) {
        let beat = g.beat_at(p.x);
        let Some(i) = m
            .notes
            .iter()
            .enumerate()
            .filter(|(_, n)| beat >= n.start - 0.05 && beat <= n.start + n.length.max(0.1))
            .min_by(|a, b| (a.1.start - beat).abs().total_cmp(&(b.1.start - beat).abs()))
            .map(|(i, _)| i)
        else {
            return;
        };
        let v = (1.0 - (p.y - g.vel_top()) / VEL_H).clamp(0.0, 1.0) * 127.0;
        let v = v.round().max(1.0) as u8;
        if m.notes[i].velocity != v {
            self.send(Message::NoteVelocity(i, v));
        }
    }
}

fn draw_note(p: &egui::Painter, g: Geo, n: &Note, color: Color32) {
    let x = g.x_of(n.start);
    let w = ((n.length * g.ppb as f64) as f32).max(3.0);
    let y = g.y_of(n.pitch);
    let vel_top = g.vel_top();
    if y + g.kh < g.r.top() + HEAD_H || y > vel_top {
        return;
    }
    let v = n.velocity as f32 / 127.0;
    let c = mix(darken(color, 0.5), color, v);
    let r = Rect::from_min_size(pos2(x, y + 1.0), vec2(w, g.kh - 2.0));
    p.rect_filled(r, 2, lighten(c, 0.15));
    p.rect_stroke(r, 2, Stroke::new(1.0, darken(color, 0.6)), StrokeKind::Inside);
    if g.kh >= 11.0 && w > 22.0 {
        p.text(pos2(x + 3.0, y + g.kh / 2.0), Align2::LEFT_CENTER, format!("{}{}", NAMES[(n.pitch % 12) as usize], n.pitch as i32 / 12 - 1), prop(9.0), hex(0x101010));
    }
    // velocity stem
    let bottom = g.r.bottom();
    let top = bottom - v * (VEL_H - 6.0);
    let stem = lighten(color, 0.3);
    p.rect_filled(Rect::from_min_max(pos2(x, top), pos2(x + 3.0, bottom)), 0, stem);
    p.rect_filled(Rect::from_min_size(pos2(x, top), vec2(8.0f32.min(w), 2.0)), 0, stem);
}
