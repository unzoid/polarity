//! The calendar: a week with its days side by side, and what comes out on each of them.

use crate::design::{GAP, SLIDE, SMALL_GAP, TITLE, button, color, heading, plate, title};
use crate::empty::{self, Empty};
use crate::library_page::Part;
use crate::shelf::{Entry, title_card};
use crate::steer::reach;
use crate::store::Store;
use crate::symbols;
use gpui::{
    AnyElement, Context, ElementId, Entity, EventEmitter, FontWeight, SharedString, Window, div, prelude::*, px,
};
use polarity_backend::calendar::{self, Day, Due, WEEKS};
use polarity_backend::say;
use polarity_backend::words::{self, t};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::geometry::size;
use uiui::text::TextStyle;
use uiui::{GlassButton, GlassButtonSize, Theme};

/// The name of a day and its number, above what comes out on it.
const HEAD: f32 = 44.0;
/// The circle around the number of today.
const CIRCLE: f32 = 30.0;
/// Days narrower than this stand below each other instead.
const LEAST: f32 = 148.0;
/// The name of a day beside what comes out on it.
const ASIDE: f32 = 132.0;
/// The words of the week, and what is below them.
const NAME: f32 = TITLE.line_height as f32 + 18.0;

/// Another week is shown.
pub struct Turned;

pub struct Week {
    store: Entity<Store>,
    /// So many weeks after this one.
    later: i64,
    /// Where another week comes from.
    way: f64,
    back: Entity<GlassButton>,
    next: Entity<GlassButton>,
    now: Entity<GlassButton>,
    jump: Entity<GlassButton>,
    last_enabled: Cell<Option<(bool, bool)>>,
    last_jump: RefCell<Option<SharedString>>,
    /// Cached `Entry` items for the currently displayed `(calendar, later)` week.
    entries_cache: RefCell<Option<(Rc<Vec<Due>>, i64, Vec<Entry>)>>,
}

impl EventEmitter<Turned> for Week {}

/// Where everything is, seen from the upper left corner of the days.
#[derive(Debug, PartialEq)]
struct Plan {
    /// How wide a card is, and how high.
    card: [f32; 2],
    /// The upper left corner of each day.
    days: Vec<[f32; 2]>,
    /// Those of the cards on each day.
    cards: Vec<Vec<[f32; 2]>>,
    height: f32,
    is_wide: bool,
}

impl Plan {
    fn of(counts: [usize; 7], width: f32) -> Self {
        let column = ((width - 6.0 * SMALL_GAP) / 7.0).floor();
        let is_wide = column >= LEAST;
        if is_wide {
            let card = [column, (column * 9.0 / 16.0).round()];
            let place = |day: usize| (column + SMALL_GAP) * day as f32;
            let cards = |day: usize| {
                (0..counts[day]).map(|index| [place(day), HEAD + (card[1] + SMALL_GAP) * index as f32]).collect()
            };
            let most = counts.into_iter().max().unwrap_or(0).max(1) as f32;
            let height = HEAD + most * (card[1] + SMALL_GAP) - SMALL_GAP;
            return Self {
                card,
                days: (0..7).map(|day| [place(day), 0.0]).collect(),
                cards: (0..7).map(cards).collect(),
                height,
                is_wide,
            };
        }
        let room = width - ASIDE;
        let across = ((room + SMALL_GAP) / (200.0 + SMALL_GAP)).floor().max(1.0);
        let wide = ((room + SMALL_GAP) / across - SMALL_GAP).floor();
        let card = [wide, (wide * 9.0 / 16.0).round()];
        let mut top = 0.0;
        let (mut days, mut cards) = (Vec::new(), Vec::new());
        for count in counts {
            days.push([0.0, top]);
            let place = |index: usize| {
                let (row, column) = (index / across as usize, index % across as usize);
                [ASIDE + column as f32 * (wide + SMALL_GAP), top + row as f32 * (card[1] + SMALL_GAP)]
            };
            cards.push((0..count).map(place).collect());
            let rows = count.div_ceil(across as usize) as f32;
            top += (rows * (card[1] + SMALL_GAP) - SMALL_GAP).max(HEAD) + GAP;
        }
        Self { card, days, cards, height: top - GAP, is_wide }
    }
}

/// What comes out on each of `days`.
fn by_day(all: &[Due], days: [Day; 7]) -> [Vec<&Due>; 7] {
    days.map(|day| all.iter().filter(|due| due.day == day).collect())
}

