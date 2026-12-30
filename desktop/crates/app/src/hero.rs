//! The large picture at the top of a page, with the light it throws on the page around it.

use crate::badges;
use crate::design::{
    BAR, BELOW_BAR, DISPLAY, Grid, HEADER_INSET, HEADER_LOGO, HERO_RADIUS, NAME_DROP, PAGE_TITLE, SHEET_INSET, begin,
    fade, glide, rounded, text_at,
};
use crate::go::Go;
use crate::sharp::{Sharp, covering};
use crate::steer::reach;
use crate::store::{Shown, Store};
use crate::{symbols, tv};
use gpui::{Context, Entity, Focusable as _, SharedString, Task, WeakEntity, Window, canvas, div, prelude::*, px};
use polarity_backend::badges::Badge;
use polarity_backend::catalog::List;
use polarity_backend::pictures::Fit;
use polarity_backend::title::{Kind, Title};
use polarity_backend::words::t;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::animation::{Animated, Spring, ease, ease_in_out};
use uiui::color::Color;
use uiui::geometry::{Affine, Point, Rect, Size, point, rect, size};
use uiui::glass::Appearance;
use uiui::layer::{Contents, ImageData, Layer};
use uiui::text::{Paragraph, TextStyle};
use uiui::{GlassButton, GlassButtonEvent, Zoom};

const MOST: usize = 7;
/// How long one title stays.
const STAY: Duration = Duration::from_secs(9);
/// How long it takes from one title to the next.
const CHANGE: f64 = 0.7;
/// And when somebody chose what it is about, and waits for it.
const CHOSEN: f64 = 0.3;
const INSET: f64 = 36.0;
/// How far the light reaches below the picture.
const GLOW: f32 = 110.0;
const DOT: f64 = 6.0;
const DOT_GAP: f64 = 8.0;
const LONG_DOT: f64 = 22.0;
/// A banner that was not drawn for this long is not on the page any more.
const GONE: Duration = Duration::from_millis(1500);

struct HeroText {
    title: Rc<Title>,
    room_bits: u64,
    lines: usize,
    is_tv: bool,
    has_logo: bool,
    writes_name: bool,
    name_width_bits: u64,
    scale_bits: u32,
    overview: Option<Rc<Paragraph>>,
    facts: Option<Rc<Paragraph>>,
    name: Option<Rc<Paragraph>>,
}

impl HeroText {
    fn matches(
        &self,
        title: &Rc<Title>,
        room_bits: u64,
        lines: usize,
        is_tv: bool,
        has_logo: bool,
        writes_name: bool,
        name_width_bits: u64,
        scale_bits: u32,
    ) -> bool {
        Rc::ptr_eq(&self.title, title)
            && self.room_bits == room_bits
            && self.lines == lines
            && self.is_tv == is_tv
            && self.has_logo == has_logo
            && self.writes_name == writes_name
            && self.name_width_bits == name_width_bits
            && self.scale_bits == scale_bits
    }
}

pub struct Hero {
    store: Entity<Store>,
    lists: Vec<List>,
    /// Cached featured titles and the source list `Rc`s they were picked from.
    picked: Vec<Rc<Title>>,
    picked_sources: Vec<Rc<Vec<Rc<Title>>>>,
    /// What is seen, and what was before it.
    now: Option<Rc<Title>>,
    before: Option<Rc<Title>>,
    /// What was on its way when `now` took its place, and how far it had come. It stays between the two.
    between: Option<(Rc<Title>, f64)>,
    /// How far `now` has come, from 0 to 1.
    part: f64,
    /// Of whom that is, as the store counts them.
    turns: usize,
    dots: Vec<Animated>,
    drawn: Option<Instant>,
    play: Entity<GlassButton>,
    details: Entity<GlassButton>,
    hovered: bool,
    turning: Option<Task<()>>,
    /// True after a timer requested a slide change until `render()` runs again; detects off-screen/inactive tabs.
    pending_render: bool,
    /// Cached button states to avoid redundant entity updates every frame.
    last_prominent: Option<bool>,
    last_button_opacity: Option<f64>,
    /// Last preloaded next-slide key `(title_id, extent_w, extent_h, scale, is_light)`.
    preloaded: Option<(String, u64, u64, u32, bool)>,
    /// Memoized shaped paragraphs for `before`, `between` and `now`.
    text_cache: [Option<HeroText>; 3],
    /// The first button gets the focus as soon as it is there.
    begins: bool,
    /// It was seen before there was a title.
    waited: bool,
    /// What is seen is from other lists, and goes once there is something from these.
    is_other: bool,
    /// How long the way to `now` takes, as whatever began it asked.
    takes: f64,
    sharp: Sharp,
    /// The sheet of its title grew out of it, and stands for it.
    lent: bool,
    /// Where it was painted, and when it was drawn last, for the sheet to go back to.
    spot: Rc<Cell<gpui::Bounds<gpui::Pixels>>>,
    asked: Option<Instant>,
    painted: Option<Rc<Painted>>,
    /// Hears of Details, which needs the window for the sheet to grow out of the banner.
    details_heard: Option<gpui::Subscription>,
}

