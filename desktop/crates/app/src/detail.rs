//! What there is to know about a title, on a sheet that grows out of its card.
//!
//! First comes what almost everybody wants: the picture, one button to play, and a few words. The rest is
//! behind tabs, and what is rarely wanted is in a menu.

use crate::badges;
use crate::card::{Small, logo_pixels, pixels};
use crate::design::{
    COLUMNS, HEADER_INSET, HEADER_LOGO, HEADLINE, NAME_DROP, PAGE_TITLE, SHEET_INSET, SMALL_GAP, Words, begin, button,
    color, day, fade, glass, glide, header, paragraph, sheet_height, sheet_width, text_at,
};
use crate::dial::{self, Flight, Stand};
use crate::downloads;
use crate::empty::{self, Empty};
use crate::episodes::{self, Dial, Episode, LOOKS, Layout, ListRowCache, name_of};
use crate::go::{Go, Watch};
use crate::logos;
use crate::opinion::Opinion;
use crate::person::{Disc, lent_disc, zoom_of_disc};
use crate::playlists;
use crate::ratings::{self, Board, Drawn, Pointer};
use crate::reading::{Reading, WORDS, paint_words};
use crate::scroll::{Scroll, Scrolls, scroll_bar, ways};
use crate::sharp::{Sharp, covering};
use crate::shelf::{Entry, title_card};
use crate::sources::{Sources, SourcesEvent, Wanted, screen, waiting};
use crate::spinner::SMALL;
use crate::steer::{reach, spot, steer, steer_row};
use crate::store::{Progress as Loading, Shown, Store, plain_words};
use crate::strip::{Strip, Strips};
use crate::symbols;
use gpui::{
    App, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton,
    Pixels, Point, Role, SharedString, Subscription, Task, Window, canvas, div, prelude::*, px,
};
use polarity_backend::badges::Badge;
use polarity_backend::catalog::{List, Votes};
use polarity_backend::downloads::State;
use polarity_backend::fillers::{Extra, Extras, next_of_story};
use polarity_backend::library::{PlayTarget, Progress, UpNextKind};
use polarity_backend::many;
use polarity_backend::marks;
use polarity_backend::memory::{Chart, Look, Ratings};
use polarity_backend::say;
use polarity_backend::scores::{Judge, Scores};
use polarity_backend::sources::Source;
use polarity_backend::title::{Kind, Meta, Person, Title, Video, minutes};
use polarity_backend::words::{self, t};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::animation::{Animated, Spring, ease};
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::geometry::{Affine, Rect, rect, size};
use uiui::layer::{Contents, ImageData, Layer};
use uiui::letters::morph;
use uiui::text::{Paragraph, TextStyle};
use uiui::{
    Dialog, DialogAction, GlassButton, GlassButtonEvent, GlassButtonSize, GlassTabs, Menu, MenuItem, Popover,
    PresentationHost, PresentationResult, Select, Symbol, Theme, ValueChanged, Zoom,
};

const ALIKE: usize = 12;
/// How much lower Close is beside the two lines above the sources than over the picture.
const SETTLES: f32 = 5.0;
const PORTRAIT: f32 = 72.0;
/// How high the scores are, and how far what is on them is from their sides.
const SCORES: f32 = 48.0;
const SCORE_INSET: f32 = 10.0;
/// How much room it takes to say that there is nothing.
const NOTHING: f32 = 180.0;

/// The user is done with the sheet.
pub struct Close;

/// What the sheet does as soon as it knows enough.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Look,
    /// Whether that leads to a choice of sources is for the settings to say.
    Play,
    Choose,
    /// To what can be downloaded.
    Save,
}

/// What the lower half of the sheet shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Episodes,
    Ratings,
    Alike,
    Facts,
}

impl Part {
    fn of(kind: Kind) -> &'static [Self] {
        match kind {
            Kind::Series => &[Self::Episodes, Self::Ratings, Self::Alike, Self::Facts],
            Kind::Movie => &[Self::Alike, Self::Facts],
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Episodes => t("Episodes"),
            Self::Ratings => t("Ratings"),
            Self::Alike => t("More Like This"),
            Self::Facts => t("Details"),
        }
    }
}

/// How far what is below the tabs comes from the side.
pub const SIDEWAYS: f64 = 28.0;
/// How long the ring of a new download turns on its source before it goes to the title.
const SEEN_ON_SOURCE: Duration = Duration::from_millis(420);

