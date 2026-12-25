//! A row of cards that goes on to the right.

use crate::card::{Face, SHADOW, Small, card};
use crate::design::{Grid, HEADING_GAP, TITLE, Turns, heading, looks};
use crate::downloads;
use crate::go::Go;
use crate::library_page;
use crate::steer::steer_row;
use crate::store::{Progress, Store};
use crate::strip::{Strip, Strips};
use gpui::{
    Context, Div, ElementId, Entity, EntityId, FocusHandle, MouseButton, SharedString, Stateful, Window, div,
    prelude::*, px,
};
use polarity_backend::badges::Badge;
use polarity_backend::calendar::Due;
use polarity_backend::catalog::List;
use polarity_backend::downloads::{Download, State, fraction};
use polarity_backend::library;
use polarity_backend::marks::told;
use polarity_backend::marks::{Marked, Status};
use polarity_backend::say;
use polarity_backend::title::{Kind, Title};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::geometry::Size;
use uiui::{Symbol, Zoom};

/// A title as it stands on a shelf.
#[derive(Clone, Debug)]
pub struct Entry {
    pub title: Rc<Title>,
    /// Where somebody stopped.
    pub going: Option<Rc<library::Progress>>,
    /// It stands for this download.
    pub download: Option<Rc<Download>>,
    /// What else is written on its card.
    pub note: Option<SharedString>,
    /// What tells it apart from the others. A title can have many episodes among them.
    pub key: SharedString,
    /// What the user thinks of it, and how far they say they are.
    pub marked: Option<Rc<Marked>>,
    /// It was seen to its end.
    pub is_seen: bool,
    /// What its card tells without being asked.
    pub tells: Option<Badge>,
}

impl Entry {
    pub fn of(title: Rc<Title>) -> Self {
        Self {
            key: title.id.clone().into(),
            title,
            going: None,
            download: None,
            note: None,
            marked: None,
            is_seen: false,
            tells: None,
        }
    }

    /// Their score is written as a number or in stars.
    pub fn marked(self, marked: Option<Rc<Marked>>, in_numbers: bool) -> Self {
        let note = marked.as_deref().and_then(|marked| standing(marked, in_numbers));
        Self { note: note.or(self.note), marked, ..self }
    }

    /// The user's own score up to 100, and 0 without any.
    pub fn score(&self) -> u8 {
        self.marked.as_ref().and_then(|marked| marked.score()).unwrap_or(0)
    }

    pub fn going(progress: library::Progress) -> Self {
        Self { going: Some(Rc::new(progress.clone())), ..Self::of(Rc::new(Title::from_progress(&progress))) }
    }

    pub fn downloaded(download: Download) -> Self {
        let title = Rc::new(Title::from_download(&download));
        Self { key: download.id.clone().into(), download: Some(Rc::new(download)), ..Self::of(title) }
    }

    /// Episodes on their day in the calendar.
    pub fn due(due: &Due) -> Self {
        Self {
            key: due.video.clone().into(),
            note: Some(due.code_and_time().into()),
            is_seen: due.is_seen,
            ..Self::of(Rc::new(due.title.clone()))
        }
    }

    /// What was seen, and when that was.
    pub fn seen(progress: library::Progress, watched: f64) -> Self {
        if !progress.finished(watched) {
            return Self::going(progress);
        }
        let note = [episode(&progress), library::day_of(progress.updated_at)].into_iter().flatten().collect::<Vec<_>>();
        let note = polarity_backend::words::joined(&note, " · ");
        Self { note: Some(note.into()), ..Self::of(Rc::new(Title::from_progress(&progress))) }
    }

    /// What its title is kept by.
    pub fn id(&self) -> String {
        let going = self.going.as_ref().map(|going| going.meta_id.clone());
        going.or(self.title.imdb.clone()).unwrap_or_else(|| self.title.id.clone())
    }

