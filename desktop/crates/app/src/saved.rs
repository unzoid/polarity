//! What is downloaded, as a list: how much room there is, what is on its way, each show with its episodes,
//! and the films.

use crate::card::{Face, card};
use crate::design::{GAP, Grid, HEADING_GAP, SECTION_GAP, TITLE, appearance, color, glide, heading};
use crate::dial::{self, Stand};
use crate::downloads;
use crate::go::Go;
use crate::shelf::{Entry, own_card};
use crate::steer::spot;
use crate::store::Store;
use gpui::{
    AnyElement, App, Entity, FontWeight, MouseButton, Role, SharedString, Stateful, Window, canvas, div, prelude::*, px,
};
use polarity_backend::downloads::{Download, State};
use polarity_backend::title::Kind;
use polarity_backend::words::t;
use polarity_backend::{many, say};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::geometry::{rect, size};
use uiui::layer::Layer;
use uiui::letters::morph;
use uiui::text::TextStyle;
use uiui::{Symbol, Theme, Zoom};

/// The line about the disk with the words below it.
const DISK: f32 = 40.0;
/// It needs more room below the tabs than a picture does.
const ABOVE: f32 = 12.0;
/// One that is on its way, and its picture.
const GOING: f32 = 104.0;
const GOING_STILL: [f32; 2] = [149.0, 84.0];
/// An episode that is here, and its picture.
const EPISODE: f32 = 66.0;
const EPISODE_STILL: [f32; 2] = [96.0, 54.0];
const INSET: f32 = 10.0;
const GAP_IN_LINE: f32 = 16.0;
/// How wide an episode is at least, and what is between a show and its episodes.
const NARROWEST: f32 = 560.0;
const BESIDE: f32 = 24.0;
const SEASON: f32 = 34.0;
const RADIUS: f32 = 18.0;
const NAME: TextStyle = TextStyle::new(15.0, 20.0).weight(FontWeight::SEMIBOLD);
const LINE: TextStyle = TextStyle::new(13.0, 18.0);

