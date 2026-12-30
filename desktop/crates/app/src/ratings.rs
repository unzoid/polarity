//! What people think of each episode of a show: as a table, as tiles, as a line through all of them, and as a list.

use crate::design::{Words, appearance, color, day, glide, paragraph, text_at};
use crate::episodes::{has_name, until};
use crate::steer::{bare_spot, spot};
use crate::symbols;
use gpui::{
    App, Bounds, Entity, FocusHandle, FontWeight, HitboxBehavior, Hsla, PathBuilder, Pixels, Point, Role, SharedString,
    Stateful, Window, canvas, div, point, prelude::*, px,
};
use polarity_backend::catalog::Votes;
use polarity_backend::memory::{Chart, Ratings};
use polarity_backend::say;
use polarity_backend::title::{Meta, Video};
use polarity_backend::words::t;
use std::cell::{Cell as Known, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::Instant;
use uiui::animation::Animated;
use uiui::colors::DynamicColor;
use uiui::flow::travels;
use uiui::geometry::Affine;
use uiui::layer::Layer;
use uiui::text::{Alignment, Paragraph, TextStyle, fine_text_layer};
use uiui::{Menu, MenuItem, Symbol};

const CELL: f32 = 32.0;
const CELL_GAP: f32 = 5.0;
const RADIUS: f32 = 9.0;
const SEASON_GAP: f32 = 16.0;
/// Where the names of the seasons are, and those of the episodes.
const SEASONS: f32 = 84.0;
const EPISODES: f32 = 40.0;
/// How narrow a cell gets before the table goes on below, and how wide at most.
const NARROW: f32 = 38.0;
const WIDE: f32 = 92.0;
const HEAD: f32 = 42.0;
const LEGEND: f32 = 18.0;
const TILE: [f32; 2] = [148.0, 66.0];
const ROW: f32 = 54.0;
const NAME: TextStyle = TextStyle::new(15.0, 20.0).weight(FontWeight::SEMIBOLD);
/// The rating on a tile.
const LARGE: TextStyle = TextStyle::new(20.0, 25.0).weight(FontWeight::BOLD);

/// The line of all episodes, and what is around it.
const LINE: f32 = 320.0;
const LEFT: f32 = 30.0;
const RIGHT: f32 = 8.0;
const ABOVE: f32 = 20.0;
const BELOW: f32 = 30.0;

/// From where on an episode is that good. The better, the bluer.
// In every language.
const STEPS: [(f64, &str, DynamicColor, f32); 5] = [
    (9.0, "Excellent", DynamicColor::BLUE, 0.66),
    (8.0, "Great", DynamicColor::BLUE, 0.34),
    (7.0, "Good", DynamicColor::YELLOW, 0.3),
    (6.0, "Mixed", DynamicColor::ORANGE, 0.38),
    (0.0, "Poor", DynamicColor::RED, 0.42),
];

/// The looks it can have, as the menu shows them.
// In every language.
const CHARTS: [(Chart, &str, &str, Symbol); 4] = [
    (Chart::Grid, "chart grid", "Grid", symbols::NUMBERS),
    (Chart::Tiles, "chart tiles", "Tiles", symbols::GRID),
    (Chart::Timeline, "chart timeline", "Timeline", symbols::LINE),
    (Chart::List, "chart list", "List", symbols::LIST),
];

pub fn face(chart: Chart) -> (&'static str, Symbol) {
    let (.., name, symbol) = CHARTS[chart as usize];
    (t(name), symbol)
}

pub fn menu(now: Ratings) -> Menu {
    let charts =
        CHARTS.map(|(chart, id, name, symbol)| MenuItem::new(id, t(name)).symbol(symbol).checked(chart == now.chart));
    let menu = Menu::new().section(Vec::from(charts));
    let either = |ids: [&'static str; 2], names: [&'static str; 2], second: bool| {
        vec![MenuItem::new(ids[0], names[0]).checked(!second), MenuItem::new(ids[1], names[1]).checked(second)]
    };
    match now.chart {
        Chart::Grid => menu.section(either(
            ["chart columns", "chart rows"],
            [t("Seasons as Columns"), t("Seasons as Rows")],
            now.has_rows,
        )),
        Chart::Timeline => {
            let menu = menu.section(either(
                ["chart episodes", "chart seasons"],
                [t("Every Episode"), t("Average of Seasons")],
                now.by_season,
            ));
            let trend = || vec![MenuItem::new("chart trend", t("Trend Line")).checked(now.has_trend)];
            if now.by_season { menu } else { menu.section(trend()) }
        }
        Chart::Tiles | Chart::List => menu,
    }
}

/// What becomes of the looks with something from that menu.
pub fn chosen(mut now: Ratings, id: &str) -> Option<Ratings> {
    match id {
        "chart columns" | "chart rows" => now.has_rows = id == "chart rows",
        "chart episodes" | "chart seasons" => now.by_season = id == "chart seasons",
        "chart trend" => now.has_trend = !now.has_trend,
        _ => now.chart = CHARTS.iter().find(|(_, own, ..)| *own == id)?.0,
    }
    Some(now)
}

pub struct Cell {
    video: Rc<Video>,
    rating: Option<f64>,
    is_ahead: bool,
    votes: Option<u64>,
    /// What it is called in the window, and by a screen reader.
    id: SharedString,
    label: SharedString,
    /// Its rating as text. One that is not out yet can't have any.
    mark: SharedString,
    /// Its rating and its number, and its rating as a tile writes it, laid out for a scale of the screen. There can be
    /// hundreds of them.
    words: RefCell<Option<(u32, [Rc<Paragraph>; 3])>>,
}

impl Cell {
    fn new(video: Video, votes: Option<u64>) -> Self {
        let (rating, is_ahead) = (rating(&video), until(&video).is_some());
        let mark: SharedString = match rating {
            Some(rating) => format!("{rating:.1}").into(),
            None if is_ahead => "·".into(),
            None => "–".into(),
        };
        Self {
            rating,
            is_ahead,
            votes,
            id: format!("rating {}", video.id).into(),
            label: say!("Season {} episode {}, {}", video.season, video.episode, mark).into(),
            mark,
            words: RefCell::default(),
            video: Rc::new(video),
        }
    }

    fn words(&self, window: &Window) -> [Rc<Paragraph>; 3] {
        let scale = crate::design::lettering(window);
        let mut words = self.words.borrow_mut();
        if let Some((before, words)) = &*words
            && *before == scale
        {
            return words.clone();
        }
        let style = TextStyle::FOOTNOTE.weight(FontWeight::SEMIBOLD);
        let own = [
            (self.mark.clone(), style),
            (format!("E{}", self.video.episode).into(), style),
            (self.mark.clone(), LARGE),
        ];
        let own = own.map(|(text, style)| Rc::new(paragraph(&text, style, TILE[0].into(), 1, window)));
        *words = Some((scale, own.clone()));
        own
    }
}

struct Season {
    number: u32,
    mean: f64,
    cells: Vec<Rc<Cell>>,
}

impl Season {
    fn name(&self) -> SharedString {
        if self.number == 0 { t("Specials").into() } else { say!("Season {season}"; season = self.number).into() }
    }

    fn short(&self) -> SharedString {
        if self.number == 0 { "SP".into() } else { format!("S{}", self.number).into() }
    }
}

/// All seasons somebody has rated, the specials last.
#[derive(Default)]
pub struct Board {
    seasons: Vec<Season>,
}

fn rating(video: &Video) -> Option<f64> {
    video.rating.as_deref()?.parse().ok().filter(|rating| *rating > 0.0)
}

impl Board {
    pub fn new(meta: &Meta, votes: &Votes) -> Self {
        let mut by_season: BTreeMap<u32, Vec<Rc<Cell>>> = BTreeMap::new();
        for video in &meta.videos {
            let votes = votes.get(&(video.season, video.episode)).copied().filter(|votes| *votes > 0);
            by_season.entry(video.season).or_default().push(Rc::new(Cell::new(video.clone(), votes)));
        }
        let seasons = by_season.into_iter().filter_map(|(number, mut cells)| {
            cells.sort_by_key(|cell| cell.video.episode);
            let rated: Vec<_> = cells.iter().filter_map(|cell| cell.rating).collect();
            let mean = rated.iter().sum::<f64>() / rated.len() as f64;
            (!rated.is_empty()).then_some(Season { number, mean, cells })
        });
        let mut seasons: Vec<_> = seasons.collect();
        seasons.sort_by_key(|season| season.number == 0);
        Self { seasons }
    }

    pub fn is_empty(&self) -> bool {
        self.seasons.is_empty()
    }
}

/// Something that goes from one side to the other. Only those that are seen are made.
pub struct Piece {
    pub top: f32,
    pub height: f32,
    what: What,
}

enum What {
    Legend,
    /// What is above the columns: a name, and what the season has on average.
    Heads {
        side: f32,
        width: f32,
        heads: Vec<(SharedString, Option<f64>)>,
    },
    Cells {
        name: Option<(SharedString, Option<f64>)>,
        side: f32,
        width: f32,
        cells: Vec<Option<Rc<Cell>>>,
    },
    Season {
        name: SharedString,
        mean: f64,
    },
    Tiles {
        width: f32,
        cells: Vec<Rc<Cell>>,
    },
    Row(Rc<Cell>),
    Line(Rc<Line>),
}

struct Pieces(Vec<Piece>, f32);

impl Pieces {
    fn add(&mut self, height: f32, gap: f32, what: What) {
        self.0.push(Piece { top: self.1, height, what });
        self.1 += height + gap;
    }
}

/// How wide each of some cells is, and how many of them fit beside each other.
fn fit(room: f32, count: usize) -> (f32, usize) {
    let most = (((room + CELL_GAP) / (NARROW + CELL_GAP)) as usize).max(1);
    let across = count.clamp(1, most);
    ((((room + CELL_GAP) / across as f32) - CELL_GAP).floor().min(WIDE), across)
}

/// Everything in a room as wide as that, and how high it is together. `season` is the one of the list.
pub fn pieces(board: &Board, how: Ratings, season: Option<u32>, room: f32) -> (Vec<Piece>, f32) {
    let mut all = Pieces(Vec::new(), 0.0);
    if board.is_empty() {
        return (all.0, 0.0);
    }
    all.add(LEGEND, 18.0, What::Legend);
    let longest = board.seasons.iter().map(|season| season.cells.len()).max().unwrap_or(0);
    match how.chart {
        Chart::Grid if how.has_rows => {
            let (width, across) = fit(room - SEASONS, longest);
            if across == longest {
                let heads = (1..=longest).map(|episode| (format!("E{episode}").into(), None)).collect();
                all.add(20.0, 4.0, What::Heads { side: SEASONS, width, heads });
            }
            for season in &board.seasons {
                let mut name = Some((season.name(), Some(season.mean)));
                for cells in season.cells.chunks(across) {
                    let cells = cells.iter().cloned().map(Some).collect();
                    all.add(CELL, CELL_GAP, What::Cells { name: name.take(), side: SEASONS, width, cells });
                }
                if across < longest {
                    all.1 += SEASON_GAP - CELL_GAP;
                }
            }
        }
        Chart::Grid => {
            let (width, across) = fit(room - EPISODES, board.seasons.len());
            for seasons in board.seasons.chunks(across) {
                let heads = seasons.iter().map(|season| (season.short(), Some(season.mean))).collect();
                all.add(HEAD, 6.0, What::Heads { side: EPISODES, width, heads });
                for row in 0..seasons.iter().map(|season| season.cells.len()).max().unwrap_or(0) {
                    let name = Some((format!("E{}", row + 1).into(), None));
                    let cells = seasons.iter().map(|season| season.cells.get(row).cloned()).collect();
                    all.add(CELL, CELL_GAP, What::Cells { name, side: EPISODES, width, cells });
                }
                all.1 += SEASON_GAP;
            }
            all.1 -= SEASON_GAP;
        }
        Chart::Tiles => {
            let across = (((room + CELL_GAP) / (TILE[0] + CELL_GAP)) as usize).max(1);
            let width = ((room + CELL_GAP) / across as f32 - CELL_GAP).floor();
            for season in &board.seasons {
                all.add(24.0, 10.0, What::Season { name: season.name(), mean: season.mean });
                for cells in season.cells.chunks(across) {
                    all.add(TILE[1], CELL_GAP, What::Tiles { width, cells: cells.to_vec() });
                }
                all.1 += 22.0 - CELL_GAP;
            }
            all.1 -= 22.0 - CELL_GAP;
        }
        Chart::Timeline => {
            let line = Line::new(board, how.by_season, room);
            all.add(LINE, 0.0, What::Line(Rc::new(line)));
        }
        Chart::List => {
            let of = |number| board.seasons.iter().find(|season| Some(season.number) == number);
            if let Some(season) = of(season).or(board.seasons.first()) {
                all.add(24.0, 10.0, What::Season { name: season.name(), mean: season.mean });
                for cell in &season.cells {
                    all.add(ROW, 0.0, What::Row(cell.clone()));
                }
            }
        }
    }
    let height = all.0.last().map_or(0.0, |last| last.top + last.height);
    (all.0, height)
}

fn step(rating: f64) -> usize {
    STEPS.iter().position(|(least, ..)| rating >= *least).unwrap_or(STEPS.len() - 1)
}

fn ground(rating: Option<f64>) -> DynamicColor {
    rating.map_or(DynamicColor::QUATERNARY_SYSTEM_FILL, |rating| {
        let (.., color, light) = STEPS[step(rating)];
        color.with_alpha(light)
    })
}

fn name_of(cell: &Cell) -> SharedString {
    let video = &cell.video;
    if has_name(video) { video.title.clone().into() } else { say!("Episode {}", video.episode).into() }
}

fn said(style: TextStyle) -> gpui::Div {
    div().text_size(px(style.size as f32)).line_height(px(style.line_height as f32)).font_weight(style.weight)
}

/// The mark of a whole season.
fn badge(mean: f64, window: &Window, cx: &App) -> gpui::Div {
    said(TextStyle::FOOTNOTE)
        .font_weight(FontWeight::SEMIBOLD)
        .px(px(7.0))
        .h(px(22.0))
        .flex()
        .items_center()
        .rounded(px(7.0))
        .bg(color(ground(Some(mean)), window, cx))
        .child(format!("{mean:.1}"))
}

/// Hears of a click on an episode.
pub trait Told: Fn(&Video, Point<Pixels>, &mut Window, &mut App) + Clone + 'static {}

impl<F: Fn(&Video, Point<Pixels>, &mut Window, &mut App) + Clone + 'static> Told for F {}

/// What an episode is clicked at, whatever it looks like.
fn plate(cell: &Rc<Cell>, told: impl Told, window: &mut Window, cx: &mut App) -> Stateful<gpui::Div> {
    let (focus, place) = spot(&cell.id, window, cx);
    plain(cell, &focus, told, window, cx).child(place)
}

/// The same without anything that remembers where it is.
fn plain(
    cell: &Rc<Cell>,
    focus: &FocusHandle,
    told: impl Told,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let (ring, own) = (crate::design::focus(window, cx), cell.clone());
    div()
        .id(cell.id.clone())
        .role(Role::Button)
        .aria_label(cell.label.clone())
        .track_focus(focus)
        .relative()
        .focus_visible(move |style| style.border_2().border_color(ring))
        .text_color(color(DynamicColor::LABEL, window, cx))
        .on_click(move |event, window, cx| told(&own.video, event.position(), window, cx))
}

fn cell(
    cell: &Rc<Cell>,
    width: f32,
    told: impl Told,
    drawn: Drawn,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let ink = if cell.rating.is_some() { DynamicColor::LABEL } else { DynamicColor::SECONDARY_LABEL };
    let words = cell.words(window);
    let (focus, spot) = bare_spot(&cell.id, window, cx);
    if drawn != Drawn::Whole {
        return plain(cell, &focus, told, window, cx).w(px(width)).h(px(CELL));
    }
    let words = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            spot.update(cx, |spot, _| spot.place = bounds);
            // Which episode it is is seen below the mouse.
            let text = &words[usize::from(hitbox.is_hovered(window))];
            let x = (f64::from(f32::from(bounds.size.width)) - text.width()) / 2.0;
            let y = (f64::from(f32::from(bounds.size.height)) - TextStyle::FOOTNOTE.line_height) / 2.0;
            let layer = text_at(text, x, y, ink.resolve(appearance(window, cx)), window);
            uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
        },
    );
    let view = plain(cell, &focus, told, window, cx).w(px(width)).h(px(CELL)).rounded(px(RADIUS)).hover(|style| style);
    view.when(!cell.is_ahead || cell.rating.is_some(), |view| view.bg(color(ground(cell.rating), window, cx)))
        .child(words.absolute().inset_0())
}