impl Week {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let step = |symbol, name: &'static str, by: i64, window: &mut Window, cx: &mut Context<Self>| {
            let make = move |cx: &mut Context<GlassButton>| {
                GlassButton::symbol(symbol, name, cx).size(GlassButtonSize::Medium)
            };
            button(make, window, cx, move |week: &mut Self, _, cx| week.show(week.later + by, cx))
        };
        let back = step(symbols::BACK, t("Last week"), -1, window, cx);
        let next = step(uiui::Symbol::CHEVRON, t("Next week"), 1, window, cx);
        let now = button(
            |cx| GlassButton::title(t("This week"), cx).size(GlassButtonSize::Medium),
            window,
            cx,
            |week: &mut Self, _, cx| {
                week.show(0, cx);
            },
        );
        let jump = button(
            |cx| GlassButton::title("", cx).size(GlassButtonSize::Medium),
            window,
            cx,
            |week: &mut Self, _, cx| {
                if let Some((later, _)) = week.next_one(cx) {
                    week.show(later, cx);
                }
            },
        );
        Self {
            store,
            later: 0,
            way: 0.0,
            back,
            next,
            now,
            jump,
            last_enabled: Cell::new(None),
            last_jump: RefCell::new(None),
            entries_cache: RefCell::new(None),
        }
    }

    pub fn show(&mut self, later: i64, cx: &mut Context<Self>) {
        let later = later.clamp(WEEKS[0], WEEKS[1]);
        if later != self.later {
            self.way = if later < self.later { -SLIDE } else { SLIDE };
            self.later = later;
            cx.emit(Turned);
            cx.notify();
        }
    }

    fn days(&self) -> [Day; 7] {
        calendar::week(calendar::today(), self.later)
    }

    /// The next week in which anything comes out, and the day of that.
    fn next_one(&self, cx: &Context<Self>) -> Option<(i64, Day)> {
        let (all, _) = self.store.read(cx).calendar();
        let last = self.days()[6];
        let day = all.iter().map(|due| due.day).find(|day| *day > last)?;
        let later =
            (self.later + 1..=WEEKS[1]).find(|later| calendar::week(calendar::today(), *later).contains(&day))?;
        Some((later, day))
    }

    /// What stands beside the parts of the library.
    pub fn controls(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<(&'static str, AnyElement)> {
        let enabled = (self.later > WEEKS[0], self.later < WEEKS[1]);
        if self.last_enabled.get() != Some(enabled) {
            self.last_enabled.set(Some(enabled));
            self.back.update(cx, |back, cx| back.set_enabled(enabled.0, cx));
            self.next.update(cx, |next, cx| next.set_enabled(enabled.1, cx));
        }
        let now = (self.later != 0).then(|| ("now", reach(&self.now, window, cx).into_any_element()));
        let steps = [("back", &self.back), ("next", &self.next)]
            .map(|(key, step)| (key, reach(step, window, cx).into_any_element()));
        now.into_iter().chain(steps).collect()
    }

    pub fn height(&self, width: f32, cx: &gpui::App) -> f32 {
        let counts = by_day(self.store.read(cx).calendar().0, self.days()).map(|day| day.len());
        NAME + Plan::of(counts, width).height + GAP
    }

    /// The week in some room. The days go on to the lower end of that at least.
    pub fn view(&self, [width, height]: [f32; 2], window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let (all, is_asking) = {
            let (all, is_asking) = self.store.read(cx).calendar();
            (all.clone(), is_asking)
        };
        let (days, today) = (self.days(), calendar::today());
        let dues = by_day(&all, days);
        let plan = Plan::of(std::array::from_fn(|day| dues[day].len()), width);
        let is_empty = dues.iter().all(Vec::is_empty);
        let mut parts: Vec<(ElementId, AnyElement)> = Vec::new();
        let long = (height - NAME).max(plan.height + 2.0 * PAD);
        for (index, (day, [x, y])) in days.into_iter().zip(&plan.days).enumerate() {
            if day == today && !is_empty {
                let (left, top) = (x - PAD, y - PAD);
                let (wide, high) = match (plan.is_wide, plan.days.get(index + 1)) {
                    (true, _) => (plan.card[0] + 2.0 * PAD, long),
                    (false, Some([_, next])) => (width + 2.0 * PAD, next - y - GAP + 2.0 * PAD),
                    (false, None) => (width + 2.0 * PAD, plan.height - y + 2.0 * PAD),
                };
                let ground = div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(wide))
                    .h(px(high))
                    .child(plate(DynamicColor::QUATERNARY_SYSTEM_FILL, 20.0));
                parts.push(("today".into(), ground.into_any_element()));
            }
            let head = self.head(day, today, window, cx);
            parts.push((
                ("day", index).into(),
                div()
                    .absolute()
                    .left(px(*x))
                    .top(px(*y))
                    .w(px(if plan.is_wide { plan.card[0] } else { ASIDE }))
                    .child(head)
                    .into_any_element(),
            ));
        }
        let extent = size(plan.card[0].into(), plan.card[1].into());
        {
            let mut cache = self.entries_cache.borrow_mut();
            let valid = cache.as_ref().is_some_and(|(cached_all, cached_later, _)| {
                Rc::ptr_eq(cached_all, &all) && *cached_later == self.later
            });
            if !valid {
                let entries: Vec<Entry> = dues.iter().flatten().map(|due| Entry::due(due)).collect();
                *cache = Some((all.clone(), self.later, entries));
            }
            let entries = &cache.as_ref().unwrap().2;
            for (entry, [x, y]) in entries.iter().zip(plan.cards.iter().flatten()) {
                let card = title_card(entry, extent, &self.store, window, cx);
                parts.push((
                    entry.key.clone().into(),
                    div().absolute().left(px(*x)).top(px(*y)).child(card).into_any_element(),
                ));
            }
        }
        if is_empty && !is_asking {
            let next = self.next_one(cx);
            if let Some((_, day)) = next {
                let label: SharedString = say!("Go to {day}"; day = words::day(day)).into();
                let mut last_jump = self.last_jump.borrow_mut();
                if last_jump.as_ref() != Some(&label) {
                    *last_jump = Some(label.clone());
                    self.jump.update(cx, |jump, cx| jump.set_title(label, cx));
                }
            }
            let words = if all.is_empty() {
                Part::Calendar.nothing()
            } else {
                Empty::new(&empty::CALENDAR, t("A quiet week")).line(t("Nothing comes out this week."))
            };
            let button = next.map(|_| self.jump.clone());
            let words = words.button(button).within((height - NAME).max(240.0), window, cx);
            parts.push((
                "nothing".into(),
                div().absolute().left_0().right_0().top(px(0.0)).child(words).into_any_element(),
            ));
        }
        let shown = SharedString::from(words::full_day(days[0]));
        let own = div().relative().size_full().child(flow("days").absolute().inset_0().keeps_size().items(parts));
        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(title("week", words::capital(&words::span(days[0], days[6])), TITLE))
            .child(
                flow("weeks")
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .top(px(NAME))
                    .keeps_size()
                    .way(self.way, 0.0)
                    .item(shown, own),
            )
    }

    fn head(&self, day: Day, today: Day, window: &Window, cx: &gpui::App) -> gpui::Div {
        let is_today = day == today;
        let ink = if day < today { DynamicColor::TERTIARY_LABEL } else { DynamicColor::LABEL };
        let quiet = if day < today { DynamicColor::TERTIARY_LABEL } else { DynamicColor::SECONDARY_LABEL };
        let tint = cx.global::<Theme>().tint;
        let name = TextStyle::SUBHEADLINE;
        let number = heading(
            calendar::number(day).to_string(),
            TextStyle::new(17.0, 22.0).weight(FontWeight::SEMIBOLD),
            if is_today { DynamicColor::WHITE } else { ink },
            window,
        );
        let circle = div().flex_none().h(px(CIRCLE)).flex().items_center().justify_center().child(number);
        let circle = if is_today { circle.w(px(CIRCLE)).rounded_full().bg(color(tint, window, cx)) } else { circle };
        div().h(px(CIRCLE)).flex().items_center().gap(px(8.0)).child(circle).child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(name.size as f32))
                .line_height(px(name.line_height as f32))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(if is_today { DynamicColor::LABEL } else { quiet }, window, cx))
                .child(words::weekday(day)),
        )
    }
}

