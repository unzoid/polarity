//! One line of text that turns into another. Letters that both have stay and slide to their new
//! place, the others fade, and digits roll.

use crate::animation::{Animated, ease};
use crate::flow::{COMES, GOES, moves};
use crate::text::{Paragraph, TextStyle, fine_text_layer};
use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels,
    SharedString, Style, Window, px, size,
};
use std::time::Instant;
use uiui_render::color::Color;
use uiui_render::geometry::{Affine, point, rect};
use uiui_render::layer::{Glyph, Layer};
use uiui_render::paint;

/// How far a digit rolls, in parts of its size.
const ROLL: f64 = 0.7;
/// How much of the shorter line has to be in the other one as well. With less it is another sentence, and the letters
/// that happen to be in both would only pull the rest aside.
const IN_COMMON: f64 = 0.2;
/// How much closer to the letters that stay a new one begins, and by how many points at most.
const SQUEEZE: f64 = 0.3;
const SQUEEZED: f64 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Letter {
    /// Where it rests, seen from the beginning of the line.
    glyph: Glyph,
    sign: char,
    x: Animated,
    y: Animated,
    /// How much of it is seen, from 0 to 1.
    here: f64,
}

/// The letters of a line on their way.
#[derive(Clone, Debug, Default)]
pub struct Letters {
    text: SharedString,
    width: f64,
    /// What stays where it is when the line gets longer: 0 its beginning, 1 its end.
    held: f64,
    now: Vec<Letter>,
    gone: Vec<Letter>,
}

/// What becomes of the letters of a line in the next one.
#[derive(Debug, Default, PartialEq)]
struct Match {
    /// For each new letter the old one that it is.
    stays: Vec<Option<usize>>,
    /// Old and new letters that are part of a number, and roll.
    rolls: [Vec<usize>; 2],
}

type Token = std::ops::Range<usize>;

fn is_number(part: &[char]) -> bool {
    part[0].is_ascii_digit()
}

/// Words, numbers with what divides them, gaps, and single signs.
fn tokens(line: &[char]) -> Vec<Token> {
    let mut tokens: Vec<Token> = Vec::new();
    for (index, sign) in line.iter().enumerate() {
        let goes_on = tokens.last().is_some_and(|last| match line[last.start] {
            first if first.is_ascii_digit() => sign.is_ascii_digit() || matches!(sign, '.' | ',' | ':'),
            first if first.is_whitespace() => sign.is_whitespace(),
            first if first.is_alphabetic() => sign.is_alphabetic() || matches!(sign, '’' | '\''),
            _ => false,
        });
        match tokens.last_mut() {
            Some(last) if goes_on => last.end = index + 1,
            _ => tokens.push(index..index + 1),
        }
    }
    tokens
}

/// How many letters two words begin and end with together. One by chance does not count.
fn shared(old: &[char], new: &[char]) -> [usize; 2] {
    let least = old.len().min(new.len());
    let first = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let last = old[first..].iter().rev().zip(new[first..].iter().rev()).take_while(|(a, b)| a == b).count();
    [first, last].map(|count| if count >= 2 || count == least { count } else { 0 })
}

/// How well two tokens go together. Gaps count little.
fn likeness(old: &[char], new: &[char]) -> usize {
    match (old[0], new[0]) {
        (a, b) if a.is_whitespace() || b.is_whitespace() => usize::from(a.is_whitespace() && b.is_whitespace()),
        _ if is_number(old) && is_number(new) => 10,
        _ if is_number(old) || is_number(new) => 0,
        _ => 10 * shared(old, new).iter().sum::<usize>(),
    }
}

