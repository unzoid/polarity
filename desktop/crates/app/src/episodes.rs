//! The episodes of a show: the ways a season can look, and all of one on a sheet over the film.

use crate::card::{Face, Small, card, pixels};
use crate::design::{
    self, CARD_RADIUS, COLUMNS, HEADLINE, SHEET_INSET, SMALL_GAP, Stills, button, color, day, glide, heading,
    paragraph, sheet_height, sheet_width,
};
use crate::detail::SIDEWAYS;
use crate::dial::{self, Stand};
use crate::downloads;
use crate::reading::paint_words;
use crate::scroll::{Scroll, Scrolls, scroll_bar, ways};
use crate::steer::{reach, spot, steer};
use crate::store::{Shown, Store};
use crate::symbols;
use gpui::{
    App, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, Role,
    SharedString, Stateful, Window, canvas, div, prelude::*, px,
};
use polarity_backend::calendar;
use polarity_backend::fillers::{Extra, Extras};
use polarity_backend::library::Progress;
use polarity_backend::many;
use polarity_backend::memory::Look;
use polarity_backend::pictures::Fit;
use polarity_backend::say;
use polarity_backend::title::{Meta, Title, Video};
use polarity_backend::words::t;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;
use uiui::animation::{Animated, ease};
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::{flow, travels};
use uiui::geometry::{Rect, Size, point, rect, size};
use uiui::layer::{Contents, Layer};
use uiui::letters::morph;
use uiui::text::{Paragraph, TextStyle};
use uiui::{
    GlassButton, GlassButtonSize, MenuItem, PresentationHost, Select, SelectOption, Symbol, Theme, ValueChanged,
};

const HEADER: f32 = 76.0;
/// The picture of an episode in a list, and what is around it.
const STILL: [f32; 2] = [168.0, 95.0];
const STILL_RADIUS: f64 = 12.0;
const LINE_INSET: f32 = 10.0;
/// The ring at the end of a line, with what is before it.
const DIAL: f32 = dial::BUTTON + 18.0;
const NUMBER: [f32; 2] = [62.0, 46.0];
const NUMBER_GAP: f32 = 8.0;
const NAME: TextStyle = TextStyle::new(15.0, 20.0).weight(FontWeight::SEMIBOLD);
const ABOUT: TextStyle = TextStyle::new(13.0, 18.0);

/// The looks a season can have, as the menu shows them.
// In every language.
pub const LOOKS: [(Look, &str, &str, Symbol); 4] = [
    (Look::List, "look list", "List", symbols::EPISODES),
    (Look::Cards, "look cards", "Cards", symbols::GRID),
    (Look::Row, "look row", "Row", symbols::ROW),
    (Look::Numbers, "look numbers", "Numbers", symbols::NUMBERS),
];

pub fn looks(chosen: Look) -> Vec<MenuItem> {
    LOOKS
        .iter()
        .map(|(look, id, name, symbol)| MenuItem::new(*id, t(name)).symbol(*symbol).checked(*look == chosen))
        .collect()
}

pub fn symbol_of(chosen: Look) -> Symbol {
    LOOKS.iter().find(|(look, ..)| *look == chosen).map_or(symbols::EPISODES, |(.., symbol)| *symbol)
}

/// Where the episodes of a season are, from the upper left corner of the first one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub look: Look,
    pub extent: Size,
    pub columns: usize,
    gap: f32,
}

impl Layout {
    pub fn new(look: Look, room: f32) -> Self {
        let of = |columns: usize, gap: f32, height: Option<f32>| {
            let width = ((room - (columns - 1) as f32 * gap) / columns as f32).floor();
            let height = height.unwrap_or((width * 9.0 / 16.0).round());
            Self { look, extent: size(width.into(), height.into()), columns, gap }
        };
        match look {
            // The plate of a line reaches beyond the edges of the text above, so that pictures line up with it.
            Look::List => Self {
                extent: size((room + 2.0 * LINE_INSET).into(), (STILL[1] + 2.0 * LINE_INSET).into()),
                ..of(1, 2.0, None)
            },
            Look::Cards => of(COLUMNS, SMALL_GAP, None),
            Look::Row => Self { columns: usize::MAX, ..of(COLUMNS, SMALL_GAP, None) },
            Look::Numbers => of(((room + NUMBER_GAP) / (NUMBER[0] + NUMBER_GAP)) as usize, NUMBER_GAP, Some(NUMBER[1])),
        }
    }

    pub fn step(&self) -> [f32; 2] {
        [self.extent.width as f32 + self.gap, self.extent.height as f32 + self.gap]
    }

    pub fn gap(&self) -> f32 {
        self.gap
    }

    pub fn place(&self, index: usize) -> [f32; 2] {
        let [right, down] = self.step();
        let left = if self.look == Look::List { -LINE_INSET } else { 0.0 };
        [left + (index % self.columns) as f32 * right, (index / self.columns) as f32 * down]
    }

    pub fn height(&self, count: usize) -> f32 {
        (count.div_ceil(self.columns) as f32 * self.step()[1] - self.gap).max(0.0)
    }
}