/// The link to a trailer, which nobody asks for before the menu opens that has it.
enum Trailer {
    Unknown,
    Asking(#[expect(dead_code, reason = "dropping it gives the question up")] Task<()>),
    Known(Option<String>),
}

pub struct Detail {
    store: Entity<Store>,
    host: Entity<PresentationHost>,
    title: Rc<Title>,
    title_id: SharedString,
    title_name: SharedString,
    overview: Option<SharedString>,
    /// The card it comes out of brings the logo along.
    zoom: Zoom,
    /// The large picture came while that of the card lay over it.
    is_below: bool,
    /// What the title is kept and asked by. Known once somebody looked it up.
    id: Option<String>,
    meta: Option<Rc<Meta>>,
    seasons_list: Vec<u32>,
    season_episodes: Vec<usize>,
    season_chosen_for: Option<usize>,
    /// How many people said what they think of an episode.
    votes: Votes,
    /// What others think of it.
    scores: Scores,
    judging: Option<Task<()>>,
    board: Rc<Board>,
    /// What is seen of it, and what that was made for.
    ratings_cache: Option<((Ratings, Option<u32>, u32), Vec<ratings::Piece>, f32)>,
    /// Another look of them on its way.
    ratings_change: Option<ratings::Change>,
    charts: Entity<GlassButton>,
    chart: Ratings,
    pointer: Entity<Pointer>,
    all_facts_cache: Option<(usize, u32, u32, Vec<(Rc<Paragraph>, f32, Rc<Paragraph>, f32)>)>,
    top_name_cache: Option<(SharedString, u32, u32, Rc<Paragraph>, f32)>,
    cast_cache: Vec<Rc<Person>>,
    progress: Vec<Progress>,
    progress_index: HashMap<String, usize>,
    list_cache: ListRowCache,
    last_play: Option<(String, bool)>,
    last_keep: Option<bool>,
    last_rate: Option<(bool, bool)>,
    extras: Extras,
    /// Why there is no more to know.
    failed: Option<SharedString>,
    wish: Wish,
    /// The episode that is wished for, if it is not the next one.
    wanted: Option<String>,
    season: Option<u32>,
    seasons: Option<Entity<Select>>,
    look: Look,
    looks: Entity<GlassButton>,
    /// The look the episodes had, and the way to another one.
    episode_looks: episodes::Looks,
    /// The episodes when they are in one row.
    strip: Strip,
    sources: Option<Entity<Sources>>,
    /// The ring of a download that was just begun, on its way from its source to what it is of.
    flight: Option<Flight>,
    leaving: Option<Task<()>>,
    /// 0 while the title is seen, 1 while its sources are.
    slide: Animated,
    /// Somebody has seen it.
    was_drawn: bool,
    drawn: Option<Instant>,
    scroll: Scroll,
    focus: FocusHandle,
    close: Entity<GlassButton>,
    play: Entity<GlassButton>,
    keep: Entity<GlassButton>,
    rate: Entity<GlassButton>,
    more: Entity<GlassButton>,
    /// What has a rating of its own, once that is known.
    split: Option<Rc<Vec<marks::Part>>>,
    splitting: Option<Task<()>>,
    part: Part,
    /// Where what is below the tabs comes from.
    way: f64,
    parts: Entity<GlassTabs>,
    /// Where the tabs are, as far as they can be scrolled.
    parts_top: f64,
    reading: Reading,
    trailer: Trailer,
    /// It plays as soon as its link is known.
    wants_trailer: bool,
    /// Its menu is open, for one episode or for all of the title.
    asked: Option<Option<Video>>,
    pointed: Point<Pixels>,
    sharp: Sharp,
    loading: Option<Task<()>>,
    rating: Option<Task<()>>,
    sorting: Option<Task<()>>,
    _changes: [Subscription; 2],
}

impl EventEmitter<Close> for Detail {}

impl Scrolls for Detail {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

impl Strips for Detail {
    fn strip(&mut self) -> &mut Strip {
        &mut self.strip
    }
}

impl Focusable for Detail {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Detail {
    pub fn new(
        title: Rc<Title>,
        wish: Wish,
        zoom: Zoom,
        store: Entity<Store>,
        host: Entity<PresentationHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let close = button(
            |cx| GlassButton::symbol(Symbol::XMARK, t("Close"), cx).size(GlassButtonSize::Medium),
            window,
            cx,
            |_, _, cx| cx.emit(Close),
        );
        let play = button(
            |cx| GlassButton::title(t("Play"), cx).with_symbol(symbols::PLAY).prominent(),
            window,
            cx,
            |detail: &mut Self, window, cx| {
                detail.wish = Wish::Play;
                detail.fulfil(window, cx);
            },
        );
        let keep = cx.new(|cx| GlassButton::symbol(Symbol::PLUS, t("Add to a List"), cx).opens_menu());
        cx.subscribe_in(&keep, window, |detail, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                let (menu, button) = (playlists::menu(detail.store.read(cx), detail.kept_by()), button.clone());
                detail.asked = Some(None);
                detail.host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
            }
        })
        .detach();
        let rate = cx.new(|cx| GlassButton::symbol(symbols::STAR, t("Your rating"), cx).opens_menu());
        cx.subscribe_in(&rate, window, |detail, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                detail.show_opinion(button.clone(), window, cx);
            }
        })
        .detach();
        let more = cx.new(|cx| GlassButton::symbol(Symbol::ELLIPSIS, t("More"), cx).opens_menu());
        cx.subscribe_in(&more, window, |detail, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                detail.ask_for_trailer(window, cx);
                let (menu, button) = (detail.menu(cx), button.clone());
                detail.asked = Some(None);
                detail.host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
            }
        })
        .detach();
        let all = Part::of(title.kind);
        let look = store.read(cx).backend.memory().episodes;
        let looks = cx.new(|cx| {
            GlassButton::symbol(episodes::symbol_of(look), t("Episode layout"), cx)
                .size(GlassButtonSize::Medium)
                .opens_menu()
        });
        cx.subscribe_in(&looks, window, |detail, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                let (menu, button) = (Menu::new().section(episodes::looks(detail.look)), button.clone());
                detail.asked = Some(None);
                detail.host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
            }
        })
        .detach();
        let chart = store.read(cx).backend.with_memory(|memory| memory.ratings);
        let charts = cx.new(|cx| {
            let (name, symbol) = ratings::face(chart.chart);
            GlassButton::title(name, cx).with_symbol(symbol).size(GlassButtonSize::Medium).opens_menu()
        });
        cx.subscribe_in(&charts, window, |detail, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                let (menu, button) = (ratings::menu(detail.chart), button.clone());
                detail.asked = Some(None);
                detail.host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
            }
        })
        .detach();
        let pointer = cx.new(|_| Pointer::default());
        cx.observe(&pointer, |_, _, cx| cx.notify()).detach();
        let parts = cx.new(|cx| GlassTabs::new(all.iter().map(|part| part.title()), Some(0), cx));
        cx.subscribe(&parts, move |detail, _, ValueChanged(index): &ValueChanged<usize>, cx| {
            let before = all.iter().position(|part| *part == detail.part).unwrap_or(0);
            (detail.part, detail.way) = (all[*index], if *index < before { -SIDEWAYS } else { SIDEWAYS });
            cx.notify();
        })
        .detach();
        let changes = [
            cx.observe(&store, |detail, _, cx| {
                detail.refresh_progress(cx);
                cx.notify();
            }),
            cx.subscribe_in(&host, window, |detail, _, result: &PresentationResult, window, cx| {
                if let (Some(episode), PresentationResult::Action(id)) = (detail.asked.take(), result) {
                    detail.act(id, episode, window, cx);
                }
            }),
        ];
        // Start title lookup once on open instead of repeating every render frame.
        store.update(cx, |store, cx| store.look_up(&title, cx));
        let title_id: SharedString = title.id.clone().into();
        let title_name: SharedString = title.name.clone().into();
        let overview = title.overview.clone().filter(|text| !text.trim().is_empty()).map(Into::into);
        let mut detail = Self {
            season: title.season,
            id: title.imdb.clone(),
            title,
            title_id,
            title_name,
            overview,
            zoom,
            is_below: false,
            store,
            host,
            meta: None,
            seasons_list: Vec::new(),
            season_episodes: Vec::new(),
            season_chosen_for: None,
            votes: Votes::default(),
            scores: Scores::default(),
            judging: None,
            board: Rc::default(),
            ratings_cache: None,
            ratings_change: None,
            charts,
            chart,
            pointer,
            all_facts_cache: None,
            top_name_cache: None,
            cast_cache: Vec::new(),
            progress: Vec::new(),
            progress_index: HashMap::new(),
            list_cache: ListRowCache::default(),
            last_play: None,
            last_keep: None,
            last_rate: None,
            extras: Extras::new(),
            failed: None,
            wish,
            wanted: None,
            seasons: None,
            look,
            looks,
            episode_looks: episodes::Looks::default(),
            strip: Strip::new(cx),
            sources: None,
            flight: None,
            leaving: None,
            // Who wants to play sees nothing else first.
            slide: if wish == Wish::Look { Animated::default() } else { Animated::at(1.0) },
            was_drawn: false,
            drawn: None,
            scroll: Scroll::default(),
            focus: cx.focus_handle(),
            close,
            play,
            keep,
            rate,
            more,
            split: None,
            splitting: None,
            part: all[0],
            way: 0.0,
            parts,
            parts_top: 0.0,
            reading: Reading::default(),
            trailer: Trailer::Unknown,
            wants_trailer: false,
            asked: None,
            pointed: Point::default(),
            sharp: Sharp::default(),
            loading: None,
            rating: None,
            sorting: None,
            _changes: changes,
        };
        detail.refresh_progress(cx);
        detail.load(window, cx);
        detail
    }

    fn set_meta(&mut self, meta: Rc<Meta>) {
        self.overview = meta
            .preview
            .description
            .clone()
            .or_else(|| self.title.overview.clone())
            .filter(|text| !text.trim().is_empty())
            .map(Into::into);
        self.seasons_list = episodes::seasons(&meta);
        self.cast_cache =
            meta.people.iter().filter(|person| person.photo.is_some()).map(|person| Rc::new(person.clone())).collect();
        self.season_episodes = self.season.map(|season| episodes::season_indices(&meta, season)).unwrap_or_default();
        self.season_chosen_for = None;
        self.board = Rc::new(Board::new(&meta, &self.votes));
        self.ratings_cache = None;
        self.all_facts_cache = None;
        self.meta = Some(meta);
    }

    fn refresh_progress(&mut self, cx: &Context<Self>) {
        self.progress =
            self.id.as_ref().map(|id| self.store.read(cx).backend.core.progress_for(id)).unwrap_or_default();
        self.progress_index = episodes::progress_map(&self.progress);
    }

    /// Goes on to another title.
    pub fn show(&mut self, title: Rc<Title>, wish: Wish, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.focus.clone();
        *self = Self {
            focus,
            ..Self::new(title, wish, Zoom::in_place(), self.store.clone(), self.host.clone(), window, cx)
        };
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.slide.target > 0.0 {
            if let Some(sources) = self.sources.clone() {
                sources.update(cx, |sources, cx| sources.key(event, window, cx));
            }
            return;
        }
        let is_plain = !event.keystroke.modifiers.modified();
        if is_plain
            && self.part == Part::Episodes
            && self.look == Look::Row
            && let Some(place) = steer_row(&event.keystroke.key, &self.focus, window, cx)
        {
            let (inset, width) = (px(SHEET_INSET), px(sheet_width(window)));
            let left = (window.viewport_size().width - width) / 2.0;
            self.strip.reveal(place, [left + inset, left + width - inset], cx.background_executor().now());
            cx.stop_propagation();
            return cx.notify();
        }
        if is_plain
            && self.part == Part::Ratings
            && self.pointer.update(cx, |pointer, cx| pointer.walk(&event.keystroke.key, cx))
        {
            return cx.stop_propagation();
        }
        if is_plain && steer(&mut self.scroll, &event.keystroke.key, &self.focus, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        let kind = self.title.kind;
        if let Some((meta, fresh)) = self.id.as_ref().and_then(|id| backend.catalog.remembered_title(kind, id)) {
            self.ask_for_extras(&meta, cx);
            if fresh {
                self.ask_for_ratings(&meta, cx);
                self.ask_for_scores(cx);
            }
            self.set_meta(Rc::new(meta));
            self.ask_for_parts(cx);
            if fresh {
                return self.fulfil(window, cx);
            }
        }
        self.fulfil(window, cx);
        let known_id = self.id.clone();
        let title = known_id.is_none().then(|| Title::clone(&self.title));
        self.loading = Some(cx.spawn_in(window, async move |detail, cx| {
            let id = match known_id {
                Some(id) => id,
                None => {
                    let catalog = backend.catalog.clone();
                    let own = title.expect("title cloned when id unknown");
                    let fallback = own.id.clone();
                    let id = backend.spawn(async move { catalog.id_of(&own).await }).await.unwrap_or(fallback);
                    let known = detail.update_in(cx, |detail, window, cx| {
                        detail.id = Some(id.clone());
                        detail.refresh_progress(cx);
                        if detail.meta.is_none()
                            && let Some((meta, _)) = backend.catalog.remembered_title(kind, &id)
                        {
                            detail.set_meta(Rc::new(meta));
                        }
                        detail.fulfil(window, cx);
                        cx.notify();
                    });
                    if known.is_err() {
                        return;
                    }
                    id
                }
            };
            let catalog = backend.catalog.clone();
            let meta = backend.spawn(async move { catalog.title(kind, &id).await }).await;
            detail
                .update_in(cx, |detail, window, cx| {
                    match meta {
                        Ok(Ok(meta)) => {
                            detail.ask_for_ratings(&meta, cx);
                            detail.ask_for_scores(cx);
                            detail.ask_for_extras(&meta, cx);
                            detail.set_meta(Rc::new(meta));
                            detail.ask_for_parts(cx);
                        }
                        Ok(Err(error)) if detail.meta.is_none() => {
                            tracing::info!("no more about a title: {error:#}");
                            detail.failed = Some(plain_words(&error));
                        }
                        _ => {}
                    }
                    detail.loading = None;
                    detail.fulfil(window, cx);
                    // What is wrong is said beside what is known.
                    if detail.sources.is_none() {
                        detail.slide.target = 0.0;
                    }
                    cx.notify();
                })
                .ok();
        }));
    }

    /// What others think of the title, for those who have a key for that.
    fn ask_for_scores(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone().filter(|id| id.starts_with("tt")) else { return };
        let backend = self.store.read(cx).backend.clone();
        if !backend.knows_scores() || self.judging.is_some() {
            return;
        }
        let asking = backend.spawn(backend.clone().scores(self.title.kind, id));
        self.judging = Some(cx.spawn(async move |detail, cx| {
            let Ok(scores) = asking.await else { return };
            detail
                .update(cx, |detail, cx| {
                    (detail.scores, detail.all_facts_cache) = (scores, None);
                    cx.notify();
                })
                .ok();
        }));
    }

    /// Each score above the name of who gives it, which leads to its page there.
    fn scores(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let [name, light] =
            [DynamicColor::SECONDARY_LABEL, DynamicColor::QUATERNARY_SYSTEM_FILL].map(|ink| color(ink, window, cx));
        let ring = crate::design::focus(window, cx);
        let scores = self.scores.all.iter().map(|score| {
            let id = SharedString::from(score.judge.name());
            let view = div()
                .id(id.clone())
                .relative()
                .flex_none()
                .px(px(SCORE_INSET))
                .h(px(SCORES))
                .rounded(px(10.0))
                .flex()
                .flex_col()
                .justify_center()
                .child(
                    div()
                        .text_size(px(17.0))
                        .line_height(px(22.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .child(logos::mark(score.judge, Some(&score.value), 18.0))
                        .child(score.value.clone()),
                )
                .child(div().text_size(px(12.0)).line_height(px(16.0)).text_color(name).child(id.clone()));
            let Some(page) = score.page.clone() else { return view };
            let (focus, place) = spot(&id, window, cx);
            view.role(Role::Link)
                .aria_label(say!("{} at {name}", score.value; name = id))
                .track_focus(&focus)
                .child(place)
                .hover(move |style| style.bg(light))
                .focus_visible(move |style| style.border_2().border_color(ring))
                .on_click(move |_, _, cx| cx.open_url(&page))
        });
        // The first number begins where the text does.
        div().ml(px(-SCORE_INSET)).flex().overflow_hidden().gap(px(4.0)).children(scores.collect::<Vec<_>>())
    }

    /// What people think of the episodes. They are there without it.
    fn ask_for_ratings(&mut self, meta: &Meta, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone().filter(|id| self.title.kind == Kind::Series && id.starts_with("tt")) else {
            return;
        };
        let (backend, meta) = (self.store.read(cx).backend.clone(), meta.clone());
        let catalog = backend.catalog.clone();
        let asking = backend.spawn(async move { catalog.rated(&id, meta).await });
        self.rating = Some(cx.spawn(async move |detail, cx| {
            let rated = asking.await.ok().flatten();
            detail
                .update(cx, |detail, cx| {
                    if let Some((rated, votes)) = rated {
                        detail.votes = votes;
                        detail.set_meta(Rc::new(rated));
                    }
                    detail.rating = None;
                    cx.notify();
                })
                .ok();
        }));
    }

    /// Which episodes of an anime the story can do without.
    fn ask_for_extras(&mut self, meta: &Meta, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone().filter(|_| self.title.kind == Kind::Series) else { return };
        let backend = self.store.read(cx).backend.clone();
        let asking = backend.spawn(backend.clone().extras(id, meta.clone()));
        self.sorting = Some(cx.spawn(async move |detail, cx| {
            let Ok(extras) = asking.await else { return };
            detail
                .update(cx, |detail, cx| {
                    detail.extras = extras;
                    cx.notify();
                })
                .ok();
        }));
    }

    fn ask_for_parts(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone() else { return };
        let backend = self.store.read(cx).backend.clone();
        let asking = backend.spawn(backend.clone().parts(self.title.kind, id));
        self.splitting = Some(cx.spawn(async move |detail, cx| {
            let parts = asking.await.ok().filter(|parts| !parts.is_empty());
            detail
                .update(cx, |detail, cx| {
                    detail.split = parts.map(Rc::new).or(detail.split.take());
                    cx.notify();
                })
                .ok();
        }));
    }

    /// Asks what the user thinks, first of the season they look at.
    fn show_opinion(&mut self, button: Entity<GlassButton>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(id), Some(parts)) = (self.id.clone(), self.split.clone()) else { return };
        let season = self.season.or_else(|| self.next_place(cx).episode.map(|(season, _)| season));
        let part = parts.iter().position(|part| season.is_some() && part.season == season).unwrap_or(0);
        let view = cx.new(|cx| Opinion::new(self.store.clone(), self.title.clone(), id, parts, part, window, cx));
        let popover = Opinion::popover(view, window, cx);
        self.host.update(cx, |host, cx| host.present_popover(popover, button, window, cx));
    }

    fn ask_for_trailer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone().filter(|id| matches!(self.trailer, Trailer::Unknown) && id.starts_with("tt"))
        else {
            return;
        };
        let backend = self.store.read(cx).backend.clone();
        let catalog = backend.catalog.clone();
        let asking = backend.spawn(async move { catalog.trailer(&id).await });
        self.trailer = Trailer::Asking(cx.spawn_in(window, async move |detail, cx| {
            let link = asking.await.ok().flatten();
            detail
                .update_in(cx, |detail, window, cx| {
                    detail.trailer = Trailer::Known(link);
                    if std::mem::take(&mut detail.wants_trailer) {
                        detail.more.update(cx, |more, cx| more.set_busy(false, cx));
                        detail.play_trailer(window, cx);
                    }
                })
                .ok();
        }));
    }

    /// Whether there is a trailer, as far as anybody knows.
    fn may_have_trailer(&self) -> bool {
        let is_elsewhere = self.meta.as_ref().is_some_and(|meta| meta.trailer_yt_id.is_some());
        is_elsewhere
            || match &self.trailer {
                Trailer::Unknown => false,
                Trailer::Asking(_) => true,
                Trailer::Known(link) => link.is_some(),
            }
    }

    /// Plays it here if there is a file of it, and shows it in the browser otherwise.
    fn play_trailer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match (&self.trailer, self.meta.as_ref().and_then(|meta| meta.trailer_yt_id.as_ref())) {
            (Trailer::Asking(_), _) => {
                self.wants_trailer = true;
                self.more.update(cx, |more, cx| more.set_busy(true, cx));
            }
            (Trailer::Known(Some(url)), _) => {
                let id = self.kept_by().to_owned();
                let watch = Rc::new(Watch::trailer(self.title.clone(), id, url.clone()));
                self.store.update(cx, |_, cx| cx.emit(Go::Watch(watch)));
            }
            (_, Some(key)) => cx.open_url(&format!("https://www.youtube.com/watch?v={key}")),
            (_, None) => {
                let dialog = Dialog {
                    title: t("There is no trailer").into(),
                    message: say!("None was found for “{}”.", self.title.name).into(),
                    actions: vec![DialogAction::new("ok", t("OK")).preferred()],
                    ..Dialog::default()
                };
                self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
            }
        }
    }

    fn was_begun(&self, episode: &Video) -> bool {
        self.progress_index.contains_key(&episode.id)
    }

    /// Whether an episode can be played, as far as anybody knows.
    fn is_out(&self, episode: &Video) -> bool {
        episodes::until(episode).is_none() || self.was_begun(episode)
    }

    /// Goes to the sources of one episode as soon as it is known.
    pub fn play_episode(&mut self, video: String, window: &mut Window, cx: &mut Context<Self>) {
        (self.wanted, self.wish) = (Some(video), Wish::Play);
        if !self.was_drawn {
            self.slide = Animated::at(1.0);
        }
        self.fulfil(window, cx);
    }

    pub fn title(&self) -> Rc<Title> {
        self.title.clone()
    }

    /// Whether this sheet is currently picking or waiting to pick a source to play.
    pub(crate) fn is_picking_sources(&self) -> bool {
        (self.sources.is_some() && self.slide.target > 0.0)
            || (self.wish != Wish::Look && (self.loading.is_some() || self.is_ready()))
    }

    /// Whether all is known that playing needs. A show has to have its episodes.
    fn is_ready(&self) -> bool {
        self.id.is_some() && (self.title.kind == Kind::Movie || self.meta.is_some())
    }

    /// Goes on to the sources, if that is what the user wants and enough is known.
    fn fulfil(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.wish == Wish::Look || !self.is_ready() {
            return;
        }
        let wish = std::mem::replace(&mut self.wish, Wish::Look);
        let place = self.next_place(cx);
        self.show_sources(place, wish, window, cx);
    }

    /// Where somebody goes on, or begins.
    fn next_place(&mut self, cx: &Context<Self>) -> Place {
        let wanted = self.wanted.take();
        let episode = self
            .meta
            .as_ref()
            .zip(wanted)
            .and_then(|(meta, wanted)| meta.videos.iter().find(|video| video.id == wanted).cloned());
        if let Some(episode) = episode {
            return self.place_of(&episode, cx);
        }
        let PlayTarget { video_id, season, episode, episode_title, resume_at, .. } = self.target(cx);
        Place { video: video_id, episode: season.zip(episode), title: episode_title, from: resume_at }
    }

    fn place_of(&self, episode: &Video, cx: &Context<Self>) -> Place {
        let begun = self.progress_index.get(&episode.id).map(|&idx| &self.progress[idx]);
        let from = begun.filter(|_| !self.is_watched(Some(episode), cx)).filter(|progress| progress.position > 30.0);
        Place {
            video: episode.id.clone(),
            episode: Some((episode.season, episode.episode)),
            title: (!episode.title.is_empty()).then(|| episode.title.clone()),
            from: from.map(|progress| progress.position),
        }
    }

    fn target(&self, cx: &Context<Self>) -> PlayTarget {
        let id = self.kept_by();
        let backend = &self.store.read(cx).backend;
        let target = backend.core.play_target(self.title.kind.name(), id, self.meta.as_deref());
        // What was begun is wanted, whatever it is.
        if target.resume_at.is_some() || !self.extras.contains_key(&target.video_id) || !backend.memory().skips_extras {
            return target;
        }
        let next = self.meta.as_deref().and_then(|meta| next_of_story(meta, &target.video_id, &self.extras));
        next.map_or(target.clone(), |video| PlayTarget {
            video_id: video.id.clone(),
            season: Some(video.season),
            episode: Some(video.episode),
            episode_title: Some(video.title.clone()).filter(|title| !title.is_empty()),
            ..target
        })
    }

    fn watch(&self, place: &Place, source: Source) -> Watch {
        Watch {
            title: self.title.clone(),
            id: self.kept_by().to_owned(),
            meta: self.meta.clone(),
            video: place.video.clone(),
            season: place.episode.map(|(season, _)| season),
            episode: place.episode.map(|(_, episode)| episode),
            episode_title: place.title.clone(),
            source,
            from: place.from,
            is_fleeting: false,
            is_link: false,
        }
    }

    /// Slides to the sources of the film or of an episode. What was downloaded plays at once, and the best
    /// one does if the user wants that.
    fn show_sources(&mut self, place: Place, how: Wish, window: &mut Window, cx: &mut Context<Self>) {
        let own = self.store.read(cx).backend.downloaded(&place.video).filter(|_| how == Wish::Play);
        if let Some(own) = own {
            if self.sources.is_none() {
                self.slide = Animated::default();
            }
            let watch = Rc::new(self.watch(&place, own));
            return self.store.update(cx, |_, cx| cx.emit(Go::Watch(watch)));
        }
        let name = match (place.episode, &place.title) {
            (Some((season, episode)), Some(title)) => format!("S{season} E{episode} · {title}"),
            (Some((season, episode)), None) => format!("S{season} E{episode}"),
            _ => self.title.name.clone(),
        };
        let wanted = Wanted {
            kind: self.title.kind,
            video: place.video.clone(),
            name: name.into(),
            runtime: self
                .meta
                .as_ref()
                .and_then(|meta| minutes(meta.runtime.as_deref()?))
                .map(|minutes| minutes * 60.0),
            picks: how == Wish::Play && self.store.read(cx).backend.core.settings().auto_pick_source,
            saves: how == Wish::Save,
        };
        let (store, host) = (self.store.clone(), self.host.clone());
        let sources = cx.new(|cx| Sources::new(wanted, store, host, window, cx).without_close());
        cx.subscribe_in(&sources, window, move |detail, sources, event: &SourcesEvent, window, cx| match event {
            SourcesEvent::Back => {
                detail.host.update(cx, |host, cx| host.let_go(cx));
                detail.slide.target = 0.0;
                cx.notify();
            }
            SourcesEvent::Close => cx.emit(Close),
            SourcesEvent::Addons => detail.store.update(cx, |_, cx| cx.emit(Go::Addons)),
            SourcesEvent::Chosen(source) => {
                let watch = Rc::new(detail.watch(&place, source.clone()));
                detail.store.update(cx, |_, cx| cx.emit(Go::Watch(watch)));
            }
            SourcesEvent::Save(source) => {
                let watch = detail.watch(&place, source.clone());
                if downloads::start(&watch, &detail.store, &detail.host, window, cx) {
                    detail.fly(place.video.clone(), sources.clone(), cx);
                } else {
                    sources.update(cx, |sources, cx| sources.stop_saving(cx));
                }
            }
        })
        .detach();
        // The menu it was chosen in goes with the page, whose button it would go back into.
        self.host.update(cx, |host, cx| host.let_go(cx));
        self.sources = Some(sources);
        self.slide.target = 1.0;
        cx.notify();
    }

    /// Goes back to the title, where it is seen how the download is doing. The ring on the source goes along
    /// once it was seen there.
    fn fly(&mut self, video: String, sources: Entity<Sources>, cx: &mut Context<Self>) {
        self.leaving = Some(cx.spawn(async move |detail, cx| {
            cx.background_executor().timer(SEEN_ON_SOURCE).await;
            detail
                .update(cx, |detail, cx| {
                    let from = sources.update(cx, |sources, cx| {
                        sources.stop_saving(cx);
                        sources.saving_place()
                    });
                    let now = cx.background_executor().now();
                    detail.flight = from.filter(|_| !cx.reduce_motion()).map(|from| Flight::new(video, from, now));
                    detail.slide.target = 0.0;
                    detail.leaving = None;
                    cx.notify();
                })
                .ok();
        }));
    }

    /// The ring of an episode was pressed.
    fn press_dial(&mut self, video: &Video, stand: Stand, window: &mut Window, cx: &mut Context<Self>) {
        if stand == Stand::Offered {
            let place = self.place_of(video, cx);
            self.show_sources(place, Wish::Save, window, cx);
        } else if !downloads::press(stand, &video.id, &self.store, cx) {
            self.ask_about(video, window.mouse_position(), window, cx);
        }
    }

    /// The film was closed. If it did not play, its sources stay on the sheet.
    pub fn played(&mut self, failed: bool, cx: &mut Context<Self>) {
        if !failed {
            self.slide.target = 0.0;
        }
        cx.notify();
    }

    /// What the title is kept by, as far as that is known.
    fn kept_by(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.title.id)
    }

    fn toggle_kept(&mut self, cx: &mut Context<Self>) {
        let (title, id) = (self.title.clone(), self.kept_by().to_owned());
        self.store.update(cx, |store, cx| {
            store.backend.toggle_planned(&title, &id);
            store.refresh_own(cx);
        });
        cx.notify();
    }

    fn episodes(&self) -> Vec<Video> {
        let Some(meta) = &self.meta else { return Vec::new() };
        self.season_episodes.iter().map(|&index| meta.videos[index].clone()).collect()
    }

    /// Picks a season once the show is known, and makes the menu to change it.
    fn choose_season(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(meta) = self.meta.as_ref().filter(|meta| !meta.videos.is_empty()) else { return };
        let meta_ptr = Rc::as_ptr(meta) as usize;
        if self.season_chosen_for == Some(meta_ptr) {
            return;
        }
        self.season_chosen_for = Some(meta_ptr);
        if self.season.is_none_or(|season| !self.seasons_list.contains(&season)) {
            let picked = self
                .target(cx)
                .season
                .filter(|season| self.seasons_list.contains(season))
                .or(self.seasons_list.first().copied());
            self.season = picked;
        }
        if let (Some(meta), Some(season)) = (&self.meta, self.season) {
            self.season_episodes = episodes::season_indices(meta, season);
        } else {
            self.season_episodes.clear();
        }
        if self.seasons.is_none() {
            let (host, chosen) = (self.host.clone(), self.season.unwrap_or(1));
            self.seasons = episodes::select(
                &self.seasons_list,
                self.meta.as_deref(),
                chosen,
                host,
                window,
                cx,
                |detail: &mut Self, season, _| {
                    detail.way = if detail.season.is_some_and(|before| season < before) { -SIDEWAYS } else { SIDEWAYS };
                    detail.season = Some(season);
                    detail.season_episodes =
                        detail.meta.as_deref().map(|meta| episodes::season_indices(meta, season)).unwrap_or_default();
                    detail.strip.scroll = Scroll::default();
                },
            );
        }
    }

    /// One line of what tells titles apart at a glance.
    fn facts(&self, cx: &App) -> Option<SharedString> {
        let (title, meta) = (&self.title, self.meta.as_deref());
        let mut facts: Vec<String> = Vec::new();
        facts.extend(self.film().and_then(|id| Some(downloads::word(self.store.read(cx).download(&id)?))));
        // There is not room for all of it beside the ring, or beside what a button tells.
        let genres = if facts.is_empty() && !self.more.read(cx).is_telling() { 2 } else { 0 };
        facts.extend(self.year());
        let seasons = meta
            .map(|meta| meta.videos.iter().map(|video| video.season).filter(|season| *season > 0).max().unwrap_or(0));
        facts.extend(match (title.kind, seasons) {
            (Kind::Series, Some(count @ 1..)) => Some(many!(count; "1 season", "{} seasons")),
            (Kind::Series, _) => None,
            (Kind::Movie, _) => meta.and_then(|meta| duration(meta.runtime.as_deref()?)),
        });
        facts.extend(self.genres().iter().take(genres).map(|genre| t(genre).to_owned()));
        // It stands among the scores, if there are any.
        let is_below = self.scores.all.iter().any(|score| score.judge == Judge::Imdb);
        facts.extend(self.rating().filter(|_| !is_below).map(|rating| format!("★ {rating:.1}")));
        (!facts.is_empty()).then(|| words::joined(&facts, "  ·  ").into())
    }

    /// What the film itself is kept by. A show is downloaded by its episodes.
    fn film(&self) -> Option<String> {
        self.id.clone().filter(|_| self.title.kind == Kind::Movie)
    }

    fn year(&self) -> Option<String> {
        let year = self.meta.as_ref().and_then(|meta| meta.preview.release_info.clone());
        year.or(self.title.year.map(|year| year.to_string())).map(|year| year.trim_end_matches(['-', '–']).to_owned())
    }

    fn genres(&self) -> &[String] {
        self.meta
            .as_ref()
            .map(|meta| &meta.preview.genres)
            .filter(|genres| !genres.is_empty())
            .unwrap_or(&self.title.genres)
    }

    fn rating(&self) -> Option<f32> {
        let known = self.meta.as_ref().and_then(|meta| meta.preview.imdb_rating.as_deref()?.parse().ok());
        known.or(self.title.rating).filter(|rating| *rating > 0.0)
    }

    /// Everything else, each with its name.
    fn all_facts(&self) -> Vec<(&'static str, String)> {
        let Some(meta) = self.meta.as_deref() else { return Vec::new() };
        let details = &meta.details;
        let some = |names: &[String], most: usize| {
            (!names.is_empty())
                .then(|| names.iter().take(most).map(|name| t(name)).collect::<Vec<_>>())
                .map(|names| words::joined(&names, words::comma()))
        };
        let is_show = self.title.kind == Kind::Series;
        let cast = if meta.people.iter().any(|person| person.photo.is_some()) { None } else { some(&meta.cast, 8) };
        [
            (t("Cast"), cast),
            (if is_show { t("Created by") } else { t("Directed by") }, some(&meta.director, 3)),
            (t("Written by"), some(&details.writers, 3)),
            (if is_show { t("First aired") } else { t("Released") }, details.released.as_deref().and_then(day)),
            (if is_show { t("Episode length") } else { t("Length") }, meta.runtime.as_deref().and_then(duration)),
            (t("Status"), details.status.as_deref().filter(|_| is_show).map(|status| t(status).to_owned())),
            (t("Genres"), some(self.genres(), 6)),
            (
                t("Age rating"),
                self.title.certification.clone().or(meta.preview.certification.clone()).or(self.scores.age.clone()),
            ),
            (if is_show { t("Network") } else { t("Studio") }, some(&details.studios, 3)),
            (t("Original title"), details.original_title.clone().filter(|title| *title != self.title.name)),
            (t("Languages"), some(&details.languages, 4)),
            (t("Countries"), some(&details.countries, 3)),
            (t("Awards"), details.awards.clone().or(self.scores.awards.clone())),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some((name, value.filter(|value| !value.trim().is_empty())?)))
        .collect()
    }

    /// Whether a film, or an episode, was seen to its end.
    fn is_watched(&self, video: Option<&Video>, cx: &Context<Self>) -> bool {
        let threshold = self.store.read(cx).backend.core.settings().watched_fraction();
        let id = video.map_or(self.kept_by(), |video| &video.id);
        self.progress_index.get(id).is_some_and(|&idx| self.progress[idx].finished(threshold))
    }

    /// What is wanted less often than the buttons.
    fn menu(&self, cx: &Context<Self>) -> Menu {
        let (target, ready) = (self.target(cx), self.is_ready());
        let mut play = Vec::new();
        if target.resume_at.is_some() {
            play.push(MenuItem::new("start", t("Play from Beginning")).symbol(Symbol::RESET));
        }
        let sources = MenuItem::new("sources", t("Choose Source")).symbol(symbols::STACK);
        play.push(if ready { sources } else { sources.disabled() });
        if self.may_have_trailer() {
            play.push(MenuItem::new("trailer", t("Watch Trailer")).symbol(symbols::FILM));
        }
        if let Some(film) = self.film() {
            play.push(downloads::item(self.store.read(cx).download(&film)));
        }
        let mut menu = Menu::new().section(play);
        if ready {
            let mark = |watched: bool, [seen, unseen]: [&'static str; 2]| {
                let (id, name) = if watched { ("unwatched", unseen) } else { ("watched", seen) };
                MenuItem::new(id, name).symbol(if watched { Symbol::RESET } else { Symbol::CHECKMARK })
            };
            let mut own = vec![match self.title.kind {
                Kind::Movie => mark(self.is_watched(None, cx), [t("Mark as Watched"), t("Mark as Unwatched")]),
                Kind::Series => {
                    let mut episodes = self.episodes();
                    episodes.retain(|episode| self.is_out(episode));
                    let names = [t("Mark Season as Watched"), t("Mark Season as Unwatched")];
                    mark(
                        !episodes.is_empty() && episodes.iter().all(|episode| self.is_watched(Some(episode), cx)),
                        names,
                    )
                }
            }];
            if target.resume_at.is_some() {
                own.push(MenuItem::new("stop", t("Remove from Continue Watching")).symbol(Symbol::XMARK));
            }
            if self.title.kind == Kind::Series {
                menu = menu.section(self.downloading(cx));
            }
            menu = menu.section(own);
        }
        menu
    }

    /// What can be fetched of a show without choosing each source.
    fn downloading(&self, cx: &Context<Self>) -> Vec<MenuItem> {
        let backend = &self.store.read(cx).backend;
        if !backend.has_source_addons() {
            return Vec::new();
        }
        let episodes = self.episodes_out();
        let state = |video: &Video| self.store.read(cx).download(&video.id).map(|download| download.state);
        let here = episodes.iter().filter(|video| state(video) == Some(State::Done)).count();
        let is_going = |video: &Video| backend.is_queued(&video.id) || state(video) == Some(State::Downloading);
        let (count, going) = (episodes.len(), episodes.iter().filter(|video| is_going(video)).count());
        let season = match (going, here) {
            (0, _) if count == 0 => MenuItem::new("season", t("Download Season")).disabled(),
            (0, here) if here == count => MenuItem::new("season", t("Season Downloaded")).disabled(),
            (0, 0) => MenuItem::new("season", t("Download Season")).subtitle(many!(count; "1 episode", "{} episodes")),
            (0, here) => MenuItem::new("season", t("Download Season"))
                .subtitle(say!("{here} of {count} are here"; here = here, count = count)),
            (_, here) => MenuItem::new("no season", t("Stop Downloading Season"))
                .subtitle(say!("{here} of {count} are here"; here = here, count = count)),
        };
        let follows = MenuItem::new("follow", t("Download New Episodes")).checked(backend.follows(self.kept_by()));
        vec![season.symbol(symbols::TRAY), follows.symbol(Symbol::PLUS)]
    }

    /// The episodes of the season that came out.
    fn episodes_out(&self) -> Vec<Video> {
        let mut episodes = self.episodes();
        episodes.retain(|episode| self.is_out(episode));
        episodes
    }

    fn ask_about(&mut self, episode: &Video, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let mark = if self.is_watched(Some(episode), cx) {
            MenuItem::new("unwatched", t("Mark as Unwatched")).symbol(Symbol::RESET)
        } else {
            MenuItem::new("watched", t("Mark as Watched")).symbol(Symbol::CHECKMARK)
        };
        let (note, sources) = (
            MenuItem::new("note", t("About This Episode")).symbol(symbols::INFO),
            MenuItem::new("sources", t("Choose Source")).symbol(symbols::STACK),
        );
        let menu = if self.is_out(episode) {
            let play = MenuItem::new("play", t("Play")).symbol(symbols::PLAY);
            Menu::new()
                .section([play, sources, downloads::item(self.store.read(cx).download(&episode.id))])
                .section([mark, note])
        } else {
            // The day in a catalog can be wrong.
            Menu::new().section([note, sources])
        };
        self.asked = Some(Some(episode.clone()));
        self.pointed = at;
        self.host.update(cx, |host, cx| host.present_menu(menu, at, window, cx));
    }

    /// Does what was chosen in the menu of an episode, or in that of the title.
    fn act(&mut self, id: &str, episode: Option<Video>, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "play" | "sources" | "start" | downloads::CHOOSE => {
                let place = match &episode {
                    Some(episode) => self.place_of(episode, cx),
                    None => {
                        let mut place = self.next_place(cx);
                        if id == "start" {
                            place.from = None;
                        }
                        place
                    }
                };
                let how = match id {
                    "sources" => Wish::Choose,
                    downloads::CHOOSE => Wish::Save,
                    _ => Wish::Play,
                };
                self.show_sources(place, how, window, cx);
            }
            "trailer" => self.play_trailer(window, cx),
            "watched" | "unwatched" => {
                let (is_watched, own) = (id == "watched", self.kept_by().to_owned());
                let episodes = match episode {
                    Some(episode) => vec![Some(episode)],
                    None if self.title.kind == Kind::Series => {
                        // Nobody has seen what is not out yet.
                        self.episodes()
                            .into_iter()
                            .filter(|episode| !is_watched || self.is_out(episode))
                            .map(Some)
                            .collect()
                    }
                    None => vec![None],
                };
                let title = self.title.clone();
                self.store.update(cx, |store, cx| {
                    let done = store.backend.done(&own);
                    let videos = episodes
                        .iter()
                        .map(|episode| episode.as_ref().map_or(own.clone(), |episode| episode.id.clone()));
                    let changed: Vec<_> = videos.filter(|video| done.contains(video) != is_watched).collect();
                    for episode in &episodes {
                        store.backend.mark(&title, &own, episode.as_ref(), is_watched);
                    }
                    if is_watched {
                        store.backend.tell_seen(&title, &own, changed);
                    } else {
                        store.backend.tell_unseen(title.kind, &own, &changed);
                    }
                    store.refresh_own(cx);
                });
                // Episodes have a mark of their own.
                if self.title.kind == Kind::Movie {
                    let (symbol, words) =
                        if is_watched { (Symbol::CHECKMARK, t("Watched")) } else { (Symbol::RESET, t("Unwatched")) };
                    self.more.update(cx, |more, cx| more.tell_with(symbol, words, cx));
                }
            }
            "stop" => {
                let own = self.kept_by().to_owned();
                self.store.update(cx, |store, cx| store.stop_going_on(&own, cx));
            }
            _ if id.starts_with("chart ") => {
                let Some(next) = ratings::chosen(self.chart, id) else { return };
                // The colours above all of them stay where they are.
                (self.chart, self.way) = (next, 0.0);
                let (name, symbol) = ratings::face(next.chart);
                self.charts.update(cx, |charts, cx| {
                    charts.set_title(name, cx);
                    charts.set_symbol(Some(symbol), cx);
                });
                self.store.read(cx).backend.remember(|memory| memory.ratings = next);
                cx.notify();
            }
            _ if id.starts_with("look ") => {
                if let Some((look, .., symbol)) = LOOKS.iter().find(|(_, own, ..)| *own == id) {
                    (self.look, self.strip.scroll, self.way) = (*look, Scroll::default(), 0.0);
                    self.looks.update(cx, |looks, cx| looks.set_symbol(Some(*symbol), cx));
                    self.store.read(cx).backend.remember(|memory| memory.episodes = *look);
                    cx.notify();
                }
            }
            "season" | "no season" => {
                let (episodes, backend) = (self.episodes_out(), self.store.read(cx).backend.clone());
                match id {
                    "season" => backend.download_all(&self.title, self.kept_by(), &episodes, screen(window, cx)),
                    _ => backend.download_none(&episodes),
                }
                self.store.update(cx, Store::refresh_downloads);
                cx.notify();
            }
            "follow" => {
                let backend = self.store.read(cx).backend.clone();
                let on = !backend.follows(self.kept_by());
                let videos = self.meta.as_ref().map(|meta| meta.videos.as_slice()).unwrap_or_default();
                backend.follow(&self.title, self.kept_by(), videos, on, screen(window, cx));
            }
            playlists::KEEP => self.toggle_kept(cx),
            _ if playlists::is_about_lists(id) => {
                let own = self.kept_by().to_owned();
                playlists::act(id, &self.title, &own, &self.store, cx);
            }
            "note" => {
                if let Some(episode) = &episode {
                    self.show_note(episode, self.pointed, window, cx);
                }
            }
            _ => {
                if let Some(video) = episode.map(|episode| episode.id).or_else(|| self.film()) {
                    downloads::act(id, &video, &self.store, cx);
                }
            }
        }
    }

    /// What happens in an episode, for whoever wants to know.
    fn show_note(&self, episode: &Video, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let note = Note::of(episode, self.extras.get(&episode.id).copied());
        let (label, extent) = (note.title.clone(), note.extent(window));
        let popover = Popover::new(cx.new(|_| note), label, extent);
        self.host.update(cx, |host, cx| host.present_popover(popover, at, window, cx));
    }
}