/// Pairs the words of both lines so that as many letters as possible stay, in their order.
fn compare(old: &[char], new: &[char]) -> Match {
    let [was, is] = [tokens(old), tokens(new)];
    let like = |a: usize, b: usize| likeness(&old[was[a].clone()], &new[is[b].clone()]);
    let cols = is.len() + 1;
    let mut best = vec![0usize; (was.len() + 1) * cols];
    for a in (0..was.len()).rev() {
        for b in (0..is.len()).rev() {
            let both = match like(a, b) {
                0 => 0,
                like => like + best[(a + 1) * cols + (b + 1)],
            };
            best[a * cols + b] = both.max(best[(a + 1) * cols + b]).max(best[a * cols + (b + 1)]);
        }
    }
    let mut result = Match { stays: vec![None; new.len()], ..Match::default() };
    let (mut a, mut b) = (0, 0);
    while a < was.len() && b < is.len() {
        let like = like(a, b);
        if like > 0 && best[a * cols + b] == like + best[(a + 1) * cols + (b + 1)] {
            pair(old, new, was[a].clone(), is[b].clone(), &mut result);
            (a, b) = (a + 1, b + 1);
        } else if best[(a + 1) * cols + b] >= best[a * cols + (b + 1)] {
            a += 1;
        } else {
            b += 1;
        }
    }
    let count = |line: &[char]| line.iter().filter(|sign| sign.is_alphanumeric()).count();
    let stays = new.iter().zip(&result.stays).filter(|(sign, stays)| stays.is_some() && sign.is_alphanumeric()).count();
    let in_common = stays + result.rolls[0].len().min(result.rolls[1].len());
    if (in_common as f64) < IN_COMMON * count(old).min(count(new)) as f64 {
        return Match { stays: vec![None; new.len()], ..Match::default() };
    }
    result
}

fn pair(old: &[char], new: &[char], was: Token, is: Token, result: &mut Match) {
    let (before, after) = (&old[was.clone()], &new[is.clone()]);
    if is_number(before) {
        // Ones stand below ones.
        for (a, b) in was.clone().rev().zip(is.clone().rev()) {
            if old[a] == new[b] {
                result.stays[b] = Some(a);
            }
        }
        result.rolls[0].extend(was.filter(|index| !result.stays.contains(&Some(*index))));
        result.rolls[1].extend(is.filter(|index| result.stays[*index].is_none()));
        return;
    }
    let [first, last] = shared(before, after);
    for index in 0..first {
        result.stays[is.start + index] = Some(was.start + index);
    }
    for index in 1..=last {
        result.stays[is.end - index] = Some(was.end - index);
    }
}

fn number(line: &[char]) -> Option<u64> {
    line.iter().filter(|sign| sign.is_ascii_digit()).collect::<String>().parse().ok()
}

