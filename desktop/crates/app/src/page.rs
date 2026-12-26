//! A page of the catalog: the hero and shelves below it, of everything or of one category.

use crate::design::{BAR, BELOW_BAR, Grid, SECTION_GAP, Turns};
use crate::empty::{self, Empty};
use crate::go::Go;
use crate::hero::Hero;
use crate::scroll::{Scroll, Scrolls, scroll_bar, ways};
use crate::shelf::{Content, Heralds, Shelf};
use crate::steer::{reach, steer};
use crate::store::{Progress, Store};
use crate::tv;
use gpui::{Context, ElementId, Entity, FocusHandle, Focusable as _, SharedString, Window, div, prelude::*, px};
use polarity_backend::catalog::{AnimeShelf, List};
use polarity_backend::memory::{HomeRow, arranged};
use polarity_backend::title::{Kind, Title};
use polarity_backend::tmdb::Shelf as Listed;
use polarity_backend::words::t;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Instant;
use uiui::animation::{Animated, Spring};
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::glass::Appearance;
use uiui::{GlassButton, GlassButtonEvent, GlassButtonSize, Symbol};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    Home,
    Movies,
    Shows,
    Anime,
    Library,
}

impl Tab {
    pub const ALL: [Self; 5] = [Self::Home, Self::Movies, Self::Shows, Self::Anime, Self::Library];

    /// Those there are tabs for.
    pub fn shown(shows_anime: bool) -> Vec<Self> {
        Self::ALL.into_iter().filter(|tab| shows_anime || *tab != Self::Anime).collect()
    }

    /// The page the settings begin with.
    pub fn first(name: &str) -> Self {
        match name {
            "movies" => Self::Movies,
            "shows" => Self::Shows,
            "anime" => Self::Anime,
            "library" => Self::Library,
            _ => Self::Home,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Home => t("Home"),
            Self::Movies => t("Movies"),
            Self::Shows => t("Shows"),
            Self::Anime => t("Anime"),
            Self::Library => t("Library"),
        }
    }

    fn heroes(self) -> Vec<List> {
        let trending = |kind| titles(kind, Listed::Trending);
        match self {
            Self::Home => vec![trending(Kind::Movie), trending(Kind::Series), List::Anime(AnimeShelf::Trending)],
            Self::Movies => vec![trending(Kind::Movie)],
            Self::Shows => vec![trending(Kind::Series)],
            Self::Anime => vec![List::Anime(AnimeShelf::Season)],
            Self::Library => Vec::new(),
        }
    }

    fn shelves(self) -> Vec<(&'static str, Content)> {
        use Kind::{Movie, Series};
        let list = |list| Content::List(list);
        let of = |kind, shelf| Content::List(titles(kind, shelf));
        let genre = |kind, name: &str| {
            Content::List(List::Titles { kind, shelf: Listed::Popular, genre: Some(name.to_owned()) })
        };
        match self {
            // What is popular is what is trending, so there is no shelf for it.
            Self::Movies => vec![
                (t("Trending"), of(Movie, Listed::Trending)),
                (t("New"), of(Movie, Listed::New)),
                (t("Top rated"), of(Movie, Listed::TopRated)),
                (t("Action"), genre(Movie, "Action")),
                (t("Comedy"), genre(Movie, "Comedy")),
                (t("Thriller"), genre(Movie, "Thriller")),
                (t("Science fiction"), genre(Movie, "Sci-Fi")),
                (t("Horror"), genre(Movie, "Horror")),
                (t("Family"), genre(Movie, "Family")),
                (t("Hidden gems"), of(Movie, Listed::Gems)),
                (t("Classics"), of(Movie, Listed::Classics)),
            ],
            Self::Shows => vec![
                (t("Trending"), of(Series, Listed::Trending)),
                (t("New"), of(Series, Listed::New)),
                (t("Top rated"), of(Series, Listed::TopRated)),
                (t("Crime"), genre(Series, "Crime")),
                (t("Drama"), genre(Series, "Drama")),
                (t("Comedy"), genre(Series, "Comedy")),
                (t("Science fiction and fantasy"), genre(Series, "Sci-Fi")),
                (t("Documentary"), genre(Series, "Documentary")),
                (t("Hidden gems"), of(Series, Listed::Gems)),
                (t("Classics"), of(Series, Listed::Classics)),
            ],
            Self::Anime => vec![
                (t("This season"), list(List::Anime(AnimeShelf::Season))),
                (t("Trending"), list(List::Anime(AnimeShelf::Trending))),
                (t("Popular"), list(List::Anime(AnimeShelf::Popular))),
                (t("Top rated"), list(List::Anime(AnimeShelf::Top))),
                (t("Movies"), list(List::Anime(AnimeShelf::Movies))),
                (t("Coming soon"), list(List::Anime(AnimeShelf::Upcoming))),
            ],
            // The first page has what somebody wants on it.
            Self::Home | Self::Library => Vec::new(),
        }
    }

