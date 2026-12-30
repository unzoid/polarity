//! What is found for some words, in films, shows and anime. Without words, what was searched for before and
//! what might be liked.

use crate::board::{self, Letter, board};
use crate::design::{BAR, Grid, HEADING_GAP, SECTION_GAP, TITLE, Turns, color, glide, heading};
use crate::empty::{self, Empty};
use crate::quiet::{self, chip};
use crate::scroll::{Scroll, Scrolls, scroll_bar, ways};
use crate::shelf::{Content, Shelf};
use crate::steer::steer;
use crate::store::{Progress, Store};
use gpui::{
    Context, ElementId, Entity, EventEmitter, FocusHandle, MouseButton, SharedString, Window, div, prelude::*, px,
};
use polarity_backend::catalog::{AnimeShelf, List};
use polarity_backend::say;
use polarity_backend::smart::{describes, is_like};
use polarity_backend::title::Kind;
use polarity_backend::tmdb::Shelf as Listed;
use polarity_backend::words::t;
use std::cell::Cell;
use std::rc::Rc;
use uiui::Symbol;
use uiui::colors::DynamicColor;
use uiui::flow::flow;

/// Words that were searched for before are wanted once more.
pub struct Again(pub String);

impl EventEmitter<Again> for Search {}

/// A letter was pressed on the keyboard of the page.
pub struct Wrote(pub Letter);

impl EventEmitter<Wrote> for Search {}

type ListStamp = (usize, usize, bool);

pub struct Search {
    store: Entity<Store>,
    words: String,
    /// The four search lists corresponding to `shelves`.
    lists: [List; 4],
    /// What fits a description, and then what has such a name.
    shelves: [Entity<Shelf>; 4],
    shelf_keys: [SharedString; 4],
    /// What is there before anything is typed.
    liked: Vec<Entity<Shelf>>,
    liked_contents: Vec<Content>,
    liked_keys: Vec<SharedString>,
    /// Cached recent searches, refreshed when opening or forgetting.
    known: Vec<String>,
    describes_cache: Cell<Option<(ListStamp, ListStamp, bool)>>,
    /// What was known last about whether the words describe something.
    described: Cell<bool>,
    scroll: Scroll,
    focus: FocusHandle,
    /// Around the letters, for those who have no keyboard.
    letters: FocusHandle,
    has_letters: bool,
    /// Which of the shelves had anything. That stays until something else was found.
    had: [bool; 4],
    /// What was said about nothing being found.
    told: SharedString,
    told_for: Option<String>,
    /// Whether that is that nothing was found. It stays until something else is told, as the words do.
    tells_nothing: bool,
    turns: Turns,
    /// Only one of the shelves has anything, so it has the whole page.
    is_alone: bool,
}

fn lists_of(words: &str) -> [List; 4] {
    let of = |kind| List::Search { kind, words: words.to_owned() };
    [List::Described(words.to_owned()), of(Kind::Movie), of(Kind::Series), List::AnimeSearch(words.to_owned())]
}

