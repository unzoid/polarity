//! The calendar: a week with its days side by side, and what comes out on each of them. Zoomed out it is a month, in
//! which that week is one of the rows.

use crate::card::Small;
use crate::design::{
    CARD_RADIUS, GAP, SLIDE, SMALL_GAP, TITLE, button, color, glide, heading, paragraph, plate, title,
};
use crate::empty::{self, Empty};
use crate::library_page::Part;
use crate::shelf::{Entry, small_card, title_card};
use crate::steer::reach;
use crate::store::Store;
use crate::symbols;
use gpui::{
    AnyElement, Context, ElementId, Entity, EventEmitter, FontWeight, Pixels, Point, SharedString, TouchPhase, Window,
    canvas, div, prelude::*, px,
};
use polarity_backend::calendar::{self, Day, Due, WEEKS};
use polarity_backend::say;
use polarity_backend::words::{self, t};
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::animation::Animated;
use uiui::colors::DynamicColor;
use uiui::flow::{flow, travels};
use uiui::geometry::{Size, size};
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

/// The names of the days above a month.
const WEEKDAYS: f32 = 30.0;
const NAMES: TextStyle = TextStyle::SUBHEADLINE.weight(FontWeight::MEDIUM);
/// How high a week of a month is at least, and what its numbers take of that.
const LOWEST: f32 = 96.0;
const NUMBERS: f32 = 37.0;
/// From one title of a day to the next, how wide its picture is and how round, and what is beside it.
const LINE: f32 = 29.0;
const PICTURE: f32 = 34.0;
const CORNER: f64 = 5.0;
/// From them to the edge of their ground.
const AROUND: f32 = 3.5;
const ASIDE_CELL: f32 = 5.0 + AROUND;
/// How much is seen of the days that belong to another month.
const OTHER: f32 = 0.4;
/// How far the wheel has to go, and how long it may rest on the way.
const WHEEL: f64 = 40.0;
const WHEEL_LASTS: Duration = Duration::from_millis(300);
/// How much of the way fingers go that move twice as far apart, and for how many seconds their speed counts.
const PINCH: f64 = 1.3;
const THROW: f64 = 0.12;

/// Another week is shown.
pub struct Turned;

pub struct Week {
    store: Entity<Store>,
    /// So many weeks after this one.
    later: i64,
    /// The first day of the month that week is seen in.
    month: Day,
    /// From 0 for a week to 1 for a month.
    zoom: Animated,
    last: Option<Instant>,
    is_pinched: bool,
    /// How far the wheel was turned to zoom, and when.
    wheel: (f64, Option<Instant>),
    /// Another number for every other week or month.
    page: usize,
    /// Where the days begin in the window, and how high a week of a month is.
    place: Rc<Cell<(Point<Pixels>, f32)>>,
    /// Where another week comes from.
    way: f64,
    back: Entity<GlassButton>,
    next: Entity<GlassButton>,
    /// Changes between a week and a month.
    scale: Entity<GlassButton>,
    now: Entity<GlassButton>,
    jump: Entity<GlassButton>,
    last_enabled: Cell<Option<(bool, bool)>>,
    last_jump: RefCell<Option<SharedString>>,
    /// What comes out in the weeks of a month, of which this is the first day.
    entries_cache: RefCell<Option<(Rc<Vec<Due>>, Day, Rc<Vec<[Vec<Entry>; 7]>>)>>,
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

/// A month with its weeks below each other.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sheet {
    cell: [f32; 2],
    weeks: usize,
}

impl Sheet {
    fn of(weeks: usize, [width, height]: [f32; 2]) -> Self {
        Self { cell: [width / 7.0, ((height - WEEKDAYS) / weeks as f32).floor().max(LOWEST)], weeks }
    }

    fn top(self, week: usize) -> f32 {
        WEEKDAYS + self.cell[1] * week as f32
    }

    /// How many titles of a day are seen if there are `count`. The others need a line that says so.
    fn shown(self, count: usize) -> usize {
        // The last one needs no space below it.
        let last = PICTURE * 9.0 / 16.0 + AROUND;
        let fits = (1.0 + (self.cell[1] - NUMBERS - 4.0 - last) / LINE).floor().max(1.0) as usize;
        if count <= fits { count } else { fits - 1 }
    }