    /// What the page can be narrowed to, as it is called in every language.
    pub fn categories(self) -> &'static [&'static str] {
        match self {
            Self::Home | Self::Library => &[],
            Self::Anime => ANIME_GENRES,
            Self::Movies => polarity_backend::catalog::genres(Kind::Movie),
            Self::Shows => polarity_backend::catalog::genres(Kind::Series),
        }
    }

    /// What the page is made of: the lists of the hero, and the shelves.
    fn parts(self, category: Option<&'static str>) -> (Vec<List>, Vec<(&'static str, Content)>) {
        let Some(category) = category else { return (self.heroes(), self.shelves()) };
        if self == Self::Anime {
            let of = |shelf| List::AnimeGenre { genre: category.to_owned(), shelf };
            let shelves = [
                (t("Popular"), AnimeShelf::Popular),
                (t("Trending"), AnimeShelf::Trending),
                (t("This season"), AnimeShelf::Season),
                (t("Top rated"), AnimeShelf::Top),
                (t("Movies"), AnimeShelf::Movies),
            ];
            return (
                vec![of(AnimeShelf::Popular)],
                shelves.map(|(title, shelf)| (title, Content::List(of(shelf)))).into(),
            );
        }
        let kind = if self == Self::Movies { Kind::Movie } else { Kind::Series };
        let of = |shelf| List::Titles { kind, shelf, genre: Some(category.to_owned()) };
        let shelves = [
            (t("Popular"), Listed::Popular),
            (t("New"), Listed::New),
            (t("Top rated"), Listed::TopRated),
            (t("Hidden gems"), Listed::Gems),
            (t("Classics"), Listed::Classics),
        ];
        (vec![of(Listed::Popular)], shelves.map(|(title, shelf)| (title, Content::List(of(shelf)))).into())
    }
}

/// The rows of the first page as they are at first, each with a name for itself that never changes.
// In every language.
pub const HOME: [(&str, &str); 10] = [
    ("going", "Continue watching"),
    ("mine", "My list"),
    ("movies-trending", "Trending movies"),
    ("shows-trending", "Trending shows"),
    ("anime-season", "Anime this season"),
    ("movies-new", "New movies"),
    ("shows-new", "New shows"),
    ("movies-top", "Top rated movies"),
    ("anime-top", "Top rated anime"),
    ("movies-gems", "Hidden gems"),
];

/// What is in one of them.
fn content_of(id: &str) -> Content {
    let of = |kind, shelf| Content::List(titles(kind, shelf));
    match id {
        "going" => Content::Going,
        "mine" => Content::Mine,
        "movies-trending" => of(Kind::Movie, Listed::Trending),
        "shows-trending" => of(Kind::Series, Listed::Trending),
        "anime-season" => Content::List(List::Anime(AnimeShelf::Season)),
        "movies-new" => of(Kind::Movie, Listed::New),
        "shows-new" => of(Kind::Series, Listed::New),
        "movies-top" => of(Kind::Movie, Listed::TopRated),
        "anime-top" => Content::List(List::Anime(AnimeShelf::Top)),
        _ => of(Kind::Movie, Listed::Gems),
    }
}

