//! Moves subtitles to where somebody wants them, by dragging the words themselves.
//!
//! Lines pull at the words as they come close, as the edge of a screen does with windows, and let go again with a bit
//! more. Two languages that touch become one block: one of them takes its place above or below the other. Between
//! the lines everything goes, and with Alt nothing pulls.

use crate::design::color;
use gpui::{
    App, Bounds, Context, EventEmitter, Font, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Role, ShapedLine, SharedString, TextAlign, TextRun, Window, canvas,
    div, fill, font, prelude::*, px, rgb,
};
use polarity_backend::backend::Settings;
use polarity_backend::player::{FONT, SubtitleStyle as Style};
use polarity_backend::spots::{EDGE, HIGH, Kind, MARGIN, Placing, Second, Side, Spots, View};
use polarity_backend::words::t;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;
use uiui::Theme;
use uiui::animation::{Animated, Spring};
use uiui::color::Color;
use uiui::geometry::rect;
use uiui::layer::{CompositingMode, CornerCurve, Layer};

/// How near a line has to be to catch the words, and how far they have to go to be free again, in points.
const CATCHES: f64 = 10.0;
const LETS_GO: f64 = 18.0;
/// The same for two languages, which take their place beside each other.
const JOINS: f64 = 18.0;
const PARTS: f64 = 30.0;
/// From the words to the edge of their box, and how round that is. A small picture has less of both.
const AROUND: [f64; 2] = [28.0, 14.0];
const RADIUS: f64 = 26.0;
/// A press that moves less is no drag.
const MOVES: f64 = 3.0;
/// From the sides of the picture, as a part of its width.
const ASIDE: f64 = 0.04;
/// How far an arrow key goes, of 720.
const STEP: f64 = 6.0;

/// The words are somewhere else now.
pub struct Placed(pub Spots);

/// What is dragged. Two languages that stand on each other go together, unless it is the second one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    One(usize),
    Both,
}

/// Which part of the words a line pulls at: their begin, their middle or their end.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Line {
    at: f64,
    side: Side,
}

/// What holds the words, across and down.
type Held = [Option<Line>; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x: f64,
    y: f64,
    wide: f64,
    high: f64,
}

impl Area {
    fn middle(&self) -> [f64; 2] {
        [self.x + self.wide / 2.0, self.y + self.high / 2.0]
    }

    fn with(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let right = (self.x + self.wide).max(other.x + other.wide);
        let bottom = (self.y + self.high).max(other.y + other.high);
        Self { x, y, wide: right - x, high: bottom - y }
    }

    fn holds(&self, at: [f64; 2], more: f64) -> bool {
        (self.x - more..self.x + self.wide + more).contains(&at[0])
            && (self.y - more..self.y + self.high + more).contains(&at[1])
    }
}

/// Where both are that are so wide and high.
fn areas(model: &Placing, sizes: [[f64; 2]; 2]) -> [Area; 2] {
    let blocks = model.blocks(sizes.map(|size| size[1]));
    std::array::from_fn(|index| {
        let (block, [wide, high]) = (&blocks[index], sizes[index]);
        Area { x: block.left(wide, model.view.width), y: block.top(), wide, high }
    })
}

/// The lines that are always there: the sides and the middle of the picture, and the places above and below.
fn lines(model: &Placing, high: f64) -> [Vec<Line>; 2] {
    let line = |at, side| Line { at, side };
    let View { width, picture: [left, top, wide, tall] } = model.view;
    let aside = wide * ASIDE;
    let across = vec![
        line((left + aside).max(EDGE), Side::Left),
        line(width / 2.0, Side::Middle),
        line((left + wide - aside).min(width - EDGE), Side::Right),
    ];
    let mut down = vec![
        line(MARGIN * model.scale, Side::Left),
        line(HIGH / 2.0, Side::Middle),
        line(model.lowest().min(HIGH - EDGE), Side::Right),
    ];
    // Black bars have room for words, and the picture has an edge.
    for (begin, end, is_low) in [(0.0, top, false), (top + tall, HIGH, true)] {
        if end - begin < 24.0 {
            continue;
        }
        if end - begin >= high {
            down.push(line((begin + end) / 2.0, Side::Middle));
        }
        down.push(if is_low { line(begin - EDGE, Side::Right) } else { line(end + EDGE, Side::Left) });
    }
    [across, down]
}