fn tile(
    cell: &Rc<Cell>,
    width: f32,
    told: impl Told,
    drawn: Drawn,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    let quiet = color(DynamicColor::SECONDARY_LABEL, window, cx);
    let over = color(DynamicColor::QUATERNARY_SYSTEM_FILL, window, cx);
    let words = div()
        .absolute()
        .inset_0()
        .px(px(12.0))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.0))
        .child(
            said(TextStyle::CAPTION)
                .flex()
                .gap(px(5.0))
                .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(format!("E{}", cell.video.episode)))
                .when(has_name(&cell.video), |view| {
                    view.child(div().min_w_0().flex_1().truncate().text_color(quiet).child(cell.video.title.clone()))
                }),
        )
        .child(
            said(LARGE)
                // While the look changes, the one that moves is seen in its place.
                .when(drawn != Drawn::Whole, |view| view.text_color(gpui::transparent_black()))
                .child(cell.mark.clone()),
        );
    if drawn == Drawn::Going {
        let ink = color(DynamicColor::LABEL, window, cx);
        return div().relative().w(px(width)).h(px(TILE[1])).text_color(ink).child(words).into_any_element();
    }
    plate(cell, told, window, cx)
        .w(px(width))
        .h(px(TILE[1]))
        .rounded(px(12.0))
        .when(drawn == Drawn::Whole, |view| view.bg(color(ground(cell.rating), window, cx)))
        .child(div().absolute().inset_0().rounded(px(12.0)).hover(move |style| style.bg(over)))
        .child(words)
        .into_any_element()
}

