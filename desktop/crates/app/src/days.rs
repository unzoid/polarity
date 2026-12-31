//! A year of watching as a picture of its days, a column for each week.

use crate::design::{TITLE, color, heading, plate};
use crate::form::small;
use crate::quiet::chip;
use gpui::{
    Bounds, Context, EventEmitter, FontWeight, MouseMoveEvent, Pixels, Point, Role, SharedString, Window, canvas, div,
    fill, point, prelude::*, px, size,
};
use polarity_backend::calendar::Day;
use polarity_backend::library::name_of;
use polarity_backend::say;
use polarity_backend::words::{self, t};
use polarity_backend::year::{WEEKS, Year};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;
use uiui::Theme;
use uiui::animation::{Animated, Spring};
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::letters::morph;

const INSET: f32 = 20.0;
const RADIUS: f64 = 20.0;
/// From one day to the next, and what of that is between them.
const STEP: [f32; 2] = [15.0, 21.0];
const BETWEEN: f32 = 3.0;
/// How wide the ring around a day is.
const RING: f32 = 1.5;
/// The names of the months.
const MONTHS: f32 = 20.0;
/// The line below the days.
const LEGEND: f32 = 46.0;
/// The numbers, when they stand above the days, and the least width they need beside them.
const NUMBERS: f32 = 62.0;
const ASIDE: f32 = 250.0;
const APART: f32 = 44.0;

/// A day was chosen, or none again.
pub struct Chosen(pub Option<Day>);

pub struct Days {
    year: Rc<Year>,
    chosen: Option<Day>,
    /// The one before, which has the ring for as long as `ring` goes to the other.
    before: Option<Day>,
    ring: Animated,
    drawn: Option<Instant>,
    over: Option<Day>,
    /// Where the days were painted.
    place: Rc<Cell<Bounds<Pixels>>>,
    /// Cached month labels for the last `(year, plan)`.
    months_cache: Option<(Plan, Vec<(f32, SharedString)>)>,
}

impl EventEmitter<Chosen> for Days {}

/// How everything is laid out in a card of some width.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plan {
    step: f32,
    weeks: usize,
    /// The numbers stand beside the days.
    is_wide: bool,
}

impl Plan {
    fn of(width: f32) -> Self {
        let room = width - 2.0 * INSET;
        let step = |room: f32| ((room + BETWEEN) / WEEKS as f32).floor();
        let beside = step(room - ASIDE - APART);
        if beside >= STEP[0] {
            return Self { step: beside.min(STEP[1]), weeks: WEEKS, is_wide: true };
        }
        let step = step(room).clamp(STEP[0], STEP[1]);
        Self { step, weeks: (((room + BETWEEN) / step) as usize).min(WEEKS), is_wide: false }
    }

    fn height(self) -> f32 {
        let numbers = if self.is_wide { 0.0 } else { NUMBERS };
        INSET + numbers + MONTHS + 7.0 * self.step + LEGEND
    }

    /// Which day is at a place from the first one that is seen.
    fn at(self, place: Point<Pixels>) -> Option<usize> {
        let [week, day] = [place.x, place.y].map(|way| (f32::from(way) / self.step).floor());
        let is_there = (0.0..self.weeks as f32).contains(&week) && (0.0..7.0).contains(&day);
        is_there.then(|| (WEEKS - self.weeks + week as usize) * 7 + day as usize)
    }
}

/// How high the card is.
pub fn height(width: f32) -> f32 {
    Plan::of(width).height()
}

/// A square on whole pixels, and the ring around it, which is as wide on each side. Each on its own would be
/// rounded another way.
fn with_ring(square: Bounds<Pixels>, scale: f32) -> [Bounds<Pixels>; 2] {
    let whole = |at: Pixels| (f32::from(at) * scale).round();
    let near = square.origin.map(whole);
    let side = whole(square.size.width).max(1.0);
    let ring = (RING * scale).round().max(1.0);
    let grown = |by: f32| {
        let side = px((side + 2.0 * by) / scale);
        Bounds::new(near.map(|at| px((at - by) / scale)), size(side, side))
    };
    [grown(0.0), grown(ring)]
}

impl Days {
    pub fn new(year: Rc<Year>) -> Self {
        Self {
            year,
            chosen: None,
            before: None,
            ring: Animated::at(1.0),
            drawn: None,
            over: None,
            place: Rc::default(),
            months_cache: None,
        }
    }

