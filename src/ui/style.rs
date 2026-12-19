//! Colors and widget styles: neutral gray Acid Pro-like look with brand touches.

use iced::widget::{button, container, slider, text_input};
use iced::{Background, Border, Color, Shadow, Theme, color};

// Neutral graphite interface (Acid Pro-like grays). The brand gradient from
// assets/wavesmith-app-icon.svg (violet #975AFE → pink #FF63B2 → orange #FF781B)
// is kept for identity only: wordmark, gradient rules and window headers.
pub const BG: Color = color!(0x1c1d20);
pub const PANEL: Color = color!(0x25262a);
pub const PANEL2: Color = color!(0x2e3034);
pub const PANEL3: Color = color!(0x3b3d42);
pub const BORDER: Color = color!(0x121315);
pub const TEXT: Color = color!(0xe6e7ea);
pub const DIM: Color = color!(0x8f9299);
/// Primary accent: light silver-gray (selected buttons, faders, tabs, time display).
pub const ACCENT: Color = color!(0xc3c6cd);
/// Secondary accent: muted brand violet (FX chains, pan, loop).
pub const ACCENT2: Color = color!(0x8c84b8);
/// Brand orange (playhead).
pub const ACCENT3: Color = color!(0xff781b);
pub const BRAND_GRADIENT: [Color; 3] = [color!(0x975afe), color!(0xff63b2), color!(0xff781b)];
pub const LCD_BG: Color = color!(0x101113);
pub const LCD_FG: Color = color!(0xd9dbe0);
pub const REC: Color = color!(0xe5484d);
pub const PLAY: Color = color!(0x4cc38a);
pub const MUTE: Color = color!(0xe3b341);
pub const SOLO: Color = color!(0x8fa6d8);
pub const GRID: Color = color!(0x26282c);
pub const GRID_BAR: Color = color!(0x393b41);
pub const ON_ACCENT: Color = color!(0x141518);

/// Horizontal brand gradient (violet → pink → orange) as a background.
pub fn brand_gradient() -> iced::Background {
    let g = iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2))
        .add_stop(0.0, BRAND_GRADIENT[0])
        .add_stop(0.5, BRAND_GRADIENT[1])
        .add_stop(1.0, BRAND_GRADIENT[2]);
    iced::Background::Gradient(iced::Gradient::Linear(g))
}

/// Thin brand-gradient rule used as an accent line.
pub fn gradient_rule(_: &Theme) -> container::Style {
    container::Style { background: Some(brand_gradient()), ..Default::default() }
}

pub fn theme() -> Theme {
    Theme::custom(
        "Wavesmith",
        iced::theme::Palette { background: BG, text: TEXT, primary: ACCENT, success: PLAY, warning: MUTE, danger: REC },
    )
}

pub fn rgb(c: [u8; 3]) -> Color {
    Color::from_rgb8(c[0], c[1], c[2])
}

pub fn with_alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

pub fn lighten(c: Color, amt: f32) -> Color {
    Color { r: c.r + (1.0 - c.r) * amt, g: c.g + (1.0 - c.g) * amt, b: c.b + (1.0 - c.b) * amt, a: c.a }
}

pub fn darken(c: Color, amt: f32) -> Color {
    Color { r: c.r * (1.0 - amt), g: c.g * (1.0 - amt), b: c.b * (1.0 - amt), a: c.a }
}

fn border(c: Color, r: f32) -> Border {
    Border { color: c, width: 1.0, radius: r.into() }
}

pub fn panel(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(PANEL)),
        border: border(BORDER, 0.0),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn panel2(_: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(PANEL2)), ..panel(&Theme::Dark) }
}

pub fn bg(_: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(BG)), ..panel(&Theme::Dark) }
}

pub fn colored(c: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(Background::Color(c)), border: border(BORDER, 0.0), ..panel(&Theme::Dark) }
}

pub fn track_header(selected: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(if selected { PANEL3 } else { PANEL2 })),
        border: Border { color: if selected { ACCENT } else { BORDER }, width: 1.0, radius: 2.0.into() },
        ..panel(&Theme::Dark)
    }
}