/// `1.2K`, as short as the number of votes has to be.
fn short(votes: u64) -> String {
    let tenths = |of: u64, unit: &str| {
        let part = votes as f64 / of as f64;
        if part < 99.95 { format!("{part:.1}{unit}").replace(".0", "") } else { format!("{part:.0}{unit}") }
    };
    match votes {
        0..1_000 => votes.to_string(),
        1_000..999_500 => tenths(1_000, "K"),
        _ => tenths(1_000_000, "M"),
    }
}

fn row(cell: &Rc<Cell>, told: impl Told, drawn: Drawn, window: &mut Window, cx: &mut App) -> gpui::AnyElement {
    let quiet = color(DynamicColor::SECONDARY_LABEL, window, cx);
    let over = color(DynamicColor::QUATERNARY_SYSTEM_FILL, window, cx);
    let when = until(&cell.video).or_else(|| cell.video.released.as_deref().and_then(day));
    let facts: Vec<_> =
        has_name(&cell.video).then(|| say!("Episode {}", cell.video.episode)).into_iter().chain(when).collect();
    let mark = said(TextStyle::FOOTNOTE)
        .font_weight(FontWeight::SEMIBOLD)
        .flex_none()
        .w(px(44.0))
        .h(px(CELL))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS))
        .when(drawn == Drawn::Whole, |view| {
            view.bg(color(ground(cell.rating), window, cx))
                .when(cell.rating.is_none(), |view| view.text_color(quiet))
                .child(cell.mark.clone())
        });
    let words = div().flex_1().min_w_0().child(said(NAME).truncate().child(name_of(cell))).child(
        said(TextStyle::FOOTNOTE).truncate().text_color(quiet).child(polarity_backend::words::joined(&facts, "  ·  ")),
    );
    let votes = cell.votes.map(|votes| {
        said(TextStyle::FOOTNOTE).flex_none().text_color(quiet).child(say!("{} votes", short(votes))).into_any_element()
    });
    let all = [mark.into_any_element(), words.into_any_element()].into_iter().chain(votes);
    if drawn == Drawn::Going {
        return lined(div().text_color(color(DynamicColor::LABEL, window, cx))).children(all).into_any_element();
    }
    lined(plate(cell, told, window, cx)).hover(move |style| style.bg(over)).children(all).into_any_element()
}

/// The plate of a row reaches beyond the text above it, which it lines up with.
fn lined<E: Styled>(view: E) -> E {
    view.mx(px(-10.0)).px(px(10.0)).h(px(ROW)).rounded(px(12.0)).flex().items_center().gap(px(14.0))
}

fn legend(window: &Window, cx: &App) -> gpui::Div {
    let quiet = color(DynamicColor::LABEL, window, cx);
    let faint = color(DynamicColor::SECONDARY_LABEL, window, cx);
    let steps = STEPS.iter().enumerate().map(|(index, (least, name, ..))| {
        let from = if *least > 0.0 { format!("{least:.0}+") } else { format!("< {:.0}", STEPS[index - 1].0) };
        said(TextStyle::CAPTION)
            .flex()
            .items_center()
            .gap(px(5.0))
            .text_color(quiet)
            .child(div().size(px(10.0)).rounded(px(3.5)).bg(color(ground(Some(*least)), window, cx)))
            .child(t(name))
            .child(div().text_color(faint).child(from))
    });
    div().h_full().flex().items_center().gap(px(16.0)).children(steps)
}

impl Piece {
    pub fn is_legend(&self) -> bool {
        matches!(self.what, What::Legend)
    }