impl Letters {
    /// Turns into `line`, which is `text`, or is that at once without `moves`.
    pub fn show(&mut self, text: &SharedString, line: &Paragraph, moves: bool) {
        let glyphs = line.first_glyphs();
        let signs = line.signs();
        // By how much the line begins further to the left than before.
        let sooner = self.held * (line.width() - self.width);
        self.width = line.width();
        let rest = |glyph: &Glyph, sign: char| Letter {
            glyph: *glyph,
            sign,
            x: Animated::default(),
            y: Animated::default(),
            here: 1.0,
        };
        if !moves || self.now.is_empty() || self.text == *text {
            // Another size or weight of the same.
            if self.text != *text || self.now.len() != glyphs.len() {
                self.now = glyphs.iter().zip(signs).map(|(glyph, sign)| rest(glyph, *sign)).collect();
                self.gone.clear();
            } else {
                for (letter, glyph) in self.now.iter_mut().zip(glyphs) {
                    letter.glyph = *glyph;
                }
            }
            self.text = text.clone();
            return;
        }
        let new: Vec<_> = glyphs.iter().zip(signs).map(|(glyph, sign)| rest(glyph, *sign)).collect();
        self.text = text.clone();
        let old = std::mem::replace(&mut self.now, new);
        let signs = |line: &[Letter]| line.iter().map(|letter| letter.sign).collect::<Vec<_>>();
        let [before, after] = [signs(&old), signs(&self.now)];
        let found = compare(&before, &after);
        // By how much the letter that stays nearest to a place moves to get there.
        let ways: Vec<_> = found.stays.iter().enumerate().filter_map(|(new, old)| old.map(|old| (old, new))).collect();
        let way = |(a, b): (usize, usize)| old[a].glyph.origin.x + old[a].x.value + sooner - self.now[b].glyph.origin.x;
        let near =
            |at: usize, of: fn(&(usize, usize)) -> usize| ways.iter().copied().min_by_key(|pair| of(pair).abs_diff(at));
        let mut placed: Vec<(f64, f64, f64)> = Vec::new();
        let up = if number(&before) > number(&after) { -1.0 } else { 1.0 };
        for (index, stays) in found.stays.iter().enumerate() {
            let own = &self.now[index];
            placed.push(match stays {
                Some(at) => (way((*at, index)), 0.0, 0.0),
                None if found.rolls[1].contains(&index) => {
                    (near(index, |pair| pair.1).map_or(0.0, way), up * ROLL * own.glyph.size, 0.0)
                }
                None => match near(index, |pair| pair.1) {
                    Some(pair) => {
                        let apart = own.glyph.origin.x - self.now[pair.1].glyph.origin.x;
                        (way(pair) - (apart * SQUEEZE).clamp(-SQUEEZED, SQUEEZED), 0.0, 0.0)
                    }
                    None => (0.0, 0.0, 0.0),
                },
            });
        }
        let leaves: Vec<_> = (0..old.len())
            .filter(|index| !found.stays.contains(&Some(*index)))
            .map(|index| {
                let mut letter = old[index];
                letter.x.value += sooner;
                letter.x.target = letter.x.value - near(index, |pair| pair.0).map_or(0.0, way);
                if found.rolls[0].contains(&index) {
                    letter.y.target = -up * ROLL * letter.glyph.size;
                }
                letter
            })
            .collect();
        for ((letter, (x, y, here)), stays) in self.now.iter_mut().zip(placed).zip(&found.stays) {
            let velocity = stays.map_or([0.0; 2], |at| [old[at].x.velocity, old[at].y.velocity]);
            letter.x = Animated { value: x, velocity: velocity[0], target: 0.0 };
            letter.y = Animated { value: stays.map_or(y, |at| old[at].y.value), velocity: velocity[1], target: 0.0 };
            letter.here = stays.map_or(here, |at| old[at].here);
        }
        for letter in &mut self.gone {
            (letter.x.value, letter.x.target) = (letter.x.value + sooner, letter.x.target + sooner);
        }
        self.gone.extend(leaves);
    }

    /// Goes on by `time`. Returns whether anything moves.
    pub fn advance(&mut self, time: f64) -> bool {
        let spring = moves();
        let mut is_on_its_way = false;
        for letter in self.now.iter_mut().chain(&mut self.gone) {
            for way in [&mut letter.x, &mut letter.y] {
                way.advance(spring, time);
                is_on_its_way |= way.settle(0.03, 1.0);
            }
        }
        for letter in &mut self.now {
            letter.here = (letter.here + time / COMES).min(1.0);
            is_on_its_way |= letter.here < 1.0;
        }
        for letter in &mut self.gone {
            letter.here -= time / GOES;
        }
        self.gone.retain(|letter| letter.here > 0.0);
        is_on_its_way || !self.gone.is_empty()
    }

    /// The line begins `by` further to the left than before. The letters stay where they are for now.
    pub(crate) fn nudge(&mut self, by: f64) {
        self.now.iter_mut().for_each(|letter| letter.x.value += by);
        for letter in &mut self.gone {
            (letter.x.value, letter.x.target) = (letter.x.value + by, letter.x.target + by);
        }
    }

    pub fn moves(&self) -> bool {
        let rests =
            |letter: &Letter| letter.here >= 1.0 && letter.x == Animated::default() && letter.y == Animated::default();
        !self.gone.is_empty() || !self.now.iter().all(rests)
    }

