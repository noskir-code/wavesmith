//! Small custom widgets: buttons, meters, knobs, panel tab strips.

use std::f32::consts::PI;

use egui::{Align2, Color32, CornerRadius, CursorIcon, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::style::*;
use crate::device::gain_to_db;

/// Flat button; `on` fills it with `accent`.
pub fn btn(ui: &mut Ui, label: impl Into<String>, on: bool, accent: Color32) -> Response {
    let text = RichText::new(label.into()).color(if on { ON_ACCENT } else { TEXT });
    ui.add(egui::Button::new(text).fill(if on { accent } else { PANEL3 }).min_size(vec2(0.0, 26.0)))
}

/// Neutral button.
pub fn tb(ui: &mut Ui, label: impl Into<String>) -> Response {
    btn(ui, label, false, ACCENT)
}

/// Small button for dense rows (track headers, mixer strips).
pub fn mini(ui: &mut Ui, label: impl Into<String>, on: bool, accent: Color32) -> Response {
    let text = RichText::new(label.into()).size(11.5).color(if on { ON_ACCENT } else { TEXT });
    ui.add(egui::Button::new(text).fill(if on { accent } else { PANEL3 }).min_size(vec2(22.0, 20.0)))
}

/// Frameless icon button.
pub fn icon_btn(ui: &mut Ui, icon: &str, size: f32) -> Response {
    ui.add(egui::Button::new(RichText::new(icon).size(size)).frame(false))
}

/// Large Pinnacle Studio-style button: an icon over a label.
pub fn big_btn(ui: &mut Ui, icon: &str, label: &str, on: bool, accent: Color32) -> Response {
    let label_w = ui.painter().layout_no_wrap(label.to_string(), prop(12.0), TEXT).size().x;
    let size = vec2((label_w + 24.0).max(64.0), 50.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();
    let base = if on { accent } else { PANEL3 };
    let fill = if resp.is_pointer_button_down_on() {
        darken(base, 0.15)
    } else if hovered {
        lighten(base, 0.1)
    } else {
        base
    };
    let p = ui.painter();
    p.rect_filled(rect, 5, fill);
    p.rect_stroke(rect, 5, Stroke::new(1.0, if hovered { ACCENT3 } else { BORDER }), StrokeKind::Inside);
    let fg = if on { ON_ACCENT } else { TEXT };
    p.text(pos2(rect.center().x, rect.top() + 17.0), Align2::CENTER_CENTER, icon, prop(20.0), if on { fg } else { lighten(accent, 0.1) });
    p.text(pos2(rect.center().x, rect.bottom() - 12.0), Align2::CENTER_CENTER, label, prop(12.0), fg);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Premiere / After Effects panel tab strip. Returns the clicked tab.
pub fn panel_tabs<T: Copy + PartialEq>(ui: &mut Ui, tabs: &[(T, String)], current: Option<T>) -> Option<T> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (t, label) in tabs {
            let on = current == Some(*t);
            let galley = ui.painter().layout_no_wrap(label.clone(), prop(13.0), if on { TEXT } else { DIM });
            let size = vec2(galley.size().x + 22.0, 26.0);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            let p = ui.painter();
            if on {
                p.rect_filled(rect, CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 }, PANEL2);
                p.rect_filled(Rect::from_min_size(pos2(rect.left(), rect.bottom() - 2.0), vec2(rect.width(), 2.0)), 0, ACCENT3);
            } else if resp.hovered() {
                p.rect_filled(rect, CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 }, with_alpha(PANEL3, 0.6));
            }
            let color = if on || resp.hovered() { TEXT } else { DIM };
            p.galley(pos2(rect.left() + 11.0, rect.center().y - galley.size().y / 2.0), galley, color);
            if resp.clicked() {
                clicked = Some(*t);
            }
        }
    });
    clicked
}

/// Thin brand-gradient rule.
pub fn brand_rule(ui: &mut Ui, rect: Rect) {
    let p = ui.painter();
    let mut mesh = egui::Mesh::default();
    let stops = [(0.0, BRAND_GRADIENT[0]), (0.5, BRAND_GRADIENT[1]), (1.0, BRAND_GRADIENT[2])];
    for w in stops.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        let x0 = rect.left() + rect.width() * t0;
        let x1 = rect.left() + rect.width() * t1;
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(pos2(x0, rect.top()), c0);
        mesh.colored_vertex(pos2(x1, rect.top()), c1);
        mesh.colored_vertex(pos2(x1, rect.bottom()), c1);
        mesh.colored_vertex(pos2(x0, rect.bottom()), c0);
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i, i + 2, i + 3);
    }
    p.add(Shape::mesh(mesh));
}

// ---------------------------------------------------------------------------
// Meters
// ---------------------------------------------------------------------------

/// Maps a peak (linear gain) to 0..1 over -60..+6 dB.
pub fn level(v: f32) -> f32 {
    ((gain_to_db(v) + 60.0) / 66.0).clamp(0.0, 1.0)
}

const SEG: [f32; 4] = [0.0, 54.0 / 66.0, 60.0 / 66.0, 1.0];
const SEG_COLORS: [Color32; 3] = [PLAY, MUTE, REC];