    pub fn view(
        &self,
        state: &Entity<Pointer>,
        how: Ratings,
        told: impl Told,
        drawn: Drawn,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::AnyElement {
        let word = |text: &SharedString, ink, window: &Window| {
            Words::new(text, TextStyle::CAPTION, ink, SEASONS - 8.0, 1, window).element()
        };
        match &self.what {
            What::Legend => legend(window, cx).into_any_element(),
            What::Heads { side, width, heads } => {
                let quiet = color(DynamicColor::SECONDARY_LABEL, window, cx);
                let heads = heads.iter().map(|(name, mean)| {
                    let view = said(TextStyle::CAPTION)
                        .w(px(*width))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_end();
                    view.font_weight(FontWeight::MEDIUM).child(div().text_color(quiet).child(name.clone())).children(
                        mean.map(|mean| {
                            said(TextStyle::FOOTNOTE).font_weight(FontWeight::SEMIBOLD).child(format!("{mean:.1}"))
                        }),
                    )
                });
                div()
                    .h_full()
                    .flex()
                    .gap(px(CELL_GAP))
                    .child(div().flex_none().w(px(side - CELL_GAP)))
                    .children(heads)
                    .into_any_element()
            }
            What::Cells { name, side, width, cells } => {
                let name = name.as_ref().map(|(name, mean)| {
                    let ink = if mean.is_some() { DynamicColor::LABEL } else { DynamicColor::SECONDARY_LABEL };
                    let mean = mean.map(|mean| SharedString::from(format!("★ {mean:.1}")));
                    div()
                        .child(word(name, ink, window))
                        .children(mean.map(|mean| word(&mean, DynamicColor::SECONDARY_LABEL, window)))
                });
                let cells: Vec<_> = cells
                    .iter()
                    .map(|own| match own {
                        Some(own) if drawn != Drawn::Going => {
                            cell(own, *width, told.clone(), drawn, window, cx).into_any_element()
                        }
                        _ => div().w(px(*width)).into_any_element(),
                    })
                    .collect();
                let row = div().h_full().flex().items_center().child(div().flex_none().w(px(*side)).children(name));
                row.child(div().flex().gap(px(CELL_GAP)).children(cells)).into_any_element()
            }
            What::Season { name, mean } => {
                let name = said(NAME).child(name.clone());
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(name)
                    .child(badge(*mean, window, cx))
                    .into_any_element()
            }
            What::Tiles { width, cells } => {
                let tiles: Vec<_> =
                    cells.iter().map(|own| tile(own, *width, told.clone(), drawn, window, cx)).collect();
                div().flex().gap(px(CELL_GAP)).children(tiles).into_any_element()
            }
            What::Row(own) => row(own, told, drawn, window, cx),
            What::Line(line) => line.view(state, how.has_trend, told, drawn, window, cx),
        }
    }
}

struct Dot {
    x: f32,
    y: f32,
    rating: f64,
    name: SharedString,
    facts: SharedString,
    /// Nothing to click at if it stands for a season.
    cell: Option<Rc<Cell>>,
    season: u32,
}

/// What people think as it went on. It is laid out once, from its upper left corner.
struct Line {
    room: f32,
    dots: Vec<Dot>,
    /// Where it goes if single episodes don't matter.
    trend: Vec<[f32; 2]>,
    /// From where to where a season goes.
    bands: Vec<(f32, f32, SharedString)>,
    marks: Vec<(f32, SharedString)>,
    has_values: bool,
}

/// The mean of each value and of those around it.
fn calm(values: &[f64]) -> Vec<f64> {
    let around = (values.len() as f64 / 20.0).round().max(2.0) as usize;
    (0..values.len())
        .map(|index| {
            let near = &values[index.saturating_sub(around)..(index + around + 1).min(values.len())];
            near.iter().sum::<f64>() / near.len() as f64
        })
        .collect()
}

impl Line {
    fn new(board: &Board, by_season: bool, room: f32) -> Self {
        let seasons: Vec<_> = board.seasons.iter().filter(|season| season.number > 0).collect();
        // There may be nothing but specials.
        let seasons = if seasons.is_empty() { board.seasons.iter().collect() } else { seasons };
        let mut dots = Vec::new();
        let mut spans = Vec::new();
        for season in seasons {
            let from = dots.len();
            if by_season {
                let rated = season.cells.iter().filter(|cell| cell.rating.is_some()).count();
                let facts = if rated == 1 { t("1 episode").to_owned() } else { say!("{} episodes", rated) };
                dots.push(Dot {
                    x: 0.0,
                    y: 0.0,
                    rating: season.mean,
                    name: season.name(),
                    facts: facts.into(),
                    cell: None,
                    season: season.number,
                });
            } else {
                dots.extend(season.cells.iter().filter_map(|cell| {
                    let (rating, video) = (cell.rating?, &cell.video);
                    let facts = format!("S{} E{}", video.season, video.episode).into();
                    let (name, cell, season) = (name_of(cell), Some(cell.clone()), season.number);
                    Some(Dot { x: 0.0, y: 0.0, rating, name, facts, cell, season })
                }));
            }
            spans.push((from, dots.len(), season.short()));
        }
        let lowest = dots.iter().map(|dot| dot.rating).fold(10.0, f64::min);
        let low = (lowest - 0.4).floor().clamp(0.0, 9.0);
        let (wide, high) = (room - LEFT - RIGHT, LINE - ABOVE - BELOW);
        let across = |at: f32| LEFT + at / dots.len().max(1) as f32 * wide;
        let down = |rating: f64| ABOVE + ((10.0 - rating) / (10.0 - low)) as f32 * high;
        let values: Vec<_> = dots.iter().map(|dot| dot.rating).collect();
        let trend =
            calm(&values).into_iter().enumerate().map(|(index, value)| [across(index as f32 + 0.5), down(value)]);
        // Seasons are few, and calm as they are.
        let trend = if dots.len() > 4 && !by_season { trend.collect() } else { Vec::new() };
        let bands = spans.into_iter().map(|(from, to, name)| (across(from as f32), across(to as f32), name)).collect();
        // All of them would be too many for a show with a very bad episode.
        let every = if low < 4.0 { 2 } else { 1 };
        let marks =
            (low as u32..=10).rev().step_by(every).map(|mark| (down(mark.into()), mark.to_string().into())).collect();
        let places: Vec<_> =
            values.iter().enumerate().map(|(index, value)| [across(index as f32 + 0.5), down(*value)]).collect();
        for (dot, [x, y]) in dots.iter_mut().zip(places) {
            (dot.x, dot.y) = (x, y);
        }
        Self { room, dots, trend, bands, marks, has_values: by_season }
    }

    /// The one that is nearest to a place.
    fn near(&self, x: f32) -> Option<usize> {
        let part = (x - LEFT) / (self.room - LEFT - RIGHT);
        (!self.dots.is_empty()).then(|| ((part * self.dots.len() as f32).max(0.0) as usize).min(self.dots.len() - 1))
    }

    fn radius(&self) -> f32 {
        let step = (self.room - LEFT - RIGHT) / self.dots.len().max(1) as f32;
        if self.has_values { 6.0 } else { (step * 0.5).clamp(2.25, 4.5) }
    }