/// The line that has the words, which begin at `at` and are so long. The one that had them before holds on longer.
fn caught(lines: &[Line], at: f64, long: f64, before: Option<Line>, unit: f64) -> Option<Line> {
    let far = |line: &Line| (at + long * line.side.part() - line.at).abs();
    if let Some(before) = before.filter(|line| lines.contains(line) && far(line) <= LETS_GO * unit) {
        return Some(before);
    }
    lines
        .iter()
        .copied()
        .filter(|line| far(line) <= CATCHES * unit)
        .min_by(|one, other| far(one).total_cmp(&far(other)))
}

/// The places of both once `what` is dragged to `to`, its upper left corner. `unit` is how much of 720 a point is.
fn dragged(
    model: &Placing,
    sizes: [[f64; 2]; 2],
    what: What,
    to: [f64; 2],
    before: Held,
    unit: Option<f64>,
) -> (Spots, Held) {
    let mut spots = model.spots;
    let index = if what == What::One(1) { 1 } else { 0 };
    let [wide, high] = match what {
        What::One(index) => sizes[index],
        What::Both => {
            let both = areas(model, sizes);
            let both = both[0].with(both[1]);
            [both.wide, both.high]
        }
    };
    let view = model.view;
    let mut now = Area { x: to[0], y: to[1], wide, high };
    if !model.goes_sideways(index) && !(what == What::One(1) && model.is_pair()) {
        now.x = (view.width - wide) / 2.0;
    }

    let is_beside = matches!(what, What::One(_)) && model.kinds[1 - index] != Kind::None;
    let mut others = [Vec::new(), Vec::new()];
    if let (true, Some(unit)) = (is_beside, unit) {
        // Where the other one is without this one.
        let mut alone = model.clone();
        if alone.is_pair() {
            alone.spots.second = Second::Top;
        }
        let other = areas(&alone, sizes)[1 - index];
        let [x, y] = now.middle();
        let [other_x, other_y] = other.middle();
        let is_near = (x - other_x).abs() < (wide.min(other.wide) / 3.0).max(60.0);
        let reach = if model.is_pair() { PARTS } else { JOINS } * unit;
        if is_near && now.y < other.y + other.high + reach && now.y + high > other.y - reach {
            // It stays on its side until it is clearly on the other one.
            let more = match model.spots.second {
                Second::Below => -0.25,
                Second::Above => 0.25,
                _ => 0.0,
            } * if index == 1 { other.high } else { 0.0 };
            let is_below = y >= other_y + more;
            if index == 0 {
                spots.first = Some(match spots.second {
                    Second::At(spot) => spot,
                    _ => view.spot(Side::Middle, view.width / 2.0, MARGIN * model.scale, true),
                });
            }
            // What is said is where the second one is.
            spots.second = if is_below == (index == 1) { Second::Below } else { Second::Above };
            return (spots, [None, None]);
        }
        let line = |at, side| Line { at, side };
        others = [
            vec![line(other.x, Side::Left), line(other_x, Side::Middle), line(other.x + other.wide, Side::Right)],
            vec![line(other.y, Side::Left), line(other.y + other.high, Side::Right)],
        ];
    }

    let mut held = [None, None];
    if let Some(unit) = unit {
        let [mut across, mut down] = lines(model, high);
        let [more_across, more_down] = others;
        across.extend(more_across);
        down.extend(more_down);
        if model.goes_sideways(index) || what == What::One(1) {
            held[0] = caught(&across, now.x, wide, before[0], unit);
        }
        held[1] = caught(&down, now.y, high, before[1], unit);
    }
    if let Some(line) = held[0] {
        now.x = line.at - wide * line.side.part();
    }
    if let Some(line) = held[1] {
        now.y = line.at - high * line.side.part();
    }
    now.x = now.x.clamp(EDGE.min(view.width - EDGE - wide), (view.width - EDGE - wide).max(EDGE));
    now.y = now.y.clamp(EDGE, (HIGH - EDGE - high).max(EDGE));
    let side = held[0].map_or(Side::Middle, |line| line.side);
    let hangs = now.middle()[1] < HIGH / 2.0;
    let spot = view.spot(side, now.x + wide * side.part(), if hangs { now.y } else { now.y + high }, hangs);
    match what {
        What::One(1) => spots.second = Second::At(spot),
        _ => spots.first = Some(spot),
    }
    (spots, held)
}