/// Where the picture of an episode is in a look, from the left of the sheet and the top of the first episode, and
/// how round it is. A number has one of the same shape in its middle, which is only seen on the way to it.
fn picture(layout: &Layout, index: usize, along: f32) -> ([f32; 4], f32) {
    let [x, y] = layout.place(index);
    let [wide, high] = [layout.extent.width as f32, layout.extent.height as f32];
    match layout.look {
        Look::List => ([SHEET_INSET + x + LINE_INSET, y + LINE_INSET, STILL[0], STILL[1]], STILL_RADIUS as f32),
        Look::Cards => ([SHEET_INSET + x, y, wide, high], CARD_RADIUS as f32),
        Look::Row => ([SHEET_INSET + x - along, y, wide, high], CARD_RADIUS as f32),
        Look::Numbers => {
            let shown = (wide * 9.0 / 16.0).min(high);
            ([SHEET_INSET + x, y + (high - shown) / 2.0, wide, shown], STILL_RADIUS as f32)
        }
    }
}

/// Where a change of look began: in a look, scrolled so far along if it is a row, or halfway in another change.
enum Was {
    Look(Layout, f32),
    Between(Box<Change>),
}

/// One look of a season becoming another. The picture of each episode goes from its place and size in the one to
/// those in the other.
pub struct Change {
    from: Was,
    to: (Layout, f32),
    part: Animated,
    last: Option<Instant>,
}

impl Change {
    fn new(from: Was, to: (Layout, f32)) -> Self {
        Self { from, to, part: Animated { target: 1.0, ..Animated::at(0.0) }, last: None }
    }

    /// The same on its way back to where it began, which is `to` by now. It keeps its speed.
    fn turned(self, to: (Layout, f32)) -> Self {
        let part = Animated { value: 1.0 - self.part.value, velocity: -self.part.velocity, target: 1.0 };
        Self { from: Was::Look(self.to.0, self.to.1), to, part, last: self.last }
    }

    /// Where the picture of an episode is now, and how round it is.
    fn now(&self, index: usize) -> ([f32; 4], f32) {
        let [(from, round), (to, other)] = self.places(index);
        let part = self.part();
        let mix = |from: f32, to: f32| from + (to - from) * part;
        (std::array::from_fn(|side| mix(from[side], to[side])), mix(round, other))
    }

    /// Where its picture is at both ends of the way, and how round.
    pub fn places(&self, index: usize) -> [([f32; 4], f32); 2] {
        let from = match &self.from {
            Was::Look(layout, along) => picture(layout, index, *along),
            Was::Between(was) => was.now(index),
        };
        [from, picture(&self.to.0, index, self.to.1)]
    }

    /// The looks at both ends. Halfway in another change, it begins in the one that is seen more.
    pub fn looks(&self) -> [Look; 2] {
        let from = match &self.from {
            Was::Look(layout, _) => layout.look,
            Was::Between(was) => was.looks()[usize::from(was.part() >= 0.5)],
        };
        [from, self.to.0.look]
    }

    /// The layout it comes from, unless it began halfway in another change.
    pub fn before(&self) -> Option<&Layout> {
        match &self.from {
            Was::Look(layout, _) => Some(layout),
            Was::Between(_) => None,
        }
    }

    pub fn part(&self) -> f32 {
        self.part.value as f32
    }

    /// How much is seen of what only the look it comes from has, and of what only the one it goes to has.
    pub fn seen(&self) -> [f32; 2] {
        let part = self.part();
        [(1.0 - part / 0.5).clamp(0.0, 1.0), ((part - 0.5) / 0.5).clamp(0.0, 1.0)]
    }

    fn advance(&mut self, window: &mut Window, cx: &App) -> bool {
        let now = cx.background_executor().now();
        let time = self.last.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64().min(0.05));
        self.part.advance(travels(), time);
        let moves = self.part.settle(0.0005, 0.01);
        self.last = Some(now);
        if moves {
            window.request_animation_frame();
        }
        moves
    }
}

/// The look of a season as it was drawn last, and the change to another one on its way.
#[derive(Default)]
pub struct Looks {
    drawn: Option<(Layout, f32, Option<u32>)>,
    change: Option<Change>,
}

impl Looks {
    /// The season is drawn in `layout` now, scrolled so far `along` if it is a row. Returns the change that is on
    /// its way. Another season, or reduced motion, has none.
    pub fn now(
        &mut self,
        layout: Layout,
        along: f32,
        season: Option<u32>,
        window: &mut Window,
        cx: &App,
    ) -> Option<&Change> {
        let to = (layout, along);
        if let Some((before, was_along, was_season)) = self.drawn.replace((layout, along, season))
            && before.look != layout.look
        {
            let was = self.change.take().filter(|_| was_season == season && !cx.reduce_motion());
            self.change = match was {
                Some(was) if matches!(was.from, Was::Look(from, _) if from.look == layout.look) => Some(was.turned(to)),
                Some(was) => Some(Change::new(Was::Between(Box::new(was)), to)),
                None if was_season == season && !cx.reduce_motion() => {
                    Some(Change::new(Was::Look(before, was_along), to))
                }
                None => None,
            };
        }
        let change = self.change.as_mut()?;
        change.to = to;
        if !change.advance(window, cx) {
            self.change = None;
        }
        self.change.as_ref()
    }
}

/// Exact zero-allocation check for `name == format!("Episode {episode}")`.
fn is_number_name(name: &str, episode: u32) -> bool {
    let Some(rest) = name.strip_prefix("Episode ") else { return false };
    let mut buf = [0u8; 10];
    let mut n = episode;
    let mut i = buf.len();
    if n == 0 {
        i -= 1;
        buf[i] = b'0';
    } else {
        while n > 0 {
            i -= 1;
            buf[i] = b'0' + (n % 10) as u8;
            n /= 10;
        }
    }
    rest.as_bytes() == &buf[i..]
}