/// The words about an episode.
struct Note {
    title: SharedString,
    facts: SharedString,
    words: SharedString,
    cached: RefCell<Option<(u32, [Rc<Paragraph>; 3], [f32; 3])>>,
}

impl Note {
    const WIDTH: f32 = 340.0;
    const INSET: f32 = 22.0;

    fn of(episode: &Video, extra: Option<Extra>) -> Self {
        let mut facts = vec![format!("S{} E{}", episode.season, episode.episode)];
        facts.extend(extra.map(|extra| extra.name().to_owned()));
        facts.extend(episodes::until(episode));
        facts.extend(episode.released.as_deref().and_then(day));
        facts.extend(episode.rating.as_ref().map(|rating| format!("★ {rating}")));
        let words = episode.overview.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        Self {
            title: name_of(episode).into(),
            facts: words::joined(&facts, "  ·  ").into(),
            words: words.unwrap_or_else(|| t("Nothing was written about it yet.").into()).into(),
            cached: RefCell::new(None),
        }
    }

    fn lines(&self, window: &Window) -> ([Rc<Paragraph>; 3], [f32; 3]) {
        let scale_bits = crate::design::lettering(window);
        if let Some((s, ref ps, hs)) = *self.cached.borrow()
            && s == scale_bits
        {
            return ([Rc::clone(&ps[0]), Rc::clone(&ps[1]), Rc::clone(&ps[2])], hs);
        }
        let room = f64::from(Self::WIDTH - 2.0 * Self::INSET);
        let p0 = Rc::new(paragraph(&self.title, HEADLINE, room, 2, window));
        let p1 = Rc::new(paragraph(&self.facts, TextStyle::FOOTNOTE, room, 1, window));
        let p2 = Rc::new(paragraph(&self.words, WORDS, room, 14, window));
        let hs = [
            p0.line_count() as f32 * HEADLINE.line_height as f32,
            p1.line_count() as f32 * TextStyle::FOOTNOTE.line_height as f32,
            p2.line_count() as f32 * WORDS.line_height as f32,
        ];
        let ps = [p0, p1, p2];
        *self.cached.borrow_mut() = Some((scale_bits, [Rc::clone(&ps[0]), Rc::clone(&ps[1]), Rc::clone(&ps[2])], hs));
        (ps, hs)
    }