    fn view(
        self: &Rc<Self>,
        state: &Entity<Pointer>,
        has_trend: bool,
        told: impl Told,
        drawn: Drawn,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::AnyElement {
        let dots = drawn == Drawn::Whole;
        if drawn == Drawn::Going {
            let (own, trend) = (self.clone(), f32::from(u8::from(has_trend && !self.trend.is_empty())));
            let paint = canvas(|_, _, _| {}, move |bounds, (), window, cx| own.paint(bounds, trend, false, window, cx));
            return div().relative().size_full().child(paint.absolute().inset_0()).into_any_element();
        }
        let id = SharedString::from("rating line");
        let (focus, place) = spot(&id, window, cx);
        let is_steered = focus.is_focused(window) && window.last_input_was_keyboard();
        state.update(cx, |state, _| state.steered = focus.is_focused(window).then_some(self.dots.len()));
        let pointer = state.read(cx);
        let (last, bounds) = (pointer.last, pointer.bounds.clone());
        let at = pointer.at.or(is_steered.then_some(last)).map(|at| at.min(self.dots.len().saturating_sub(1)));
        let trend = glide("trend", f64::from(u8::from(has_trend && !self.trend.is_empty())), window, cx) as f32;
        let seen = glide("tip", f64::from(u8::from(at.is_some())), window, cx) as f32;
        let own = self.clone();
        let paint = canvas(
            move |own, _, _| bounds.set(own),
            move |bounds, (), window, cx| own.paint(bounds, trend, dots, window, cx),
        );
        let tip = self
            .dots
            .get(at.unwrap_or(last))
            .filter(|_| seen > 0.0 && dots)
            .map(|dot| self.tip(dot, window, cx).opacity(seen));
        let find = {
            let (line, state) = (self.clone(), state.clone());
            move |at: Point<Pixels>, cx: &mut App| {
                let left = state.read(cx).bounds.get().left();
                let near = line.near(f32::from(at.x - left));
                state.update(cx, |state, cx| state.point(near, cx));
                near
            }
        };
        let (line, shown, moved, left) = (self.clone(), state.clone(), find.clone(), state.clone());
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(t("Timeline"))
            .track_focus(&focus)
            .relative()
            .w_full()
            .h_full()
            .rounded(px(12.0))
            .focus_visible({
                let ring = crate::design::focus(window, cx);
                move |style| style.border_2().border_color(ring)
            })
            .child(place)
            .child(paint.absolute().inset_0())
            .children(tip)
            .on_mouse_move(move |event, _, cx| {
                moved(event.position, cx);
            })
            .on_hover(move |is_over, _, cx| {
                if !is_over {
                    left.update(cx, |state, cx| state.point(None, cx));
                }
            })
            .on_click(move |event, window, cx| {
                let bounds = shown.read(cx).bounds.get();
                let at = if event.is_keyboard() { Some(shown.read(cx).last) } else { find(event.position(), cx) };
                let Some((dot, cell)) =
                    at.and_then(|at| line.dots.get(at)).and_then(|dot| Some((dot, dot.cell.as_ref()?)))
                else {
                    return;
                };
                told(&cell.video, bounds.origin + point(px(dot.x), px(dot.y)), window, cx);
            })
            .into_any_element()
    }

    /// What is known of one of them, above it as long as there is room.
    fn tip(&self, dot: &Dot, window: &mut Window, cx: &mut App) -> gpui::Div {
        let (x, y) = (dot.x, dot.y);
        const INSET: f32 = 11.0;
        const HIGH: f32 = 50.0;
        let name = paragraph(&dot.name, TextStyle::FOOTNOTE.weight(FontWeight::SEMIBOLD), 240.0, 1, window);
        let facts = SharedString::from(format!("{}  ·  ★ {:.1}", dot.facts, dot.rating));
        let facts = paragraph(&facts, TextStyle::CAPTION, 240.0, 1, window);
        let wide = (name.width().max(facts.width()).ceil() as f32 + 2.0 * INSET).round();
        let left = (x - wide / 2.0).clamp(0.0, (self.room - wide).max(0.0));
        let top = if y - HIGH - 14.0 >= -12.0 { y - HIGH - 14.0 } else { y + 14.0 };
        let radius = self.radius() + 2.5;
        let hue = STEPS[step(dot.rating)].2;
        let words = canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let look = appearance(window, cx);
                for (text, y, ink) in
                    [(name, 7.0, DynamicColor::LABEL), (facts, 7.0 + 18.0, DynamicColor::SECONDARY_LABEL)]
                {
                    let layer = text_at(&text, INSET.into(), y, ink.resolve(look), window);
                    uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
                }
            },
        );
        let hair = color(DynamicColor::SEPARATOR, window, cx);
        let ground = color(DynamicColor::TERTIARY_SYSTEM_BACKGROUND, window, cx);
        div()
            .absolute()
            .inset_0()
            .child(div().absolute().left(px(x - 0.5)).top(px(ABOVE)).w(px(1.0)).h(px(LINE - ABOVE - BELOW)).bg(hair))
            .child(
                div()
                    .absolute()
                    .left(px(x - radius))
                    .top(px(y - radius))
                    .size(px(2.0 * radius))
                    .rounded_full()
                    .bg(color(hue, window, cx))
                    .border_2()
                    .border_color(ground),
            )
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(wide))
                    .h(px(HIGH))
                    .rounded(px(12.0))
                    .bg(ground)
                    .shadow_md()
                    .child(words.size_full()),
            )
    }

    /// Without its `dots` while another look becomes this one, since they are on their way.
    fn paint(&self, bounds: Bounds<Pixels>, trend: f32, dots: bool, window: &mut Window, cx: &mut App) {
        let look = appearance(window, cx);
        let mask = window.content_mask().bounds;
        let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
        let floor = LINE - BELOW;
        let quad =
            |left: f32, top: f32, wide: f32, high: f32| Bounds::new(at(left, top), gpui::size(px(wide), px(high)));
        let text = |text: &SharedString, x: f32, y: f32, centered: bool, ink: DynamicColor, window: &mut Window| {
            let text = paragraph(text, TextStyle::CAPTION, 120.0, 1, window);
            let x = f64::from(x) - if centered { text.width() / 2.0 } else { text.width() };
            let layer = text_at(&text, x, y.into(), ink.resolve(look), window);
            uiui::paint(&layer, bounds.origin, mask, window);
        };
        let shade = DynamicColor::QUATERNARY_SYSTEM_FILL.with_alpha(0.07).hsla(look);
        for (index, (from, to, _)) in self.bands.iter().enumerate() {
            if index % 2 == 1 {
                window.paint_quad(gpui::fill(quad(*from, ABOVE, to - from, floor - ABOVE), shade));
            }
        }
        let hair = DynamicColor::SEPARATOR.hsla(look);
        for (y, mark) in &self.marks {
            window.paint_quad(gpui::fill(quad(LEFT, y.round(), self.room - LEFT - RIGHT, 1.0), hair.opacity(0.5)));
            text(mark, LEFT - 9.0, y - 8.0, false, DynamicColor::SECONDARY_LABEL, window);
        }
        let mut free = 0.0;
        for (from, to, name) in &self.bands {
            let middle = (from + to) / 2.0;
            // Short seasons have no room for the name of each.
            if middle - 15.0 >= free {
                text(name, middle, floor + 9.0, true, DynamicColor::SECONDARY_LABEL, window);
                free = middle + 15.0;
            }
        }
        let blue = DynamicColor::BLUE.hsla(look);
        if trend > 0.0 && !self.trend.is_empty() {
            let mut hill = PathBuilder::fill();
            curve(&mut hill, &self.trend, at);
            let ([first, _], [last, _]) = (self.trend[0], self.trend[self.trend.len() - 1]);
            hill.line_to(at(last, floor));
            hill.line_to(at(first, floor));
            hill.close();
            if let Ok(hill) = hill.build() {
                let stop = |alpha: f32, at| gpui::linear_color_stop(blue.opacity(alpha * trend), at);
                window.paint_path(hill, gpui::linear_gradient(180.0, stop(0.26, 0.0), stop(0.0, 1.0)));
            }
        }
        let places: Vec<_> = self.dots.iter().map(|dot| [dot.x, dot.y]).collect();
        let quiet = DynamicColor::SECONDARY_LABEL.hsla(look);
        if self.has_values {
            stroke(&places, 2.5, blue, at, window);
        } else {
            stroke(&places, 1.5, quiet.opacity(0.75 - 0.4 * trend), at, window);
        }
        stroke(&self.trend, 2.5, blue.opacity(trend), at, window);
        let radius = self.radius();
        for dot in &self.dots {
            if dots {
                let (hue, light) = dot_ink(dot.rating);
                let own = quad(dot.x - radius, dot.y - radius, 2.0 * radius, 2.0 * radius);
                if light < 1.0 {
                    window.paint_quad(
                        gpui::fill(own, DynamicColor::ELEVATED_SYSTEM_BACKGROUND.hsla(look)).corner_radii(px(radius)),
                    );
                }
                window.paint_quad(gpui::fill(own, hue.hsla(look).opacity(light)).corner_radii(px(radius)));
            }
            if self.has_values {
                text(
                    &format!("{:.1}", dot.rating).into(),
                    dot.x,
                    dot.y - radius - 20.0,
                    true,
                    DynamicColor::LABEL,
                    window,
                );
            }
        }
    }
}

/// The colour of a dot, and how much of it is seen. The second best are blue as well, and only lighter.
fn dot_ink(rating: f64) -> (DynamicColor, f32) {
    let (.., hue, _) = STEPS[step(rating)];
    (hue, if step(rating) == 1 { 0.62 } else { 1.0 })
}

fn stroke(places: &[[f32; 2]], wide: f32, ink: Hsla, at: impl Fn(f32, f32) -> Point<Pixels>, window: &mut Window) {
    if places.len() < 2 || ink.a <= 0.0 {
        return;
    }
    let mut path = PathBuilder::stroke(px(wide));
    curve(&mut path, places, at);
    if let Ok(path) = path.build() {
        window.paint_path(path, ink);
    }
}

