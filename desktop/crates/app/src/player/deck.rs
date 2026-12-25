//! The bar all that steers a film is on. It is one piece of glass, and low enough to stay in the black edge of a
//! wide film.

use super::hint::{self, Hint};
use crate::bar::Bar;
use crate::design::{paragraph, snap, text_at};
use gpui::{SharedString, Window};
use std::rc::Rc;
use uiui::color::Color;
use uiui::geometry::{Point, Rect, Size, rect};
use uiui::glass::{Appearance, GlassGroup, GlassMaterial, GlassShape, GlassVariant};
use uiui::layer::Layer;
use uiui::text::{Paragraph, TextStyle};

pub const HIGH: f64 = 56.0;
/// From the lower edge of the window, and from its sides.
pub const EDGE: f64 = 24.0;
const SIDE: f64 = 40.0;
/// The same in a small window, on all sides.
pub const NARROW: f64 = 12.0;
/// A button, and from the edge of the glass to it.
pub const CELL: f64 = 44.0;
const INSET: f64 = 6.0;
/// On a wide screen it ends here, or where this part of the window does. Nobody should have to go further.
const WIDEST: f64 = 1240.0;
const PART: f64 = 0.62;
/// From a time to the button beside it, and to the timeline.
const BESIDE: f64 = 8.0;
const APART: f64 = 14.0;
/// How far beside the timeline a press still means its end.
pub const REACH: f64 = 9.0;
/// How near to the beginning of a chapter it is meant.
const NEAR: f64 = 5.0;
pub const DIGITS: TextStyle = TextStyle::FOOTNOTE.weight(gpui::FontWeight::MEDIUM).tabular();

/// What can be pointed at on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Play,
    Back,
    Forward,
    Time,
    /// The time at the right end, which can tell three things.
    Rest,
    Volume,
    Tracks,
    Episodes,
    More,
    /// The film in a small window.
    Small,
    Screen,
}

/// Those of them that are buttons.
pub const BUTTONS: [Part; 9] = [
    Part::Play,
    Part::Back,
    Part::Forward,
    Part::Volume,
    Part::Tracks,
    Part::Episodes,
    Part::More,
    Part::Small,
    Part::Screen,
];
const LEFT: [Part; 3] = [Part::Play, Part::Back, Part::Forward];

/// Where everything on it is, in the points of the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Deck {
    pub bar: Rect,
    /// The buttons and where each begins.
    cells: Vec<(Part, f64)>,
    /// The middle of the timeline.
    pub line: Rect,
    /// Where the two times are. The first ends at the end of its place, and the other begins where its begins.
    pub times: [Rect; 2],
    window: Size,
}

/// Buttons beside each other, and where each begins.
fn row(parts: &[Part], from: f64) -> Vec<(Part, f64)> {
    parts.iter().enumerate().map(|(index, part)| (*part, from + CELL * index as f64)).collect()
}

impl Deck {
    /// Without the parts it `lacks`. `digits` is how wide the widest time is on each side.
    pub fn new(window: Size, lacks: &[Part], digits: [f64; 2]) -> Self {
        let width = (window.width - 2.0 * SIDE).min(WIDEST.max(window.width * PART)).round();
        let bar = rect(((window.width - width) / 2.0).round(), window.height - EDGE - HIGH, width, HIGH);
        let right = [Part::Volume, Part::Tracks, Part::Episodes, Part::More, Part::Small, Part::Screen];
        let right = right.into_iter().filter(|part| !lacks.contains(part));
        let right: Vec<_> = right.collect();
        let from = bar.min_x() + INSET;
        let to = bar.max_x() - INSET - CELL * right.len() as f64;
        let place = |x: f64, digits: f64| rect(x, bar.min_y(), digits, HIGH);
        let times = [place(from + CELL * 3.0 + BESIDE, digits[0]), place(to - BESIDE - digits[1], digits[1])];
        let start = times[0].max_x() + APART;
        let line = rect(start, bar.center().y, (times[1].min_x() - APART - start).max(1.0), 0.0);
        Self { bar, cells: [row(&LEFT, from), row(&right, to)].concat(), line, times, window }
    }