/// Catalogs write `TBA` as long as there is no name, and some write the number.
pub fn has_name(episode: &Video) -> bool {
    let name = episode.title.trim();
    !matches!(name, "" | "TBA" | "TBD") && !is_number_name(name, episode.episode)
}

pub fn name_of(episode: &Video) -> String {
    if has_name(episode) { episode.title.clone() } else { say!("Episode {}", episode.episode) }
}

/// The seasons a show has. Specials go last.
pub fn seasons(meta: &Meta) -> Vec<u32> {
    let mut numbers: Vec<_> = meta.videos.iter().map(|video| video.season).collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers.sort_by_key(|number| *number == 0);
    numbers
}

/// Sorted indices into `meta.videos` for one season, avoiding `Video` clones.
pub(crate) fn season_indices(meta: &Meta, season: u32) -> Vec<usize> {
    let mut indices: Vec<_> =
        meta.videos.iter().enumerate().filter(|(_, video)| video.season == season).map(|(index, _)| index).collect();
    indices.sort_by_key(|&index| meta.videos[index].episode);
    indices
}

/// Maps `video_id` -> index in `progress` for O(1) lookups across visible episodes.
pub(crate) fn progress_map(progress: &[Progress]) -> HashMap<String, usize> {
    progress.iter().enumerate().map(|(index, entry)| (entry.video_id.clone(), index)).collect()
}

struct ShapedRow {
    name: (Rc<Paragraph>, f32),
    facts_key: String,
    facts: Option<(Rc<Paragraph>, f32)>,
    about: Option<(Rc<Paragraph>, f32)>,
}

/// Caches shaped `Look::List` episode paragraphs across scroll frames.
#[derive(Default)]
pub(crate) struct ListRowCache {
    meta_ptr: usize,
    room_bits: u32,
    scale_bits: u32,
    rows: HashMap<String, ShapedRow>,
}

impl ListRowCache {
    fn sync(&mut self, meta_ptr: usize, room: f32, scale_bits: u32) {
        let room_bits = room.to_bits();
        if self.meta_ptr != meta_ptr || self.room_bits != room_bits || self.scale_bits != scale_bits {
            self.rows.clear();
            self.meta_ptr = meta_ptr;
            self.room_bits = room_bits;
            self.scale_bits = scale_bits;
        }
    }
}

/// The menu to change the season, if there is more than one.
pub fn select<V: 'static>(
    seasons: &[u32],
    meta: Option<&Meta>,
    chosen: u32,
    host: Entity<PresentationHost>,
    window: &mut Window,
    cx: &mut Context<V>,
    act: impl Fn(&mut V, u32, &mut Context<V>) + 'static,
) -> Option<Entity<Select>> {
    if seasons.len() < 2 {
        return None;
    }
    let name =
        |number: u32| if number == 0 { t("Specials").to_owned() } else { say!("Season {number}"; number = number) };
    let count = |number| {
        let count = meta?.videos.iter().filter(|video| video.season == number).count();
        Some(many!(count; "1 episode", "{} episodes"))
    };
    let options: Vec<_> = seasons
        .iter()
        .map(|&number| SelectOption {
            badge: count(number).map(Into::into),
            ..SelectOption::new(number.to_string(), name(number))
        })
        .collect();
    let select = cx.new(|cx| {
        Select::new(host, t("Season"), options, window, cx)
            .size(GlassButtonSize::Medium, cx)
            .select(chosen.to_string(), cx)
    });
    cx.subscribe(&select, move |view, _, ValueChanged(season): &ValueChanged<SharedString>, cx| {
        if let Ok(season) = season.parse() {
            act(view, season, cx);
            cx.notify();
        }
    })
    .detach();
    Some(select)
}

/// An episode, and what is known of it.
pub struct Episode<'a> {
    pub title: &'a Title,
    pub video: &'a Video,
    pub progress: Option<&'a Progress>,
    /// How much of it has to be seen for all.
    pub watched: f64,
    /// It is played now.
    pub is_current: bool,
    /// Why the story can do without it.
    pub extra: Option<Extra>,
    /// How its download is doing, if there is one.
    pub download: Option<String>,
    pub dial: Option<Dial>,
}

/// The ring of an episode, which tells how its download is doing and changes that.
#[derive(Clone)]
pub struct Dial {
    pub stand: Stand,
    pub press: Rc<dyn Fn(&mut Window, &mut App)>,
    /// Something that flies there wants to know where it is, and stands for it until then.
    pub place: Option<dial::Place>,
}

impl Dial {
    /// The button, which `around` shows when the mouse is over that, as long as there is no download.
    pub fn button(&self, id: &SharedString, around: &SharedString, window: &mut Window, cx: &mut App) -> gpui::Div {
        let press = self.press.clone();
        let button = dial::button(id.clone(), self.stand, window, cx).on_click(move |_, window, cx| {
            cx.stop_propagation();
            press(window, cx);
        });
        let is_quiet = self.stand == Stand::Offered;
        div()
            .relative()
            .flex_none()
            .child(button)
            .when(is_quiet, |view| view.opacity(0.0).group_hover(around.clone(), |style| style.opacity(1.0)))
            .when(self.place.is_some(), |view| view.opacity(0.0))
            .children(self.place.clone().map(dial::tells))
    }
}