/// How steep a curve through some places is at each, so that it never goes higher or lower than them.
fn slopes(places: &[[f32; 2]]) -> Vec<f32> {
    let steps: Vec<_> = places.windows(2).map(|two| (two[1][1] - two[0][1]) / (two[1][0] - two[0][0])).collect();
    (0..places.len())
        .map(|index| match (index.checked_sub(1).map(|before| steps[before]), steps.get(index)) {
            (Some(before), Some(&after)) if before * after > 0.0 => 2.0 * before * after / (before + after),
            (Some(_), Some(_)) => 0.0,
            (Some(only), None) | (None, Some(&only)) => only,
            (None, None) => 0.0,
        })
        .collect()
}

fn curve(path: &mut PathBuilder, places: &[[f32; 2]], at: impl Fn(f32, f32) -> Point<Pixels>) {
    let slopes = slopes(places);
    path.move_to(at(places[0][0], places[0][1]));
    for (index, two) in places.windows(2).enumerate() {
        let ([x, y], [to_x, to_y]) = (two[0], two[1]);
        let third = (to_x - x) / 3.0;
        path.cubic_bezier_to(
            at(to_x, to_y),
            at(x + third, y + slopes[index] * third),
            at(to_x - third, to_y - slopes[index + 1] * third),
        );
    }
}

/// What the mouse or the arrow keys are at on the line.
#[derive(Default)]
pub struct Pointer {
    at: Option<usize>,
    last: usize,
    bounds: Rc<Known<Bounds<Pixels>>>,
    /// How many there are, as long as the arrow keys are at the line.
    steered: Option<usize>,
}

impl Pointer {
    /// Goes to the next one with an arrow key. Returns whether there is one.
    pub fn walk(&mut self, key: &str, cx: &mut gpui::Context<Self>) -> bool {
        let Some(count) = self.steered else { return false };
        let next = match key {
            "left" => self.last.checked_sub(1),
            "right" => Some(self.last + 1).filter(|next| *next < count),
            _ => None,
        };
        let Some(next) = next else { return false };
        (self.at, self.last) = (None, next);
        cx.notify();
        true
    }

    fn point(&mut self, at: Option<usize>, cx: &mut gpui::Context<Self>) {
        if self.at == at {
            return;
        }
        self.at = at;
        self.last = at.unwrap_or(self.last);
        cx.notify();
    }
}

/// How much of its plates and ratings a look draws itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    Whole,
    /// Another look becomes this one, and the plates are on their way. What is in it can be clicked.
    Coming,
    /// This one becomes another look. Nothing in it can be clicked.
    Going,
}

/// Where the rating of an episode is written: the upper left corner of its line, and how wide and high that is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    at: [f32; 2],
    size: [f32; 2],
    /// 1 as a tile writes it, 0 as everything else does.
    large: f32,
    light: f32,
}

impl Mark {
    /// The same in a plate that went from `own` to the smaller `now`.
    fn within(self, own: [f32; 4], now: [f32; 4]) -> Self {
        let ratio = [now[2] / own[2].max(1.0), now[3] / own[3].max(1.0)];
        let size = self.size.map(|side| side * ratio[1]);
        let corner = |axis: usize| {
            let (from, to) = (own[axis] + own[axis + 2] / 2.0, now[axis] + now[axis + 2] / 2.0);
            let middle = self.at[axis] + self.size[axis] / 2.0;
            to + (middle - from) * ratio[axis] - size[axis] / 2.0
        };
        Self { at: [corner(0), corner(1)], size, ..self }
    }
}

/// Where an episode is in one look, and what it looks like there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    place: [f32; 4],
    radius: f32,
    fill: Hsla,
    /// How much of the ground of the sheet is below the fill.
    under: f32,
    light: f32,
    mark: Option<Mark>,
}

impl Spot {
    fn new(place: [f32; 4], radius: f32, fill: Hsla) -> Self {
        Self { place, radius, fill, under: 0.0, light: 1.0, mark: None }
    }

    /// The same with its rating written in the middle.
    fn marked(self, text: &Paragraph) -> Self {
        let [x, y, wide, high] = self.place;
        let size = [text.width() as f32, TextStyle::FOOTNOTE.line_height as f32];
        let at = [x + (wide - size[0]) / 2.0, y + (high - size[1]) / 2.0];
        Self { mark: Some(Mark { at, size, large: 0.0, light: 1.0 }), ..self }
    }
}

/// From one colour to another, through their mix and not around the wheel of hues.
fn blend(from: Hsla, to: Hsla, part: f32) -> Hsla {
    // A plate without a colour takes that of the other one.
    let (from, to) = match (from.a == 0.0, to.a == 0.0) {
        (true, _) => (to.opacity(0.0), to),
        (_, true) => (from, from.opacity(0.0)),
        _ => (from, to),
    };
    let (from, to) = (gpui::Rgba::from(from), gpui::Rgba::from(to));
    let mix = |from: f32, to: f32| from + (to - from) * part;
    gpui::Rgba { r: mix(from.r, to.r), g: mix(from.g, to.g), b: mix(from.b, to.b), a: mix(from.a, to.a) }.into()
}

/// Where each episode is in some pieces, from their upper left corner. All of those of a season are where its
/// average is.
fn spots(board: &Board, pieces: &[Piece], window: &Window, cx: &App) -> HashMap<SharedString, Spot> {
    let mut spots = HashMap::new();
    let fill = |cell: &Cell| color(ground(cell.rating), window, cx);
    for piece in pieces {
        let top = piece.top;
        match &piece.what {
            What::Cells { side, width, cells, .. } => {
                for (index, cell) in cells.iter().enumerate() {
                    let Some(cell) = cell else { continue };
                    let x = side + index as f32 * (width + CELL_GAP);
                    let is_bare = cell.is_ahead && cell.rating.is_none();
                    let fill = if is_bare { fill(cell).opacity(0.0) } else { fill(cell) };
                    let spot = Spot::new([x, top, *width, CELL], RADIUS, fill).marked(&cell.words(window)[0]);
                    spots.insert(cell.id.clone(), spot);
                }
            }
            What::Tiles { width, cells } => {
                for (index, cell) in cells.iter().enumerate() {
                    let x = index as f32 * (width + CELL_GAP);
                    let mut spot = Spot::new([x, top, *width, TILE[1]], 12.0, fill(cell));
                    // Below the line of the name and its gap, both in the middle of the tile.
                    let high = LARGE.line_height as f32;
                    let size = [cell.words(window)[2].width() as f32, high];
                    let at = [x + 12.0, top + (TILE[1] + 18.0 - high) / 2.0];
                    spot.mark = Some(Mark { at, size, large: 1.0, light: 1.0 });
                    spots.insert(cell.id.clone(), spot);
                }
            }
            What::Row(cell) => {
                let place = [0.0, top + (ROW - CELL) / 2.0, 44.0, CELL];
                spots.insert(cell.id.clone(), Spot::new(place, RADIUS, fill(cell)).marked(&cell.words(window)[0]));
            }
            What::Line(line) => {
                let radius = line.radius();
                for dot in &line.dots {
                    let (hue, light) = dot_ink(dot.rating);
                    let place = [dot.x - radius, top + dot.y - radius, 2.0 * radius, 2.0 * radius];
                    let under = if light < 1.0 { 1.0 } else { 0.0 };
                    let spot = Spot { under, ..Spot::new(place, radius, color(hue, window, cx).opacity(light)) };
                    let season = board.seasons.iter().filter(|season| season.number == dot.season);
                    let rated = season.flat_map(|season| &season.cells).filter(|cell| cell.rating.is_some());
                    for cell in dot.cell.iter().chain(rated.filter(|_| dot.cell.is_none())) {
                        spots.insert(cell.id.clone(), spot);
                    }
                }
            }
            What::Legend | What::Heads { .. } | What::Season { .. } => {}
        }
    }
    spots
}