    /// Puts the letters on `layer`, whose bounds hold them, with the line beginning at `x`.
    pub fn draw(&self, layer: &Layer, x: f64, baseline: f64, color: Color) {
        let mut rest = Vec::new();
        let mut parts: Vec<(Letter, Vec<Glyph>)> = Vec::new();
        for letter in self.gone.iter().chain(&self.now) {
            let mut glyph = letter.glyph;
            glyph.origin = glyph.origin + point(x, baseline);
            if letter.here >= 1.0 && letter.x.value == 0.0 && letter.y.value == 0.0 {
                rest.push(glyph);
                continue;
            }
            // Those that go together are one piece.
            match parts.last_mut() {
                Some((own, glyphs))
                    if (own.x.value, own.y.value, own.here) == (letter.x.value, letter.y.value, letter.here) =>
                {
                    glyphs.push(glyph)
                }
                _ => parts.push((*letter, vec![glyph])),
            }
        }
        let bounds = layer.bounds();
        let add = |glyphs: Vec<Glyph>| {
            let text = fine_text_layer(glyphs, color);
            text.set_bounds(bounds);
            text.set_position(bounds.center());
            layer.add_sublayer(&text);
            text
        };
        if !rest.is_empty() {
            add(rest);
        }
        for (letter, glyphs) in parts {
            let part = add(glyphs);
            // Text that is only moved would go from pixel to pixel.
            part.set_transform(
                Affine::translation(letter.x.value, letter.y.value).after(Affine::scale(0.99999, 0.99999)),
            );
            part.set_opacity(ease(letter.here.clamp(0.0, 1.0)));
        }
    }
}

/// A line of text in the font of the app, for a view that paints it by itself.
#[derive(Clone, Debug, Default)]
pub struct Line {
    letters: Letters,
    baseline: f64,
}

impl Line {
    /// For one at the right of what it is in: its end stays where it is.
    pub fn ends() -> Self {
        Self { letters: Letters { held: 1.0, ..Letters::default() }, baseline: 0.0 }
    }

    /// Says `text` from now on. It turns into that with `moves`, and is it at once without.
    pub fn say(&mut self, text: &SharedString, style: TextStyle, moves: bool, window: &Window) {
        let line = Paragraph::line_with_signs(text, style, window);
        self.baseline = line.baseline_in_line();
        self.letters.show(text, &line, moves);
    }

    /// Goes on by `time`. Returns whether anything moves.
    pub fn advance(&mut self, time: f64) -> bool {
        self.letters.advance(time)
    }

    pub fn moves(&self) -> bool {
        self.letters.moves()
    }

    /// The line with its top at `y`, which begins at `x`, or ends there if that is what stays.
    pub fn draw(&self, layer: &Layer, x: f64, y: f64, color: Color, window: &Window) {
        let scale = f64::from(window.scale_factor());
        let baseline = ((y + self.baseline) * scale).round() / scale;
        self.letters.draw(layer, x - self.letters.held * self.letters.width, baseline, color);
    }
}

/// A line of text in the style of what is around it, that morphs when it says something else.
pub struct Morph {
    id: ElementId,
    text: SharedString,
    style: Option<TextStyle>,
    color: Option<Color>,
    held: f64,
}

