//! Arrangement timeline (Acid-style track view) and the time ruler.

use std::time::Instant;

use iced::mouse::{self, Button, Cursor, ScrollDelta};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, Theme, keyboard};

use super::style::*;
use crate::app::{App, ClipEdit, Message, Tool};
use crate::model::{Clip, ClipContent, Id, TrackKind};

pub const TRACK_H: f32 = 80.0;
pub const RULER_H: f32 = 52.0;
const EDGE: f32 = 7.0;
const CLIP_HEADER: f32 = 14.0;

fn text(frame: &mut Frame, s: impl Into<String>, p: Point, size: f32, color: Color) {
    frame.fill_text(Text { content: s.into(), position: p, color, size: Pixels(size), ..Text::default() });
}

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

// ---------------------------------------------------------------------------
// Ruler
// ---------------------------------------------------------------------------

pub struct Ruler<'a> {
    pub app: &'a App,
}

#[derive(Default)]
pub enum RulerDrag {
    #[default]
    None,
    Seek,
    Loop(f64, f64),
}

#[derive(Default)]
pub struct RulerState {
    drag: RulerDrag,
    mods: keyboard::Modifiers,
}

impl Ruler<'_> {
    fn beat_at(&self, x: f32) -> f64 {
        self.app.scroll_beats + x as f64 / self.app.px_per_beat as f64
    }
}