impl Hero {
    pub fn new(lists: Vec<List>, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let play = cx.new(|cx| {
            GlassButton::title(t("Play"), cx).with_symbol(symbols::PLAY).prominent().appearance(Appearance::Dark)
        });
        let details =
            cx.new(|cx| GlassButton::title(t("Details"), cx).with_symbol(symbols::INFO).appearance(Appearance::Dark));
        cx.subscribe(&play, |hero, _, event: &GlassButtonEvent, cx| {
            if let (GlassButtonEvent::Pressed, Some(title)) = (event, hero.now.clone()) {
                hero.store.update(cx, |_, cx| cx.emit(Go::Play(title)));
            }
        })
        .detach();
        Self {
            store,
            lists,
            picked: Vec::new(),
            picked_sources: Vec::new(),
            now: None,
            before: None,
            between: None,
            part: 1.0,
            turns: 0,
            dots: Vec::new(),
            drawn: None,
            play,
            details,
            hovered: false,
            turning: None,
            pending_render: false,
            last_prominent: None,
            last_button_opacity: None,
            preloaded: None,
            text_cache: Default::default(),
            begins: false,
            waited: false,
            is_other: false,
            takes: CHANGE,
            sharp: Sharp::default(),
            lent: false,
            spot: Rc::default(),
            asked: None,
            painted: None,
            details_heard: None,
        }
    }

    /// Shows the sheet of the title that is seen, which grows out of the banner.
    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(title) = self.now.clone() else { return };
        let zoom = self.painted.as_ref().and_then(|painted| zoom(cx.weak_entity(), &title, painted, window, cx));
        self.store.update(cx, |_, cx| cx.emit(Go::Title(title, zoom.unwrap_or_else(Zoom::in_place))));
    }

    /// Shows titles of other lists.
    pub fn set_lists(&mut self, lists: Vec<List>, cx: &mut Context<Self>) {
        if self.lists != lists {
            self.lists = lists;
            self.picked_sources.clear();
            self.picked.clear();
            self.turning = None;
            self.is_other = self.now.is_some();
            cx.notify();
        }
    }

    pub fn begin(&mut self, cx: &mut Context<Self>) {
        self.begins = true;
        cx.notify();
    }

    pub fn has_focus(&self, window: &Window, cx: &gpui::App) -> bool {
        [&self.play, &self.details].iter().any(|button| button.focus_handle(cx).is_focused(window))
    }

    pub fn height(grid: &Grid, window: &Window, cx: &gpui::App) -> f32 {
        let tall = f32::from(window.viewport_size().height);
        if tv::is_on(cx) {
            // The next shelf looks out below it.
            return (tall * 0.72).max(300.0).round();
        }
        (tall * 0.56).min((grid.width - 2.0 * grid.margin) * 0.44).max(300.0).round()
    }

    /// The best titles of all lists, one from each in turn. Only those with something to look at.
    fn titles(&mut self, cx: &mut Context<Self>) -> Vec<Rc<Title>> {
        let lists = self.store.update(cx, |store, cx| {
            self.lists.iter().map(|list| store.list(list, cx).titles.clone()).collect::<Vec<_>>()
        });
        let unchanged = self.picked_sources.len() == lists.len()
            && self.picked_sources.iter().zip(&lists).all(|(old, new)| Rc::ptr_eq(old, new));
        if unchanged {
            return self.picked.clone();
        }
        let good = |title: &&Rc<Title>| !title.wide.is_empty() && title.overview.is_some();
        let mut rows: Vec<_> = lists.iter().map(|titles| titles.iter().filter(good)).collect();
        let mut picked: Vec<Rc<Title>> = Vec::with_capacity(MOST);
        while picked.len() < MOST {
            let before = picked.len();
            for row in &mut rows {
                if let Some(title) = row.next().filter(|_| picked.len() < MOST) {
                    picked.push(title.clone());
                }
            }
            if picked.len() == before {
                break;
            }
        }
        self.picked_sources = lists;
        self.picked = picked.clone();
        picked
    }

    fn show(&mut self, title: Rc<Title>, cx: &mut Context<Self>) {
        let is_back = self.between.is_none() && self.before.as_ref().is_some_and(|before| before.id == title.id);
        if self.part >= 1.0 || is_back {
            // Back to the one before, the other goes again from where it is.
            self.part = if is_back { 1.0 - self.part } else { 0.0 };
            self.before = self.now.replace(title);
            self.between = None;
            self.text_cache.swap(0, 2);
        } else {
            // What is seen stays below the next one as it is. One that was between them before is hardly seen.
            self.between = self.now.replace(title).map(|now| (now, self.part));
            self.text_cache.swap(1, 2);
            self.part = 0.0;
        }
        self.turning = None;
        cx.notify();
    }

    fn turn(&mut self, cx: &mut Context<Self>) {
        let titles = self.titles(cx);
        let at = self.now.as_ref().and_then(|now| titles.iter().position(|title| title.id == now.id));
        if let Some(next) = titles.get(at.map_or(0, |at| (at + 1) % titles.len().max(1))).cloned() {
            self.show(next, cx);
            self.takes = CHANGE;
        }
    }

    fn shape_side(
        slot: &mut Option<HeroText>,
        title: &Rc<Title>,
        has_logo: bool,
        writes_name: bool,
        extent: Size,
        is_tv: bool,
        window: &Window,
    ) -> (Option<Rc<Paragraph>>, Option<Rc<Paragraph>>, Option<Rc<Paragraph>>) {
        let room = (extent.width * 0.5).clamp(320.0, 560.0);
        let lines = if extent.height > 420.0 { 3 } else { 2 };
        let name_width = (extent.width * 0.6).max(room);
        let (room_bits, name_width_bits, scale_bits) =
            (room.to_bits(), name_width.to_bits(), crate::design::lettering(window));
        if let Some(cached) = slot.as_ref()
            && cached.matches(title, room_bits, lines, is_tv, has_logo, writes_name, name_width_bits, scale_bits)
        {
            return (cached.overview.clone(), cached.facts.clone(), cached.name.clone());
        }
        let overview = title.overview.as_ref().map(|text| {
            let shared = SharedString::from(text.clone());
            Rc::new(crate::design::paragraph(&shared, TextStyle::new(15.0, 21.0), room, lines, window))
        });
        let mut parts: Vec<String> = Vec::with_capacity(6);
        if is_tv {
            parts.push(if title.kind == Kind::Movie { t("Movie") } else { t("Show") }.to_owned());
        }
        if let Some(year) = title.year {
            parts.push(year.to_string());
        }
        for genre in title.genres.iter().take(3) {
            parts.push(t(genre).to_owned());
        }
        if let Some(rating) = title.rating {
            parts.push(format!("{rating:.1} / 10"));
        }
        let facts = (!parts.is_empty()).then(|| {
            let line = SharedString::from(polarity_backend::words::joined(&parts, "  ·  "));
            Rc::new(crate::design::paragraph(
                &line,
                TextStyle::FOOTNOTE.weight(gpui::FontWeight::MEDIUM),
                room,
                1,
                window,
            ))
        });
        let name = (!has_logo && writes_name).then(|| {
            let shared = SharedString::from(title.name.clone());
            Rc::new(crate::design::paragraph(&shared, DISPLAY, name_width, 2, window))
        });
        *slot = Some(HeroText {
            title: title.clone(),
            room_bits,
            lines,
            is_tv,
            has_logo,
            writes_name,
            name_width_bits,
            scale_bits,
            overview: overview.clone(),
            facts: facts.clone(),
            name: name.clone(),
        });
        (overview, facts, name)
    }
}