/// Those somebody wants to see, as they arranged and called them.
fn home(own: &[HomeRow]) -> Vec<(SharedString, Content)> {
    let rows = arranged(&HOME.map(|(id, _)| id), own).into_iter().filter(|row| !row.is_hidden);
    let named = rows.filter_map(|row| {
        let (id, title) = HOME.into_iter().find(|(id, _)| *id == row.id)?;
        Some((row.name.map_or_else(|| t(title).into(), SharedString::from), content_of(id)))
    });
    named.collect()
}

// In every language.
pub const ANIME_GENRES: &[&str] = &[
    "Action",
    "Adventure",
    "Comedy",
    "Drama",
    "Fantasy",
    "Horror",
    "Mecha",
    "Music",
    "Mystery",
    "Psychological",
    "Romance",
    "Sci-Fi",
    "Slice of Life",
    "Sports",
    "Supernatural",
    "Thriller",
];

fn titles(kind: Kind, shelf: Listed) -> List {
    List::Titles { kind, shelf, genre: None }
}

/// How far the button for the categories is from the corner of the picture.
const CHOOSER: f32 = 20.0;
/// How many titles a shelf has at most. All of its list is behind its heading.
const MOST: usize = 24;
/// With fewer than this many it asks for more of them.
const FEW: usize = 12;
/// A shelf that has no more than this left, after others took the rest, is not worth its room.
const LEFTOVERS: usize = 3;
/// How far a list is looked through for titles that are not on the page yet.
const FARTHEST: usize = 100;

/// Shares the titles of lists out to their shelves, so that none is on the page twice.
fn share_out<'a>(lists: impl IntoIterator<Item = &'a [Rc<Title>]>) -> Vec<Vec<Rc<Title>>> {
    let mut taken = HashSet::new();
    let shelves = lists.into_iter().map(|titles| {
        let is_new = |title: &&Rc<Title>| {
            // Two sources know the same title by different ids.
            let name = format!("{} {}", title.name.to_lowercase(), title.year.unwrap_or_default());
            let names = [Some(title.id.clone()), title.imdb.clone(), Some(name)];
            let is_new = !names.iter().flatten().any(|name| taken.contains(name));
            if is_new {
                taken.extend(names.into_iter().flatten());
            }
            is_new
        };
        titles.iter().filter(is_new).take(MOST).cloned().collect()
    });
    shelves.collect()
}

/// What was last shared out, and of what.
#[derive(Default)]
struct Shared {
    /// Local rows and lists outside the viewport have no catalog titles. Give them a stable
    /// identity too, or every frame looks like a change to the whole page.
    empty: Rc<Vec<Rc<Title>>>,
    /// The titles of each list, and whether it is still to come.
    from: Vec<(Rc<Vec<Rc<Title>>>, bool)>,
    shelves: Vec<Rc<Vec<Rc<Title>>>>,
}

impl Shared {
    fn update(&mut self, from: Vec<(Rc<Vec<Rc<Title>>>, bool)>) -> bool {
        if self.from.len() == from.len()
            && self.from.iter().zip(&from).all(|(old, new)| Rc::ptr_eq(&old.0, &new.0) && old.1 == new.1)
        {
            return false;
        }
        let shelves = share_out(from.iter().map(|(titles, _)| titles.as_slice()));
        self.from = from;
        self.shelves = shelves.into_iter().map(Rc::new).collect();
        true
    }
}

pub struct Page {
    store: Entity<Store>,
    tab: Tab,
    hero: Entity<Hero>,
    shelves: Vec<Entity<Shelf>>,
    contents: Vec<Content>,
    shelf_keys: Vec<SharedString>,
    /// Which shelves are near enough to have asked for their list, and which of all are on the page.
    asked: Vec<bool>,
    there: Vec<usize>,
    shared: Shared,
    category: Option<&'static str>,
    /// How somebody arranged the first page when it was filled.
    arranged: Vec<HomeRow>,
    /// Opens the categories, and leaves the one that is chosen.
    choose: Entity<GlassButton>,
    leave: Entity<GlassButton>,
    heralds: Heralds,
    scroll: Scroll,
    focus: FocusHandle,
    again: Entity<GlassButton>,
    /// How far the shelves of a television step back while nobody is on them.
    dimmed: Animated,
    drawn: Option<Instant>,
    turns: Turns,
}