/// How long it is until an episode comes out, if it did not yet.
pub fn until(episode: &Video) -> Option<String> {
    calendar::until(episode.released.as_deref()?)
}

impl Episode<'_> {
    /// The same, unless somebody saw it all the same.
    fn until(&self) -> Option<String> {
        until(self.video).filter(|_| !self.is_current && self.progress.is_none())
    }

    /// Nobody has seen the end of it, and it might be spoiled.
    fn is_new(&self) -> bool {
        !self.is_current && self.progress.is_none_or(|progress| progress.fraction() < self.watched)
    }

    fn face_with_until(&self, until: Option<&str>) -> Face {
        let mut face = face(self.title, self.video, self.progress, self.watched);
        match design::looks().stills {
            Stills::Dim if self.is_new() => face.is_dim = true,
            Stills::Hidden if self.is_new() => face.art = self.title.wide.first().cloned().into_iter().collect(),
            _ => {}
        }
        face.line = self.download.clone().or(self.extra.map(|extra| extra.name().to_owned())).map(Into::into);
        if self.is_current {
            (face.line, face.is_watched, face.progress) = (Some(t("Playing").into()), false, None);
        }
        if let Some(until) = until {
            (face.line, face.is_ahead) = (Some(until.to_owned().into()), true);
        }
        face
    }

    fn face(&self) -> Face {
        let until = self.until();
        self.face_with_until(until.as_deref())
    }

    pub(crate) fn view_cached(
        &self,
        layout: &Layout,
        store: &Entity<Store>,
        meta_ptr: usize,
        cache: Option<&mut ListRowCache>,
        open: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<gpui::Div> {
        let id = SharedString::from(self.video.id.clone());
        match layout.look {
            Look::Cards | Look::Row => {
                card(id, self.face(), layout.extent, store, move |_, window, cx| open(window, cx), window, cx)
            }
            Look::List => self
                .line(id, layout.extent, store, meta_ptr, cache, true, window, cx)
                .on_click(move |_, window, cx| open(window, cx)),
            Look::Numbers => self.number(id, layout.extent, window, cx).on_click(move |_, window, cx| open(window, cx)),
        }
    }

    /// Its card while it goes from one look to another, as `small` of one as large as `extent`.
    pub(crate) fn flying(
        &self,
        extent: Size,
        small: Small,
        store: &Entity<Store>,
        open: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<gpui::Div> {
        let (id, face) = (SharedString::from(self.video.id.clone()), Face { small: Some(small), ..self.face() });
        card(id, face, extent, store, move |_, window, cx| open(window, cx), window, cx)
    }

    /// What a list or a number shows besides the picture, which is on its way meanwhile.
    pub(crate) fn beside(
        &self,
        layout: &Layout,
        store: &Entity<Store>,
        meta_ptr: usize,
        cache: &mut ListRowCache,
        open: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<gpui::Div> {
        let id = SharedString::from(self.video.id.clone());
        let view = match layout.look {
            Look::List => self.line(id, layout.extent, store, meta_ptr, Some(cache), false, window, cx),
            _ => self.number(id, layout.extent, window, cx),
        };
        // The card on its way has the same name.
        div().id("beside").child(view.on_click(move |_, window, cx| open(window, cx)))
    }

    #[expect(clippy::too_many_arguments, reason = "all of them are what a line is made of")]
    fn line(
        &self,
        id: SharedString,
        extent: Size,
        store: &Entity<Store>,
        meta_ptr: usize,
        cache: Option<&mut ListRowCache>,
        has_still: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<gpui::Div> {
        // Compute release countdown once instead of parsing twice for face + badge.
        let until = self.until().map(SharedString::from);
        let face = self.face_with_until(until.as_deref());
        let watched_id = ElementId::from((ElementId::from(id.clone()), "watched"));
        let watched = glide(watched_id, f64::from(u8::from(face.is_watched)), window, cx);
        // The stripe goes while the mark comes, and stays as long as it was until then.
        let is_begun = f64::from(u8::from(face.progress.is_some()));
        let begun = glide(ElementId::from((ElementId::from(id.clone()), "begun")), is_begun, window, cx);
        let last = window.use_keyed_state((ElementId::from(id.clone()), "part"), cx, |_, _| 0.0);
        if let Some(part) = face.progress {
            last.update(cx, |last, _| *last = part);
        }
        let stripe = (begun > 0.0).then(|| (*last.read(cx), begun.min(1.0)));
        let (still, scale) = (size(STILL[0].into(), STILL[1].into()), window.scale_factor());
        let fit = if face.is_dim { Fit::Blurred } else { pixels(still, scale) };
        let art = match store.update(cx, |store, cx| store.first_picture(&face.art, fit, cx)) {
            Shown::Ready { data, since } => {
                let part = cx.background_executor().now().saturating_duration_since(since).as_secs_f64() / 0.28;
                if part < 1.0 {
                    window.request_animation_frame();
                }
                Some((data, ease(part.min(1.0))))
            }
            _ => None,
        };
        // The ring has its room also where there is none, so that all lines are as long.
        let room = extent.width as f32 - 3.0 * LINE_INSET - STILL[0] - 18.0 - DIAL;
        // One that is not out yet stands back until the mouse is over it.
        let is_ahead = until.is_some();
        let mut facts = String::new();
        let mut push_fact = |part: &str| {
            if !facts.is_empty() {
                facts.push_str("  ·  ");
            }
            facts.push_str(part);
        };
        if self.is_current {
            push_fact(t("Playing"));
        }
        if let Some(download) = &self.download {
            push_fact(download);
        }
        let is_fetched = self.download.is_some();
        if let Some(extra) = self.extra {
            push_fact(extra.name());
        }
        if let Some(released) = self.video.released.as_deref().and_then(day) {
            push_fact(&released);
        }
        if let Some(rating) = &self.video.rating {
            if !facts.is_empty() {
                facts.push_str("  ·  ");
            }
            facts.push_str("★ ");
            facts.push_str(rating);
        }
        // What a download says changes every moment, and the rest of the line stays.
        let live = is_fetched.then(|| morph("facts", facts.clone()).style(TextStyle::FOOTNOTE));
        let shape_pair = |text: &SharedString, style: TextStyle, lines: usize, window: &Window| {
            let p = Rc::new(paragraph(text, style, room.into(), lines, window));
            let h = p.line_count() as f32 * style.line_height as f32;
            (p, h)
        };
        let (name_p, facts_p, about_p) = if let Some(cache) = cache {
            cache.sync(meta_ptr, room, design::lettering(window));
            let entry = cache.rows.entry(self.video.id.clone()).or_insert_with(|| {
                let name = shape_pair(&face.name, NAME, 1, window);
                let about = self
                    .video
                    .overview
                    .as_deref()
                    .filter(|text| !text.trim().is_empty())
                    .map(|text| shape_pair(&SharedString::from(text.to_owned()), ABOUT, 2, window));
                let facts_shaped = (!facts.is_empty())
                    .then(|| shape_pair(&SharedString::from(facts.clone()), TextStyle::FOOTNOTE, 1, window));
                ShapedRow { name, facts_key: facts.clone(), facts: facts_shaped, about }
            });
            if entry.facts_key != facts {
                entry.facts = (!facts.is_empty())
                    .then(|| shape_pair(&SharedString::from(facts.clone()), TextStyle::FOOTNOTE, 1, window));
                entry.facts_key = facts;
            }
            (
                (Rc::clone(&entry.name.0), entry.name.1),
                entry.facts.as_ref().map(|(p, h)| (Rc::clone(p), *h)),
                entry.about.as_ref().map(|(p, h)| (Rc::clone(p), *h)),
            )
        } else {
            let name = shape_pair(&face.name, NAME, 1, window);
            let facts_shaped =
                (!facts.is_empty()).then(|| shape_pair(&SharedString::from(facts), TextStyle::FOOTNOTE, 1, window));
            let about = self
                .video
                .overview
                .as_deref()
                .filter(|text| !text.trim().is_empty())
                .map(|text| shape_pair(&SharedString::from(text.to_owned()), ABOUT, 2, window));
            (name, facts_shaped, about)
        };
        let about_p = about_p.filter(|_| !(design::looks().hides_words && self.is_new()));
        let [hover, press] = [DynamicColor::QUATERNARY_SYSTEM_FILL, DynamicColor::SECONDARY_SYSTEM_FILL]
            .map(|fill| color(fill, window, cx));
        let quiet = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let focus_ring = crate::design::focus(window, cx);
        let (focus, place) = spot(&id, window, cx);
        let (pushed, held) = design::push(id.clone(), window, cx);
        let small = 1.0 - 0.12 * pushed as f32;
        let group = id.clone();
        let ring = self.dial.as_ref().filter(|_| !is_ahead).map(|dial| dial.button(&id, &id, window, cx));
        let dimmed = move |id: &'static str, view: gpui::Div, seen: f32| {
            view.id(id)
                .when(is_ahead, |view| view.opacity(seen).group_hover(group.clone(), |style| style.opacity(0.85)))
        };
        held.by(div().id(id.clone()))
            .group(id.clone())
            .role(Role::Button)
            .aria_label(face.name.clone())
            .track_focus(&focus)
            .relative()
            .w(px(extent.width as f32))
            .h(px(extent.height as f32))
            .p(px(LINE_INSET))
            .rounded(px(STILL_RADIUS as f32 + LINE_INSET))
            .when(!is_ahead, |line| line.hover(move |style| style.bg(hover)).active(move |style| style.bg(press)))
            .focus_visible(move |style| style.border_2().border_color(focus_ring))
            .flex()
            .items_center()
            .gap(px(18.0))
            .child(place)
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(STILL[0]))
                    .h(px(STILL[1]))
                    .when(has_still, |view| {
                        view.child(
                            dimmed("still", div().size_full(), 0.4).child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, (), window, cx| {
                                        let layer = still_layer(stripe, watched, art.as_ref(), still, window, cx);
                                        uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
                                    },
                                )
                                .size_full(),
                            ),
                        )
                    })
                    .children(until.filter(|_| has_still).map(|until| {
                        div()
                            .absolute()
                            .left(px(8.0))
                            .bottom(px(8.0))
                            .h(px(22.0))
                            .pl(px(7.0))
                            .pr(px(9.0))
                            .rounded_full()
                            .bg(gpui::black().opacity(0.72))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gpui::white())
                            .child(symbols::CLOCK.icon(10.0, DynamicColor::WHITE))
                            .child(until)
                    }))
                    .when(!is_ahead && has_still, |still| {
                        still.child(
                            div()
                                .id("play")
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .opacity(0.0)
                                .group_hover(id, |style| style.opacity(1.0))
                                .child(
                                    div()
                                        .size(px(38.0 * small))
                                        .rounded_full()
                                        .bg(gpui::black().opacity(0.55 + 0.15 * pushed as f32))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(symbols::PLAY.icon(14.0 * small, DynamicColor::WHITE)),
                                ),
                        )
                    }),
            )
            .child(
                dimmed("words", div().w(px(room)), 0.5)
                    .flex()
                    .flex_col()
                    .child(paint_words(name_p.0, name_p.1, DynamicColor::LABEL))
                    .children(facts_p.map(|(p, h)| {
                        let line = div().pt(px(2.0));
                        match live {
                            Some(live) => line.flex().text_color(quiet).child(live),
                            None => line.child(paint_words(p, h, DynamicColor::SECONDARY_LABEL)),
                        }
                    }))
                    .children(
                        about_p.map(|(p, h)| div().pt(px(6.0)).child(paint_words(p, h, DynamicColor::SECONDARY_LABEL))),
                    ),
            )
            .children(ring)
    }

    fn number(&self, id: SharedString, extent: Size, window: &mut Window, cx: &mut App) -> Stateful<gpui::Div> {
        // Compute only what number tiles display — never clone artwork URLs.
        let part = self.progress.map_or(0.0, Progress::fraction);
        let mut is_watched = part >= self.watched;
        let mut progress = Some(part).filter(|part| *part > 0.01 && !is_watched);
        if self.is_current {
            (is_watched, progress) = (false, None);
        }
        let is_ahead = self.until().is_some();
        let aria: SharedString = if has_name(self.video) {
            format!("{}. {}", self.video.episode, self.video.title)
        } else {
            name_of(self.video)
        }
        .into();
        let tint = cx.global::<Theme>().tint;
        let (ground, ink) = match (self.is_current, is_watched || is_ahead) {
            (true, _) => (tint, DynamicColor::WHITE),
            (_, true) => (DynamicColor::QUATERNARY_SYSTEM_FILL, DynamicColor::TERTIARY_LABEL),
            _ => (DynamicColor::TERTIARY_SYSTEM_FILL, DynamicColor::LABEL),
        };
        let focus_ring = crate::design::focus(window, cx);
        let hover = color(if self.is_current { tint } else { DynamicColor::SYSTEM_FILL }, window, cx);
        let press = if self.is_current { hover.opacity(0.8) } else { hover.opacity(1.6) };
        let [ink, line, mark] = [ink, DynamicColor::LABEL, DynamicColor::ORANGE].map(|ink| color(ink, window, cx));
        let [ground, soft] = [ground, DynamicColor::SECONDARY_LABEL].map(|ink| color(ink, window, cx));
        let (focus, place) = spot(&id, window, cx);
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(aria)
            .track_focus(&focus)
            .relative()
            .w(px(extent.width as f32))
            .h(px(extent.height as f32))
            .rounded(px(STILL_RADIUS as f32))
            .fades()
            // Only what can be played has a ground.
            .when(!is_ahead, |number| {
                number.bg(ground).hover(move |style| style.bg(hover)).active(move |style| style.bg(press))
            })
            .when(is_ahead, |number| number.hover(move |style| style.text_color(soft)))
            .focus_visible(move |style| style.border_2().border_color(focus_ring))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(15.0))
            .line_height(px(20.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ink)
            .child(place)
            .child(self.video.episode.to_string())
            .children(
                self.extra.map(|_| div().absolute().top(px(7.0)).right(px(8.0)).size(px(5.0)).rounded_full().bg(mark)),
            )
            .children(self.dial.as_ref().filter(|dial| dial.stand != Stand::Offered).map(|dial| {
                let own = dial::dial(SharedString::from(self.video.id.clone()), dial.stand, 14.0, window, cx);
                let own = own.when(dial.place.is_some(), |own| own.opacity(0.0));
                div().absolute().top(px(5.0)).left(px(5.0)).child(own).children(dial.place.clone().map(dial::tells))
            }))
            .children(progress.map(|part| {
                let wide = extent.width as f32 - 24.0;
                let bar = |width: f32, alpha: f32| {
                    div()
                        .absolute()
                        .left(px(12.0))
                        .bottom(px(6.0))
                        .w(px(width))
                        .h(px(3.0))
                        .rounded_full()
                        .bg(line.opacity(alpha))
                };
                div().absolute().inset_0().child(bar(wide, 0.2)).child(bar(wide * part as f32, 0.9))
            }))
    }
}

