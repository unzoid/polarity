//! What the user keeps, what they began and what they have seen, as one grid.

use crate::bin::Throw;
use crate::card::{Face, SHADOW, Written, card};
use crate::days::{self, Chosen, Days};
use crate::design::{
    BAR, GAP, Grid, HEADING_GAP, PAGE_TITLE, SECTION_GAP, SLIDE, TITLE, Turns, appearance, button, heading, paragraph,
    text_at, title,
};
use crate::empty::{self, Empty};
use crate::go::Go;
use crate::playlists::{self, Naming};
use crate::saved::Saved;
use crate::scroll::{Scroll, Scrolls, scroll_bar, ways};
use crate::shelf::{Entry, own_card};
use crate::steer::{reach, steer};
use crate::store::{Playlist, Store};
use crate::symbols;
use crate::week::{Turned, Week};
use gpui::{
    App, Bounds, Context, ElementId, Entity, FocusHandle, KeyDownEvent, MouseButton, Pixels, SharedString, Window,
    canvas, div, prelude::*, px,
};
use polarity_backend::calendar::Day;
use polarity_backend::library::name_of;
use polarity_backend::many;
use polarity_backend::marks::Status;
use polarity_backend::say;
use polarity_backend::title::{Kind, Title};
use polarity_backend::words::t;
use polarity_backend::year::Year;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::animation::Animated;
use uiui::colors::DynamicColor;
use uiui::flow::{GOES, flow, travels};
use uiui::geometry::{Affine, point};
use uiui::layer::Layer;
use uiui::letters::morph;
use uiui::text::Paragraph;
use uiui::{
    GlassButton, GlassButtonEvent, GlassButtonSize, GlassPanel, GlassTabs, Menu, MenuItem, MenuLayout, MenuSection,
    PresentationHost, PresentationResult, Source, Symbol, ValueChanged,
};

/// From the bar to the cards.
const HEADER: f32 = 66.0;
/// The same below the name of a playlist.
const TALL_HEADER: f32 = 78.0;
/// How wide the page is when all buttons at its top have words, in any language.
const ROOMY: f32 = 1040.0;
/// The bar of what can be done with the chosen cards, and how far it is from the lower edge.
const DEEDS: f32 = 52.0;
const DEEDS_EDGE: f32 = 22.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Mine,
    Going,
    Calendar,
    Seen,
    Playlists,
    Downloads,
}

impl Part {
    const ALL: [Self; 6] = [Self::Mine, Self::Going, Self::Calendar, Self::Seen, Self::Playlists, Self::Downloads];

    fn title(self) -> &'static str {
        match self {
            Self::Mine => t("My list"),
            Self::Going => t("Continue watching"),
            Self::Calendar => t("Calendar"),
            Self::Seen => t("History"),
            Self::Playlists => t("Playlists"),
            Self::Downloads => t("Downloads"),
        }
    }

    /// Why there is nothing.
    pub fn nothing(self) -> Empty {
        let (drawn, title, line) = match self {
            Self::Mine => (&empty::LIST, t("Your list is empty"), t("Titles you add to your list are kept here.")),
            Self::Going => (&empty::GOING, t("Nothing left to finish"), t("What you have not finished waits here.")),
            Self::Calendar => {
                (&empty::CALENDAR, t("No new episodes"), t("New episodes of the shows you follow are listed here."))
            }
            Self::Seen => (&empty::HISTORY, t("No history yet"), t("What you have watched is listed here.")),
            Self::Playlists => {
                (&empty::PLAYLISTS, t("No playlists yet"), t("Lists of your own, for whatever belongs together."))
            }
            Self::Downloads => (
                &empty::DOWNLOADS,
                t("No downloads yet"),
                t("What you download plays from here, also without a connection."),
            ),
        };
        Empty::new(drawn, title).line(line)
    }
}

/// Which kind of title is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Only {
    #[default]
    Everything,
    Movies,
    Shows,
    Anime,
}

impl Only {
    const ALL: [Self; 3] = [Self::Movies, Self::Shows, Self::Anime];

    fn name(self) -> &'static str {
        match self {
            Self::Everything => t("Everything"),
            Self::Movies => t("Movies"),
            Self::Shows => t("Shows"),
            Self::Anime => t("Anime"),
        }
    }

    fn symbol(self) -> Symbol {
        match self {
            Self::Everything => symbols::GRID,
            Self::Movies => symbols::FILM,
            Self::Shows => symbols::TV,
            Self::Anime => symbols::SPARKLE,
        }
    }

    fn has(self, title: &Title) -> bool {
        match self {
            Self::Everything => true,
            Self::Movies => title.kind == Kind::Movie && !title.anime,
            Self::Shows => title.kind == Kind::Series && !title.anime,
            Self::Anime => title.anime,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Order {
    #[default]
    Newest,
    Oldest,
    Name,
    Rating,
}

impl Order {
    const ALL: [Self; 4] = [Self::Newest, Self::Oldest, Self::Name, Self::Rating];

    fn name(self) -> &'static str {
        match self {
            Self::Newest => t("Newest first"),
            Self::Oldest => t("Oldest first"),
            Self::Name => t("A to Z"),
            Self::Rating => t("Your rating"),
        }
    }
}

/// The entries of a kind in an order. They come with the newest first.
fn sorted(entries: &[Entry], only: Only, order: Order) -> Vec<Entry> {
    let mut left: Vec<_> = entries.iter().filter(|entry| only.has(&entry.title)).cloned().collect();
    match order {
        Order::Newest => {}
        Order::Oldest => left.reverse(),
        Order::Name => left.sort_by_cached_key(|entry| entry.title.name.to_lowercase()),
        Order::Rating => left.sort_by_key(|entry| std::cmp::Reverse(entry.score())),
    }
    left
}

/// The cards that are chosen, while they can be.
#[derive(Clone, Debug, Default)]
struct Picked {
    keys: HashSet<SharedString>,
    /// The one that was pressed last, from which on many can be chosen at once.
    last: Option<SharedString>,
}

impl Picked {
    /// Chooses a card or lets it go. With `is_far`, all from the last one to it are chosen.
    fn press(&mut self, key: &SharedString, is_far: bool, order: &[SharedString]) {
        let place = |key: &SharedString| order.iter().position(|other| other == key);
        let from = self.last.as_ref().filter(|_| is_far).and_then(place);
        if let (Some(from), Some(to)) = (from, place(key)) {
            self.keys.extend(order[from.min(to)..=from.max(to)].iter().cloned());
        } else if !self.keys.remove(key) {
            self.keys.insert(key.clone());
        }
        self.last = Some(key.clone());
    }

    /// Chooses all, or none if all are.
    fn press_all(&mut self, order: &[SharedString]) {
        if self.has_all(order) {
            self.keys.clear();
        } else {
            self.keys = order.iter().cloned().collect();
        }
    }

    fn has_all(&self, order: &[SharedString]) -> bool {
        !order.is_empty() && order.iter().all(|key| self.keys.contains(key))
    }
}

/// What the items of the filter's menu begin with. A number comes after it.
const ONLY: &str = "filter only ";
const SHOWN: &str = "filter shown ";
const ORDER: &str = "filter order ";

/// What of the user's own titles is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shown {
    /// What they put on their list.
    #[default]
    Kept,
    With(Status),
    Rated,
}