impl Page {
    pub fn new(tab: Tab, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let hero = cx.new(|cx| Hero::new(tab.heroes(), store.clone(), cx));
        let choose = cx.new(|cx| {
            GlassButton::title(t("Categories"), cx)
                .with_chevron()
                .size(GlassButtonSize::Medium)
                .appearance(Appearance::Dark)
        });
        cx.subscribe(&choose, |page, _, event: &GlassButtonEvent, cx| {
            if *event == GlassButtonEvent::Pressed {
                page.store.update(cx, |_, cx| cx.emit(Go::Categories));
            }
        })
        .detach();
        let leave = cx.new(|cx| {
            GlassButton::symbol(Symbol::XMARK, t("All categories"), cx)
                .size(GlassButtonSize::Medium)
                .appearance(Appearance::Dark)
        });
        cx.subscribe(&leave, |page, _, event: &GlassButtonEvent, cx| {
            if *event == GlassButtonEvent::Pressed {
                page.choose(None, cx);
            }
        })
        .detach();
        let again = cx.new(|cx| GlassButton::title(t("Try Again"), cx));
        cx.subscribe(&again, |page, _, event: &GlassButtonEvent, cx| {
            if *event == GlassButtonEvent::Pressed {
                page.store.update(cx, |store, cx| store.forget(|_| true, cx));
            }
        })
        .detach();
        let mut page = Self {
            store,
            tab,
            hero,
            shelves: Vec::new(),
            contents: Vec::new(),
            shelf_keys: Vec::new(),
            asked: Vec::new(),
            there: Vec::new(),
            shared: Shared::default(),
            category: None,
            arranged: Vec::new(),
            choose,
            leave,
            heralds: Heralds::default(),
            scroll: Scroll::default(),
            focus: cx.focus_handle(),
            again,
            dimmed: Animated::default(),
            drawn: None,
            turns: Turns::default(),
        };
        match tab {
            Tab::Home => page.arrange(cx),
            _ => page.fill(tab.shelves(), cx),
        }
        page
    }