/// What is downloaded, in the order it is seen in. All ranges are of its entries.
#[derive(Clone, Default)]
pub struct Saved {
    pub entries: Vec<Entry>,
    going: Range<usize>,
    shows: Vec<Range<usize>>,
    films: Range<usize>,
    /// How many wait until those before them are here.
    pub queued: usize,
    /// How large the disk is, and how much of it is free.
    disk: Option<[u64; 2]>,
    /// How much was seen of each, and whether that is all of it.
    seen: HashMap<String, (f64, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Piece {
    Disk,
    Heading(&'static str),
    Going(usize),
    Queued,
    /// The show whose episodes begin with this one.
    Show(usize),
    Season(usize),
    Episode(usize),
    Film(usize),
}

/// A piece, and where it is: from the left, from the top, how wide and how high.
type Placed = (Piece, [f32; 4]);

fn download(entry: &Entry) -> &Download {
    entry.download.as_deref().expect("only downloads are here")
}

fn bytes(download: &Download) -> u64 {
    if download.state == State::Done { download.total.unwrap_or(download.received) } else { download.received }
}

impl Saved {
    /// `entries` are in the order the user wants, and any other than downloads are left out.
    pub fn of(entries: Vec<Entry>) -> Self {
        let (mut done, mut going): (Vec<_>, Vec<_>) = entries
            .into_iter()
            .filter(|entry| entry.download.is_some())
            .partition(|entry| download(entry).state == State::Done);
        // The one that was wanted first is here first.
        going.sort_by_key(|entry| download(entry).added_at);
        let mut names: Vec<String> = Vec::new();
        for entry in &done {
            if entry.title.kind == Kind::Series && !names.contains(&download(entry).meta_id) {
                names.push(download(entry).meta_id.clone());
            }
        }
        let place = |entry: &Entry| {
            let own = download(entry);
            let show = names.iter().position(|name| entry.title.kind == Kind::Series && *name == own.meta_id);
            // Films keep their order.
            show.map_or((usize::MAX, 0, 0), |show| (show, own.season.unwrap_or(0), own.episode.unwrap_or(0)))
        };
        done.sort_by_cached_key(place);
        let first = going.len();
        let mut entries = going;
        entries.append(&mut done);
        let mut shows: Vec<Range<usize>> = Vec::new();
        let mut films = entries.len()..entries.len();
        for (index, entry) in entries.iter().enumerate().skip(first) {
            if entry.title.kind != Kind::Series {
                films.start = index;
                break;
            }
            match shows.last_mut() {
                Some(show) if download(&entries[show.start]).meta_id == download(entry).meta_id => show.end = index + 1,
                _ => shows.push(index..index + 1),
            }
        }
        Self { going: 0..first, shows, films, entries, ..Self::default() }
    }

    /// The same, with what the store knows besides.
    pub fn known(self, store: &Store) -> Self {
        let core = &store.backend.core;
        let watched = core.settings().watched_fraction();
        let mut ids: Vec<&str> = self.entries.iter().map(|entry| download(entry).meta_id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        let seen = ids.into_iter().flat_map(|id| core.progress_for(id));
        let seen = seen.map(|progress| (progress.video_id.clone(), (progress.fraction(), progress.finished(watched))));
        let (seen, disk, queued) = (seen.collect(), store.backend.disk(), store.backend.queued());
        Self { seen, disk, queued, ..self }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.queued == 0
    }

    /// Where everything goes in a room of `width`, and how high all of it is.
    fn pieces(&self, width: f32, card: [f32; 2]) -> (Vec<Placed>, f32) {
        let mut all: Vec<Placed> = Vec::with_capacity(self.entries.len() + 8);
        let mut y = 0.0;
        if self.disk.is_some() {
            y += ABOVE;
            all.push((Piece::Disk, [0.0, y, width, DISK]));
            y += DISK + SECTION_GAP;
        }
        let name = |all: &mut Vec<Placed>, y: &mut f32, name| {
            all.push((Piece::Heading(name), [0.0, *y, width, TITLE.line_height as f32]));
            *y += TITLE.line_height as f32 + HEADING_GAP;
        };
        if !self.going.is_empty() || self.queued > 0 {
            name(&mut all, &mut y, "Downloading");
            for index in self.going.clone() {
                all.push((Piece::Going(index), [-INSET, y, width + 2.0 * INSET, GOING]));
                y += GOING + 4.0;
            }
            if self.queued > 0 {
                all.push((Piece::Queued, [0.0, y + 6.0, width, LINE.line_height as f32]));
                y += LINE.line_height as f32 + 10.0;
            }
            y += SECTION_GAP - 4.0;
        }
        for show in &self.shows {
            let beside = card[0] + BESIDE;
            let room = width - beside + INSET;
            let columns = (room / NARROWEST).floor().max(1.0);
            let wide = (room - (columns - 1.0) * GAP) / columns;
            all.push((Piece::Show(show.start), [0.0, y, card[0], card[1]]));
            let seasons = self.entries[show.clone()].chunk_by(|a, b| download(a).season == download(b).season);
            let has_names = seasons.clone().count() > 1;
            let (mut first, mut at) = (show.start, y);
            for season in seasons {
                if has_names {
                    all.push((Piece::Season(first), [beside, at, room, SEASON]));
                    at += SEASON;
                }
                for index in 0..season.len() {
                    let (column, row) = (index % columns as usize, index / columns as usize);
                    let x = beside + column as f32 * (wide + GAP);
                    all.push((Piece::Episode(first + index), [x, at + row as f32 * EPISODE, wide, EPISODE]));
                }
                at += season.len().div_ceil(columns as usize) as f32 * EPISODE + 10.0;
                first += season.len();
            }
            y = (at - 10.0).max(y + card[1]) + SECTION_GAP;
        }
        if !self.films.is_empty() {
            if !all.iter().all(|(piece, _)| *piece == Piece::Disk) {
                name(&mut all, &mut y, "Movies");
            }
            let columns = ((width + GAP) / (card[0] + GAP)).round().max(1.0) as usize;
            for (at, index) in self.films.clone().enumerate() {
                let (x, row) = ((at % columns) as f32 * (card[0] + GAP), (at / columns) as f32);
                all.push((Piece::Film(index), [x, y + row * (card[1] + GAP), card[0], card[1]]));
            }
            y += self.films.len().div_ceil(columns) as f32 * (card[1] + GAP) - GAP + SECTION_GAP;
        }
        (all, y - SECTION_GAP)
    }

    pub fn height(&self, grid: &Grid) -> f32 {
        self.pieces(grid.width - 2.0 * grid.margin, [grid.card.width as f32, grid.card.height as f32]).1
    }

    /// Everything that is seen while `top` is where it begins in a window of `height`. `pick` says whether one
    /// is chosen while they can be, and `press` hears of clicks. It says whether one was taken for a choice.
    pub fn view(
        &self,
        grid: &Grid,
        [top, height]: [f32; 2],
        pick: impl Fn(&Entry) -> Option<bool>,
        press: Rc<dyn Fn(&[SharedString], &mut Window, &mut App) -> bool>,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<(SharedString, gpui::Div)> {
        let card = [grid.card.width as f32, grid.card.height as f32];
        let (pieces, _) = self.pieces(grid.width - 2.0 * grid.margin, card);
        let seen = pieces.into_iter().filter(|(_, [_, y, _, high])| {
            let y = top + y;
            y < height + 60.0 && y + high > -60.0
        });
        let made = seen.map(|(piece, [x, y, wide, high])| {
            let (key, view) = match piece {
                Piece::Disk => ("disk".into(), self.disk(wide, window, cx)),
                Piece::Heading(name) => {
                    (name.into(), heading(t(name), TITLE, DynamicColor::LABEL, window).into_any_element())
                }
                Piece::Going(index) => {
                    let entry = &self.entries[index];
                    let view = going(entry, pick(entry), press.clone(), [wide, high], store, window, cx);
                    (entry.key.clone(), view.into_any_element())
                }
                Piece::Queued => {
                    let words = say!("Waiting to download: {count}"; count = self.queued);
                    ("queued".into(), line(words, window, cx).into_any_element())
                }
                Piece::Show(first) => {
                    let show = self.shows.iter().find(|show| show.start == first).cloned().unwrap_or_default();
                    let picks: Vec<_> = self.entries[show.clone()].iter().filter_map(&pick).collect();
                    let pick = (!picks.is_empty()).then(|| picks.iter().all(|pick| *pick));
                    let view = self.show(&self.entries[show], grid, pick, press.clone(), store, window, cx);
                    (format!("show {}", self.entries[first].title.id).into(), view)
                }
                Piece::Season(index) => {
                    let name = match download(&self.entries[index]).season {
                        Some(0) => t("Specials").to_owned(),
                        season => say!("Season {number}"; number = season.unwrap_or(1)),
                    };
                    let key = format!("season {} {name}", self.entries[index].title.id);
                    let view = div()
                        .pl(px(INSET))
                        .text_size(px(LINE.size as f32))
                        .line_height(px(LINE.line_height as f32))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(DynamicColor::SECONDARY_LABEL, window, cx))
                        .child(name);
                    (key.into(), view.into_any_element())
                }
                Piece::Episode(index) => {
                    let entry = &self.entries[index];
                    let seen = self.seen.get(entry.key.as_ref()).copied();
                    let view = episode(entry, seen, pick(entry), press.clone(), [wide, high], store, window, cx);
                    (entry.key.clone(), view.into_any_element())
                }
                Piece::Film(index) => {
                    let entry = &self.entries[index];
                    let (go, own, press) = (entry.clone(), store.clone(), press.clone());
                    let open = move |zoom, window: &mut Window, cx: &mut App| {
                        if !press(std::slice::from_ref(&go.key), window, cx) {
                            own.update(cx, |_, cx| cx.emit(go.go(zoom)));
                        }
                    };
                    let view = own_card(entry, grid.card, pick(entry), open, store, window, cx);
                    (entry.key.clone(), view.into_any_element())
                }
            };
            (key, div().absolute().left(px(grid.margin + x)).top(px(top + y)).w(px(wide)).child(view))
        });
        made.collect()
    }

    /// A line that is the disk: what the downloads take, what else is on it, and what is free.
    fn disk(&self, wide: f32, window: &mut Window, cx: &mut App) -> AnyElement {
        let Some([all, free]) = self.disk else { return div().into_any_element() };
        let own: u64 = self.entries.iter().map(|entry| bytes(download(entry))).sum();
        let other = all.saturating_sub(free).saturating_sub(own);
        let part = |bytes: u64| bytes as f64 / all.max(1) as f64;
        // A little is seen as well.
        let first = glide("own on disk", part(own).max(if own > 0 { 0.004 } else { 0.0 }), window, cx);
        let second = glide("other on disk", part(other), window, cx);
        let tint = cx.global::<Theme>().tint;
        let parts = [tint, DynamicColor::TERTIARY_LABEL, DynamicColor::SECONDARY_SYSTEM_FILL];
        let light = crate::design::appearance(window, cx);
        let colors: [Color; 3] = parts.map(|part| part.resolve(light));
        let bar = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let whole = Layer::new();
                let wide = f64::from(f32::from(bounds.size.width));
                whole.set_frame(rect(0.0, 0.0, wide, 8.0));
                whole.set_corner_radius(4.0);
                whole.set_masks_to_bounds(true);
                whole.set_background(colors[2]);
                let mut from = 0.0;
                for (part, color) in [(first, colors[0]), (second, colors[1])] {
                    let own = (part * wide).max(0.0);
                    if own > 0.0 {
                        let piece = Layer::new();
                        piece.set_frame(rect(crate::design::begin(from, own, wide), 0.0, own, 8.0));
                        piece.set_background(color);
                        whole.add_sublayer(&piece);
                        from += own + 2.0;
                    }
                }
                uiui::paint(&whole, bounds.origin, window.content_mask().bounds, window);
            },
        );
        let words = [(t("Downloads"), own), (t("Other files"), other), (t("Free"), free)];
        let ink = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let words = words.into_iter().zip(parts).map(|((name, bytes), part)| {
            div()
                .flex()
                .items_center()
                .gap(px(7.0))
                .child(div().size(px(8.0)).rounded_full().bg(color(part, window, cx)))
                .child(name)
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(DynamicColor::LABEL, window, cx))
                        .child(downloads::size(bytes)),
                )
        });
        div()
            .w(px(wide))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(div().w_full().h(px(8.0)).child(bar.size_full()))
            .child(
                div()
                    .flex()
                    .gap(px(22.0))
                    .text_size(px(LINE.size as f32))
                    .line_height(px(LINE.line_height as f32))
                    .text_color(ink)
                    .children(words.collect::<Vec<_>>()),
            )
            .into_any_element()
    }

