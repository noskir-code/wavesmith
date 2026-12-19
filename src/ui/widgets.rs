//! Small custom widgets.

use iced::mouse::Cursor;
use iced::widget::canvas::{self, Frame, Geometry};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};

use super::style::*;
use crate::app::Message;
use crate::device::gain_to_db;

/// Stereo peak meter (vertical or horizontal).
pub struct Meter {
    pub l: f32,
    pub r: f32,
    pub vertical: bool,
}

fn level(v: f32) -> f32 {
    // map -60..+6 dB to 0..1
    ((gain_to_db(v) + 60.0) / 66.0).clamp(0.0, 1.0)
}

fn color_at(t: f32) -> Color {
    if t > 60.0 / 66.0 {
        REC
    } else if t > 54.0 / 66.0 {
        MUTE
    } else {
        PLAY
    }
}

impl canvas::Program<Message> for Meter {
    type State = ();
    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        f.fill_rectangle(Point::ORIGIN, bounds.size(), Color::from_rgb8(0x0e, 0x0f, 0x11));
        for (i, v) in [self.l, self.r].into_iter().enumerate() {
            let t = level(v);
            if self.vertical {
                let w = (bounds.width - 3.0) / 2.0;
                let x = 1.0 + i as f32 * (w + 1.0);
                let h = t * (bounds.height - 2.0);
                // segmented gradient
                let segs = 3;
                let bounds_t: [f32; 4] = [0.0, 54.0 / 66.0, 60.0 / 66.0, 1.0];
                for s in 0..segs {
                    let a = bounds_t[s];
                    let b = bounds_t[s + 1].min(t);
                    if b <= a {
                        break;
                    }
                    let y0 = bounds.height - 1.0 - b * (bounds.height - 2.0);
                    let y1 = bounds.height - 1.0 - a * (bounds.height - 2.0);
                    f.fill_rectangle(Point::new(x, y0), Size::new(w, y1 - y0), color_at((a + b) / 2.0 + 0.0001));
                }
                let _ = h;
            } else {
                let h = (bounds.height - 3.0) / 2.0;
                let y = 1.0 + i as f32 * (h + 1.0);
                f.fill_rectangle(Point::new(1.0, y), Size::new(t * (bounds.width - 2.0), h), color_at(t));
            }
        }
        // 0 dB mark
        let z = 60.0 / 66.0;
        if self.vertical {
            let y = bounds.height - 1.0 - z * (bounds.height - 2.0);
            f.fill_rectangle(Point::new(0.0, y), Size::new(bounds.width, 1.0), with_alpha(TEXT, 0.5));
        } else {
            let x = 1.0 + z * (bounds.width - 2.0);
            f.fill_rectangle(Point::new(x, 0.0), Size::new(1.0, bounds.height), with_alpha(TEXT, 0.5));
        }
        vec![f.into_geometry()]
    }
}

pub fn meter<'a>(l: f32, r: f32, vertical: bool, w: impl Into<Length>, h: impl Into<Length>) -> Element<'a, Message> {
    canvas::Canvas::new(Meter { l, r, vertical }).width(w).height(h).into()
}
