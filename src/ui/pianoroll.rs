//! Piano roll editor for MIDI clips.

use iced::mouse::{self, Button, Cursor, ScrollDelta};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Stroke, Text};
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, Theme, keyboard};

use super::style::*;
use super::timeline::grid_step;
use crate::app::{App, Message, Tool};
use crate::model::{ClipContent, MidiClip, Note};

const KEYS_W: f32 = 58.0;
const HEAD_H: f32 = 20.0;
const VEL_H: f32 = 64.0;

pub struct PianoRoll<'a> {
    pub app: &'a App,
}

#[derive(Clone, Copy)]
enum PrDrag {
    Move { index: usize, grab: f64, pitch: u8, start: f64, len: f64, moved: bool },
    Resize { index: usize, pitch: u8, start: f64, len: f64 },
    Key(u8),
    Velocity,
}

#[derive(Default)]
pub struct PrState {
    drag: Option<PrDrag>,
    mods: keyboard::Modifiers,
}

fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

impl PianoRoll<'_> {
    fn clip(&self) -> Option<(&MidiClip, [u8; 3])> {
        let (t, c) = self.app.selected_clip()?;
        match &c.content {
            ClipContent::Midi(m) => Some((m, t.color)),
            _ => None,
        }
    }
    fn beat_at(&self, x: f32) -> f64 {
        self.app.pr.scroll_beats + (x - KEYS_W) as f64 / self.app.pr.px_per_beat as f64
    }
    fn x_of(&self, b: f64) -> f32 {
        KEYS_W + ((b - self.app.pr.scroll_beats) * self.app.pr.px_per_beat as f64) as f32
    }
    fn pitch_at(&self, y: f32) -> u8 {
        let p = self.app.pr.top_key - ((y - HEAD_H) / self.app.pr.key_height).floor();
        p.clamp(0.0, 127.0) as u8
    }
    fn y_of(&self, pitch: u8) -> f32 {
        HEAD_H + (self.app.pr.top_key - pitch as f32) * self.app.pr.key_height
    }
    fn hit(&self, m: &MidiClip, p: Point) -> Option<(usize, bool)> {
        let beat = self.beat_at(p.x);
        let pitch = self.pitch_at(p.y);
        m.notes.iter().enumerate().rev().find_map(|(i, n)| {
            if n.pitch == pitch && beat >= n.start && beat <= n.start + n.length {
                let x1 = self.x_of(n.start + n.length);
                Some((i, x1 - p.x < 6.0))
            } else {
                None
            }
        })
    }
}