    /// The card of a show, which leads to all of it.
    fn show(
        &self,
        episodes: &[Entry],
        grid: &Grid,
        pick: Option<bool>,
        press: Rc<dyn Fn(&[SharedString], &mut Window, &mut App) -> bool>,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some(first) = episodes.first() else { return div().into_any_element() };
        let all: u64 = episodes.iter().map(|entry| bytes(download(entry))).sum();
        let count = many!(episodes.len(); "1 episode", "{} episodes");
        let note = Some(format!("{count} · {}", downloads::size(all)).into());
        let entry = Entry { note, ..Entry::of(first.title.clone()) };
        let keys: Vec<SharedString> = episodes.iter().map(|entry| entry.key.clone()).collect();
        let (own, title) = (store.clone(), first.title.clone());
        let open = move |zoom, window: &mut Window, cx: &mut App| {
            if !press(&keys, window, cx) {
                own.update(cx, |_, cx| cx.emit(Go::Title(title.clone(), zoom)));
            }
        };
        own_card(&entry, grid.card, pick, open, store, window, cx).into_any_element()
    }
}

fn line(words: impl Into<SharedString>, window: &Window, cx: &App) -> gpui::Div {
    line_of(words.into(), window, cx)
}

fn line_of(words: impl IntoElement, window: &Window, cx: &App) -> gpui::Div {
    div()
        .w_full()
        .truncate()
        .text_size(px(LINE.size as f32))
        .line_height(px(LINE.line_height as f32))
        .text_color(color(DynamicColor::SECONDARY_LABEL, window, cx))
        .child(words)
}