struct Drag {
    what: What,
    /// From the corner of the words to the mouse.
    grip: [f64; 2],
    held: Held,
    begun: Point<Pixels>,
    has_moved: bool,
}

/// Words as they are drawn, with those that make their outline.
struct Drawn {
    lines: Vec<[ShapedLine; 2]>,
}

pub struct Placer {
    model: Placing,
    style: Style,
    words: [Vec<SharedString>; 2],
    /// It is a sample of how the words look, as large as this view. Their box is only there for somebody who moves them.
    is_whole: bool,
    drawn: Option<(u32, u32, [Drawn; 2])>,
    sizes: [[f64; 2]; 2],
    frame: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Drag>,
    /// What was dragged last, whose lines still fade.
    last: Option<What>,
    /// What the mouse is on, and what the arrow keys move.
    pointed: Option<usize>,
    active: Option<usize>,
    /// How far both still are from where they belong.
    loose: [[Animated; 2]; 2],
    grid: Animated,
    /// How much the mouse has lifted each of them.
    lifts: [Animated; 2],
    /// The lines that hold the words, or did last, and how much they are lit.
    lit: [(Option<Line>, Animated); 2],
    seen_at: Option<Instant>,
}

impl EventEmitter<Placed> for Placer {}

fn font_of(style: &Style) -> Font {
    let name = if style.font_from_subtitles.unwrap_or(true) || style.font.is_empty() { FONT } else { &style.font };
    // DirectWrite knows this one as a weight of its family.
    let (family, weight) = match name.strip_suffix(" Semibold") {
        Some(family) => (family, FontWeight::SEMIBOLD),
        None => (name, FontWeight::NORMAL),
    };
    Font { weight, ..font(SharedString::from(family.to_owned())) }
}

fn ink(hex: &str) -> Hsla {
    rgb(u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xff_ffff)).into()
}

/// Of 720, as the player draws it.
fn outline(style: &Style) -> f64 {
    match style.outline.as_str() {
        "none" => 0.0,
        "medium" => 2.6,
        "thick" => 3.8,
        _ => 1.6,
    }
}

impl Placer {
    /// Over a film, with what `model` knows about it.
    pub fn over_film(model: Placing, words: [Vec<String>; 2], settings: &Settings) -> Self {
        let words = words.map(|lines| lines.into_iter().map(SharedString::from).collect());
        Self {
            model,
            style: settings.subtitle_style.clone(),
            words,
            is_whole: false,
            drawn: None,
            sizes: [[0.0; 2]; 2],
            frame: Rc::default(),
            drag: None,
            last: None,
            pointed: None,
            active: None,
            loose: Default::default(),
            grid: Animated::default(),
            lifts: Default::default(),
            lit: Default::default(),
            seen_at: None,
        }
    }

    /// Over something that stands for a film and fills the view.
    pub fn over_sample(spots: Spots, words: [Vec<String>; 2], settings: &Settings) -> Self {
        let mut model = Placing::new(spots, 1.0, 0.0);
        model.kinds = words.each_ref().map(|lines| if lines.is_empty() { Kind::None } else { Kind::Plain });
        let mut placer = Self { is_whole: true, ..Self::over_film(model, words, settings) };
        placer.restyle(settings);
        placer
    }