impl Shown {
    const ALL: [Self; 7] = [
        Self::Kept,
        Self::With(Status::Watching),
        Self::With(Status::Planned),
        Self::With(Status::Completed),
        Self::With(Status::Paused),
        Self::With(Status::Dropped),
        Self::Rated,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Kept => t("On my list"),
            Self::With(status) => status.name(),
            Self::Rated => t("Rated"),
        }
    }

    fn symbol(self) -> Symbol {
        match self {
            Self::Kept => symbols::LIST,
            Self::With(Status::Watching | Status::Again) => symbols::PLAY_CIRCLE,
            Self::With(Status::Planned) => symbols::CLOCK,
            Self::With(Status::Completed) => symbols::DONE,
            Self::With(Status::Paused) => symbols::PAUSE_CIRCLE,
            Self::With(Status::Dropped) => symbols::DROPPED,
            Self::Rated => symbols::STAR,
        }
    }

    fn has(self, status: Option<Status>, entry: &Entry) -> bool {
        // Whoever sees it again is watching it.
        let status = status.map(|status| if status == Status::Again { Status::Watching } else { status });
        match self {
            Self::Kept => false,
            Self::With(wanted) => status == Some(wanted),
            Self::Rated => entry.score() > 0,
        }
    }

    fn entries(self, store: &Store) -> Vec<Entry> {
        store
            .stands()
            .iter()
            .filter(|(status, entry)| self.has(*status, entry))
            .map(|(_, entry)| entry.clone())
            .collect()
    }

    fn counts(store: &Store) -> [usize; 7] {
        let mut counts = [0; 7];
        counts[0] = store.mine().len();
        for (status, entry) in store.stands().iter() {
            let status = status.map(|status| if status == Status::Again { Status::Watching } else { status });
            match status {
                Some(Status::Watching) => counts[1] += 1,
                Some(Status::Planned) => counts[2] += 1,
                Some(Status::Completed) => counts[3] += 1,
                Some(Status::Paused) => counts[4] += 1,
                Some(Status::Dropped) => counts[5] += 1,
                _ => {}
            }
            if entry.score() > 0 {
                counts[6] += 1;
            }
        }
        counts
    }
}

#[derive(Default)]
struct LibraryCache {
    valid: bool,
    part: Part,
    shown: Shown,
    open: Option<String>,
    only: Only,
    order: Order,
    day: Option<Day>,
    own_version: u64,
    downloads_version: u64,
    entries: Vec<Entry>,
    /// How the downloads are ordered, while they are what is seen.
    saved: Saved,
    queued: usize,
    /// What tells the cards apart, in the order they are in.
    keys: Vec<SharedString>,
    has_any: bool,
    turn: usize,
}

/// Cards that belong together, and what stands above them.
struct Section {
    name: Option<SharedString>,
    cards: Range<usize>,
}

/// How much room the name of a section takes.
const NAME: f32 = TITLE.line_height as f32 + HEADING_GAP;

/// What was seen on one day.
struct OneDay {
    day: Day,
    entries: Vec<Entry>,
    /// The year it was looked up in. After anything was seen there is another one.
    year: Rc<Year>,
}

impl OneDay {
    fn of(day: Day, store: &Store) -> Self {
        Self { day, entries: store.seen_on(day), year: store.year().clone() }
    }
}

pub struct Library {
    store: Entity<Store>,
    part: Part,
    /// Where another part comes from.
    way: f64,
    turns: Turns,
    shown: Shown,
    parts: Entity<GlassTabs>,
    only: Only,
    order: Order,
    /// The cards that are chosen, while they can be.
    picked: Option<Picked>,
    host: Entity<PresentationHost>,
    /// The playlist that is open.
    open: Option<String>,
    flight: Option<Flight>,
    /// Where the name at the top of a playlist was drawn last, and when.
    named: Rc<Cell<Option<(Bounds<Pixels>, Instant)>>>,
    days: Option<Entity<Days>>,
    week: Entity<Week>,
    /// The only day of the history that is shown, and what was seen on it.
    day: Option<OneDay>,
    /// The one whose menu is open, or that is about to be deleted.
    asked: Option<String>,
    /// The menu is open that says where the chosen titles go.
    is_adding: bool,
    filter: Entity<GlassButton>,
    select: Entity<GlassButton>,
    all: Entity<GlassButton>,
    done: Entity<GlassButton>,
    add: Entity<GlassButton>,
    remove: Entity<GlassButton>,
    deeds: GlassPanel,
    create: Entity<GlassButton>,
    leave: Entity<GlassButton>,
    more: Entity<GlassButton>,
    cache: LibraryCache,
    scroll: Scroll,
    focus: FocusHandle,
}

/// The name of a playlist on its way between its card and the top of its page. It is never there twice: neither
/// the card nor the page has it while it travels.
struct Flight {
    list: String,
    /// 0 on the card, 1 at the top of the page.
    way: Animated,
    last: Instant,
    name: SharedString,
    /// The name in the letters of the page, once they are laid out.
    text: Option<Rc<Paragraph>>,
    card: Rc<RefCell<Option<Written>>>,
    /// The card was looked for and is not there, so the name fades where it is.
    missed: Rc<Cell<bool>>,
    seen: f64,
    /// Whether the page is still to be opened or closed. That happens a frame later, once the name is drawn on its way,
    /// so that the page that goes has no copy of it.
    turns: Option<bool>,
}

/// How long ago the name at the top may have been drawn to go back from there.
const DRAWN: Duration = Duration::from_millis(500);

