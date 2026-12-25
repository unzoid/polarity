//! What a key or the wheel just changed, in a small piece of glass at the top. Nothing else has to come for that.

use super::deck::{DIGITS, Glass};
use super::{BACK, EDGE};
use crate::design::{paragraph, snap, text_at};
use gpui::{Pixels, SharedString, Window};
use std::rc::Rc;
use uiui::Symbol;
use uiui::animation::{Animated, Spring, ease};
use uiui::color::Color;
use uiui::flow::moves;
use uiui::geometry::{Rect, point, rect, size};
use uiui::layer::Layer;
use uiui::text::{Paragraph, TextStyle};

const HIGH: f64 = 40.0;
const PAD: f64 = 16.0;
const ICON: f64 = 20.0;
const APART: f64 = 10.0;
const LINE: f64 = 132.0;
const THICK: f64 = 6.0;
const NUMBER: f64 = 28.0;
const WORDS: TextStyle = TextStyle::SUBHEADLINE.weight(gpui::FontWeight::MEDIUM);

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// How loud it is, from 0 to 1.
    Level(Symbol, f64),
    Words(Symbol, SharedString),
}

#[derive(Default)]
pub struct Told {
    what: Option<What>,
    /// Its words, laid out.
    words: Option<(SharedString, Rc<Paragraph>)>,
    seen: Animated,
    width: Animated,
    /// Follows how loud it is.
    level: Animated,
    glass: Glass,
}

impl Told {
    pub fn tell(&mut self, what: What) {
        if let What::Level(_, level) = &what {
            self.level.target = *level;
            if !matches!(self.what, Some(What::Level(..))) {
                self.level.set(*level);
            }
        }
        self.what = Some(what);
        self.seen.target = 1.0;
    }

    pub fn leave(&mut self) {
        self.seen.target = 0.0;
    }

    pub fn advance(&mut self, since: f64, is_still: bool, window: &Window) -> bool {
        let Some(what) = &self.what else { return false };
        let own = match what {
            What::Level(..) => LINE + APART + NUMBER,
            What::Words(_, words) => {
                if self.words.as_ref().is_none_or(|(known, _)| known != words) {
                    self.words = Some((words.clone(), Rc::new(paragraph(words, WORDS, 420.0, 1, window))));
                }
                self.words.as_ref().map_or(0.0, |(_, words)| words.width())
            }
        };
        self.width.target = (2.0 * PAD + ICON + APART + own).ceil();
        if self.seen.value <= 0.05 {
            self.width.set(self.width.target);
        }
        let mut goes_on = false;
        for (value, spring, near) in [
            (&mut self.seen, Spring::from_response(0.24, 0.9), 0.002),
            (&mut self.width, moves(), 0.1),
            (&mut self.level, Spring::from_response(0.16, 1.0), 0.001),
        ] {
            if is_still {
                value.set(value.target);
            }
            value.advance(spring, since);
            goes_on |= value.settle(near, 10.0 * near);
        }
        if self.seen.value <= 0.0 && self.seen.target <= 0.0 {
            self.what = None;
        }
        goes_on
    }

    /// What to draw at the top of a window this wide.
    pub fn drawn(&mut self, window: &Window) -> Option<Drawn> {
        let what = self.what.clone()?;
        let across = f64::from(f32::from(window.viewport_size().width));
        let seen = self.seen.value.max(0.0);
        // It comes from a little above and is smaller there.
        let part = 0.86 + 0.14 * seen;
        let extent = size(self.width.value * part, HIGH * part);
        let middle = point((across / 2.0).round(), f64::from(EDGE + BACK / 2.0) - 14.0 * (1.0 - seen));
        let frame = rect(middle.x - extent.width / 2.0, middle.y - extent.height / 2.0, extent.width, extent.height);
        let seen = ease(seen.min(1.0));
        self.glass.round(frame, seen, window);
        let words = self.words.as_ref().map(|(_, words)| words.clone());
        Some(Drawn { glass: self.glass.layer(), what, words, frame, level: self.level.value, seen })
    }
}

pub struct Drawn {
    glass: Layer,
    what: What,
    words: Option<Rc<Paragraph>>,
    frame: Rect,
    level: f64,
    seen: f64,
}

impl Drawn {
    pub fn paint(&self, origin: gpui::Point<Pixels>, window: &mut Window) {
        let everywhere = window.content_mask().bounds;
        uiui::paint(&self.glass, origin, everywhere, window);
        let all = Layer::new();
        all.set_opacity(self.seen);
        let white = |alpha: f32| Color::WHITE.with_alpha(alpha);
        let (left, middle) = (self.frame.min_x() + PAD, self.frame.center().y);
        let (What::Level(symbol, _) | What::Words(symbol, _)) = &self.what;
        let icon = symbol.line(17.0, white(1.0), window.scale_factor().into());
        icon.set_position(point(snap(left + ICON / 2.0, window), snap(middle, window)));
        all.add_sublayer(&icon);
        let from = left + ICON + APART;
        match (&self.what, &self.words) {
            (What::Words(..), Some(words)) => {
                all.add_sublayer(&text_at(words, from, middle - WORDS.line_height / 2.0, white(1.0), window));
            }
            (What::Words(..), None) => {}
            (What::Level(..), _) => {
                let line = Layer::new();
                line.set_frame(rect(from, middle - THICK / 2.0, LINE, THICK));
                line.set_corner_radius(THICK / 2.0);
                line.set_masks_to_bounds(true);
                line.set_background(white(0.2));
                let fill = Layer::new();
                fill.set_frame(rect(0.0, 0.0, LINE * self.level.clamp(0.0, 1.0), THICK));
                fill.set_background(white(1.0));
                line.add_sublayer(&fill);
                all.add_sublayer(&line);
                let number = SharedString::from(format!("{:.0}", self.level.clamp(0.0, 1.0) * 100.0));
                let number = paragraph(&number, DIGITS, 1e3, 1, window);
                let x = from + LINE + APART + NUMBER - number.width();
                all.add_sublayer(&text_at(&number, x, middle - DIGITS.line_height / 2.0, white(0.9), window));
            }
        }
        uiui::paint(&all, origin, everywhere, window);
    }
}
