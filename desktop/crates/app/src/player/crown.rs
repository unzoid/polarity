//! The way back at the upper left, with the name of what plays beside it. Both are one button, so that nothing has to be
//! darkened for the name to be read.

use super::{BACK, EDGE};
use crate::design::paragraph;
use gpui::{IntoElement, SharedString, Styled as _, Window, div, prelude::*, px};
use uiui::animation::Animated;
use uiui::color::Color;
use uiui::flow::moves;
use uiui::geometry::{Rect, rect};
use uiui::letters::morph;
use uiui::text::TextStyle;

const TITLE: TextStyle = TextStyle::SUBHEADLINE.weight(gpui::FontWeight::SEMIBOLD);
const LINE: TextStyle = TextStyle::SUBHEADLINE;
/// Where the name begins, and what is after it.
const BEFORE: f64 = 33.0;
const AFTER: f64 = 16.0;
const BETWEEN: f64 = 9.0;
/// The name of a film keeps at least this part when the one of its episode is long as well.
const LEAST: f64 = 0.55;

/// What is said, cut to the room there is.
struct Named {
    of: (SharedString, Option<SharedString>),
    room: f64,
    scale: f32,
    title: SharedString,
    line: Option<SharedString>,
    wide: f64,
}

#[derive(Default)]
pub struct Crown {
    named: Option<Named>,
    wide: Animated,
    lit: Animated,
}

fn wide(text: &SharedString, style: TextStyle, window: &Window) -> f64 {
    paragraph(text, style, 1e4, 1, window).width().ceil()
}

/// As much of the beginning of a text as fits.
fn cut(text: &SharedString, fits: impl Fn(&SharedString) -> bool) -> SharedString {
    if fits(text) {
        return text.clone();
    }
    let letters: Vec<_> = text.chars().collect();
    let first = |count: usize| -> SharedString {
        format!("{}…", letters[..count].iter().collect::<String>().trim_end_matches([' ', ',', ':', '·', '-'])).into()
    };
    let counts: Vec<_> = (0..letters.len()).collect();
    first(counts.partition_point(|count| fits(&first(*count))).saturating_sub(1))
}

impl Crown {
    /// Has it say what plays, or only show the way back. `room` is how wide it may get.
    pub fn show(&mut self, names: Option<&(SharedString, Option<SharedString>)>, room: f64, window: &Window) {
        let Some(names) = names else {
            self.wide.target = BACK.into();
            return;
        };
        let scale = window.scale_factor();
        let is_known = |named: &Named| (&named.of, named.room, named.scale) == (names, room, scale);
        if !self.named.as_ref().is_some_and(is_known) {
            let space = (room - BEFORE - AFTER).max(0.0);
            let [own, other] = [wide(&names.0, TITLE, window), names.1.as_ref().map_or(0.0, |l| wide(l, LINE, window))];
            let gap = if names.1.is_some() { BETWEEN } else { 0.0 };
            let within = |style: TextStyle, room: f64| move |text: &SharedString| wide(text, style, window) <= room;
            let title = cut(&names.0, within(TITLE, (space - other - gap).max(space * LEAST).min(own.max(1.0))));
            let own = wide(&title, TITLE, window);
            let line = names.1.as_ref().map(|line| cut(line, within(LINE, space - own - gap)));
            let other = line.as_ref().map_or(0.0, |line| wide(line, LINE, window));
            let wide = BEFORE + own + gap + other + AFTER;
            self.named = Some(Named { of: names.clone(), room, scale, title, line, wide });
        }
        self.wide.target = self.named.as_ref().map_or(BACK.into(), |named| named.wide);
    }

    pub fn advance(&mut self, is_lit: bool, since: f64, is_still: bool) -> bool {
        self.lit.target = f64::from(u8::from(is_lit));
        if self.wide.value <= 0.0 {
            self.wide.set(BACK.into());
        }
        let mut goes_on = false;
        for (value, spring, near) in
            [(&mut self.wide, moves(), 0.1), (&mut self.lit, uiui::animation::Spring::from_response(0.16, 1.0), 0.002)]
        {
            if is_still {
                value.set(value.target);
            }
            value.advance(spring, since);
            goes_on |= value.settle(near, 10.0 * near);
        }
        goes_on
    }

    pub fn frame(&self, left: f64) -> Rect {
        rect(left, EDGE.into(), self.wide.value.max(BACK.into()), BACK.into())
    }

    /// The light on the glass while the mouse is there.
    pub fn light(&self) -> Color {
        Color::WHITE.with_alpha((0.12 * self.lit.value.clamp(0.0, 1.0)) as f32)
    }

    /// The name in this colour, as far as there is glass below it.
    pub fn words(&self, left: f64, seen: f64, ink: Color) -> Option<impl IntoElement + use<>> {
        let named = self.named.as_ref()?;
        let there = ((self.wide.value - f64::from(BACK)) / (named.wide - f64::from(BACK)).max(1.0)).clamp(0.0, 1.0);
        let seen = seen * ((there - 0.3) / 0.7).max(0.0);
        (seen > 0.0).then(|| {
            div()
                .absolute()
                .left(px((left + BEFORE) as f32))
                .top(px(EDGE))
                .h(px(BACK))
                .w(px((self.wide.value - BEFORE).max(0.0) as f32))
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(BETWEEN as f32))
                .opacity(seen as f32)
                .child(morph("name", named.title.clone()).style(TITLE).color(ink))
                .children(named.line.clone().map(|line| morph("line", line).style(LINE).color(ink.with_alpha(0.7))))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_ends_where_the_room_does() {
        let cut = |text: &'static str, letters: usize| cut(&text.into(), |text| text.chars().count() <= letters);
        assert_eq!(cut("Dune", 4), "Dune");
        assert_eq!(cut("The Lake House Murders", 10), "The Lake…", "not after a space");
        assert_eq!(cut("Dune: Part Two", 6), "Dune…", "nor after a sign");
        assert_eq!(cut("Dune", 0), "…");
    }
}