    pub fn restyle(&mut self, settings: &Settings) {
        let style = &settings.subtitle_style;
        (self.model.scale, self.model.raise) = (f64::from(style.size) / 100.0, style.raise.min(90).into());
        (self.style, self.drawn) = (style.clone(), None);
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.has_moved)
    }

    pub fn spots(&self) -> Spots {
        self.model.spots
    }

    /// Everything goes back to where it was before anybody moved it.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.model.raise = 0.0;
        self.go(Spots::default(), None, cx);
        cx.emit(Placed(self.model.spots));
    }

    /// How much of 720 a point is.
    fn unit(&self) -> f64 {
        HIGH / f64::from(f32::from(self.frame.get().size.height)).max(1.0)
    }

    fn place_of(&self, at: Point<Pixels>) -> [f64; 2] {
        let (from, unit) = (at - self.frame.get().origin, self.unit());
        [from.x, from.y].map(|side| f64::from(f32::from(side)) * unit)
    }

    fn at(&self, place: [f64; 2]) -> Option<usize> {
        let areas = areas(&self.model, self.sizes);
        let is_there = |index: &usize| self.model.kinds[*index] != Kind::None;
        [1, 0].into_iter().filter(is_there).find(|index| areas[*index].holds(place, 6.0 * self.unit()))
    }

    /// Takes new places. All but what follows the mouse gets there with a short glide.
    fn go(&mut self, spots: Spots, follows: Option<(What, [bool; 2])>, cx: &mut Context<Self>) {
        let before = areas(&self.model, self.sizes);
        self.model.spots = spots;
        let after = areas(&self.model, self.sizes);
        for index in 0..2 {
            let free = match follows {
                Some((What::Both, free)) => free,
                Some((What::One(own), free)) if own == index => free,
                _ => [false; 2],
            };
            let ways = [before[index].x - after[index].x, before[index].y - after[index].y];
            for axis in 0..2 {
                if !free[axis] && ways[axis] != 0.0 {
                    self.loose[index][axis].value += ways[axis];
                }
            }
        }
        cx.notify();
    }

    fn press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let place = self.place_of(event.position);
        self.active = self.at(place);
        let Some(index) = self.active else { return cx.notify() };
        let both = areas(&self.model, self.sizes);
        let what = if index == 0 && self.model.is_pair() { What::Both } else { What::One(index) };
        let area = if what == What::Both { both[0].with(both[1]) } else { both[index] };
        let grip = [place[0] - area.x, place[1] - area.y];
        self.drag = Some(Drag { what, grip, held: [None, None], begun: event.position, has_moved: false });
        cx.notify();
    }

    fn pull(&mut self, at: Point<Pixels>, is_free: bool, cx: &mut Context<Self>) {
        let place = self.place_of(at);
        let unit = self.unit();
        let Some(drag) = &mut self.drag else {
            let pointed = self.at(place);
            if pointed != self.pointed {
                self.pointed = pointed;
                cx.notify();
            }
            return;
        };
        let way = at - drag.begun;
        if !drag.has_moved && f64::from(f32::from(way.x)).hypot(f64::from(f32::from(way.y))) < MOVES {
            return;
        }
        drag.has_moved = true;
        let to = [place[0] - drag.grip[0], place[1] - drag.grip[1]];
        let (what, before) = (drag.what, drag.held);
        let (spots, held) = dragged(&self.model, self.sizes, what, to, before, (!is_free).then_some(unit));
        drag.held = held;
        self.last = Some(what);
        let mut next = self.model.clone();
        next.spots = spots;
        // What a line has caught or let go glides there, and all else follows the mouse at once.
        let is_loose = what == What::Both || !(next.is_pair() || self.model.is_pair());
        let follows = std::array::from_fn(|axis| is_loose && before[axis] == held[axis]);
        self.go(spots, Some((what, follows)), cx);
    }

    fn drop_it(&mut self, cx: &mut Context<Self>) {
        if self.is_whole {
            self.active = None;
        }
        if self.drag.take().is_some_and(|drag| drag.has_moved) {
            cx.emit(Placed(self.model.spots));
        }
        cx.notify();
    }

    /// Goes to the other language with the keys.
    pub fn next(&mut self, cx: &mut Context<Self>) {
        let has_two = self.model.kinds[1] != Kind::None;
        self.active = Some(if has_two && self.active == Some(0) { 1 } else { 0 });
        cx.notify();
    }

    /// Moves with the arrow keys, and says whether it did.
    pub fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let way = match event.keystroke.key.as_str() {
            "left" => [-STEP, 0.0],
            "right" => [STEP, 0.0],
            "up" => [0.0, -STEP],
            "down" => [0.0, STEP],
            _ => return false,
        };
        let index = *self.active.get_or_insert(0);
        let both = areas(&self.model, self.sizes);
        let what = if self.model.is_pair() { What::Both } else { What::One(index) };
        let area = if what == What::Both { both[0].with(both[1]) } else { both[index] };
        let to = [area.x + way[0], area.y + way[1]];
        let (spots, _) = dragged(&self.model, self.sizes, what, to, [None, None], None);
        self.go(spots, None, cx);
        cx.emit(Placed(self.model.spots));
        true
    }

    /// Lays the words out for a frame of this height.
    fn shape(&mut self, window: &Window) {
        let points = 1.0 / self.unit();
        let key = ((points as f32).to_bits(), window.scale_factor().to_bits());
        if self.drawn.as_ref().is_some_and(|(one, other, _)| (*one, *other) == key) {
            return;
        }
        let (font, system) = (font_of(&self.style), window.text_system());
        let id = system.resolve_font(&font);
        // mpv counts the whole height of a font, from its highest letters to its lowest.
        let whole = f32::from(system.ascent(id, px(100.0)) + system.descent(id, px(100.0)).abs()) / 100.0;
        let inks = [ink(&self.style.color), ink(&self.style.outline_color)];
        let own = [self.model.first_line(), self.model.line()];
        let drawn = std::array::from_fn(|index| {
            let size = px((own[index] * points) as f32 / whole.max(0.5));
            let lines = self.words[index].iter().map(|line| {
                inks.map(|color| {
                    let run = TextRun {
                        len: line.len(),
                        font: font.clone(),
                        color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    system.shape_line(line.clone(), size, &[run], None)
                })
            });
            Drawn { lines: lines.collect() }
        });
        for (index, words) in drawn.iter().enumerate() {
            let widest = words.lines.iter().map(|[line, _]| f32::from(line.width())).fold(0.0, f32::max);
            self.sizes[index] = [f64::from(widest) / points, words.lines.len() as f64 * own[index]];
        }
        self.drawn = Some((key.0, key.1, drawn));
    }

    /// They end at the boxes, so none runs through the words.
    fn paint_lines(&self, bounds: Bounds<Pixels>, boxes: &[(Area, f64)], tint: Hsla, window: &mut Window) {
        let seen = self.grid.value.clamp(0.0, 1.0) as f32;
        let Some(what) = self.last.filter(|_| seen > 0.0) else { return };
        let (points, scale) = (1.0 / self.unit(), window.scale_factor());
        let high = match what {
            What::One(index) => self.sizes[index][1],
            What::Both => self.sizes[0][1] + self.sizes[1][1],
        };
        let mut rule = |line: Line, axis: usize, ink: Hsla, thick: f32| {
            // Between two pixels it would be wide and grey.
            let thick = (thick * scale).round().max(1.0) / scale;
            let at = px((((line.at * points) as f32 - thick / 2.0) * scale).round() / scale);
            let long = f64::from(f32::from(if axis == 0 { bounds.size.height } else { bounds.size.width }));
            let near = line.at * points;
            let mut gaps: Vec<[f64; 2]> = boxes
                .iter()
                .map(|(area, _)| [[area.x, area.wide, area.y, area.high], [area.y, area.high, area.x, area.wide]][axis])
                .filter(|[from, extent, ..]| (*from..from + extent).contains(&near))
                .map(|[.., from, extent]| [from, from + extent])
                .collect();
            gaps.sort_by(|one, other| one[0].total_cmp(&other[0]));
            let mut from = 0.0;
            for [begin, end] in gaps.into_iter().chain([[long, long]]) {
                if begin > from {
                    let (start, extent) = (px(from as f32), px((begin - from) as f32));
                    let (corner, extent) = if axis == 0 {
                        (gpui::point(at, start), gpui::size(px(thick), extent))
                    } else {
                        (gpui::point(start, at), gpui::size(extent, px(thick)))
                    };
                    window.paint_quad(fill(Bounds::new(bounds.origin + corner, extent), ink));
                }
                from = from.max(end);
            }
        };
        for (axis, lines) in lines(&self.model, high).into_iter().enumerate() {
            for line in lines {
                rule(line, axis, gpui::white().opacity(0.15 * seen), 1.0);
            }
            let (held, lit) = &self.lit[axis];
            if let Some(line) = held {
                rule(*line, axis, tint.opacity(lit.value.clamp(0.0, 1.0) as f32 * seen), 2.0);
            }
        }
    }

    fn paint(&self, bounds: Bounds<Pixels>, tint: Hsla, window: &mut Window, cx: &mut App) {
        let Some((_, _, drawn)) = &self.drawn else { return };
        let (areas, points) = (areas(&self.model, self.sizes), 1.0 / self.unit());
        let there = [0, 1].map(|index| self.model.kinds[index] != Kind::None);
        // Where both are now, in points.
        let now: [Area; 2] = std::array::from_fn(|index| {
            let (area, loose) = (areas[index], &self.loose[index]);
            Area {
                x: (area.x + loose[0].value) * points,
                y: (area.y + loose[1].value) * points,
                wide: area.wide * points,
                high: area.high * points,
            }
        });
        let light = self.lifts.each_ref().map(|lift| lift.value.clamp(0.0, 1.0));
        let mut boxes: Vec<(Area, f64)> = if self.model.is_pair() {
            vec![(now[0].with(now[1]), light[0].max(light[1]))]
        } else {
            (0..2).filter(|index| there[*index]).map(|index| (now[index], light[index])).collect()
        };
        let small = points.clamp(0.5, 1.0);
        for (area, _) in &mut boxes {
            let [aside, above] = AROUND.map(|around| around * small);
            *area = Area {
                x: area.x - aside,
                y: area.y - above,
                wide: area.wide + 2.0 * aside,
                high: area.high + 2.0 * above,
            };
        }
        self.paint_lines(bounds, &boxes, tint, window);
        for (area, light) in boxes {
            let (Area { wide, high, .. }, line) = (area, 1.0 + 0.5 * light);
            // It takes the tint only while it is held, which is more than being pointed at.
            let held = ((light - 0.5) * 2.0).clamp(0.0, 1.0);
            let white = Color::WHITE.with_alpha(0.45 + 0.8 * light.min(0.5) as f32);
            let seen = if self.is_whole { (2.0 * light).min(1.0) } else { 1.0 };
            if seen == 0.0 {
                continue;
            }
            let shape = |inset: f64, color: Color| {
                let layer = Layer::new();
                layer.set_frame(rect(inset, inset, wide - 2.0 * inset, high - 2.0 * inset));
                layer.set_corner_radius((RADIUS * small).min(high / 2.0) - inset);
                layer.set_corner_curve(CornerCurve::Continuous);
                layer.set_background(color);
                layer
            };
            let inside = shape(line, Color::BLACK);
            inside.set_compositing_mode(CompositingMode::DestinationOut);
            let ring = Layer::new();
            ring.set_frame(rect(0.0, 0.0, wide, high));
            ring.set_isolates(true);
            ring.add_sublayer(&shape(0.0, white.mix(shade(tint), held)));
            ring.add_sublayer(&inside);
            let plate = Layer::new();
            plate.set_frame(rect(area.x, area.y, wide, high));
            plate.set_opacity(seen);
            plate.add_sublayer(&shape(line / 2.0, Color::BLACK.with_alpha(0.3 + 0.16 * light as f32)));
            plate.add_sublayer(&ring);
            uiui::paint(&plate, bounds.origin, window.content_mask().bounds, window);
        }
        let own = [self.model.first_line(), self.model.line()];
        let edge = outline(&self.style) * self.model.scale.min(1.0) * points;
        let sides = self.model.blocks(self.sizes.map(|size| size[1])).map(|block| block.side.part());
        for index in (0..2).filter(|index| there[*index]) {
            if self.style.background > 0 {
                // As mpv does it, a bit larger than the words.
                let more = 2.0 * points;
                let corner = gpui::point(px((now[index].x - more) as f32), px((now[index].y - more) as f32));
                let [wide, high] = [now[index].wide, now[index].high].map(|side| px((side + 2.0 * more) as f32));
                let ground = Bounds::new(bounds.origin + corner, gpui::size(wide, high));
                let ink = gpui::black().opacity(self.style.background.min(100) as f32 / 100.0);
                window.paint_quad(fill(ground, ink));
            }
            for (row, [words, around]) in drawn[index].lines.iter().enumerate() {
                let left = (now[index].wide - f64::from(f32::from(words.width()))) * sides[index];
                let at = [now[index].x + left, now[index].y + row as f64 * own[index] * points];
                let at = bounds.origin + gpui::point(px(at[0] as f32), px(at[1] as f32));
                let high = px((own[index] * points) as f32);
                if edge > 0.0 {
                    for turn in 0..12 {
                        let (sin, cos) = (f64::from(turn) * std::f64::consts::TAU / 12.0).sin_cos();
                        let at = at + gpui::point(px((cos * edge) as f32), px((sin * edge) as f32));
                        around.paint(at, high, TextAlign::Left, None, window, cx).ok();
                    }
                }
                words.paint(at, high, TextAlign::Left, None, window, cx).ok();
            }
        }
    }
}

