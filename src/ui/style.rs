//! Colors and the egui theme: a graphite, high-contrast look (FL Studio /
//! Flowave) with orange highlights taken from the Wavesmith brand gradient.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};

pub const BG: Color32 = Color32::from_rgb(0x16, 0x18, 0x1b);
pub const PANEL: Color32 = Color32::from_rgb(0x22, 0x25, 0x29);
pub const PANEL2: Color32 = Color32::from_rgb(0x2b, 0x2f, 0x34);
pub const PANEL3: Color32 = Color32::from_rgb(0x3a, 0x3f, 0x46);
pub const BORDER: Color32 = Color32::from_rgb(0x0e, 0x10, 0x12);
pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xea, 0xed);
pub const DIM: Color32 = Color32::from_rgb(0x8d, 0x95, 0x9e);
/// Neutral silver accent (faders, selected neutral buttons).
pub const ACCENT: Color32 = Color32::from_rgb(0xc6, 0xcb, 0xd2);
/// Muted brand violet (FX chains, pan, loop).
pub const ACCENT2: Color32 = Color32::from_rgb(0x8f, 0x86, 0xc4);
/// Brand orange (playhead, active tabs, selection — FL Studio's highlight color).
pub const ACCENT3: Color32 = Color32::from_rgb(0xff, 0x8a, 0x2a);
pub const BRAND_GRADIENT: [Color32; 3] =
    [Color32::from_rgb(0x97, 0x5a, 0xfe), Color32::from_rgb(0xff, 0x63, 0xb2), Color32::from_rgb(0xff, 0x78, 0x1b)];
pub const LCD_BG: Color32 = Color32::from_rgb(0x0b, 0x0d, 0x0f);
pub const LCD_FG: Color32 = Color32::from_rgb(0xdf, 0xe3, 0xe8);
pub const REC: Color32 = Color32::from_rgb(0xe5, 0x48, 0x4d);
pub const PLAY: Color32 = Color32::from_rgb(0x58, 0xc8, 0x8c);
pub const MUTE: Color32 = Color32::from_rgb(0xe3, 0xb3, 0x41);
pub const SOLO: Color32 = Color32::from_rgb(0x8f, 0xa6, 0xd8);
pub const GRID: Color32 = Color32::from_rgb(0x24, 0x27, 0x2b);
pub const GRID_BAR: Color32 = Color32::from_rgb(0x37, 0x3b, 0x41);
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x12, 0x13, 0x16);

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub fn with_alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn lighten(c: Color32, amt: f32) -> Color32 {
    let f = |v: u8| (v as f32 + (255.0 - v as f32) * amt).round() as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

pub fn darken(c: Color32, amt: f32) -> Color32 {
    let f = |v: u8| (v as f32 * (1.0 - amt)).round() as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

/// Linear blend between two colors.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn prop(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Frame of a docked panel (Premiere / After Effects panels on a dark gap).
pub fn panel_frame() -> egui::Frame {
    egui::Frame::NONE.fill(PANEL).stroke(Stroke::new(1.0, BORDER)).inner_margin(Margin::same(6)).outer_margin(Margin::same(2)).corner_radius(4)
}

/// Frame of the top bars (menu, transport).
pub fn bar_frame(fill: Color32) -> egui::Frame {
    egui::Frame::NONE.fill(fill).inner_margin(Margin::symmetric(8, 4))
}

pub fn apply_theme(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    style.text_styles = [
        (TextStyle::Heading, prop(18.0)),
        (TextStyle::Body, prop(13.5)),
        (TextStyle::Button, prop(13.5)),
        (TextStyle::Small, prop(10.5)),
        (TextStyle::Monospace, mono(13.0)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(6.0, 5.0);
    s.button_padding = egui::vec2(9.0, 4.0);
    s.interact_size = egui::vec2(36.0, 24.0);
    s.slider_width = 120.0;
    s.combo_width = 110.0;
    s.menu_margin = Margin::same(6);
    s.window_margin = Margin::same(10);
    s.scroll.bar_width = 8.0;
    s.scroll.floating = true;

    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.override_text_color = None;
    v.panel_fill = PANEL;
    v.window_fill = PANEL2;
    v.window_stroke = Stroke::new(1.0, hex(0x4a4f57));
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(5);
    v.extreme_bg_color = hex(0x111316);
    v.faint_bg_color = PANEL2;
    v.text_edit_bg_color = Some(hex(0x111316));
    v.hyperlink_color = ACCENT3;
    v.selection.bg_fill = with_alpha(ACCENT3, 0.45);
    v.selection.stroke = Stroke::new(1.0, TEXT);
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.6 };
    let w = &mut v.widgets;
    let cr = CornerRadius::same(4);
    w.noninteractive.bg_fill = PANEL;
    w.noninteractive.weak_bg_fill = PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0, hex(0x33373d));
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.corner_radius = cr;
    for (wv, fill, stroke) in [
        (&mut w.inactive, PANEL3, hex(0x15171a)),
        (&mut w.hovered, lighten(PANEL3, 0.12), hex(0x6a707a)),
        (&mut w.active, lighten(PANEL3, 0.2), ACCENT3),
        (&mut w.open, lighten(PANEL3, 0.08), hex(0x6a707a)),
    ] {
        wv.bg_fill = fill;
        wv.weak_bg_fill = fill;
        wv.bg_stroke = Stroke::new(1.0, stroke);
        wv.fg_stroke = Stroke::new(1.5, TEXT);
        wv.corner_radius = cr;
        wv.expansion = 0.0;
    }
    // the same look whatever the OS light/dark preference
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|s| *s = style.clone());
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}