    fn extent(&self, window: &Window) -> gpui::Size<Pixels> {
        let (_, hs) = self.lines(window);
        let words: f32 = hs.iter().sum();
        gpui::size(px(Self::WIDTH), px(words + 14.0 + 2.0 * Self::INSET))
    }
}

impl Render for Note {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ([t, f, w], [th, fh, wh]) = self.lines(window);
        // Glass alone is too clear for this many words.
        let ground = color(DynamicColor::ELEVATED_SYSTEM_BACKGROUND, window, cx).opacity(0.72);
        div()
            .size_full()
            .bg(ground)
            .p(px(Self::INSET))
            .flex()
            .flex_col()
            .child(paint_words(t, th, DynamicColor::LABEL))
            .child(div().pt(px(2.0)).child(paint_words(f, fh, DynamicColor::SECONDARY_LABEL)))
            .child(div().pt(px(12.0)).child(paint_words(w, wh, DynamicColor::LABEL)))
    }
}

/// What of a title is played.
struct Place {
    video: String,
    episode: Option<(u32, u32)>,
    title: Option<String>,
    from: Option<f64>,
}

/// What is on the button that plays it.
fn name_of_target(target: &PlayTarget) -> String {
    match (target.season, target.episode, target.resume_at) {
        (Some(season), Some(episode), Some(_)) => {
            say!("Resume S{season} E{episode}"; season = season, episode = episode)
        }
        (Some(1), Some(1), _) if target.kind == UpNextKind::Start => t("Play First Episode").to_owned(),
        (Some(season), Some(episode), _) => say!("Play S{season} E{episode}"; season = season, episode = episode),
        (.., Some(at)) => say!("Resume · {}", crate::player::clock(at)),
        _ => t("Play").to_owned(),
    }
}

