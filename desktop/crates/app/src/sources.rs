//! Where a title can be played from, to choose from. The step after its details, on the same sheet.

use crate::design::{
    HEADLINE, SHEET_INSET, TITLE, Turns, button, color, glide, paragraph, plate, sheet_height, sheet_width,
};
use crate::dial::{self, Stand};
use crate::empty::{self, Empty};
use crate::flags::{flag, has_flag};
use crate::quiet::{self, chip};
use crate::reading::paint_words;
use crate::scroll::{Scroll, Scrolls, scroll_bar, ways};
use crate::source_filters;
use crate::source_info::{BESIDE, Back, SourceInfo};
use crate::spinner::SMALL;
use crate::steer::{reach, spot, steer};
use crate::store::Store;
use crate::symbols;
use futures::StreamExt as _;
use gpui::{
    App, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton,
    Pixels, Point, Role, SharedString, Task, Window, div, prelude::*, px,
};
use polarity_backend::choice::{Choice, Counts, Order, Quality, Range, language};
use polarity_backend::many;
use polarity_backend::provenance::Place;
use polarity_backend::say;
use polarity_backend::sources::{Found, Screen, Source, Stream, used};
use polarity_backend::title::Kind;
use polarity_backend::words::{self, t};
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::colors::DynamicColor;
use uiui::flow::{Flow, flow};
use uiui::letters::morph;
use uiui::text::{Paragraph, TextStyle};
use uiui::{
    GlassButton, GlassButtonEvent, GlassButtonSize, GlassTabs, Menu, MenuItem, PresentationHost, PresentationResult,
    Select, SelectOption, Symbol, Theme, ValueChanged,
};

/// Up to the list, and more of it once something is chosen in the filters.
const HEADER: f32 = 138.0;
const CHOSEN: f32 = 42.0;
/// Below the list, where the name of a file stands.
const FOOTER: f32 = 44.0;
const ROW: f32 = 66.0;
const BEST: f32 = 90.0;
/// How many flags a row has room for.
const FLAGS: usize = 4;
const ROW_GAP: f32 = 2.0;
/// The words above the best one and above the rest.
const CAPTION: f32 = 32.0;
/// The plate of a row reaches this far beyond the edges of the words above it.
const LINE_INSET: f32 = 14.0;
/// How many marks a row has at most.
const MARKS: usize = 6;
/// What the choice of all add-ons is called in the menu.
const EVERY: &str = "every add-on";
/// How long after the mouse was moved over the list a press can be on its way.
const AIM: Duration = Duration::from_millis(500);
/// How long the best source is waited for before the best so far is taken.
const PATIENCE: Duration = Duration::from_secs(4);

const PLAY: &str = "play source";
const SAVE: &str = "save source";
const INFO: &str = "source info";

pub enum SourcesEvent {
    Back,
    Close,
    /// Somewhere to add add-ons is wanted.
    Addons,
    Chosen(Source),
    /// One is to be kept on this computer.
    Save(Source),
}

/// What is asked for.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub kind: Kind,
    pub video: String,
    /// The film or the episode, for the user.
    pub name: SharedString,
    /// In seconds.
    pub runtime: Option<f64>,
    /// Whether the best one is played without being chosen.
    pub picks: bool,
    /// They are there to be downloaded instead of played.
    pub saves: bool,
}

impl Wanted {
    /// The title it belongs to. What is chosen for one episode is wanted for the next as well.
    fn title(&self) -> String {
        self.video.split(':').next().unwrap_or_default().to_owned()
    }
}

/// Incremental filter change so chips never clone a full `Choice`.
#[derive(Clone, Debug)]
pub(crate) enum FilterDelta {
    Order(Order),
    Language(Option<&'static str>),
    Size(Option<Range>),
    Feature(&'static str),
    Group(Option<String>),
}

/// Precomputed per-source strings so `render()` allocates nothing for rows or comparisons.
struct RowMeta {
    key: SharedString,
    name: SharedString,
    about: SharedString,
    size: SharedString,
    seeders: Option<SharedString>,
    /// Codes of what is spoken that are shown as flags, and how many more there are.
    flags: Vec<&'static str>,
    more: Option<SharedString>,
    aria: SharedString,
    marks: Vec<&'static str>,
}

impl RowMeta {
    fn of(source: &Source) -> Self {
        let has_hdr10_plus = source.features.contains(&"HDR10+");
        let marks = source
            .features
            .iter()
            .copied()
            .filter(|feature| *feature != "HDR" || !has_hdr10_plus)
            .take(MARKS)
            .collect();
        // What is spoken goes first, so that it is at one place in all rows.
        let (mut flags, words): (Vec<_>, Vec<_>) = source.languages.iter().copied().partition(|code| has_flag(code));
        // Two flags already say that there are several.
        let words = words.into_iter().filter(|code| *code != polarity_backend::choice::MANY || flags.len() < 2);
        let mut facts: Vec<_> = words.map(language).collect();
        facts.push(source.addon.clone());
        facts.extend(source.group.clone());
        let more = flags.len().saturating_sub(FLAGS);
        flags.truncate(FLAGS);
        facts.retain(|fact| !fact.trim().is_empty());
        let mut aria = format!("{} {}, {}", quality(source), source.name, source.addon);
        for code in &source.languages {
            aria.push_str(&format!(", {}", language(code)));
        }
        if let Some(count) = source.seeders {
            aria.push_str(&format!(", {}: {count}", t("Seeders")));
        }
        Self {
            key: key(source),
            name: SharedString::from(source.name.clone()),
            about: words::joined(&facts, "  ·  ").into(),
            size: source.size().unwrap_or_else(|| "–".to_owned()).into(),
            seeders: source.seeders.map(|count| count.to_string().into()),
            flags,
            more: (more > 0).then(|| format!("+{more}").into()),
            aria: aria.into(),
            marks,
        }
    }
}

pub struct Sources {
    wanted: Wanted,
    store: Entity<Store>,
    host: Entity<PresentationHost>,
    found: Found,
    row_meta: Vec<RowMeta>,
    choice: Choice,
    /// Features to ask for as soon as there is anything with them.
    wants: Option<Vec<String>>,
    counts: Counts,
    /// What was played for this title before, and which of those that were found that is.
    last: Option<Stream>,
    used: Option<usize>,
    /// The places of those that are wanted, in their order.
    left: Vec<usize>,
    turn: usize,
    status_text: SharedString,
    origins_text: SharedString,
    last_quality_index: Option<usize>,
    last_addon_keys: Vec<String>,
    last_addon_selected: SharedString,
    last_filters_count: Option<usize>,
    name_cache: Option<(u32, u32, Rc<Paragraph>, f32)>,
    scroll: Scroll,
    focus: FocusHandle,
    /// Index into `found.sources` of the row below the mouse.
    pointed: Option<usize>,
    /// Index into `found.sources` of the one that is fetched from now on, and since when.
    saving: Option<(usize, Instant)>,
    saving_place: dial::Place,
    /// Where the mouse was seen last over the list, and when it came there.
    mouse: Option<(Point<Pixels>, Instant)>,
    /// Whether there is anybody to ask, or something that was downloaded.
    has_addons: bool,
    /// Index into `found.sources` of the one whose menu is open.
    asked: Option<usize>,
    /// The menu of the filters is open.
    is_filtering: bool,
    back: Entity<GlassButton>,
    /// Is not there where it stays for the page below as well.
    close: Option<Entity<GlassButton>>,
    again: Entity<GlassButton>,
    addons: Entity<GlassButton>,
    clear: Entity<GlassButton>,
    qualities: Entity<GlassTabs>,
    every: Entity<Select>,
    filters: Entity<GlassButton>,
    hearing: Option<Task<()>>,
    picking: Option<Task<()>>,
    turns: Turns,
    /// The step about one of them, which is there until it has gone, and whether it is wanted.
    info: Option<Entity<SourceInfo>>,
    is_told: bool,
}

impl EventEmitter<SourcesEvent> for Sources {}

/// The screen the window is on.
pub fn screen(window: &Window, cx: &gpui::App) -> Screen {
    let height = window.display(cx).map_or(1080.0, |display| f32::from(display.bounds().size.height));
    Screen { lines: (height * window.scale_factor()).round() as u16 }
}

/// The height of the picture as it is told, or that nobody told it.
fn quality(source: &Source) -> &'static str {
    match (source.lines, Quality::of(source)) {
        (None, _) => "–",
        (Some(1081..=1440), _) => "1440p",
        (_, quality) => quality.title(),
    }
}

/// Where the rows are, from the top of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Places {
    /// The first one is larger, and stands alone.
    has_best: bool,
    count: usize,
}