/// What is painted of one title.
struct Side {
    art: Option<(Rc<ImageData>, f64)>,
    /// The same in another size, below it, and how far it is covered.
    below: Option<(Rc<ImageData>, f64)>,
    wash: Option<(Rc<ImageData>, f64)>,
    logo: Option<Rc<ImageData>>,
    overview: Option<Rc<Paragraph>>,
    facts: Option<Rc<Paragraph>>,
    name: Option<Rc<Paragraph>>,
    badge: Option<(Badge, f64)>,
    /// How much of the picture and of the words is seen.
    seen: f64,
    words: f64,
}

impl Render for Hero {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.pending_render = false;
        let grid = self.store.read(cx).grid.unwrap_or_else(|| Grid::of(window.viewport_size().width.into()));
        let (height, is_tv) = (Self::height(&grid, window, cx), tv::is_on(cx));
        // Light in place of the tint marks the button that is pressed next there.
        let prominent = !is_tv;
        if self.last_prominent != Some(prominent) {
            self.last_prominent = Some(prominent);
            self.play.update(cx, |play, cx| play.set_prominent(prominent, cx));
        }
        let extent = size(f64::from(grid.width - 2.0 * grid.margin), height.into());
        let now = cx.background_executor().now();
        let turns = self.store.read(cx).turns;
        if std::mem::replace(&mut self.turns, turns) != turns {
            (self.now, self.before, self.between) = (None, None, None);
            self.picked_sources.clear();
            self.picked.clear();
            self.preloaded = None;
            self.text_cache = Default::default();
        }
        let titles = self.titles(cx);
        // The newest of what is known about the title that is seen, such as its logo.
        let known = |shown: &mut Rc<Title>| {
            if let Some(title) = titles.iter().find(|title| title.id == shown.id) {
                *shown = title.clone();
            }
        };
        let between = self.between.as_mut().map(|(title, _)| title);
        self.now.iter_mut().chain(self.before.as_mut()).chain(between).for_each(known);
        if self.is_other
            && let Some(first) = titles.first().cloned()
        {
            self.is_other = false;
            if self.now.as_ref().is_none_or(|now| now.id != first.id) {
                self.show(first, cx);
                self.takes = CHOSEN;
            }
        }
        if self.now.is_none()
            && let Some(first) = titles.first().cloned()
        {
            self.now = Some(first);
            self.before = None;
            self.turning = None;
            self.part = if std::mem::take(&mut self.waited) {
                0.0
            } else {
                // All of it is there as the page comes.
                1.0
            };
        }
        self.waited |= self.now.is_none();
        let still = cx.reduce_motion();
        let time = self.drawn.map_or(0.0, |drawn| now.saturating_duration_since(drawn).as_secs_f64().min(0.05));
        self.part = if still { 1.0 } else { (self.part + time / self.takes).min(1.0) };
        let part = self.part;
        // The words of each follow it, also when it is left on its way.
        let mut words = |title: Option<&Rc<Title>>, to: f64| match title {
            Some(title) => {
                crate::design::glide_with(format!("words {}", title.id), to, uiui::flow::opens(), window, cx)
                    .clamp(0.0, 1.0)
            }
            None => 0.0,
        };
        let words = [
            words(self.before.as_ref(), 0.0),
            words(self.between.as_ref().map(|(title, _)| title), 0.0),
            words(self.now.as_ref(), f64::from(u8::from(part >= 0.42))),
        ];
        let mut moves = part < 1.0 || words[0] > 0.0 || words[1] > 0.0;
        if !moves {
            self.between = None;
            self.before = None;
        }
        let scale = window.scale_factor();
        let fit = crate::card::pixels(extent, scale);
        let logo_fit = Fit::Logo {
            width: ((extent.width * 0.42).min(430.0) * f64::from(scale)) as u32,
            height: ((extent.height * 0.3).min(130.0) * f64::from(scale)) as u32,
        };
        let is_light = crate::design::appearance(window, cx) == Appearance::Light;
        let wash_fit = Fit::Wash { is_light };
        let faded = |shown: &Shown, time: f64, moves: &mut bool| match shown {
            Shown::Ready { data, since } => {
                let part = (now.saturating_duration_since(*since).as_secs_f64() / time).min(1.0);
                *moves |= part < 1.0;
                Some((data.clone(), if still { 1.0 } else { ease(part) }))
            }
            _ => None,
        };
        let mut told = |title: Option<&Rc<Title>>| {
            let title = title?;
            let badge = self.store.update(cx, |store, cx| store.badge(title, cx));
            // One that is heard of later fades in.
            let seen = glide(format!("badge {}", title.id), f64::from(u8::from(badge.is_some())), window, cx);
            badge.map(|badge| (badge, seen.clamp(0.0, 1.0)))
        };
        let badges =
            [told(self.before.as_ref()), told(self.between.as_ref().map(|(title, _)| title)), told(self.now.as_ref())];
        let store = &self.store;
        let build_side = |slot: &mut Option<HeroText>,
                          title: &Rc<Title>,
                          seen: f64,
                          words: f64,
                          badge: Option<(Badge, f64)>,
                          moves: &mut bool,
                          cx: &mut Context<Self>| {
            let (art_shown, wash_shown, logo_shown, looking) = store.update(cx, |store, cx| {
                let looking = store.look_up(title, cx);
                let art = store.first_picture(&title.wide, fit, cx);
                let wash = store.first_picture(&title.wide, wash_fit, cx);
                let logo = title.logo.as_ref().map_or(Shown::Missing, |logo| store.picture(logo, logo_fit, cx));
                (art, wash, logo, looking)
            });
            let art = faded(&art_shown, 0.35, moves);
            let wash = faded(&wash_shown, 0.8, moves);
            let logo = logo_shown.data().cloned();
            let writes_name = matches!(logo_shown, Shown::Missing) && !looking;
            let (overview, facts, name) =
                Self::shape_side(slot, title, logo.is_some(), writes_name, extent, is_tv, window);
            Side { art, below: None, wash, logo, overview, facts, name, badge, seen, words }
        };
        let [before_slot, between_slot, now_slot] = &mut self.text_cache;
        let mut sides = Vec::with_capacity(3);
        if let Some(before) = self.before.clone() {
            sides.push(build_side(before_slot, &before, 1.0, words[0], badges[0], &mut moves, cx));
        }
        if let Some((between, left)) = self.between.clone() {
            sides.push(build_side(between_slot, &between, ease_in_out(left), words[1], badges[1], &mut moves, cx));
        }
        if let Some(title) = self.now.clone() {
            sides.push(build_side(now_slot, &title, ease_in_out(part), words[2], badges[2], &mut moves, cx));
        }
        if let (Some(title), Some(side)) = (&self.now, sides.last_mut())
            && let Some((art, _)) = &side.art
        {
            side.below = self.sharp.over(&title.id, art, now);
            moves |= side.below.is_some();
        }
        // The next one is there before its turn.
        let at = self.now.as_ref().and_then(|now| titles.iter().position(|title| title.id == now.id));
        if let Some(at) = at
            && part >= 1.0
            && titles.len() > 1
        {
            let next = &titles[(at + 1) % titles.len()];
            let key = (next.id.clone(), extent.width.to_bits(), extent.height.to_bits(), scale.to_bits(), is_light);
            if self.preloaded.as_ref() != Some(&key) && !self.store.read(cx).is_resizing() {
                self.store.update(cx, |store, cx| {
                    store.look_up(next, cx);
                    store.preload(&next.wide, fit, cx);
                    store.preload(&next.wide, wash_fit, cx);
                    if let Some(logo) = &next.logo {
                        store.preload_url(logo, logo_fit, cx);
                    }
                });
                self.preloaded = Some(key);
            }
            let is_watched = self.store.read(cx).is_watched;
            if !still && is_watched && !self.hovered && !self.lent {
                if self.turning.is_none() && self.store.read(cx).backend.core.settings().hero_autoplay {
                    self.turning = Some(cx.spawn(async move |hero, cx| {
                        cx.background_executor().timer(STAY).await;
                        hero.update(cx, |hero, cx| {
                            hero.turning = None;
                            let store = hero.store.read(cx);
                            // Stop while hovered, hidden, unmounted, or when autoplay is turned off.
                            if hero.hovered
                                || hero.pending_render
                                || !store.is_watched
                                || !store.backend.core.settings().hero_autoplay
                            {
                                return;
                            }
                            hero.pending_render = true;
                            hero.turn(cx);
                        })
                        .ok();
                    }));
                }
            } else {
                self.turning = None;
            }
        } else {
            self.turning = None;
        }