    pub fn go(&self, zoom: Zoom) -> Go {
        match (&self.going, &self.download) {
            (Some(going), _) => Go::Resume(self.title.clone(), going.clone()),
            (_, Some(download)) if download.state == State::Done => {
                Go::Downloaded(self.title.clone(), download.clone())
            }
            _ => Go::Title(self.title.clone(), zoom),
        }
    }

    pub fn face(&self, store: &Entity<Store>, cx: &mut gpui::App) -> Face {
        let face = Face { tells: self.tells, ..Face::of(&self.title, store, cx) };
        if let Some(download) = &self.download {
            let progress = (download.state != State::Done).then(|| fraction(download));
            return Face { line: Some(downloads::line(download)), progress, ..face };
        }
        let Some(going) = &self.going else {
            return Face { line: self.note.clone().or(face.line.clone()), is_watched: self.is_seen, ..face };
        };
        let left = ((going.duration - going.position) / 60.0).ceil().max(1.0);
        let left = if left >= 60.0 {
            say!("{} h {} min left", left as u32 / 60, left as u32 % 60)
        } else {
            say!("{left} min left"; left = left)
        };
        let line = episode(going).map_or(left.clone(), |episode| format!("{episode} · {left}"));
        Face { line: Some(line.into()), progress: Some(going.fraction()), ..face }
    }
}

/// Such as `7 of 12 · ★ 4.5`, or nothing if that would be no news.
fn standing(marked: &Marked, in_numbers: bool) -> Option<SharedString> {
    let going = marked
        .going()
        .filter(|mark| marked.kind == Kind::Series && mark.seen > 0 && mark.status != Some(Status::Completed));
    let seen = going.map(|mark| match mark.total {
        Some(total) => say!("{} of {}", mark.seen, total),
        None => say!("Episode {}", mark.seen),
    });
    let stars = marked.score().and_then(|score| told(score, in_numbers)).map(|told| format!("★ {told}"));
    let words: Vec<_> = [seen, stars].into_iter().flatten().collect();
    (!words.is_empty()).then(|| polarity_backend::words::joined(&words, " · ").into())
}

/// Which episode of a show something is about.
fn episode(progress: &library::Progress) -> Option<String> {
    match (progress.season, progress.episode) {
        (Some(season), Some(episode)) => Some(format!("S{season} E{episode}")),
        (None, Some(episode)) => Some(say!("Episode {episode}"; episode = episode)),
        _ => None,
    }
}

