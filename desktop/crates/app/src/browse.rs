//! All of a list as a grid that never ends, with what can narrow it.

use crate::card::{SHADOW, blank};
use crate::design::{BAR, Grid, PAGE_TITLE, color, title};
use crate::empty::{self, Empty};
use crate::scroll::{Scroll, Scrolls, scroll_bar, ways};
use crate::shelf::{Entry, title_card};
use crate::spinner::SMALL;
use crate::steer::{reach, steer};
use crate::store::{Progress, Store};
use crate::symbols;
use gpui::{Context, ElementId, Entity, EventEmitter, FocusHandle, SharedString, Window, div, prelude::*, px};
use polarity_backend::catalog::{AnimeShelf, List};
use polarity_backend::pictures::Fit;
use polarity_backend::title::Title;
use polarity_backend::tmdb::Shelf as Listed;
use polarity_backend::words::t;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::{GlassButton, GlassButtonEvent, GlassButtonSize, PresentationHost, Select, SelectOption, ValueChanged};

/// From the bar to the cards.
const HEADER: f32 = 78.0;
/// How long the list before stays while another one is asked for.
const PATIENCE: Duration = Duration::from_millis(700);
// In every language.
const ALL_GENRES: &str = "All genres";

type Titles = Rc<Vec<Rc<Title>>>;

pub struct Leave;

pub struct Browse {
    store: Entity<Store>,
    title: SharedString,
    list: List,
    scroll: Scroll,
    focus: FocusHandle,
    back: Entity<GlassButton>,
    order: Option<Entity<Select>>,
    genre: Option<Entity<Select>>,
    again: Entity<GlassButton>,
    /// Counts the lists that were chosen here, and the one that is seen of them.
    turn: usize,
    seen_turn: usize,
    titles: Titles,
    /// Until when the list before is seen, if the chosen one has not come.
    waits: Option<Instant>,
    prefetched: Option<(Range<usize>, usize, Fit)>,
}

impl EventEmitter<Leave> for Browse {}

// In every language.
const ORDERS: [(Listed, &str); 9] = [
    (Listed::Trending, "Trending"),
    (Listed::Popular, "Popular"),
    (Listed::New, "New"),
    (Listed::TopRated, "Top rated"),
    (Listed::Gems, "Hidden gems"),
    (Listed::Classics, "Classics"),
    (Listed::Short, "Short picks"),
    (Listed::Crossovers, "Genre blends"),
    (Listed::TimeCapsule, "Across the decades"),
];

const ANIME_ORDERS: [(AnimeShelf, &str); 5] = [
    (AnimeShelf::Popular, "Popular"),
    (AnimeShelf::Trending, "Trending"),
    (AnimeShelf::Season, "This season"),
    (AnimeShelf::Top, "Top rated"),
    (AnimeShelf::Movies, "Movies"),
];