impl Places {
    /// The upper edge of a row, and its height.
    fn of(&self, index: usize) -> [f32; 2] {
        match (self.has_best, index) {
            (true, 0) => [CAPTION, BEST],
            (true, _) => [2.0 * CAPTION + BEST + 14.0 + (index - 1) as f32 * (ROW + ROW_GAP), ROW],
            (false, _) => [4.0 + index as f32 * (ROW + ROW_GAP), ROW],
        }
    }

    fn height(&self) -> f32 {
        self.count.checked_sub(1).map_or(0.0, |last| self.of(last).iter().sum::<f32>())
    }
}

/// Where Back or Close is.
pub fn corner() -> gpui::Div {
    div().absolute().top(px(16.0)).h(px(46.0)).flex().items_center()
}

/// What tells it apart from the others.
fn key(source: &Source) -> SharedString {
    let stream = &source.stream;
    let [url, hash] = [&stream.url, &stream.info_hash].map(|part| part.as_deref().unwrap_or_default());
    format!("{} {url} {hash} {:?}", source.addon, stream.file_idx).into()
}

impl Sources {
    pub fn new(
        wanted: Wanted,
        store: Entity<Store>,
        host: Entity<PresentationHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let medium = GlassButtonSize::Medium;
        let back = button(
            |cx| GlassButton::symbol(symbols::BACK, t("Back"), cx).size(medium),
            window,
            cx,
            |sources: &mut Self, _, cx| {
                if sources.is_told {
                    sources.is_told = false;
                    cx.notify();
                } else {
                    cx.emit(SourcesEvent::Back);
                }
            },
        );
        let close = button(
            |cx| GlassButton::symbol(Symbol::XMARK, t("Close"), cx).size(medium),
            window,
            cx,
            |_, _, cx| cx.emit(SourcesEvent::Close),
        );
        let again = button(
            |cx| GlassButton::title(t("Try Again"), cx),
            window,
            cx,
            |sources: &mut Self, window, cx| {
                sources.ask(window, cx);
            },
        );
        let addons = button(
            |cx| GlassButton::title(t("Add an Add-on"), cx).prominent(),
            window,
            cx,
            |_, _, cx| cx.emit(SourcesEvent::Addons),
        );
        let clear = button(
            |cx| GlassButton::title(t("Clear Filters"), cx),
            window,
            cx,
            |sources: &mut Self, _, cx| sources.clear_filters(cx),
        );
        let known = store.read(cx).choice(&wanted.title());
        // From the beginning, and until somebody chooses something else.
        let wants = known.is_none().then(|| store.read(cx).backend.memory().wants).filter(|wants| !wants.is_empty());
        let keeps_unwanted = store.read(cx).backend.with_memory(|memory| memory.keeps_unwanted);
        let choice = known.unwrap_or_else(|| Choice {
            order: Order::from_settings(&store.read(cx).backend.core.settings().source_sort),
            ..Choice::default()
        });
        let choice = Choice { keeps_unwanted, ..choice };
        let names = [t("All")].into_iter().chain(Quality::ALL.map(Quality::title));
        let index = choice.quality.map_or(0, |quality| 1 + quality as usize);
        let qualities = cx.new(|cx| GlassTabs::new(names, Some(index), cx));
        cx.subscribe(&qualities, |sources, _, ValueChanged(index): &ValueChanged<usize>, cx| {
            let quality = index.checked_sub(1).map(|index| Quality::ALL[index]);
            sources.choose(Choice { quality, ..sources.choice.clone() }, cx);
        })
        .detach();
        let every = cx.new(|cx| {
            let select =
                Select::new(host.clone(), t("Add-on"), [SelectOption::new(EVERY, t("All add-ons"))], window, cx);
            select.size(medium, cx).select(EVERY, cx)
        });
        cx.subscribe(&every, |sources, _, ValueChanged(addon): &ValueChanged<SharedString>, cx| {
            let addon = Some(addon.to_string()).filter(|addon| addon != EVERY);
            sources.choose(Choice { addon, ..sources.choice.clone() }, cx);
        })
        .detach();
        let filters =
            cx.new(|cx| GlassButton::title(t("Filters"), cx).with_symbol(Symbol::SLIDERS).size(medium).opens_menu());
        cx.subscribe_in(&filters, window, |sources, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                let (menu, button) = (source_filters::menu(&sources.choice, &sources.counts, cx), button.clone());
                sources.stop_picking();
                sources.is_filtering = true;
                sources.host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
            }
        })
        .detach();
        cx.subscribe_in(&host, window, |sources, _, result: &PresentationResult, window, cx| {
            if sources.is_filtering {
                return match result {
                    PresentationResult::Action(id) => sources.filter(id, cx),
                    PresentationResult::Cancelled => sources.is_filtering = false,
                };
            }
            let (Some(index), PresentationResult::Action(act)) = (sources.asked.take(), result) else { return };
            let Some(source) = sources.found.sources.get(index).cloned() else { return };
            match act.as_ref() {
                PLAY => cx.emit(SourcesEvent::Chosen(source)),
                SAVE => sources.save(index, cx),
                INFO => sources.tell(index, window, cx),
                _ => {}
            }
        })
        .detach();
        let last = store.read(cx).backend.last_stream(&wanted.video).filter(|_| !wanted.saves);
        let mut sources = Self {
            has_addons: false,
            last,
            used: None,
            asked: None,
            is_filtering: false,
            wanted,
            store,
            host,
            found: Found::default(),
            row_meta: Vec::new(),
            choice,
            wants,
            counts: Counts::default(),
            left: Vec::new(),
            turn: 0,
            status_text: SharedString::default(),
            origins_text: SharedString::default(),
            last_quality_index: Some(index),
            last_addon_keys: Vec::new(),
            last_addon_selected: SharedString::from(EVERY),
            last_filters_count: Some(0),
            name_cache: None,
            scroll: Scroll::default(),
            focus: cx.focus_handle(),
            pointed: None,
            saving: None,
            saving_place: Default::default(),
            mouse: None,
            back,
            close: Some(close),
            again,
            addons,
            clear,
            qualities,
            every,
            filters,
            hearing: None,
            picking: None,
            turns: Turns::default(),
            info: None,
            is_told: false,
        };
        sources.ask(window, cx);
        sources
    }

    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.found = Found::default();
        self.used = None;
        self.row_meta.clear();
        self.pointed = None;
        self.asked = None;
        self.sift(cx);
        let backend = &self.store.read(cx).backend;
        // Skip synchronous `downloaded()` disk stat when source add-ons are already present;
        // `find_sources` still sends any downloaded source immediately.
        let has_source_addons = backend.has_source_addons();
        self.has_addons = has_source_addons || (!self.wanted.saves && backend.downloaded(&self.wanted.video).is_some());
        if !self.has_addons {
            return;
        }
        let screen = screen(window, cx);
        let Wanted { kind, video, runtime, .. } = &self.wanted;
        let mut answers = self.store.read(cx).backend.find_sources(*kind, video, *runtime, screen);
        self.hearing = Some(cx.spawn(async move |sources, cx| {
            while let Some(mut found) = answers.next().await {
                // Nothing changes its place while somebody is about to press it.
                for _ in 0..15 {
                    if !sources.read_with(cx, |sources, cx| sources.is_aimed_at(cx)).unwrap_or(false) {
                        break;
                    }
                    cx.background_executor().timer(AIM / 4).await;
                    // Drain any newer snapshots queued while waiting so we only process the latest.
                    while let Ok(newer) = answers.try_recv() {
                        found = newer;
                    }
                }
                if sources.update(cx, |sources, cx| sources.hear(found, cx)).is_err() {
                    return;
                }
            }
        }));
        if self.wanted.picks {
            self.picking = Some(cx.spawn(async move |sources, cx| {
                cx.background_executor().timer(PATIENCE).await;
                sources.update(cx, |sources, cx| sources.pick(cx)).ok();
            }));
        }
        cx.notify();
    }

    /// An item of the menu of the filters was chosen.
    fn filter(&mut self, id: &str, cx: &mut Context<Self>) {
        if id == source_filters::CLEAR {
            self.clear_filters(cx);
        } else if let Some(delta) = source_filters::delta(id, &self.choice, &self.counts) {
            self.apply_filter(delta, cx);
        }
    }

    fn clear_filters(&mut self, cx: &mut Context<Self>) {
        let mut choice = self.choice.clone();
        choice.clear();
        self.choose(choice, cx);
    }

    pub(crate) fn apply_filter(&mut self, delta: FilterDelta, cx: &mut Context<Self>) {
        let mut choice = self.choice.clone();
        match delta {
            FilterDelta::Order(order) => choice.order = order,
            FilterDelta::Language(language) => choice.language = language,
            FilterDelta::Size(size) => choice.size = size,
            FilterDelta::Feature(feature) => {
                if choice.features.contains(&feature) {
                    choice.features.retain(|own| *own != feature);
                } else {
                    choice.features.push(feature);
                }
            }
            FilterDelta::Group(group) => choice.group = group,
        }
        self.choose(choice, cx);
    }

    /// Shows what is wanted from now on, from its beginning.
    pub fn choose(&mut self, choice: Choice, cx: &mut Context<Self>) {
        let title = self.wanted.title();
        self.store.update(cx, |store, _| store.set_choice(title, choice.clone()));
        self.choice = choice;
        self.wants = None;
        self.scroll = Scroll::default();
        self.stop_picking();
        self.sift(cx);
        cx.notify();
    }

    /// Finds out again what of all that was found is wanted, and tells the controls.
    fn sift(&mut self, cx: &mut Context<Self>) {
        if let Some(wants) = &self.wants {
            self.choice.want(wants, &self.found.sources);
        }
        self.left = self.choice.sift(&self.found.sources);
        if self.choice.order == Order::Best
            && let Some(at) = self.left.iter().position(|index| Some(*index) == self.used)
        {
            // Right below the best one, where it is found again among many.
            let to = usize::from(self.places().has_best);
            if at > to {
                self.left[to..=at].rotate_right(1);
            }
        }
        self.counts = self.choice.counts(&self.found.sources);
        self.turn = self.turns.of(self.left.iter().map(|&index| self.row_meta[index].key.clone()));
        self.status_text = self.compute_status();
        self.origins_text = self.compute_origins();
        let index = self.choice.quality.map_or(0, |quality| 1 + quality as usize);
        if self.last_quality_index != Some(index) {
            self.last_quality_index = Some(index);
            self.qualities.update(cx, |qualities, cx| {
                if qualities.chosen() != Some(index) {
                    qualities.choose(Some(index), cx);
                }
            });
        }
        let addon_changed = self.last_addon_keys.len() != self.counts.addons.len()
            || self.last_addon_keys.iter().zip(self.counts.addons.iter()).any(|(old, (new, _))| old != new);
        let addon = SharedString::from(self.choice.addon.clone().unwrap_or_else(|| EVERY.to_owned()));
        let selected_changed = self.last_addon_selected != addon;
        if addon_changed || selected_changed {
            let options = addon_changed.then(|| {
                self.last_addon_keys = self.counts.addons.iter().map(|(addon, _)| addon.clone()).collect();
                let addons =
                    self.counts.addons.iter().map(|(addon, _)| SelectOption::new(addon.clone(), addon.clone()));
                [SelectOption::new(EVERY, t("All add-ons"))].into_iter().chain(addons).collect::<Vec<_>>()
            });
            self.last_addon_selected = addon.clone();
            self.every.update(cx, |every, cx| {
                if let Some(options) = options {
                    every.set_options(options, cx);
                }
                if every.selected() != Some(&addon) {
                    every.set_selected(Some(addon), cx);
                }
            });
        }
        let count = self.choice.filters();
        if self.last_filters_count != Some(count) {
            self.last_filters_count = Some(count);
            let title = match count {
                0 => t("Filters").to_owned(),
                count => say!("Filters  {count}"; count = count),
            };
            self.filters.update(cx, |filters, cx| filters.set_title(title, cx));
        }
        if self.is_filtering {
            let menu = source_filters::menu(&self.choice, &self.counts, cx);
            self.host.update(cx, |host, cx| host.update_menu(menu, cx));
        }
    }

    /// Its ring turns from now on, until whoever hears of it takes that along.
    fn save(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(source) = self.found.sources.get(index).filter(|_| self.saving.is_none()) else { return };
        cx.emit(SourcesEvent::Save(source.clone()));
        self.saving = Some((index, cx.background_executor().now()));
        cx.notify();
    }

    pub fn stop_saving(&mut self, cx: &mut Context<Self>) {
        self.saving = None;
        cx.notify();
    }

    /// Where the ring was seen last.
    pub fn saving_place(&self) -> Option<uiui::geometry::Point> {
        self.saving_place.get()
    }

    fn places(&self) -> Places {
        let has_best = self.choice.order == Order::Best
            && self.left.first().is_some_and(|&first| self.found.sources[first].is_safe());
        Places { has_best, count: self.left.len() }
    }

    /// For a sheet that has a button to close it already.
    pub fn without_close(mut self) -> Self {
        self.close = None;
        self
    }

    /// Goes on to all that is known about one of them.
    fn tell(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.found.sources.get(index) else { return };
        let place = Place { at: index + 1, of: self.found.sources.len() };
        let (short, parts) = (source.in_short(), source.provenance(Some(place), self.used == Some(index)));
        self.stop_picking();
        let info = cx.new(|cx| SourceInfo::new(short, parts, window, cx));
        cx.subscribe(&info, |sources, _, _: &Back, cx| {
            sources.is_told = false;
            cx.notify();
        })
        .detach();
        (self.info, self.is_told) = (Some(info), true);
        cx.notify();
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(info) = self.info.clone().filter(|_| self.is_told) {
            return info.update(cx, |info, cx| info.key(event, window, cx));
        }
        let is_plain = !event.keystroke.modifiers.modified();
        if is_plain && steer(&mut self.scroll, &event.keystroke.key, &self.focus, window, cx) {
            self.stop_picking();
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// The user looks for one themselves.
    fn stop_picking(&mut self) {
        self.wanted.picks = false;
        self.picking = None;
    }

    fn pick(&mut self, cx: &mut Context<Self>) {
        // Better one that is not quite as wanted than none.
        let keeps = self.store.read(cx).backend.with_memory(|memory| memory.keeps_release);
        let before = self.used.filter(|index| keeps && self.left.contains(index));
        let wanted = before.iter().chain(&self.left).map(|&index| &self.found.sources[index]);
        let best = wanted.chain(&self.found.sources).find(|source| source.is_safe());
        if let Some(best) = best.filter(|_| self.wanted.picks) {
            cx.emit(SourcesEvent::Chosen(best.clone()));
            self.stop_picking();
            cx.notify();
        }
    }

    fn is_aimed_at(&self, cx: &App) -> bool {
        let now = cx.background_executor().now();
        let moved = self.mouse.is_some_and(|(_, since)| now.saturating_duration_since(since) < AIM);
        moved && self.pointed.is_some()
    }

    /// What can be done with a source.
    fn ask_about(&mut self, source_index: usize, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (is_torrent, has_file) = {
            let Some(source) = self.found.sources.get(source_index) else { return };
            (source.is_torrent(), source.file.is_some())
        };
        self.stop_picking();
        let save = MenuItem::new(SAVE, t("Download")).symbol(symbols::TRAY);
        let save = if is_torrent { save.subtitle(t("Not for torrents")).disabled() } else { save };
        let play = MenuItem::new(PLAY, t("Play")).symbol(symbols::PLAY);
        let info = MenuItem::new(INFO, t("Source Info")).symbol(symbols::INFO);
        let items = if has_file { vec![play, info] } else { vec![play, save, info] };
        self.asked = Some(source_index);
        self.host.update(cx, |host, cx| host.present_menu(Menu::new().section(items), at, window, cx));
    }

    fn row_of_key(&self, key: &SharedString) -> Option<usize> {
        self.left.iter().position(|&index| self.row_meta[index].key == *key)
    }

    fn source_index_of_key(&self, key: &SharedString) -> Option<usize> {
        self.row_meta.iter().position(|meta| meta.key == *key)
    }

    fn hear(&mut self, found: Found, cx: &mut Context<Self>) {
        // Better ones arrive above. Who has scrolled goes on seeing the same rows, and who has not sees the best.
        let pointed_key = self.pointed.and_then(|index| self.row_meta.get(index).map(|meta| meta.key.clone()));
        let asked_key = self.asked.and_then(|index| self.row_meta.get(index).map(|meta| meta.key.clone()));
        let kept_key = pointed_key.clone().or_else(|| {
            let places = self.places();
            let first = (0..places.count).find(|&row| f64::from(places.of(row)[0]) >= self.scroll.target())?;
            Some(self.row_meta[self.left[first]].key.clone())
        });
        let kept_key = kept_key.filter(|_| self.scroll.target() > 0.0);
        let before = kept_key.as_ref().and_then(|key| Some(self.places().of(self.row_of_key(key)?)[0]));
        self.found = found;
        if self.wanted.saves {
            self.found.sources.retain(|source| !source.is_torrent() && source.file.is_none());
        }
        self.used = self.last.as_ref().and_then(|last| used(&self.found.sources, last));
        self.row_meta = self.found.sources.iter().map(RowMeta::of).collect();
        self.pointed = pointed_key.as_ref().and_then(|key| self.source_index_of_key(key));
        self.asked = asked_key.as_ref().and_then(|key| self.source_index_of_key(key));
        self.sift(cx);
        let after = kept_key.as_ref().and_then(|key| Some(self.places().of(self.row_of_key(key)?)[0]));
        if let (Some(before), Some(after)) = (before, after)
            && after > before
        {
            self.scroll.set_limit(f64::MAX);
            self.scroll.jump(self.scroll.target() + f64::from(after - before));
        }
        if self.found.is_done {
            self.hearing = None;
            self.pick(cx);
        }
        cx.notify();
    }

    /// What goes on, in a few words.
    fn compute_status(&self) -> SharedString {
        let Found { sources, waiting, is_done, .. } = &self.found;
        if self.wanted.picks && !sources.is_empty() {
            return t("The best source plays in a moment").into();
        }
        let mut words = vec![match (self.left.len(), sources.len()) {
            (_, 0) => return "".into(),
            (left, all) if left == all => many!(all; "1 source", "{} sources"),
            (left, all) => say!("{left} of {all} sources"; left = left, all = all),
        }];
        match waiting.len() {
            _ if *is_done => {}
            0 => {}
            1 => words.push(say!("Waiting for {}", waiting[0])),
            many => words.push(say!("Waiting for {many} add-ons"; many = many)),
        }
        if self.wanted.saves {
            words.insert(0, t("Choose what to download").to_owned());
        }
        words::joined(&words, "  ·  ").into()
    }

    /// Who found how many, and why there are not more.
    fn compute_origins(&self) -> SharedString {
        let Found { hidden, failed, .. } = &self.found;
        let mut words: Vec<_> =
            self.counts.addons.iter().take(4).map(|(addon, count)| format!("{addon} {count}")).collect();
        match failed.len() {
            0 => {}
            1 => words.push(say!("{} did not answer", failed[0])),
            many => words.push(say!("{many} add-ons did not answer"; many = many)),
        }
        if *hidden > 0 {
            words.push(say!("{hidden} hidden by your settings"; hidden = hidden));
        }
        words::joined(&words, "  ·  ").into()
    }

    /// What there is to say when there is nothing to choose from.
    fn nothing(&self) -> Option<Empty> {
        if !self.has_addons {
            let words = t("Sources come from add-ons, and none is installed yet.");
            let nothing = Empty::new(&empty::PUZZLE, t("No add-ons yet")).line(words);
            return Some(nothing.button(Some(self.addons.clone())));
        }
        let Found { sources, is_done, hidden, failed, asked, .. } = &self.found;
        if !is_done || !sources.is_empty() {
            return None;
        }
        if failed.len() == *asked && *asked > 0 && *hidden == 0 {
            let nothing = Empty::new(&empty::SIGNAL, t("No answer")).line(t("Your add-ons did not answer."));
            return Some(nothing.button(Some(self.again.clone())));
        }
        let words = if *hidden > 0 {
            say!("All {hidden} sources are hidden by your settings."; hidden = hidden)
        } else if *asked == 0 {
            t("None of your add-ons knows this title.").to_owned()
        } else if self.wanted.saves {
            t("Your add-ons have nothing for this that can be downloaded.").to_owned()
        } else {
            t("Your add-ons have no source for this.").to_owned()
        };
        let nothing = Empty::new(&empty::SOURCES, t("No sources")).line(words);
        Some(nothing.button(Some(self.again.clone())))
    }

    fn row(
        &self,
        index: usize,
        id: SharedString,
        is_best: bool,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let source_index = self.left[index];
        let source = &self.found.sources[source_index];
        let meta = &self.row_meta[source_index];
        let tint = cx.global::<Theme>().tint;
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let label = color(DynamicColor::LABEL, window, cx);
        let is_used = self.used == Some(source_index);
        let (accent, focus_ring) = (color(tint, window, cx), crate::design::focus(window, cx));
        let warning = [
            (source.is_other_episode, t("May be another episode")),
            (source.is_other_title, t("May be another title")),
            (source.is_filmed, t("Filmed in a cinema")),
            (source.is_too_large, t("Larger than your free disk space")),
        ];
        let warning = warning.into_iter().find(|(is_so, _)| *is_so).map(|(_, words)| words);
        let mark_ground =
            color(if is_best { tint.with_alpha(0.16) } else { DynamicColor::TERTIARY_SYSTEM_FILL }, window, cx);
        let marks: Vec<_> = meta
            .marks
            .iter()
            .map(|feature| {
                div()
                    .flex_none()
                    .h(px(20.0))
                    .px(px(7.0))
                    .rounded(px(6.0))
                    .bg(mark_ground)
                    .flex()
                    .items_center()
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(*feature)
            })
            .collect();
        let title = if marks.is_empty() {
            div()
                .w_full()
                .truncate()
                .text_size(px(14.0))
                .line_height(px(20.0))
                .font_weight(FontWeight::MEDIUM)
                .child(meta.name.clone())
        } else {
            div().flex().gap(px(5.0)).overflow_hidden().children(marks)
        };
        let small = || {
            div().text_size(px(TextStyle::FOOTNOTE.size as f32)).line_height(px(TextStyle::FOOTNOTE.line_height as f32))
        };
        let flags = (!meta.flags.is_empty()).then(|| {
            let flags = meta.flags.iter().filter_map(|code| flag(code, window, cx));
            div().flex_none().flex().items_center().gap(px(4.0)).children(flags).children(meta.more.clone())
        });
        let seeders = meta.seeders.clone().map(|count| {
            let person = symbols::PERSON.icon(10.0, DynamicColor::SECONDARY_LABEL);
            div().flex().items_center().gap(px(3.0)).child(person).child(count)
        });
        let reasons = is_best.then(|| source.reasons.join("  ·  ")).filter(|reasons| !reasons.is_empty());
        let way = match &source.file {
            Some(_) => t("Saved"),
            None if source.is_torrent() => t("Torrent"),
            None => t("Stream"),
        };
        let saves = self.wanted.saves;
        // How much of the ring is seen in place of the size.
        let begun = self.saving.filter(|(index, _)| *index == source_index).map(|(_, since)| {
            let time = cx.background_executor().now().saturating_duration_since(since).as_secs_f32();
            (time / 0.18).min(1.0)
        });
        let ring = begun.map(|seen| {
            let ring = div().relative().child(dial::dial(id.clone(), Stand::Waits, dial::SIDE, window, cx));
            let ring = ring.child(dial::tells(self.saving_place.clone())).opacity(seen);
            div().absolute().inset_0().flex().items_center().justify_end().child(ring)
        });
        let hover =
            color(if is_best { tint.with_alpha(0.08) } else { DynamicColor::QUATERNARY_SYSTEM_FILL }, window, cx);
        let press =
            color(if is_best { tint.with_alpha(0.18) } else { DynamicColor::SECONDARY_SYSTEM_FILL }, window, cx);
        // It has its place also while nobody sees it, so that nothing moves away from the mouse.
        let about = {
            let own = SharedString::from(format!("{id} info"));
            let (focus, place) = spot(&own, window, cx);
            let is_seen = self.pointed == Some(source_index) || (focus.is_focused(window) && window.is_focus_visible());
            let ground = color(DynamicColor::SYSTEM_FILL, window, cx);
            let held = ground.opacity(1.8);
            div()
                .id(own)
                .role(Role::Button)
                .aria_label(t("Source Info"))
                .track_focus(&focus)
                .child(place)
                .flex_none()
                .size(px(30.0))
                .rounded(px(9.0))
                .flex()
                .items_center()
                .justify_center()
                .opacity(if is_seen { 1.0 } else { 0.0 })
                .hover(move |style| style.bg(ground))
                .active(move |style| style.bg(held))
                .focus_visible(move |style| style.border_2().border_color(focus_ring))
                .child(symbols::INFO.icon(17.0, DynamicColor::SECONDARY_LABEL))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |sources, _, window, cx| {
                    cx.stop_propagation();
                    sources.tell(source_index, window, cx);
                }))
        };
        let (focus, place) = spot(&id, window, cx);
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(if is_used { format!("{}, {}", meta.aria, t("Last used")).into() } else { meta.aria.clone() })
            .track_focus(&focus)
            .relative()
            .w(px(room))
            .h(px(if is_best { BEST } else { ROW }))
            .rounded(px(16.0))
            .focus_visible(move |style| style.border_2().border_color(focus_ring))
            .child(place)
            .when(is_best, |view| view.child(plate(tint.with_alpha(0.12), 16.0)))
            .child(
                div()
                    .id("face")
                    .size_full()
                    .px(px(LINE_INSET))
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .rounded(px(16.0))
                    .hover(move |style| style.bg(hover))
                    .active(move |style| style.bg(press))
                    .child(
                        div()
                            .flex_none()
                            .w(px(60.0))
                            .text_size(px(HEADLINE.size as f32))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_best { accent } else { label })
                            .child(quality(source)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(title)
                            .child(
                                small()
                                    .flex()
                                    .gap(px(7.0))
                                    .text_color(secondary)
                                    .when(is_used, |view| {
                                        let mark = div()
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(accent)
                                            .child(symbols::BEFORE.icon(9.5, tint))
                                            .child(t("Last used"));
                                        view.child(mark)
                                    })
                                    .children(warning.map(|words| {
                                        div()
                                            .flex_none()
                                            .text_color(color(DynamicColor::ORANGE, window, cx))
                                            .child(words)
                                    }))
                                    .items_center()
                                    .children(flags)
                                    .child(div().min_w_0().truncate().child(meta.about.clone())),
                            )
                            .children(reasons.map(|reasons| {
                                small().truncate().font_weight(FontWeight::MEDIUM).text_color(accent).child(reasons)
                            })),
                    )
                    .child(about)
                    .child(
                        div()
                            .flex_none()
                            .relative()
                            .w(px(100.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_end()
                                    .gap(px(4.0))
                                    .opacity(1.0 - begun.unwrap_or(0.0))
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .line_height(px(20.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(meta.size.clone()),
                                    )
                                    .child(
                                        small().flex().gap(px(8.0)).text_color(secondary).children(seeders).child(way),
                                    ),
                            )
                            .children(ring),
                    ),
            )
            .on_hover(cx.listener(move |sources, hovered, _, cx| {
                let changed = if *hovered {
                    sources.pointed.replace(source_index) != Some(source_index)
                } else if sources.pointed == Some(source_index) {
                    sources.pointed = None;
                    true
                } else {
                    false
                };
                if changed {
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |sources, _, _, cx| {
                sources.stop_picking();
                if saves {
                    sources.save(source_index, cx);
                } else if let Some(source) = sources.found.sources.get(source_index).cloned() {
                    cx.emit(SourcesEvent::Chosen(source));
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |sources, event: &gpui::MouseDownEvent, window, cx| {
                    sources.ask_about(source_index, event.position, window, cx);
                }),
            )
    }

    /// What is chosen in the filters, each to be taken back with a click.
    fn chosen(&self, window: &mut Window, cx: &mut Context<Self>) -> Flow {
        let choice = &self.choice;
        let mut all: Vec<(SharedString, FilterDelta)> = Vec::new();
        if let Some(code) = choice.language {
            all.push((language(code).into(), FilterDelta::Language(None)));
        }
        if let Some(size) = choice.size {
            all.push((t(size.title).into(), FilterDelta::Size(None)));
        }
        for feature in &choice.features {
            all.push(((*feature).into(), FilterDelta::Feature(feature)));
        }
        if let Some(group) = &choice.group {
            all.push((group.clone().into(), FilterDelta::Group(None)));
        }
        let chips: Vec<_> = all
            .into_iter()
            .map(|(name, delta)| {
                let chip = chip(format!("chosen {name}"), name.clone(), None, false, window, cx)
                    .child(Symbol::XMARK.icon(8.0, DynamicColor::SECONDARY_LABEL))
                    .on_click(cx.listener(move |sources, _, _, cx| sources.apply_filter(delta.clone(), cx)));
                (name, chip)
            })
            .collect();
        flow("chosen").flex_row().gap(px(7.0)).keeps_size().items(chips)
    }
}

impl Scrolls for Sources {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

impl Focusable for Sources {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// While nobody has answered yet.
pub fn waiting(ink: gpui::Hsla) -> gpui::Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(16.0))
        .text_color(ink)
        .child(SMALL.element(ink))
        .child(t("Asking your add-ons"))
}

impl Render for Sources {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = sheet_width(window);
        let height = sheet_height(window);
        let room = width - 2.0 * SHEET_INSET + 2.0 * LINE_INSET;
        let has_any = !self.found.sources.is_empty();
        let list_top =
            HEADER + CHOSEN * glide("chosen", f64::from(u8::from(self.choice.filters() > 0)), window, cx) as f32;
        let visible = height - list_top - FOOTER;
        let places = self.places();
        self.scroll.set_limit(f64::from(places.height() + 12.0 - visible).max(0.0));
        if self.scroll.advance(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let offset = self.scroll.offset(window.scale_factor());
        let left = px(SHEET_INSET - LINE_INSET);
        let mut seen: Vec<(ElementId, gpui::AnyElement)> = Vec::new();
        let push_row = |index: usize,
                        seen: &mut Vec<(ElementId, gpui::AnyElement)>,
                        window: &mut Window,
                        cx: &mut Context<Self>| {
            let [top, own] = places.of(index);
            if top + own < offset || top > offset + visible {
                return;
            }
            let is_best = places.has_best && index == 0;
            let id = self.row_meta[self.left[index]].key.clone();
            let row = self.row(index, id.clone(), is_best, room, window, cx);
            // The best one looks like no other, so it comes as something new.
            let id = if is_best { ElementId::from((ElementId::from(id), "best")) } else { id.into() };
            seen.push((id, div().absolute().left(left).top(px(top - offset)).child(row).into_any_element()));
        };
        if places.has_best && places.count > 0 {
            push_row(0, &mut seen, window, cx);
            if places.count > 1 {
                let row1_top = places.of(1)[0];
                let start = (((offset - row1_top) / (ROW + ROW_GAP)).floor().max(0.0) as usize) + 1;
                for index in start..places.count {
                    if places.of(index)[0] > offset + visible {
                        break;
                    }
                    push_row(index, &mut seen, window, cx);
                }
            }
        } else {
            let start = ((offset - 4.0) / (ROW + ROW_GAP)).floor().max(0.0) as usize;
            for index in start..places.count {
                if places.of(index)[0] > offset + visible {
                    break;
                }
                push_row(index, &mut seen, window, cx);
            }
        }
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        if places.has_best {
            let rest = (places.count > 1).then_some((t("Other sources"), places.of(1)[0] - CAPTION));
            for (words, top) in [(t("Best match"), 0.0)].into_iter().chain(rest) {
                let caption = div()
                    .absolute()
                    .left(px(SHEET_INSET))
                    .top(px(top - offset))
                    .h(px(CAPTION - 8.0))
                    .flex()
                    .items_center()
                    .text_size(px(TextStyle::FOOTNOTE.size as f32))
                    .line_height(px(TextStyle::FOOTNOTE.line_height as f32))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(secondary)
                    .child(words);
                seen.push((words.into(), caption.into_any_element()));
            }
        }
        let nothing = self.nothing();
        let waits = nothing.is_none() && !has_any;
        let empty = has_any && self.left.is_empty();
        let name_width = width - 150.0;
        let (name_w_bits, scale_bits) = (name_width.to_bits(), crate::design::lettering(window));
        if self.name_cache.as_ref().is_none_or(|(w, s, _, _)| *w != name_w_bits || *s != scale_bits) {
            let p = Rc::new(paragraph(&self.wanted.name, TITLE, name_width.into(), 1, window));
            let h = p.line_count() as f32 * TITLE.line_height as f32;
            self.name_cache = Some((name_w_bits, scale_bits, p, h));
        }
        let (_, _, name_p, name_h) = self.name_cache.as_ref().expect("populated above");
        let name = paint_words(Rc::clone(name_p), *name_h, DynamicColor::LABEL);
        // The name of a file is long and rarely wanted, so there is only ever that of one.
        let file = self.pointed.and_then(|index| self.row_meta.get(index)).map(|meta| meta.name.clone());
        let line = color(DynamicColor::SEPARATOR, window, cx);
        let small = || {
            div().text_size(px(TextStyle::FOOTNOTE.size as f32)).line_height(px(TextStyle::FOOTNOTE.line_height as f32))
        };
        let whole = |id: &'static str| flow(id).absolute().inset_0().keeps_size();
        if empty {
            let sorry = Empty::new(&empty::FILTER, t("No matches")).line(t("No source is like that."));
            let sorry = sorry.button(Some(self.clear.clone())).within(visible, window, cx);
            seen.push(("empty".into(), div().absolute().inset_0().child(sorry).into_any_element()));
        }
        let turn = (self.turn, places.has_best, empty);
        let rows = whole("rows").turns_with(turn).items(seen);
        // What the sheet is, apart from its name: it waits, there are some, or there is something to say.
        let phase = if let Some(nothing) = &nothing {
            nothing.key()
        } else if waits {
            "waits".into()
        } else {
            "list".into()
        };
        // The step about one source comes from the side this one came from.
        let told = glide("info", f64::from(u8::from(self.is_told)), window, cx) as f32;
        if told <= 0.0 && !self.is_told {
            self.info = None;
        }
        let is_still = cx.reduce_motion();
        let info = self.info.clone().map(|info| {
            let left = if is_still { 0.0 } else { width * (1.0 - told) };
            let seen = if is_still { told.clamp(0.0, 1.0) } else { 1.0 };
            div().absolute().top_0().left(px(left)).w(px(width)).h_full().opacity(seen).child(info)
        });
        let aside = if is_still { 0.0 } else { -0.3 * width * told };
        let list = div()
            .absolute()
            .top_0()
            .left(px(aside))
            .w(px(width))
            .h_full()
            .child(
                whole("phase").item(
                    phase,
                    div()
                        .size_full()
                        .relative()
                        .when(has_any, |view| {
                            let every =
                                (self.counts.addons.len() > 1).then(|| ("every", reach(&self.every, window, cx)));
                            view.child(
                                div()
                                    .absolute()
                                    .top(px(84.0))
                                    .left(px(SHEET_INSET))
                                    .right(px(SHEET_INSET))
                                    .h(px(36.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(reach(&self.qualities, window, cx))
                                    .child(
                                        flow("choices")
                                            .flex_row()
                                            .gap(px(10.0))
                                            .hugs(1.0)
                                            .items(every)
                                            .item("filters", reach(&self.filters, window, cx)),
                                    ),
                            )
                        })
                        .when(has_any, |view| {
                            let chosen = self.chosen(window, cx);
                            view.child(
                                chosen
                                    .absolute()
                                    .top(px(HEADER - 8.0))
                                    .left(px(SHEET_INSET))
                                    .right(px(SHEET_INSET))
                                    .h(px(quiet::HEIGHT)),
                            )
                        })
                        .child(
                            div()
                                .id("sources")
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(px(list_top))
                                .h(px(visible))
                                .overflow_hidden()
                                .on_mouse_move(cx.listener(|sources, event: &gpui::MouseMoveEvent, _, cx| {
                                    // Windows also tells of a mouse that rests, when something else moves below it.
                                    if sources.mouse.is_none_or(|(at, _)| at != event.position) {
                                        sources.mouse = Some((event.position, cx.background_executor().now()));
                                    }
                                }))
                                .on_scroll(cx.listener(|sources, event: &gpui::ScrollEvent, _, cx| {
                                    let ([_, down], exact) = ways(&event.delta);
                                    if sources.scroll.wheel(down, exact, cx.background_executor().now()) {
                                        sources.stop_picking();
                                        cx.notify();
                                    }
                                }))
                                .child(rows),
                        )
                        .when(has_any, |view| {
                            view.child(
                                small()
                                    .absolute()
                                    .bottom_0()
                                    .left_0()
                                    .right_0()
                                    .h(px(FOOTER))
                                    .px(px(SHEET_INSET))
                                    .border_t_1()
                                    .border_color(line)
                                    .flex()
                                    .items_center()
                                    .text_color(secondary)
                                    .child({
                                        let words = file.unwrap_or_else(|| self.origins_text.clone());
                                        let line = div()
                                            .h_full()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .child(div().min_w_0().truncate().child(words.clone()));
                                        flow("foot").size_full().keeps_size().item(words, line)
                                    }),
                            )
                        })
                        .when(waits, |view| view.child(waiting(secondary)))
                        .children(nothing.map(|nothing| {
                            let nothing = nothing.within(height - 2.0 * HEADER, window, cx);
                            div().absolute().inset_0().top(px(HEADER)).pb(px(HEADER)).child(nothing)
                        })),
                ),
            )
            .child(
                div()
                    .absolute()
                    .top(px(16.0))
                    .left(px(BESIDE))
                    .right(px(BESIDE))
                    .h(px(46.0))
                    .flex()
                    .items_center()
                    .child(div().flex_1().min_w_0().flex().flex_col().child(name).child(
                        small().truncate().text_color(secondary).child(morph(
                            "status",
                            if has_any { self.status_text.clone() } else { t("Sources").into() },
                        )),
                    )),
            )
            .child(scroll_bar(&mut self.scroll, [list_top, FOOTER + 8.0], window, cx));
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .bg(color(DynamicColor::ELEVATED_SYSTEM_BACKGROUND, window, cx))
            // Nothing of it is seen, and the keys go to the step above it.
            .children((told < 1.0).then_some(list))
            .children(info)
            // They stay where they are from one step to the next.
            .child(corner().left(px(16.0)).child(reach(&self.back, window, cx)))
            .children(self.close.as_ref().map(|close| corner().right(px(16.0)).child(reach(close, window, cx))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_follow_each_other_without_a_gap_or_an_overlap() {
        for has_best in [true, false] {
            let places = Places { has_best, count: 40 };
            for index in 1..40 {
                let [before, height] = places.of(index - 1);
                let way = places.of(index)[0] - before - height;
                let expected = if has_best && index == 1 { CAPTION + 14.0 } else { ROW_GAP };
                assert_eq!(way, expected, "{has_best} {index}");
            }
        }
        assert_eq!(Places { has_best: false, count: 0 }.height(), 0.0);
    }
}
