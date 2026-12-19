//! Audacity-style destructive audio editor view.

use iced::mouse::{self, Button, Cursor, ScrollDelta};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, Theme, keyboard};

use super::style::*;
use crate::app::{App, Message};
use crate::audio::AudioSource;
use crate::model::ClipContent;

const RULER: f32 = 20.0;

pub struct WaveEditor<'a> {
    pub app: &'a App,
}

pub struct WeState {
    zoom: f64,
    /// First visible sample.
    start: f64,
    drag_from: Option<usize>,
    mods: keyboard::Modifiers,
}

impl Default for WeState {
    fn default() -> Self {
        Self { zoom: 1.0, start: 0.0, drag_from: None, mods: keyboard::Modifiers::default() }
    }
}

impl WaveEditor<'_> {
    fn source(&self) -> Option<std::sync::Arc<AudioSource>> {
        let (_, c) = self.app.selected_clip()?;
        match &c.content {
            ClipContent::Audio(a) => self.app.pool.get(a.source).cloned(),
            _ => None,
        }
    }
}

fn spp(state: &WeState, len: usize, width: f32) -> f64 {
    (len as f64 / width.max(1.0) as f64 / state.zoom).max(0.01)
}

impl canvas::Program<Message> for WaveEditor<'_> {
    type State = WeState;

    fn update(&self, state: &mut WeState, event: &Event, bounds: Rectangle, cursor: Cursor) -> Option<Action<Message>> {
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(m)) = event {
            state.mods = *m;
            return None;
        }
        let src = self.source()?;
        let len = src.len();
        let s = spp(state, len, bounds.width);
        let sample_at = |x: f32| -> usize { (state.start + x as f64 * s).clamp(0.0, len as f64) as usize };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let at = sample_at(p.x);
                if state.mods.shift() {
                    if let Some((a, b)) = self.app.wave_sel {
                        let anchor = if (at as i64 - a as i64).abs() < (at as i64 - b as i64).abs() { b } else { a };
                        state.drag_from = Some(anchor);
                        return Some(Action::publish(Message::WaveSelect(Some((anchor.min(at), anchor.max(at))))).and_capture());
                    }
                }
                state.drag_from = Some(at);
                return Some(Action::publish(Message::WaveSelect(None)).and_capture());
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let from = state.drag_from?;
                let p = cursor.position_from(bounds.position())?;
                let at = sample_at(p.x.clamp(0.0, bounds.width));
                if at.abs_diff(from) > 2 {
                    return Some(Action::publish(Message::WaveSelect(Some((from.min(at), from.max(at))))));
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => {
                state.drag_from = None;
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let p = cursor.position_in(bounds)?;
                let (dx, dy) = match delta {
                    ScrollDelta::Lines { x, y } => (*x, *y),
                    ScrollDelta::Pixels { x, y } => (x / 30.0, y / 30.0),
                };
                if state.mods.command() || (!state.mods.shift() && dx.abs() <= dy.abs()) {
                    let anchor = state.start + p.x as f64 * s;
                    state.zoom = (state.zoom * if dy > 0.0 { 1.25 } else { 0.8 }).clamp(1.0, 2000.0);
                    let ns = spp(state, len, bounds.width);
                    state.start = (anchor - p.x as f64 * ns).clamp(0.0, (len as f64 - bounds.width as f64 * ns).max(0.0));
                } else {
                    let d = if dx.abs() > dy.abs() { dx } else { dy };
                    state.start = (state.start - d as f64 * 60.0 * s).clamp(0.0, (len as f64 - bounds.width as f64 * s).max(0.0));
                }
                return Some(Action::request_redraw().and_capture());
            }
            _ => {}
        }
        None
    }

    fn draw(&self, state: &WeState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        f.fill_rectangle(Point::ORIGIN, bounds.size(), color_bg());
        let Some(src) = self.source() else {
            f.fill_text(Text {
                content: "Select an audio clip to edit it here (selection: drag, Shift+click to extend, wheel to zoom).".into(),
                position: Point::new(20.0, 20.0),
                color: DIM,
                size: Pixels(14.0),
                ..Text::default()
            });
            return vec![f.into_geometry()];
        };
        let len = src.len();
        let s = spp(state, len, bounds.width);
        let sr = src.sample_rate as f64;
        // ruler in seconds
        f.fill_rectangle(Point::ORIGIN, Size::new(bounds.width, RULER), PANEL);
        let secs_visible = bounds.width as f64 * s / sr;
        let mut step = 0.001;
        for cand in [0.001, 0.005, 0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0] {
            step = cand;
            if secs_visible / cand < 12.0 {
                break;
            }
        }
        let t0 = state.start / sr;
        let mut t = (t0 / step).ceil() * step;
        while t < t0 + secs_visible {
            let x = ((t * sr - state.start) / s) as f32;
            f.fill_rectangle(Point::new(x, RULER - 6.0), Size::new(1.0, 6.0), DIM);
            f.fill_text(Text {
                content: if step < 1.0 { format!("{t:.3}s") } else { format!("{t:.0}s") },
                position: Point::new(x + 2.0, 2.0),
                color: TEXT,
                size: Pixels(10.0),
                ..Text::default()
            });
            t += step;
        }
        let ch_h = (bounds.height - RULER) / 2.0;
        // selection
        if let Some((a, b)) = self.app.wave_sel {
            let xa = ((a as f64 - state.start) / s) as f32;
            let xb = ((b as f64 - state.start) / s) as f32;
            f.fill_rectangle(Point::new(xa, RULER), Size::new((xb - xa).max(1.0), bounds.height - RULER), with_alpha(ACCENT2, 0.25));
        }
        for (ch, data) in [&src.left, &src.right].iter().enumerate() {
            let top = RULER + ch as f32 * ch_h;
            let mid = top + ch_h / 2.0;
            let half = ch_h / 2.0 - 4.0;
            f.fill_rectangle(Point::new(0.0, mid), Size::new(bounds.width, 1.0), GRID_BAR);
            for db in [-6.0f32, -12.0] {
                let a = 10f32.powf(db / 20.0) * half;
                f.fill_rectangle(Point::new(0.0, mid - a), Size::new(bounds.width, 1.0), GRID);
                f.fill_rectangle(Point::new(0.0, mid + a), Size::new(bounds.width, 1.0), GRID);
            }
            let wave = Path::new(|p| {
                if s < 1.5 {
                    // sample-accurate polyline
                    let first = state.start as usize;
                    let count = (bounds.width as f64 * s) as usize + 2;
                    for i in first..(first + count).min(len) {
                        let x = ((i as f64 - state.start) / s) as f32;
                        let y = mid - data[i].clamp(-1.0, 1.0) * half;
                        if i == first {
                            p.move_to(Point::new(x, y));
                        } else {
                            p.line_to(Point::new(x, y));
                        }
                    }
                } else {
                    let mut x = 0.0f32;
                    while x < bounds.width {
                        let i0 = (state.start + x as f64 * s) as usize;
                        let i1 = ((state.start + (x + 1.0) as f64 * s) as usize).min(len);
                        if i0 >= len {
                            break;
                        }
                        let mut mn = 0.0f32;
                        let mut mx = 0.0f32;
                        // stride for very large ranges
                        let stride = ((i1 - i0) / 64).max(1);
                        let mut i = i0;
                        while i < i1 {
                            mn = mn.min(data[i]);
                            mx = mx.max(data[i]);
                            i += stride;
                        }
                        p.move_to(Point::new(x, mid - mx.clamp(-1.0, 1.0) * half));
                        p.line_to(Point::new(x, mid - mn.clamp(-1.0, 1.0) * half + 0.5));
                        x += 1.0;
                    }
                }
            });
            f.stroke(&wave, Stroke::default().with_color(ACCENT2).with_width(1.0));
            f.fill_text(Text {
                content: if ch == 0 { "L".into() } else { "R".into() },
                position: Point::new(4.0, top + 2.0),
                color: DIM,
                size: Pixels(11.0),
                ..Text::default()
            });
            f.fill_rectangle(Point::new(0.0, top + ch_h - 1.0), Size::new(bounds.width, 1.0), BORDER);
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _: &WeState, bounds: Rectangle, cursor: Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Text } else { mouse::Interaction::default() }
    }
}

fn color_bg() -> Color {
    Color::from_rgb8(0x15, 0x16, 0x19)
}