    /// Fills the first page as somebody wants it now.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        self.arranged = self.store.read(cx).backend.with_memory(|memory| memory.home.clone());
        self.fill(home(&self.arranged), cx);
    }

    fn fill(&mut self, shelves: Vec<(impl Into<SharedString>, Content)>, cx: &mut Context<Self>) {
        (self.asked, self.shared) = (vec![false; shelves.len()], Shared::default());
        self.there = (0..shelves.len()).collect();
        self.contents = shelves.iter().map(|(_, content)| content.clone()).collect();
        let (store, tab) = (&self.store, self.tab);
        self.shelves = shelves
            .into_iter()
            .map(|(title, content)| {
                cx.new(|cx| {
                    let shelf = Shelf::new(title, content, store.clone(), cx);
                    if tab == Tab::Home { shelf.tells(self.heralds.clone()) } else { shelf }
                })
            })
            .collect();
        self.shelf_keys = self.shelves.iter().map(|shelf| shelf.entity_id().to_string().into()).collect();
    }

    pub fn categories(&self) -> Vec<&'static str> {
        self.tab.categories().to_vec()
    }

    pub fn category(&self) -> Option<&'static str> {
        self.category
    }

    /// Makes the page one of a category, or of everything. Returns whether it was another one before.
    pub fn choose(&mut self, category: Option<&'static str>, cx: &mut Context<Self>) -> bool {
        if self.category == category {
            return false;
        }
        self.category = category;
        self.choose.update(cx, |button, cx| button.set_title(t(category.unwrap_or("Categories")), cx));
        let (heroes, shelves) = self.tab.parts(category);
        self.hero.update(cx, |hero, cx| hero.set_lists(heroes, cx));
        self.fill(shelves, cx);
        self.scroll.go(0.0, cx.background_executor().now());
        cx.notify();
        true
    }

    /// Asks for the lists of the shelves that are near, and gives each of them what no other one shows. Says which
    /// have anything.
    fn gather(&mut self, is_near: impl Fn(usize) -> bool, cx: &mut Context<Self>) {
        for (slot, &index) in self.there.iter().enumerate() {
            self.asked[index] |= is_near(slot);
        }
        let (contents, asked) = (&self.contents, &self.asked);
        let (from, own) = self.store.update(cx, |store, cx| {
            let mut own = Vec::with_capacity(contents.len());
            let from: Vec<_> = contents
                .iter()
                .zip(asked)
                .map(|(content, asked)| {
                    own.push(!matches!(content, Content::List(_)) && content.is_there(store, cx));
                    match content {
                        Content::List(list) if *asked => {
                            let listing = store.list(list, cx);
                            let waits = listing.titles.is_empty() && listing.progress == Progress::Loading;
                            (listing.titles.clone(), waits)
                        }
                        Content::List(_) => (self.shared.empty.clone(), true),
                        Content::Going | Content::Mine => (self.shared.empty.clone(), false),
                    }
                })
                .collect();
            (from, own)
        });
        if self.shared.update(from) {
            let mut waits = false;
            for (index, shelf) in self.shelves.iter().enumerate() {
                // What comes later on the page depends on what is before it.
                waits |= self.shared.from[index].1;
                if matches!(self.contents[index], Content::List(_)) {
                    let titles = if waits { self.shared.empty.clone() } else { self.shared.shelves[index].clone() };
                    shelf.update(cx, |shelf, _| shelf.give(titles, waits));
                }
            }
        }
        let mut waits = false;
        self.there.clear();
        for (index, content) in self.contents.iter().enumerate() {
            let Content::List(list) = content else {
                if own[index] {
                    self.there.push(index);
                }
                continue;
            };
            let (titles, is_waiting) = &self.shared.from[index];
            waits |= *is_waiting;
            let count = self.shared.shelves[index].len();
            let is_asking = !waits
                && count < FEW
                && titles.len() < FARTHEST
                && self.store.update(cx, |store, cx| {
                    let listing = store.list(list, cx);
                    if listing.has_more() {
                        store.more(list, cx);
                        true
                    } else {
                        listing.is_asking()
                    }
                });
            let is_worth_it = count > LEFTOVERS || count == titles.len();
            if waits || count > 0 && (is_worth_it || is_asking) {
                self.there.push(index);
            }
        }
    }

    /// How far it is scrolled, for the bar above it.
    pub fn offset(&self) -> f64 {
        f64::from(self.scroll.offset(1.0))
    }

    pub fn scroll_up(&mut self, cx: &mut Context<Self>) {
        self.scroll.go(0.0, cx.background_executor().now());
        cx.notify();
    }

    /// Goes to the first button of the page.
    pub fn start_at_top(&mut self, cx: &mut Context<Self>) {
        self.scroll_up(cx);
        self.hero.update(cx, |hero, cx| hero.begin(cx));
    }

    /// Goes from card to card, or scrolls. Returns whether the key means that.
    pub fn key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let moved = steer(&mut self.scroll, key, &self.focus, window, cx);
        if moved && tv::is_on(cx) && self.is_at_hero(window, cx) {
            // All of it is seen then.
            self.scroll.go(0.0, cx.background_executor().now());
        }
        if moved {
            cx.notify();
        }
        moved
    }
}

impl Page {
    /// Whether the focus is on the picture at the top.
    fn is_at_hero(&self, window: &Window, cx: &gpui::App) -> bool {
        self.hero.read(cx).has_focus(window, cx)
            || [&self.choose, &self.leave].iter().any(|button| button.focus_handle(cx).is_focused(window))
    }
}

impl Scrolls for Page {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.tab == Tab::Home && self.store.read(cx).backend.with_memory(|memory| memory.home != self.arranged) {
            self.arrange(cx);
        }
        let grid = Grid::of(window.viewport_size().width.into());
        let now = cx.background_executor().now();
        let window_height = f32::from(window.viewport_size().height);
        let top = BAR + BELOW_BAR;
        let hero_height = Hero::height(&grid, window, cx);
        let shelf_height = Shelf::height(&grid);