impl canvas::Program<Message> for PianoRoll<'_> {
    type State = PrState;

    fn update(&self, state: &mut PrState, event: &Event, bounds: Rectangle, cursor: Cursor) -> Option<Action<Message>> {
        let app = self.app;
        let bpb = app.project.beats_per_bar();
        let vel_top = bounds.height - VEL_H;
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(m)) = event {
            state.mods = *m;
            return None;
        }
        let (m, _) = self.clip()?;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                if p.y < HEAD_H {
                    return None;
                }
                if p.x < KEYS_W && p.y < vel_top {
                    let k = self.pitch_at(p.y);
                    state.drag = Some(PrDrag::Key(k));
                    return Some(Action::publish(Message::NotePreview(k, true)).and_capture());
                }
                if p.y >= vel_top {
                    state.drag = Some(PrDrag::Velocity);
                    return self.velocity_at(m, p, bounds).map(|a| a.and_capture());
                }
                match self.hit(m, p) {
                    Some((i, _)) if app.tool == Tool::Erase => {
                        return Some(Action::publish(Message::NoteDelete(i)).and_capture());
                    }
                    Some((i, edge)) => {
                        let n = m.notes[i];
                        state.drag = Some(if edge {
                            PrDrag::Resize { index: i, pitch: n.pitch, start: n.start, len: n.length }
                        } else {
                            PrDrag::Move { index: i, grab: self.beat_at(p.x) - n.start, pitch: n.pitch, start: n.start, len: n.length, moved: false }
                        });
                        return Some(Action::request_redraw().and_capture());
                    }
                    None => {
                        if app.tool == Tool::Erase {
                            return None;
                        }
                        let beat = self.beat_at(p.x);
                        let start = if state.mods.shift() { beat } else { app.snap.floor(beat, bpb) };
                        let len = app.pr.note_len.max(app.snap.step(bpb).unwrap_or(0.25).min(1.0));
                        return Some(Action::publish(Message::NoteAdd(self.pitch_at(p.y), start.max(0.0), len)).and_capture());
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(Button::Right)) => {
                let p = cursor.position_in(bounds)?;
                if let Some((i, _)) = self.hit(m, p) {
                    return Some(Action::publish(Message::NoteDelete(i)).and_capture());
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let p = cursor.position_from(bounds.position())?;
                let free = state.mods.shift();
                let snap = |b: f64| if free { b } else { app.snap.apply(b, bpb) };
                match state.drag.as_mut()? {
                    PrDrag::Move { grab, pitch, start, moved, .. } => {
                        *start = snap(self.beat_at(p.x) - *grab).max(0.0);
                        *pitch = self.pitch_at(p.y.clamp(HEAD_H, vel_top - 1.0));
                        *moved = true;
                        return Some(Action::request_redraw());
                    }
                    PrDrag::Resize { start, len, .. } => {
                        let end = snap(self.beat_at(p.x));
                        *len = (end - *start).max(1.0 / 32.0);
                        return Some(Action::request_redraw());
                    }
                    PrDrag::Velocity => return self.velocity_at(m, p, bounds),
                    PrDrag::Key(k) => {
                        if p.x < KEYS_W && p.y > HEAD_H && p.y < vel_top {
                            let nk = self.pitch_at(p.y);
                            if nk != *k {
                                let old = *k;
                                *k = nk;
                                return Some(Action::publish(Message::NotePreview(old, false)));
                            }
                        }
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => {
                match state.drag.take()? {
                    PrDrag::Move { index, pitch, start, len, moved, .. } => {
                        if moved {
                            return Some(Action::publish(Message::NoteEdit(index, pitch, start, len)));
                        }
                    }
                    PrDrag::Resize { index, pitch, start, len } => {
                        return Some(Action::publish(Message::NoteEdit(index, pitch, start, len)));
                    }
                    PrDrag::Key(k) => return Some(Action::publish(Message::NotePreview(k, false))),
                    PrDrag::Velocity => {}
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_in(bounds)?;
                let (dx, dy) = match delta {
                    ScrollDelta::Lines { x, y } => (*x, *y),
                    ScrollDelta::Pixels { x, y } => (x / 30.0, y / 30.0),
                };
                if state.mods.command() {
                    return Some(Action::publish(Message::PrZoom(if dy > 0.0 { 1.2 } else { 1.0 / 1.2 })).and_capture());
                }
                if state.mods.shift() || dx.abs() > dy.abs() {
                    let d = if dx.abs() > dy.abs() { dx } else { dy };
                    return Some(
                        Action::publish(Message::PrScroll(-(d as f64) * 40.0 / app.pr.px_per_beat as f64, 0.0)).and_capture(),
                    );
                }
                return Some(Action::publish(Message::PrScroll(0.0, (dy * 3.0).round())).and_capture());
            }
            _ => {}
        }
        None
    }

    fn draw(&self, state: &PrState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<Geometry> {
        let app = self.app;
        let pr = &app.pr;
        let bpb = app.project.beats_per_bar();
        let vel_top = bounds.height - VEL_H;
        let Some((m, tcolor)) = self.clip() else {
            let mut f = Frame::new(renderer, bounds.size());
            f.fill_rectangle(Point::ORIGIN, bounds.size(), BG);
            f.fill_text(Text {
                content: "Select a MIDI clip (or double-click an instrument track lane to create one) to edit notes here.".into(),
                position: Point::new(20.0, 20.0),
                color: DIM,
                size: Pixels(14.0),
                ..Text::default()
            });
            return vec![f.into_geometry()];
        };
        let color = rgb(tcolor);
        let geo = app.caches.piano.draw(renderer, bounds.size(), |f| {
            f.fill_rectangle(Point::ORIGIN, bounds.size(), BG);
            // rows
            let rows = ((vel_top - HEAD_H) / pr.key_height).ceil() as i32 + 1;
            for r in 0..rows {
                let pitch = pr.top_key as i32 - r;
                if !(0..=127).contains(&pitch) {
                    continue;
                }
                let y = HEAD_H + r as f32 * pr.key_height;
                let c = if is_black(pitch as u8) { Color::from_rgb8(0x1a, 0x1b, 0x1e) } else { Color::from_rgb8(0x22, 0x23, 0x26) };
                f.fill_rectangle(Point::new(KEYS_W, y), Size::new(bounds.width, pr.key_height), c);
                if pitch % 12 == 0 {
                    f.fill_rectangle(Point::new(KEYS_W, y + pr.key_height - 1.0), Size::new(bounds.width, 1.0), GRID_BAR);
                }
            }
            // pattern area beyond length darkened
            let pend = self.x_of(m.pattern_len);
            if pend < bounds.width {
                f.fill_rectangle(Point::new(pend.max(KEYS_W), HEAD_H), Size::new(bounds.width - pend.max(KEYS_W), vel_top - HEAD_H), with_alpha(Color::BLACK, 0.35));
            }
            // grid
            let step = grid_step(pr.px_per_beat, bpb, 14.0);
            let mut b = (pr.scroll_beats / step).floor() * step;
            let end = pr.scroll_beats + (bounds.width - KEYS_W) as f64 / pr.px_per_beat as f64;
            while b <= end {
                let x = self.x_of(b);
                if x >= KEYS_W {
                    let is_bar = (b / bpb - (b / bpb).round()).abs() < 1e-6;
                    let is_beat = (b - b.round()).abs() < 1e-6;
                    let c = if is_bar { DIM } else if is_beat { GRID_BAR } else { GRID };
                    f.fill_rectangle(Point::new(x, HEAD_H), Size::new(1.0, vel_top - HEAD_H), c);
                    f.fill_rectangle(Point::new(x, vel_top), Size::new(1.0, VEL_H), GRID);
                    if is_bar {
                        f.fill_text(Text {
                            content: format!("{}", (b / bpb).round() as i64 + 1),
                            position: Point::new(x + 3.0, 3.0),
                            color: TEXT,
                            size: Pixels(11.0),
                            ..Text::default()
                        });
                    }
                }
                b += step;
            }
            f.fill_rectangle(Point::new(0.0, HEAD_H - 1.0), Size::new(bounds.width, 1.0), BORDER);
            // notes
            for (i, n) in m.notes.iter().enumerate() {
                if let Some(PrDrag::Move { index, moved: true, .. } | PrDrag::Resize { index, .. }) = state.drag {
                    if index == i {
                        continue;
                    }
                }
                draw_note(f, self, n, color, vel_top);
            }
            // keyboard
            {
                for r in 0..rows {
                    let pitch = pr.top_key as i32 - r;
                    if !(0..=127).contains(&pitch) {
                        continue;
                    }
                    let y = HEAD_H + r as f32 * pr.key_height;
                    let black = is_black(pitch as u8);
                    f.fill_rectangle(Point::new(0.0, y), Size::new(KEYS_W, pr.key_height), if black { Color::from_rgb8(0x1a, 0x1b, 0x1e) } else { Color::from_rgb8(0xee, 0xef, 0xf1) });
                    f.fill_rectangle(Point::new(0.0, y + pr.key_height - 1.0), Size::new(KEYS_W, 1.0), Color::from_rgb8(0x88, 0x88, 0x88));
                    if pitch % 12 == 0 || pr.key_height >= 14.0 {
                        f.fill_text(Text {
                            content: format!("{}{}", NAMES[(pitch % 12) as usize], pitch / 12 - 1),
                            position: Point::new(KEYS_W - 30.0, y + (pr.key_height - 10.0) / 2.0 - 1.0),
                            color: if black { Color::from_rgb8(0xbb, 0xbb, 0xbb) } else { Color::from_rgb8(0x30, 0x30, 0x30) },
                            size: Pixels(9.5),
                            ..Text::default()
                        });
                    }
                }
            }
            // velocity lane
            f.fill_rectangle(Point::new(0.0, vel_top), Size::new(bounds.width, 1.0), BORDER);
            f.fill_rectangle(Point::new(0.0, vel_top + 1.0), Size::new(KEYS_W, VEL_H), PANEL);
            f.fill_text(Text { content: "Velocity".into(), position: Point::new(4.0, vel_top + 6.0), color: DIM, size: Pixels(10.0), ..Text::default() });

        });
        let mut over = Frame::new(renderer, bounds.size());
        match state.drag {
            Some(PrDrag::Move { pitch, start, len, moved: true, index, .. }) | Some(PrDrag::Resize { pitch, start, len, index }) => {
                let vel = m.notes.get(index).map(|n| n.velocity).unwrap_or(100);
                draw_note(&mut over, self, &Note { pitch, start, length: len, velocity: vel }, lighten(color, 0.2), vel_top);
            }
            Some(PrDrag::Key(k)) => {
                let y = self.y_of(k);
                over.fill_rectangle(Point::new(0.0, y), Size::new(KEYS_W, app.pr.key_height), with_alpha(ACCENT, 0.7));
            }
            _ => {}
        }
        // playhead within the clip
        if let Some((_, c)) = app.selected_clip() {
            let rel = app.playhead_beats() - c.start;
            if rel >= 0.0 && rel <= c.length {
                let rel = rel % m.pattern_len.max(0.0625);
                let x = self.x_of(rel);
                if x >= KEYS_W {
                    over.fill_rectangle(Point::new(x, HEAD_H), Size::new(1.5, vel_top - HEAD_H), ACCENT3);
                }
            }
        }
        vec![geo, over.into_geometry()]
    }

    fn mouse_interaction(&self, state: &PrState, bounds: Rectangle, cursor: Cursor) -> mouse::Interaction {
        match state.drag {
            Some(PrDrag::Move { .. }) => return mouse::Interaction::Grabbing,
            Some(PrDrag::Resize { .. }) => return mouse::Interaction::ResizingHorizontally,
            _ => {}
        }
        let Some(p) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        let Some((m, _)) = self.clip() else { return mouse::Interaction::default() };
        if p.x < KEYS_W {
            return mouse::Interaction::Pointer;
        }
        match self.hit(m, p) {
            Some((_, true)) => mouse::Interaction::ResizingHorizontally,
            Some(_) => mouse::Interaction::Grab,
            None => mouse::Interaction::Crosshair,
        }
    }
}

impl PianoRoll<'_> {
    fn velocity_at(&self, m: &MidiClip, p: Point, bounds: Rectangle) -> Option<Action<Message>> {
        let vel_top = bounds.height - VEL_H;
        let beat = self.beat_at(p.x);
        let i = m
            .notes
            .iter()
            .enumerate()
            .filter(|(_, n)| beat >= n.start - 0.05 && beat <= n.start + n.length.max(0.1))
            .min_by(|a, b| (a.1.start - beat).abs().total_cmp(&(b.1.start - beat).abs()))
            .map(|(i, _)| i)?;
        let v = (1.0 - (p.y - vel_top) / VEL_H).clamp(0.0, 1.0) * 127.0;
        Some(Action::publish(Message::NoteVelocity(i, v.round().max(1.0) as u8)))
    }
}

fn draw_note(f: &mut Frame, pr: &PianoRoll, n: &Note, color: Color, vel_top: f32) {
    let kh = pr.app.pr.key_height;
    let x = pr.x_of(n.start);
    let w = ((n.length * pr.app.pr.px_per_beat as f64) as f32).max(3.0);
    let y = pr.y_of(n.pitch);
    if y + kh < HEAD_H || y > vel_top || x + w < KEYS_W {
        return;
    }
    let v = n.velocity as f32 / 127.0;
    let c = Color { r: color.r * (0.5 + 0.5 * v), g: color.g * (0.5 + 0.5 * v), b: color.b * (0.5 + 0.5 * v), a: 1.0 };
    let x0 = x.max(KEYS_W);
    let w = w - (x0 - x);
    if w <= 0.0 {
        return;
    }
    f.fill_rectangle(Point::new(x0, y + 1.0), Size::new(w, kh - 2.0), lighten(c, 0.15));
    f.stroke_rectangle(Point::new(x0, y + 1.0), Size::new(w, kh - 2.0), Stroke::default().with_color(darken(color, 0.6)).with_width(1.0));
    if kh >= 11.0 && w > 22.0 {
        f.fill_text(Text {
            content: format!("{}{}", NAMES[(n.pitch % 12) as usize], n.pitch as i32 / 12 - 1),
            position: Point::new(x0 + 2.0, y + (kh - 10.0) / 2.0),
            color: Color::from_rgb8(0x10, 0x10, 0x10),
            size: Pixels(9.0),
            ..Text::default()
        });
    }
    // velocity stem
    let bottom = vel_top + VEL_H;
    let top = bottom - v * (VEL_H - 6.0);
    f.fill_rectangle(Point::new(x0, top), Size::new(3.0, bottom - top), lighten(color, 0.3));
    f.fill_rectangle(Point::new(x0, top), Size::new(8.0f32.min(w), 2.0), lighten(color, 0.3));
}
