//! Audacity-style destructive audio editor view.

use egui::{Align2, CursorIcon, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use super::View;
use super::style::*;
use crate::app::Message;
use crate::audio::AudioSource;
use crate::model::ClipContent;

const RULER: f32 = 20.0;

pub struct WeState {
    zoom: f64,
    /// First visible sample.
    start: f64,
    drag_from: Option<usize>,
}

impl Default for WeState {
    fn default() -> Self {
        Self { zoom: 1.0, start: 0.0, drag_from: None }
    }
}

fn spp(zoom: f64, len: usize, width: f32) -> f64 {
    (len as f64 / width.max(1.0) as f64 / zoom).max(0.01)
}

impl View<'_> {
    fn wave_source(&self) -> Option<std::sync::Arc<AudioSource>> {
        let (_, c) = self.app.selected_clip()?;
        match &c.content {
            ClipContent::Audio(a) => self.app.pool.get(a.source).cloned(),
            _ => None,
        }
    }

    pub fn wave_canvas(&mut self, ui: &mut Ui) {
        let size = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0, hex(0x131518));
        let Some(src) = self.wave_source() else {
            p.text(
                rect.min + vec2(20.0, 20.0),
                Align2::LEFT_TOP,
                "Select an audio clip to edit it here (drag to select, Shift+click extends, wheel zooms).",
                prop(14.0),
                DIM,
            );
            return;
        };
        let len = src.len();
        let st = &mut self.st.wave;
        let s = spp(st.zoom, len, rect.width());
        let sample_at = |x: f32, start: f64| -> usize { (start + (x - rect.left()) as f64 * s).clamp(0.0, len as f64) as usize };
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let (pressed, down, shift) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers.shift));
        if pressed && resp.hovered() {
            if let Some(pp) = pointer {
                let at = sample_at(pp.x, st.start);
                match self.app.wave_sel.filter(|_| shift) {
                    Some((a, b)) => {
                        let anchor = if (at as i64 - a as i64).abs() < (at as i64 - b as i64).abs() { b } else { a };
                        st.drag_from = Some(anchor);
                        self.out.push(Message::WaveSelect(Some((anchor.min(at), anchor.max(at)))));
                    }
                    None => {
                        st.drag_from = Some(at);
                        self.out.push(Message::WaveSelect(None));
                    }
                }
            }
        } else if down {
            if let (Some(from), Some(pp)) = (st.drag_from, pointer) {
                let at = sample_at(pp.x.clamp(rect.left(), rect.right()), st.start);
                if at.abs_diff(from) > 2 {
                    self.out.push(Message::WaveSelect(Some((from.min(at), from.max(at)))));
                }
            }
        } else {
            st.drag_from = None;
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Text);
            let (zoom, delta) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            let x = pointer.map(|p| p.x - rect.left()).unwrap_or(rect.width() / 2.0);
            let max_start = |sp: f64| (len as f64 - rect.width() as f64 * sp).max(0.0);
            if (zoom - 1.0).abs() > 1e-4 || delta.y.abs() > 0.1 {
                let f = if (zoom - 1.0).abs() > 1e-4 { zoom as f64 } else { (1.0 + delta.y as f64 / 200.0).clamp(0.5, 2.0) };
                let anchor = st.start + x as f64 * s;
                st.zoom = (st.zoom * f).clamp(1.0, 2000.0);
                let ns = spp(st.zoom, len, rect.width());
                st.start = (anchor - x as f64 * ns).clamp(0.0, max_start(ns));
            } else if delta.x.abs() > 0.1 {
                st.start = (st.start - delta.x as f64 * s).clamp(0.0, max_start(s));
            }
        }
        let s = spp(st.zoom, len, rect.width());
        let start = st.start;
        let sr = src.sample_rate as f64;
        // ruler in seconds
        p.rect_filled(Rect::from_min_size(rect.min, vec2(rect.width(), RULER)), 0, PANEL);
        let secs_visible = rect.width() as f64 * s / sr;
        let mut step = 0.001;
        for cand in [0.001, 0.005, 0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0] {
            step = cand;
            if secs_visible / cand < 12.0 {
                break;
            }
        }
        let t0 = start / sr;
        let mut t = (t0 / step).ceil() * step;
        while t < t0 + secs_visible {
            let x = rect.left() + ((t * sr - start) / s) as f32;
            p.vline(x, (rect.top() + RULER - 6.0)..=rect.top() + RULER, Stroke::new(1.0, DIM));
            p.text(pos2(x + 2.0, rect.top() + 3.0), Align2::LEFT_TOP, if step < 1.0 { format!("{t:.3}s") } else { format!("{t:.0}s") }, prop(10.0), TEXT);
            t += step;
        }
        let ch_h = (rect.height() - RULER) / 2.0;
        if let Some((a, b)) = self.app.wave_sel {
            let xa = rect.left() + ((a as f64 - start) / s) as f32;
            let xb = rect.left() + ((b as f64 - start) / s) as f32;
            p.rect_filled(Rect::from_min_max(pos2(xa, rect.top() + RULER), pos2(xb.max(xa + 1.0), rect.bottom())), 0, with_alpha(ACCENT3, 0.2));
        }
        for (ch, data) in [&src.left, &src.right].iter().enumerate() {
            let top = rect.top() + RULER + ch as f32 * ch_h;
            let mid = top + ch_h / 2.0;
            let half = ch_h / 2.0 - 4.0;
            p.hline(rect.x_range(), mid, Stroke::new(1.0, GRID_BAR));
            for db in [-6.0f32, -12.0] {
                let a = 10f32.powf(db / 20.0) * half;
                p.hline(rect.x_range(), mid - a, Stroke::new(1.0, GRID));
                p.hline(rect.x_range(), mid + a, Stroke::new(1.0, GRID));
            }
            let stroke = Stroke::new(1.0, ACCENT2);
            if s < 1.5 {
                let first = start as usize;
                let count = (rect.width() as f64 * s) as usize + 2;
                let pts: Vec<_> = (first..(first + count).min(len))
                    .map(|i| pos2(rect.left() + ((i as f64 - start) / s) as f32, mid - data[i].clamp(-1.0, 1.0) * half))
                    .collect();
                p.add(Shape::line(pts, stroke));
            } else {
                let mut shapes = Vec::with_capacity(rect.width() as usize);
                let mut x = 0.0f32;
                while x < rect.width() {
                    let i0 = (start + x as f64 * s) as usize;
                    let i1 = ((start + (x + 1.0) as f64 * s) as usize).min(len);
                    if i0 >= len {
                        break;
                    }
                    let (mut mn, mut mx) = (0.0f32, 0.0f32);
                    let stride = ((i1.saturating_sub(i0)) / 64).max(1);
                    let mut i = i0;
                    while i < i1 {
                        mn = mn.min(data[i]);
                        mx = mx.max(data[i]);
                        i += stride;
                    }
                    let px = rect.left() + x;
                    shapes.push(Shape::line_segment([pos2(px, mid - mx.clamp(-1.0, 1.0) * half), pos2(px, mid - mn.clamp(-1.0, 1.0) * half + 0.5)], stroke));
                    x += 1.0;
                }
                p.extend(shapes);
            }
            p.text(pos2(rect.left() + 4.0, top + 3.0), Align2::LEFT_TOP, if ch == 0 { "L" } else { "R" }, prop(11.0), DIM);
            p.hline(rect.x_range(), top + ch_h - 0.5, Stroke::new(1.0, BORDER));
        }
    }
}