pub fn morph(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Morph {
    Morph { id: id.into(), text: text.into(), style: None, color: None, held: 0.0 }
}

impl Morph {
    pub fn style(mut self, style: TextStyle) -> Self {
        self.style = Some(style);
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// For one at the right of what it is in: its end stays where it is.
    pub fn ends(mut self) -> Self {
        self.held = 1.0;
        self
    }

    /// For one in the middle of what it is in.
    pub fn centered(mut self) -> Self {
        self.held = 0.5;
        self
    }

    /// The part of the way from left to right that stays where it is.
    fn anchor(&self, window: &Window) -> f64 {
        if window.is_right_to_left() { 1.0 - self.held } else { self.held }
    }
}

#[derive(Default)]
struct Held {
    letters: Letters,
    width: Animated,
    /// The width is on its way, and the layout follows it.
    is_wide: bool,
    last: Option<Instant>,
    natural: Option<(SharedString, TextStyle, gpui::Font, u64, Paragraph)>,
    wrapped: Option<(SharedString, TextStyle, gpui::Font, u64, u64, Paragraph)>,
    line_rev: u64,
    active_wrapped: bool,
    active_rev: u64,
    shown_rev: Option<u64>,
    rest_layer: Option<((u64, Color, u64, u64, u64, u64), Layer)>,
}

impl Held {
    fn active_line(&self) -> Option<&Paragraph> {
        if self.active_wrapped {
            self.wrapped.as_ref().map(|(_, _, _, _, _, line)| line)
        } else {
            self.natural.as_ref().map(|(_, _, _, _, line)| line)
        }
    }
}

impl Element for Morph {
    type RequestLayoutState = (TextStyle, Color, gpui::Font, f64);
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, (TextStyle, Color, gpui::Font, f64)) {
        let around = window.text_style();
        let font = around.font();
        let points = around.font_size.to_pixels(window.rem_size());
        let style = self.style.unwrap_or_else(|| TextStyle {
            size: f32::from(points).into(),
            line_height: f32::from(around.line_height_in_pixels(window.rem_size())).into(),
            weight: around.font_weight,
            tracking: 0.0,
            is_tabular: around.font_features == crate::text::tabular(),
        });
        let color = self.color.unwrap_or_else(|| {
            let color = gpui::Rgba::from(around.color);
            uiui_render::color::rgba(color.r, color.g, color.b, color.a)
        });
        let is_still = cx.reduce_motion();
        let text = &self.text;
        let (natural, width) = window.with_element_state_mut::<Held, _>(id.expect("it has an id"), |held, window| {
            let held = held.get_or_insert_default();
            let hit = held.natural.as_ref().is_some_and(|(t, s, f, _, _)| t == text && *s == style && *f == font);
            if !hit {
                let line = Paragraph::new_with_signs(text, style, 1e6, 1, window);
                held.line_rev = held.line_rev.wrapping_add(1);
                held.natural = Some((text.clone(), style, font.clone(), held.line_rev, line));
            }
            let (_, _, _, nat_rev, nat_line) = held.natural.as_ref().expect("set above");
            held.active_wrapped = false;
            held.active_rev = *nat_rev;
            let natural = nat_line.width().ceil();
            if held.letters.now.is_empty() || is_still {
                held.width.set(natural);
            } else if held.width.target != natural {
                (held.width.target, held.is_wide) = (natural, true);
            }
            (natural, held.width.value)
        });
        let wanted = size(px(width as f32), px(style.line_height as f32));
        let mut own = Style::default();
        own.min_size.width = px(0.0).into();
        let layout = window.request_measured_layout(own, move |known, available, _, _| {
            let room = match available.width {
                AvailableSpace::Definite(room) => room,
                AvailableSpace::MinContent | AvailableSpace::MaxContent => wanted.width,
            };
            size(known.width.unwrap_or(wanted.width.min(room)), known.height.unwrap_or(wanted.height))
        });
        (layout, (style, color, font, natural))
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (style, _, font, natural): &mut (TextStyle, Color, gpui::Font, f64),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (now, is_still) = (cx.background_executor().now(), cx.reduce_motion());
        let room = f64::from(f32::from(bounds.size.width));
        let text = &self.text;
        let anchor = self.anchor(window);
        window.with_element_state_mut::<Held, _>(id.expect("it has an id"), |held, window| {
            let held = held.as_mut().expect("it was laid out");
            let needs_wrap = !held.is_wide && *natural > room + 1.0;
            if needs_wrap {
                let room_bits = room.to_bits();
                let hit = held
                    .wrapped
                    .as_ref()
                    .is_some_and(|(t, s, f, r, _, _)| t == text && *s == *style && *f == *font && *r == room_bits);
                if !hit {
                    let line = Paragraph::new_with_signs(text, *style, room, 1, window);
                    held.line_rev = held.line_rev.wrapping_add(1);
                    held.wrapped = Some((text.clone(), *style, font.clone(), room_bits, held.line_rev, line));
                }
                let wrap_rev = held.wrapped.as_ref().expect("set above").4;
                held.active_wrapped = true;
                held.active_rev = wrap_rev;
            }
            if held.letters.held != anchor || held.shown_rev != Some(held.active_rev) {
                held.letters.held = anchor;
                let line = if held.active_wrapped {
                    &held.wrapped.as_ref().expect("set above").5
                } else {
                    &held.natural.as_ref().expect("set above").4
                };
                held.letters.show(text, line, !is_still);
                held.shown_rev = Some(held.active_rev);
            }
            let time = held.last.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64().min(0.05));
            let mut goes_on = held.letters.advance(time);
            held.width.advance(moves(), time);
            held.is_wide &= held.width.settle(0.3, 20.0);
            goes_on |= held.is_wide;
            held.last = goes_on.then_some(now);
            if goes_on {
                window.request_animation_frame();
            }
        });
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (_, color, _, _): &mut (TextStyle, Color, gpui::Font, f64),
        (): &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        let scale = f64::from(window.scale_factor());
        let width: f64 = f32::from(bounds.size.width).into();
        let height: f64 = f32::from(bounds.size.height).into();
        let anchor = self.anchor(window);
        let layer = window.with_element_state_mut::<Held, _>(id.expect("it has an id"), |held, _| {
            let held = held.as_mut().expect("it was laid out");
            let line = held.active_line().expect("it was laid out");
            let baseline = (line.baseline_in_line() * scale).round() / scale;
            let start = anchor * (width - line.width());
            if !held.letters.moves() {
                let key =
                    (held.active_rev, *color, start.to_bits(), baseline.to_bits(), width.to_bits(), height.to_bits());
                if let Some((cached_key, cached_layer)) = &held.rest_layer
                    && *cached_key == key
                {
                    return cached_layer.clone();
                }
                let layer = Layer::new();
                layer.set_bounds(rect(0.0, 0.0, width, height));
                layer.set_position(layer.bounds().center());
                held.letters.draw(&layer, start, baseline, *color);
                held.rest_layer = Some((key, layer.clone()));
                return layer;
            }
            held.rest_layer = None;
            let layer = Layer::new();
            layer.set_bounds(rect(0.0, 0.0, width, height));
            layer.set_position(layer.bounds().center());
            held.letters.draw(&layer, start, baseline, *color);
            layer
        });
        paint(&layer, bounds.origin, window.content_mask().bounds, window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stays(old: &str, new: &str) -> String {
        let [old, new] = [old, new].map(|text| text.chars().collect::<Vec<_>>());
        let found = compare(&old, &new);
        for (index, from) in found.stays.iter().enumerate().filter_map(|(index, from)| from.map(|from| (index, from))) {
            assert_eq!(old[from], new[index], "a letter only becomes itself");
        }
        assert!(
            found.stays.iter().flatten().collect::<Vec<_>>().windows(2).all(|pair| pair[0] < pair[1]),
            "none passes another"
        );
        new.iter().zip(&found.stays).map(|(sign, stays)| if stays.is_some() { *sign } else { '_' }).collect()
    }

    #[test]
    fn letters_that_both_have_stay() {
        assert_eq!(stays("Continue", "Confirm"), "Con____");
        assert_eq!(stays("Add Wallet", "Add 2 Wallets"), "Add __Wallet_");
        assert_eq!(stays("Add 2 Wallets", "Import 2 Wallets"), "______ 2 Wallets");
        assert_eq!(stays("Set Up", "Cancel"), "______", "one letter by chance is not enough");
        assert_eq!(stays("Remove", "Remove"), "Remove");
        assert_eq!(stays("Enter does the same. Press another key.", "J was “Skip”."), "_____________", "only signs");
        assert_eq!(stays("Nothing is in the list yet", "Every one of the others"), "_".repeat(23));
        assert_eq!(stays("", "New"), "___");
    }

    #[test]
    fn numbers_are_compared_from_their_end() {
        assert_eq!(stays("Resend in 30s", "Resend in 29s"), "Resend in __s");
        assert_eq!(stays("1:59", "1:58"), "1:5_");
        assert_eq!(stays("999", "1,000"), "_____");
        assert_eq!(stays("1,240", "1,310"), "1,__0");
        assert_eq!(stays("12 titles", "112 titles"), "_12 titles");
        let [old, new] = ["19", "20"].map(|text| text.chars().collect::<Vec<_>>());
        assert_eq!(compare(&old, &new).rolls, [vec![0, 1], vec![0, 1]]);
    }
}
