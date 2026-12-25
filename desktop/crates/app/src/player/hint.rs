//! What stands above the bar about the thing that is pointed at: what a button does and its key, how loud it is, or
//! what is seen at a time. It comes out of the glass of the bar like a drop. For the next thing it is there at once,
//! since nobody waits for a label to arrive.

use super::deck::{Deck, HIGH, Part};
use crate::design::{paragraph, rounded, text_at};
use gpui::{SharedString, Window};
use std::rc::Rc;
use uiui::animation::{Animated, Spring, ease};
use uiui::color::{Color, rgba};
use uiui::flow::moves;
use uiui::geometry::{Rect, Size, rect, size};
use uiui::layer::{Contents, ImageData, Layer};
use uiui::text::{Paragraph, TextStyle};

/// Between the bar and what is above it.
pub const GAP: f64 = 10.0;
/// A line of words.
pub const LINE: f64 = 34.0;
const PAD: f64 = 14.0;
/// From the edge of the glass to a picture, and to the line that shows how loud it is.
const INSET: f64 = 6.0;
const RADIUS: f64 = 20.0;
/// How wide a picture of the film is.
pub const STILL: f64 = 256.0;
/// How loud it is.
const LEVEL: Size = size(CELL, 156.0);
const CELL: f64 = 44.0;
/// A label waits this long, in seconds. Whoever knows the button is faster.
const WAITS: f64 = 0.35;
const WORDS: TextStyle = TextStyle::FOOTNOTE.weight(gpui::FontWeight::MEDIUM);
const TIME: TextStyle = TextStyle::FOOTNOTE.weight(gpui::FontWeight::SEMIBOLD).tabular();
const KEY: TextStyle = TextStyle::new(11.0, 14.0).weight(gpui::FontWeight::MEDIUM);

/// A sheet of pictures, and the part of it that is meant.
pub type Still = (Rc<ImageData>, [u32; 4]);

/// What it says.
#[derive(Clone)]
pub enum Says {
    Words {
        words: Rc<Paragraph>,
        key: Option<Rc<Paragraph>>,
    },
    Level(f64),
    /// A time, the chapter it is in, and what is seen then.
    Time {
        time: Rc<Paragraph>,
        chapter: Option<Rc<Paragraph>>,
        still: Option<Still>,
    },
}

impl Says {
    pub fn words(words: &SharedString, key: Option<&SharedString>, window: &Window) -> Self {
        let line = |text: &SharedString, style: TextStyle| Rc::new(paragraph(text, style, 1e4, 1, window));
        Self::Words { words: line(words, WORDS), key: key.map(|key| line(key, KEY)) }
    }

    pub fn time(time: &SharedString, chapter: Option<&SharedString>, still: Option<Still>, window: &Window) -> Self {
        let line = |text: &SharedString, style: TextStyle| Rc::new(paragraph(text, style, STILL - 80.0, 1, window));
        Self::Time { time: line(time, TIME), chapter: chapter.map(|name| line(name, WORDS)), still }
    }

    fn size(&self) -> Size {
        match self {
            Self::Words { words, key } => {
                // The key has room on its other side of the same size as above it.
                let key = key.as_ref().map_or(0.0, |key| cap(key) + 10.0 - (PAD - (LINE - CAP) / 2.0));
                size((words.width() + 2.0 * PAD + key).ceil(), LINE)
            }
            Self::Level(_) => LEVEL,
            Self::Time { time, chapter, still } => {
                let words = time.width() + chapter.as_ref().map_or(0.0, |chapter| chapter.width() + 8.0);
                let line = (words + 2.0 * PAD).ceil();
                match still {
                    Some((_, [_, _, wide, high])) => {
                        let picture = (STILL * f64::from(*high) / f64::from((*wide).max(1))).round();
                        size(STILL + 2.0 * INSET, picture + INSET + LINE)
                    }
                    None => size(line, LINE),
                }
            }
        }
    }

    fn radius(&self) -> f64 {
        match self {
            Self::Time { still: Some(_), .. } => RADIUS,
            _ => self.size().shorter_side() / 2.0,
        }
    }
}

const CAP: f64 = 20.0;