    /// What is left of it in a small window: the first three buttons and the timeline.
    pub fn small(window: Size) -> Self {
        let bar = rect(NARROW, window.height - NARROW - HIGH, (window.width - 2.0 * NARROW).max(1.0), HIGH);
        let from = bar.min_x() + INSET;
        let start = from + CELL * LEFT.len() as f64 + BESIDE;
        let line = rect(start, bar.center().y, (bar.max_x() - INSET - APART - start).max(1.0), 0.0);
        // Nobody reads times there.
        let times = [line.min_x(), line.max_x()].map(|x| rect(x, bar.min_y(), 0.0, HIGH));
        Self { bar, cells: row(&LEFT, from), line, times, window }
    }

    /// Its buttons, from the left.
    pub fn parts(&self) -> impl Iterator<Item = Part> + '_ {
        self.cells.iter().map(|(part, _)| *part)
    }

    pub fn cell(&self, part: Part) -> Rect {
        let place = |x: f64| rect(x, self.bar.min_y() + INSET, CELL, CELL);
        match part {
            Part::Time => self.line,
            Part::Rest => self.times[1],
            _ => self.cells.iter().find(|(own, _)| *own == part).map_or(self.bar, |(_, x)| place(*x)),
        }
    }

    /// How far around a button a press still means it: up to the edge of the glass, down to the edge of the window,
    /// and to its corners from the first and the last one.
    pub fn reach(&self, part: Part) -> gpui::Edges<gpui::Pixels> {
        let beside = |is_last: bool| if is_last { INSET + SIDE } else { 0.0 };
        gpui::Edges {
            top: INSET,
            bottom: INSET + EDGE,
            left: beside(part == Part::Play),
            right: beside(part == Part::Screen),
        }
        .map(|side| gpui::px(*side as f32))
    }

    /// What a place in the window means.
    pub fn at(&self, at: Point) -> Option<Part> {
        if at.y < self.bar.min_y() || at.y > self.window.height {
            return None;
        }
        let reach = |part: Part, x: f64| {
            let reach = self.reach(part).map(|side| f64::from(f32::from(*side)));
            (x - reach.left..=x + CELL + reach.right).contains(&at.x)
        };
        if let Some((part, _)) = self.cells.iter().find(|(part, x)| reach(*part, *x)) {
            return Some(*part);
        }
        if (self.line.min_x() - REACH..=self.line.max_x() + REACH).contains(&at.x) {
            return Some(Part::Time);
        }
        (self.times[1].min_x()..=self.times[1].max_x()).contains(&at.x).then_some(Part::Rest)
    }

    /// Which part of the film a place on the timeline is. Near the beginning of a chapter it is that, as nobody can
    /// hit it.
    pub fn part(&self, x: f64, chapters: &[f64]) -> f64 {
        let part = |x: f64| ((x - self.line.min_x()) / self.line.size.width).clamp(0.0, 1.0);
        let away = |chapter: &f64| (self.line.min_x() + self.line.size.width * chapter - x).abs();
        let near = chapters.iter().copied().filter(|chapter| away(chapter) <= NEAR);
        near.min_by(|one, other| away(one).total_cmp(&away(other))).unwrap_or(part(x))
    }

    pub fn x(&self, part: f64) -> f64 {
        self.line.min_x() + self.line.size.width * part.clamp(0.0, 1.0)
    }
}

/// Glass over the film, in one or more shapes that melt into each other.
pub struct Glass {
    group: GlassGroup,
    known: Option<(f64, f64)>,
}

impl Default for Glass {
    fn default() -> Self {
        Self { group: GlassGroup::new(1.0), known: None }
    }
}