impl canvas::Program<Message> for Ruler<'_> {
    type State = RulerState;

    fn update(&self, state: &mut RulerState, event: &Event, bounds: Rectangle, cursor: Cursor) -> Option<Action<Message>> {
        let bpb = self.app.project.beats_per_bar();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => state.mods = *m,
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let beat = self.beat_at(p.x);
                if p.y < 18.0 {
                    let b = self.app.snap.apply(beat, bpb);
                    state.drag = RulerDrag::Loop(b, b);
                    return Some(Action::request_redraw().and_capture());
                }
                state.drag = RulerDrag::Seek;
                // free positioning anywhere; Shift snaps to the grid
                let b = if state.mods.shift() { self.app.snap.apply(beat, bpb) } else { beat.max(0.0) };
                return Some(Action::publish(Message::Seek(b)).and_capture());
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let p = cursor.position_from(bounds.position())?;
                let beat = self.beat_at(p.x).max(0.0);
                match &mut state.drag {
                    RulerDrag::Seek => {
                        let b = if state.mods.shift() { self.app.snap.apply(beat, bpb) } else { beat };
                        return Some(Action::publish(Message::Seek(b)));
                    }
                    RulerDrag::Loop(_, e) => {
                        *e = self.app.snap.apply(beat, bpb);
                        return Some(Action::request_redraw());
                    }
                    RulerDrag::None => {}
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => {
                let d = std::mem::take(&mut state.drag);
                if let RulerDrag::Loop(a, b) = d {
                    return Some(Action::publish(Message::SetLoop(a, b)));
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_in(bounds)?;
                return wheel(self.app, state.mods, *delta, cursor.position_in(bounds).map(|p| self.beat_at(p.x)));
            }
            _ => {}
        }
        None
    }

    fn draw(&self, state: &RulerState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<Geometry> {
        let app = self.app;
        let ppb = app.px_per_beat;
        let bpb = app.project.beats_per_bar();
        let x_of = |b: f64| ((b - app.scroll_beats) * ppb as f64) as f32;
        let base = app.caches.ruler.draw(renderer, bounds.size(), |f| {
            f.fill_rectangle(Point::ORIGIN, bounds.size(), PANEL);
            let loop_h = 18.0;
            f.fill_rectangle(Point::ORIGIN, Size::new(bounds.width, loop_h), color_rgb(0x1e1f22));
            f.fill_rectangle(Point::new(0.0, loop_h + 14.0), Size::new(bounds.width, bounds.height - loop_h - 14.0), color_rgb(0x222326));
            // loop region
            let (ls, le) = (x_of(app.project.loop_start), x_of(app.project.loop_end));
            let lc = if app.project.loop_on { ACCENT2 } else { with_alpha(DIM, 0.5) };
            f.fill_rectangle(Point::new(ls, 2.0), Size::new((le - ls).max(1.0), loop_h - 4.0), with_alpha(lc, 0.55));
            // ticks
            let step = grid_step(ppb, bpb, 10.0);
            let label_every = grid_step(ppb, bpb, 46.0).max(bpb);
            let first = (app.scroll_beats / step).floor() * step;
            let mut b = first;
            let end = app.scroll_beats + bounds.width as f64 / ppb as f64;
            while b <= end {
                let x = x_of(b);
                let is_bar = (b / bpb - (b / bpb).round()).abs() < 1e-6;
                let h = if is_bar { bounds.height - loop_h } else { 6.0 };
                f.fill_rectangle(Point::new(x, bounds.height - h), Size::new(1.0, h), if is_bar { DIM } else { GRID_BAR });
                if (b / label_every - (b / label_every).round()).abs() < 1e-6 {
                    let bar = (b / bpb).round() as i64 + 1;
                    text(f, format!("{bar}.1"), Point::new(x + 3.0, loop_h + 1.0), 11.0, TEXT);
                    // time ruler row (Acid shows beats and time together)
                    let secs = app.project.beats_to_secs(b);
                    let t = format!("{}:{:04.1}", (secs / 60.0) as i64, secs % 60.0);
                    text(f, t, Point::new(x + 3.0, loop_h + 15.0), 9.5, DIM);
                }
                b += step;
            }
            f.fill_rectangle(Point::new(0.0, bounds.height - 1.0), Size::new(bounds.width, 1.0), BORDER);
        });
        let mut over = Frame::new(renderer, bounds.size());
        if let RulerDrag::Loop(a, b) = state.drag {
            let (a, b) = (x_of(a.min(b)), x_of(a.max(b)));
            over.fill_rectangle(Point::new(a, 2.0), Size::new((b - a).max(1.0), 14.0), with_alpha(ACCENT, 0.6));
        }
        let px = x_of(app.playhead_beats());
        let tri = Path::new(|p| {
            p.move_to(Point::new(px - 6.0, bounds.height - 10.0));
            p.line_to(Point::new(px + 6.0, bounds.height - 10.0));
            p.line_to(Point::new(px, bounds.height));
            p.close();
        });
        over.fill(&tri, ACCENT3);
        vec![base, over.into_geometry()]
    }

    fn mouse_interaction(&self, _: &RulerState, bounds: Rectangle, cursor: Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

fn color_rgb(v: u32) -> Color {
    Color::from_rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn wheel(app: &App, mods: keyboard::Modifiers, delta: ScrollDelta, beat: Option<f64>) -> Option<Action<Message>> {
    let (dx, dy) = match delta {
        ScrollDelta::Lines { x, y } => (x, y),
        ScrollDelta::Pixels { x, y } => (x / 30.0, y / 30.0),
    };
    if mods.command() {
        let f = if dy > 0.0 { 1.2 } else { 1.0 / 1.2 };
        return Some(Action::publish(Message::Zoom(f, beat.unwrap_or(app.scroll_beats))).and_capture());
    }
    if mods.shift() || dx.abs() > dy.abs() {
        let d = if dx.abs() > dy.abs() { dx } else { dy };
        let beats = -(d as f64) * 60.0 / app.px_per_beat as f64;
        return Some(Action::publish(Message::Scroll(beats)).and_capture());
    }
    None
}

// ---------------------------------------------------------------------------
// Timeline
// ---------------------------------------------------------------------------

pub struct Timeline<'a> {
    pub app: &'a App,
}

#[derive(Clone, Copy)]
enum DragKind {
    Move { grab: f64 },
    Left,
    Right,
}

#[derive(Clone, Copy)]
struct Drag {
    kind: DragKind,
    track: Id,
    clip: Id,
    orig_start: f64,
    orig_len: f64,
    cur_start: f64,
    cur_len: f64,
    cur_track: usize,
    moved: bool,
    origin: Point,
}

#[derive(Default)]
pub struct TlState {
    drag: Option<Drag>,
    mods: keyboard::Modifiers,
    last_click: Option<(Instant, Point)>,
}

enum Hit<'a> {
    Clip { track: Id, clip: &'a Clip, edge: Option<bool> },
    Track(Id),
    Empty,
}

impl Timeline<'_> {
    fn beat_at(&self, x: f32) -> f64 {
        self.app.scroll_beats + x as f64 / self.app.px_per_beat as f64
    }
    fn x_of(&self, b: f64) -> f32 {
        ((b - self.app.scroll_beats) * self.app.px_per_beat as f64) as f32
    }

    fn hit(&self, p: Point) -> Hit<'_> {
        let idx = (p.y / TRACK_H).floor() as usize;
        let Some(track) = self.app.project.tracks.get(idx) else { return Hit::Empty };
        let beat = self.beat_at(p.x);
        // topmost (last drawn) clip first
        for c in track.clips.iter().rev() {
            if beat >= c.start && beat <= c.start + c.length {
                let x0 = self.x_of(c.start);
                let x1 = self.x_of(c.start + c.length);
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
}

impl canvas::Program<Message> for Timeline<'_> {
    type State = TlState;

    fn update(&self, state: &mut TlState, event: &Event, bounds: Rectangle, cursor: Cursor) -> Option<Action<Message>> {
        let app = self.app;
        let bpb = app.project.beats_per_bar();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => state.mods = *m,
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let now = Instant::now();
                let double = state
                    .last_click
                    .is_some_and(|(t, q)| now.duration_since(t).as_millis() < 350 && (q.x - p.x).abs() < 5.0 && (q.y - p.y).abs() < 5.0);
                state.last_click = Some((now, p));
                let beat = self.beat_at(p.x);
                match self.hit(p) {
                    Hit::Clip { track, clip, edge } => {
                        if app.tool == Tool::Erase {
                            return Some(Action::publish(Message::ClipDelete(track, clip.id)).and_capture());
                        }
                        if app.tool == Tool::Split {
                            let at = if state.mods.shift() { beat } else { app.snap.apply(beat, bpb) };
                            return Some(Action::publish(Message::ClipSplit(track, clip.id, at)).and_capture());
                        }
                        if double {
                            return Some(Action::publish(Message::ClipOpen(track, clip.id)).and_capture());
                        }
                        let kind = match edge {
                            Some(false) => DragKind::Left,
                            Some(true) => DragKind::Right,
                            None => DragKind::Move { grab: beat - clip.start },
                        };
                        state.drag = Some(Drag {
                            kind,
                            track,
                            clip: clip.id,
                            orig_start: clip.start,
                            orig_len: clip.length,
                            cur_start: clip.start,
                            cur_len: clip.length,
                            cur_track: (p.y / TRACK_H) as usize,
                            moved: false,
                            origin: p,
                        });
                        return Some(Action::publish(Message::ClipSelect(Some((track, clip.id)))).and_capture());
                    }
                    Hit::Track(tid) => {
                        let kind = app.project.track(tid).map(|t| t.kind);
                        if (double || app.tool == Tool::Draw) && kind == Some(TrackKind::Instrument) {
                            return Some(Action::publish(Message::ClipCreateMidi(tid, beat)).and_capture());
                        }
                        // click in a lane: select the track and put the cursor there
                        let at = if state.mods.shift() { app.snap.apply(beat, bpb) } else { beat.max(0.0) };
                        return Some(Action::publish(Message::PlaceCursor(Some(tid), at)).and_capture());
                    }
                    Hit::Empty => {
                        if double {
                            return Some(Action::publish(Message::EmptyAreaDoubleClick).and_capture());
                        }
                        let at = if state.mods.shift() { app.snap.apply(beat, bpb) } else { beat.max(0.0) };
                        return Some(Action::publish(Message::PlaceCursor(None, at)));
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(Button::Right)) => {
                let p = cursor.position_in(bounds)?;
                if let Hit::Clip { track, clip, .. } = self.hit(p) {
                    return Some(Action::publish(Message::ClipDelete(track, clip.id)).and_capture());
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let d = state.drag.as_mut()?;
                let p = cursor.position_from(bounds.position())?;
                if !d.moved && (p.x - d.origin.x).abs() < 3.0 && (p.y - d.origin.y).abs() < 3.0 {
                    return None;
                }
                d.moved = true;
                let beat = self.beat_at(p.x);
                let free = state.mods.shift();
                let snap = |b: f64| if free { b } else { app.snap.apply(b, bpb) };
                match d.kind {
                    DragKind::Move { grab } => {
                        d.cur_start = snap(beat - grab).max(0.0);
                        d.cur_track = ((p.y / TRACK_H).floor().max(0.0) as usize).min(app.project.tracks.len().saturating_sub(1));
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
                return Some(Action::request_redraw());
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => {
                let d = state.drag.take()?;
                if !d.moved {
                    return Some(Action::request_redraw());
                }
                let edit = match d.kind {
                    DragKind::Move { .. } => {
                        let to_track = app.project.tracks.get(d.cur_track).map(|t| t.id).unwrap_or(d.track);
                        ClipEdit::Move { to_track, start: d.cur_start }
                    }
                    DragKind::Right => ClipEdit::Resize { start: d.orig_start, length: d.cur_len, offset_delta: 0.0 },
                    DragKind::Left => {
                        ClipEdit::Resize { start: d.cur_start, length: d.cur_len, offset_delta: d.cur_start - d.orig_start }
                    }
                };
                return Some(Action::publish(Message::ClipEdit(d.track, d.clip, edit)));
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let p = cursor.position_in(bounds)?;
                return wheel(app, state.mods, *delta, Some(self.beat_at(p.x)));
            }
            _ => {}
        }
        None
    }

    fn draw(&self, state: &TlState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<Geometry> {
        let app = self.app;
        let ppb = app.px_per_beat;
        let bpb = app.project.beats_per_bar();
        let base = app.caches.timeline.draw(renderer, bounds.size(), |f| {
            f.fill_rectangle(Point::ORIGIN, bounds.size(), BG);
            // track lanes
            for (i, t) in app.project.tracks.iter().enumerate() {
                let y = i as f32 * TRACK_H;
                let sel = app.sel_track == Some(t.id);
                let c = if sel { color_rgb(0x2a2c30) } else if i % 2 == 0 { color_rgb(0x1e1f22) } else { color_rgb(0x1a1b1e) };
                f.fill_rectangle(Point::new(0.0, y), Size::new(bounds.width, TRACK_H), c);
            }
            // grid
            let step = grid_step(ppb, bpb, 12.0);
            let mut b = (app.scroll_beats / step).floor() * step;
            let end = app.scroll_beats + bounds.width as f64 / ppb as f64;
            while b <= end {
                let x = self.x_of(b);
                let is_bar = (b / bpb - (b / bpb).round()).abs() < 1e-6;
                f.fill_rectangle(Point::new(x, 0.0), Size::new(1.0, bounds.height), if is_bar { GRID_BAR } else { GRID });
                b += step;
            }
            // loop region shade
            if app.project.loop_on {
                let (a, e) = (self.x_of(app.project.loop_start), self.x_of(app.project.loop_end));
                f.fill_rectangle(Point::new(a, 0.0), Size::new((e - a).max(0.0), bounds.height), with_alpha(ACCENT2, 0.06));
            }
            for (i, t) in app.project.tracks.iter().enumerate() {
                let y = i as f32 * TRACK_H;
                f.fill_rectangle(Point::new(0.0, y + TRACK_H - 1.0), Size::new(bounds.width, 1.0), BORDER);
                for c in &t.clips {
                    let x0 = self.x_of(c.start);
                    let x1 = self.x_of(c.start + c.length);
                    if x1 < 0.0 || x0 > bounds.width {
                        continue;
                    }
                    let selected = app.sel_clip == Some((t.id, c.id));
                    draw_clip(f, app, c, rgb(t.color), Rectangle::new(Point::new(x0, y + 2.0), Size::new(x1 - x0, TRACK_H - 5.0)), selected, bounds.width);
                }
            }
            if app.project.tracks.is_empty() {
                text(f, "Double-click here to add a track, or drop audio / MIDI files", Point::new(20.0, 20.0), 14.0, DIM);
            }
        });

        let mut over = Frame::new(renderer, bounds.size());
        if let Some(d) = state.drag.filter(|d| d.moved) {
            if let Some((track, clip)) = app.project.track(d.track).and_then(|t| t.clip(d.clip).map(|c| (t, c))) {
                let idx = match d.kind {
                    DragKind::Move { .. } => d.cur_track,
                    _ => app.project.track_index(d.track).unwrap_or(0),
                };
                let x0 = self.x_of(d.cur_start);
                let x1 = self.x_of(d.cur_start + d.cur_len);
                let r = Rectangle::new(Point::new(x0, idx as f32 * TRACK_H + 2.0), Size::new(x1 - x0, TRACK_H - 5.0));
                over.fill_rectangle(r.position(), r.size(), with_alpha(rgb(track.color), 0.35));
                over.stroke_rectangle(r.position(), r.size(), Stroke::default().with_color(TEXT).with_width(1.5));
                let label = format!("{}  {:.2}", clip.name, d.cur_start / bpb + 1.0);
                text(&mut over, label, Point::new(x0 + 4.0, r.y + 2.0), 11.0, TEXT);
            }
        }
        let px = self.x_of(app.playhead_beats());
        over.fill_rectangle(Point::new(px, 0.0), Size::new(1.5, bounds.height), ACCENT3);
        if app.recording.is_some() {
            if let Some(rec) = &app.recording {
                let a = self.x_of(rec.start_beat);
                for (i, t) in app.project.tracks.iter().enumerate() {
                    if rec.audio_tracks.contains(&t.id) || rec.midi_tracks.contains(&t.id) {
                        over.fill_rectangle(
                            Point::new(a, i as f32 * TRACK_H + 2.0),
                            Size::new((px - a).max(0.0), TRACK_H - 5.0),
                            with_alpha(REC, 0.35),
                        );
                    }
                }
            }
        }
        vec![base, over.into_geometry()]
    }

    fn mouse_interaction(&self, state: &TlState, bounds: Rectangle, cursor: Cursor) -> mouse::Interaction {
        if let Some(d) = &state.drag {
            return match d.kind {
                DragKind::Move { .. } => mouse::Interaction::Grabbing,
                _ => mouse::Interaction::ResizingHorizontally,
            };
        }
        let Some(p) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        match self.hit(p) {
            Hit::Clip { edge: Some(_), .. } if matches!(self.app.tool, Tool::Draw | Tool::Select) => mouse::Interaction::ResizingHorizontally,
            Hit::Clip { .. } => match self.app.tool {
                Tool::Erase => mouse::Interaction::NotAllowed,
                Tool::Split => mouse::Interaction::Text,
                _ => mouse::Interaction::Grab,
            },
            Hit::Track(_) if self.app.tool == Tool::Draw => mouse::Interaction::Crosshair,
            _ => mouse::Interaction::default(),
        }
    }
}

fn draw_clip(f: &mut Frame, app: &App, c: &Clip, color: Color, r: Rectangle, selected: bool, view_w: f32) {
    let body = if c.muted { with_alpha(darken(color, 0.6), 0.6) } else { darken(color, 0.45) };
    f.fill_rectangle(r.position(), r.size(), body);
    f.fill_rectangle(r.position(), Size::new(r.width, CLIP_HEADER), if c.muted { darken(color, 0.5) } else { color });
    let content = Rectangle::new(Point::new(r.x, r.y + CLIP_HEADER), Size::new(r.width, r.height - CLIP_HEADER));
    let ppb = app.px_per_beat as f64;
    let vis_x0 = r.x.max(0.0);
    let vis_x1 = (r.x + r.width).min(view_w);
    match &c.content {
        ClipContent::Audio(a) => {
            if let Some(src) = app.clip_renders.get(&c.id) {
                let sr = src.sample_rate as f64;
                let factor = if a.stretch && a.source_bpm > 0.0 { a.source_bpm / app.project.bpm } else { 1.0 };
                let offset = a.offset_secs * factor * sr;
                let secs_per_px = 60.0 / app.project.bpm / ppb;
                let len = src.len() as f64;
                let mid = content.y + content.height / 2.0;
                let half = content.height / 2.0 - 2.0;
                let wave_color = lighten(color, 0.55);
                let path = Path::new(|p| {
                    let mut x = vis_x0;
                    while x < vis_x1 {
                        let t0 = ((x - r.x) as f64) * secs_per_px * sr + offset;
                        let t1 = t0 + secs_per_px * sr;
                        let (mut s0, mut s1) = (t0, t1);
                        if a.looped && len > 0.0 {
                            s0 %= len;
                            s1 = s0 + (t1 - t0);
                        }
                        if s0 < len {
                            let (mn, mx) = src.range_peak(s0 as usize, (s1.ceil() as usize).max(s0 as usize + 1));
                            p.move_to(Point::new(x, mid - mx.clamp(-1.0, 1.0) * half));
                            p.line_to(Point::new(x, mid - mn.clamp(-1.0, 1.0) * half + 0.5));
                        }
                        x += 1.0;
                    }
                });
                f.stroke(&path, Stroke::default().with_color(wave_color).with_width(1.0));
                // loop boundary notches (Acid style)
                if a.looped && len > 0.0 {
                    let loop_px = (len / sr / secs_per_px) as f32;
                    if loop_px > 6.0 {
                        let first = ((-offset / sr) / secs_per_px) as f32;
                        let mut x = r.x + first + loop_px;
                        while x < r.x + r.width {
                            if x > vis_x0 && x < vis_x1 {
                                let notch = Path::new(|p| {
                                    p.move_to(Point::new(x - 4.0, r.y + CLIP_HEADER));
                                    p.line_to(Point::new(x, r.y + CLIP_HEADER + 6.0));
                                    p.line_to(Point::new(x + 4.0, r.y + CLIP_HEADER));
                                });
                                f.fill(&notch, TEXT);
                            }
                            x += loop_px;
                        }
                    }
                }
                // fades
                let fi = (a.fade_in * ppb) as f32;
                let fo = (a.fade_out * ppb) as f32;
                if fi > 1.0 {
                    let tri = Path::new(|p| {
                        p.move_to(Point::new(r.x, content.y + content.height));
                        p.line_to(Point::new(r.x + fi, content.y));
                        p.line_to(Point::new(r.x, content.y));
                        p.close();
                    });
                    f.fill(&tri, with_alpha(BG, 0.5));
                }
                if fo > 1.0 {
                    let x1 = r.x + r.width;
                    let tri = Path::new(|p| {
                        p.move_to(Point::new(x1, content.y + content.height));
                        p.line_to(Point::new(x1 - fo, content.y));
                        p.line_to(Point::new(x1, content.y));
                        p.close();
                    });
                    f.fill(&tri, with_alpha(BG, 0.5));
                }
            }
        }
        ClipContent::Midi(m) => {
            if !m.notes.is_empty() {
                let lo = m.notes.iter().map(|n| n.pitch).min().unwrap_or(60) as f32;
                let hi = m.notes.iter().map(|n| n.pitch).max().unwrap_or(60) as f32;
                let range = (hi - lo).max(8.0);
                let nh = (content.height - 6.0) / (range + 1.0);
                let pat = m.pattern_len.max(0.0625);
                let reps = (c.length / pat).ceil() as usize;
                let note_color = lighten(color, 0.6);
                for k in 0..reps.max(1) {
                    let base = c.start + k as f64 * pat;
                    let bx = r.x + (k as f64 * pat * ppb) as f32;
                    if bx > vis_x1 {
                        break;
                    }
                    if k > 0 {
                        f.fill_rectangle(Point::new(bx, content.y), Size::new(1.0, content.height), with_alpha(color, 0.5));
                    }
                    for n in &m.notes {
                        if n.start >= pat || base + n.start >= c.start + c.length {
                            continue;
                        }
                        let x = bx + (n.start * ppb) as f32;
                        let w = ((n.length.min(c.start + c.length - base - n.start)) * ppb).max(1.5) as f32;
                        let y = content.y + 3.0 + (hi - n.pitch as f32 + (range - (hi - lo)) / 2.0) * nh;
                        f.fill_rectangle(Point::new(x, y), Size::new(w, nh.max(1.5)), note_color);
                    }
                }
            }
        }
    }
    let label = match &c.content {
        ClipContent::Audio(a) if a.stretch => format!("{}  ♩{:.0}", c.name, a.source_bpm),
        _ => c.name.clone(),
    };
    if r.width > 24.0 {
        // truncate to the visible clip width (approx. 6.2 px per glyph at 11 px)
        let x = r.x.max(0.0) + 4.0;
        let avail = ((r.x + r.width - x - 4.0) / 6.2).max(0.0) as usize;
        let shown: String = if label.chars().count() > avail {
            label.chars().take(avail.saturating_sub(1)).chain(std::iter::once('…')).collect()
        } else {
            label
        };
        if avail >= 2 {
            text(f, shown, Point::new(x, r.y + 1.0), 11.0, color_rgb(0x141518));
        }
    }
    let border = if selected { Stroke::default().with_color(TEXT).with_width(2.0) } else { Stroke::default().with_color(BORDER).with_width(1.0) };
    f.stroke_rectangle(r.position(), r.size(), border);
}