fn name(words: impl Into<SharedString>) -> gpui::Div {
    div()
        .w_full()
        .truncate()
        .text_size(px(NAME.size as f32))
        .line_height(px(NAME.line_height as f32))
        .font_weight(NAME.weight)
        .child(words.into())
}

/// `S4 E20`, as far as that is known.
fn code(download: &Download) -> Option<String> {
    match (download.season, download.episode) {
        (Some(season), Some(episode)) => Some(format!("S{season} E{episode}")),
        (None, Some(episode)) => Some(say!("Episode {episode}"; episode = episode)),
        _ => None,
    }
}

/// As the sources are written, where nobody counts the lines of the largest pictures.
fn quality(download: &Download) -> String {
    download.quality.replace("2160p", "4K")
}

fn joined(words: impl IntoIterator<Item = Option<String>>) -> String {
    let words: Vec<_> = words.into_iter().flatten().filter(|word| !word.is_empty()).collect();
    polarity_backend::words::joined(&words, " · ")
}

/// The picture of one of them. A press on it is one on its line.
fn still(
    entry: &Entry,
    seen: Option<(f64, bool)>,
    pick: Option<bool>,
    [wide, high]: [f32; 2],
    press: Rc<dyn Fn(&mut Window, &mut App)>,
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let own = download(entry);
    let face = Face {
        art: own.thumbnail.iter().chain(&entry.title.wide).cloned().collect(),
        name: own.episode_title.clone().unwrap_or_else(|| own.name.clone()).into(),
        progress: seen.filter(|(part, is_all)| *part > 0.01 && !is_all).map(|(part, _)| part),
        is_watched: seen.is_some_and(|(_, is_all)| is_all),
        is_bare: true,
        pick,
        ..Face::default()
    };
    let open = move |_, window: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        press(window, cx);
    };
    card(entry.key.clone(), face, size(wide.into(), high.into()), store, open, window, cx)
}