impl Glass {
    /// One round piece.
    pub fn round(&mut self, frame: Rect, seen: f64, window: &Window) {
        self.of(frame.size.height, seen, window);
        self.group.set_shapes([GlassShape::capsule(frame)]);
    }

    /// The bar and the hint that comes out of it. They melt into each other as long as they are nearer than `gap`.
    pub fn with_drop(&mut self, bar: Rect, hint: Option<(Rect, f64)>, gap: f64, seen: f64, window: &Window) {
        self.of(bar.size.height, seen, window);
        let apart = hint.map_or(gap, |(hint, _)| (bar.min_y() - hint.max_y()).clamp(0.0, gap));
        self.group.set_smoothness(2.0 * gap - apart);
        let hint = hint.map(|(frame, radius)| GlassShape::new(frame, radius));
        self.group.set_shapes([GlassShape::capsule(bar)].into_iter().chain(hint));
    }

    /// The glass of something so high.
    fn of(&mut self, high: f64, seen: f64, window: &Window) {
        self.group.layer().set_opacity(seen);
        let known = Some((high, f64::from(window.scale_factor())));
        if self.known != known {
            self.known = known;
            let scale = f64::from(window.scale_factor());
            self.group.set_display_scale(scale);
            let whole = Size { width: high, height: high };
            self.group.set_material(GlassMaterial::resolve(GlassVariant::Film, whole, Appearance::Dark, scale));
        }
    }

    pub fn layer(&self) -> Layer {
        self.group.layer().clone()
    }
}

/// What is on the glass of the bar, besides its buttons.
pub struct Look {
    pub deck: Deck,
    pub glass: Layer,
    pub seen: f64,
    pub times: Option<Rc<[Paragraph; 2]>>,
    /// How much brighter the second one is, for the mouse is on it.
    pub lit_rest: f64,
    /// There is none before it is known how long the film is.
    pub has_line: bool,
    pub time: Bar,
    pub chapters: Rc<[f64]>,
    /// Where the film was before a long way.
    pub before: Option<(f64, f64)>,
    /// What is below the button that is pointed at, and how much of it is seen.
    pub plate: Option<(Rect, f64)>,
    pub hint: Option<hint::Drawn>,
}

impl Look {
    pub fn paint(&self, origin: gpui::Point<gpui::Pixels>, window: &mut Window) {
        if self.seen <= 0.0 {
            return;
        }
        let everywhere = window.content_mask().bounds;
        uiui::paint(&self.glass, origin, everywhere, window);
        let all = Layer::new();
        all.set_frame(Rect::from_size(self.deck.window));
        all.set_opacity(self.seen);
        let white = |alpha: f64| Color::WHITE.with_alpha(alpha as f32);
        if let Some((frame, seen)) = self.plate {
            let plate = Layer::new();
            plate.set_frame(frame);
            plate.set_corner_radius(frame.size.shorter_side() / 2.0);
            plate.set_background(white(0.13 * seen));
            all.add_sublayer(&plate);
        }
        if let Some(pair) = &self.times {
            let [passed, rest] = pair.as_ref();
            let [first, last] = self.deck.times;
            let y = first.center().y - DIGITS.line_height / 2.0;
            all.add_sublayer(&text_at(passed, first.max_x() - passed.width(), y, white(0.92), window));
            all.add_sublayer(&text_at(rest, last.min_x(), y, white(0.62 + 0.38 * self.lit_rest), window));
        }
        if self.has_line {
            let gaps: Vec<_> = self.chapters.iter().map(|part| snap(self.deck.x(*part), window)).collect();
            all.add_sublayer(&self.time.layer(&gaps));
            if let Some((part, seen)) = self.before {
                let mark = Layer::new();
                let (x, y) = (snap(self.deck.x(part), window), self.deck.line.min_y());
                mark.set_frame(rect(x - 1.5, y - 8.0, 3.0, 16.0));
                mark.set_corner_radius(1.5);
                mark.set_background(white(seen));
                all.add_sublayer(&mark);
            }
        }
        if let Some(hint) = &self.hint {
            all.add_sublayer(&hint.layer(window));
        }
        uiui::paint(&all, origin, everywhere, window);
    }
}