/// Stereo peak meter painted into `rect`.
pub fn paint_meter(ui: &Ui, rect: Rect, l: f32, r: f32, vertical: bool) {
    let p = ui.painter();
    p.rect_filled(rect, 2, hex(0x0c0d0f));
    for (i, v) in [l, r].into_iter().enumerate() {
        let t = level(v);
        for s in 0..3 {
            let a = SEG[s];
            let b = SEG[s + 1].min(t);
            if b <= a {
                break;
            }
            let seg = if vertical {
                let w = (rect.width() - 3.0) / 2.0;
                let x = rect.left() + 1.0 + i as f32 * (w + 1.0);
                let h = rect.height() - 2.0;
                Rect::from_min_max(pos2(x, rect.bottom() - 1.0 - b * h), pos2(x + w, rect.bottom() - 1.0 - a * h))
            } else {
                let h = (rect.height() - 3.0) / 2.0;
                let y = rect.top() + 1.0 + i as f32 * (h + 1.0);
                let w = rect.width() - 2.0;
                Rect::from_min_max(pos2(rect.left() + 1.0 + a * w, y), pos2(rect.left() + 1.0 + b * w, y + h))
            };
            p.rect_filled(seg, 0, SEG_COLORS[s]);
        }
    }
    let z = 60.0 / 66.0;
    if vertical {
        let y = rect.bottom() - 1.0 - z * (rect.height() - 2.0);
        p.hline(rect.x_range(), y, Stroke::new(1.0, with_alpha(TEXT, 0.5)));
    } else {
        let x = rect.left() + 1.0 + z * (rect.width() - 2.0);
        p.vline(x, rect.y_range(), Stroke::new(1.0, with_alpha(TEXT, 0.5)));
    }
}

pub fn meter(ui: &mut Ui, l: f32, r: f32, vertical: bool, size: Vec2) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    paint_meter(ui, rect, l, r, vertical);
    resp
}

// ---------------------------------------------------------------------------
// Knob
// ---------------------------------------------------------------------------

const START: f32 = 0.75 * PI;
const SWEEP: f32 = 1.5 * PI;

/// Rotary knob (normalized 0..1): drag vertically (Shift = fine), wheel,
/// double-click resets. Returns the new value when it changed.
pub fn knob_dial(ui: &mut Ui, value: f32, default: f32, color: Color32, diameter: f32) -> (Response, Option<f32>) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click_and_drag());
    let mut new = None;
    if resp.double_clicked() {
        new = Some(default);
    } else if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let range = if fine { 800.0 } else { 160.0 };
        let d = -resp.drag_delta().y / range;
        if d != 0.0 {
            new = Some((value + d).clamp(0.0, 1.0));
        }
    } else if resp.hovered() {
        let dy = ui.input(|i| i.smooth_scroll_delta.y);
        if dy != 0.0 {
            let fine = ui.input(|i| i.modifiers.shift);
            new = Some((value + dy.signum() * if fine { 0.005 } else { 0.03 }).clamp(0.0, 1.0));
        }
    }
    let v = new.unwrap_or(value).clamp(0.0, 1.0);
    let p = ui.painter();
    let c = rect.center();
    let r = diameter / 2.0 - 3.0;
    let arc = |from: f32, to: f32| -> Vec<Pos2> {
        let n = 32;
        (0..=n).map(|k| {
            let a = from + (to - from) * k as f32 / n as f32;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect()
    };
    p.circle_filled(c, r - 4.0, hex(0x2d3035));
    p.circle_stroke(c, r - 4.0, Stroke::new(1.5, BORDER));
    p.add(Shape::line(arc(START, START + SWEEP), Stroke::new(3.5, hex(0x0f1012))));
    if v > 0.001 {
        p.add(Shape::line(arc(START, START + SWEEP * v), Stroke::new(3.5, color)));
    }
    let a = START + SWEEP * v;
    let dir = vec2(a.cos(), a.sin());
    p.line_segment([c + dir * (r - 14.0) * 0.35, c + dir * (r - 6.0)], Stroke::new(2.5, TEXT));
    let resp = if resp.dragged() { resp.on_hover_cursor(CursorIcon::ResizeVertical) } else { resp.on_hover_cursor(CursorIcon::Grab) };
    (resp, new)
}

/// A labelled knob: name above, value display below. Returns the new value.
pub fn knob(ui: &mut Ui, name: &str, display: &str, value: f32, default: f32, color: Color32) -> Option<f32> {
    let mut out = None;
    ui.allocate_ui_with_layout(vec2(88.0, 86.0), egui::Layout::top_down(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.add(egui::Label::new(RichText::new(name).size(10.5).color(DIM)).truncate());
        let (_, v) = knob_dial(ui, value, default, color, 46.0);
        out = v;
        ui.label(RichText::new(display).font(mono(10.5)).color(TEXT));
    });
    out
}

/// Track color chooser: palette swatches plus a custom color editor.
/// Returns the color the user picked this frame, if any.
pub fn color_palette(ui: &mut Ui, current: [u8; 3]) -> Option<[u8; 3]> {
    use crate::model::TRACK_COLORS;
    const SW: f32 = 22.0;
    const COLS: usize = 10;
    let mut picked = None;
    ui.label(RichText::new("Track color").size(11.0).color(DIM));
    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
    for row in TRACK_COLORS.chunks(COLS) {
        ui.horizontal(|ui| {
            for &c in row {
                let (rect, resp) = ui.allocate_exact_size(vec2(SW, SW), Sense::click());
                let p = ui.painter();
                p.rect_filled(rect, 4, rgb(c));
                if c == current {
                    p.rect_stroke(rect, 4, Stroke::new(2.0, Color32::WHITE), StrokeKind::Inside);
                } else if resp.hovered() {
                    p.rect_stroke(rect, 4, Stroke::new(1.5, with_alpha(Color32::WHITE, 0.6)), StrokeKind::Inside);
                }
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    picked = Some(c);
                    ui.close();
                }
            }
        });
    }
    ui.separator();
    egui::CollapsingHeader::new(RichText::new("Custom color…").size(11.5)).id_salt("custom_track_color").show(ui, |ui| {
        let mut c = rgb(current);
        if egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque) {
            picked = Some([c.r(), c.g(), c.b()]);
        }
    });
    picked
}