/// The picture of an episode, without its name on it. `stripe` is how far it was seen and how much of the
/// stripe for that is there, `watched` how much of the mark.
fn still_layer(
    stripe: Option<(f64, f64)>,
    watched: f64,
    art: Option<&(Rc<uiui::layer::ImageData>, f64)>,
    extent: Size,
    window: &Window,
    cx: &App,
) -> Layer {
    let whole = Rect::from_size(extent);
    let [rounded, clip] = crate::design::rounded(whole, STILL_RADIUS);
    clip.set_background(DynamicColor::SECONDARY_SYSTEM_FILL.resolve(crate::design::appearance(window, cx)));
    if let Some((data, seen)) = art {
        let picture = Layer::new();
        picture.set_frame(crate::sharp::covering(data, whole));
        picture.set_contents(Contents::Image { data: data.clone(), tint: None });
        picture.set_opacity(seen * (1.0 - 0.55 * watched));
        clip.add_sublayer(&picture);
    }
    if watched > 0.0 {
        let mark =
            crate::card::watched(point(crate::design::begin(extent.width - 30.0, 22.0, extent.width), 8.0), window);
        mark.set_opacity(watched);
        clip.add_sublayer(&mark);
    }
    if let Some((part, seen)) = stripe {
        let foot = Layer::new();
        foot.set_frame(whole);
        foot.set_opacity(seen);
        clip.add_sublayer(&foot);
        let room = extent.width - 20.0;
        foot.add_sublayer(&crate::design::fade(
            rect(0.0, extent.height - 36.0, extent.width, 36.0),
            Color::BLACK.with_alpha(0.0),
            Color::BLACK.with_alpha(0.6),
        ));
        for (width, alpha) in [(room, 0.3), (room * part.clamp(0.0, 1.0), 1.0)] {
            let bar = Layer::new();
            bar.set_frame(rect(10.0, extent.height - 13.0, width, 4.0));
            bar.set_corner_radius(2.0);
            bar.set_background(Color::WHITE.with_alpha(alpha));
            foot.add_sublayer(&bar);
        }
    }
    rounded
}