/// The card of a title. A click opens it, and the other mouse button shows what else can be done with it.
pub fn title_card(
    entry: &Entry,
    extent: Size,
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Stateful<Div> {
    let (own, go) = (store.clone(), entry.clone());
    let open = move |zoom, _: &mut Window, cx: &mut gpui::App| own.update(cx, |_, cx| cx.emit(go.go(zoom)));
    own_card(entry, extent, None, open, store, window, cx)
}

/// The same made smaller, up to a picture without anything on it.
pub fn small_card(
    entry: &Entry,
    extent: Size,
    small: Small,
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Stateful<Div> {
    let (own, go) = (store.clone(), entry.clone());
    let open = move |zoom, _: &mut Window, cx: &mut gpui::App| own.update(cx, |_, cx| cx.emit(go.go(zoom)));
    let small = Some(small);
    // Nobody needs its logo as long as it is not seen.
    let face = if small.is_some_and(|small| small.quiet >= 1.0) {
        let (art, name) = (entry.title.wide.clone(), entry.title.name.clone().into());
        Face { art, name, small, is_bare: true, is_watched: entry.is_seen, ..Face::default() }
    } else {
        Face { small, ..entry.face(store, cx) }
    };
    own_card_of(entry, face, extent, open, store, window, cx)
}

/// The same where a click can mean something else. `pick` says whether it is chosen while titles can be.
pub fn own_card(
    entry: &Entry,
    extent: Size,
    pick: Option<bool>,
    open: impl Fn(Zoom, &mut Window, &mut gpui::App) + 'static,
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Stateful<Div> {
    let face = Face { pick, ..entry.face(store, cx) };
    own_card_of(entry, face, extent, open, store, window, cx)
}

fn own_card_of(
    entry: &Entry,
    face: Face,
    extent: Size,
    open: impl Fn(Zoom, &mut Window, &mut gpui::App) + 'static,
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Stateful<Div> {
    let (own, shared) = (store.clone(), entry.clone());
    card(entry.key.clone(), face, extent, store, open, window, cx).on_mouse_down(
        MouseButton::Right,
        move |event, _, cx| {
            own.update(cx, |_, cx| cx.emit(Go::Menu(shared.clone(), event.position)));
            cx.stop_propagation();
        },
    )
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    List(List),
    /// What was begun and not finished.
    Going,
    /// What the user keeps.
    Mine,
}

impl Content {
    /// Whether there is anything to see, or will be. Asks for what is not there yet.
    pub fn is_there(&self, store: &mut Store, cx: &mut Context<Store>) -> bool {
        match self {
            Self::List(list) => {
                let listing = store.list(list, cx);
                !listing.titles.is_empty() || listing.progress == Progress::Loading
            }
            Self::Going => looks().shows_going && !store.going().is_empty(),
            Self::Mine => !store.mine().is_empty(),
        }
    }
}

pub struct Shelf {
    store: Entity<Store>,
    title: SharedString,
    content: Content,
    strip: Strip,
    focus: FocusHandle,
    /// Whether its title leads to all of its list.
    has_page: bool,
    /// Cached destination emitted when clicking the heading.
    page: Option<Go>,
    /// What was last seen on it, and whether that stays until something else was found.
    last: Vec<Entry>,
    last_list: Option<Rc<Vec<Rc<Title>>>>,
    /// What the page shows of the list here, and whether that is still to come.
    given: Option<(Rc<Vec<Rc<Title>>>, bool)>,
    last_keys: Vec<SharedString>,
    last_turn: usize,
    keeps: bool,
    turns: Turns,
    /// Which cards tell their news here, if this shelf does that at all.
    telling: Option<Telling>,
    /// The rows that are seen, once all of it is a grid instead of a row.
    grid: Option<Range<usize>>,
    /// How many cards the row showed whole. Only those stay where they are in the grid.
    whole: usize,
}

/// Shelves of one page that tell what is new. No title does so twice on it.
pub type Heralds = Rc<RefCell<HashMap<SharedString, EntityId>>>;

/// How many cards of a shelf tell something at a time. All of them would be a page of adverts.
const TOLD: usize = 2;

struct Telling {
    all: Heralds,
    /// The cards that do, for as long as the page is there, so that nothing comes and goes.
    cards: Vec<SharedString>,
}

impl Telling {
    /// Chooses among the cards that are seen, once it is known what each of them could tell.
    fn choose(&mut self, seen: &mut [Entry], own: EntityId, store: &Entity<Store>, cx: &mut gpui::App) {
        let news: Vec<_> = store.update(cx, |store, cx| {
            seen.iter()
                .map(|entry| if entry.going.is_some() { Some(None) } else { store.news(&entry.title, cx) })
                .collect()
        });
        let told = seen.iter().filter(|entry| self.cards.contains(&entry.key)).count();
        if told < TOLD && news.iter().all(Option::is_some) {
            let mut all = self.all.borrow_mut();
            let mut new: Vec<_> = seen
                .iter()
                .zip(&news)
                .filter(|(entry, _)| all.get(&entry.key).is_none())
                .filter_map(|(entry, news)| Some(((*news)??, entry.key.clone())))
                .collect();
            new.sort_by_key(|(badge, _)| *badge);
            // One place in a list is enough, or a popular shelf would only count.
            let mut has_place = seen
                .iter()
                .zip(&news)
                .any(|(entry, news)| matches!(news, Some(Some(Badge::Top(..)))) && self.cards.contains(&entry.key));
            new.retain(|(badge, _)| !matches!(badge, Badge::Top(..)) || !std::mem::replace(&mut has_place, true));
            for (_, key) in new.into_iter().take(TOLD - told) {
                all.insert(key.clone(), own);
                self.cards.push(key);
            }
        }
        for (entry, news) in seen.iter_mut().zip(news) {
            if self.cards.contains(&entry.key) {
                entry.tells = news.flatten();
            }
        }
    }
}

impl Strips for Shelf {
    fn strip(&mut self) -> &mut Strip {
        &mut self.strip
    }
}

impl Shelf {
    fn page_for(has_page: bool, title: &SharedString, content: &Content) -> Option<Go> {
        has_page.then(|| match content {
            Content::List(list) => Go::List { title: title.clone(), list: list.clone() },
            Content::Going => Go::Library(library_page::Part::Going),
            Content::Mine => Go::Library(library_page::Part::Mine),
        })
    }

    pub fn new(title: impl Into<SharedString>, content: Content, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let title = title.into();
        let page = Self::page_for(true, &title, &content);
        Self {
            store,
            title,
            content,
            strip: Strip::new(cx),
            focus: cx.focus_handle(),
            has_page: true,
            page,
            last: Vec::new(),
            last_list: None,
            given: None,
            last_keys: Vec::new(),
            last_turn: 0,
            keeps: false,
            turns: Turns::default(),
            telling: None,
            grid: None,
            whole: 0,
        }
    }

    /// For lists that are shown whole.
    pub fn without_page(mut self) -> Self {
        self.has_page = false;
        self.page = None;
        self
    }

    /// For what changes with every letter that is typed.
    pub fn keeps_last(mut self) -> Self {
        self.keeps = true;
        self
    }

    /// Has a few of its cards tell what is new.
    pub fn tells(mut self, all: Heralds) -> Self {
        self.telling = Some(Telling { all, cards: Vec::new() });
        self
    }

    /// Shows all of it as a grid, of which these rows are seen, or as a row again. The first row is the same in both.
    pub fn spread(&mut self, rows: Option<Range<usize>>) {
        if rows.is_some() && self.grid.is_none() {
            self.strip.scroll = Default::default();
        }
        self.grid = rows;
    }

    /// Shows these titles of its list and no others, or blanks as long as they are to come.
    pub fn give(&mut self, titles: Rc<Vec<Rc<Title>>>, waits: bool) {
        self.given = Some((titles, waits));
    }

    pub fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    /// How many cards it had when it was drawn last.
    pub fn count(&self) -> usize {
        self.last.len()
    }

    /// Shows something else, from its beginning.
    pub fn set_content(&mut self, content: Content, cx: &mut Context<Self>) {
        if self.content != content {
            self.content = content;
            self.page = Self::page_for(self.has_page, &self.title, &self.content);
            self.last_list = None;
            match self.keeps {
                true => self.strip.scroll.go(0.0, cx.background_executor().now()),
                false => self.strip.scroll = Default::default(),
            }
            cx.notify();
        }
    }

    pub fn height(grid: &Grid) -> f32 {
        TITLE.line_height as f32 + HEADING_GAP + grid.card.height as f32
    }

    fn key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.grid.is_some() {
            return;
        }
        let Some(grid) = self.store.read(cx).grid.filter(|_| !event.keystroke.modifiers.modified()) else { return };
        let Some(place) = steer_row(&event.keystroke.key, &self.focus, window, cx) else { return };
        self.strip.reveal(place, [px(grid.margin), px(grid.width - grid.margin)], cx.background_executor().now());
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for Shelf {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let grid = self.store.read(cx).grid.unwrap_or_else(|| Grid::of(window.viewport_size().width.into()));
        let now = cx.background_executor().now();
        let (step, scale) = (grid.step(), window.scale_factor());
        let (list_titles, entry_count, progress, turn_changed) = match &self.content {
            Content::List(list) => {
                let (titles, progress) = match &self.given {
                    Some((titles, waits)) => (titles.clone(), if *waits { Progress::Loading } else { Progress::Ready }),
                    None => self.store.update(cx, |store, cx| {
                        let listing = store.list(list, cx);
                        (listing.titles.clone(), listing.progress.clone())
                    }),
                };
                let changed = !self.last_list.as_ref().is_some_and(|old| Rc::ptr_eq(old, &titles));
                if changed {
                    self.last_list = Some(titles.clone());
                }
                let len = titles.len();
                (Some(titles), len, progress, changed)
            }
            Content::Going => {
                self.last_list = None;
                let store = self.store.read(cx);
                let items = store.going();
                let changed = items.len() != self.last_keys.len()
                    || items.iter().zip(&self.last_keys).any(|(entry, key)| entry.key != *key);
                (None, items.len(), Progress::Ready, changed)
            }
            Content::Mine => {
                self.last_list = None;
                let store = self.store.read(cx);
                let items = store.mine();
                let changed = items.len() != self.last_keys.len()
                    || items.iter().zip(&self.last_keys).any(|(entry, key)| entry.key != *key);
                (None, items.len(), Progress::Ready, changed)
            }
        };

        let use_last = self.keeps && entry_count == 0 && progress == Progress::Loading;
        let waiting = if use_last { self.last.is_empty() } else { entry_count == 0 && progress == Progress::Loading };
        let effective_len = if use_last { self.last.len() } else { entry_count };
        let count = if waiting { grid.columns + 1 } else { effective_len };
        let room = grid.width - 2.0 * grid.margin;
        let is_row = self.grid.is_none();
        if is_row {
            self.whole = grid.columns;
        }
        let offset = self.strip.advance(if is_row { count } else { 0 }, step, crate::design::GAP, room, window, now);

        let (first, last) = match &self.grid {
            Some(rows) => ((rows.start * grid.columns).min(count), (rows.end * grid.columns).min(count)),
            None => {
                let first = ((offset - grid.margin) / step).floor().max(0.0) as usize;
                (first, (((offset + grid.width - grid.margin) / step).ceil().max(0.0) as usize).min(count))
            }
        };
        let card_width = px(grid.card.width as f32);
        let store = self.store.clone();

        if self.keeps && !use_last && turn_changed {
            match &list_titles {
                Some(titles) => {
                    self.last.clear();
                    self.last.extend(titles.iter().cloned().map(Entry::of));
                }
                None => {
                    let store = self.store.read(cx);
                    let items = match &self.content {
                        Content::Going => store.going(),
                        Content::Mine => store.mine(),
                        Content::List(_) => unreachable!(),
                    };
                    self.last.clear();
                    self.last.extend(items.iter().cloned());
                }
            }
        }

        let mut visible: Vec<Entry>;
        if use_last {
            let end = last.min(self.last.len());
            let start = first.min(end);
            visible = self.last[start..end].to_vec();
            let preload_end = (last + grid.columns).min(self.last.len());
            if last < preload_end {
                store.update(cx, |store, cx| {
                    for entry in &self.last[last..preload_end] {
                        let of = if entry.going.is_some() { crate::card::veiled_pixels } else { crate::card::pixels };
                        store.first_picture(&entry.title.wide, of(grid.card, scale), cx);
                    }
                });
            }
            if turn_changed || self.last_keys.len() != self.last.len() {
                self.last_keys.clear();
                self.last_keys.extend(self.last.iter().map(|entry| entry.key.clone()));
                self.last_turn = self.turns.of(self.last_keys.iter().cloned());
            }
        } else if let Some(titles) = &list_titles {
            let end = last.min(titles.len());
            let start = first.min(end);
            visible = titles[start..end].iter().cloned().map(Entry::of).collect();
            let preload_end = (last + grid.columns).min(titles.len());
            if last < preload_end {
                let fit = crate::card::pixels(grid.card, scale);
                store.update(cx, |store, cx| {
                    for title in &titles[last..preload_end] {
                        store.first_picture(&title.wide, fit, cx);
                    }
                });
            }
            if turn_changed {
                self.last_keys.clear();
                self.last_keys.extend(titles.iter().map(|title| SharedString::from(title.id.clone())));
                self.last_turn = self.turns.of(self.last_keys.iter().cloned());
            }
        } else {
            let preload_end = (last + grid.columns).min(entry_count);
            let (slice, preload, preload_changed) = {
                let read = store.read(cx);
                let items = match &self.content {
                    Content::Going => read.going(),
                    Content::Mine => read.mine(),
                    Content::List(_) => unreachable!(),
                };
                let end = last.min(items.len());
                let start = first.min(end);
                let preload: Vec<_> = if last < preload_end {
                    items[last..preload_end]
                        .iter()
                        .map(|entry| {
                            let of =
                                if entry.going.is_some() { crate::card::veiled_pixels } else { crate::card::pixels };
                            (entry.title.clone(), of(grid.card, scale))
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                (items[start..end].to_vec(), preload, turn_changed)
            };
            visible = slice;
            if !preload.is_empty() {
                store.update(cx, |store, cx| {
                    for (title, fit) in &preload {
                        store.first_picture(&title.wide, *fit, cx);
                    }
                });
            }
            if preload_changed {
                let read = store.read(cx);
                let items = match &self.content {
                    Content::Going => read.going(),
                    Content::Mine => read.mine(),
                    Content::List(_) => unreachable!(),
                };
                self.last_keys.clear();
                self.last_keys.extend(items.iter().map(|entry| entry.key.clone()));
                self.last_turn = self.turns.of(self.last_keys.iter().cloned());
            }
        }

        if let Some(telling) = &mut self.telling {
            telling.choose(&mut visible, cx.entity_id(), &store, cx);
        }
        let cards: Vec<_> = (first..last)
            .map(|index| {
                let [x, y] = if is_row { [grid.margin + index as f32 * step - offset, 0.0] } else { grid.place(index) };
                let place = div().absolute().top(px(y)).left(px(x)).w(card_width);
                match visible.get(index - first) {
                    // The next one would fly over the others to the row below, so it comes there as another card.
                    Some(entry) => (
                        match is_row || index < self.whole {
                            true => ElementId::from(entry.key.clone()),
                            false => ElementId::NamedInteger(entry.key.clone(), 1),
                        },
                        place.child(title_card(entry, grid.card, &store, window, cx)),
                    ),
                    None => (("blank", index).into(), place.child(crate::card::blank(grid.card))),
                }
            })
            .collect();
        let dissolves = if self.content == Content::Going { store.read(cx).dissolved() } else { None };
        let own = flow("cards").size_full().keeps_size().turns_with((self.last_turn, is_row));
        let cards = own.draws_beyond(SHADOW).dissolves(dissolves).items(cards);

        let arrows = self.strip.arrows(grid.card.height as f32, grid.margin, cx);
        let title = self.title.clone();
        let page = self.page.clone();
        let own = store.clone();
        let high = if is_row { grid.card.height as f32 } else { count.div_ceil(grid.columns) as f32 * grid.row() };
        div()
            .id("shelf")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .w_full()
            .h(px(Self::height(&grid) - grid.card.height as f32 + high))
            .on_hover(cx.listener(|shelf, hovered, _, cx| {
                shelf.strip.hover(*hovered);
                cx.notify();
            }))
            .on_scroll(cx.listener(|shelf, event: &gpui::ScrollEvent, _, cx| {
                if shelf.strip.wheel(event, cx.background_executor().now()) {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(
                div().pl(px(grid.margin)).pb(px(HEADING_GAP)).flex().child(
                    div()
                        .id("heading")
                        .group("heading")
                        .flex()
                        .items_center()
                        .child(heading(title.clone(), TITLE, DynamicColor::LABEL, window))
                        .when_some(page, |view, page| {
                            view.child(
                                div()
                                    .id("chevron")
                                    .pt(px(2.0))
                                    .opacity(0.55)
                                    .group_hover("heading", |style| style.opacity(1.0))
                                    .child(Symbol::CHEVRON.icon(14.0, DynamicColor::SECONDARY_LABEL)),
                            )
                            .on_click(move |_, _, cx| {
                                let go = page.clone();
                                own.update(cx, |_, cx| cx.emit(go));
                            })
                        }),
                ),
            )
            .child(div().relative().w_full().h(px(high)).child(cards).children(arrows))
    }
}