/// How wide the plate of a key is.
fn cap(key: &Paragraph) -> f64 {
    (key.width() + 12.0).ceil().max(CAP)
}

#[derive(Default)]
pub struct Hint {
    of: Option<Part>,
    says: Option<Says>,
    /// What it said before, and how much of that is still seen.
    said: Option<(Says, f64)>,
    fresh: f64,
    seen: Animated,
    /// Its middle.
    x: f64,
    width: Animated,
    height: Animated,
    radius: Animated,
    /// For how long something was pointed at that waits.
    waited: f64,
}

impl Hint {
    pub fn seen(&self) -> f64 {
        self.seen.value.clamp(0.0, 1.0)
    }

    /// What it is about, as long as somebody points at it.
    pub fn of(&self) -> Option<Part> {
        self.of.filter(|_| self.seen.target > 0.0)
    }

    /// Says something about a thing whose middle is at `x`, or goes. `at_once` if nobody has to wait for it.
    pub fn show(&mut self, what: Option<(Part, f64, Says)>, at_once: bool, since: f64) -> bool {
        let Some((of, x, says)) = what else {
            (self.seen.target, self.waited) = (0.0, 0.0);
            return false;
        };
        let is_there = self.seen.value > 0.05;
        if !is_there && !at_once && self.waited < WAITS {
            self.waited += since;
            return true;
        }
        let extent = says.size();
        let is_other = self.of != Some(of);
        let is_words = |says: &Says| matches!(says, Says::Words { .. });
        // From one label to another nothing moves.
        let is_set = !is_there || is_other && is_words(&says) && self.says.as_ref().is_some_and(is_words);
        if is_set {
            (self.said, self.fresh) = (None, 1.0);
        } else if is_other {
            self.said = self.says.take().map(|said| (said, self.fresh));
            self.fresh = 0.0;
        }
        for (side, to) in
            [(&mut self.width, extent.width), (&mut self.height, extent.height), (&mut self.radius, says.radius())]
        {
            side.target = to;
            if is_set {
                side.set(to);
            }
        }
        (self.of, self.x, self.says) = (Some(of), x, Some(says));
        self.seen.target = 1.0;
        false
    }

    pub fn advance(&mut self, since: f64, is_still: bool) -> bool {
        let comes = self.seen.target > 0.0;
        let mut goes_on = false;
        let slow = Spring::from_response(if comes { 0.3 } else { 0.22 }, if comes { 0.82 } else { 1.0 });
        for (value, spring, near) in [
            (&mut self.seen, slow, 0.002),
            (&mut self.width, moves(), 0.1),
            (&mut self.height, moves(), 0.1),
            (&mut self.radius, moves(), 0.1),
        ] {
            if is_still {
                value.set(value.target);
            }
            value.advance(spring, since);
            goes_on |= value.settle(near, 10.0 * near);
        }
        self.fresh = if is_still { 1.0 } else { (self.fresh + since / 0.16).min(1.0) };
        if let Some((_, seen)) = &mut self.said {
            *seen -= since / 0.09;
        }
        self.said = self.said.take().filter(|(_, seen)| *seen > 0.0 && !is_still);
        if self.seen.value <= 0.0 && !comes {
            (self.of, self.says, self.said) = (None, None, None);
        }
        goes_on || self.fresh < 1.0 || self.said.is_some()
    }

    /// Where it is at rest. It never goes past the ends of the bar.
    pub fn rest(&self, deck: &Deck) -> Rect {
        let [width, height] = [self.width.value, self.height.value];
        let (from, to) = (deck.bar.min_x() + width / 2.0, deck.bar.max_x() - width / 2.0);
        let x = self.x.min(to).max(from);
        rect(x - width / 2.0, deck.bar.min_y() - GAP - height, width, height)
    }

    /// Its glass and how round that is. On its way it is a drop that is still in the bar.
    pub fn glass(&self, deck: &Deck) -> Option<(Rect, f64)> {
        let seen = self.seen.value;
        if seen <= 0.0 || self.says.is_none() {
            return None;
        }
        let rest = self.rest(deck);
        let drop = size(rest.size.width.min(HIGH), 24.0);
        let between = |from: f64, to: f64| (from + (to - from) * seen).max(1.0);
        let extent = size(between(drop.width, rest.size.width), between(drop.height, rest.size.height));
        let below = deck.bar.min_y() + 26.0;
        let bottom = below + (rest.max_y() - below) * seen;
        let frame = rect(rest.center().x - extent.width / 2.0, bottom - extent.height, extent.width, extent.height);
        Some((frame, self.radius.value.min(extent.shorter_side() / 2.0)))
    }