impl Browse {
    pub fn new(
        title: SharedString,
        list: List,
        store: Entity<Store>,
        host: &Entity<PresentationHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let back = cx.new(|cx| GlassButton::symbol(symbols::BACK, t("Back"), cx).size(GlassButtonSize::Medium));
        cx.subscribe(&back, |_, _, event: &GlassButtonEvent, cx| {
            if *event == GlassButtonEvent::Pressed {
                cx.emit(Leave);
            }
        })
        .detach();
        let again = cx.new(|cx| GlassButton::title(t("Try Again"), cx));
        cx.subscribe(&again, |browse, _, event: &GlassButtonEvent, cx| {
            if *event == GlassButtonEvent::Pressed {
                let list = browse.list.clone();
                browse.store.update(cx, |store, cx| store.forget(|other| *other == list, cx));
            }
        })
        .detach();

        let mut select =
            |label: &'static str, options: Vec<SelectOption>, chosen: SharedString, cx: &mut Context<Self>| {
                let host = host.clone();
                cx.new(|cx| {
                    Select::new(host, label, options, window, cx).size(GlassButtonSize::Medium, cx).select(chosen, cx)
                })
            };
        let (mut order, mut genre) = (None, None);
        let genres = |names: Vec<&'static str>| {
            std::iter::once(ALL_GENRES).chain(names).map(|name| SelectOption::new(name, t(name))).collect::<Vec<_>>()
        };
        match &list {
            List::Titles { kind, shelf, genre: chosen } => {
                let hosted = store.read(cx).backend.core.indexer().hosted_cache_key().is_some();
                let options = ORDERS
                    .iter()
                    .filter(|(order, _)| hosted || !order.hosted_only())
                    .map(|(order, name)| {
                        let label = if *order == Listed::Short {
                            let minutes = if kind.name() == "movie" { 100 } else { 30 };
                            format!("{} · ≤ {}", t(name), polarity_backend::say!("{} min", minutes))
                        } else {
                            t(name).to_owned()
                        };
                        SelectOption::new(*name, label)
                    })
                    .collect();
                let now = ORDERS.iter().find(|(order, _)| order == shelf).map_or("Popular", |(_, name)| *name);
                order = Some(select(t("Order"), options, now.into(), cx));
                let names = polarity_backend::catalog::genres(*kind).to_vec();
                let now = chosen.clone().map_or(SharedString::from(ALL_GENRES), Into::into);
                genre = Some(select(t("Genre"), genres(names), now, cx));
            }
            List::AnimeGenre { genre: chosen, shelf } => {
                let options = ANIME_ORDERS.iter().map(|(_, name)| SelectOption::new(*name, t(name))).collect();
                let now = ANIME_ORDERS.iter().find(|(order, _)| order == shelf).map_or("Popular", |(_, name)| *name);
                order = Some(select(t("Order"), options, now.into(), cx));
                let options = crate::page::ANIME_GENRES.iter().map(|name| SelectOption::new(*name, t(name))).collect();
                genre = Some(select(t("Genre"), options, chosen.clone().into(), cx));
            }
            _ => {}
        }
        for chooser in [&order, &genre].into_iter().flatten() {
            cx.subscribe(chooser, |browse, _, _: &ValueChanged<SharedString>, cx| browse.choose(cx)).detach();
        }
        Self {
            store,
            title,
            list,
            scroll: Scroll::default(),
            focus: cx.focus_handle(),
            back,
            order,
            genre,
            again,
            turn: 0,
            seen_turn: 0,
            titles: Titles::default(),
            waits: None,
            prefetched: None,
        }
    }

    pub fn offset(&self) -> f64 {
        f64::from(self.scroll.offset(1.0))
    }

    pub fn key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let moved = steer(&mut self.scroll, key, &self.focus, window, cx);
        if moved {
            cx.notify();
        }
        moved
    }

    /// Goes to the list the menus say.
    fn choose(&mut self, cx: &mut Context<Self>) {
        let chosen =
            |select: &Option<Entity<Select>>| select.as_ref().and_then(|select| select.read(cx).selected().cloned());
        let (order, genre) = (chosen(&self.order), chosen(&self.genre));
        let genre = genre.filter(|genre| genre != ALL_GENRES);
        match &mut self.list {
            List::Titles { shelf, genre: own, .. } => {
                if let Some((order, _)) = ORDERS.iter().find(|(_, name)| order.as_deref() == Some(*name)) {
                    *shelf = *order;
                }
                *own = genre.as_ref().map(ToString::to_string);
                self.title = match (&genre, order) {
                    (Some(genre), _) => genre.clone(),
                    (None, Some(order)) => order,
                    (None, None) => return,
                };
            }
            List::AnimeGenre { genre: own, shelf } => {
                if let Some((order, _)) = ANIME_ORDERS.iter().find(|(_, name)| order.as_deref() == Some(*name)) {
                    *shelf = *order;
                }
                let Some(genre) = genre else { return };
                *own = genre.to_string();
                self.title = genre;
            }
            _ => {}
        }
        self.turn += 1;
        self.waits = Some(cx.background_executor().now() + PATIENCE);
        cx.spawn(async move |browse, cx| {
            cx.background_executor().timer(PATIENCE).await;
            browse.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
        self.prefetched = None;
        cx.notify();
    }
}

impl Scrolls for Browse {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

impl Render for Browse {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let grid = Grid::of(window.viewport_size().width.into());
        let now = cx.background_executor().now();
        let window_height = f32::from(window.viewport_size().height);
        let (titles, progress, more) = self.store.update(cx, |store, cx| {
            let listing = store.list(&self.list, cx);
            (listing.titles.clone(), listing.progress.clone(), listing.has_more())
        });
        let is_coming = titles.is_empty() && progress == Progress::Loading;
        // The list before stays for a moment, so that what is in both of them never goes.
        let holds = is_coming && self.seen_turn != self.turn && self.waits.is_some_and(|until| now < until);
        let waiting = is_coming && !holds;
        let (titles, more) = if holds { (self.titles.clone(), false) } else { (titles, more) };
        if !holds {
            if self.seen_turn != self.turn {
                self.scroll = Scroll::default();
            }
            (self.seen_turn, self.titles) = (self.turn, titles.clone());
        }
        let count = if waiting { grid.columns * 4 } else { titles.len() };
        let (top, row) = (BAR + HEADER, grid.row());
        let rows = count.div_ceil(grid.columns);
        let all = top + rows as f32 * row + if more { 60.0 } else { 20.0 };
        self.scroll.set_limit((all - window_height).max(0.0).into());
        if self.scroll.advance(now) {
            window.request_animation_frame();
        }
        let offset = self.scroll.offset(window.scale_factor());
        // The next page is asked for well before the end is seen.
        let need_more = more && f64::from(offset) + 2.0 * f64::from(window_height) > f64::from(all - window_height);
        let seen = grid.seen(count, offset - top, window_height);
        let next = seen.end.min(titles.len())..(seen.end + grid.columns).min(titles.len());
        let fit = crate::card::pixels(grid.card, window.scale_factor());
        let key = (next.clone(), titles.len(), fit);
        let need_prefetch =
            !next.is_empty() && !self.store.read(cx).is_resizing() && self.prefetched.as_ref() != Some(&key);
        if need_more || need_prefetch {
            self.store.update(cx, |store, cx| {
                if need_more {
                    store.more(&self.list, cx);
                }
                if need_prefetch {
                    for title in &titles[next] {
                        store.preload(&title.wide, fit, cx);
                    }
                }
            });
            if need_prefetch {
                self.prefetched = Some(key);
            }
        }
        let store = self.store.clone();
        let mut known = HashSet::new();
        let cards: Vec<(ElementId, _)> = seen
            .map(|index| {
                let [x, y] = grid.place(index);
                let place = div().absolute().left(px(x)).top(px(top + y - offset));
                let Some(title) = titles.get(index) else {
                    return (("blank", index).into(), place.child(blank(grid.card)));
                };
                let entry = Entry::of(title.clone());
                let card = place.child(title_card(&entry, grid.card, &store, window, cx));
                // A list can have a title twice.
                let key = if known.insert(entry.key.clone()) { entry.key.into() } else { ("again", index).into() };
                (key, card)
            })
            .collect();
        let words = match progress {
            Progress::Failed(words) => Some(Empty::failed(words).button(Some(self.again.clone()))),
            Progress::Ready if titles.is_empty() => Some(Empty::new(&empty::SCREEN, t("Nothing here"))),
            _ => None,
        };
        let turn = (self.seen_turn, words.is_some());
        let sorry =
            words.map(|words| ("sorry", div().absolute().inset_0().child(words.within(window_height, window, cx))));
        let choosers: Vec<_> =
            [&self.genre, &self.order].into_iter().flatten().map(|chooser| reach(chooser, window, cx)).collect();
        div()
            .id("browse")
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_scroll(cx.listener(|browse, event: &gpui::ScrollEvent, _, cx| {
                let ([_, down], exact) = ways(&event.delta);
                if browse.scroll.wheel(down, exact, cx.background_executor().now()) {
                    cx.notify();
                }
            }))
            .child(
                flow("list")
                    .absolute()
                    .inset_0()
                    .keeps_size()
                    .draws_beyond(SHADOW)
                    .turns_with(turn)
                    .items(cards)
                    .items(sorry),
            )
            .when(more && !waiting, |view| {
                view.child(
                    div()
                        .absolute()
                        .left_0()
                        .w_full()
                        .top(px(all - 56.0 - offset))
                        .flex()
                        .justify_center()
                        .child(SMALL.element(color(DynamicColor::SECONDARY_LABEL, window, cx))),
                )
            })
            .child(
                div()
                    .absolute()
                    .left(px(grid.margin))
                    .right(px(grid.margin))
                    .top(px(BAR + 14.0 - offset))
                    .h(px(PAGE_TITLE.line_height as f32))
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .child(reach(&self.back, window, cx))
                    .child(title("title", self.title.clone(), PAGE_TITLE))
                    .child(div().flex_1())
                    .children(choosers),
            )
            .child(scroll_bar(&mut self.scroll, [BAR, 6.0], window, cx))
    }
}