    pub fn set(&mut self, year: &Rc<Year>, chosen: Option<Day>) {
        if !Rc::ptr_eq(&self.year, year) {
            self.year = year.clone();
            self.months_cache = None;
        }
        if self.chosen != chosen {
            // The ring goes from one to the other with what is shown of them.
            self.before = std::mem::replace(&mut self.chosen, chosen);
            self.ring = Animated { target: 1.0, ..Animated::at(0.0) };
        }
    }

    fn day_at(&self, plan: Plan, at: Point<Pixels>) -> Option<Day> {
        let index = plan.at(at - self.place.get().origin).filter(|index| *index < self.year.days.len())?;
        Some(self.year.day(index))
    }

    fn numbers(&self) -> [(String, &'static str); 4] {
        let all = &self.year.all;
        let count = |count: usize, one: &'static str, more: &'static str| {
            (count.to_string(), if count == 1 { one } else { more })
        };
        let hours = (all.seconds / 3600.0).round() as usize;
        [
            count(hours, t("Hour"), t("Hours")),
            count(all.films, t("Film"), t("Films")),
            count(all.episodes, t("Episode"), t("Episodes")),
            count(self.year.run, t("Day in a row"), t("Days in a row")),
        ]
    }

    /// The name of each month above its first whole week.
    fn months(&mut self, plan: Plan) -> &[(f32, SharedString)] {
        if self.months_cache.as_ref().is_none_or(|(cached, _)| *cached != plan) {
            let first = WEEKS - plan.weeks;
            let mut names: Vec<(f32, SharedString)> = Vec::new();
            let mut prev: Option<&'static str> = None;
            for week in first..WEEKS {
                let month = words::short_month(self.year.day(week * 7));
                if prev != Some(month) {
                    names.push(((week - first) as f32 * plan.step, SharedString::from(month)));
                    prev = Some(month);
                }
            }
            // The first one may only have a week left, and no room for its name.
            if names.len() > 1 && names[1].0 - names[0].0 < 2.5 * plan.step {
                names.remove(0);
            }
            // The last one would go over the edge.
            names.retain(|(x, _)| x + 24.0 <= plan.weeks as f32 * plan.step);
            self.months_cache = Some((plan, names));
        }
        &self.months_cache.as_ref().unwrap().1
    }

    fn legend(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shades = shades(window, cx);
        let named = self.over.or(self.chosen).map(|day| format!("{}: {}", name_of(day), self.year.on(day).words()));
        let squares = shades.map(|shade| div().size(px(11.0)).rounded(px(3.0)).bg(shade));
        div()
            .h(px(LEGEND))
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(
                small("", window, cx)
                    .child(morph("named", named.unwrap_or_else(|| t("The last 12 months").to_owned()))),
            )
            .child(flow("all").keeps_size().items(self.chosen.is_some().then(|| {
                let chip = chip("all days", t("Show Everything"), None, false, window, cx).h(px(26.0));
                ("all", chip.on_click(cx.listener(|_, _, _, cx| cx.emit(Chosen(None)))))
            })))
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .child(small(t("Less"), window, cx).mr(px(3.0)))
                    .children(squares)
                    .child(small(t("More"), window, cx).ml(px(3.0))),
            )
    }
}

/// From nothing to very much.
fn shades(window: &Window, cx: &gpui::App) -> [gpui::Hsla; 5] {
    let tint = cx.global::<Theme>().tint;
    [DynamicColor::TERTIARY_SYSTEM_FILL, tint.with_alpha(0.3), tint.with_alpha(0.52), tint.with_alpha(0.76), tint]
        .map(|shade| color(shade, window, cx))
}