impl Search {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let lists = lists_of("");
        let mut shelf = |title: &'static str, list: &List| {
            cx.new(|cx| Shelf::new(title, Content::List(list.clone()), store.clone(), cx).without_page().keeps_last())
        };
        let shelves = [
            shelf(t("Best matches"), &lists[0]),
            shelf(t("Movies"), &lists[1]),
            shelf(t("Shows"), &lists[2]),
            shelf(t("Anime"), &lists[3]),
        ];
        let shelf_keys = shelves.each_ref().map(|shelf| SharedString::from(shelf.entity_id().to_string()));
        Self {
            store,
            words: String::new(),
            lists,
            shelves,
            shelf_keys,
            liked: Vec::new(),
            liked_contents: Vec::new(),
            liked_keys: Vec::new(),
            known: Vec::new(),
            describes_cache: Cell::new(None),
            described: Cell::new(false),
            scroll: Scroll::default(),
            focus: cx.focus_handle(),
            letters: cx.focus_handle(),
            has_letters: false,
            had: [true; 4],
            told: SharedString::default(),
            told_for: None,
            tells_nothing: false,
            turns: Turns::default(),
            is_alone: false,
        }
    }

    /// Whether one of the letters has the focus.
    pub fn is_writing(&self, window: &Window, cx: &gpui::App) -> bool {
        self.has_letters && self.letters.contains_focused(window, cx)
    }

    pub fn show_letters(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.has_letters = shown;
        cx.notify();
    }

    /// Begins anew, with what might be liked now.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        self.set_words("", cx);
        self.scroll = Scroll::default();
        let last = self.store.read(cx).going().iter().find_map(|entry| {
            let imdb = entry.title.imdb.clone()?;
            Some((say!("Because you watched {}", entry.title.name), List::Similar { kind: entry.title.kind, imdb }))
        });
        let trending = |kind| List::Titles { kind, shelf: Listed::Trending, genre: None };
        let always = [
            (t("Trending movies").to_owned(), trending(Kind::Movie)),
            (t("Trending shows").to_owned(), trending(Kind::Series)),
            (t("Trending anime").to_owned(), List::Anime(AnimeShelf::Trending)),
        ];
        let store = self.store.clone();
        let mut liked = Vec::new();
        let mut liked_contents = Vec::new();
        let mut liked_keys = Vec::new();
        for (title, list) in last.into_iter().chain(always) {
            let content = Content::List(list);
            let shelf = cx.new(|cx| Shelf::new(title, content.clone(), store.clone(), cx).without_page());
            liked_keys.push(SharedString::from(shelf.entity_id().to_string()));
            liked_contents.push(content);
            liked.push(shelf);
        }
        self.liked = liked;
        self.liked_contents = liked_contents;
        self.liked_keys = liked_keys;
        self.known = self.store.read(cx).backend.memory().searches.clone();
        let catalog = self.store.read(cx).backend.catalog.clone();
        self.store.read(cx).backend.spawn(async move { catalog.learn_to_describe().await });
        cx.notify();
    }

    /// What was searched for before, each to be searched for again or forgotten.
    fn recent(&self, words: &[String], margin: f32, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let hover = color(DynamicColor::SYSTEM_FILL, window, cx);
        let chips: Vec<_> = words
            .iter()
            .map(|words| {
                let (again, gone) = (words.clone(), words.clone());
                let forget = div()
                    .id("forget")
                    .role(gpui::Role::Button)
                    .aria_label(t("Forget"))
                    .flex_none()
                    .size(px(18.0))
                    .mr(px(-5.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |style| style.bg(hover))
                    .child(Symbol::XMARK.icon(8.0, DynamicColor::SECONDARY_LABEL))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |search, _, _, cx| {
                        cx.stop_propagation();
                        search.store.read(cx).backend.remember(|memory| memory.forget_search(&gone));
                        search.known.retain(|word| word != &gone);
                        cx.notify();
                    }));
                let key = SharedString::from(words.clone());
                let chip = chip(format!("recent {words}"), key.clone(), None, false, window, cx)
                    .child(forget)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Again(again.clone()))));
                (key, chip)
            })
            .collect();
        div()
            .pl(px(margin))
            .pr(px(margin))
            .flex()
            .flex_col()
            .gap(px(HEADING_GAP))
            .child(heading(t("Recent searches"), TITLE, DynamicColor::LABEL, window))
            .child(
                div()
                    .h(px(quiet::HEIGHT))
                    .overflow_hidden()
                    .child(flow("recent").flex_row().gap(px(8.0)).keeps_size().items(chips)),
            )
    }

    /// Whether the words describe something, as far as one can tell from the names that were found.
    fn describes(&self, cx: &mut Context<Self>) -> bool {
        let (movies_stamp, shows_stamp, cached) = self.store.update(cx, |store, cx| {
            let movies_stamp = {
                let movies = store.list(&self.lists[1], cx);
                (Rc::as_ptr(&movies.titles) as usize, movies.titles.len(), movies.progress == Progress::Loading)
            };
            let shows = store.list(&self.lists[2], cx);
            let shows_stamp =
                (Rc::as_ptr(&shows.titles) as usize, shows.titles.len(), shows.progress == Progress::Loading);
            let cached = self
                .describes_cache
                .get()
                .filter(|(m, s, _)| *m == movies_stamp && *s == shows_stamp)
                .map(|(_, _, result)| result);
            (movies_stamp, shows_stamp, cached)
        });
        if let Some(result) = cached {
            return result;
        }
        // Nobody knows yet whether it is a name, and what is there for the words before stays. Longer ones are rare.
        let result = if (movies_stamp.2 || shows_stamp.2)
            && self.words.split_whitespace().count() < 4
            && !is_like(&self.words)
        {
            self.described.get()
        } else {
            self.store.update(cx, |store, cx| {
                let movies = store.list(&self.lists[1], cx).titles.clone();
                let shows = store.list(&self.lists[2], cx).titles.clone();
                describes(&self.words, movies.iter().map(|t| t.name.as_str()), shows.iter().map(|t| t.name.as_str()))
            })
        };
        self.described.set(result);
        self.describes_cache.set(Some((movies_stamp, shows_stamp, result)));
        result
    }

    pub fn set_words(&mut self, words: &str, cx: &mut Context<Self>) {
        let words = words.trim();
        if words != self.words {
            self.describes_cache.set(None);
            self.told_for = None;
            if self.words.is_empty() || words.is_empty() {
                (self.scroll, self.had, self.told) = (Scroll::default(), [true; 4], SharedString::default());
                self.described.set(false);
            } else {
                self.scroll.go(0.0, cx.background_executor().now());
            }
            self.words = words.to_owned();
            if words.is_empty() {
                self.known = self.store.read(cx).backend.memory().searches.clone();
            } else {
                self.lists = lists_of(words);
                for (shelf, list) in self.shelves.iter().zip(&self.lists) {
                    shelf.update(cx, |shelf, cx| shelf.set_content(Content::List(list.clone()), cx));
                }
            }
            cx.notify();
        }
    }

    /// Whether the words say what a title is like, and whether something is still looked for.
    pub fn looks_for(&self, cx: &mut Context<Self>) -> (bool, bool) {
        if self.words.is_empty() {
            return (false, false);
        }
        let busy = self
            .store
            .update(cx, |store, cx| self.lists.iter().any(|list| store.list(list, cx).progress == Progress::Loading));
        (self.describes(cx), busy)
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
}