/// The same as long as the next episode is not out.
fn name_of_wait(target: &PlayTarget, until: &str) -> String {
    let (season, episode) = (target.season.unwrap_or(0), target.episode.unwrap_or(0));
    format!("S{season} E{episode} · {until}")
}

fn duration(text: &str) -> Option<String> {
    Some(words::duration(minutes(text)? as u64))
}

/// What is painted of the picture at the top.
struct Top {
    art: Option<(Rc<ImageData>, f64)>,
    /// The same in another size, below it, and how far it is covered.
    below: Option<(Rc<ImageData>, f64)>,
    logo: Option<Rc<ImageData>>,
    name: Option<Rc<Paragraph>>,
    badge: Option<(Badge, f64)>,
    is_alone: bool,
}

fn paint_top(top: &Top, bounds: gpui::Bounds<gpui::Pixels>, window: &mut Window, cx: &gpui::App) {
    let side = |side: gpui::Pixels| f64::from(f32::from(side));
    let extent = size(side(bounds.size.width), side(bounds.size.height));
    let whole = Rect::from_size(extent);
    let clip = Layer::new();
    clip.set_frame(whole);
    clip.set_masks_to_bounds(true);
    clip.set_background(DynamicColor::TERTIARY_SYSTEM_FILL.resolve(crate::design::appearance(window, cx)));
    if let Some((art, seen)) = &top.art {
        let below = top.below.as_ref().map(|(below, _)| (below, *seen));
        let covered = top.below.as_ref().map_or(1.0, |(_, covered)| *covered);
        for (art, seen) in below.into_iter().chain([(art, seen * covered)]) {
            let picture = Layer::new();
            picture.set_frame(covering(art, whole));
            picture.set_contents(Contents::Image { data: art.clone(), tint: None });
            picture.set_opacity(seen);
            clip.add_sublayer(&picture);
        }
        let shade = crate::card::shade(extent, f64::from(u8::from(top.name.is_some())));
        shade.set_opacity(*seen);
        clip.add_sublayer(&shade);
    }
    let inset = f64::from(SHEET_INSET);
    let bottom = extent.height - HEADER_INSET;
    // How much room the logo or the name takes.
    let mut taken = size(0.0, 0.0);
    if !top.is_alone {
        // Its card is still over it.
    } else if let Some(logo) = &top.logo {
        let scale = f64::from(window.scale_factor());
        let own = size(f64::from(logo.width) / scale, f64::from(logo.height) / scale);
        taken = own;
        let layer = Layer::new();
        layer.set_frame(rect(begin(inset, own.width, extent.width), bottom - own.height, own.width, own.height));
        layer.set_contents(Contents::Image { data: logo.clone(), tint: None });
        clip.add_sublayer(&layer);
    } else if let Some(text) = &top.name {
        let style = PAGE_TITLE;
        let height = text.line_count() as f64 * style.line_height;
        taken = size(text.width(), height - NAME_DROP);
        clip.add_sublayer(&text_at(
            text,
            begin(inset, text.width(), extent.width),
            bottom - height + NAME_DROP,
            Color::WHITE,
            window,
        ));
    }
    if let Some((badge, seen)) = top.badge
        && let Some(plate) = badges::plate(badge, extent.width, inset, bottom - badges::HIGH, false, window, cx)
    {
        // Above a name that is as long as the picture.
        if taken.width + plate.bounds().size.width + 24.0 > extent.width - 2.0 * inset {
            plate.set_transform(Affine::translation(0.0, -taken.height - 14.0));
        }
        plate.set_opacity(seen);
        clip.add_sublayer(&plate);
    }
    uiui::paint(&clip, bounds.origin, window.content_mask().bounds, window);
}

pub(crate) fn name_bar_shared(name: SharedString, seen: f32, name_seen: f32, window: &Window, cx: &App) -> gpui::Div {
    let ink = DynamicColor::LABEL.with_alpha(name_seen).hsla(crate::design::appearance(window, cx));
    div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(84.0))
        .child(
            canvas(|_, _, _| {}, move |bounds, (), window, cx| paint_bar(seen, bounds, window, cx))
                .absolute()
                .inset_0(),
        )
        .child(
            div()
                .relative()
                .h(px(68.0))
                .px(px(72.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(HEADLINE.size as f32))
                .font_weight(HEADLINE.weight)
                .text_color(ink)
                .child(div().truncate().child(name)),
        )
}

/// What is scrolled gets lost below the bar.
fn paint_bar(seen: f32, bounds: gpui::Bounds<Pixels>, window: &mut Window, cx: &gpui::App) {
    let ground = DynamicColor::ELEVATED_SYSTEM_BACKGROUND.resolve(crate::design::appearance(window, cx));
    let width = f64::from(f32::from(bounds.size.width));
    let bar = Layer::new();
    bar.set_frame(rect(0.0, 0.0, width, 84.0));
    let solid = Layer::new();
    solid.set_frame(rect(0.0, 0.0, width, 54.0));
    solid.set_background(ground);
    bar.add_sublayer(&solid);
    bar.add_sublayer(&fade(rect(0.0, 54.0, width, 30.0), ground, ground.with_alpha(0.0)));
    bar.set_opacity(seen.into());
    uiui::paint(&bar, bounds.origin, window.content_mask().bounds, window);
}