    /// Where a week is while the one at `open` takes all the `high` room there is, or gives it back.
    fn moved(self, week: usize, open: usize, high: f32, zoom: f64) -> f32 {
        let away = 1.0 - zoom as f32;
        match week.cmp(&open) {
            Ordering::Less => self.top(week) - away * self.top(open),
            Ordering::Equal => self.top(week) * zoom as f32,
            Ordering::Greater => self.top(week) + away * (high - self.top(open + 1)).max(0.0),
        }
    }

    /// How much is seen of a week with its upper edge at `top`. It is gone before it reaches the names of the days.
    fn light(self, top: f32, zoom: f64) -> f32 {
        let below = 1.0 + 2.5 * (top - WEEKDAYS) / self.cell[1];
        zoom.powi(2) as f32 * below.clamp(0.0, 1.0)
    }
}

/// A place on the way from one to the other.
fn mix(from: f32, to: f32, part: f64) -> f32 {
    from + (to - from) * part as f32
}

/// The month a week is shown in. In the one that goes on it is that of today.
fn month_of(later: i64, today: Day) -> Day {
    calendar::month(if later == 0 { today } else { calendar::week(today, later)[3] }, 0)
}

impl Week {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let step = |symbol, name: &'static str, by: i32, window: &mut Window, cx: &mut Context<Self>| {
            let make = move |cx: &mut Context<GlassButton>| {
                GlassButton::symbol(symbol, name, cx).size(GlassButtonSize::Medium)
            };
            button(make, window, cx, move |week: &mut Self, _, cx| week.step(by, cx))
        };
        let back = step(symbols::BACK, t("Back"), -1, window, cx);
        let next = step(uiui::Symbol::CHEVRON, t("Next"), 1, window, cx);
        let scale = button(
            |cx| GlassButton::symbol(symbols::MONTH, t("Month or week"), cx).size(GlassButtonSize::Medium),
            window,
            cx,
            |week: &mut Self, _, cx| week.zoom(!week.is_out(), None, cx),
        );
        let now = button(
            |cx| GlassButton::title(t("Today"), cx).size(GlassButtonSize::Medium),
            window,
            cx,
            |week: &mut Self, _, cx| week.show(0, cx),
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
        let is_out = store.read(cx).backend.with_memory(|memory| memory.shows_months);
        Self {
            store,
            later: 0,
            month: month_of(0, calendar::today()),
            zoom: Animated::at(f64::from(u8::from(is_out))),
            last: None,
            is_pinched: false,
            wheel: (0.0, None),
            page: 0,
            place: Rc::default(),
            way: 0.0,
            back,
            next,
            scale,
            now,
            jump,
            last_enabled: Cell::new(None),
            last_jump: RefCell::new(None),
            entries_cache: RefCell::new(None),
        }
    }

    /// Whether a whole month is seen, or will be.
    fn is_out(&self) -> bool {
        self.zoom.target > 0.5
    }

    pub fn show(&mut self, later: i64, cx: &mut Context<Self>) {
        let later = later.clamp(WEEKS[0], WEEKS[1]);
        self.turn(later, month_of(later, calendar::today()), cx);
    }

    fn turn(&mut self, later: i64, month: Day, cx: &mut Context<Self>) {
        let is_other = if self.is_out() { month != self.month } else { later != self.later };
        if is_other {
            let is_before = (month, later) < (self.month, self.later);
            self.way = if is_before { -SLIDE } else { SLIDE };
            self.page += 1;
            cx.emit(Turned);
            cx.notify();
        }
        (self.later, self.month) = (later, month);
    }

    /// The week a month opens into, if there is one that anything is known of.
    fn week_in(month: Day) -> Option<i64> {
        let today = calendar::today();
        let mut weeks = calendar::weeks_of(month, today).filter(|later| (WEEKS[0]..=WEEKS[1]).contains(later));
        weeks.clone().find(|later| month_of(*later, today) == month && *later >= 0).or_else(|| weeks.next_back())
    }

    /// Goes to the next one, or to the one before.
    fn step(&mut self, by: i32, cx: &mut Context<Self>) {
        if !self.is_out() {
            return self.show(self.later + i64::from(by), cx);
        }
        let month = calendar::month(self.month, by);
        if let Some(later) = Self::week_in(month) {
            self.turn(later, month, cx);
        }
    }

    /// Shows a whole month, or a week of it. That is the one at a place in the window, if it is said.
    pub fn zoom(&mut self, out: bool, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if out == self.is_out() && !self.is_pinched {
            return;
        }
        self.is_pinched = false;
        if !out {
            self.open_at(at);
        }
        let to = f64::from(u8::from(out));
        if cx.reduce_motion() {
            // It only fades then.
            (self.way, self.page) = (0.0, self.page + 1);
            self.zoom.set(to);
        }
        self.zoom.target = to;
        self.store.read(cx).backend.remember(|memory| memory.shows_months = out);
        cx.emit(Turned);
        cx.notify();
    }

    /// Chooses the week at a place in the window. On the way it stays the one it was.
    fn open_at(&mut self, at: Option<Point<Pixels>>) {
        let (Some(at), true) = (at, self.zoom.value > 0.98) else { return };
        let weeks = calendar::weeks_of(self.month, calendar::today());
        let (place, low) = self.place.get();
        let row = (f32::from(at.y - place.y) - WEEKDAYS) / low.max(1.0);
        let later = weeks.start() + row.max(0.0) as i64;
        self.later = later.min(*weeks.end()).clamp(WEEKS[0], WEEKS[1]);
    }

    /// A turn of the wheel with the key held that zooms.
    pub fn zoom_by_wheel(&mut self, up: f64, at: Point<Pixels>, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let goes_on = self.wheel.1.is_some_and(|last| now.saturating_duration_since(last) < WHEEL_LASTS);
        let way = if goes_on { self.wheel.0 + up } else { up };
        self.wheel = (way, Some(now));
        if way.abs() >= WHEEL {
            self.wheel.0 = 0.0;
            self.zoom(way < 0.0, Some(at), cx);
        }
    }

    /// Two fingers have the zoom in their hands until they let go.
    pub fn pinch(&mut self, event: &gpui::PinchEvent, cx: &mut Context<Self>) {
        let by = -f64::from(event.delta) * PINCH;
        if matches!(event.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            if self.is_pinched {
                let out = self.zoom.value + self.zoom.velocity * THROW > 0.5;
                self.zoom(out, None, cx);
            }
            return;
        }
        if !self.is_pinched {
            self.open_at(Some(event.position));
            self.is_pinched = true;
            self.last = None;
        }
        let now = cx.background_executor().now();
        let time = self.last.replace(now).map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64());
        let before = self.zoom.value;
        self.zoom.value = (before + by).clamp(0.0, 1.0);
        self.zoom.velocity = if time > 0.0 { ((self.zoom.value - before) / time).clamp(-8.0, 8.0) } else { 0.0 };
        cx.notify();
    }

    /// How far it is zoomed out now.
    fn zoomed(&mut self, window: &mut Window, cx: &gpui::App) -> f64 {
        let now = cx.background_executor().now();
        if self.is_pinched {
            return if cx.reduce_motion() { self.zoom.target } else { self.zoom.value };
        }
        let time = self.last.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64().min(0.05));
        self.zoom.advance(travels(), time);
        let moves = self.zoom.settle(0.0005, 0.01);
        self.last = moves.then_some(now);
        if moves {
            window.request_animation_frame();
        }
        self.zoom.value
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
        let (enabled, is_now) = if self.is_out() {
            let has = |by| Self::week_in(calendar::month(self.month, by)).is_some();
            ((has(-1), has(1)), self.month == month_of(0, calendar::today()))
        } else {
            ((self.later > WEEKS[0], self.later < WEEKS[1]), self.later == 0)
        };
        if self.last_enabled.get() != Some(enabled) {
            self.last_enabled.set(Some(enabled));
            self.back.update(cx, |back, cx| back.set_enabled(enabled.0, cx));
            self.next.update(cx, |next, cx| next.set_enabled(enabled.1, cx));
        }
        let symbol = if self.is_out() { symbols::WEEK } else { symbols::MONTH };
        self.scale.update(cx, |scale, cx| scale.set_symbol(Some(symbol), cx));
        let now = (!is_now).then(|| ("now", reach(&self.now, window, cx).into_any_element()));
        let steps = [("scale", &self.scale), ("back", &self.back), ("next", &self.next)]
            .map(|(key, step)| (key, reach(step, window, cx).into_any_element()));
        now.into_iter().chain(steps).collect()
    }

    pub fn height(&self, width: f32, cx: &gpui::App) -> f32 {
        if self.is_out() {
            let weeks = calendar::weeks_of(self.month, calendar::today()).count();
            return NAME + WEEKDAYS + LOWEST * weeks as f32;
        }
        let counts = by_day(self.store.read(cx).calendar().0, self.days()).map(|day| day.len());
        NAME + Plan::of(counts, width).height + GAP
    }

    /// What comes out in all weeks of the month, day by day.
    fn entries(&self, all: &Rc<Vec<Due>>, weeks: &[[Day; 7]]) -> Rc<Vec<[Vec<Entry>; 7]>> {
        let mut cache = self.entries_cache.borrow_mut();
        if let Some((known, first, entries)) = cache.as_ref()
            && Rc::ptr_eq(known, all)
            && *first == weeks[0][0]
            && entries.len() == weeks.len()
        {
            return entries.clone();
        }
        let of = |days: &[Day; 7]| by_day(all, *days).map(|dues| dues.into_iter().map(Entry::due).collect());
        let entries = Rc::new(weeks.iter().map(of).collect::<Vec<_>>());
        *cache = Some((all.clone(), weeks[0][0], entries.clone()));
        entries
    }

    /// The week or the month in some room, and all that is between them. The days go on to the lower end of the
    /// room at least.
    pub fn view(&mut self, [width, height]: [f32; 2], window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let (all, is_asking) = {
            let (all, is_asking) = self.store.read(cx).calendar();
            (all.clone(), is_asking)
        };
        let zoom = self.zoomed(window, cx);
        let seen = zoom.clamp(0.0, 1.0);
        let today = calendar::today();
        let laters = calendar::weeks_of(self.month, today);
        let open = (self.later - laters.start()).clamp(0, laters.end() - laters.start()) as usize;
        let weeks: Vec<_> = laters.map(|later| calendar::week(today, later)).collect();
        let all_entries = self.entries(&all, &weeks);
        let (days, entries) = (weeks[open], &all_entries[open]);
        let plan = Plan::of(std::array::from_fn(|day| entries[day].len()), width);
        let high = height - NAME;
        let sheet = Sheet::of(weeks.len(), [width, high]);
        let is_empty = entries.iter().all(Vec::is_empty);
        let mut parts: Vec<(ElementId, AnyElement)> = Vec::new();
        let mut names: Vec<(ElementId, AnyElement)> = Vec::new();
        let extent = size(plan.card[0].into(), plan.card[1].into());

        if zoom > 0.0 {
            for (row, (days, entries)) in weeks.iter().zip(all_entries.iter()).enumerate() {
                let top = sheet.moved(row, open, high, zoom);
                self.row([row, open], *days, top, sheet, seen, &mut parts, window, cx);
                if row != open {
                    self.others(*days, entries, top, sheet, extent, seen, &mut parts, window, cx);
                }
            }
        }
        let long = high.max(plan.height + 2.0 * PAD);
        let top = sheet.top(open);
        for (index, (day, [x, y])) in days.into_iter().zip(&plan.days).enumerate() {
            let cell = sheet.cell[0] * index as f32;
            if day == today && !is_empty && seen < 1.0 {
                let (wide, tall) = match (plan.is_wide, plan.days.get(index + 1)) {
                    (true, _) => (plan.card[0] + 2.0 * PAD, long),
                    (false, Some([_, next])) => (width + 2.0 * PAD, next - y - GAP + 2.0 * PAD),
                    (false, None) => (width + 2.0 * PAD, plan.height - y + 2.0 * PAD),
                };
                let ground = div()
                    .absolute()
                    .left(px(mix(x - PAD, cell, zoom)))
                    .top(px(mix(y - PAD, top, zoom)))
                    .w(px(mix(wide, sheet.cell[0], zoom)))
                    .h(px(mix(tall, sheet.cell[1], zoom)))
                    .opacity(1.0 - seen as f32)
                    .child(plate(DynamicColor::QUATERNARY_SYSTEM_FILL, 20.0));
                parts.push(("today".into(), ground.into_any_element()));
            }
            // The number goes to the middle of its day, and the name of the day above all weeks.
            let is_other = calendar::month(day, 0) != self.month;
            let (number, wide) = Self::number(day, today, seen, window, cx);
            let left = mix(*x, cell + (sheet.cell[0] - wide) / 2.0, zoom);
            let light = if is_other { mix(1.0, OTHER, seen) } else { 1.0 };
            let number = number.absolute().left(px(left)).top(px(mix(*y, top + 3.0, zoom))).opacity(light);
            parts.push((("day", index).into(), number.into_any_element()));
            let own = match day.cmp(&today) {
                Ordering::Less => 0.3,
                Ordering::Equal => 1.0,
                Ordering::Greater => 0.6,
            };
            // They are the same in every week, so they stay while the days turn below them.
            let own = if plan.is_wide { glide(("ink", index), own.into(), window, cx) as f32 } else { own };
            let ink = DynamicColor::LABEL.with_alpha(mix(own, 0.6, seen));
            let (name, long) = line(words::weekday(day), NAMES, ink, window);
            let left = mix(x + wide + 8.0, cell + (sheet.cell[0] - long) / 2.0, zoom);
            let down = (CIRCLE - NAMES.line_height as f32) / 2.0;
            let name = name.absolute().left(px(left)).top(px(mix(y + down, 0.0, zoom)));
            let own = if plan.is_wide { &mut names } else { &mut parts };
            own.push((("weekday", index).into(), name.into_any_element()));
            let shown = sheet.shown(entries[index].len());
            for (at, (entry, [x, y])) in entries[index].iter().zip(&plan.cards[index]).enumerate() {
                let fades = if at < shown { 1.0 } else { (1.0 - 2.0 * seen).max(0.0) };
                if fades == 0.0 {
                    continue;
                }
                let light = if is_other { mix(1.0, OTHER, seen) } else { 1.0 } * fades as f32;
                let left = mix(*x, cell + ASIDE_CELL, zoom);
                let top = mix(*y, top + NUMBERS + LINE * at.min(shown) as f32, zoom);
                let card = if zoom == 0.0 {
                    div().child(title_card(entry, extent, &self.store, window, cx))
                } else {
                    self.small(entry, extent, sheet, zoom, window, cx)
                };
                let card = div().absolute().left(px(left)).top(px(top)).opacity(light).child(card);
                parts.push((entry.key.clone().into(), card.into_any_element()));
            }
            if seen > 0.5 && shown < entries[index].len() {
                let light = (2.0 * seen - 1.0) as f32 * light;
                let left = [cell, mix(plan.cards[index][shown][1], top + NUMBERS + LINE * shown as f32, zoom)];
                parts.push(Self::rest(day, entries[index].len() - shown, left, light, window, cx));
            }
        }

        let nothing = (is_empty && !is_asking && !self.is_out() && seen < 0.5).then(|| {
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
            ("nothing", div().absolute().inset_0().child(words.button(button).within(high.max(240.0), window, cx)))
        });
        let name = if self.is_out() {
            let (month, year) = (words::month(self.month), calendar::year(self.month));
            if year == calendar::year(today) { month } else { format!("{month} {year}") }
        } else {
            words::capital(&words::span(days[0], days[6]))
        };
        // On the way everything is where the zoom has it. Other changes are seen.
        let turn = (Rc::as_ptr(&all) as usize, plan.is_wide);
        let own = flow("days").absolute().inset_0().keeps_size().turns_with(turn).items(parts);
        let own = div().relative().size_full().when(zoom > 0.0, |view| view.overflow_hidden()).child(own);
        let place = self.place.clone();
        let low = sheet.cell[1];
        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(title("week", name, TITLE))
            .child(
                canvas(move |bounds, _, _| place.set((bounds.origin, low)), |_, (), _, _| {})
                    .absolute()
                    .top(px(NAME))
                    .left_0()
                    .size(px(1.0)),
            )
            .child(
                flow("weeks")
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .top(px(NAME))
                    .keeps_size()
                    .way(self.way, 0.0)
                    .item(("page", self.page), own),
            )
            .child(div().absolute().inset_0().top(px(NAME)).when(zoom > 0.0, |view| view.overflow_hidden()).child(
                flow("weekdays").absolute().inset_0().keeps_size().turns_with((self.page, plan.is_wide)).items(names),
            ))
            .child(flow("empty").absolute().left_0().right_0().bottom_0().top(px(NAME)).keeps_size().items(nothing))
    }

    /// The ground of the days of a week, with a line above them. A click opens the week.
    #[expect(clippy::too_many_arguments, reason = "all of them are where it is")]
    fn row(
        &self,
        [row, open]: [usize; 2],
        days: [Day; 7],
        top: f32,
        sheet: Sheet,
        seen: f64,
        parts: &mut Vec<(ElementId, AnyElement)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let light = if row == open { seen.powi(2) as f32 } else { sheet.light(top, seen) };
        let ink = color(DynamicColor::SEPARATOR, window, cx);
        let line = div().absolute().left_0().right_0().top(px(top)).h(px(1.0)).bg(ink).opacity(light);
        parts.push((("line", row).into(), line.into_any_element()));
        if seen < 1.0 {
            return;
        }
        let fill = color(DynamicColor::QUATERNARY_SYSTEM_FILL, window, cx);
        for (index, day) in days.into_iter().enumerate() {
            let cell = div()
                .id(("cell", row * 7 + index))
                .role(gpui::Role::Button)
                .aria_label(words::full_day(day))
                .absolute()
                .left(px(sheet.cell[0] * index as f32 + 1.0))
                .top(px(top + 2.0))
                .w(px(sheet.cell[0] - 2.0))
                .h(px(sheet.cell[1] - 3.0))
                .rounded(px(12.0))
                .hover(move |style| style.bg(fill))
                .on_click(cx.listener(|week, event: &gpui::ClickEvent, _, cx| {
                    week.zoom(false, Some(event.position()), cx);
                }));
            parts.push((("cell", row * 7 + index).into(), cell.into_any_element()));
        }
    }

    /// The days of a week that is not the one that opens.
    #[expect(clippy::too_many_arguments, reason = "all of them are where it is")]
    fn others(
        &self,
        days: [Day; 7],
        entries: &[Vec<Entry>; 7],
        top: f32,
        sheet: Sheet,
        extent: Size,
        seen: f64,
        parts: &mut Vec<(ElementId, AnyElement)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let today = calendar::today();
        let light = sheet.light(top, seen);
        for (index, (day, entries)) in days.into_iter().zip(entries).enumerate() {
            let left = sheet.cell[0] * index as f32;
            let light = if calendar::month(day, 0) == self.month { light } else { light * OTHER };
            let (number, wide) = Self::number(day, today, 1.0, window, cx);
            let number = number.absolute().left(px(left + (sheet.cell[0] - wide) / 2.0)).top(px(top + 3.0));
            let key = SharedString::from(day.to_string());
            parts.push((key.into(), number.opacity(light).into_any_element()));
            for (at, entry) in entries.iter().take(sheet.shown(entries.len())).enumerate() {
                let card = self.small(entry, extent, sheet, 1.0, window, cx);
                let card = div()
                    .absolute()
                    .left(px(left + ASIDE_CELL))
                    .top(px(top + NUMBERS + LINE * at as f32))
                    .opacity(light)
                    .child(card);
                parts.push((entry.key.clone().into(), card.into_any_element()));
            }
            let shown = sheet.shown(entries.len());
            if shown < entries.len() {
                let place = [left, top + NUMBERS + LINE * shown as f32];
                parts.push(Self::rest(day, entries.len() - shown, place, light, window, cx));
            }
        }
    }

    /// How many titles of a day there is no room for.
    fn rest(
        day: Day,
        count: usize,
        [left, top]: [f32; 2],
        light: f32,
        window: &Window,
        cx: &gpui::App,
    ) -> (ElementId, AnyElement) {
        let words = div()
            .absolute()
            .left(px(left + ASIDE_CELL))
            .top(px(top + 2.0))
            .text_size(px(12.0))
            .line_height(px(16.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color(DynamicColor::SECONDARY_LABEL, window, cx))
            .opacity(light)
            .child(format!("+{count}"));
        (SharedString::from(format!("rest {day}")).into(), words.into_any_element())
    }

    /// A title on its way from a card to a line with a small picture.
    fn small(
        &self,
        entry: &Entry,
        extent: Size,
        sheet: Sheet,
        zoom: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let wide = sheet.cell[0] - 2.0 * ASIDE_CELL;
        let small = Small {
            part: 1.0 + (f64::from(PICTURE) / extent.width - 1.0) * zoom,
            radius: CARD_RADIUS + (CORNER - CARD_RADIUS) * zoom,
            quiet: (1.6 * zoom).clamp(0.0, 1.0),
            reach: mix(extent.width as f32, wide, zoom),
        };
        let ink = if entry.is_seen { DynamicColor::SECONDARY_LABEL } else { DynamicColor::LABEL };
        let name = div()
            .absolute()
            .left(px((extent.width * small.part) as f32 + 6.0))
            .right_0()
            .top_0()
            .bottom_0()
            .flex()
            .items_center()
            .text_size(px(12.0))
            .line_height(px(16.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color(ink, window, cx))
            .opacity((2.0 * zoom - 1.0).clamp(0.0, 1.0) as f32)
            .child(div().min_w_0().truncate().child(entry.title.name.clone()));
        let ground = div()
            .absolute()
            .inset(px(-AROUND))
            .opacity((2.0 * zoom - 1.0).clamp(0.0, 1.0) as f32)
            .child(plate(DynamicColor::QUATERNARY_SYSTEM_FILL, CORNER + f64::from(AROUND)));
        let card = small_card(entry, extent, small, &self.store, window, cx).block_mouse_except_scroll();
        div()
            .relative()
            .when(zoom > 0.5, |view| view.child(ground))
            .child(card.when(zoom > 0.5, |card| card.child(name)))
    }

    /// The number of a day, and how wide it is. In a month, days that are over are no less than others.
    fn number(day: Day, today: Day, zoom: f64, window: &Window, cx: &gpui::App) -> (gpui::Div, f32) {
        let is_today = day == today;
        let ink = match day {
            _ if is_today => DynamicColor::WHITE,
            _ if day < today => DynamicColor::LABEL.with_alpha(mix(0.3, 1.0, zoom)),
            _ => DynamicColor::LABEL,
        };
        let style = TextStyle::new(17.0, 22.0).weight(FontWeight::SEMIBOLD);
        let (number, wide) = line(calendar::number(day).to_string(), style, ink, window);
        let circle = div().flex_none().h(px(CIRCLE)).flex().items_center().justify_center().child(number);
        if !is_today {
            return (circle, wide);
        }
        let tint = color(cx.global::<Theme>().tint, window, cx);
        (circle.w(px(CIRCLE)).rounded_full().bg(tint), CIRCLE)
    }
}

/// One line of text, and how wide it is.
fn line(text: String, style: TextStyle, ink: DynamicColor, window: &Window) -> (gpui::Div, f32) {
    let text = SharedString::from(text);
    let wide = paragraph(&text, style, 1e6, 1, window).width().ceil() as f32;
    (heading(text, style, ink, window), wide)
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

    #[test]
    fn a_week_of_a_month_takes_all_the_room_and_gives_it_back() {
        let sheet = Sheet::of(5, [1280.0, 630.0]);
        assert_eq!(sheet.cell[1] * 5.0 + WEEKDAYS, 630.0);
        for week in 0..5 {
            assert_eq!(sheet.moved(week, 2, 630.0, 1.0), sheet.top(week), "zoomed out all are in their places");
        }
        assert_eq!(sheet.moved(2, 2, 630.0, 0.0), 0.0);
        assert!(sheet.moved(1, 2, 630.0, 0.0) + sheet.cell[1] <= 0.0, "those before are above the room");
        assert!(sheet.moved(3, 2, 630.0, 0.0) >= 630.0, "those after are below it");
    }

    #[test]
    fn a_day_shows_as_many_titles_as_fit() {
        let sheet = Sheet::of(5, [1280.0, 30.0 + 5.0 * 124.0]);
        assert_eq!([0, 1, 3, 4, 9].map(|count| sheet.shown(count)), [0, 1, 3, 2, 2]);
        assert_eq!(Sheet::of(6, [1280.0, 100.0]).cell[1], LOWEST);
    }
}