/// What all lines are alike in. A click opens it or chooses it.
fn row(
    entry: &Entry,
    [wide, high]: [f32; 2],
    open: Rc<dyn Fn(&mut Window, &mut App)>,
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let id = SharedString::from(format!("{} line", entry.key));
    let (hover, ring) = (color(DynamicColor::QUATERNARY_SYSTEM_FILL, window, cx), crate::design::focus(window, cx));
    let (own, shared) = (store.clone(), entry.clone());
    let own_download = download(entry);
    let label = joined([Some(own_download.name.clone()), code(own_download), own_download.episode_title.clone()]);
    div()
        .id(id.clone())
        .group(id)
        .role(Role::Button)
        .aria_label(label)
        .relative()
        .w(px(wide))
        .h(px(high))
        .px(px(INSET))
        .rounded(px(RADIUS))
        .flex()
        .items_center()
        .gap(px(GAP_IN_LINE))
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.border_2().border_color(ring))
        .on_click(move |_, window, cx| open(window, cx))
        .on_mouse_down(MouseButton::Right, move |event, _, cx| {
            own.update(cx, |_, cx| cx.emit(Go::Menu(shared.clone(), event.position)));
            cx.stop_propagation();
        })
}

/// What there is to press at the end of a line, `wide` in all. While some are chosen the words have its room.
fn at_end(
    entry: &Entry,
    is_there: bool,
    wide: f32,
    buttons: impl FnOnce(&mut Window, &mut App) -> gpui::Div,
    window: &mut Window,
    cx: &mut App,
) -> Option<gpui::Div> {
    let to = if is_there { 1.0 } else { 0.0 };
    let part = glide(SharedString::from(format!("{} end", entry.key)), to, window, cx).clamp(0.0, 1.0) as f32;
    (is_there || part > 0.0).then(|| {
        div()
            .flex_none()
            .relative()
            .overflow_hidden()
            .ml(px(-GAP_IN_LINE * (1.0 - part)))
            .w(px(wide * part))
            .h(px(dial::BUTTON))
            .opacity(part)
            .child(buttons(window, cx).absolute().top_0().right_0())
    })
}