impl Render for Detail {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.was_drawn = true;
        let now = cx.background_executor().now();
        let time = self.drawn.map_or(0.0, |drawn| now.saturating_duration_since(drawn).as_secs_f64().min(0.05));
        self.slide.advance(Spring::from_response(0.38, 1.0), time);
        let mut moves = self.slide.settle(0.001, 0.01);
        if self.slide.value == 0.0 && self.slide.target == 0.0 && !moves {
            self.sources = None;
        }
        let slide = self.slide.value as f32;
        self.zoom.show_top(slide <= 0.0);
        let (width, height) = (sheet_width(window), sheet_height(window));
        let scale = window.scale_factor();
        // Rounded down, so that nothing of the details is left at the edge while it comes to rest.
        let edge = (width * (1.0 - slide) * scale).floor() / scale;
        // Without motion it fades in where it is.
        let is_still = cx.reduce_motion();
        let (edge, aside) = if is_still { (0.0, 0.0) } else { (edge, -0.3 * width * slide) };
        let sources = (slide > 0.0).then(|| {
            let page = match self.sources.clone() {
                Some(sources) => {
                    (SharedString::from(format!("{}", sources.entity_id())), div().size_full().child(sources))
                }
                None => {
                    let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
                    let page =
                        div().size_full().relative().bg(color(DynamicColor::ELEVATED_SYSTEM_BACKGROUND, window, cx));
                    ("waits".into(), page.child(waiting(secondary)))
                }
            };
            let page = flow("sources").size_full().keeps_size().item(page.0, page.1);
            let seen = if is_still { slide.clamp(0.0, 1.0) } else { 1.0 };
            div().absolute().top_0().left(px(edge)).w(px(width)).h_full().opacity(seen).child(page)
        });
        // One for the title and all that comes over it.
        let place = div().absolute().right(px(16.0)).top(px(16.0 + SETTLES * slide.clamp(0.0, 1.0)));
        let close = place.child(reach(&self.close, window, cx));
        // Skip all hidden title-sheet work while Sources covers the entire sheet.
        if slide >= 1.0 && !moves {
            self.drawn = None;
            let sheet = div()
                .id("detail")
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::key))
                .size_full()
                .relative()
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(color(DynamicColor::ELEVATED_SYSTEM_BACKGROUND, window, cx).opacity(0.55)),
                )
                .children(sources)
                .child(close);
            return flow("detail").size_full().keeps_size().item(self.title_id.clone(), sheet);
        }

        self.choose_season(window, cx);
        moves |= self.scroll.advance(now);
        self.flight.take_if(|flight| flight.is_over(now));

        let room = width - 2.0 * SHEET_INSET;
        let picture = header(window);
        let picture_height = picture.height as f32;
        let store = self.store.clone();

        let logo_fit = logo_pixels(HEADER_LOGO, scale);
        let (art, logo, may_come) = store.update(cx, |store, cx| {
            let art = store.first_picture(&self.title.wide, pixels(picture, scale), cx);
            let logo = self.title.logo.as_ref().map_or(Shown::Missing, |logo| store.picture(logo, logo_fit, cx));
            (art, logo, store.is_looking(&self.title))
        });
        // Below the picture of the card it is there at once, and that one goes as soon as something is below it.
        self.is_below &= !matches!(art, Shown::Waiting);
        self.is_below |= matches!(art, Shown::Ready { .. }) && self.zoom.is_seen();
        let (art, covered) = match art {
            Shown::Ready { data, since } => {
                let part = ease((now.saturating_duration_since(since).as_secs_f64() / 0.3).min(1.0));
                moves |= part < 1.0;
                (Some((data, if self.is_below { 1.0 } else { part })), part)
            }
            Shown::Waiting => (None, 0.0),
            Shown::Missing => (None, 1.0),
        };
        self.zoom.cover(covered);
        let writes_name = matches!(logo, Shown::Missing) && !may_come;
        // While the card is over the sheet, it brings the logo or the name along.
        let is_alone = !self.zoom.is_seen();
        let name = writes_name.then(|| {
            let title_w = (picture.width - 2.0 * f64::from(SHEET_INSET)).max(0.0);
            let (w_bits, s_bits) = ((title_w as f32).to_bits(), crate::design::lettering(window));
            if self
                .top_name_cache
                .as_ref()
                .is_none_or(|(t, w, s, _, _)| *t != self.title_name || *w != w_bits || *s != s_bits)
            {
                let p = Rc::new(paragraph(&self.title_name, PAGE_TITLE, title_w, 2, window));
                let h = p.line_count() as f32 * PAGE_TITLE.line_height as f32;
                self.top_name_cache = Some((self.title_name.clone(), w_bits, s_bits, p, h));
            }
            Rc::clone(&self.top_name_cache.as_ref().expect("populated above").3)
        });
        let below = art.as_ref().and_then(|(art, _)| self.sharp.over(&self.title.id, art, now));
        moves |= below.is_some();
        let badge = store.update(cx, |store, cx| store.badge(&self.title, cx));
        let told = glide("badge", f64::from(u8::from(is_alone && badge.is_some())), window, cx).clamp(0.0, 1.0);
        let badge = badge.map(|badge| (badge, told));
        let top = Top { art, below, logo: logo.data().cloned(), name, badge, is_alone };

        let target = self.target(cx);
        let ready = self.is_ready();
        let next = self.meta.as_ref().and_then(|meta| meta.videos.iter().find(|video| video.id == target.video_id));
        let until = next.filter(|_| target.resume_at.is_none()).and_then(episodes::until);
        let play_title = until.as_deref().map_or_else(|| name_of_target(&target), |until| name_of_wait(&target, until));
        let play_enabled = ready && until.is_none();
        if self.last_play.as_ref() != Some(&(play_title.clone(), play_enabled)) {
            self.last_play = Some((play_title.clone(), play_enabled));
            self.play.update(cx, |play, cx| {
                play.set_title(play_title, cx);
                play.set_enabled(play_enabled, cx);
            });
        }
        let is_kept = playlists::is_on_any(self.store.read(cx), self.kept_by());
        if self.last_keep != Some(is_kept) {
            self.last_keep = Some(is_kept);
            self.keep.update(cx, |keep, cx| {
                keep.set_symbol(Some(if is_kept { Symbol::CHECKMARK } else { Symbol::PLUS }), cx)
            });
        }

        let is_rated = self.id.as_ref().is_some_and(|id| self.store.read(cx).halves(id).is_some());
        let can_rate = self.split.is_some();
        if self.last_rate != Some((is_rated, can_rate)) {
            self.last_rate = Some((is_rated, can_rate));
            self.rate.update(cx, |rate, cx| {
                rate.set_symbol(Some(if is_rated { symbols::STAR_FILL } else { symbols::STAR }), cx);
                rate.set_enabled(can_rate, cx);
            });
        }

        // Everything has its place before it is made, so only what is seen is made.
        let mut parts: Vec<gpui::AnyElement> = Vec::new();
        let offset = self.scroll.offset(scale);
        self.zoom.scrolled(offset.into());
        let mut y = picture_height + 24.0;
        let place = |y: f32| div().absolute().left(px(SHEET_INSET)).w(px(room)).top(px(y - offset));
        parts.push(
            place(y)
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(reach(&self.play, window, cx))
                .child(reach(&self.keep, window, cx))
                .child(reach(&self.rate, window, cx))
                .child(glass(&self.more, window, cx))
                .children(self.film_dial(window, cx))
                .child(flow("facts").keeps_size().flex_1().min_w_0().items(self.facts(cx).map(|facts| {
                    let view = div()
                        .w_full()
                        .pl(px(12.0))
                        .flex()
                        .justify_end()
                        .text_size(px(TextStyle::FOOTNOTE.size as f32))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(DynamicColor::SECONDARY_LABEL, window, cx))
                        // What a download says changes, and the rest stays.
                        .child(morph("facts line", facts).ends());
                    ("facts", view)
                })))
                .into_any_element(),
        );
        y += 44.0 + 20.0;
        if let Some(overview) = self.overview.clone() {
            let (view, own) = self.reading.view(overview, room, window, cx, |detail: &mut Self| &mut detail.reading);
            parts.push(place(y).child(view).into_any_element());
            y += own;
        }
        if let Some(failed) = self.failed.clone().filter(|_| self.title.kind == Kind::Series) {
            let words = Words::new(&failed, TextStyle::FOOTNOTE, DynamicColor::SECONDARY_LABEL, room, 2, window);
            let own = words.height;
            parts.push(place(y + 10.0).child(words.element()).into_any_element());
            y += own + 10.0;
        }

        let come = glide("scores", f64::from(u8::from(!self.scores.all.is_empty())), window, cx) as f32;
        if come > 0.0 {
            parts.push(place(y + 14.0 * come).opacity(come).child(self.scores(window, cx)).into_any_element());
            y += (14.0 + SCORES - 6.0) * come;
        }

        y += 26.0;
        self.parts_top = f64::from(y - 84.0);
        parts.push(
            place(y)
                .h(px(36.0))
                .flex()
                .items_center()
                .justify_between()
                .child(reach(&self.parts, window, cx))
                .child({
                    let (has_episodes, has_ratings) =
                        (self.part == Part::Episodes, self.part == Part::Ratings && !self.board.is_empty());
                    let has_seasons = has_episodes || has_ratings && self.chart.chart == Chart::List;
                    let charts = has_ratings.then(|| ("charts", reach(&self.charts, window, cx)));
                    let seasons = self
                        .seasons
                        .clone()
                        .filter(|_| has_seasons)
                        .map(|seasons| ("season", reach(&seasons, window, cx)));
                    let looks = has_episodes.then(|| ("looks", reach(&self.looks, window, cx)));
                    flow("choices").hugs(1.0).flex_row().gap(px(10.0)).items(seasons).items(looks).items(charts)
                })
                .into_any_element(),
        );
        y += 36.0 + 18.0;
        // What comes from here on goes when something else is chosen above.
        let above = std::mem::take(&mut parts);
        let mut legend = None;
        let edge_top = (y - 18.0 - offset).clamp(0.0, height);
        let own = ((room - (COLUMNS - 1) as f32 * SMALL_GAP) / COLUMNS as f32).floor();
        let extent = size(own.into(), f64::from((own * 9.0 / 16.0).round()));
        let step = extent.height as f32 + SMALL_GAP;
        let first = y;
        let cell = |index: usize| {
            let (row, column) = ((index / COLUMNS) as f32, (index % COLUMNS) as f32);
            (column * (own + SMALL_GAP), first + row * step)
        };
        let is_seen = |at: f32| at - offset < height + 40.0 && at - offset + step > -40.0;
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let nothing = |drawn, title: &'static str, line: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            let nothing = Empty::new(drawn, title).line(line).small();
            place(first + 24.0).child(nothing.view(window, cx)).into_any_element()
        };
        let waits = || place(first + 30.0).flex().justify_center().child(SMALL.element(secondary)).into_any_element();
        if self.part != Part::Ratings {
            self.ratings_change = None;
        }
        match self.part {
            Part::Episodes => {
                if self.season_episodes.is_empty() {
                    parts.push(if self.meta.is_none() && self.failed.is_none() {
                        waits()
                    } else {
                        let line = t("They are listed here once they are known.");
                        nothing(&empty::SCREEN, t("No episodes yet"), line, window, cx)
                    });
                    y += NOTHING;
                }
                let watched = store.read(cx).backend.core.settings().watched_fraction();
                let layout = Layout::new(self.look, room);
                let [step, down] = layout.step();
                let is_row = self.look == Look::Row && !self.season_episodes.is_empty();
                let along = if is_row {
                    self.strip.advance(self.season_episodes.len(), step, layout.gap(), room, window, now)
                } else {
                    0.0
                };
                let changing = self.episode_looks.now(layout, along, self.season, window, cx);
                let meta = self.meta.clone();
                let meta_ptr = meta.as_ref().map_or(0, |meta| Rc::as_ptr(meta) as usize);
                let own_entity = cx.entity().downgrade();
                let flight = self.flight.as_ref().map(|flight| (flight.video.clone(), flight.to.clone()));
                let (season_episodes, progress_index, progress, store_ref, extras, title, list_cache) = (
                    &self.season_episodes,
                    &self.progress_index,
                    &self.progress,
                    &self.store,
                    &self.extras,
                    &self.title,
                    &mut self.list_cache,
                );
                type Build<'a> = dyn FnMut(&Episode, usize, &mut ListRowCache, &mut Window, &mut Context<Detail>) -> gpui::AnyElement
                    + 'a;
                let with_episode = |index: usize,
                                    list_cache: &mut ListRowCache,
                                    window: &mut Window,
                                    cx: &mut Context<Self>,
                                    build: &mut Build<'_>| {
                    let meta = meta.as_ref().expect("season_episodes is empty without meta");
                    let video_index = season_episodes[index];
                    let video = &meta.videos[video_index];
                    let progress = progress_index.get(&video.id).map(|&idx| &progress[idx]);
                    let download = downloads::word_of(&video.id, store_ref.read(cx));
                    let extra = extras.get(&video.id).copied();
                    let stand = Stand::of_video(&video.id, store_ref.read(cx));
                    let place = flight.as_ref().filter(|(id, _)| *id == video.id).map(|(_, to)| to.clone());
                    let (own, meta_of) = (own_entity.clone(), meta.clone());
                    let press = Rc::new(move |window: &mut Window, cx: &mut App| {
                        let Some(video) = meta_of.videos.get(video_index) else { return };
                        own.update(cx, |detail, cx| detail.press_dial(video, stand, window, cx)).ok();
                    });
                    let dial = Some(Dial { stand, press, place });
                    let episode = Episode { title, video, progress, watched, is_current: false, extra, download, dial };
                    build(&episode, video_index, list_cache, window, cx)
                };
                let make_episode = |index: usize,
                                    list_cache: &mut ListRowCache,
                                    window: &mut Window,
                                    cx: &mut Context<Self>| {
                    let meta = meta.as_ref().expect("season_episodes is empty without meta");
                    with_episode(index, list_cache, window, cx, &mut |episode, video_index, list_cache, window, cx| {
                        Self::build_episode(
                            store_ref,
                            own_entity.clone(),
                            meta,
                            video_index,
                            meta_ptr,
                            episode,
                            &layout,
                            list_cache,
                            window,
                            cx,
                        )
                    })
                };
                if let Some(change) = changing {
                    let [going, coming] = change.seen();
                    let ([from_look, to_look], part) = (change.looks(), change.part());
                    let cards = Layout::new(Look::Cards, room).extent;
                    let is_seen = |[x, at, wide, high]: [f32; 4]| {
                        let top = first + at - offset;
                        top < height + 40.0 && top + high > -40.0 && x < width && x + wide > 0.0
                    };
                    let is_card = |look| matches!(look, Look::Cards | Look::Row);
                    // The picture turns into a number, which comes below it before it is gone, so that nothing gets
                    // darker on the way. Words that are on a card come and go with it.
                    let toward = match (from_look == Look::Numbers, to_look == Look::Numbers) {
                        (false, true) => Some(part),
                        (true, false) => Some(1.0 - part),
                        _ => None,
                    };
                    let pictured = toward.map_or(1.0, |near| 1.0 - ((near - 0.3) / 0.5).clamp(0.0, 1.0));
                    let numbered = toward.map(|near| ((near - 0.1) / 0.5).clamp(0.0, 1.0));
                    let named = match (is_card(from_look), is_card(to_look)) {
                        (true, true) => 1.0,
                        (true, false) => going,
                        (false, true) => coming,
                        (false, false) => 0.0,
                    };
                    // The words of a line, or a number, at each end, and how much of them is seen.
                    let beside = [(change.before(), going), (Some(&layout), coming)].map(|(own, light)| {
                        let own = own.copied().filter(|own| !is_card(own.look))?;
                        let light = if own.look == Look::Numbers { numbered.unwrap_or(light) } else { light };
                        (light > 0.0).then_some((own, light))
                    });
                    let mix = |from: f32, to: f32| from + (to - from) * part;
                    for index in 0..season_episodes.len() {
                        let [(from, round), (to, other)] = change.places(index);
                        let ends = [is_seen(from), is_seen(to)];
                        // What is outside of the window at one end only fades at the other.
                        let (spot, round, light) = match ends {
                            [true, true] => {
                                (std::array::from_fn(|side| mix(from[side], to[side])), mix(round, other), 1.0)
                            }
                            [true, false] => (from, round, going),
                            [false, true] => (to, other, coming),
                            [false, false] => continue,
                        };
                        let small = Small {
                            part: f64::from(spot[2]) / cards.width,
                            radius: round.into(),
                            quiet: (1.0 - f64::from(named)).min(0.99),
                            reach: spot[2],
                        };
                        let meta = meta.clone().expect("season_episodes is empty without meta");
                        let mut build = |episode: &Episode,
                                         video_index: usize,
                                         list_cache: &mut ListRowCache,
                                         window: &mut Window,
                                         cx: &mut Context<Self>| {
                            let open = || Self::opener(own_entity.clone(), meta.clone(), video_index);
                            let mut all = Vec::new();
                            for (end, (own, light)) in
                                beside.iter().enumerate().filter_map(|(end, own)| Some((end, (*own)?)))
                            {
                                if !ends[end] {
                                    continue;
                                }
                                let [x, at] = own.place(index);
                                let view = episode.beside(&own, store_ref, meta_ptr, list_cache, open(), window, cx);
                                let at = place(first + at).left(px(SHEET_INSET + x)).w(px(own.extent.width as f32));
                                all.push(at.opacity(light).child(view).into_any_element());
                            }
                            if light * pictured > 0.0 {
                                let card = episode.flying(cards, small, store_ref, open(), window, cx);
                                let at = div().absolute().left(px(spot[0])).top(px(first + spot[1] - offset));
                                all.push(at.opacity(light * pictured).child(card).into_any_element());
                            }
                            div().absolute().inset_0().children(all).into_any_element()
                        };
                        parts.push(with_episode(index, list_cache, window, cx, &mut build));
                    }
                } else if is_row {
                    let first_seen = ((along - SHEET_INSET) / step).floor().max(0.0) as usize;
                    let last_seen = (((along + width - SHEET_INSET) / step).ceil() as usize).min(season_episodes.len());
                    let cards: Vec<_> = (first_seen..last_seen)
                        .map(|index| {
                            let x = SHEET_INSET + layout.place(index)[0] - along;
                            div().absolute().top_0().left(px(x)).child(make_episode(index, list_cache, window, cx))
                        })
                        .collect();
                    let height = layout.extent.height as f32;
                    let arrows: Vec<_> = self.strip.arrows(height, SHEET_INSET, cx).collect();
                    parts.push(
                        place(first)
                            .id("row")
                            .left_0()
                            .w(px(width))
                            .h(px(height))
                            .on_hover(cx.listener(|detail, hovered, _, cx| {
                                detail.strip.hover(*hovered);
                                cx.notify();
                            }))
                            .on_scroll(cx.listener(|detail, event: &gpui::ScrollEvent, _, cx| {
                                if detail.strip.wheel(event, cx.background_executor().now()) {
                                    cx.stop_propagation();
                                    cx.notify();
                                }
                            }))
                            .children(cards)
                            .children(arrows)
                            .into_any_element(),
                    );
                } else {
                    for index in 0..season_episodes.len() {
                        let [x, at] = layout.place(index);
                        let at = first + at;
                        if at - offset < height + 40.0 && at - offset + down > -40.0 {
                            let own = px(layout.extent.width as f32);
                            parts.push(
                                place(at)
                                    .left(px(SHEET_INSET + x))
                                    .w(own)
                                    .child(make_episode(index, list_cache, window, cx))
                                    .into_any_element(),
                            );
                        }
                    }
                }
                y += layout.height(self.season_episodes.len());
            }
            Part::Ratings => {
                let made_for = (self.chart, self.season, room.to_bits());
                if self.ratings_cache.as_ref().is_none_or(|(before, ..)| *before != made_for) {
                    let (pieces, high) = ratings::pieces(&self.board, self.chart, self.season, room);
                    // Only another look of the same episodes goes over into the new one.
                    let was = self.ratings_change.take();
                    self.ratings_change = match self.ratings_cache.take() {
                        Some(((how, season, wide), old, _))
                            if (season, wide) == (self.season, room.to_bits())
                                && !old.is_empty()
                                && !pieces.is_empty()
                                && !cx.reduce_motion() =>
                        {
                            Some(ratings::Change::new(was, (how, old), (self.chart, &pieces), &self.board, window, cx))
                        }
                        _ => None,
                    };
                    self.ratings_cache = Some((made_for, pieces, high));
                }
                if self.ratings_change.as_mut().is_some_and(|change| !change.advance(window, cx)) {
                    self.ratings_change = None;
                }
                let (pieces, high) =
                    self.ratings_cache.as_ref().map_or((&[][..], 0.0), |(_, pieces, high)| (pieces.as_slice(), *high));
                if pieces.is_empty() {
                    let waits_for = self.meta.is_none() && self.failed.is_none() || self.rating.is_some();
                    parts.push(if waits_for {
                        waits()
                    } else {
                        let line = t("Nobody has rated the episodes yet.");
                        nothing(&empty::RATING, t("No ratings yet"), line, window, cx)
                    });
                    y += NOTHING;
                }
                let own = cx.entity().downgrade();
                let told = move |video: &Video, at, window: &mut Window, cx: &mut App| {
                    own.update(cx, |detail, cx| detail.show_note(video, at, window, cx)).ok();
                };
                let is_seen = |piece: &ratings::Piece| {
                    let at = first + piece.top;
                    at - offset < height + 40.0 && at - offset + piece.height > -40.0
                };
                let change = self.ratings_change.as_ref();
                let drawn = if change.is_some() { Drawn::Coming } else { Drawn::Whole };
                let [going, coming] = change.map_or([0.0, 1.0], ratings::Change::seen);
                if let Some(change) = change {
                    let seen = [offset - first - 40.0, offset - first + height + 40.0];
                    parts.push(place(first).h(px(high)).child(change.flight(seen, window)).into_any_element());
                    let (how, before) = change.before();
                    for piece in before.iter().filter(|piece| going > 0.0 && !piece.is_legend() && is_seen(piece)) {
                        let view = piece.view(&self.pointer, how, told.clone(), Drawn::Going, window, cx);
                        let own = place(first + piece.top).h(px(piece.height)).opacity(going);
                        parts.push(own.child(gpui::left_to_right(view)).into_any_element());
                    }
                }
                for piece in pieces.iter().filter(|piece| is_seen(piece)) {
                    let view = piece.view(&self.pointer, self.chart, told.clone(), drawn, window, cx);
                    let view = place(first + piece.top).h(px(piece.height)).child(gpui::left_to_right(view));
                    // What the colours mean stays while another view comes.
                    if piece.is_legend() {
                        legend = Some(view.into_any_element());
                    } else {
                        parts.push(view.opacity(coming).into_any_element());
                    }
                }
                y += high;
            }
            Part::Alike => {
                let imdb = self.id.clone().filter(|id| id.starts_with("tt"));
                let (titles, progress) = match (imdb, self.loading.is_some()) {
                    (Some(imdb), _) => store.update(cx, |store, cx| {
                        let listing = store.list(&List::Similar { kind: self.title.kind, imdb }, cx);
                        (listing.titles.clone(), listing.progress.clone())
                    }),
                    (None, true) => (Rc::default(), Loading::Loading),
                    (None, false) => (Rc::default(), Loading::Ready),
                };
                let titles: Vec<_> =
                    titles.iter().filter(|title| title.id != self.title.id).take(ALIKE).cloned().collect();
                if titles.is_empty() {
                    parts.push(if progress == Loading::Loading {
                        waits()
                    } else {
                        let line = t("Nothing like it was found.");
                        nothing(&empty::LIST, t("Nothing similar"), line, window, cx)
                    });
                    y += NOTHING;
                }
                for (index, title) in titles.iter().enumerate() {
                    let (x, at) = cell(index);
                    if is_seen(at) {
                        let card = title_card(&Entry::of(title.clone()), extent, &store, window, cx);
                        parts.push(place(at).left(px(SHEET_INSET + x)).w(px(own)).child(card).into_any_element());
                    }
                }
                y += (titles.len().div_ceil(COLUMNS) as f32 * step - SMALL_GAP).max(0.0);
            }
            Part::Facts => {
                let columns = ((room + SMALL_GAP) / (PORTRAIT + 34.0 + SMALL_GAP)).floor().max(1.0) as usize;
                let wide = (room + SMALL_GAP) / columns as f32 - SMALL_GAP;
                let count = self.cast_cache.len().min(columns);
                for (index, person) in self.cast_cache[..count].iter().enumerate() {
                    let x = index as f32 * (wide + SMALL_GAP);
                    let own = self.portrait(person, wide, window, cx);
                    parts.push(place(y).left(px(SHEET_INSET + x)).w(px(wide)).child(own).into_any_element());
                }
                if count > 0 {
                    y += PORTRAIT + 10.0 + 36.0 + 28.0;
                }
                let meta_ptr = self.meta.as_ref().map_or(0, |meta| Rc::as_ptr(meta) as usize);
                let (room_bits, scale_bits) = (room.to_bits(), crate::design::lettering(window));
                let half = (room - 28.0) / 2.0;
                if self.meta.is_some()
                    && self
                        .all_facts_cache
                        .as_ref()
                        .is_none_or(|(p, r, s, _)| *p != meta_ptr || *r != room_bits || *s != scale_bits)
                {
                    let shaped = self
                        .all_facts()
                        .into_iter()
                        .map(|(name, value)| {
                            let name_s: SharedString = name.into();
                            let value_s: SharedString = value.into();
                            let np = Rc::new(paragraph(&name_s, TextStyle::FOOTNOTE, half.into(), 1, window));
                            let nh = np.line_count() as f32 * TextStyle::FOOTNOTE.line_height as f32;
                            let vp = Rc::new(paragraph(&value_s, WORDS, half.into(), 3, window));
                            let vh = vp.line_count() as f32 * WORDS.line_height as f32;
                            (np, nh, vp, vh)
                        })
                        .collect();
                    self.all_facts_cache = Some((meta_ptr, room_bits, scale_bits, shaped));
                }
                let facts = self
                    .all_facts_cache
                    .as_ref()
                    .filter(|(p, r, s, _)| *p == meta_ptr && *r == room_bits && *s == scale_bits)
                    .map_or(&[][..], |(_, _, _, facts)| facts.as_slice());
                if facts.is_empty() {
                    parts.push(if self.meta.is_none() && self.failed.is_none() {
                        waits()
                    } else {
                        nothing(&empty::WORDS, t("No details"), t("Nothing more is known."), window, cx)
                    });
                    y += NOTHING;
                }
                for pair in facts.chunks(2) {
                    let mut tallest = 0.0_f32;
                    for (column, (np, nh, vp, vh)) in pair.iter().enumerate() {
                        tallest = tallest.max(*nh + 2.0 + *vh);
                        let x = column as f32 * (half + 28.0);
                        let fact = div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(paint_words(Rc::clone(np), *nh, DynamicColor::SECONDARY_LABEL))
                            .child(paint_words(Rc::clone(vp), *vh, DynamicColor::LABEL));
                        parts.push(place(y).left(px(SHEET_INSET + x)).w(px(half)).child(fact).into_any_element());
                    }
                    y += tallest + 18.0;
                }
            }
        }
        if self.part != Part::Episodes {
            self.episode_looks = episodes::Looks::default();
        }
        let shown: u64 = match self.part {
            Part::Episodes => {
                // Another look goes over into the new one, and only fades with reduced motion.
                let look = if cx.reduce_motion() { self.look as u64 } else { 0 };
                (1 << 40)
                    | (look << 33)
                    | (u64::from(self.meta.is_some()) << 32)
                    | u64::from(self.season.unwrap_or(u32::MAX))
            }
            Part::Ratings => {
                let how = self.chart;
                // Another look goes over into the new one, and only fades with reduced motion. A season is only
                // chosen here in the list.
                let season = self.season.unwrap_or(0);
                let which = (how.chart as u64) << 2 | u64::from(how.has_rows) << 1 | u64::from(how.by_season);
                let which = if cx.reduce_motion() { which } else { 0 };
                (2 << 40) | which << 33 | u64::from(self.meta.is_some()) << 32 | u64::from(season)
            }
            Part::Facts => (3 << 40) | u64::from(self.meta.is_some()),
            Part::Alike => 4 << 40,
        };
        let below = std::mem::replace(&mut parts, above);
        let changing = |name: &'static str, shown: usize, parts: Vec<gpui::AnyElement>| {
            let parts = div().absolute().left_0().w_full().top(px(-edge_top)).h(px(height)).children(parts);
            let parts = div().size_full().relative().child(parts);
            flow(name).absolute().inset_0().top(px(edge_top)).keeps_size().way(self.way, 0.0).item((name, shown), parts)
        };
        let legend = changing("legend", self.part as usize, legend.into_iter().collect());
        let below = changing("below", shown as usize, below);
        // The tabs stay where they are when another one has less below it.
        let least = self.parts_top.min(self.scroll.target());
        self.scroll.set_limit(f64::from(y + SHEET_INSET - height).max(least));
        self.drawn = moves.then_some(now);
        if moves {
            window.request_animation_frame();
        }

        // Once the picture is gone, its place is taken by the name of the title. The logo goes before that comes.
        let seen = ((offset - picture_height + 70.0) / 24.0).clamp(0.0, 1.0);
        let name_seen = ((offset - picture_height + 46.0) / 24.0).clamp(0.0, 1.0);
        let bar = (seen > 0.0).then(|| name_bar_shared(self.title_name.clone(), seen, name_seen, window, cx));

        let scroll_bar = scroll_bar(&mut self.scroll, [76.0, 24.0], window, cx);
        let sheet = div()
            .id("detail")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .relative()
            .overflow_hidden()
            .child(
                div()
                    .id("title")
                    .absolute()
                    .top_0()
                    .left(px(aside))
                    .w(px(width))
                    .h_full()
                    .on_scroll(cx.listener(|detail, event: &gpui::ScrollEvent, _, cx| {
                        let ([_, down], exact) = ways(&event.delta);
                        if detail.scroll.wheel(down, exact, cx.background_executor().now()) {
                            cx.notify();
                        }
                    }))
                    .child(
                        canvas(|_, _, _| {}, move |bounds, (), window, cx| paint_top(&top, bounds, window, cx))
                            .absolute()
                            .left_0()
                            .top(px(-offset))
                            .w(px(width))
                            .h(px(picture_height)),
                    )
                    .child(below)
                    .child(legend)
                    .children(parts)
                    .children(bar)
                    .child(scroll_bar),
            )
            .when(slide > 0.0, |view| {
                view.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(color(DynamicColor::ELEVATED_SYSTEM_BACKGROUND, window, cx).opacity(slide.min(1.0) * 0.55)),
                )
            })
            .children(sources)
            .child(close)
            .children(self.flight.as_ref().map(|flight| flight.element(aside.into(), window, cx)));
        // Another title can take its place.
        flow("detail").size_full().keeps_size().item(self.title_id.clone(), sheet)
    }
}