pub fn lcd(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(LCD_FG),
        background: Some(Background::Color(LCD_BG)),
        border: Border { color: with_alpha(ACCENT, 0.35), width: 1.0, radius: 3.0.into() },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn menu_box(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(PANEL2)),
        border: Border { color: color!(0x4a4d54), width: 1.0, radius: 3.0.into() },
        shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.6), offset: iced::Vector::new(2.0, 4.0), blur_radius: 10.0 },
        snap: true,
    }
}

pub fn modal_backdrop(_: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.55))), ..Default::default() }
}

/// Generic flat button; `on` highlights it with `accent`.
pub fn btn(on: bool, accent: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let base = if on { accent } else { PANEL3 };
        let bgc = match status {
            button::Status::Hovered => lighten(base, 0.12),
            button::Status::Pressed => darken(base, 0.15),
            button::Status::Disabled => darken(base, 0.4),
            button::Status::Active => base,
        };
        button::Style {
            background: Some(Background::Color(bgc)),
            text_color: if on { ON_ACCENT } else if status == button::Status::Disabled { DIM } else { TEXT },
            border: border(BORDER, 3.0),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Highlighted menu item / open dropdown: lighter surface, light text.
pub fn menu_item(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bgc = match (on, status) {
            (true, button::Status::Hovered) => lighten(PANEL3, 0.08),
            (true, _) => PANEL3,
            (false, button::Status::Hovered) => PANEL3,
            (false, button::Status::Pressed) => PANEL2,
            (false, _) => PANEL2,
        };
        button::Style {
            background: Some(Background::Color(bgc)),
            text_color: TEXT,
            border: Border { color: if on { with_alpha(TEXT, 0.15) } else { BORDER }, width: 1.0, radius: 3.0.into() },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn tool(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    btn(on, ACCENT)
}

pub fn flat(_: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: match status {
            button::Status::Hovered => Some(Background::Color(PANEL3)),
            button::Status::Pressed => Some(Background::Color(PANEL2)),
            _ => None,
        },
        text_color: TEXT,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn tab(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(Background::Color(match (on, status) {
            (true, _) => PANEL,
            (false, button::Status::Hovered) => PANEL3,
            _ => PANEL2,
        })),
        text_color: if on { ACCENT } else { DIM },
        border: Border { color: if on { ACCENT } else { BORDER }, width: 1.0, radius: iced::border::top(4.0) },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn step(on: bool, group: bool, color: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let off = if group { color!(0x45474e) } else { color!(0x33353a) };
        let base = if on { color } else { off };
        button::Style {
            background: Some(Background::Color(if status == button::Status::Hovered { lighten(base, 0.15) } else { base })),
            text_color: TEXT,
            border: Border { color: if on { lighten(color, 0.3) } else { BORDER }, width: 1.0, radius: 2.0.into() },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: Background::Color(color!(0x141518)),
        border: Border {
            color: if matches!(status, text_input::Status::Focused { .. }) { ACCENT } else { color!(0x44474e) },
            width: 1.0,
            radius: 3.0.into(),
        },
        icon: DIM,
        placeholder: DIM,
        value: TEXT,
        selection: with_alpha(ACCENT, 0.4),
    }
}

pub fn lcd_input(_: &Theme, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: Background::Color(LCD_BG),
        border: Border {
            color: if matches!(status, text_input::Status::Focused { .. }) { LCD_FG } else { Color::TRANSPARENT },
            width: 1.0,
            radius: 2.0.into(),
        },
        icon: LCD_FG,
        placeholder: DIM,
        value: LCD_FG,
        selection: with_alpha(LCD_FG, 0.3),
    }
}

pub fn fader(color: Color) -> impl Fn(&Theme, slider::Status) -> slider::Style {
    move |_, status| {
        let handle = match status {
            slider::Status::Hovered | slider::Status::Dragged => lighten(color, 0.2),
            _ => color,
        };
        slider::Style {
            rail: slider::Rail {
                backgrounds: (Background::Color(with_alpha(color, 0.7)), Background::Color(color!(0x141518))),
                width: 4.0,
                border: Border { radius: 2.0.into(), ..Default::default() },
            },
            handle: slider::Handle {
                shape: slider::HandleShape::Rectangle { width: 14, border_radius: 2.0.into() },
                background: Background::Color(handle),
                border_width: 1.0,
                border_color: BORDER,
            },
        }
    }
}