fn shade(color: Hsla) -> Color {
    let color = gpui::Rgba::from(color);
    Color { red: color.r, green: color.g, blue: color.b, alpha: color.a }
}

impl Render for Placer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let extent = self.frame.get().size;
        if self.is_whole && extent.height > px(0.0) {
            let width = HIGH * f64::from(extent.width / extent.height);
            self.model.view = View { width, picture: [0.0, 0.0, width, HIGH] };
        }
        if extent.height > px(0.0) {
            self.shape(window);
        }
        let now = cx.background_executor().now();
        let since = self.seen_at.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64().min(0.05));
        let still = cx.reduce_motion();
        self.grid.target = f64::from(self.is_dragging());
        let mut moves = false;
        let (dragged, held) = match &self.drag {
            Some(drag) => (Some(drag.what), drag.held),
            None => (None, [None, None]),
        };
        for (index, lift) in self.lifts.iter_mut().enumerate() {
            let is_held = matches!(dragged, Some(What::Both)) || dragged == Some(What::One(index));
            let is_lit = self.pointed == Some(index) || self.active == Some(index);
            lift.target = if is_held { 1.0 } else { 0.5 * f64::from(is_lit) };
        }
        for (lit, held) in self.lit.iter_mut().zip(held) {
            lit.0 = held.or(lit.0);
            lit.1.target = f64::from(held.is_some());
        }
        let loose = self.loose.iter_mut().flatten().map(|value| (value, 0.2, 0.2));
        let lifts = self.lifts.iter_mut().map(|value| (value, 0.2, 0.002));
        let lit = self.lit.iter_mut().map(|(_, value)| (value, 0.16, 0.002));
        for (value, time, near) in loose.chain(lifts).chain(lit).chain([(&mut self.grid, 0.25, 0.002)]) {
            if still {
                value.set(value.target);
            } else {
                value.advance(Spring::from_response(time, 1.0), since);
            }
            moves |= value.settle(near, near * 10.0);
        }
        self.seen_at = moves.then_some(now);
        if moves {
            window.request_animation_frame();
        }
        let tint = color(cx.global::<Theme>().tint, window, cx);
        let (view, frame, known) = (cx.entity(), self.frame.clone(), self.frame.get());
        let is_on = self.pointed.is_some() || self.drag.is_some();
        let paint = canvas(
            move |bounds, _, cx| {
                frame.set(bounds);
                if known.size != bounds.size {
                    let view = view.downgrade();
                    cx.defer(move |cx| drop(view.update(cx, |_, cx| cx.notify())));
                }
            },
            {
                let view = cx.entity();
                move |bounds, (), window, cx| {
                    let own = view.downgrade();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() {
                            let is_free = event.modifiers.alt;
                            own.update(cx, |placer, cx| placer.pull(event.position, is_free, cx)).ok();
                        }
                    });
                    let own = view.downgrade();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase.capture() && event.button == MouseButton::Left {
                            own.update(cx, |placer, cx| placer.drop_it(cx)).ok();
                        }
                    });
                    view.update(cx, |placer, cx| placer.paint(bounds, tint, window, cx));
                }
            },
        );
        div()
            .id("placer")
            .role(Role::Group)
            .aria_label(t("Position"))
            .size_full()
            .relative()
            .when(is_on, |view| view.cursor_grab())
            .on_mouse_down(MouseButton::Left, cx.listener(|placer, event, _, cx| placer.press(event, cx)))
            .child(paint.absolute().inset_0())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [[f64; 2]; 2] = [[400.0, 52.0], [300.0, 52.0]];
    const FREE: Held = [None, None];

    fn model(spots: Spots) -> Placing {
        let mut model = Placing::new(spots, 1.0, 0.0);
        model.kinds = [Kind::Plain, Kind::Plain];
        model
    }

    fn drag(model: &mut Placing, what: What, to: [f64; 2], held: Held) -> Held {
        let (spots, held) = dragged(model, SIZES, what, to, held, Some(1.0));
        model.spots = spots;
        held
    }

    #[test]
    fn lines_catch_words_and_hold_them_a_little_longer() {
        let mut model = model(Spots::default());
        // The middle of the window is at 640 and the second one 300 wide.
        let held = drag(&mut model, What::One(1), [497.0, 300.0], FREE);
        assert_eq!(held[0], Some(Line { at: 640.0, side: Side::Middle }));
        assert_eq!(areas(&model, SIZES)[1].x, 490.0);
        assert!(drag(&mut model, What::One(1), [505.0, 300.0], held)[0].is_some(), "it holds on");
        assert!(drag(&mut model, What::One(1), [505.0, 300.0], FREE)[0].is_none(), "it would not catch from there");
        assert!(drag(&mut model, What::One(1), [510.0, 300.0], held)[0].is_none());
        assert_eq!(areas(&model, SIZES)[1].x, 510.0, "between the lines everything goes");
    }

    #[test]
    fn nothing_pulls_with_alt() {
        let model = model(Spots::default());
        let (spots, held) = dragged(&model, SIZES, What::One(1), [493.0, 640.0], FREE, None);
        assert_eq!(held, FREE);
        let Second::At(spot) = spots.second else { panic!("{spots:?}") };
        assert!((spot.x * 1280.0 - 643.0).abs() < 1e-9 && !spot.hangs);
    }

    #[test]
    fn a_language_takes_its_place_above_or_below_the_other() {
        let mut model = model(Spots::default());
        // The first one is at the bottom, from 634 to 686.
        drag(&mut model, What::One(1), [490.0, 578.0], FREE);
        assert_eq!(model.spots.second, Second::Above);
        let [first, second] = areas(&model, SIZES);
        assert_eq!((second.y + 52.0, first.y), (634.0, 634.0));
        drag(&mut model, What::One(1), [490.0, 664.0], FREE);
        assert_eq!(model.spots, Spots { first: None, second: Second::Below });
        let [first, second] = areas(&model, SIZES);
        assert_eq!([first.y, second.y], [582.0, 634.0], "the first one makes room");
        drag(&mut model, What::One(1), [490.0, 200.0], FREE);
        assert!(matches!(model.spots.second, Second::At(_)));
        assert_eq!(areas(&model, SIZES)[0].y, 634.0, "and goes back");
    }

    #[test]
    fn both_go_together() {
        let mut model = model(Spots { first: None, second: Second::Below });
        let held = drag(&mut model, What::Both, [440.0, 100.0], FREE);
        assert_eq!(held[1], None);
        let [first, second] = areas(&model, SIZES);
        assert_eq!([first.y, second.y], [100.0, 152.0]);
        assert!(model.spots.first.is_some_and(|spot| spot.hangs));
    }

    #[test]
    fn the_first_one_can_go_to_the_second() {
        let mut model = model(Spots::default());
        // The second one is at the top, from 34 to 86.
        drag(&mut model, What::One(0), [440.0, 90.0], FREE);
        assert_eq!(model.spots.second, Second::Above);
        assert_eq!(areas(&model, SIZES).map(|area| area.y), [86.0, 34.0]);
    }

    #[test]
    fn styled_words_only_go_up_and_down() {
        let mut model = model(Spots::default());
        model.kinds = [Kind::Styled, Kind::None];
        drag(&mut model, What::One(0), [20.0, 300.0], FREE);
        assert_eq!(areas(&model, SIZES)[0].x, 440.0);
    }

    #[test]
    fn bars_have_room_for_words() {
        let mut model = model(Spots::default());
        model.kinds[1] = Kind::None;
        model.view.picture = [0.0, 92.0, 1280.0, 536.0];
        let held = drag(&mut model, What::One(0), [440.0, 652.0], FREE);
        assert_eq!(held[1], Some(Line { at: 674.0, side: Side::Middle }));
        assert_eq!(areas(&model, SIZES)[0].y, 648.0);
        assert!(model.spots.first.is_some_and(|spot| spot.y > 1.0));
    }
}