/// Around the days, as far as the ground of today goes beyond its cards.
const PAD: f32 = 7.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_stand_side_by_side_as_long_as_there_is_room() {
        let plan = Plan::of([0, 2, 0, 1, 0, 0, 0], 1387.0);
        assert!(plan.is_wide && plan.card[0] > LEAST);
        assert!(plan.days.iter().all(|[_, y]| *y == 0.0));
        let [first, second] = plan.cards[1][..] else { panic!() };
        assert_eq!((first[0], second[0]), (plan.days[1][0], plan.days[1][0]));
        assert!(second[1] >= first[1] + plan.card[1]);
        assert!(plan.days[6][0] + plan.card[0] <= 1387.0);
        assert!(plan.height >= second[1] + plan.card[1]);
    }

    #[test]
    fn in_a_narrow_window_they_stand_below_each_other() {
        let plan = Plan::of([0, 9, 0, 1, 0, 0, 0], 800.0);
        assert!(!plan.is_wide);
        assert!(plan.days.windows(2).all(|pair| pair[1][1] >= pair[0][1] + HEAD));
        assert!(
            plan.cards[1]
                .iter()
                .all(|[x, y]| *x >= ASIDE && x + plan.card[0] <= 800.0 && y + plan.card[1] <= plan.days[2][1])
        );
    }
}