/// A round button at the end of a line.
fn small_button(
    id: String,
    label: &'static str,
    symbol: Symbol,
    press: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let id = SharedString::from(id);
    let (hover, ring) = (color(DynamicColor::SYSTEM_FILL, window, cx), crate::design::focus(window, cx));
    let (focus, place) = spot(&id, window, cx);
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .track_focus(&focus)
        .relative()
        .flex_none()
        .size(px(dial::BUTTON))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.border_2().border_color(ring))
        .child(place)
        .child(symbol.icon(13.0, DynamicColor::SECONDARY_LABEL))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            press(window, cx);
        })
}

type Press = Rc<dyn Fn(&[SharedString], &mut Window, &mut App) -> bool>;

/// One that is on its way, or stopped there.
fn going(
    entry: &Entry,
    pick: Option<bool>,
    press: Press,
    extent: [f32; 2],
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let own = download(entry);
    let stand = Stand::of(own);
    let (go, to) = (entry.clone(), store.clone());
    let open: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |window, cx| {
        if !press(std::slice::from_ref(&go.key), window, cx) {
            // It grows out of the picture on the line.
            let zoom = crate::card::zoom_beside(&go.key.clone().into(), window, cx);
            to.update(cx, |_, cx| cx.emit(Go::Title(go.title.clone(), zoom)));
        }
    });
    let part = polarity_backend::downloads::fraction(own);
    let part = glide(SharedString::from(format!("{} part", entry.key)), part, window, cx) as f32;
    let [failed, paused] = [matches!(stand, Stand::Failed(_)), matches!(stand, Stand::Paused(_))];
    let mut part_of = |what: &str, is_so: bool| {
        glide(SharedString::from(format!("{} {what}", entry.key)), f64::from(u8::from(is_so)), window, cx)
    };
    let (failed, paused) = (part_of("failed", failed), part_of("paused", paused));
    let light = appearance(window, cx);
    let ink = cx.global::<Theme>().tint.resolve(light).mix(DynamicColor::ORANGE.resolve(light), failed);
    let ink = DynamicColor::from(ink).hsla(light).opacity(1.0 - 0.5 * paused as f32);
    let track = color(DynamicColor::SECONDARY_SYSTEM_FILL, window, cx);
    let speed = store.read(cx).speed(&own.id);
    let status = downloads::status(own, speed);
    let (video, of, dropped) = (own.id.clone(), store.clone(), own.clone());
    let to = store.clone();
    let view = row(entry, extent, open.clone(), store, window, cx)
        .child(still(entry, None, pick, GOING_STILL, open, store, window, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(name(own.name.clone()))
                .child(line(joined([code(own), own.episode_title.clone(), Some(quality(own))]), window, cx))
                .child(
                    div()
                        .mt(px(9.0))
                        .mb(px(7.0))
                        .w_full()
                        .h(px(5.0))
                        .rounded_full()
                        .bg(track)
                        .child(div().h_full().w(gpui::relative(part.clamp(0.0, 1.0))).rounded_full().bg(ink)),
                )
                // The numbers count on, and "Paused" makes room for itself in front of them.
                .child(line_of(morph(SharedString::from(format!("{} status", entry.key)), status), window, cx)),
        );
    let buttons = |window: &mut Window, cx: &mut App| {
        let dial = dial::button(entry.key.clone(), stand, window, cx).on_click(move |_, _, cx| {
            cx.stop_propagation();
            downloads::press(stand, &video, &of, cx);
        });
        let drop = move |_: &mut Window, cx: &mut App| to.update(cx, |_, cx| cx.emit(Go::Drop(dropped.clone())));
        let id = format!("{} cancel", entry.key);
        let cancel = small_button(id, t("Cancel Download"), Symbol::XMARK, drop, window, cx);
        div().flex().gap(px(4.0)).child(dial).child(cancel)
    };
    view.children(at_end(entry, pick.is_none(), 2.0 * dial::BUTTON + 4.0, buttons, window, cx))
}