/// An episode on its way from one look to another. It has no place in a look that does not show it.
struct Way {
    cell: Rc<Cell>,
    from: Option<Spot>,
    to: Option<Spot>,
}

impl Way {
    /// Where it is and what it looks like that far, and with so much seen of what only one look has.
    fn now(&self, part: f32, [going, coming]: [f32; 2]) -> Option<Spot> {
        let alone = |spot: Spot, seen: f32| Spot { light: spot.light * seen, ..spot };
        let (from, to) = match (self.from, self.to) {
            (Some(from), Some(to)) => (from, to),
            (Some(from), None) => return Some(alone(from, going)),
            (None, Some(to)) => return Some(alone(to, coming)),
            (None, None) => return None,
        };
        let mix = |from: f32, to: f32| from + (to - from) * part;
        let place = std::array::from_fn(|side| mix(from.place[side], to.place[side]));
        let mark = match (from.mark, to.mark) {
            (Some(one), Some(other)) => Some(Mark {
                at: [mix(one.at[0], other.at[0]), mix(one.at[1], other.at[1])],
                size: [mix(one.size[0], other.size[0]), mix(one.size[1], other.size[1])],
                large: mix(one.large, other.large),
                light: mix(one.light, other.light),
            }),
            // It is gone before its plate is too small for it.
            (Some(one), None) => {
                Some(Mark { light: one.light * (1.0 - 2.0 * part).max(0.0), ..one.within(from.place, place) })
            }
            (None, Some(other)) => {
                Some(Mark { light: other.light * (2.0 * part - 1.0).max(0.0), ..other.within(to.place, place) })
            }
            (None, None) => None,
        };
        Some(Spot {
            place,
            radius: mix(from.radius, to.radius),
            fill: blend(from.fill, to.fill, part),
            under: mix(from.under, to.under),
            light: mix(from.light, to.light),
            mark,
        })
    }
}

/// One look becoming another. Each episode goes from its place in the one to that in the other, while what only one
/// of them has fades.
pub struct Change {
    /// The look it comes from, laid out as it was.
    how: Ratings,
    pieces: Vec<Piece>,
    ways: Vec<Way>,
    part: Animated,
    last: Option<Instant>,
}

impl Change {
    /// The look `how` with its `pieces` becomes `now`. One that was on its way turns around, or goes on to a third
    /// look from where it is.
    pub fn new(
        was: Option<Self>,
        (how, pieces): (Ratings, Vec<Piece>),
        now: (Ratings, &[Piece]),
        board: &Board,
        window: &Window,
        cx: &App,
    ) -> Self {
        let to = spots(board, now.1, window, cx);
        let Some(was) = was else {
            let from = spots(board, &pieces, window, cx);
            return Self::between(board, &from, &to, how, pieces);
        };
        if was.how == now.0 {
            let ways = was.ways.into_iter().map(|way| Way { from: way.to, to: way.from, ..way }).collect();
            let part = Animated { value: 1.0 - was.part.value, velocity: -was.part.velocity, target: 1.0 };
            return Self { how, pieces, ways, part, last: was.last };
        }
        let (part, seen) = (was.part.value as f32, was.seen());
        let from = was.ways.iter().filter_map(|way| Some((way.cell.id.clone(), way.now(part, seen)?))).collect();
        let (how, pieces) = if part < 0.5 { (was.how, was.pieces) } else { (how, pieces) };
        Self::between(board, &from, &to, how, pieces)
    }

    fn between(
        board: &Board,
        from: &HashMap<SharedString, Spot>,
        to: &HashMap<SharedString, Spot>,
        how: Ratings,
        pieces: Vec<Piece>,
    ) -> Self {
        let cells = board.seasons.iter().flat_map(|season| &season.cells);
        let ways = cells.filter_map(|cell| {
            let (from, to) = (from.get(&cell.id).copied(), to.get(&cell.id).copied());
            (from.is_some() || to.is_some()).then(|| Way { cell: cell.clone(), from, to })
        });
        Self { how, pieces, ways: ways.collect(), part: Animated { target: 1.0, ..Animated::at(0.0) }, last: None }
    }

    /// The look it comes from.
    pub fn before(&self) -> (Ratings, &[Piece]) {
        (self.how, &self.pieces)
    }

    /// How much is seen of what only the look it comes from has, and of what only the one it goes to has. The line,
    /// the axes and the words come when the episodes are nearly there.
    pub fn seen(&self) -> [f32; 2] {
        let part = self.part.value as f32;
        [(1.0 - part / 0.4).clamp(0.0, 1.0), ((part - 0.6) / 0.4).clamp(0.0, 1.0)]
    }

