//! What a key or the wheel just changed, in a small piece of glass at the top. Nothing else has to come for that.

use super::deck::{DIGITS, Glass};
use super::{BACK, EDGE};
use crate::design::{paragraph, rounded, snap, text_at};
use gpui::{Pixels, SharedString, Window};
use std::rc::Rc;
use uiui::Symbol;
use uiui::animation::{Animated, Spring, ease};
use uiui::color::Color;
use uiui::flow::moves;
use uiui::geometry::{Affine, Rect, point, rect, size};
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
/// How what is told takes the place of what was.
fn turns() -> Spring {
    Spring::from_response(0.2, 1.0)
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// How loud it is, from 0 to 1.
    Level(Symbol, f64),
    Words(Symbol, SharedString),
}

/// Something that is told, and what was told before it as long as that is still seen.
struct Body {
    what: What,
    /// Its words, laid out.
    words: Option<Rc<Paragraph>>,
    seen: Animated,
}

impl Body {
    /// How wide it is with all that is around it.
    fn width(&self) -> f64 {
        let own = match self.what {
            What::Level(..) => LINE + APART + NUMBER,
            What::Words(..) => self.words.as_ref().map_or(0.0, |words| words.width()),
        };
        // Half of it is on each side of a whole pixel.
        ((2.0 * PAD + ICON + APART + own) / 2.0).ceil() * 2.0
    }
}

#[derive(Default)]
pub struct Told {
    /// What is told now is the last one.
    bodies: Vec<Body>,
    seen: Animated,
    width: Animated,
    /// Follows how loud it is.
    level: Animated,
    glass: Glass,
}

impl Told {
    pub fn tell(&mut self, what: What) {
        let is_same = |body: &Body| match (&body.what, &what) {
            (What::Level(..), What::Level(..)) => true,
            (before, now) => before == now,
        };
        let known = self.bodies.iter().position(is_same);
        if let What::Level(_, level) = &what {
            self.level.target = *level;
            if known.is_none() {
                self.level.set(*level);
            }
        }
        let mut body = match known {
            Some(index) => self.bodies.remove(index),
            None => Body { what: what.clone(), words: None, seen: Animated::default() },
        };
        body.what = what;
        body.seen.target = 1.0;
        self.bodies.iter_mut().for_each(|before| before.seen.target = 0.0);
        self.bodies.push(body);
        self.seen.target = 1.0;
    }

    pub fn leave(&mut self) {
        self.seen.target = 0.0;
    }

    pub fn advance(&mut self, since: f64, is_still: bool, window: &Window) -> bool {
        let is_new = self.seen.value <= 0.05;
        if is_new && self.bodies.len() > 1 {
            self.bodies.drain(..self.bodies.len() - 1);
        }
        let Some(now) = self.bodies.last_mut() else { return false };
        if let (What::Words(_, words), None) = (&now.what, &now.words) {
            now.words = Some(Rc::new(paragraph(words, WORDS, 420.0, 1, window)));
        }
        self.width.target = now.width();
        if is_new {
            self.width.set(self.width.target);
            now.seen.set(1.0);
        }
        let mut goes_on = false;
        for body in &mut self.bodies {
            if is_still {
                body.seen.set(body.seen.target);
            }
            body.seen.advance(turns(), since);
            goes_on |= body.seen.settle(0.004, 0.04);
        }
        self.bodies.retain(|body| body.seen.value > 0.0 || body.seen.target > 0.0);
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
            self.bodies.clear();
        }
        goes_on
    }

    /// What to draw at the top of a window this wide.
    pub fn drawn(&mut self, window: &Window) -> Option<Drawn> {
        if self.bodies.is_empty() {
            return None;
        }
        let across = f64::from(f32::from(window.viewport_size().width));
        let seen = self.seen.value.max(0.0);
        // It comes from a little above and is smaller there.
        let part = 0.86 + 0.14 * seen;
        let middle = point((across / 2.0).round(), f64::from(EDGE + BACK / 2.0) - 14.0 * (1.0 - seen));
        let around = |width: f64, height: f64| rect(middle.x - width / 2.0, middle.y - height / 2.0, width, height);
        let seen = ease(seen.min(1.0));
        self.glass.round(around(self.width.value * part, HIGH * part), seen, window);
        // What is in it is cut at its edge, also while it is not as wide yet as what it tells.
        let frame = around(self.width.value, HIGH);
        let [clip, inside] = rounded(frame, HIGH / 2.0);
        clip.set_transform(Affine::scale(part, part));
        clip.set_opacity(seen);
        inside.set_frame(rect(-frame.min_x(), -frame.min_y(), across, frame.max_y()));
        for body in &self.bodies {
            inside.add_sublayer(&self.drawn_body(body, frame, window));
        }
        Some(Drawn { glass: self.glass.layer(), words: clip })
    }

    /// Something that is told, on a piece of glass that is not always as wide as it.
    fn drawn_body(&self, body: &Body, frame: Rect, window: &Window) -> Layer {
        let all = Layer::new();
        all.set_frame(Rect::from_size(size(frame.max_x(), frame.max_y())));
        all.set_opacity(body.seen.value.clamp(0.0, 1.0));
        let white = |alpha: f32| Color::WHITE.with_alpha(alpha);
        let free = frame.size.width - body.width();
        let middle = frame.center().y;
        let (What::Level(symbol, _) | What::Words(symbol, _)) = &body.what;
        // The line of the volume gets longer with the glass. Words stay in the middle of it.
        let left = frame.min_x() + PAD + if body.words.is_some() { (free / 2.0).max(0.0) } else { 0.0 };
        let icon = symbol.line(17.0, white(1.0), window.scale_factor().into());
        icon.set_position(point(snap(left + ICON / 2.0, window), snap(middle, window)));
        all.add_sublayer(&icon);
        let from = left + ICON + APART;
        if let Some(words) = &body.words {
            all.add_sublayer(&text_at(words, from, middle - WORDS.line_height / 2.0, white(1.0), window));
        } else if let What::Level(..) = body.what {
            let level = self.level.value.clamp(0.0, 1.0);
            let long = (LINE + free).max(0.0);
            let line = Layer::new();
            line.set_frame(rect(from, middle - THICK / 2.0, long, THICK));
            line.set_corner_radius(THICK / 2.0);
            line.set_masks_to_bounds(true);
            line.set_background(white(0.2));
            let fill = Layer::new();
            fill.set_frame(rect(0.0, 0.0, long * level, THICK));
            fill.set_background(white(1.0));
            line.add_sublayer(&fill);
            all.add_sublayer(&line);
            let number = SharedString::from(format!("{:.0}", level * 100.0));
            let number = paragraph(&number, DIGITS, 1e3, 1, window);
            let x = frame.max_x() - PAD - number.width();
            all.add_sublayer(&text_at(&number, x, middle - DIGITS.line_height / 2.0, white(0.9), window));
        }
        all
    }
}

pub struct Drawn {
    glass: Layer,
    words: Layer,
}

impl Drawn {
    pub fn paint(&self, origin: gpui::Point<Pixels>, window: &mut Window) {
        let everywhere = window.content_mask().bounds;
        uiui::paint(&self.glass, origin, everywhere, window);
        uiui::paint(&self.words, origin, everywhere, window);
    }
}