impl Scrolls for Search {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

impl Render for Search {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let grid = Grid::of(window.viewport_size().width.into());
        let window_height = f32::from(window.viewport_size().height);
        let mut there = Vec::with_capacity(4);
        let mut waits = false;
        let is_empty_words = self.words.is_empty();
        if is_empty_words {
            self.store.update(cx, |store, cx| {
                for (index, content) in self.liked_contents.iter().enumerate() {
                    if content.is_there(store, cx) {
                        there.push(index);
                    }
                }
            });
        } else {
            let is_described = self.describes(cx);
            self.store.update(cx, |store, cx| {
                for (index, list) in self.lists.iter().enumerate().skip(usize::from(!is_described)) {
                    let listing = store.list(list, cx);
                    let (is_empty, is_loading) = (listing.titles.is_empty(), listing.progress == Progress::Loading);
                    waits |= is_loading;
                    if !(is_empty && is_loading) {
                        self.had[index] = !is_empty;
                    }
                    if self.had[index] {
                        there.push(index);
                    }
                }
            });
        }
        let has_recent = is_empty_words && !self.known.is_empty();
        let step = Shelf::height(&grid) + SECTION_GAP;
        let letters = BAR + 20.0;
        // What is found makes room for the letters in the same movement in which they are uncovered.
        let open = glide("letters open", if self.has_letters { 1.0 } else { 0.0 }, window, cx) as f32;
        let above = letters + open * (board::HEIGHT + SECTION_GAP);
        let top =
            above + if has_recent { TITLE.line_height as f32 + HEADING_GAP + quiet::HEIGHT + SECTION_GAP } else { 0.0 };
        // What is still looked for could be another shelf, so nothing changes until that is known.
        if is_empty_words || !waits || there.len() > 1 {
            self.is_alone = !is_empty_words && there.len() == 1;
        }
        let rows = there.first().filter(|_| self.is_alone && there.len() == 1).map(|&index| {
            let found = self.store.update(cx, |store, cx| store.list(&self.lists[index], cx).titles.len());
            found.max(self.shelves[index].read(cx).count()).div_ceil(grid.columns)
        });
        let high = match rows {
            Some(rows) => step - grid.card.height as f32 + rows as f32 * grid.row(),
            None => there.len() as f32 * step,
        };
        self.scroll.set_limit((top + high - window_height).max(0.0).into());
        if self.scroll.advance(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let offset = self.scroll.offset(window.scale_factor());
        if is_empty_words {
            self.tells_nothing = false;
            if self.told_for.is_some() {
                self.told = t("Films, shows and anime, by name or by what they are about").into();
                self.told_for = None;
            } else if self.told.is_empty() {
                self.told = t("Films, shows and anime, by name or by what they are about").into();
            }
        } else if !waits && there.is_empty() && !has_recent && self.told_for.as_deref() != Some(self.words.as_str()) {
            self.told = say!("Nothing found for “{}”", self.words).into();
            (self.told_for, self.tells_nothing) = (Some(self.words.clone()), true);
        }
        for (index, shelf) in self.shelves.iter().enumerate() {
            let seen = rows.filter(|_| there.first() == Some(&index)).map(|rows| {
                let cards = top + step - SECTION_GAP - grid.card.height as f32;
                let seen = grid.seen(rows * grid.columns, offset - cards, window_height);
                seen.start / grid.columns..seen.end.div_ceil(grid.columns)
            });
            shelf.update(cx, |shelf, _| shelf.spread(seen));
        }
        let recent = has_recent.then(|| {
            let view = div().absolute().left_0().w_full().top(px(above - offset)).child(self.recent(
                &self.known,
                grid.margin,
                window,
                cx,
            ));
            (ElementId::from("recent"), view)
        });
        let words = (there.is_empty() && !has_recent).then(|| {
            (
                ElementId::from("told"),
                div().absolute().inset_0().child(
                    Empty::new(
                        &empty::SEARCH,
                        if self.tells_nothing { t("No matches") } else { t("What are you looking for?") },
                    )
                    .line(self.told.clone())
                    .within(window_height, window, cx),
                ),
            )
        });
        let (list_shelves, list_keys): (&[Entity<Shelf>], &[SharedString]) =
            if is_empty_words { (&self.liked, &self.liked_keys) } else { (&self.shelves, &self.shelf_keys) };
        let order = there.iter().map(|&index| list_keys[index].clone());
        let turn = (self.turns.of(order), has_recent, words.is_some());
        let shelves = there.into_iter().enumerate().map(|(slot, index)| {
            let shelf = list_shelves[index].clone();
            (
                ElementId::from(("shelf", shelf.entity_id())),
                div().absolute().left_0().w_full().top(px(top + slot as f32 * step - offset)).child(shelf),
            )
        });
        let found = flow("found").size_full().keeps_size().turns_with(turn).items(words).items(recent).items(shelves);
        let shown = if is_empty_words { "liked" } else { "found" };
        let own = cx.weak_entity();
        let letters = (self.has_letters || open > 0.0).then(|| {
            let told =
                move |letter, _: &mut Window, cx: &mut gpui::App| drop(own.update(cx, |_, cx| cx.emit(Wrote(letter))));
            let place = div().absolute().left(px(grid.margin)).top(px(letters - offset));
            let place = place.h(px(open * board::HEIGHT)).overflow_hidden().opacity(open);
            place.track_focus(&self.letters).child(board(window, cx, told))
        });
        div()
            .id("search")
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_scroll(cx.listener(|search, event: &gpui::ScrollEvent, _, cx| {
                let ([_, down], exact) = ways(&event.delta);
                if search.scroll.wheel(down, exact, cx.background_executor().now()) {
                    cx.notify();
                }
            }))
            .child(flow("search").absolute().inset_0().keeps_size().item(shown, found))
            .children(letters)
            .child(scroll_bar(&mut self.scroll, [BAR, 6.0], window, cx))
    }
}