        let shelves_top = top + hero_height + SECTION_GAP;
        let row = shelf_height + SECTION_GAP;
        let reach_of = self.scroll.offset(1.0) + 2.0 * window_height;
        self.gather(|slot| shelves_top + slot as f32 * row < reach_of, cx);
        let there = self.there.clone();
        let failed = self.failure(cx);
        let all = shelves_top + there.len() as f32 * row + 16.0;
        self.scroll.set_limit((all - window_height).max(0.0).into());
        if self.scroll.advance(now) {
            window.request_animation_frame();
        }
        let offset = self.scroll.offset(window.scale_factor());
        let is_seen = |from: f32, height: f32| from - offset < window_height + 60.0 && from + height - offset > -60.0;

        let is_on_shelf = there.iter().any(|&index| self.shelves[index].read(cx).focus().contains_focused(window, cx));
        self.dimmed.target =
            if tv::is_on(cx) && window.is_focus_visible() && !is_on_shelf && offset <= 0.0 { 1.0 } else { 0.0 };
        let time = self.drawn.map_or(0.0, |drawn| now.saturating_duration_since(drawn).as_secs_f64().min(0.05));
        self.dimmed.advance(Spring::from_response(0.3, 1.0), time);
        self.drawn = self.dimmed.settle(0.002, 0.02).then_some(now);
        if self.drawn.is_some() {
            window.request_animation_frame();
        }
        let shade = (self.dimmed.value > 0.0).then(|| {
            let ground = crate::design::color(DynamicColor::SYSTEM_BACKGROUND, window, cx)
                .opacity(0.55 * self.dimmed.value as f32);
            div().absolute().left_0().w_full().top(px(shelves_top - offset - 6.0)).bottom_0().bg(ground)
        });

        let mut parts: Vec<(ElementId, gpui::Div)> = Vec::new();
        let place = |from: f32| div().absolute().left_0().w_full().top(px(from - offset));
        // Drawn first, since its light lies behind everything.
        if is_seen(0.0, top + hero_height + 140.0) {
            parts.push(match &failed {
                None => ("hero".into(), place(top).child(self.hero.clone())),
                Some(words) => (
                    "sorry".into(),
                    place(top).child(words.clone().button(Some(self.again.clone())).within(hero_height, window, cx)),
                ),
            });
        }
        if failed.is_none() {
            for (slot, &index) in there.iter().enumerate() {
                let from = shelves_top + slot as f32 * (shelf_height + SECTION_GAP);
                if is_seen(from, shelf_height) {
                    let shelf = &self.shelves[index];
                    parts.push((("shelf", shelf.entity_id()).into(), place(from).child(shelf.clone())));
                }
            }
        }
        let order = there.iter().map(|&index| self.shelf_keys[index].clone()).chain([if failed.is_some() {
            "sorry"
        } else {
            "hero"
        }
        .into()]);
        let turn = self.turns.of(order);
        // With its last card the whole shelf goes.
        let store = self.store.read(cx);
        let dissolves = store.dissolved().filter(|_| store.going().is_empty()).and_then(|_| {
            let index = self.contents.iter().position(|content| *content == Content::Going)?;
            Some(("shelf", self.shelves[index].entity_id()))
        });
        // On the picture, where one looks for what the page is about.
        let chooser = (!self.tab.categories().is_empty() && is_seen(top, 60.0)).then(|| {
            let mut buttons = Vec::new();
            if self.category.is_some() {
                buttons.push(("leave", reach(&self.leave, window, cx)));
            }
            buttons.push(("choose", reach(&self.choose, window, cx)));
            div()
                .absolute()
                .left(px(grid.margin + CHOOSER))
                .top(px(top + CHOOSER - offset))
                .child(flow("chooser").flex_row().gap(px(10.0)).keeps_size().items(buttons))
        });
        div()
            .id(("page", self.tab as usize))
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_scroll(cx.listener(|page, event: &gpui::ScrollEvent, _, cx| {
                let ([_, down], exact) = ways(&event.delta);
                if page.scroll.wheel(down, exact, cx.background_executor().now()) {
                    cx.notify();
                }
            }))
            .child(flow("parts").absolute().inset_0().keeps_size().turns_with(turn).dissolves(dissolves).items(parts))
            .children(shade)
            .children(chooser)
            .child(scroll_bar(&mut self.scroll, [BAR, 6.0], window, cx))
    }
}

