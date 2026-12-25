//! The colors of an element glide when the mouse comes to it, leaves it, or presses it.

use crate::{App, Fill, Hsla, Rgba, Style, Window};
use std::time::Instant;

/// How long an answer to the mouse takes, and how long it takes to go away, in seconds.
const COMES: f32 = 0.1;
const GOES: f32 = 0.18;

/// What the mouse does with an element.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Touched {
    pub is_over: bool,
    pub is_over_group: bool,
    pub is_down: bool,
}

impl Touched {
    fn strength(self) -> usize {
        [self.is_over, self.is_over_group, self.is_down]
            .into_iter()
            .filter(|is| *is)
            .count()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Colors {
    ground: Option<Hsla>,
    line: Option<Hsla>,
    text: Option<Hsla>,
    opacity: f32,
}

impl Colors {
    fn give(self, style: &mut Style) {
        style.background = self.ground.map(|ground| Fill::Color(ground.into()));
        style.border_color = self.line;
        style.text.color = self.text;
        if self.opacity != style.opacity.unwrap_or(1.0) {
            style.opacity = Some(self.opacity);
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Fade {
    touched: Touched,
    from: Option<Colors>,
    to: Option<Colors>,
    seen: Option<Colors>,
    since: Option<Instant>,
    lasts: f32,
}

fn mix(from: Hsla, to: Hsla, part: f32) -> Hsla {
    // The way there and back would change the last digit.
    if from == to {
        return to;
    }
    let (from, to) = (Rgba::from(from), Rgba::from(to));
    let a = from.a + (to.a - from.a) * part;
    if a <= 0.0 {
        return Rgba { a: 0.0, ..to }.into();
    }
    let mix = |x: f32, y: f32| (x * from.a * (1.0 - part) + y * to.a * part) / a;
    Rgba {
        r: mix(from.r, to.r),
        g: mix(from.g, to.g),
        b: mix(from.b, to.b),
        a,
    }
    .into()
}

/// Nothing is the other color, as clear as glass.
fn between(from: Option<Hsla>, to: Option<Hsla>, part: f32) -> Option<Hsla> {
    let clear = |color: Option<Hsla>| color.map(|color| Hsla { a: 0.0, ..color });
    let (first, last) = (from.or(clear(to))?, to.or(clear(from))?);
    Some(mix(first, last, part))
}

impl Fade {
    /// Gives `style` the colors it has now. An element that `follows` also fades when it is given others.
    pub(super) fn apply(
        &mut self,
        style: &mut Style,
        touched: Touched,
        follows: bool,
        window: &Window,
        cx: &App,
    ) {
        let ground = style.background.as_ref().and_then(Fill::color);
        if ground.is_some_and(|ground| ground.as_solid().is_none()) {
            return *self = Self::default();
        }
        let to = Colors {
            ground: ground.and_then(|ground| ground.as_solid()),
            line: style.border_color,
            text: style.text.color,
            opacity: style.opacity.unwrap_or(1.0),
        };
        let inherited = window.text_style().color;
        let now = cx.background_executor().now();
        let Some(seen) = self.go(to, touched, follows, inherited, now) else {
            return;
        };
        window.request_animation_frame();
        seen.give(style);
    }

    pub(super) fn is_touched(&self, touched: Touched) -> bool {
        self.seen.is_none() || self.touched == touched
    }

    /// Gives `style` the colors that were painted last.
    pub(super) fn stay(&self, style: &mut Style) {
        if let Some(seen) = self.seen {
            seen.give(style);
        }
    }

    /// Returns what is seen now, if that is not what it goes to.
    fn go(
        &mut self,
        to: Colors,
        touched: Touched,
        follows: bool,
        inherited: Hsla,
        now: Instant,
    ) -> Option<Colors> {
        let turns = touched != self.touched || follows && self.to != Some(to);
        if turns && self.to.is_some() {
            self.lasts = if touched.strength() < self.touched.strength() {
                GOES
            } else {
                COMES
            };
            (self.from, self.since) = (self.seen, Some(now));
        }
        (self.touched, self.to) = (touched, Some(to));
        let part = self.since.map_or(1.0, |since| {
            now.saturating_duration_since(since).as_secs_f32() / self.lasts
        });
        let from = self.from.filter(|from| part < 1.0 && *from != to);
        let Some(from) = from else {
            (self.from, self.since, self.seen) = (None, None, Some(to));
            return None;
        };
        let part = 1.0 - (1.0 - part).powi(2);
        let text = match (from.text, to.text) {
            (None, None) => None,
            (from, to) => Some(mix(
                from.unwrap_or(inherited),
                to.unwrap_or(inherited),
                part,
            )),
        };
        let seen = Colors {
            ground: between(from.ground, to.ground, part),
            line: between(from.line, to.line, part),
            text,
            opacity: from.opacity + (to.opacity - from.opacity) * part,
        };
        self.seen = Some(seen);
        Some(seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn ground(lightness: f32, alpha: f32) -> Colors {
        Colors {
            ground: Some(Hsla {
                h: 0.0,
                s: 0.0,
                l: lightness,
                a: alpha,
            }),
            line: None,
            text: None,
            opacity: 1.0,
        }
    }

    #[test]
    fn a_color_glides_and_turns_around_on_its_way() {
        let (rest, lit) = (ground(0.2, 1.0), ground(0.8, 1.0));
        let over = Touched {
            is_over: true,
            ..Touched::default()
        };
        let (mut fade, mut now) = (Fade::default(), Instant::now());
        assert_eq!(
            fade.go(rest, Touched::default(), false, Hsla::default(), now),
            None
        );
        let mut last = 0.2;
        for _ in 0..5 {
            let seen = fade.go(lit, over, false, Hsla::default(), now).unwrap();
            let light = seen.ground.unwrap().l;
            assert!(light >= last - 1e-4 && light < 0.8, "{light}");
            last = light;
            now += Duration::from_millis(10);
        }
        let back = fade
            .go(rest, Touched::default(), false, Hsla::default(), now)
            .unwrap();
        assert!((back.ground.unwrap().l - last).abs() < 0.01, "it jumped");
        now += Duration::from_millis(200);
        assert_eq!(
            fade.go(rest, Touched::default(), false, Hsla::default(), now),
            None
        );
    }

    #[test]
    fn another_color_is_there_at_once_unless_it_follows() {
        let (red, blue) = (ground(0.2, 1.0), ground(0.8, 1.0));
        let now = Instant::now();
        let mut fade = Fade::default();
        fade.go(red, Touched::default(), false, Hsla::default(), now);
        assert_eq!(
            fade.go(blue, Touched::default(), false, Hsla::default(), now),
            None
        );
        assert!(
            fade.go(red, Touched::default(), true, Hsla::default(), now)
                .is_some()
        );
    }
}