/// How wide the two times get at most in a film of this length, so that nothing moves as time goes on.
pub fn digits(length: f64, window: &Window) -> [f64; 2] {
    let wide = |text: String| paragraph(&SharedString::from(text), DIGITS, 1e4, 1, window).width().ceil();
    let whole = super::clock(length);
    // The second one can also be a time of the day.
    [wide(whole.clone()), wide(format!("−{whole}")).max(wide("00:00".to_owned()))]
}

/// Whether the hint would lie on something else above the bar.
pub fn covers(hint: &Hint, deck: &Deck, frame: Rect) -> f64 {
    if hint.rest(deck).outset(6.0).intersection(frame).is_empty() { 0.0 } else { hint.seen() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uiui::geometry::{point, size};

    fn deck(width: f64, height: f64) -> Deck {
        Deck::new(size(width, height), &[], [50.0, 56.0])
    }

    #[test]
    fn it_stays_in_the_black_edge_of_a_wide_film() {
        for (width, height) in [(1920.0, 1080.0), (2560.0, 1440.0), (1200.0, 675.0)] {
            let black = (height - width / 2.39) / 2.0;
            assert!(deck(width, height).bar.min_y() >= height - black - 0.5, "{width} by {height}");
        }
    }

    #[test]
    fn everything_has_its_own_place_in_every_window() {
        for width in [960.0, 1280.0, 1920.0, 3840.0] {
            let deck = deck(width, 800.0);
            let parts = [Part::Play, Part::Back, Part::Forward, Part::Time, Part::Rest, Part::Volume, Part::Tracks];
            let parts = parts.into_iter().chain([Part::Episodes, Part::More, Part::Small, Part::Screen]);
            let middles: Vec<_> = parts.map(|part| (part, deck.cell(part).center())).collect();
            assert!(middles.windows(2).all(|pair| pair[0].1.x < pair[1].1.x));
            for (part, middle) in middles {
                assert_eq!(deck.at(middle), Some(part));
            }
            assert!(deck.line.size.width > 300.0);
            assert_eq!(deck.at(deck.times[0].center()), None, "a press on the time goes nowhere");
        }
    }

    #[test]
    fn a_small_window_has_room_for_what_is_left() {
        for (width, height) in [(280.0, 158.0), (480.0, 270.0)] {
            let deck = Deck::small(size(width, height));
            for part in [Part::Play, Part::Back, Part::Forward, Part::Time] {
                assert_eq!(deck.at(deck.cell(part).center()), Some(part));
            }
            assert!(deck.line.size.width > 80.0 && deck.line.max_x() < deck.bar.max_x());
            assert!(deck.bar.min_y() > 36.0 + 2.0 * NARROW, "what is at the top lies on it");
        }
    }

    #[test]
    fn the_edge_of_the_screen_belongs_to_what_is_above_it() {
        let deck = deck(1280.0, 720.0);
        assert_eq!(deck.at(point(0.0, 720.0)), Some(Part::Play));
        assert_eq!(deck.at(point(1280.0, 720.0)), Some(Part::Screen));
        assert_eq!(deck.at(point(deck.line.center().x, 720.0)), Some(Part::Time));
        assert_eq!(deck.at(point(deck.line.center().x, deck.bar.min_y() - 1.0)), None);
    }

    #[test]
    fn a_place_near_a_chapter_is_its_beginning() {
        let deck = deck(1280.0, 720.0);
        let chapters = [0.25, 0.5];
        assert_eq!(deck.part(deck.x(0.5) + 4.0, &chapters), 0.5);
        assert!(deck.part(deck.x(0.5) + 7.0, &chapters) > 0.5);
        assert_eq!((deck.part(0.0, &chapters), deck.part(1280.0, &chapters)), (0.0, 1.0));
    }
}