    /// What is on that glass.
    pub fn drawn(&self, deck: &Deck) -> Option<Drawn> {
        let (frame, radius) = self.glass(deck)?;
        let light = ((self.seen.value - 0.45) / 0.55).clamp(0.0, 1.0);
        // The new words wait until the old ones are almost gone.
        let fresh = ((self.fresh - 0.4) / 0.6).max(0.0);
        let says = self.says.clone().map(|says| (says, ease(fresh) * light));
        let said = self.said.clone().map(|(said, seen)| (said, ease(seen) * light));
        Some(Drawn { frame, radius, says: [said, says].into_iter().flatten().collect() })
    }

    /// The line one drags for the volume, from its lower end.
    pub fn level(&self, deck: &Deck) -> Option<Rect> {
        let rest = self.rest(deck);
        self.of().filter(|of| *of == Part::Volume).map(|_| rest.outset(-INSET))
    }
}

pub struct Drawn {
    frame: Rect,
    radius: f64,
    /// Each with how much of it is seen.
    says: Vec<(Says, f64)>,
}

impl Drawn {
    pub fn layer(&self, window: &Window) -> Layer {
        let [clip, inside] = rounded(self.frame, self.radius);
        for (says, seen) in &self.says {
            let own = Layer::new();
            own.set_frame(Rect::from_size(self.frame.size));
            own.set_opacity(*seen);
            self.draw(says, &own, window);
            inside.add_sublayer(&own);
        }
        clip
    }