impl Library {
    pub fn new(
        store: Entity<Store>,
        host: &Entity<PresentationHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let parts = cx.new(|cx| GlassTabs::new(Part::ALL.map(Part::title), Some(0), cx));
        cx.subscribe(&parts, |library, _, ValueChanged(index): &ValueChanged<usize>, cx| {
            library.show(Part::ALL[*index], cx)
        })
        .detach();
        let own = |cx: &mut Context<Self>, make: &dyn Fn(&mut Context<GlassButton>) -> GlassButton| {
            cx.new(|cx| make(cx).size(GlassButtonSize::Medium))
        };
        let filter = own(cx, &|cx| GlassButton::symbol(symbols::FILTER, t("Sort and Filter"), cx).opens_menu());
        let add =
            own(cx, &|cx| GlassButton::title(t("Add to Playlist"), cx).with_symbol(symbols::LIST).bare().opens_menu());
        cx.subscribe_in(&filter, window, |library, _, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                library.open_filter(window, cx);
            }
        })
        .detach();
        cx.subscribe_in(&add, window, |library, _, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                library.open_lists(window, cx);
            }
        })
        .detach();
        let medium = |title: &'static str| {
            move |cx: &mut Context<GlassButton>| GlassButton::title(title, cx).size(GlassButtonSize::Medium)
        };
        let select =
            button(medium(t("Select")), window, cx, |library: &mut Self, window, cx| library.start(None, window, cx));
        let all = button(
            move |cx| medium(t("Select All"))(cx).with_symbol(symbols::DONE).bare(),
            window,
            cx,
            |library: &mut Self, _, cx| library.pick_all(cx),
        );
        let done = button(
            move |cx| medium(t("Done"))(cx).prominent(),
            window,
            cx,
            |library: &mut Self, _, cx| {
                library.stop(cx);
            },
        );
        let remove = button(
            move |cx| medium(t("Remove"))(cx).with_symbol(Symbol::TRASH).bare(),
            window,
            cx,
            |library: &mut Self, _, cx| library.throw(cx),
        );
        let create = button(
            |cx| GlassButton::title(t("New Playlist"), cx).with_symbol(Symbol::PLUS).size(GlassButtonSize::Medium),
            window,
            cx,
            |library: &mut Self, window, cx| library.ask_for_name(window, cx),
        );
        let leave = button(
            |cx| GlassButton::symbol(symbols::BACK, t("Back"), cx).size(GlassButtonSize::Medium),
            window,
            cx,
            |library: &mut Self, _, cx| {
                library.back(cx);
            },
        );
        let more = cx
            .new(|cx| GlassButton::symbol(Symbol::ELLIPSIS, t("More"), cx).size(GlassButtonSize::Medium).opens_menu());
        cx.subscribe_in(&more, window, |library, button, event: &GlassButtonEvent, window, cx| {
            if let (GlassButtonEvent::MenuWanted, Some(list)) = (event, library.open.clone()) {
                library.ask_about(list, button.clone().into(), window, cx);
            }
        })
        .detach();
        cx.subscribe(host, |library, _, result: &PresentationResult, cx| {
            let (asked, is_adding) = (library.asked.take(), std::mem::take(&mut library.is_adding));
            match (result, asked) {
                (PresentationResult::Action(act), Some(list)) => library.act(act, list, cx),
                (PresentationResult::Action(act), None) if is_adding => {
                    let titles = library.chosen_titles();
                    let store = library.store.clone();
                    // A new list has to be named first.
                    if act != playlists::NEW {
                        library.stop(cx);
                    }
                    // The button to choose is back by then, where the eye goes from the bar that leaves.
                    if playlists::put(act, titles, &store, cx) {
                        library.select.update(cx, |select, cx| select.tell(t("Added"), cx));
                    }
                }
                (PresentationResult::Action(act), None) => library.choose(act, cx),
                (PresentationResult::Cancelled, _) => {}
            }
        })
        .detach();
        cx.observe(&store, |library, store, cx| {
            let store = store.read(cx);
            if let Some(shown) = library.day.as_mut().filter(|shown| !Rc::ptr_eq(&shown.year, store.year())) {
                *shown = OneDay::of(shown.day, store);
            }
        })
        .detach();
        let week = cx.new(|cx| Week::new(store.clone(), window, cx));
        cx.subscribe(&week, |library, _, _: &Turned, cx| {
            library.scroll = Scroll::default();
            cx.notify();
        })
        .detach();
        Self {
            store,
            week,
            days: None,
            day: None,
            part: Part::default(),
            way: 0.0,
            turns: Turns::default(),
            shown: Shown::default(),
            parts,
            only: Only::default(),
            order: Order::default(),
            picked: None,
            host: host.clone(),
            open: None,
            flight: None,
            named: Rc::default(),
            asked: None,
            is_adding: false,
            filter,
            select,
            all,
            done,
            add,
            remove,
            deeds: GlassPanel::capsule(),
            create,
            leave,
            more,
            cache: LibraryCache::default(),
            scroll: Scroll::default(),
            focus: cx.focus_handle(),
        }
    }

    fn days(&mut self, cx: &mut Context<Self>) -> Entity<Days> {
        if let Some(days) = &self.days {
            return days.clone();
        }
        let year = self.store.read(cx).year().clone();
        let days = cx.new(|_| Days::new(year));
        cx.subscribe(&days, |library, _, Chosen(day): &Chosen, cx| {
            library.day = day.map(|day| OneDay::of(day, library.store.read(cx)));
            cx.notify();
        })
        .detach();
        self.days = Some(days.clone());
        days
    }

    /// What can be done with a playlist.
    fn ask_about(&mut self, list: String, from: Source, window: &mut Window, cx: &mut Context<Self>) {
        let menu = Menu::new()
            .section([MenuItem::new("rename", t("Rename…")).symbol(symbols::PENCIL)])
            .section([MenuItem::new("delete", t("Delete…")).symbol(Symbol::TRASH).destructive()]);
        self.asked = Some(list);
        self.host.update(cx, |host, cx| host.present_menu(menu, from, window, cx));
    }

    fn act(&mut self, act: &str, list: String, cx: &mut Context<Self>) {
        let playlists = self.store.read(cx).playlists().clone();
        let Some(Playlist { name, .. }) = playlists.iter().find(|known| known.id == list) else { return };
        match act {
            "rename" => self.store.update(cx, |_, cx| cx.emit(Go::Name(Naming::Again { list, name: name.clone() }))),
            "delete" => {
                // What is on it goes with it, if that is what is seen.
                let cards = match &self.open {
                    Some(open) if *open == list => self.cache.keys.clone(),
                    _ => vec![list.clone().into()],
                };
                self.throw_lists(vec![list], cards, cx);
            }
            _ => {}
        }
    }

    /// Asks whether playlists may go away. `cards` are what goes into the bin for that.
    fn throw_lists(&mut self, lists: Vec<String>, cards: Vec<SharedString>, cx: &mut Context<Self>) {
        let title = match self.store.read(cx).playlists().iter().find(|list| lists == [list.id.as_str()]) {
            Some(Playlist { name, .. }) => say!("Delete “{name}”?"; name = name),
            None => many!(lists.len(); "Delete 1 playlist?", "Delete {} playlists?"),
        };
        let own = cx.weak_entity();
        self.ask_bin(cards, title, t("The titles stay in the catalog.").into(), t("Delete"), cx, move |store, cx| {
            own.update(cx, |library, cx| {
                if library.open.as_ref().is_some_and(|open| lists.contains(open)) {
                    library.flight = None;
                    library.turn_back(cx);
                }
            })
            .ok();
            for list in &lists {
                if let Err(error) = store.read(cx).backend.core.playlist_delete(list) {
                    tracing::error!("the playlist was not deleted: {error}");
                }
            }
        });
    }

    /// Shows the question whether something may go away, with its cards in the bin. `then` takes it away.
    fn ask_bin(
        &mut self,
        cards: Vec<SharedString>,
        title: String,
        message: String,
        action: &'static str,
        cx: &mut Context<Self>,
        then: impl Fn(&Entity<Store>, &mut App) + 'static,
    ) {
        let (own, store) = (cx.weak_entity(), self.store.clone());
        let throw = Throw {
            cards: cards.into_iter().map(ElementId::from).collect(),
            title: title.into(),
            message: message.into(),
            action,
            then: Box::new(move |cx| {
                own.update(cx, |library, cx| library.stop(cx)).ok();
                then(&store, cx);
                store.update(cx, |store, cx| {
                    store.refresh_own(cx);
                    store.refresh_downloads(cx);
                });
            }),
        };
        self.store.update(cx, |_, cx| cx.emit(Go::Throw(Rc::new(throw))));
    }

    /// The chosen cards, in the order they are in.
    fn chosen(&self) -> Vec<SharedString> {
        let Some(picked) = &self.picked else { return Vec::new() };
        self.cache.keys.iter().filter(|key| picked.keys.contains(*key)).cloned().collect()
    }

    fn chosen_entries(&self) -> Vec<Entry> {
        let Some(picked) = &self.picked else { return Vec::new() };
        self.cache.entries.iter().filter(|entry| picked.keys.contains(&entry.key)).cloned().collect()
    }

    /// The chosen titles with what each is kept by.
    fn chosen_titles(&self) -> Vec<(Rc<Title>, String)> {
        let mut known = HashSet::new();
        let all = self.chosen_entries().into_iter().map(|entry| (entry.title.clone(), entry.id()));
        all.filter(|(_, id)| known.insert(id.clone())).collect()
    }

    /// What is done with the chosen cards when they go away, or `None` where that isn't for them to say.
    fn removal(&self) -> Option<&'static str> {
        match self.part {
            Part::Playlists if self.open.is_none() => Some(t("Delete")),
            Part::Downloads => Some(t("Delete")),
            // How it stands with a title comes from what was seen of it.
            Part::Mine if self.shown != Shown::Kept => None,
            Part::Calendar => None,
            Part::Mine | Part::Going | Part::Seen | Part::Playlists => Some(t("Remove")),
        }
    }

    /// Asks whether what is chosen may go away.
    fn throw(&mut self, cx: &mut Context<Self>) {
        let (cards, entries) = (self.chosen(), self.chosen_entries());
        let Some(action) = self.removal().filter(|_| !cards.is_empty()) else { return };
        if self.part == Part::Playlists && self.open.is_none() {
            let lists = cards.iter().map(ToString::to_string).collect();
            return self.throw_lists(lists, cards, cx);
        }
        let (part, open) = (self.part, self.open.clone());
        let list = open.as_ref().and_then(|open| {
            self.store.read(cx).playlists().iter().find(|list| list.id == *open).map(|list| list.name.clone())
        });
        let title = match part {
            Part::Downloads => many!(cards.len(); "Delete 1 download?", "Delete {} downloads?"),
            _ => many!(cards.len(); "Remove 1 title?", "Remove {} titles?"),
        };
        let message = match (part, list) {
            (_, Some(name)) => say!("It goes off “{name}” and stays in the catalog."; name = name),
            (Part::Downloads, _) => t("The files are deleted from this computer.").to_owned(),
            (Part::Going, _) => t("Where you stopped is forgotten.").to_owned(),
            (Part::Seen, _) => t("It counts as not watched, also at the services you connected.").to_owned(),
            _ => t("What you have seen and rated stays.").to_owned(),
        };
        self.ask_bin(cards, title, message, action, cx, move |store, cx| {
            let backend = store.read(cx).backend.clone();
            for entry in &entries {
                let (title, id) = (&entry.title, entry.id());
                match (part, &open, &entry.download) {
                    (Part::Downloads, _, Some(download)) => drop(backend.core.download_delete(&download.id)),
                    (Part::Going, ..) => backend.stop_going_on(&id),
                    (Part::Seen, ..) => backend.forget(title, &id),
                    (Part::Playlists, Some(list), _) => {
                        // It is on the list by the id it has there.
                        if let Err(error) = backend.core.playlist_remove_item(list, &title.id) {
                            tracing::error!("the playlist was not saved: {error}");
                        }
                    }
                    (Part::Mine, ..) if backend.is_kept(&title.id) => backend.toggle_planned(title, &title.id),
                    _ => {}
                }
            }
        });
    }

    /// Lets cards be chosen from now on.
    fn start(&mut self, first: Option<&SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        let mut picked = Picked::default();
        if let Some(first) = first {
            picked.press(first, false, &self.cache.keys);
        }
        self.picked = Some(picked);
        // The button that was pressed goes away.
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Nothing can be chosen any more. Returns whether it could.
    pub fn stop(&mut self, cx: &mut Context<Self>) -> bool {
        let could = self.picked.take().is_some();
        if could {
            cx.notify();
        }
        could
    }

    fn pick_all(&mut self, cx: &mut Context<Self>) {
        if let Some(picked) = &mut self.picked {
            picked.press_all(&self.cache.keys);
            cx.notify();
        }
    }

    /// A card was pressed. Returns whether that was to choose it.
    fn pick(&mut self, key: &SharedString, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_far = window.modifiers().shift;
        let can_pick = self.can_pick();
        match &mut self.picked {
            Some(picked) => {
                picked.press(key, is_far, &self.cache.keys);
                cx.notify();
            }
            None if is_far && can_pick => self.start(Some(key), window, cx),
            None => return false,
        }
        true
    }

    /// The same for a card that stands for some of them. They are chosen together, or none is.
    fn pick_some(&mut self, keys: &[SharedString], window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let [key] = keys {
            return self.pick(key, window, cx);
        }
        let Some(picked) = &mut self.picked else { return false };
        let has_all = picked.has_all(keys);
        for key in keys {
            if has_all {
                picked.keys.remove(key);
            } else {
                picked.keys.insert(key.clone());
            }
        }
        picked.last = keys.last().cloned();
        cx.notify();
        true
    }

    fn can_pick(&self) -> bool {
        // On one day of the history there are only some of the episodes of a show.
        self.part != Part::Calendar && self.day.is_none() && !self.cache.keys.is_empty()
    }

    /// Whether a key means the chosen cards.
    fn pick_by_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        let command = modifiers.secondary(cx) && !modifiers.alt && !modifiers.shift;
        if self.part == Part::Calendar && command {
            match event.keystroke.key.as_str() {
                "-" => self.week.update(cx, |week, cx| week.zoom(true, None, cx)),
                "=" | "+" => self.week.update(cx, |week, cx| week.zoom(false, None, cx)),
                _ => {}
            }
        }
        if !self.can_pick() {
            return;
        }
        match event.keystroke.key.as_str() {
            "a" if command => {
                if self.picked.is_none() {
                    self.start(None, window, cx);
                }
                self.pick_all(cx);
            }
            "escape" if self.picked.is_some() && !modifiers.modified() => drop(self.stop(cx)),
            "delete" | "backspace" if self.picked.is_some() && !modifiers.modified() => self.throw(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Whether not all is shown.
    fn is_narrowed(&self) -> bool {
        self.only != Only::Everything || self.part == Part::Mine && self.shown != Shown::Kept
    }

    /// What was looked for on one page is not what is looked for on the next one. The order stays.
    fn widen(&mut self) {
        (self.only, self.shown) = (Only::default(), Shown::default());
    }

    fn open_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mark = |prefix: &str, index: usize, name: &'static str, is_on: bool| {
            MenuItem::new(format!("{prefix}{index}"), name).checked(is_on)
        };
        let kinds = Only::ALL.into_iter().enumerate();
        let kinds = kinds.map(|(index, only)| mark(ONLY, index, only.name(), only == self.only).symbol(only.symbol()));
        let mut menu = Menu::new().section(MenuSection::new(kinds).layout(MenuLayout::Medium));
        let store = self.store.read(cx);
        if self.part == Part::Mine && !store.stands().is_empty() {
            let counts = Shown::counts(store);
            let all = Shown::ALL.into_iter().zip(counts).enumerate();
            let there = all.filter(|(_, (shown, count))| *count > 0 || *shown == self.shown || *shown == Shown::Kept);
            let rows = there.map(|(index, (shown, count))| {
                mark(SHOWN, index, shown.name(), shown == self.shown).symbol(shown.symbol()).badge(count.to_string())
            });
            menu = menu.section(MenuSection::new(rows).title(t("Filter")));
        }
        let orders = Order::ALL.into_iter().enumerate();
        // Not everything can be rated.
        let orders = orders.filter(|(_, order)| *order != Order::Rating || self.part != Part::Downloads);
        let orders = orders.map(|(index, order)| mark(ORDER, index, order.name(), order == self.order));
        let sort = MenuItem::new("filter sort", t("Order")).subtitle(self.order.name()).symbol(Symbol::SORT);
        menu = menu.section([sort.submenu(Menu::new().section(orders))]);
        self.host.update(cx, |host, cx| host.present_menu(menu, self.filter.clone(), window, cx));
    }

    fn open_lists(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let titles = self.chosen_titles();
        if titles.is_empty() {
            return;
        }
        let menu = playlists::menu_for(&titles, self.store.read(cx));
        self.is_adding = true;
        self.host.update(cx, |host, cx| host.present_menu(menu, self.add.clone(), window, cx));
    }

    /// Asks for the name of a new playlist on a tray out of its button. The tray goes into the card of the playlist
    /// once that is made.
    fn ask_for_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| playlists::Name::in_tray(self.store.clone(), window, cx));
        let before: HashSet<String> = self.store.read(cx).playlists().iter().map(|list| list.id.clone()).collect();
        cx.subscribe(&name, move |library, _, named: &playlists::Named, cx| match named {
            playlists::Named::Turned => {}
            playlists::Named::Done | playlists::Named::Made => {
                let lists = library.store.read(cx).playlists().clone();
                let made = lists.iter().find(|list| !before.contains(&list.id)).map(|list| list.id.clone());
                let Some(made) = made else { return library.host.update(cx, |host, cx| host.dismiss(cx)) };
                let card = std::cell::RefCell::new(None);
                let place = move |window: &Window, cx: &App| {
                    let mut card = card.borrow_mut();
                    if card.is_none() {
                        *card = crate::card::Taken::of(&SharedString::from(made.clone()).into(), window, cx);
                    }
                    let at = card.as_ref()?.place(cx);
                    let side = |value: gpui::Pixels| f64::from(f32::from(value));
                    Some(uiui::geometry::rect(
                        side(at.origin.x),
                        side(at.origin.y),
                        side(at.size.width),
                        side(at.size.height),
                    ))
                };
                library.host.update(cx, |host, cx| host.dismiss_into(place, cx));
            }
            playlists::Named::Brought(list) => {
                library.host.update(cx, |host, cx| host.dismiss(cx));
                library.open_list(list.clone(), cx);
            }
        })
        .detach();
        let tray = playlists::Name::tray(&name, cx);
        self.host.update(cx, |host, cx| host.present_tray(tray, Some(self.create.clone()), window, cx));
    }

    /// Shows what was chosen in the menu of the filter.
    fn choose(&mut self, act: &str, cx: &mut Context<Self>) {
        let number = |prefix: &str| act.strip_prefix(prefix).and_then(|number| number.parse::<usize>().ok());
        if let Some(only) = number(ONLY).and_then(|index| Only::ALL.get(index)) {
            self.only = if self.only == *only { Only::Everything } else { *only };
        } else if let Some(shown) = number(SHOWN).and_then(|index| Shown::ALL.get(index)) {
            self.shown = *shown;
        } else if let Some(order) = number(ORDER).and_then(|index| Order::ALL.get(index)) {
            self.order = *order;
        } else {
            return;
        }
        self.scroll = Scroll::default();
        cx.notify();
    }

    /// Shows a playlist out of its card, whose name goes up to the top of the page.
    fn open_from_card(&mut self, list: String, window: &Window, cx: &mut Context<Self>) {
        if let Some(flight) = self.flight.as_mut().filter(|flight| flight.list == list) {
            flight.way.target = 1.0;
            return self.open_list(list, cx);
        }
        let name = self.name_of(&list, cx);
        let card = Written::of(&SharedString::from(list.clone()).into(), window, cx);
        let (Some(name), Some(card)) = (name.filter(|_| !cx.reduce_motion()), card) else {
            return self.open_list(list, cx);
        };
        self.fly(list, name, Some(card), true, cx);
    }

    fn name_of(&self, list: &str, cx: &App) -> Option<SharedString> {
        self.store.read(cx).playlists().iter().find(|known| known.id == list).map(|known| known.name.clone())
    }

    fn fly(&mut self, list: String, name: SharedString, card: Option<Written>, opens: bool, cx: &mut Context<Self>) {
        let start = if opens { 0.0 } else { 1.0 };
        self.flight = Some(Flight {
            list,
            way: Animated { target: 1.0 - start, ..Animated::at(start) },
            last: cx.background_executor().now(),
            name,
            text: None,
            card: Rc::new(RefCell::new(card)),
            missed: Rc::default(),
            seen: 1.0,
            turns: Some(opens),
        });
        cx.notify();
    }

    /// Shows a playlist.
    pub fn open_list(&mut self, list: String, cx: &mut Context<Self>) {
        self.flight = self.flight.take().filter(|flight| flight.list == list);
        self.stop(cx);
        self.widen();
        (self.open, self.scroll, self.way) = (Some(list), Scroll::default(), SLIDE);
        cx.notify();
    }

    /// Returns whether a playlist was open. Its name goes back into its card.
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(flight) = &mut self.flight {
            flight.way.target = 0.0;
            // It was not open yet.
            if flight.turns.take() == Some(true) {
                cx.notify();
                return true;
            }
        } else if let Some(list) = self.open.clone().filter(|_| self.day.is_none() && !cx.reduce_motion()) {
            let now = cx.background_executor().now();
            let named = self
                .named
                .get()
                .filter(|(place, drawn)| now.saturating_duration_since(*drawn) < DRAWN && place.bottom() > px(0.0));
            let name = self.name_of(&list, cx);
            if let (Some(_), Some(name)) = (named, name) {
                self.fly(list, name, None, false, cx);
                return true;
            }
        }
        self.turn_back(cx)
    }

    fn turn_back(&mut self, cx: &mut Context<Self>) -> bool {
        self.stop(cx);
        self.way = -SLIDE;
        let was_open = self.open.take().is_some() | self.day.take().is_some();
        if was_open {
            self.widen();
            self.scroll = Scroll::default();
            cx.notify();
        }
        was_open
    }

    fn list_card(
        &self,
        list: &Playlist,
        grid: &Grid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let line = match list.entries.len() {
            0 => t("Empty").to_owned(),
            count => many!(count; "1 title", "{} titles"),
        };
        let art = list.entries.first().map(|entry| entry.title.wide.clone()).unwrap_or_default();
        let fan = Some(list.entries.iter().take(3).map(|entry| entry.title.posters()).collect());
        let id = SharedString::from(list.id.clone());
        let pick = self.picked.as_ref().map(|picked| picked.keys.contains(&id));
        let name_is_away = self.flight.as_ref().is_some_and(|flight| flight.list == list.id);
        let (name, line) = (list.name.clone(), Some(line.into()));
        let face = Face { art, fan, pick, name, line, name_is_away, ..Face::default() };
        let (own, asked) = (cx.entity().downgrade(), list.id.clone());
        let open = move |_, window: &mut Window, cx: &mut App| {
            own.update(cx, |library, cx| {
                if !library.pick(&id, window, cx) {
                    library.open_from_card(id.to_string(), window, cx);
                }
            })
            .ok();
        };
        card(SharedString::from(list.id.clone()), face, grid.card, &self.store, open, window, cx).on_mouse_down(
            MouseButton::Right,
            cx.listener(move |library, event: &gpui::MouseDownEvent, window, cx| {
                library.ask_about(asked.clone(), event.position.into(), window, cx);
            }),
        )
    }

    pub fn show(&mut self, part: Part, cx: &mut Context<Self>) {
        (self.open, self.day, self.flight) = (None, None, None);
        self.stop(cx);
        if part == Part::Calendar {
            self.week.update(cx, |week, cx| week.show(0, cx));
            self.store.update(cx, Store::refresh_calendar);
        }
        if part == Part::Seen {
            self.days(cx);
        }
        if part == Part::Downloads {
            // Files can be gone that nobody deleted here.
            let backend = self.store.read(cx).backend.clone();
            let core = backend.core.clone();
            let looking = backend.spawn(async move { core.downloads.reconcile_missing_files() });
            let store = self.store.clone();
            cx.spawn(async move |_, cx| {
                looking.await.ok();
                store.update(cx, Store::refresh_downloads);
            })
            .detach();
        }
        if self.part != part {
            self.way = if (part as usize) < self.part as usize { -SLIDE } else { SLIDE };
            self.part = part;
            self.widen();
            self.scroll = Scroll::default();
        }
        self.parts.update(cx, |parts, cx| parts.choose(Some(part as usize), cx));
        cx.notify();
    }

    /// Moves the name that travels, and turns the page once it is drawn on its way.
    fn advance_flight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flight) = &mut self.flight else { return };
        let now = cx.background_executor().now();
        let time = now.saturating_duration_since(flight.last).as_secs_f64().min(0.05);
        flight.last = now;
        flight.way.advance(travels(), time);
        if flight.missed.get() {
            flight.seen = (flight.seen - time / GOES).max(0.0);
        }
        if let Some(opens) = flight.turns.take() {
            let list = flight.list.clone();
            cx.on_next_frame(window, move |library, _, cx| {
                let is_ours = library.flight.as_ref().is_some_and(|flight| flight.list == list);
                match opens {
                    true if is_ours && library.open.is_none() => library.open_list(list, cx),
                    false if is_ours && library.open.is_some() => {
                        library.turn_back(cx);
                    }
                    _ => {}
                }
            });
        } else if !flight.way.settle(0.001, 0.01) || flight.seen <= 0.0 {
            self.flight = None;
            return;
        }
        flight.text.get_or_insert_with(|| Rc::new(paragraph(&flight.name, PAGE_TITLE, 4000.0, 1, window)));
        window.request_animation_frame();
    }

    /// The name at the top of a playlist, which tells where it is.
    fn title(&self, name: SharedString) -> gpui::Div {
        let named = self.named.clone();
        let place =
            canvas(|_, _, _| {}, move |place, (), _, cx| named.set(Some((place, cx.background_executor().now()))));
        let is_away = self.flight.as_ref().is_some_and(|flight| self.open.as_ref() == Some(&flight.list));
        div()
            .relative()
            .ml(px(4.0))
            .child(place.absolute().inset_0())
            .child(title("name", name, PAGE_TITLE).when(is_away, |name| name.invisible()))
    }

    /// The name that travels, above all of the page.
    fn flight(&self, window: &Window, cx: &App) -> Option<impl IntoElement + use<>> {
        let flight = self.flight.as_ref()?;
        let (text, card, missed) = (flight.text.clone()?, flight.card.clone(), flight.missed.clone());
        let id = ElementId::from(SharedString::from(flight.list.clone()));
        let (way, seen, named) = (flight.way.value, flight.seen, self.named.clone());
        // The cards are only there once the playlist is closed.
        let looks = self.open.is_none();
        let label = DynamicColor::LABEL.resolve(appearance(window, cx));
        let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
            let mut card = card.borrow_mut();
            if looks && !missed.get() && card.as_ref().is_none_or(|card| card.place(cx).is_none()) {
                *card = Written::of(&id, window, cx);
                missed.set(card.is_none());
            }
            let at = |place: gpui::Point<Pixels>| {
                let place = place - bounds.origin;
                point(f64::from(f32::from(place.x)), f64::from(f32::from(place.y)))
            };
            let top = named.get().map(|(place, _)| (at(place.bottom_left()), 1.0, label));
            let from = card.as_ref().and_then(|card| {
                let (corner, part) = card.place(cx)?;
                Some((at(corner), part * card.style.size / PAGE_TITLE.size, card.ink))
            });
            let ((from, small, ink), (to, large, color)) = match (from, top) {
                (Some(from), Some(top)) => (from, top),
                (Some(only), None) | (None, Some(only)) => (only, only),
                (None, None) => return,
            };
            let mix = |from: f64, to: f64| from + (to - from) * way;
            let line = text_at(&text, 0.0, -PAGE_TITLE.line_height, ink.mix(color, way.clamp(0.0, 1.0)), window);
            let name = Layer::new();
            name.set_anchor_point(point(0.0, 0.0));
            name.set_position(point(mix(from.x, to.x), mix(from.y, to.y)));
            let part = mix(small, large);
            name.set_transform(Affine::scale(part, part));
            name.set_opacity(seen);
            name.add_sublayer(&line);
            uiui::paint(&name, bounds.origin, window.content_mask().bounds, window);
        };
        Some(canvas(|_, _, _| {}, paint).absolute().inset_0())
    }

    pub fn offset(&self) -> f64 {
        f64::from(self.scroll.offset(1.0))
    }

    pub fn scroll_up(&mut self, cx: &mut Context<Self>) {
        self.scroll.go(0.0, cx.background_executor().now());
        cx.notify();
    }

    pub fn key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let moved = steer(&mut self.scroll, key, &self.focus, window, cx);
        if moved {
            cx.notify();
        }
        moved
    }
}