fn face(title: &Title, episode: &Video, progress: Option<&Progress>, watched: f64) -> Face {
    let part = progress.map_or(0.0, Progress::fraction);
    let is_watched = part >= watched;
    Face {
        art: episode.thumbnail.iter().chain(title.wide.first()).cloned().collect(),
        name: if has_name(episode) { format!("{}. {}", episode.episode, episode.title) } else { name_of(episode) }
            .into(),
        progress: Some(part).filter(|part| *part > 0.01 && !is_watched),
        is_watched,
        ..Face::default()
    }
}

pub enum EpisodesEvent {
    Close,
    Chosen(Video),
}

pub struct Episodes {
    store: Entity<Store>,
    title: Rc<Title>,
    meta: Rc<Meta>,
    progress: Vec<Progress>,
    progress_index: HashMap<String, usize>,
    extras: Extras,
    /// The one that is played now.
    current: String,
    season: u32,
    episodes: Vec<usize>,
    list_cache: ListRowCache,
    /// Where another season comes from.
    way: f64,
    select: Option<Entity<Select>>,
    close: Entity<GlassButton>,
    scroll: Scroll,
    focus: FocusHandle,
    /// The one that is played has to be brought into sight.
    is_new: bool,
}

impl EventEmitter<EpisodesEvent> for Episodes {}