    /// Goes on. Returns whether it is still on its way.
    pub fn advance(&mut self, window: &mut Window, cx: &App) -> bool {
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

    /// The plates and the ratings of the episodes on their way that are seen between `low` and `high` at one end
    /// of it, from the top of the pieces.
    pub fn flight(&self, [low, high]: [f32; 2], window: &Window) -> impl IntoElement + use<> {
        let (part, seen) = (self.part.value as f32, self.seen());
        let is_in =
            |spot: Option<Spot>| spot.is_some_and(|spot| spot.place[1] < high && spot.place[1] + spot.place[3] > low);
        let flying: Vec<_> = self
            .ways
            .iter()
            .filter(|way| is_in(way.from) || is_in(way.to))
            .filter_map(|way| Some((way.now(part, seen)?, way.cell.clone(), way.cell.words(window))))
            .collect();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let look = appearance(window, cx);
                let ground = DynamicColor::ELEVATED_SYSTEM_BACKGROUND.hsla(look);
                let marks = Layer::new();
                for (spot, cell, words) in &flying {
                    if spot.light <= 0.0 {
                        continue;
                    }
                    let [x, y, wide, high] = spot.place;
                    let own = Bounds::new(bounds.origin + point(px(x), px(y)), gpui::size(px(wide), px(high)));
                    if spot.under > 0.0 {
                        window.paint_quad(
                            gpui::fill(own, ground.opacity(spot.under * spot.light)).corner_radii(px(spot.radius)),
                        );
                    }
                    window.paint_quad(gpui::fill(own, spot.fill.opacity(spot.light)).corner_radii(px(spot.radius)));
                    let Some(mark) = spot.mark.filter(|mark| mark.light * spot.light > 0.0) else { continue };
                    let ink = if cell.rating.is_some() { DynamicColor::LABEL } else { DynamicColor::SECONDARY_LABEL };
                    // The large one of a tile and the small one of the others cross on the way.
                    let small = TextStyle::FOOTNOTE.line_height;
                    for (text, light, high) in
                        [(&words[0], 1.0 - mark.large, small), (&words[2], mark.large, LARGE.line_height)]
                    {
                        let light = mark.light * spot.light * light;
                        if light <= 0.0 {
                            continue;
                        }
                        let glyphs = text.glyphs(0.0, text.baseline_in_line(), text.width(), Alignment::Leading);
                        let layer = fine_text_layer(glyphs, ink.resolve(look));
                        layer.set_opacity(f64::from(light));
                        let [left, top] = mark.at.map(f64::from);
                        let scale = f64::from(mark.size[1]) / high;
                        layer.set_transform(Affine::translation(left, top).after(Affine::scale(scale, scale)));
                        marks.add_sublayer(&layer);
                    }
                }
                uiui::paint(&marks, bounds.origin, window.content_mask().bounds, window);
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(episodes: &[(u32, u32, &str)]) -> Board {
        let videos: Vec<_> = episodes
            .iter()
            .map(|(season, episode, rating)| {
                serde_json::json!({ "id": format!("{season}:{episode}"), "title": "", "season": season, "episode": episode, "rating": rating })
            })
            .collect();
        let meta: Meta =
            serde_json::from_value(serde_json::json!({ "id": "tt1", "type": "series", "name": "", "videos": videos }))
                .unwrap();
        Board::new(&meta, &Votes::from([((1, 2), 1234)]))
    }

    fn some() -> Board {
        let first = (1..=5).map(|episode| (1, episode, "8.0"));
        let others = [(2, 1, "0"), (3, 2, "9.0"), (3, 1, "7.0"), (3, 3, ""), (0, 1, "6.1")];
        board(&first.chain(others).collect::<Vec<_>>())
    }

    fn heads(pieces: &[Piece]) -> Vec<Vec<&str>> {
        let heads = pieces.iter().filter_map(|piece| match &piece.what {
            What::Heads { heads, .. } => Some(heads.iter().map(|(name, _)| name.as_ref()).collect()),
            _ => None,
        });
        heads.collect()
    }

    #[test]
    fn seasons_nobody_rated_are_not_there_and_the_specials_are_last() {
        let board = some();
        let seasons: Vec<_> =
            board.seasons.iter().map(|season| (season.number, season.mean, season.cells.len())).collect();
        assert_eq!(
            seasons,
            [(1, 8.0, 5), (3, 8.0, 3), (0, 6.1, 1)],
            "one without a rating is still an episode of its season"
        );
        assert_eq!(board.seasons[0].cells[1].votes, Some(1234));
        assert_eq!(board.seasons[1].cells[0].rating, Some(7.0), "in their order");
    }

    #[test]
    fn a_table_goes_on_below_when_it_is_too_wide() {
        let how = Ratings::default();
        let wide = pieces(&some(), how, None, 624.0).0;
        assert_eq!(heads(&wide), [vec!["S1", "S3", "SP"]]);
        assert_eq!(
            wide.iter().filter(|piece| matches!(piece.what, What::Cells { .. })).count(),
            5,
            "as many as the longest season has"
        );
        let narrow = pieces(&some(), how, None, EPISODES + 2.0 * (NARROW + CELL_GAP)).0;
        assert_eq!(heads(&narrow), [vec!["S1", "S3"], vec!["SP"]]);
        let rows = Ratings { has_rows: true, ..how };
        assert_eq!(heads(&pieces(&some(), rows, None, 624.0).0)[0], ["E1", "E2", "E3", "E4", "E5"]);
        let narrow = pieces(&some(), rows, None, SEASONS + 3.0 * (NARROW + CELL_GAP)).0;
        let names = narrow.iter().filter_map(|piece| match &piece.what {
            What::Cells { name, cells, .. } => Some((name.as_ref().map(|(name, _)| name.to_string()), cells.len())),
            _ => None,
        });
        let name = |name: &str| Some(name.to_owned());
        assert_eq!(
            names.collect::<Vec<_>>(),
            [(name("Season 1"), 3), (None, 2), (name("Season 3"), 3), (name("Specials"), 1)]
        );
    }

    #[test]
    fn nothing_lies_over_anything_else_in_any_of_them() {
        for chart in [Chart::Grid, Chart::Tiles, Chart::Timeline, Chart::List] {
            for (has_rows, room) in [(false, 624.0), (true, 624.0), (true, 200.0), (false, 130.0)] {
                let (pieces, height) =
                    pieces(&some(), Ratings { chart, has_rows, ..Ratings::default() }, Some(3), room);
                assert!(pieces.windows(2).all(|two| two[1].top >= two[0].top + two[0].height), "{chart:?}");
                assert_eq!(height, pieces.last().map(|last| last.top + last.height).unwrap());
            }
        }
        assert!(pieces(&board(&[(1, 1, "")]), Ratings::default(), None, 624.0).0.is_empty());
    }

    #[test]
    fn the_line_leaves_out_what_has_no_rating_and_the_specials() {
        let line = Line::new(&some(), false, 624.0);
        assert_eq!(line.dots.iter().map(|dot| dot.rating).collect::<Vec<_>>(), [8.0, 8.0, 8.0, 8.0, 8.0, 7.0, 9.0]);
        assert_eq!(line.bands.iter().map(|(.., name)| name.as_ref()).collect::<Vec<_>>(), ["S1", "S3"]);
        assert!(line.dots.windows(2).all(|two| two[0].x < two[1].x));
        assert!(line.dots[6].y < line.dots[0].y && line.dots[0].y < line.dots[5].y, "the better, the higher");
        for (index, dot) in line.dots.iter().enumerate() {
            assert_eq!(line.near(dot.x), Some(index));
        }
        assert_eq!((line.near(-50.0), line.near(9000.0)), (Some(0), Some(6)));
        let seasons = Line::new(&some(), true, 624.0);
        assert_eq!(seasons.dots.iter().map(|dot| dot.rating).collect::<Vec<_>>(), [8.0, 8.0]);
        assert!(seasons.trend.is_empty(), "two of them are no trend");
    }

    #[test]
    fn a_curve_never_goes_higher_than_its_places() {
        let slopes = slopes(&[[0.0, 1.0], [1.0, 5.0], [2.0, 5.0], [3.0, 2.0], [4.0, 0.0]]);
        assert_eq!([slopes[1], slopes[2]], [0.0, 0.0], "it is level at the top");
        assert!(slopes[0] > 0.0 && slopes[3] < 0.0);
    }

    #[test]
    fn an_episode_that_turns_around_is_where_it_was() {
        let ink = gpui::hsla(0.6, 0.8, 0.5, 0.4);
        let mark = Mark { at: [70.0, 107.0], size: [32.0, 18.0], large: 0.0, light: 1.0 };
        let cell = Spot { mark: Some(mark), ..Spot::new([40.0, 100.0, 92.0, CELL], RADIUS, ink) };
        let dot = Spot { under: 1.0, ..Spot::new([300.0, 20.0, 9.0, 9.0], 4.5, ink.opacity(2.0)) };
        let cell_of = some().seasons[0].cells[0].clone();
        let there = Way { cell: cell_of.clone(), from: Some(cell), to: Some(dot) };
        let back = Way { cell: cell_of, from: Some(dot), to: Some(cell) };
        for part in [0.0, 0.3, 0.5, 0.8, 1.0] {
            let seen = |part: f32| [(1.0 - part / 0.4).clamp(0.0, 1.0), ((part - 0.6) / 0.4).clamp(0.0, 1.0)];
            let (one, other) = (there.now(part, seen(part)).unwrap(), back.now(1.0 - part, seen(1.0 - part)).unwrap());
            for side in 0..4 {
                assert!((one.place[side] - other.place[side]).abs() < 1e-3, "{part}");
            }
            assert!((one.mark.unwrap().light - other.mark.unwrap().light).abs() < 1e-3);
        }
        let middle = there.now(0.25, [0.4, 0.0]).unwrap();
        let mark = middle.mark.unwrap();
        let center = |at: f32, size: f32| at + size / 2.0;
        assert!((center(mark.at[0], mark.size[0]) - center(middle.place[0], middle.place[2])).abs() < 1e-3);
        assert!(mark.size[1] < TextStyle::FOOTNOTE.line_height as f32, "its rating gets smaller with it");
    }

    #[test]
    fn votes_are_told_in_a_few_letters() {
        assert_eq!(
            [0, 999, 1_000, 1_234, 99_940, 123_456, 999_600, 2_500_000].map(short),
            ["0", "999", "1K", "1.2K", "99.9K", "123K", "1M", "2.5M"]
        );
    }

    #[test]
    fn the_menu_changes_one_thing_at_a_time() {
        let now = Ratings::default();
        assert_eq!(chosen(now, "chart list"), Some(Ratings { chart: Chart::List, ..now }));
        assert_eq!(chosen(now, "chart rows"), Some(Ratings { has_rows: true, ..now }));
        assert_eq!(chosen(now, "chart trend"), Some(Ratings { has_trend: false, ..now }));
        assert_eq!(chosen(now, "look list"), None);
        for (index, (chart, ..)) in CHARTS.iter().enumerate() {
            assert_eq!(*chart as usize, index);
        }
    }
}