/// One that is here.
fn episode(
    entry: &Entry,
    seen: Option<(f64, bool)>,
    pick: Option<bool>,
    press: Press,
    extent: [f32; 2],
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let own = download(entry);
    let (go, to) = (entry.clone(), store.clone());
    let open: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |window, cx| {
        if !press(std::slice::from_ref(&go.key), window, cx) {
            to.update(cx, |_, cx| cx.emit(go.go(Zoom::in_place())));
        }
    });
    let title = own.episode_title.clone().filter(|title| !title.trim().is_empty());
    let has_title = title.is_some();
    let title = title.or_else(|| Some(say!("Episode {episode}"; episode = own.episode?))).unwrap_or(own.name.clone());
    let facts = joined([code(own).filter(|_| has_title || own.season.is_some()), Some(quality(own))]);
    let group = SharedString::from(format!("{} line", entry.key));
    let view = row(entry, extent, open.clone(), store, window, cx)
        .child(still(entry, seen, pick, EPISODE_STILL, open, store, window, cx))
        .child(div().flex_1().min_w_0().flex().flex_col().child(name(title)).child(line(facts, window, cx)))
        .child(
            div()
                .flex_none()
                .text_size(px(LINE.size as f32))
                .text_color(color(DynamicColor::SECONDARY_LABEL, window, cx))
                .child(downloads::size(bytes(own))),
        );
    let (to, shared) = (store.clone(), entry.clone());
    let more = |window: &mut Window, cx: &mut App| {
        let more = move |window: &mut Window, cx: &mut App| {
            let at = window.mouse_position();
            to.update(cx, |_, cx| cx.emit(Go::Menu(shared.clone(), at)));
        };
        let more = small_button(format!("{} more", entry.key), t("More"), Symbol::ELLIPSIS, more, window, cx);
        div().child(more.opacity(0.0).group_hover(group, |style| style.opacity(1.0)))
    };
    view.children(at_end(entry, pick.is_none(), dial::BUTTON, more, window, cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, show: &str, place: Option<(u32, u32)>, state: State) -> Entry {
        Entry::downloaded(Download {
            id: id.into(),
            meta_id: show.into(),
            ty: if place.is_some() { "series" } else { "movie" }.into(),
            name: show.into(),
            poster: None,
            background: None,
            logo: None,
            season: place.map(|(season, _)| season),
            episode: place.map(|(_, episode)| episode),
            episode_title: None,
            thumbnail: None,
            quality: "1080p".into(),
            url: "https://example.org/a.mkv".into(),
            file: "a.mkv".into(),
            received: 5,
            total: Some(10),
            state,
            error: None,
            added_at: 0,
            headers: Default::default(),
        })
    }

    fn some() -> Saved {
        Saved::of(vec![
            entry("a2", "a", Some((1, 2)), State::Done),
            entry("film", "film", None, State::Done),
            entry("b1", "b", Some((1, 1)), State::Done),
            entry("new", "b", Some((1, 2)), State::Downloading),
            entry("a1", "a", Some((1, 1)), State::Done),
            entry("a3", "a", Some((2, 1)), State::Done),
            entry("old", "old", None, State::Paused),
        ])
    }

    #[test]
    fn episodes_are_with_their_show_and_in_their_order() {
        let saved = some();
        let order: Vec<_> = saved.entries.iter().map(|entry| entry.key.as_ref()).collect();
        assert_eq!(order, ["new", "old", "a1", "a2", "a3", "b1", "film"]);
        assert_eq!((saved.going.clone(), saved.films.clone()), (0..2, 6..7));
        assert_eq!(saved.shows, [2..5, 5..6]);
        assert!(!saved.is_empty() && Saved::of(Vec::new()).is_empty());
    }

    #[test]
    fn nothing_on_the_page_lies_on_something_else() {
        for width in [700.0, 1200.0, 2400.0] {
            let saved = Saved { disk: Some([100, 40]), queued: 3, ..some() };
            let (pieces, height) = saved.pieces(width, [280.0, 158.0]);
            let count = pieces.iter().filter(|(piece, _)| matches!(piece, Piece::Season(_))).count();
            assert_eq!(count, 2, "only the show with two seasons names them");
            for (index, (piece, [x, y, wide, high])) in pieces.iter().enumerate() {
                assert!(y + high <= height + 0.1, "{piece:?} ends below the page");
                for (other, [left, top, broad, tall]) in &pieces[index + 1..] {
                    let apart = x + wide <= *left || left + broad <= *x || y + high <= *top || top + tall <= *y;
                    assert!(apart, "{piece:?} and {other:?} in {width}");
                }
            }
        }
    }
}