        self.dots.resize(titles.len(), Animated::default());
        for (index, dot) in self.dots.iter_mut().enumerate() {
            dot.target = if Some(index) == at { 1.0 } else { 0.0 };
            dot.advance(Spring::from_response(0.35, 0.9), time);
            moves |= dot.settle(0.01, 0.05);
        }
        self.drawn = moves.then_some(now);
        if moves {
            window.request_animation_frame();
        }

        let dot_count = if titles.len() > 1 { titles.len().min(MOST) } else { 0 };
        let mut dot_values = [0.0; MOST];
        let mut dot_widths = [0.0; MOST];
        let mut all_width = 0.0;
        for index in 0..dot_count {
            let on = self.dots[index].value.clamp(0.0, 1.0);
            let width = DOT + (LONG_DOT - DOT) * on;
            dot_values[index] = on;
            dot_widths[index] = width;
            all_width += width;
        }
        all_width += DOT_GAP * dot_count.saturating_sub(1) as f64;
        // They are at the end of the picture, and the first is where one begins to read.
        let is_mirrored = gpui::is_right_to_left();
        let mut x = extent.width - INSET - all_width;
        let mut marks = Vec::with_capacity(dot_count);
        let mut touchable = Vec::with_capacity(dot_count);
        for index in 0..dot_count {
            let width = dot_widths[index];
            let from = if is_mirrored { extent.width - x - width } else { x };
            let place = rect(from, extent.height - INSET - DOT, width, DOT);
            x += width + DOT_GAP;
            marks.push((place, dot_values[index]));
            let title = titles[index].clone();
            touchable.push(
                div()
                    .id(("dot", index))
                    .absolute()
                    .physical()
                    .left(px(place.min_x() as f32 - 4.0))
                    .top(px(place.min_y() as f32 - 10.0))
                    .w(px(place.size.width as f32 + 8.0))
                    .h(px(DOT as f32 + 20.0))
                    .role(gpui::Role::Button)
                    .aria_label(title.name.clone())
                    .on_click(cx.listener(move |hero, _, _, cx| {
                        // The title that is shown already stays as it is, also on its way in.
                        if hero.now.as_ref().is_some_and(|now| now.id == title.id) {
                            cx.stop_propagation();
                            return;
                        }
                        hero.show(title.clone(), cx);
                        hero.takes = CHOSEN;
                        cx.stop_propagation();
                    })),
            );
        }
        let has_title = self.now.is_some();
        // Its buttons are not on the picture that the sheet grows out of, and come again after it.
        let ready = glide("ready", f64::from(u8::from(has_title && !self.lent)), window, cx).clamp(0.0, 1.0);
        let ready = if self.lent { 0.0 } else { ready };
        if self.details_heard.is_none() {
            let heard = cx.subscribe_in(&self.details, window, |hero, _, event: &GlassButtonEvent, window, cx| {
                if let GlassButtonEvent::Pressed = event {
                    hero.open(window, cx);
                }
            });
            self.details_heard = Some(heard);
        }
        if self.last_button_opacity.is_none_or(|last| (last - ready).abs() > 1e-4) {
            self.last_button_opacity = Some(ready);
            for button in [&self.play, &self.details] {
                button.update(cx, |button, cx| button.set_opacity(ready, cx));
            }
        }
        if has_title && std::mem::take(&mut self.begins) {
            let focus = self.play.focus_handle(cx);
            cx.on_next_frame(window, move |_, window, cx| {
                window.focus(&focus, cx);
                window.show_focus();
                cx.notify();
            });
        }
        let edge = is_tv.then(|| if self.has_focus(window, cx) { 0.42 } else { 0.14 });
        let painted = Rc::new(Painted { sides, dots: marks, extent });
        self.painted = Some(painted.clone());
        self.asked = Some(now);
        let (spot, lent) = (self.spot.clone(), self.lent);
        div()
            .relative()
            .w_full()
            .h(px(height))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        spot.set(bounds);
                        paint(&painted, edge, lent, bounds, window, cx);
                    },
                )
                .absolute()
                .top_0()
                .left(px(grid.margin))
                .w(px(extent.width as f32))
                .h_full(),
            )
            .child(
                div()
                    .id("hero")
                    .absolute()
                    .top_0()
                    .left(px(grid.margin))
                    .w(px(extent.width as f32))
                    .h_full()
                    .on_hover(cx.listener(|hero, hovered, _, cx| {
                        let hovered = *hovered;
                        if hero.hovered != hovered {
                            hero.hovered = hovered;
                            if hovered {
                                hero.turning = None;
                            } else if hero.turning.is_none() {
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(|hero, _, window, cx| hero.open(window, cx)))
                    .children(touchable)
                    .when(has_title, |view| {
                        view.child(
                            div()
                                .id("hero buttons")
                                .absolute()
                                .left(px(INSET as f32))
                                .bottom(px(INSET as f32 - 4.0))
                                .flex()
                                .gap(px(12.0))
                                .on_click(|_, _, cx| cx.stop_propagation())
                                .child(reach(&self.play, window, cx))
                                .child(reach(&self.details, window, cx)),
                        )
                    }),
            )
    }
}

fn picture(data: &Rc<ImageData>, frame: Rect, opacity: f64) -> Layer {
    let layer = Layer::new();
    layer.set_frame(frame);
    layer.set_contents(Contents::Image { data: data.clone(), tint: None });
    layer.set_opacity(opacity);
    layer
}

/// What was painted of the banner last.
struct Painted {
    sides: Vec<Side>,
    dots: Vec<(Rect, f64)>,
    extent: Size,
}

/// Only the light around the banner stays on the page while it is `lent` to a sheet.
fn paint(
    painted: &Painted,
    edge: Option<f32>,
    lent: bool,
    bounds: gpui::Bounds<gpui::Pixels>,
    window: &mut Window,
    cx: &gpui::App,
) {
    let Painted { sides, dots, extent } = painted;
    let (extent, appearance) = (*extent, crate::design::appearance(window, cx));
    let whole = Rect::from_size(extent);
    let root = Layer::new();
    root.set_frame(whole);
    let across = f64::from(f32::from(window.viewport_size().width));
    let above = f64::from(BAR + BELOW_BAR);
    let light = if appearance == Appearance::Dark { 0.62 } else { 0.78 };
    for side in sides {
        if let Some((wash, part)) = &side.wash {
            let frame =
                rect(-f64::from(f32::from(bounds.origin.x)), -above, across, extent.height + above + f64::from(GLOW));
            root.add_sublayer(&picture(wash, frame, light * part * side.seen));
        }
    }
    let [hero, clip] = rounded(whole, HERO_RADIUS);
    clip.set_background(uiui::colors::DynamicColor::QUATERNARY_SYSTEM_FILL.resolve(appearance));
    if !lent {
        root.add_sublayer(&hero);
    }
    for side in sides {
        for (art, seen) in arts(side) {
            clip.add_sublayer(&picture(art, covering(art, whole), seen));
        }
    }
    let shaded = sides.iter().filter_map(|side| Some(side.art.as_ref()?.1 * side.seen)).fold(0.0, f64::max);
    if shaded > 0.0 {
        clip.add_sublayer(&shade(extent, shaded));
    }
    for side in sides {
        let (words, ..) = words(side, !dots.is_empty(), extent, window, cx);
        words.set_opacity(side.words);
        clip.add_sublayer(&words);
    }
    for (place, on) in dots {
        clip.add_sublayer(&dot(*place, *on));
    }
    uiui::paint(&root, bounds.origin, gpui::Bounds::new(Default::default(), window.viewport_size()), window);
    if let Some(edge) = edge.filter(|_| !lent) {
        let (white, radius) = (gpui::white().opacity(edge), px(HERO_RADIUS as f32));
        window.paint_quad(gpui::quad(
            bounds,
            radius,
            gpui::transparent_black(),
            px(1.5),
            white,
            gpui::BorderStyle::Solid,
        ));
    }
}

/// The picture of a title, and how much of it is seen, the smaller one below while the sharp one comes.
fn arts(side: &Side) -> Vec<(&Rc<ImageData>, f64)> {
    let Some((art, part)) = &side.art else { return Vec::new() };
    let seen = part * side.seen;
    match &side.below {
        Some((below, covered)) => vec![(below, seen), (art, seen * covered)],
        None => vec![(art, seen)],
    }
}

/// The dark below the words.
fn shade(extent: Size, shaded: f64) -> Layer {
    let layer = Layer::new();
    layer.set_frame(Rect::from_size(extent));
    let clear = Color::BLACK.with_alpha(0.0);
    layer.add_sublayer(&fade(
        rect(0.0, extent.height * 0.3, extent.width, extent.height * 0.7),
        clear,
        Color::BLACK.with_alpha(0.72 * shaded as f32),
    ));
    let (start, x) = if gpui::is_right_to_left() { (1.0, extent.width * 0.3) } else { (0.0, 0.0) };
    let below = Layer::new();
    below.set_frame(rect(x, 0.0, extent.width * 0.7, extent.height));
    below.set_contents(Contents::Gradient {
        colors: [Color::BLACK.with_alpha(0.62 * shaded as f32), clear],
        start: point(start, 0.5),
        end: point(1.0 - start, 0.5),
    });
    layer.add_sublayer(&below);
    layer
}

fn dot(place: Rect, on: f64) -> Layer {
    let dot = Layer::new();
    dot.set_frame(place);
    dot.set_corner_radius(DOT / 2.0);
    dot.set_background(Color::WHITE.with_alpha(0.38 + 0.57 * on as f32));
    dot
}

/// How large a logo is drawn in some room. It is never larger than it is.
fn logo_size(logo: &ImageData, room: [f64; 2], window: &Window) -> Size {
    let scale = f64::from(window.scale_factor());
    let own = size(f64::from(logo.width) / scale, f64::from(logo.height) / scale);
    let fits = (room[0] / own.width).min(room[1] / own.height).min(1.0);
    size(own.width * fits, own.height * fits)
}

/// The words on the banner, and the layer in them with its logo or its name, whose lower corner, where one begins
/// to read, is at the point.
fn words(side: &Side, has_dots: bool, extent: Size, window: &Window, cx: &gpui::App) -> (Layer, Layer, Point) {
    let layer = Layer::new();
    layer.set_frame(Rect::from_size(extent));
    if let Some((badge, seen)) = side.badge {
        let above = if has_dots { DOT + 18.0 } else { 0.0 };
        let top = extent.height - INSET - above - badges::HIGH;
        if let Some(plate) = badges::plate(badge, extent.width, INSET, top, false, window, cx) {
            plate.set_opacity(seen);
            layer.add_sublayer(&plate);
        }
    }
    // From the buttons upwards.
    let mut bottom = extent.height - INSET + 4.0 - 44.0 - 20.0;
    if let Some(text) = &side.overview {
        bottom -= text.line_count() as f64 * 21.0;
        layer.add_sublayer(&text_at(
            text,
            begin(INSET, text.width(), extent.width),
            bottom,
            Color::WHITE.with_alpha(0.92),
            window,
        ));
        bottom -= 8.0;
    }
    if let Some(text) = &side.facts {
        bottom -= 18.0;
        layer.add_sublayer(&text_at(
            text,
            begin(INSET, text.width(), extent.width),
            bottom,
            Color::WHITE.with_alpha(0.78),
            window,
        ));
        bottom -= 14.0;
    }
    let name = Layer::new();
    name.set_frame(Rect::from_size(extent));
    name.set_anchor_point(point(0.0, 0.0));
    name.set_position(point(0.0, 0.0));
    layer.add_sublayer(&name);
    let mut corner = point(begin(INSET, 0.0, extent.width), bottom);
    if let Some(logo) = &side.logo {
        let own = logo_size(logo, [(extent.width * 0.42).min(430.0), (extent.height * 0.3).min(130.0)], window);
        name.add_sublayer(&picture(
            logo,
            rect(begin(INSET, own.width, extent.width), bottom - own.height, own.width, own.height),
            1.0,
        ));
    } else if let Some(text) = &side.name {
        let height = text.line_count() as f64 * DISPLAY.line_height;
        corner = point(begin(INSET - 2.0, 0.0, extent.width), bottom + 6.0);
        name.add_sublayer(&text_at(
            text,
            begin(INSET - 2.0, text.width(), extent.width),
            bottom - height + 6.0,
            Color::WHITE,
            window,
        ));
    }
    layer.set_transform(Affine::translation(0.0, 0.0));
    (layer, name, corner)
}

/// The banner for the sheet of its title to grow out of, as long as it shows only that one. Its picture becomes the
/// one at the top of the sheet, and its logo or name goes to its place there, while the rest of it fades.
fn zoom(hero: WeakEntity<Hero>, title: &Rc<Title>, painted: &Painted, window: &Window, cx: &gpui::App) -> Option<Zoom> {
    let [side] = painted.sides.as_slice() else { return None };
    let Painted { dots, extent, .. } = painted;
    let extent = *extent;
    let whole = Rect::from_size(extent);
    // In the points of the banner, which is seen this much smaller on the sheet.
    let header = crate::design::header(window);
    let larger = header.width / extent.width;
    let high = header.height / larger;
    let layer = Layer::new();
    layer.set_frame(whole);
    let ground = Layer::new();
    ground.set_frame(whole);
    ground.set_background(uiui::colors::DynamicColor::QUATERNARY_SYSTEM_FILL.resolve(Appearance::Dark));
    layer.add_sublayer(&ground);
    let arts: Vec<_> = arts(side)
        .into_iter()
        .map(|(art, seen)| {
            let picture = picture(art, covering(art, whole), seen);
            layer.add_sublayer(&picture);
            (picture, art.clone())
        })
        .collect();
    // The dark of the sheet comes as that of the banner goes.
    let named = side.logo.is_none() && side.name.is_some();
    let dark = crate::card::shade(size(extent.width, high), f64::from(u8::from(named)));
    dark.set_opacity(0.0);
    layer.add_sublayer(&dark);
    let face = Layer::new();
    face.set_frame(whole);
    let shaded = side.art.as_ref().map_or(0.0, |(_, part)| *part);
    let shade = shade(extent, shaded);
    shade.set_anchor_point(point(0.0, 0.0));
    shade.set_position(point(0.0, 0.0));
    face.add_sublayer(&shade);
    let (words, name, corner) = words(side, !dots.is_empty(), extent, window, cx);
    name.remove_from_superlayer();
    face.add_sublayer(&words);
    for (place, on) in dots {
        face.add_sublayer(&dot(*place, *on));
    }
    layer.add_sublayer(&face);
    layer.add_sublayer(&name);
    let lower = if side.logo.is_some() { HEADER_INSET } else { HEADER_INSET - NAME_DROP };
    let to = point(begin(SHEET_INSET.into(), 0.0, header.width) / larger, (header.height - lower) / larger);
    let [begins, ends] = match (&side.logo, &side.name) {
        (Some(logo), _) => {
            let own = logo_size(logo, [(extent.width * 0.42).min(430.0), (extent.height * 0.3).min(130.0)], window);
            [1.0, logo_size(logo, HEADER_LOGO, window).width / own.width / larger]
        }
        (None, Some(_)) => {
            // From here on it is written in the letters of the sheet.
            let room = header.width - 2.0 * f64::from(SHEET_INSET);
            let text = crate::design::paragraph(&SharedString::from(title.name.clone()), PAGE_TITLE, room, 2, window);
            name.sublayers().iter().for_each(Layer::remove_from_superlayer);
            let top = corner.y - text.line_count() as f64 * PAGE_TITLE.line_height;
            let left = if gpui::is_right_to_left() { corner.x - text.width() } else { corner.x };
            name.add_sublayer(&text_at(&text, left, top, Color::WHITE, window));
            [DISPLAY.size / PAGE_TITLE.size, 1.0 / larger]
        }
        (None, None) => [1.0, 1.0 / larger],
    };
    let sheet = size(crate::design::sheet_width(window).into(), crate::design::sheet_height(window).into());
    let (id, lends) = (title.id.clone(), hero.clone());
    let zoom = Zoom::new(
        layer,
        HERO_RADIUS,
        move |cx| {
            let hero = hero.upgrade()?;
            let hero = hero.read(cx);
            let now = cx.background_executor().now();
            let is_there = hero.asked.is_some_and(|asked| now.saturating_duration_since(asked) < GONE);
            let spot = hero.spot.get();
            (is_there && hero.now.as_ref().is_some_and(|now| now.id == id) && !spot.is_empty()).then_some(spot)
        },
        move |lent, cx| {
            lends
                .update(cx, |hero, cx| {
                    if hero.lent != lent {
                        hero.lent = lent;
                        cx.notify();
                    }
                })
                .ok();
        },
    );
    Some(zoom.following(move |way, _, scrolled| {
        let mix = |from: f64, to: f64| from + (to - from) * way;
        // It fills the sheet until that is higher than its own picture. It is cut as that one is, never stretched.
        let seen = mix(extent.height, sheet.height) / mix(extent.width, sheet.width) * extent.width;
        let cut = rect(0.0, 0.0, extent.width, seen.min(high.max(extent.height)));
        ground.set_frame(cut);
        shade.set_transform(Affine::scale(1.0, cut.size.height / extent.height));
        for (picture, art) in &arts {
            picture.set_frame(covering(art, cut));
        }
        // The words are gone before the logo or the name comes to them.
        let goes = ease_in_out((way / 0.35).min(1.0));
        face.set_opacity(1.0 - goes);
        dark.set_opacity(goes);
        let part = mix(begins, ends);
        name.set_transform(Affine::scale(part, part));
        name.set_position(point(
            mix(corner.x, to.x) - corner.x * part,
            mix(corner.y, to.y - scrolled / larger) - corner.y * part,
        ));
    }))
}