    fn draw(&self, says: &Says, on: &Layer, window: &Window) {
        let white = |alpha: f32| Color::WHITE.with_alpha(alpha);
        // What is said keeps its size and its place in the middle while the glass changes.
        let (own, whole) = (says.size(), self.frame.size);
        let left = (whole.width - own.width) / 2.0;
        let line = |from: f64, style: TextStyle| from + (LINE - style.line_height) / 2.0;
        match says {
            Says::Words { words, key } => {
                let top = (whole.height - LINE) / 2.0;
                on.add_sublayer(&text_at(words, left + PAD, line(top, WORDS), white(1.0), window));
                if let Some(key) = key {
                    let plate = Layer::new();
                    let x = left + PAD + words.width() + 10.0;
                    plate.set_frame(rect(x, top + (LINE - CAP) / 2.0, cap(key), CAP));
                    plate.set_corner_radius(CAP / 2.0);
                    plate.set_background(white(0.16));
                    on.add_sublayer(&plate);
                    on.add_sublayer(&text_at(
                        key,
                        x + (cap(key) - key.width()) / 2.0,
                        line(top, KEY),
                        white(0.8),
                        window,
                    ));
                }
            }
            Says::Level(level) => {
                let track = rect(INSET, INSET, whole.width - 2.0 * INSET, (whole.height - 2.0 * INSET).max(1.0));
                let [clip, inside] = rounded(track, track.size.shorter_side() / 2.0);
                clip.set_background(white(0.14));
                let high = track.size.height * level.clamp(0.0, 1.0);
                let words = |color: Color| {
                    let number = SharedString::from(format!("{:.0}", level * 100.0));
                    let number = paragraph(&number, KEY.tabular(), 1e3, 1, window);
                    let x = (track.size.width - number.width()) / 2.0;
                    text_at(&number, x, track.size.height - 10.0 - KEY.line_height, color, window)
                };
                inside.add_sublayer(&words(white(0.9)));
                let fill = Layer::new();
                fill.set_frame(rect(0.0, track.size.height - high, track.size.width, high));
                fill.set_background(white(1.0));
                fill.set_masks_to_bounds(true);
                // The number is dark as far as it is on the light part.
                let dark = Layer::new();
                dark.set_frame(rect(0.0, high - track.size.height, track.size.width, track.size.height));
                dark.add_sublayer(&words(rgba(0.08, 0.08, 0.1, 1.0)));
                fill.add_sublayer(&dark);
                inside.add_sublayer(&fill);
                on.add_sublayer(&clip);
            }
            Says::Time { time, chapter, still } => {
                let wide = time.width() + chapter.as_ref().map_or(0.0, |chapter| chapter.width() + 8.0);
                let from = (whole.width - wide) / 2.0;
                let top = whole.height - LINE;
                on.add_sublayer(&text_at(time, from, line(top, TIME), white(1.0), window));
                if let Some(chapter) = chapter {
                    on.add_sublayer(&text_at(chapter, from + time.width() + 8.0, line(top, WORDS), white(0.7), window));
                }
                if let Some((sheet, place)) = still {
                    let [x, y, wide, high] = place.map(f64::from);
                    // It grows with the glass, and the words always stand below it.
                    let full = STILL / wide.max(1.0);
                    let grown = (whole.width - own.width) / STILL + 1.0;
                    let grown = grown.min((top - INSET) / (high * full).round()).max(0.0);
                    let extent = size(STILL * grown, (high * full).round() * grown);
                    let part = full * grown;
                    let frame =
                        rect((whole.width - extent.width) / 2.0, top - extent.height, extent.width, extent.height);
                    let [clip, inside] = rounded(frame, (RADIUS - INSET).min(extent.shorter_side() / 2.0));
                    clip.set_background(rgba(0.1, 0.1, 0.11, 1.0));
                    let picture = Layer::new();
                    let [across, down] = [sheet.width, sheet.height].map(|side| f64::from(side) * part);
                    picture.set_frame(rect(-x * part, -y * part, across, down));
                    picture.set_contents(Contents::Image { data: sheet.clone(), tint: None });
                    inside.add_sublayer(&picture);
                    on.add_sublayer(&clip);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck() -> Deck {
        Deck::new(size(1280.0, 720.0), true, [50.0, 56.0])
    }

    fn rests(hint: &mut Hint) {
        while hint.advance(0.016, false) {}
    }

    #[test]
    fn it_waits_only_for_the_first_label() {
        let (deck, mut hint) = (deck(), Hint::default());
        let level = |part: Part| Some((part, deck.cell(part).center().x, Says::Level(0.5)));
        assert!(hint.show(level(Part::More), false, 0.1), "somebody may only pass by");
        assert!(hint.glass(&deck).is_none());
        while hint.show(level(Part::More), false, 0.1) {}
        rests(&mut hint);
        assert_eq!(hint.of(), Some(Part::More));
        assert!(!hint.show(level(Part::Tracks), false, 0.0));
        assert_eq!(hint.of(), Some(Part::Tracks), "from there on nobody waits");
        assert_eq!(hint.rest(&deck).center().x, deck.cell(Part::Tracks).center().x, "and it is there at once");
    }

    #[test]
    fn it_comes_out_of_the_bar_and_goes_back_into_it() {
        let (deck, mut hint) = (deck(), Hint::default());
        hint.show(Some((Part::Volume, deck.cell(Part::Volume).center().x, Says::Level(0.5))), true, 0.0);
        hint.advance(0.02, false);
        let (drop, _) = hint.glass(&deck).unwrap();
        assert!(drop.max_y() > deck.bar.min_y(), "it is still in the glass of the bar");
        rests(&mut hint);
        let (frame, radius) = hint.glass(&deck).unwrap();
        assert_eq!((frame.max_y(), frame.size), (deck.bar.min_y() - GAP, LEVEL));
        assert_eq!(radius, CELL / 2.0);
        hint.show(None, true, 0.0);
        assert_eq!(hint.of(), None);
        rests(&mut hint);
        assert!(hint.glass(&deck).is_none());
    }

    #[test]
    fn it_stays_between_the_ends_of_the_bar() {
        let (deck, mut hint) = (deck(), Hint::default());
        hint.show(Some((Part::Time, -500.0, Says::Level(1.0))), true, 0.0);
        rests(&mut hint);
        assert_eq!(hint.rest(&deck).min_x(), deck.bar.min_x());
    }
}
