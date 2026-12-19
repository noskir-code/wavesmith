//! Rotary knob for device parameters (normalized 0..1).
//! Drag vertically (Shift = fine), mouse wheel, double-click resets.

use std::f32::consts::PI;
use std::time::Instant;

use iced::mouse::{self, Button, Cursor, ScrollDelta};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, path};
use iced::widget::{canvas::Canvas, column, text};
use iced::{Alignment, Color, Element, Font, Point, Radians, Rectangle, Renderer, Theme, keyboard};

use super::style::*;
use crate::app::Message;

const START: f32 = 0.75 * PI; // 135°
const SWEEP: f32 = 1.5 * PI; // 270°

pub struct Knob<'a> {
    pub value: f32,
    pub default: f32,
    pub color: Color,
    pub on_change: Box<dyn Fn(f32) -> Message + 'a>,
}

#[derive(Default)]
pub struct KnobState {
    drag: Option<(f32, f32)>,
    last_click: Option<Instant>,
    mods: keyboard::Modifiers,
}

impl canvas::Program<Message> for Knob<'_> {
    type State = KnobState;

    fn update(&self, state: &mut KnobState, event: &Event, bounds: Rectangle, cursor: Cursor) -> Option<Action<Message>> {
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => state.mods = *m,
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let now = Instant::now();
                if state.last_click.is_some_and(|t| now.duration_since(t).as_millis() < 350) {
                    state.last_click = None;
                    return Some(Action::publish((self.on_change)(self.default)).and_capture());
                }
                state.last_click = Some(now);
                state.drag = Some((p.y, self.value));
                return Some(Action::capture());
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let (y0, v0) = state.drag?;
                let range = if state.mods.shift() { 800.0 } else { 160.0 };
                let v = (v0 + (y0 - (position.y - bounds.y)) / range).clamp(0.0, 1.0);
                if (v - self.value).abs() > 1e-5 {
                    return Some(Action::publish((self.on_change)(v)).and_capture());
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => {
                if state.drag.take().is_some() {
                    return Some(Action::capture());
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_in(bounds)?;
                let dy = match delta {
                    ScrollDelta::Lines { y, .. } => *y,
                    ScrollDelta::Pixels { y, .. } => y / 30.0,
                };
                let step = if state.mods.shift() { 0.005 } else { 0.03 };
                let v = (self.value + dy.signum() * step).clamp(0.0, 1.0);
                return Some(Action::publish((self.on_change)(v)).and_capture());
            }
            _ => {}
        }
        None
    }

    fn draw(&self, _: &KnobState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let c = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let r = bounds.width.min(bounds.height) / 2.0 - 3.0;
        let arc = |from: f32, to: f32| {
            Path::new(|b| {
                b.arc(path::Arc { center: c, radius: r, start_angle: Radians(from), end_angle: Radians(to) });
            })
        };
        // body
        f.fill(&Path::circle(c, r - 4.0), Color::from_rgb8(0x2d, 0x2f, 0x33));
        f.stroke(&Path::circle(c, r - 4.0), Stroke::default().with_color(BORDER).with_width(1.5));
        // track + value arcs
        f.stroke(&arc(START, START + SWEEP), Stroke::default().with_color(Color::from_rgb8(0x11, 0x12, 0x14)).with_width(3.5));
        let v = self.value.clamp(0.0, 1.0);
        if v > 0.001 {
            f.stroke(&arc(START, START + SWEEP * v), Stroke::default().with_color(self.color).with_width(3.5));
        }
        // pointer
        let a = START + SWEEP * v;
        let (s, co) = a.sin_cos();
        let pointer = Path::line(
            Point::new(c.x + co * (r - 14.0) * 0.35, c.y + s * (r - 14.0) * 0.35),
            Point::new(c.x + co * (r - 6.0), c.y + s * (r - 6.0)),
        );
        f.stroke(&pointer, Stroke::default().with_color(TEXT).with_width(2.5));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &KnobState, bounds: Rectangle, cursor: Cursor) -> mouse::Interaction {
        if state.drag.is_some() {
            mouse::Interaction::ResizingVertically
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }
}

/// A labelled knob: name above, value display below.
pub fn knob<'a>(
    name: String,
    display: String,
    value: f32,
    default: f32,
    color: Color,
    on_change: impl Fn(f32) -> Message + 'a,
) -> Element<'a, Message> {
    column![
        text(name).size(10).color(DIM).width(84).align_x(Alignment::Center),
        Canvas::new(Knob { value, default, color, on_change: Box::new(on_change) }).width(46).height(46),
        text(display).size(10).font(Font::MONOSPACE).width(84).align_x(Alignment::Center),
    ]
    .spacing(2)
    .align_x(Alignment::Center)
    .width(86)
    .into()
}