impl Detail {
    /// The ring of a film, once that is or was fetched.
    fn film_dial(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let id = self.film()?;
        let stand = Stand::of_video(&id, self.store.read(cx));
        let place = self.flight.as_ref().filter(|flight| flight.video == id).map(|flight| flight.to.clone());
        if stand == Stand::Offered {
            return None;
        }
        let (store, video) = (self.store.clone(), id.clone());
        let press = cx.listener(move |detail, _: &gpui::ClickEvent, window, cx| {
            if !downloads::press(stand, &video, &store, cx) {
                let menu = Menu::new().section([downloads::item(store.read(cx).download(&video))]);
                (detail.asked, detail.pointed) = (Some(None), window.mouse_position());
                detail.host.update(cx, |host, cx| host.present_menu(menu, detail.pointed, window, cx));
            }
        });
        let ring = dial::button(id.into(), stand, window, cx).on_click(press);
        let ring = div().relative().flex_none().child(ring).when(place.is_some(), |ring| ring.opacity(0.0));
        Some(ring.children(place.map(dial::tells)))
    }

    /// What a click on an episode does: it plays, or tells why it can't.
    fn opener(
        own: gpui::WeakEntity<Self>,
        meta: Rc<Meta>,
        video_index: usize,
    ) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
        move |window: &mut Window, cx: &mut gpui::App| {
            own.update(cx, |detail, cx| {
                let Some(chosen) = meta.videos.get(video_index) else { return };
                if !detail.is_out(chosen) {
                    return detail.show_note(chosen, window.mouse_position(), window, cx);
                }
                let place = detail.place_of(chosen, cx);
                detail.show_sources(place, Wish::Play, window, cx);
            })
            .ok();
        }
    }

    #[expect(clippy::too_many_arguments, reason = "borrows list_cache cleanly alongside Detail fields")]
    fn build_episode(
        store: &Entity<Store>,
        own: gpui::WeakEntity<Self>,
        meta: &Rc<Meta>,
        video_index: usize,
        meta_ptr: usize,
        episode: &Episode,
        layout: &Layout,
        list_cache: &mut ListRowCache,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let video = episode.video;
        let open = Self::opener(own.clone(), meta.clone(), video_index);
        let id = SharedString::from(video.id.clone());
        let (ask_meta, note_meta) = (meta.clone(), meta.clone());
        let view = episode.view_cached(layout, store, meta_ptr, Some(list_cache), open, window, cx).on_mouse_down(
            MouseButton::Right,
            cx.listener(move |detail, event: &gpui::MouseDownEvent, window, cx| {
                if let Some(asked) = ask_meta.videos.get(video_index) {
                    detail.ask_about(asked, event.position, window, cx);
                }
            }),
        );
        if !matches!(layout.look, Look::Cards | Look::Row) {
            return view.into_any_element();
        }
        let ring = episode.dial.as_ref().filter(|dial| dial.stand != Stand::Offered).map(|dial| {
            let ring = dial.button(&id, &id, window, cx);
            div().absolute().bottom(px(6.0)).right(px(6.0)).rounded_full().bg(gpui::black().opacity(0.55)).child(ring)
        });
        div()
            .group(id.clone())
            .relative()
            .child(view)
            .children(ring)
            .child(
                div()
                    .id("note")
                    .role(gpui::Role::Button)
                    .aria_label(t("About this episode"))
                    .absolute()
                    .top(px(8.0))
                    .left(px(8.0))
                    .size(px(26.0))
                    .rounded_full()
                    .bg(gpui::black().opacity(0.55))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(0.0)
                    .group_hover(id, |style| style.opacity(1.0))
                    // The card may not take it for a press on itself, but it has to stay hovered.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(symbols::INFO.icon(12.0, DynamicColor::WHITE))
                    .on_click(cx.listener(move |detail, event: &gpui::ClickEvent, window, cx| {
                        if let Some(told) = note_meta.videos.get(video_index) {
                            detail.show_note(told, event.position(), window, cx);
                        }
                    })),
            )
            .into_any_element()
    }

    fn portrait(
        &self,
        person: &Rc<Person>,
        wide: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // Only some catalogs know more about somebody.
        let id = SharedString::from(format!("person {}", person.name));
        let disc = window.use_keyed_state((ElementId::from(id.clone()), "disc"), cx, |_, _| Disc::default());
        let picture = lent_disc(&disc, person.photo.as_deref(), PORTRAIT, &self.store, window, cx);
        let reached = person.tmdb_id.map(|_| (spot(&id, window, cx), self.store.clone(), Rc::clone(person)));
        let [hover, tint] =
            [DynamicColor::QUATERNARY_SYSTEM_FILL, cx.global::<Theme>().tint].map(|fill| color(fill, window, cx));
        let line = |text: &str, style: TextStyle, color: DynamicColor| {
            div()
                .w_full()
                .text_center()
                .truncate()
                .text_size(px(style.size as f32))
                .line_height(px(style.line_height as f32))
                .font_weight(style.weight)
                .text_color(crate::design::color(color, window, cx))
                .child(text.to_owned())
        };
        div()
            .id(id)
            .relative()
            .w(px(wide))
            .flex()
            .flex_col()
            .items_center()
            .when_some(reached, |view, ((focus, place), store, person)| {
                let ground = div()
                    .id("ground")
                    .absolute()
                    .top(px(-10.0))
                    .bottom(px(-8.0))
                    .left(px(-2.0))
                    .right(px(-2.0))
                    .rounded(px(16.0));
                let group = SharedString::from(format!("{} plate", person.name));
                view.group(group.clone())
                    .role(gpui::Role::Button)
                    .aria_label(person.name.clone())
                    .track_focus(&focus)
                    .focus_visible(move |style| style.text_color(tint))
                    .child(place)
                    .child(ground.group_hover(group, move |style| style.bg(hover)))
                    .on_click(move |_, window, cx| {
                        let zoom = zoom_of_disc(&disc, person.photo.as_deref(), PORTRAIT, &store, window, cx);
                        store.update(cx, |_, cx| cx.emit(Go::Person(person.clone(), zoom)))
                    })
            })
            .child(div().relative().child(picture))
            .child(div().h(px(10.0)))
            .child(line(&person.name, TextStyle::FOOTNOTE.weight(FontWeight::MEDIUM), DynamicColor::LABEL))
            .child(line(person.character.as_deref().unwrap_or(""), TextStyle::CAPTION, DynamicColor::SECONDARY_LABEL))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_days_are_read_as_catalogs_write_them() {
        assert_eq!(duration("142 min").as_deref(), Some("2 h 22 min"));
        assert_eq!(duration("2h22min").as_deref(), Some("2 h 22 min"));
        assert_eq!(duration("45 min").as_deref(), Some("45 min"));
        assert_eq!(duration(""), None);
        assert_eq!(day("2024-05-17T00:00:00.000Z").as_deref(), Some("17 May 2024"));
        assert_eq!(day("soon"), None);
    }
}