impl Page {
    /// Why there is nothing at all to see.
    fn failure(&self, cx: &mut Context<Self>) -> Option<Empty> {
        // Looking up the profile for an empty-state message copies account data. A page with
        // titles or a pending first list doesn't need a message at all.
        let empty = |store: &Store| {
            if store.backend.catalog.has_limit() {
                let words = t("Nothing here is within the age limit of this profile.");
                Some(Empty::new(&empty::LIMIT, t("Nothing here")).line(words))
            } else {
                self.category.is_some().then(|| Empty::new(&empty::SCREEN, t("Nothing here")))
            }
        };
        self.store.update(cx, |store, cx| {
            let mut why = None;
            for content in &self.contents {
                let Content::List(list) = content else { continue };
                let listing = store.list(list, cx);
                let is_empty = listing.has_nothing();
                match &listing.progress {
                    Progress::Failed(words) => why = Some(Empty::failed(words.clone())),
                    // All of it was above the limit.
                    Progress::Ready if is_empty => {
                        if why.is_none() {
                            why = Some(empty(store)?);
                        }
                    }
                    Progress::Loading | Progress::Ready => return None,
                }
            }
            why.or_else(|| empty(store))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn title(id: &str, name: &str) -> Rc<Title> {
        Rc::new(Title { id: id.into(), name: name.into(), year: Some(2026), ..Title::of_file(Path::new("a.mkv")) })
    }

    #[test]
    fn scrolling_past_local_and_pending_rows_reuses_the_shared_shelves() {
        let mut shared = Shared::default();
        let mut list = Rc::new(vec![title("a", "One")]);
        let rows = |shared: &Shared, list: &Rc<Vec<Rc<Title>>>, waits| {
            vec![(shared.empty.clone(), false), (list.clone(), false), (shared.empty.clone(), waits)]
        };
        assert!(shared.update(rows(&shared, &list, true)));
        let first = shared.shelves[1].clone();
        assert!(!shared.update(rows(&shared, &list, true)));
        assert!(Rc::ptr_eq(&first, &shared.shelves[1]));
        assert!(shared.update(rows(&shared, &list, false)));
        Rc::make_mut(&mut list).push(title("b", "Two"));
        assert!(shared.update(rows(&shared, &list, false)));
        assert_eq!(shared.shelves[1].len(), 2);
    }

    #[test]
    fn no_title_is_on_two_shelves() {
        let trending = [title("tt1", "Dune"), title("tt2", "Ray Gunn")];
        // The same one is known by another id elsewhere.
        let new = [title("tmdb:9", "dune"), title("tt3", "Proxies"), title("tt2", "Ray Gunn")];
        let shelves = share_out([trending.as_slice(), new.as_slice()]);
        let ids = |at: usize| shelves[at].iter().map(|title| title.id.as_str()).collect::<Vec<_>>();
        assert_eq!([ids(0), ids(1)], [vec!["tt1", "tt2"], vec!["tt3"]]);
    }

    #[test]
    fn what_a_full_shelf_leaves_out_is_there_for_the_next_one() {
        let all: Vec<_> = (0..MOST + 2).map(|at| title(&format!("tt{at}"), &format!("Film {at}"))).collect();
        let shelves = share_out([all.as_slice(), all.as_slice()]);
        assert_eq!([shelves[0].len(), shelves[1].len()], [MOST, 2]);
    }

    #[test]
    fn every_category_has_shelves_of_its_own() {
        for tab in Tab::ALL {
            for category in tab.categories() {
                let (heroes, shelves) = tab.parts(Some(category));
                assert!(!heroes.is_empty() && !shelves.is_empty(), "{category}");
                let lists: HashSet<_> = shelves
                    .iter()
                    .filter_map(|(_, content)| if let Content::List(list) = content { Some(list) } else { None })
                    .collect();
                assert_eq!(lists.len(), shelves.len(), "{category} shows one list twice");
            }
        }
    }
}