impl Episodes {
    /// `id` is what the show is kept by.
    pub fn new(
        title: Rc<Title>,
        meta: Rc<Meta>,
        id: &str,
        extras: Extras,
        current: String,
        store: Entity<Store>,
        host: Entity<PresentationHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let all = seasons(&meta);
        let own = meta.videos.iter().find(|video| video.id == current).map(|video| video.season);
        let season = own.or(all.first().copied()).unwrap_or(1);
        let episodes = season_indices(&meta, season);
        let select = select(&all, Some(&meta), season, host, window, cx, |episodes: &mut Self, season, _| {
            episodes.way = if season < episodes.season { -SIDEWAYS } else { SIDEWAYS };
            episodes.season = season;
            episodes.episodes = season_indices(&episodes.meta, season);
            episodes.scroll = Scroll::default();
        });
        let close = button(
            |cx| GlassButton::symbol(Symbol::XMARK, t("Close"), cx).size(GlassButtonSize::Medium),
            window,
            cx,
            |_, _, cx| cx.emit(EpisodesEvent::Close),
        );
        let progress = store.read(cx).backend.core.progress_for(id);
        let progress_index = progress_map(&progress);
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let focus = cx.focus_handle();
        Self {
            store,
            title,
            meta,
            progress,
            progress_index,
            extras,
            current,
            season,
            episodes,
            list_cache: ListRowCache::default(),
            way: 0.0,
            select,
            close,
            scroll: Scroll::default(),
            focus,
            is_new: true,
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let is_plain = !event.keystroke.modifiers.modified();
        if is_plain && steer(&mut self.scroll, &event.keystroke.key, &self.focus, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    }
}

impl Scrolls for Episodes {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

impl Focusable for Episodes {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Episodes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (width, height) = (sheet_width(window), sheet_height(window));
        // A row would leave most of the sheet empty.
        let (look, watched) = {
            let backend = &self.store.read(cx).backend;
            let look = match backend.memory().episodes {
                Look::Row => Look::Cards,
                look => look,
            };
            (look, backend.core.settings().watched_fraction())
        };
        let layout = Layout::new(look, width - 2.0 * SHEET_INSET);
        let step = layout.step()[1];
        let visible = height - HEADER;
        let all = layout.height(self.episodes.len()) + SHEET_INSET;
        self.scroll.set_limit(f64::from(all - visible).max(0.0));
        if std::mem::take(&mut self.is_new)
            && let Some(index) =
                self.episodes.iter().position(|&video_index| self.meta.videos[video_index].id == self.current)
        {
            self.scroll.jump(f64::from(layout.place(index)[1] - (visible - step) / 2.0));
        }
        if self.scroll.advance(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let offset = self.scroll.offset(window.scale_factor());
        let meta_ptr = Rc::as_ptr(&self.meta) as usize;
        let own = cx.entity().downgrade();
        let (store, title, meta, progress, progress_index, extras, current, episodes, list_cache) = (
            &self.store,
            &self.title,
            &self.meta,
            &self.progress,
            &self.progress_index,
            &self.extras,
            &self.current,
            &self.episodes,
            &mut self.list_cache,
        );
        let cards: Vec<_> = episodes
            .iter()
            .enumerate()
            .filter_map(|(index, &video_index)| {
                let [x, y] = layout.place(index);
                let y = y - offset;
                (y < visible + 40.0 && y + step > -40.0).then(|| {
                    let video = &meta.videos[video_index];
                    let progress = progress_index.get(&video.id).map(|&idx| &progress[idx]);
                    let download = store.read(cx).download(&video.id).map(downloads::word);
                    let stand = Stand::of_video(&video.id, store.read(cx));
                    let dial = (stand != Stand::Offered).then(|| {
                        let (store, id) = (store.clone(), video.id.clone());
                        let press = Rc::new(move |_: &mut Window, cx: &mut App| {
                            downloads::press(stand, &id, &store, cx);
                        });
                        Dial { stand, press, place: None }
                    });
                    let episode = Episode {
                        title,
                        video,
                        progress,
                        watched,
                        is_current: video.id == *current,
                        extra: extras.get(&video.id).copied(),
                        download,
                        dial,
                    };
                    let is_ahead = episode.until().is_some();
                    let (own, meta) = (own.clone(), meta.clone());
                    let open = move |_: &mut Window, cx: &mut App| {
                        if is_ahead {
                            return;
                        }
                        if let Some(chosen) = meta.videos.get(video_index).cloned() {
                            own.update(cx, |_, cx| cx.emit(EpisodesEvent::Chosen(chosen))).ok();
                        }
                    };
                    let view = episode.view_cached(&layout, store, meta_ptr, Some(&mut *list_cache), open, window, cx);
                    div().absolute().left(px(SHEET_INSET + x)).top(px(y)).child(view)
                })
            })
            .collect();
        div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(
                div()
                    .id("list")
                    .absolute()
                    .top(px(HEADER - 8.0))
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .overflow_hidden()
                    .on_scroll(cx.listener(|episodes, event: &gpui::ScrollEvent, _, cx| {
                        let ([_, down], exact) = ways(&event.delta);
                        if episodes.scroll.wheel(down, exact, cx.background_executor().now()) {
                            cx.notify();
                        }
                    }))
                    // Cards grow below the mouse, which the edge above may not cut.
                    .child(
                        flow("season")
                            .absolute()
                            .top(px(8.0))
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .keeps_size()
                            .way(self.way, 0.0)
                            .item(("season", self.season), div().size_full().relative().children(cards)),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top(px(16.0))
                    .left(px(16.0))
                    .right(px(16.0))
                    .h(px(36.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(heading(t("Episodes"), HEADLINE, DynamicColor::LABEL, window)),
            )
            .children(
                self.select.clone().map(|select| {
                    div().absolute().top(px(16.0)).left(px(SHEET_INSET)).child(reach(&select, window, cx))
                }),
            )
            .child(div().absolute().top(px(16.0)).right(px(16.0)).child(reach(&self.close, window, cx)))
            .child(scroll_bar(&mut self.scroll, [HEADER, 24.0], window, cx))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_picture_that_turns_around_is_where_it_was() {
        let (list, cards) = (Layout::new(Look::List, 700.0), Layout::new(Look::Cards, 700.0));
        let mut change = Change::new(Was::Look(list, 0.0), (cards, 0.0));
        change.part = Animated { value: 0.3, velocity: 4.0, target: 1.0 };
        let before: Vec<_> = (0..6).map(|index| change.now(index)).collect();
        let back = change.turned((list, 0.0));
        assert_eq!(back.part.value, 0.7);
        assert!(back.part.velocity < 0.0, "it goes on as fast as it went");
        for (index, (place, round)) in before.into_iter().enumerate() {
            let (now, other) = back.now(index);
            assert!(
                place.iter().zip(now).all(|(one, other)| (one - other).abs() < 1e-3) && (round - other).abs() < 1e-3
            );
        }
        let ([x, y, wide, high], _) = picture(&Layout::new(Look::Numbers, 700.0), 0, 0.0);
        assert!(
            (x, wide) == (SHEET_INSET, NUMBER[0]) && y > 0.0 && y + high < NUMBER[1],
            "a number has it in its middle"
        );
    }

    use super::*;

    #[test]
    fn every_look_has_a_place_for_each_episode() {
        for look in [Look::List, Look::Cards, Look::Numbers] {
            let layout = Layout::new(look, 700.0);
            let [mut last_x, mut last_y] = layout.place(0);
            for index in 1..1000 {
                let [x, y] = layout.place(index);
                assert!(y > last_y || (y == last_y && x > last_x), "{look:?} {index}");
                assert!(x + layout.extent.width as f32 <= 700.0 + LINE_INSET, "{look:?} {index} is beyond the edge");
                (last_x, last_y) = (x, y);
            }
            assert_eq!(layout.height(1000), last_y + layout.extent.height as f32);
        }
        let row = Layout::new(Look::Row, 700.0);
        assert_eq!((row.place(500)[1], row.height(500)), (0.0, row.extent.height as f32));
    }
}