impl Scrolls for Library {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

impl Render for Library {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.advance_flight(window, cx);
        let grid = Grid::of(window.viewport_size().width.into());
        let window_height = f32::from(window.viewport_size().height);
        let days_view = (self.part == Part::Seen).then(|| self.days(cx));
        let day_key = self.day.as_ref().map(|shown| shown.day);
        let store = self.store.read(cx);
        let playlists = store.playlists().clone();
        let open = self.open.as_ref().and_then(|open| playlists.iter().find(|list| list.id == *open));
        let is_calendar = self.part == Part::Calendar;
        let queued = if self.part == Part::Downloads { store.backend.queued() } else { 0 };
        let cache_hit = self.cache.valid
            && self.cache.part == self.part
            && self.cache.shown == self.shown
            && self.cache.open == self.open
            && self.cache.day == day_key
            && self.cache.only == self.only
            && self.cache.order == self.order
            && self.cache.own_version == store.own_version
            && (self.part != Part::Downloads || self.cache.downloads_version == store.downloads_version)
            && self.cache.queued == queued;
        // The playlists themselves.
        let lists = if self.part == Part::Playlists && open.is_none() { &playlists[..] } else { &[] };
        if !cache_hit {
            let mine;
            let all = match self.part {
                Part::Mine if self.shown == Shown::Kept => store.mine(),
                Part::Mine => {
                    mine = self.shown.entries(store);
                    &mine[..]
                }
                Part::Going => store.going(),
                Part::Seen => self.day.as_ref().map_or_else(|| store.seen(), |shown| &shown.entries),
                Part::Downloads => store.downloads(),
                Part::Playlists => open.map_or(&[][..], |list| &list.entries),
                Part::Calendar => &[],
            };
            let has_any = !all.is_empty();
            let mut entries = sorted(all, self.only, self.order);
            self.cache.queued = queued;
            self.cache.saved = Saved::default();
            if self.part == Part::Downloads {
                self.cache.saved = Saved::of(entries).known(store);
                entries = self.cache.saved.entries.clone();
            }
            // The cards that are in both glide to their new places after anything was sorted or chosen.
            let keys = lists.iter().map(|list| list.id.clone().into());
            let keys: Vec<SharedString> = keys.chain(entries.iter().map(|entry| entry.key.clone())).collect();
            self.cache.turn = self.turns.of(keys.iter().cloned());
            // What is not there any more can't be chosen either.
            if let Some(picked) = &mut self.picked
                && !picked.keys.is_empty()
            {
                let visible: HashSet<_> = keys.iter().collect();
                picked.keys.retain(|key| visible.contains(key));
            }
            self.cache.keys = keys;
            self.cache.entries = entries;
            self.cache.has_any = has_any;
            self.cache.part = self.part;
            self.cache.shown = self.shown;
            self.cache.open = self.open.clone();
            self.cache.day = day_key;
            (self.cache.only, self.cache.order) = (self.only, self.order);
            self.cache.own_version = store.own_version;
            self.cache.downloads_version = store.downloads_version;
            self.cache.valid = true;
        }
        let has_any = self.cache.has_any;
        let entries = &self.cache.entries;
        let count = lists.len().max(entries.len());
        let saved = Some(&self.cache.saved).filter(|saved| self.part == Part::Downloads && !saved.is_empty());
        let head = BAR + if open.is_some() { TALL_HEADER } else { HEADER };
        let year = (self.part == Part::Seen && !store.seen().is_empty()).then(|| store.year().clone());
        let width = grid.width - 2.0 * grid.margin;
        let top = head + if year.is_some() { days::height(width) + SECTION_GAP - GAP } else { 0.0 };
        let parts = match &self.day {
            _ if saved.is_some() => Vec::new(),
            Some(shown) => vec![Section { name: Some(name_of(shown.day).into()), cards: 0..count }],
            None => vec![Section { name: None, cards: 0..count }],
        };
        let mut end = top;
        // Each with where it begins.
        let parts: Vec<_> = parts
            .into_iter()
            .map(|section| {
                let own = end;
                let head = if section.name.is_some() { NAME } else { 0.0 };
                end += head
                    + section.cards.len().div_ceil(grid.columns) as f32 * grid.row()
                    + if head > 0.0 { SECTION_GAP - GAP } else { 0.0 };
                (section, own, own + head)
            })
            .collect();
        if let Some(saved) = saved {
            end = top + saved.height(&grid);
        }
        if is_calendar {
            end = top + self.week.read(cx).height(width, cx);
        }
        end += if self.picked.is_some() { DEEDS + 2.0 * DEEDS_EDGE } else { 20.0 };
        self.scroll.set_limit((end - window_height).max(0.0).into());
        if self.scroll.advance(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let offset = self.scroll.offset(window.scale_factor());
        let store = self.store.clone();
        let names: Vec<_> = parts
            .iter()
            .filter_map(|(section, y, _)| {
                let key = section.name.clone()?;
                let name = heading(key.clone(), TITLE, DynamicColor::LABEL, window);
                Some((
                    ElementId::from((ElementId::from(key), "section")),
                    div().absolute().left(px(grid.margin)).top(px(y - offset)).child(name),
                ))
            })
            .collect();
        let seen = parts.iter().flat_map(|(section, _, top)| {
            let (cards, top) = (section.cards.clone(), *top);
            grid.seen(cards.len(), offset - top, window_height)
                .map(move |index| (cards.start + index, grid.place(index), top))
        });
        let cards: Vec<_> = seen
            .map(|(index, [x, y], top)| {
                let (key, card) = match lists.get(index) {
                    Some(list) => (
                        SharedString::from(list.id.clone()),
                        self.list_card(list, &grid, window, cx).into_any_element(),
                    ),
                    None => {
                        let entry = &entries[index];
                        let pick = self.picked.as_ref().map(|picked| picked.keys.contains(&entry.key));
                        let (own, store_of, pressed) = (cx.entity().downgrade(), store.clone(), entry.clone());
                        let open = move |zoom, window: &mut Window, cx: &mut App| {
                            let is_picked = own.update(cx, |library, cx| library.pick(&pressed.key, window, cx));
                            if !is_picked.unwrap_or(false) {
                                store_of.update(cx, |_, cx| cx.emit(pressed.go(zoom)));
                            }
                        };
                        let card = own_card(entry, grid.card, pick, open, &store, window, cx);
                        (entry.key.clone(), card.into_any_element())
                    }
                };
                (key, div().absolute().left(px(x)).top(px(top + y - offset)).child(card))
            })
            .collect();
        let saved = saved.map(|saved| {
            let own = cx.entity().downgrade();
            let press = Rc::new(move |keys: &[SharedString], window: &mut Window, cx: &mut App| {
                own.update(cx, |library, cx| library.pick_some(keys, window, cx)).unwrap_or(false)
            });
            let pick = |entry: &Entry| self.picked.as_ref().map(|picked| picked.keys.contains(&entry.key));
            saved.view(&grid, [top - offset, window_height], pick, press, &store, window, cx)
        });
        let has_saved = saved.is_some();
        let cards = if let Some(saved) = saved { saved } else { cards };
        let unlike = |line: &'static str| Empty::new(&empty::FILTER, t("No matches")).line(line);
        let nothing = (count == 0 && !is_calendar && !has_saved).then(|| match open {
            _ if has_any => unlike(t("Nothing here is like that.")),
            Some(_) => {
                Empty::new(&empty::PLACE, t("This playlist is empty")).line(t("The menu of a title puts it here."))
            }
            None if self.part == Part::Mine && self.shown != Shown::Kept => unlike(t("Nothing stands like that.")),
            None => self.part.nothing(),
        });
        let words = nothing.as_ref().map(Empty::key);
        let chosen = self.day.as_ref().map(|shown| shown.day);
        let year = year.filter(|_| head + days::height(width) > offset).zip(days_view).map(|(year, days)| {
            days.update(cx, |days, _| days.set(&year, chosen));
            div().absolute().left(px(grid.margin)).top(px(head - offset)).w(px(width)).child(days)
        });
        let is_lists = self.part == Part::Playlists && open.is_none();
        let sorry = nothing.map(|nothing| {
            (nothing.key(), div().absolute().inset_0().child(nothing.within(window_height, window, cx)))
        });
        let turn = (self.cache.turn, self.day.as_ref().map(|shown| shown.day), words);
        let dissolves = if self.part == Part::Going { store.read(cx).dissolved() } else { None };
        let own = flow("cards").absolute().inset_0().keeps_size().turns_with(turn);
        let cards = own.draws_beyond(SHADOW).dissolves(dissolves).items(names).items(cards).items(sorry);
        // The same titles are in more than one of these, so they go to their other places.
        let has_titles = matches!(self.part, Part::Mine | Part::Going | Part::Seen) && !cx.reduce_motion();
        let shown = if has_titles { "titles".into() } else { format!("{:?} {:?}", self.part, self.open) };
        let year = flow("year")
            .absolute()
            .inset_0()
            .keeps_size()
            .turns_with(year.is_some())
            .items(year.map(|year| ("year", year)));
        let week = is_calendar.then(|| {
            let height = (window_height - top - 20.0).max(end - 20.0 - top);
            let view = self.week.update(cx, |week, cx| week.view([width, height], window, cx));
            div().absolute().left(px(grid.margin)).top(px(top - offset)).child(view)
        });
        let content = div().size_full().relative().child(year).child(cards).children(week);
        let head = flow("head")
            .absolute()
            .left(px(grid.margin))
            .right(px(grid.margin))
            .top(px(BAR + 14.0 - offset))
            .h(px(head - BAR - HEADER + 36.0))
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .keeps_size();
        let name = open.map(|list| list.name.clone());
        let head = match &name {
            Some(name) => head
                .item("leave", reach(&self.leave, window, cx))
                .item("name", self.title(name.clone()))
                .item("space", div().flex_1()),
            None => head.item("parts", reach(&self.parts, window, cx)).item("space", div().flex_1()),
        };
        let is_narrowed = self.is_narrowed();
        let can_pick = self.can_pick() && !is_lists || is_lists && count > 0;
        let head = if self.picked.is_some() {
            head.item("done", reach(&self.done, window, cx))
        } else {
            self.filter.update(cx, |filter, cx| filter.set_prominent(is_narrowed, cx));
            let filter = has_any || is_narrowed;
            let weeks = is_calendar.then(|| self.week.update(cx, |week, cx| week.controls(window, cx)));
            head.items(weeks.into_iter().flatten())
                .items(is_lists.then(|| {
                    self.create.update(cx, |create, cx| create.show_title(width >= ROOMY, cx));
                    ("create", reach(&self.create, window, cx))
                }))
                .items(filter.then(|| ("filter", reach(&self.filter, window, cx))))
                .items(name.is_some().then(|| ("more", reach(&self.more, window, cx))))
                .items(can_pick.then(|| ("select", reach(&self.select, window, cx))))
        };
        let deeds = self.picked.as_ref().map(|picked| {
            let (count, removal) = (picked.keys.len(), self.removal());
            for button in [&self.add, &self.remove] {
                button.update(cx, |button, cx| button.set_enabled(count > 0, cx));
            }
            let words = match count {
                0 if is_lists => t("Select playlists").to_owned(),
                0 if self.part == Part::Downloads => t("Select downloads").to_owned(),
                0 => t("Select titles").to_owned(),
                _ => many!(count; "1 selected", "{} selected"),
            };
            let all = if picked.has_all(&self.cache.keys) { t("Deselect All") } else { t("Select All") };
            self.all.update(cx, |button, cx| button.set_title(all, cx));
            let can_add = !is_lists && self.part != Part::Downloads;
            let remove = removal.map(|name| {
                self.remove.update(cx, |remove, cx| remove.set_title(name, cx));
                ("remove", reach(&self.remove, window, cx))
            });
            let row = flow("deeds row")
                .h_full()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .item(
                    "count",
                    div()
                        .pr(px(12.0))
                        .text_size(px(15.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(morph("how many are chosen", words)),
                )
                .item("all", reach(&self.all, window, cx))
                .items(can_add.then(|| ("add", reach(&self.add, window, cx))))
                .items(remove);
            let bar = div()
                .relative()
                .h(px(DEEDS))
                .pl(px(22.0))
                .pr(px(8.0))
                .rounded_full()
                .occlude()
                .child(self.deeds.element())
                .child(row);
            ("deeds", bar)
        });
        let deeds = flow("chosen cards")
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(DEEDS_EDGE))
            .h(px(DEEDS))
            .flex_row()
            .justify_center()
            .keeps_size()
            .comes_from(0.0, 28.0)
            .items(deeds);
        div()
            .id("library")
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::pick_by_key))
            .on_scroll(cx.listener(|library, event: &gpui::ScrollEvent, _, cx| {
                if event.modifiers.control && library.part == Part::Calendar {
                    let [_, down] = ways(&event.delta).0;
                    return library.week.update(cx, |week, cx| week.zoom_by_wheel(down, event.position, cx));
                }
                let ([_, down], exact) = ways(&event.delta);
                if library.scroll.wheel(down, exact, cx.background_executor().now()) {
                    cx.notify();
                }
            }))
            .on_pinch(cx.listener(|library, event: &gpui::PinchEvent, _, cx| {
                if library.part == Part::Calendar {
                    library.week.update(cx, |week, cx| week.pinch(event, cx));
                }
            }))
            .child(
                flow("part")
                    .absolute()
                    .inset_0()
                    .keeps_size()
                    .way(self.way, 0.0)
                    .item(SharedString::from(shown), content),
            )
            .child(head)
            .child(deeds)
            .child(scroll_bar(&mut self.scroll, [BAR, 6.0], window, cx))
            .children(self.flight(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_is_narrowed_and_sorted() {
        let entry = |name: &str, kind, anime| {
            Entry::of(Rc::new(Title { name: name.into(), kind, anime, ..Title::of_file("a.mkv".as_ref()) }))
        };
        let entries = [
            entry("beta", Kind::Series, false),
            entry("Gamma", Kind::Series, true),
            entry("Alpha", Kind::Movie, false),
        ];
        let names = |only, order| -> Vec<_> {
            sorted(&entries, only, order).iter().map(|entry| entry.title.name.clone()).collect()
        };
        assert_eq!(names(Only::Everything, Order::Newest), ["beta", "Gamma", "Alpha"]);
        assert_eq!(names(Only::Everything, Order::Oldest), ["Alpha", "Gamma", "beta"]);
        assert_eq!(names(Only::Everything, Order::Name), ["Alpha", "beta", "Gamma"]);
        assert_eq!(names(Only::Shows, Order::Name), ["beta"]);
        assert_eq!(names(Only::Anime, Order::Name), ["Gamma"]);
    }
    #[test]
    fn cards_are_chosen_one_by_one_or_many_at_once() {
        let order: Vec<SharedString> = ["a", "b", "c", "d"].map(Into::into).into();
        let mut picked = Picked::default();
        let chosen = |picked: &Picked| -> String {
            order.iter().filter(|key| picked.keys.contains(*key)).map(|key| key.as_ref()).collect()
        };
        picked.press(&"d".into(), false, &order);
        assert_eq!(chosen(&picked), "d");
        // Either way around.
        picked.press(&"b".into(), true, &order);
        assert_eq!(chosen(&picked), "bcd");
        picked.press(&"c".into(), false, &order);
        assert_eq!(chosen(&picked), "bd");
        picked.press_all(&order);
        assert!(picked.has_all(&order));
        picked.press_all(&order);
        assert_eq!(chosen(&picked), "");
        assert!(!picked.has_all(&[]));
    }
}