impl Render for Days {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = crate::design::Grid::of(window.viewport_size().width.into());
        let plan = Plan::of(width.width - 2.0 * width.margin);
        let (year, place) = (self.year.clone(), self.place.clone());
        let shades = shades(window, cx);
        let ring = color(DynamicColor::LABEL, window, cx);
        let now = cx.background_executor().now();
        let time = self.drawn.map_or(0.0, |drawn| now.saturating_duration_since(drawn).as_secs_f64().min(0.05));
        if cx.reduce_motion() {
            self.ring.set(1.0);
        }
        self.ring.advance(Spring::from_response(0.28, 1.0), time);
        let moves = self.ring.settle(0.002, 0.02);
        self.drawn = moves.then_some(now);
        if moves {
            window.request_animation_frame();
        }
        let ringed = self.ring.value.clamp(0.0, 1.0) as f32;
        // The one below the mouse is marked at once.
        let marked = [(self.before, 1.0 - ringed), (self.chosen, ringed), (self.over, 0.55)]
            .map(|(day, strength)| day.map(|day| ((day - year.first).num_days() as usize, strength)));
        let squares = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                place.set(bounds);
                let first = (WEEKS - plan.weeks) * 7;
                let side = plan.step - BETWEEN;
                for (index, day) in year.days.iter().enumerate().skip(first) {
                    let at = index - first;
                    let corner =
                        bounds.origin + point(px((at / 7) as f32 * plan.step), px((at % 7) as f32 * plan.step));
                    let square = Bounds::new(corner, size(px(side), px(side)));
                    let [square, around] = with_ring(square, window.scale_factor());
                    let strengths = marked.iter().flatten().filter(|(marked, _)| *marked == index);
                    let strength = strengths.map(|(_, strength)| *strength).fold(0.0, f32::max);
                    if strength > 0.0 {
                        window.paint_quad(fill(around, ring.opacity(strength)).corner_radii(px(side * 0.28 + RING)));
                    }
                    window.paint_quad(fill(square, shades[day.level()]).corner_radii(px(side * 0.28)));
                }
            },
        )
        .size_full();
        let days = div()
            .id("days")
            .role(Role::Group)
            .aria_label(say!("The last 12 months: {}", self.year.all.words()))
            .w(px(plan.weeks as f32 * plan.step - BETWEEN))
            .h(px(7.0 * plan.step - BETWEEN))
            .child(squares)
            .on_mouse_move(cx.listener(move |days, event: &MouseMoveEvent, _, cx| {
                let over = days.day_at(plan, event.position);
                if days.over != over {
                    days.over = over;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|days, is_over: &bool, _, cx| {
                if !is_over && days.over.take().is_some() {
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |days, event: &gpui::ClickEvent, _, cx| {
                let Some(day) = days.day_at(plan, event.position()) else { return };
                // A day without anything has nothing to show.
                if days.chosen == Some(day) || days.year.on(day).level() == 0 {
                    cx.emit(Chosen(None));
                } else {
                    cx.emit(Chosen(Some(day)));
                }
            }));
        let months = self.months(plan).iter().map(|(x, name)| {
            div().absolute().left(px(*x)).child(small(name.clone(), window, cx).font_weight(FontWeight::MEDIUM))
        });
        let picture = div().flex_none().child(div().relative().h(px(MONTHS)).children(months)).child(days);
        let numbers = self.numbers().map(|(number, name)| {
            div()
                .flex_1()
                .min_w(px(110.0))
                .child(heading(number, TITLE, DynamicColor::LABEL, window))
                .child(small(name, window, cx))
        });
        let numbers = div().flex().flex_wrap().gap(px(18.0)).children(numbers);
        div()
            .relative()
            .h(px(plan.height()))
            .px(px(INSET))
            .pt(px(INSET))
            .child(plate(DynamicColor::QUATERNARY_SYSTEM_FILL, RADIUS))
            .child(match plan.is_wide {
                true => div()
                    .relative()
                    .flex()
                    .gap(px(APART))
                    .child(picture)
                    .child(numbers.flex_1().pt(px(MONTHS)).content_start()),
                false => div().relative().child(numbers.h(px(NUMBERS))).child(picture),
            })
            .child(self.legend(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_of_a_day_is_as_wide_on_each_side() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            for step in 0..40 {
                let at = px(100.0 + step as f32 * 0.125);
                let [square, ring] = with_ring(Bounds::new(point(at, at), size(px(18.0), px(18.0))), scale);
                let pixels = |from: Pixels, to: Pixels| (f32::from(to - from) * scale * 100.0).round() / 100.0;
                let sides = [
                    pixels(ring.left(), square.left()),
                    pixels(square.right(), ring.right()),
                    pixels(ring.top(), square.top()),
                    pixels(square.bottom(), ring.bottom()),
                ];
                assert_eq!(sides, [(RING * scale).round(); 4], "{scale} {at:?}");
            }
        }
    }

    #[test]
    fn a_year_has_room_in_every_window() {
        for width in (880..4000).step_by(7) {
            let plan = Plan::of(width as f32);
            let used = plan.weeks as f32 * plan.step - BETWEEN + if plan.is_wide { APART + ASIDE } else { 0.0 };
            assert!(used <= width as f32 - 2.0 * INSET, "{width}: {plan:?}");
            assert_eq!(plan.weeks, WEEKS, "{width}");
        }
        let plan = Plan { step: 15.0, weeks: 50, is_wide: false };
        assert_eq!(plan.at(point(px(0.0), px(0.0))), Some(21), "the oldest weeks are left out");
        assert_eq!(plan.at(point(px(16.0), px(31.0))), Some(30));
        assert_eq!([plan.at(point(px(-1.0), px(0.0))), plan.at(point(px(0.0), px(106.0)))], [None; 2]);
    }
}
