//! The one card of the app. Films, shows, anime, episodes to go on with and genres all look like this.

use crate::badges;
use crate::design::{
    CARD_INSET, CARD_RADIUS, HEADER_INSET, HEADER_LOGO, HEADLINE, NAME_DROP, PAGE_TITLE, SHEET_INSET, SMALL_HEADLINE,
    begin, fade, header, paragraph, plate, rounded, text_at,
};
use crate::steer::Spot;
use crate::store::{Shown, Store};
use gpui::{
    App, Bounds, Div, ElementId, Entity, Global, MouseButton, Pixels, SharedString, Stateful, Task, WeakEntity, Window,
    canvas, div, prelude::*, px,
};
use polarity_backend::badges::Badge;
use polarity_backend::calendar::until_second;
use polarity_backend::pictures::Fit;
use polarity_backend::title::Title;
use polarity_backend::words::joined;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use uiui::animation::{Animated, Spring, ease};
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::{opens, travels};
use uiui::geometry::{Affine, Point, Rect, Size, point as at, rect, size};
use uiui::glass::Appearance;
use uiui::layer::{Contents, CornerCurve, Layer, Shadow, ShadowPlacement};
use uiui::text::{Paragraph, TextStyle};
use uiui::{Symbol, Zoom};

/// How much a card grows below the mouse, and how far around it one sees its shadow then.
const GROWTH: f64 = 0.04;
pub const SHADOW: f32 = 50.0;
/// How much smaller a card is that was chosen among others.
const CHOSEN: f64 = 0.06;
const FADE: f64 = 0.28;
/// How long a logo may take before the name is written instead.
const LOGO_PATIENCE: Duration = Duration::from_millis(900);
/// How long hover must last before prefetching header-sized art and logo.
const PREFETCH_DELAY: Duration = Duration::from_millis(120);
/// How many `Cards` insertions trigger pruning dead/empty map entries.
const CARDS_PRUNE_EVERY: usize = 64;
/// What was not drawn for this long is not on the page any more.
const GONE: Duration = Duration::from_millis(1500);
/// Cards narrower than this have smaller words on them.
const NARROW: f64 = 230.0;
/// How long the bar is that shows how much was seen, beside words.
const SEEN: f64 = 34.0;
pub const POSTER_RADIUS: f64 = 8.0;
/// How much of a card the words take beside a few posters.
const WORDS: f64 = 0.45;
/// How much of a card its logo takes at most.
const LOGO: [f64; 2] = [0.58, 0.36];

/// How a card is seen that has become smaller, up to a picture beside some words.
#[derive(Clone, Copy, Debug)]
pub struct Small {
    /// Of its own size.
    pub part: f64,
    /// Its corners, as they are seen.
    pub radius: f64,
    /// How much of what stands on it is gone, from 0 to 1.
    pub quiet: f64,
    /// How far to the right it can be pressed.
    pub reach: f32,
}

#[derive(Clone, Default)]
pub struct Face {
    pub art: Vec<String>,
    pub logo: Option<String>,
    /// Somebody still finds out whether there is a logo.
    pub logo_may_come: bool,
    pub name: SharedString,
    /// A few words below the name, such as an episode.
    pub line: Option<SharedString>,
    /// How much of it was seen.
    pub progress: Option<f64>,
    /// It was seen to its end.
    pub is_watched: bool,
    /// It is not out yet.
    pub is_ahead: bool,
    /// Its picture is out of focus, as it could tell too much.
    pub is_dim: bool,
    /// Its words stand beside it, so there are none on it.
    pub is_bare: bool,
    /// Its name is on its way to somewhere else, or back from there, so it is not written on it.
    pub name_is_away: bool,
    /// Whether it is chosen, while some of the cards can be.
    pub pick: Option<bool>,
    /// The posters that lie on it like cards in a hand, the first one in front. Each can be had at some addresses.
    pub fan: Option<Vec<Vec<String>>>,
    /// For cards without a picture of their own.
    pub colors: Option<[Color; 2]>,
    /// Whom to ask about while somebody points at it.
    pub title: Option<Rc<Title>>,
    /// What it tells without being asked.
    pub tells: Option<Badge>,
    pub small: Option<Small>,
}

impl Face {
    pub fn of(title: &Rc<Title>, store: &Entity<Store>, cx: &mut App) -> Self {
        let logo_may_come = store.update(cx, |store, cx| store.look_up(title, cx));
        // A catalog note can also explain why this title was suggested.
        let airs = title.airs.filter(|_| store.read(cx).backend.with_memory(|memory| memory.shows_countdowns));
        let line = match (&title.note, airs.and_then(until_second)) {
            (Some(note), Some(until)) => Some(joined(&[note.as_str(), &until], " · ").into()),
            (note, until) => note.clone().or(until).map(Into::into),
        };
        Self {
            art: title.wide.clone(),
            logo: title.logo.clone(),
            logo_may_come,
            name: title.name.clone().into(),
            line,
            progress: None,
            is_watched: false,
            is_ahead: false,
            is_dim: false,
            is_bare: false,
            name_is_away: false,
            pick: None,
            fan: None,
            colors: None,
            title: Some(title.clone()),
            tells: None,
            small: None,
        }
    }

    /// Whether there is room for a badge, and nothing else is told there.
    fn may_tell(&self) -> bool {
        let is_plain = self.progress.is_none() && self.fan.is_none() && self.pick.is_none();
        is_plain && !self.is_watched && !self.is_ahead
    }
}

/// All cards on the page, so that a film finds the one it came out of.
#[derive(Default)]
struct Cards {
    map: HashMap<ElementId, Vec<WeakEntity<Feel>>>,
    adds: usize,
}

impl Global for Cards {}

/// The card with this id that was pressed last, as long as it is seen.
fn find(id: &ElementId, window: &Window, cx: &App) -> Option<Entity<Feel>> {
    let feels = cx.try_global::<Cards>()?.map.get(id)?.iter().filter_map(WeakEntity::upgrade);
    feels.filter(|feel| place(feel, cx).is_some_and(|at| is_in(at, window))).max_by_key(|feel| feel.read(cx).used)
}

/// What a sheet grows out of that is about the card with this id, which was pressed last. The sheet opens in the
/// middle when the card is not seen any more.
pub fn zoom_of(id: &ElementId, window: &Window, cx: &App) -> Zoom {
    let pressed = find(id, window, cx).filter(|feel| feel.read(cx).used.is_some());
    let grown = pressed.and_then(|feel| {
        let picture = feel.read(cx).picture.as_ref()?.upgrade()?;
        Some(zoom(&feel, &picture, window, cx))
    });
    grown.unwrap_or_else(Zoom::in_place)
}

/// A card that is taken off the page.
pub struct Taken {
    feel: Entity<Feel>,
    pub extent: Size,
    /// All of it, in its own points.
    pub picture: Layer,
    /// The check mark on it.
    pub mark: Option<Layer>,
}

impl Taken {
    pub fn of(id: &ElementId, window: &Window, cx: &App) -> Option<Self> {
        let feel = find(id, window, cx)?;
        let picture = feel.read(cx).picture.as_ref()?.upgrade()?;
        let Drawn { layer, mark, .. } = draw(&picture, 0.0, CARD_RADIUS, 0.0, window, cx);
        layer.set_transform(Affine::IDENTITY);
        Some(Self { feel, extent: picture.extent, picture: layer, mark })
    }

    /// Where it is on the page, also when the page below was not drawn for a while.
    pub fn place(&self, cx: &App) -> Bounds<Pixels> {
        self.feel.read(cx).bounds(cx)
    }

    /// Hides it on the page, or shows it again.
    pub fn lend(&self, lent: bool, cx: &mut App) {
        lend(&self.feel, lent, cx);
    }
}

fn lend(feel: &Entity<Feel>, lent: bool, cx: &mut App) {
    feel.update(cx, |feel, cx| {
        if feel.lent != lent {
            feel.lent = lent;
            cx.notify();
        }
    });
}

/// The name written on a card, for the same name somewhere else to come out of or to go into.
#[derive(Clone)]
pub struct Written {
    feel: Entity<Feel>,
    extent: Size,
    /// Where the lower left corner of its last line is on the card.
    corner: Point,
    pub style: TextStyle,
    pub ink: Color,
}

impl Written {
    /// The name on the card with this id that was pressed last, as long as it is seen.
    pub fn of(id: &ElementId, window: &Window, cx: &App) -> Option<Self> {
        let feel = find(id, window, cx)?;
        let picture = feel.read(cx).picture.as_ref()?.upgrade()?;
        let corner = draw(&picture, 0.0, CARD_RADIUS, 0.0, window, cx).corner;
        let style = if picture.extent.width < NARROW { SMALL_HEADLINE } else { HEADLINE };
        let on_picture = picture.art.as_ref().is_some_and(|(_, shown)| *shown > 0.4) || picture.face.colors.is_some();
        let ink =
            if on_picture { Color::WHITE } else { DynamicColor::LABEL.resolve(crate::design::appearance(window, cx)) };
        Some(Self { feel, extent: picture.extent, corner, style, ink })
    }

    /// Where the lower left corner of its last line is in the window, and how much larger the card is seen than it is.
    pub fn place(&self, cx: &App) -> Option<(gpui::Point<Pixels>, f64)> {
        let at = place(&self.feel, cx)?;
        let part = f64::from(f32::from(at.size.width)) / self.extent.width;
        let corner = gpui::point(px((self.corner.x * part) as f32), px((self.corner.y * part) as f32));
        Some((at.origin + corner, part))
    }
}

/// A card that something else stands for while that is on its way.
pub struct Origin {
    id: ElementId,
    feel: Entity<Feel>,
    /// Where it was at first.
    at: Bounds<Pixels>,
    pub extent: Size,
    pub art: Option<Rc<uiui::layer::ImageData>>,
    /// All of it besides its logo.
    pub face: Layer,
    /// Where its logo is on it.
    pub mark: Option<Rect>,
}

impl Origin {
    /// The card with this id that was pressed last, as long as it is seen.
    pub fn of(id: &ElementId, window: &Window, cx: &App) -> Option<Self> {
        let feel = find(id, window, cx)?;
        let picture = feel.read(cx).picture.as_ref()?.upgrade()?;
        let Drawn { face, corner, .. } = draw(&picture, 0.0, CARD_RADIUS, 0.0, window, cx);
        face.remove_from_superlayer();
        let extent = picture.extent;
        let mark = picture.logo.as_ref().map(|(data, _)| {
            let own = logo_size(data, [extent.width * LOGO[0], extent.height * LOGO[1]], window);
            rect(corner.x, corner.y - own.height, own.width, own.height)
        });
        let art = picture.art.as_ref().map(|(data, _)| data.clone());
        Some(Self { id: id.clone(), at: place(&feel, cx)?, feel, extent, art, face, mark })
    }

    /// Where it is now, or `None` if it is not on the page.
    pub fn place(&self, cx: &App) -> Option<Bounds<Pixels>> {
        place(&self.feel, cx)
    }

    /// Looks for it on a page that is there again. Returns whether it is.
    pub fn find(&mut self, window: &Window, cx: &App) -> bool {
        let Some(feels) = cx.try_global::<Cards>().and_then(|cards| cards.map.get(&self.id)) else { return false };
        let far =
            |at: Bounds<Pixels>| (at.origin.y - self.at.origin.y).abs() + (at.origin.x - self.at.origin.x).abs() * 0.1;
        let seen = feels.iter().filter_map(WeakEntity::upgrade).filter_map(|feel| {
            let at = place(&feel, cx).filter(|at| is_in(*at, window))?;
            Some((far(at), feel))
        });
        let Some((_, feel)) = seen.min_by(|one, other| f32::from(one.0).total_cmp(&f32::from(other.0))) else {
            return false;
        };
        self.feel = feel;
        true
    }

    /// Hides it, or shows it again.
    pub fn lend(&self, lent: bool, cx: &mut App) {
        lend(&self.feel, lent, cx);
    }
}

fn is_in(at: Bounds<Pixels>, window: &Window) -> bool {
    Bounds::new(Default::default(), window.viewport_size()).contains(&at.center())
}

/// Where a card is with how much it has grown, if it is drawn.
fn place(feel: &Entity<Feel>, cx: &App) -> Option<Bounds<Pixels>> {
    let feel = feel.read(cx);
    let is_there =
        feel.asked.is_some_and(|asked| cx.background_executor().now().saturating_duration_since(asked) < GONE);
    is_there.then(|| feel.bounds(cx)).filter(|place| !place.is_empty())
}

/// How large a card is drawn.
fn part(growth: f64, chosen: f64) -> f64 {
    1.0 + GROWTH * growth - CHOSEN * chosen
}

struct ShapedText {
    text: SharedString,
    width_bits: u64,
    lines: usize,
    style: TextStyle,
    scale_bits: u32,
    paragraph: Rc<Paragraph>,
}

impl ShapedText {
    fn get_or_shape(
        slot: &mut Option<Self>,
        text: &SharedString,
        style: TextStyle,
        width: f64,
        lines: usize,
        window: &Window,
    ) -> Rc<Paragraph> {
        let (width_bits, scale_bits) = (width.to_bits(), crate::design::lettering(window));
        if let Some(cached) = slot.as_ref()
            && cached.text == *text
            && cached.width_bits == width_bits
            && cached.lines == lines
            && cached.style == style
            && cached.scale_bits == scale_bits
        {
            return cached.paragraph.clone();
        }
        let shaped = Rc::new(paragraph(text, style, width, lines, window));
        *slot = Some(Self { text: text.clone(), width_bits, lines, style, scale_bits, paragraph: shaped.clone() });
        shaped
    }
}

struct CachedPicture {
    extent: Size,
    art: Option<(Weak<uiui::layer::ImageData>, f64)>,
    logo: Option<(Weak<uiui::layer::ImageData>, f64)>,
    fan: Vec<Option<(Weak<uiui::layer::ImageData>, f64)>>,
    face: Face,
    named: f64,
    seen: [f64; 4],
    badge: Option<(Badge, f64)>,
}

impl CachedPicture {
    fn from_picture(picture: &Picture) -> Self {
        let weak = |entry: &Option<(Rc<uiui::layer::ImageData>, f64)>| {
            entry.as_ref().map(|(data, opacity)| (Rc::downgrade(data), *opacity))
        };
        Self {
            extent: picture.extent,
            art: weak(&picture.art),
            logo: weak(&picture.logo),
            fan: picture.fan.iter().map(weak).collect(),
            face: picture.face.clone(),
            named: picture.named,
            seen: picture.seen,
            badge: picture.badge,
        }
    }

    fn upgrade(&self) -> Option<Picture> {
        let art = match &self.art {
            Some((data, opacity)) => Some((data.upgrade()?, *opacity)),
            None => None,
        };
        let logo = match &self.logo {
            Some((data, opacity)) => Some((data.upgrade()?, *opacity)),
            None => None,
        };
        let mut fan = Vec::with_capacity(self.fan.len());
        for item in &self.fan {
            match item {
                Some((data, opacity)) => fan.push(Some((data.upgrade()?, *opacity))),
                None => fan.push(None),
            }
        }
        Some(Picture {
            extent: self.extent,
            art,
            logo,
            fan,
            face: self.face.clone(),
            was_below: None,
            named: self.named,
            seen: self.seen,
            badge: self.badge,
            line_shaped: None,
            name_shaped: None,
        })
    }
}

struct Feel {
    spot: Entity<Spot>,
    /// What stands at its lower edge now, what stood there before, and since when that changed.
    below: Option<Below>,
    was_below: Option<(Below, Instant)>,
    growth: Animated,
    pressed: bool,
    hovered: bool,
    at: Option<Instant>,
    /// Since when it waits for a logo.
    waits: Option<Instant>,
    /// Single pending logo-patience timer.
    patience: Option<Task<()>>,
    /// Debounce timer for header-sized hover prefetch.
    prefetch: Option<Task<()>>,
    prefetch_ready: bool,
    prefetched: bool,
    /// When it was last asked for.
    asked: Option<Instant>,
    /// A sheet stands for it, so there is nothing to see here.
    lent: bool,
    /// When its name was first written, as there is no logo or not yet.
    written: Option<Instant>,
    /// How far it is seen, and whether to its end, which may change while somebody looks. Then whether it can
    /// be chosen, and whether it is.
    seen: Option<[Animated; 4]>,
    /// What it tells while somebody points at it, and how much of that is seen.
    badge: Option<Badge>,
    told: Animated,
    /// Weak reference to what was drawn last so evicted images can be freed.
    picture: Option<CachedPicture>,
    /// Memoized shaped paragraphs for the card's line and title.
    line_text: Option<ShapedText>,
    name_text: Option<ShapedText>,
    /// When somebody last pressed it.
    used: Option<Instant>,
}

/// The words at the lower edge of a card, and how much was seen.
#[derive(Clone)]
struct Below {
    line: Option<SharedString>,
    progress: Option<f64>,
}

impl Below {
    fn is_like(&self, other: &Self) -> bool {
        self.line == other.line && self.progress.is_some() == other.progress.is_some()
    }
}

impl Feel {
    /// Takes note of what is at the lower edge. Returns what was there before and how far it has gone.
    fn turn_below(&mut self, below: Below, still: bool, now: Instant) -> Option<(Below, f64)> {
        let before = self.below.replace(below);
        if let (Some(before), Some(below)) = (before, &self.below)
            && !still
            && !before.is_like(below)
        {
            self.was_below = Some((before, now));
        }
        let gone = self.was_below.as_ref().map(|(before, since)| (before.clone(), arrived(*since, now)));
        let gone = gone.filter(|(_, part)| *part < 1.0);
        if gone.is_none() {
            self.was_below = None;
        }
        gone
    }

    fn new(cx: &mut gpui::Context<Self>) -> Self {
        Self {
            spot: Spot::new(cx),
            below: None,
            was_below: None,
            growth: Animated::default(),
            pressed: false,
            hovered: false,
            at: None,
            waits: None,
            patience: None,
            prefetch: None,
            prefetch_ready: false,
            prefetched: false,
            asked: None,
            lent: false,
            written: None,
            seen: None,
            badge: None,
            told: Animated::default(),
            picture: None,
            line_text: None,
            name_text: None,
            used: None,
        }
    }

    fn aim(&mut self) {
        self.growth.target = match (self.hovered, self.pressed) {
            (_, true) => 0.25,
            (true, false) => 1.0,
            (false, false) => 0.0,
        };
    }

    fn bounds(&self, cx: &App) -> Bounds<Pixels> {
        let own = self.spot.read(cx).place;
        let part = part(self.growth.value, self.seen.map_or(0.0, |seen| seen[3].value)) as f32;
        let size = own.size.map(|side| side * part);
        Bounds { origin: own.center() - gpui::point(size.width / 2.0, size.height / 2.0), size }
    }

    /// Goes on to `seen`, see [`Picture::seen`].
    fn advance(&mut self, now: Instant, seen: [f64; 4], still: bool) -> bool {
        let time = self.at.map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64().min(0.05));
        let is_gone = self.asked.is_none_or(|asked| now.saturating_duration_since(asked) > GONE);
        if still || is_gone {
            self.seen = None;
        }
        let ways = self.seen.get_or_insert(seen.map(Animated::at));
        for (index, (way, seen)) in ways.iter_mut().zip(seen).enumerate() {
            way.target = seen;
            way.advance(if index < 2 { travels() } else { opens() }, time);
        }
        let changes = ways.iter_mut().fold(false, |goes_on, way| way.settle(0.002, 0.02) | goes_on);
        if still {
            self.growth.set(0.0);
        }
        self.growth.advance(Spring::from_response(0.32, 0.86), time);
        if still {
            self.told.set(self.told.target);
        }
        self.told.advance(opens(), time);
        let moves = self.growth.settle(0.002, 0.02) | self.told.settle(0.002, 0.02) | changes;
        self.at = moves.then_some(now);
        moves
    }
}

/// The card for a sheet to grow out of.
fn zoom(feel: &Entity<Feel>, picture: &Picture, window: &Window, cx: &App) -> Zoom {
    let (place, lend) = (feel.clone(), feel.clone());
    // The sheet has corners of its own for it.
    let Drawn { layer, face, name, corner, .. } = draw(picture, 0.0, 0.0, 0.0, window, cx);
    // In the points of the card, which is seen this much larger on the sheet.
    let header = header(window);
    let larger = header.width / picture.extent.width;
    let lower = if picture.logo.is_some() { HEADER_INSET } else { HEADER_INSET - NAME_DROP };
    let to = at(begin(SHEET_INSET.into(), 0.0, header.width) / larger, (header.height - lower) / larger);
    let [begins, ends] = match &picture.logo {
        Some((data, _)) => {
            let own = logo_size(data, [picture.extent.width * LOGO[0], picture.extent.height * LOGO[1]], window);
            [1.0, logo_size(data, HEADER_LOGO, window).width / own.width / larger]
        }
        // Its words stand beside it, and the sheet has its name only at its top.
        None if picture.face.is_bare => [1.0, 1.0],
        None => {
            // From here on it is written in the letters of the sheet.
            let room = header.width - 2.0 * f64::from(SHEET_INSET);
            let text = paragraph(&picture.face.name, PAGE_TITLE, room, 2, window);
            let top = corner.y - text.line_count() as f64 * PAGE_TITLE.line_height;
            name.sublayers().iter().for_each(Layer::remove_from_superlayer);
            let left = if gpui::is_right_to_left() { corner.x - text.width() } else { corner.x };
            name.add_sublayer(&text_at(&text, left, top, Color::WHITE, window));
            [HEADLINE.size / PAGE_TITLE.size, 1.0 / larger]
        }
    };
    let carried = name.clone();
    Zoom::new(
        layer,
        CARD_RADIUS,
        move |cx| self::place(&place, cx),
        move |lent, cx| {
            lend.update(cx, |feel, cx| {
                feel.lent = lent;
                cx.notify();
            })
        },
    )
    .following(move |way, shown, scrolled| {
        face.set_opacity(shown);
        let mix = |from: f64, to: f64| from + (to - from) * way;
        let part = mix(begins, ends);
        name.set_transform(Affine::scale(part, part));
        name.set_position(at(
            mix(corner.x, to.x) - corner.x * part,
            mix(corner.y, to.y - scrolled / larger) - corner.y * part,
        ));
    })
    .carrying(&carried)
}

/// What a sheet grows out of that is about the card with this id, when something beside it was pressed, such as
/// the line it is on. The sheet opens in the middle when the card is not seen.
pub fn zoom_beside(id: &ElementId, window: &Window, cx: &App) -> Zoom {
    let grown = find(id, window, cx).and_then(|feel| {
        let picture = feel.read(cx).picture.as_ref()?.upgrade()?;
        Some(zoom(&feel, &picture, window, cx))
    });
    grown.unwrap_or_else(Zoom::in_place)
}

/// How large a logo is that has to fit into some room.
fn logo_size(data: &uiui::layer::ImageData, room: [f64; 2], window: &Window) -> Size {
    let scale = f64::from(window.scale_factor());
    let own = size(f64::from(data.width) / scale, f64::from(data.height) / scale);
    let fits = (room[0] / own.width).min(room[1] / own.height);
    size(own.width * fits, own.height * fits)
}

/// Where the front one of a few posters is on a card, beside the words.
fn poster(extent: Size) -> Rect {
    let height = extent.height * 0.76;
    let width = height / 1.5;
    rect(extent.width * 0.71 - width / 2.0, (extent.height - height) / 2.0 + extent.height * 0.02, width, height)
}

/// Posters one upon another. The more the card has grown, the wider they are spread. Where there is none, its
/// place is seen.
pub fn hand(
    posters: &[Option<(Rc<uiui::layer::ImageData>, f64)>],
    front: Rect,
    growth: f64,
    appearance: Appearance,
) -> Layer {
    let all = Layer::new();
    // How far to the side, how far turned in degrees, and how large.
    let places: &[[f64; 3]] = match posters.len() {
        1 => &[[0.0, 0.0, 1.0]],
        2 => &[[0.12, 3.0, 1.0], [-0.24, -7.0, 0.92]],
        _ => &[[0.0, 0.0, 1.0], [-0.28, -9.0, 0.9], [0.28, 9.0, 0.9]],
    };
    let growth = growth.clamp(0.0, 1.2);
    for (index, [side, turned, part]) in places.iter().enumerate().rev() {
        let card = Layer::new();
        card.set_bounds(Rect::from_size(front.size));
        // They turn around where a hand would hold them.
        card.set_anchor_point(at(0.5, 1.0));
        let up = if index == 0 { 0.03 * growth * front.size.height } else { 0.0 };
        card.set_position(at(front.center().x + side * front.size.width * (1.0 + 0.16 * growth), front.max_y() - up));
        let turn = Affine::rotation((turned * (1.0 + 0.3 * growth)).to_radians());
        card.set_transform(turn.after(Affine::scale(*part, *part)));
        card.set_corner_radius(POSTER_RADIUS);
        card.set_corner_curve(CornerCurve::Continuous);
        card.set_shadow(Shadow {
            color: Color::BLACK,
            opacity: 0.5,
            radius: 9.0,
            offset: at(0.0, 6.0),
            placement: ShadowPlacement::Around,
        });
        let [clip, inside] = rounded(Rect::from_size(front.size), POSTER_RADIUS);
        inside.set_background(DynamicColor::TERTIARY_SYSTEM_BACKGROUND.resolve(appearance));
        if let Some((data, seen)) = posters.get(index).and_then(Option::as_ref) {
            inside.add_sublayer(&image(data, Rect::from_size(front.size), *seen));
        }
        card.add_sublayer(&clip);
        all.add_sublayer(&card);
    }
    all
}

/// What is painted, all in the points of the card.
struct Picture {
    extent: Size,
    art: Option<(Rc<uiui::layer::ImageData>, f64)>,
    logo: Option<(Rc<uiui::layer::ImageData>, f64)>,
    fan: Vec<Option<(Rc<uiui::layer::ImageData>, f64)>>,
    face: Face,
    /// What stood at its lower edge before, and how far that has gone.
    was_below: Option<(Below, f64)>,
    /// How much is seen of the name in letters.
    named: f64,
    /// How far it was seen, and how much is seen of the mark on what was seen to its end. Then how much of the
    /// one to choose it with, and how far it is chosen.
    seen: [f64; 4],
    badge: Option<(Badge, f64)>,
    line_shaped: Option<Rc<Paragraph>>,
    name_shaped: Option<Rc<Paragraph>>,
}

pub fn pixels(extent: Size, scale: f32) -> Fit {
    let pixels = |side: f64| (side * f64::from(scale)).round().max(1.0) as u32;
    Fit::Cover { width: pixels(extent.width), height: pixels(extent.height) }
}

/// The same for a card that shows how much was seen, where the picture is out of focus below that.
pub fn veiled_pixels(extent: Size, scale: f32) -> Fit {
    match pixels(extent, scale) {
        Fit::Cover { width, height } => Fit::Veiled { width, height },
        other => other,
    }
}

pub fn logo_pixels(room: [f64; 2], scale: f32) -> Fit {
    let [width, height] = room.map(|side| (side * f64::from(scale)).round() as u32);
    Fit::Logo { width, height }
}

pub fn arrived(since: Instant, now: Instant) -> f64 {
    ease((now.saturating_duration_since(since).as_secs_f64() / FADE).min(1.0))
}

/// A card as large as `extent`. `open` hears of clicks, and gets the card for a sheet to grow out of.
pub fn card(
    id: impl Into<ElementId>,
    face: Face,
    extent: Size,
    store: &Entity<Store>,
    open: impl Fn(Zoom, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let id = id.into();
    let feel = window.use_keyed_state((id.clone(), "feel"), cx, |_, cx| {
        let own = cx.weak_entity();
        let cards = cx.default_global::<Cards>();
        cards.adds += 1;
        if cards.adds >= CARDS_PRUNE_EVERY {
            cards.adds = 0;
            cards.map.retain(|_, feels| {
                feels.retain(|feel| feel.upgrade().is_some());
                !feels.is_empty()
            });
        }
        let known = cards.map.entry(id.clone()).or_default();
        known.retain(|feel| feel.upgrade().is_some());
        known.push(own);
        Feel::new(cx)
    });
    let spot = feel.read(cx).spot.clone();
    let focus = spot.read(cx).focus.clone();
    let (now, scale) = (cx.background_executor().now(), window.scale_factor());
    let logo_fit = logo_pixels([extent.width * LOGO[0], extent.height * LOGO[1]], scale);
    let poster = poster(extent);
    let (art, logo, fan) = store.update(cx, |store, cx| {
        let fit = if face.fan.is_some() || face.is_dim {
            Fit::Blurred
        } else if face.progress.is_some() {
            veiled_pixels(extent, scale)
        } else {
            // A small one is made for its size. Made smaller only as it is drawn, it would be rough.
            let part = face.small.filter(|small| small.quiet >= 1.0).map_or(1.0, |small| small.part);
            pixels(size(extent.width * part, extent.height * part), scale)
        };
        let art = if face.art.is_empty() { Shown::Missing } else { store.first_picture(&face.art, fit, cx) };
        let logo = face.logo.as_ref().map_or(Shown::Missing, |logo| store.picture(logo, logo_fit, cx));
        let fan: Vec<_> = match &face.fan {
            Some(urls_list) => {
                urls_list.iter().map(|urls| store.first_picture(urls, pixels(poster.size, scale), cx)).collect()
            }
            None => Vec::new(),
        };
        (art, logo, fan)
    });
    let do_prefetch = {
        let feel = feel.read(cx);
        feel.prefetch_ready && !feel.prefetched
    };
    if do_prefetch && !store.read(cx).is_resizing() {
        // Somebody may open it next, and then it is seen much larger.
        let header_extent = header(window);
        let skip_art = face.title.as_ref().is_some_and(|title| {
            store.read(cx).preheat_status(crate::preheat::title_target_id(&title.id))
                != crate::store::PreheatSlotStatus::Idle
        });
        store.update(cx, |store, cx| {
            if !skip_art && !face.art.is_empty() {
                store.preload(&face.art, pixels(header_extent, scale), cx);
            }
            if let Some(url) = face.logo.as_ref() {
                store.preload_url(url, logo_pixels(HEADER_LOGO, scale), cx);
            }
        });
        feel.update(cx, |feel, _| feel.prefetched = true);
    }
    let waits = matches!(logo, Shown::Waiting) || (face.logo.is_none() && face.logo_may_come);
    let still = cx.reduce_motion();
    let is_shown = matches!(logo, Shown::Ready { .. });
    let yes = |is_so: bool| f64::from(u8::from(is_so));
    let seen = [
        face.progress.unwrap_or_default(),
        yes(face.is_watched),
        yes(face.pick.is_some()),
        yes(face.pick == Some(true)),
    ];
    // Most cards tell nothing, and most of the others wait until somebody points at them for a moment.
    let is_aimed_at = feel.read(cx).prefetch_ready || (focus.is_focused(window) && window.is_focus_visible());
    let about = face.title.as_ref().filter(|_| is_aimed_at && face.may_tell());
    let asked = about.and_then(|title| store.update(cx, |store, cx| store.badge(title, cx)));
    let badge = asked.or(face.tells.filter(|_| face.may_tell()));
    let (growth, seen, badge, mut moves, written, lent) = feel.update(cx, |feel, _| {
        feel.told.target = yes(badge.is_some());
        feel.badge = badge.or(feel.badge);
        let moves = feel.advance(now, seen, still);
        feel.asked = Some(now);
        let since = *feel.waits.get_or_insert(now);
        if !is_shown && (!waits || now.saturating_duration_since(since) > LOGO_PATIENCE) {
            feel.written.get_or_insert(now);
        }
        // What was there from the start does not come.
        let written = feel.written.map(|written| if written == since || still { 1.0 } else { arrived(written, now) });
        (
            feel.growth.value,
            feel.seen.map_or(seen, |seen| seen.map(|way| way.value.clamp(0.0, 1.0))),
            feel.badge.map(|badge| (badge, feel.told.value.clamp(0.0, 1.0))).filter(|(_, told)| *told > 0.0),
            moves,
            written,
            feel.lent,
        )
    });
    let below = Below { line: face.line.clone(), progress: face.progress };
    let was_below = feel.update(cx, |feel, _| feel.turn_below(below, still, now));
    moves |= was_below.is_some();
    let mut faded = |shown: &Shown| match shown {
        Shown::Ready { data, since } => {
            let part = if still { 1.0 } else { arrived(*since, now) };
            moves |= part < 1.0;
            Some((data.clone(), part))
        }
        _ => None,
    };
    let (art, logo) = (faded(&art), faded(&logo));
    let fan = if fan.is_empty() { Vec::new() } else { fan.iter().map(&mut faded).collect() };
    moves |= written.is_some_and(|written| written < 1.0);
    let words = if face.is_bare || face.name_is_away { 0.0 } else { written.unwrap_or_default() };
    let named = words * (1.0 - logo.as_ref().map_or(0.0, |(_, part)| *part));
    if moves {
        window.request_animation_frame();
    }
    if waits && written.is_none() {
        if !moves && feel.read(cx).patience.is_none() {
            let target = feel.clone();
            // One look later, for the case that no picture arrives.
            let task = window.spawn(cx, async move |cx| {
                cx.background_executor().timer(LOGO_PATIENCE).await;
                target.update(cx, |feel, cx| {
                    feel.patience = None;
                    cx.notify();
                });
            });
            feel.update(cx, |feel, _| feel.patience = Some(task));
        }
    } else if feel.read(cx).patience.is_some() {
        feel.update(cx, |feel, _| feel.patience = None);
    }
    let (inset, words) = if extent.width < NARROW { (12.0, SMALL_HEADLINE) } else { (CARD_INSET, HEADLINE) };
    let room = if face.fan.is_some() { extent.width * WORDS - inset } else { extent.width - 2.0 * inset };
    let before = if face.progress.is_some() && face.line.is_some() { SEEN + 9.0 } else { 0.0 };
    let name_lines = if face.fan.is_some() { 3 } else { 2 };
    let (line_shaped, name_shaped) = feel.update(cx, |feel, _| {
        let line_shaped = face.line.as_ref().map(|line| {
            ShapedText::get_or_shape(
                &mut feel.line_text,
                line,
                TextStyle::FOOTNOTE.weight(gpui::FontWeight::MEDIUM),
                room - before,
                1,
                window,
            )
        });
        let name_shaped = (named > 0.0)
            .then(|| ShapedText::get_or_shape(&mut feel.name_text, &face.name, words, room, name_lines, window));
        (line_shaped, name_shaped)
    });
    let preheat_store = store.clone();
    if focus.is_focused(window)
        && window.is_focus_visible()
        && !face.is_ahead
        && face.pick.is_none()
        && let Some(title) = face.title.as_ref().filter(|title| !title.is_file())
    {
        crate::preheat::on_focus_card(title, &face.art, face.logo.as_deref(), store, window, cx);
    }
    let (label, is_ahead, pick) = (face.name.clone(), face.is_ahead, face.pick);
    let small = face.small.unwrap_or(Small { part: 1.0, radius: CARD_RADIUS, quiet: 0.0, reach: extent.width as f32 });
    let [wide, high] = [extent.width, extent.height].map(|side| px((side * small.part) as f32));
    let picture =
        Rc::new(Picture { extent, was_below, named, seen, badge, art, logo, fan, face, line_shaped, name_shaped });
    feel.update(cx, |feel, _| feel.picture = Some(CachedPicture::from_picture(&picture)));
    let (hover, down, up, out) = (feel.clone(), feel.clone(), feel.clone(), feel.clone());
    let (own, shown, asked) = (feel.clone(), picture.clone(), feel.clone());
    let press = |feel: Entity<Feel>, pressed: bool| {
        move |cx: &mut App| {
            feel.update(cx, |feel, cx| {
                if feel.pressed != pressed {
                    feel.used = Some(cx.background_executor().now());
                    feel.pressed = pressed;
                    feel.aim();
                    cx.notify();
                }
            })
        }
    };
    let (down, up, out) = (press(down, true), press(up, false), press(out, false));
    div()
        .id(id)
        .role(if pick.is_some() { gpui::Role::CheckBox } else { gpui::Role::Button })
        .aria_label(label)
        .when_some(pick, |card, is_chosen| card.aria_selected(is_chosen))
        .track_focus(&focus)
        .w(px(small.reach))
        .h(high)
        .flex_none()
        .on_hover(move |hovered, _, cx| {
            hover.update(cx, |feel, cx| {
                // There is nothing to press yet.
                let hovered = *hovered && !is_ahead;
                if feel.hovered != hovered {
                    feel.hovered = hovered;
                    if hovered {
                        if !feel.prefetch_ready && feel.prefetch.is_none() {
                            feel.prefetch = Some(cx.spawn(async move |feel, cx| {
                                cx.background_executor().timer(PREFETCH_DELAY).await;
                                feel.update(cx, |feel, cx| {
                                    feel.prefetch = None;
                                    if feel.hovered {
                                        feel.prefetch_ready = true;
                                        cx.notify();
                                    }
                                })
                                .ok();
                            }));
                        }
                    } else {
                        feel.prefetch = None;
                        feel.prefetch_ready = false;
                        feel.prefetched = false;
                    }
                    feel.aim();
                    cx.notify();
                }
            });
        })
        // Also for the button that asks for its menu, which leads to a sheet as well.
        .capture_any_mouse_down(move |_, _, cx| {
            asked.update(cx, |feel, cx| feel.used = Some(cx.background_executor().now()));
        })
        .on_mouse_down(MouseButton::Left, move |_, _, cx| down(cx))
        .on_mouse_up(MouseButton::Left, move |_, _, cx| up(cx))
        .on_mouse_up_out(MouseButton::Left, move |_, _, cx| out(cx))
        .on_click(move |_, window, cx| open(zoom(&own, &shown, window, cx), window, cx))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    spot.update(cx, |spot, _| {
                        if spot.place != bounds {
                            spot.place = bounds;
                        }
                    });
                    if lent {
                        return;
                    }
                    if !picture.face.is_ahead
                        && picture.face.pick.is_none()
                        && let Some(title) = picture.face.title.as_ref().filter(|title| !title.is_file())
                    {
                        crate::preheat::register_painted_card(
                            bounds,
                            window.content_mask().bounds,
                            title,
                            &picture.face.art,
                            picture.face.logo.as_deref(),
                            &preheat_store,
                            cx,
                        );
                    }
                    let mut layer = draw(&picture, growth, small.radius / small.part, small.quiet, window, cx).layer;
                    if small.part != 1.0 {
                        let whole = Layer::new();
                        whole.set_transform(Affine::scale(small.part, small.part));
                        whole.add_sublayer(&layer);
                        layer = whole;
                    }
                    uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
                    if focus.is_focused(window) && window.is_focus_visible() {
                        ring(bounds, small.radius, window, cx);
                    }
                },
            )
            .w(wide)
            .h(high),
        )
}

/// Where a card will be.
pub fn blank(extent: Size) -> impl IntoElement {
    div()
        .relative()
        .w(px(extent.width as f32))
        .h(px(extent.height as f32))
        .child(plate(DynamicColor::SECONDARY_SYSTEM_FILL, CARD_RADIUS))
}

/// The ring of the keyboard's focus around something with round corners.
pub fn ring(bounds: Bounds<Pixels>, radius: f64, window: &mut Window, cx: &App) {
    let around = bounds.dilate(px(4.0));
    window.paint_quad(gpui::quad(
        around,
        px(radius as f32 + 4.0),
        gpui::transparent_black(),
        px(2.5),
        crate::design::focus(window, cx),
        gpui::BorderStyle::Solid,
    ));
}

/// Whatever stands on a picture is white, so the picture has to be dark below it. Logos bring edges of
/// their own, names need more.
pub fn shade(extent: Size, named: f64) -> Layer {
    let (from, dark) = (0.42 - 0.24 * named, (0.62 + 0.16 * named) as f32);
    fade(
        rect(0.0, extent.height * from, extent.width, extent.height * (1.0 - from)),
        Color::BLACK.with_alpha(0.0),
        Color::BLACK.with_alpha(dark),
    )
}

/// The mark on what was seen to its end.
pub fn watched(corner: Point, window: &Window) -> Layer {
    let side = 22.0;
    let disc = Layer::new();
    disc.set_frame(rect(corner.x, corner.y, side, side));
    disc.set_corner_radius(side / 2.0);
    disc.set_background(Color::WHITE.with_alpha(0.92));
    let mark = Symbol::CHECKMARK.mark(9.0, Color::BLACK, window.scale_factor().into());
    mark.set_position(at(side / 2.0, side / 2.0));
    disc.add_sublayer(&mark);
    disc
}

const RING: Symbol = Symbol::new(
    "M12 2.4a9.6 9.6 0 1 1 0 19.2 9.6 9.6 0 0 1 0-19.2z",
    "M12 2.4a9.6 9.6 0 1 1 0 19.2 9.6 9.6 0 0 1 0-19.2z",
);
const EMPTY_RING: Symbol = Symbol::new("M12 2.4a9.6 9.6 0 1 1 0 19.2 9.6 9.6 0 0 1 0-19.2z", "");

/// The mark a card is chosen with, which is an empty ring until then.
fn tick(corner: Point, chosen: f64, window: &Window, cx: &App) -> Layer {
    let (side, scale) = (24.0, f64::from(window.scale_factor()));
    let whole = Layer::new();
    whole.set_frame(rect(corner.x, corner.y, side, side));
    let middle = at(side / 2.0, side / 2.0);
    let put = |symbol: Symbol, size: f64, color: Color, opacity: f64| {
        let mark = symbol.mark(size, color, scale);
        mark.set_position(middle);
        mark.set_opacity(opacity);
        whole.add_sublayer(&mark);
        mark
    };
    // It can be seen on a picture of any color.
    put(RING, 15.0, Color::BLACK, 0.28 * (1.0 - chosen));
    if chosen > 0.0 {
        let part = 0.6 + 0.4 * chosen;
        let blue = cx.global::<uiui::Theme>().tint.resolve(crate::design::appearance(window, cx));
        put(RING, 15.0, blue, chosen.min(1.0)).set_transform(Affine::scale(part, part));
        put(Symbol::CHECKMARK, 9.0, Color::WHITE, chosen.min(1.0)).set_transform(Affine::scale(part, part));
    }
    put(EMPTY_RING, 15.0, Color::WHITE, 0.92);
    whole
}

pub fn image(data: &Rc<uiui::layer::ImageData>, frame: Rect, opacity: f64) -> Layer {
    let layer = Layer::new();
    layer.set_frame(frame);
    layer.set_contents(Contents::Image { data: data.clone(), tint: None });
    layer.set_opacity(opacity);
    layer
}

/// A card, and the layer on it that holds its logo or its name, whose lower corner, where one begins to read, is at `corner`.
struct Drawn {
    layer: Layer,
    /// Everything else on it.
    face: Layer,
    name: Layer,
    corner: Point,
    /// What it is chosen with.
    mark: Option<Layer>,
}

/// Without what stands on the picture, as far as it is `quiet`.
fn draw(picture: &Picture, growth: f64, radius: f64, quiet: f64, window: &Window, cx: &App) -> Drawn {
    let Picture { extent, art, logo, fan, face, was_below, named, seen, badge, line_shaped, name_shaped } = picture;
    let [progress, watched_part, choosing, chosen] = seen;
    let (extent, whole) = (*extent, Rect::from_size(*extent));
    let appearance = crate::design::appearance(window, cx);
    let root = Layer::new();
    root.set_frame(whole);
    let part = part(growth, *chosen);
    root.set_transform(Affine::scale(part, part));
    root.set_corner_radius(radius);
    root.set_corner_curve(CornerCurve::Continuous);
    if growth > 0.0 {
        root.set_shadow(Shadow {
            color: Color::BLACK,
            opacity: 0.45 * growth.clamp(0.0, 1.0),
            radius: 16.0,
            offset: at(0.0, 10.0),
            placement: ShadowPlacement::Around,
        });
    }
    let [rounded, clip] = rounded(whole, radius);
    clip.set_background(DynamicColor::SECONDARY_SYSTEM_FILL.resolve(appearance));
    root.add_sublayer(&rounded);
    if let Some([from, to]) = face.colors {
        clip.add_sublayer(&fade(whole, from, to));
    }
    let shown = match art {
        Some((data, opacity)) => {
            clip.add_sublayer(&image(
                data,
                crate::sharp::covering(data, whole),
                *opacity * if face.is_ahead { 0.3 } else { 1.0 - 0.55 * watched_part },
            ));
            *opacity
        }
        None => 0.0,
    };
    if face.fan.is_some() {
        let dark = Layer::new();
        dark.set_frame(whole);
        dark.set_background(Color::BLACK.with_alpha(0.42));
        dark.set_opacity(shown);
        clip.add_sublayer(&dark);
        clip.add_sublayer(&hand(fan, poster(extent), growth, appearance));
    } else if !face.is_bare || face.progress.is_some() {
        let shade = shade(extent, *named);
        shade.set_opacity(shown * (1.0 - quiet));
        clip.add_sublayer(&shade);
    }

    if quiet >= 1.0 {
        let (name, corner) = (Layer::new(), at(0.0, extent.height));
        return Drawn { layer: root, face: rounded, name, corner, mark: None };
    }
    let over = Layer::new();
    over.set_frame(whole);
    over.set_opacity(1.0 - quiet);
    clip.add_sublayer(&over);
    let on_picture = shown > 0.4 || face.colors.is_some();
    let ink = if on_picture { Color::WHITE } else { DynamicColor::LABEL.resolve(appearance) };
    let ink = if face.is_ahead { ink.with_alpha(0.6) } else { ink };
    let (inset, words) = if extent.width < NARROW { (12.0, SMALL_HEADLINE) } else { (CARD_INSET, HEADLINE) };
    let room = if face.fan.is_some() { extent.width * WORDS - inset } else { extent.width - 2.0 * inset };
    if *watched_part > 0.0 {
        let mark = watched(at(begin(extent.width - 32.0, 22.0, extent.width), 10.0), window);
        mark.set_opacity(*watched_part);
        over.add_sublayer(&mark);
    }
    if let Some((badge, told)) = badge
        && let Some(plate) = badges::plate(*badge, extent.width, 10.0, 10.0 - 5.0 * (1.0 - told), true, window, cx)
    {
        plate.set_opacity(*told);
        over.add_sublayer(&plate);
    }
    // How much was seen stands before the words about it, as on an Apple TV. Returns where the name ends above them.
    let below = |line: Option<&SharedString>, progress: Option<f64>, shaped: Option<&Paragraph>, light: f64| {
        let (all, mut bottom, mut before) = (Layer::new(), extent.height - inset + 2.0, 0.0);
        all.set_frame(whole);
        all.set_opacity(light);
        over.add_sublayer(&all);
        if let Some(progress) = progress {
            let wide = if line.is_some() { SEEN } else { room };
            let middle = if line.is_some() { bottom - 9.0 } else { bottom - 3.0 };
            let track = Layer::new();
            track.set_frame(rect(begin(inset, wide, extent.width), middle - 2.0, wide, 4.0));
            track.set_corner_radius(2.0);
            track.set_masks_to_bounds(true);
            track.set_background(ink.with_alpha(0.34));
            let seen = Layer::new();
            seen.set_frame(rect(begin(0.0, wide * progress, wide), 0.0, wide * progress, 4.0));
            seen.set_background(ink);
            track.add_sublayer(&seen);
            all.add_sublayer(&track);
            if line.is_some() { before = SEEN + 9.0 } else { bottom -= 14.0 }
        }
        if let Some(line) = line {
            let own;
            let text = match shaped {
                Some(text) => text,
                None => {
                    let style = TextStyle::FOOTNOTE.weight(gpui::FontWeight::MEDIUM);
                    own = paragraph(line, style, room - before, 1, window);
                    &own
                }
            };
            let alpha = if progress.is_some() { 0.92 } else { 0.78 };
            let left = begin(inset + before, text.width(), extent.width);
            all.add_sublayer(&text_at(text, left, bottom - 18.0, ink.with_alpha(alpha * ink.alpha), window));
            bottom -= 22.0;
        }
        bottom
    };
    let gone = was_below.as_ref().map(|(was, part)| (below(was.line.as_ref(), was.progress, None, 1.0 - part), *part));
    let part = gone.map_or(1.0, |(_, part)| part);
    let mut bottom = below(face.line.as_ref(), face.progress.map(|_| *progress), line_shaped.as_deref(), part);
    if let Some((from, part)) = gone {
        bottom = from + (bottom - from) * part;
    }
    let name = Layer::new();
    name.set_frame(whole);
    name.set_anchor_point(at(0.0, 0.0));
    name.set_position(at(0.0, 0.0));
    name.set_opacity(1.0 - quiet);
    root.add_sublayer(&name);
    let mut corner = at(begin(inset, 0.0, extent.width), bottom);
    if let Some((data, opacity)) = logo {
        let own = logo_size(data, [extent.width * LOGO[0], extent.height * LOGO[1]], window);
        corner.y -= 2.0;
        name.add_sublayer(&image(
            data,
            rect(begin(inset, own.width, extent.width), bottom - 2.0 - own.height, own.width, own.height),
            *opacity,
        ));
    }
    if *named > 0.0 {
        let own;
        let text = match name_shaped.as_deref() {
            Some(text) => text,
            None => {
                own = paragraph(&face.name, words, room, if face.fan.is_some() { 3 } else { 2 }, window);
                &own
            }
        };
        let height = text.line_count() as f64 * words.line_height;
        let text = text_at(text, begin(inset, text.width(), extent.width), bottom - height, ink, window);
        text.set_opacity(*named);
        name.add_sublayer(&text);
    }
    let mark = (*choosing > 0.0).then(|| {
        let mark = tick(at(begin(10.0, 24.0, extent.width), 10.0), *chosen, window, cx);
        mark.set_opacity(choosing.min(1.0));
        root.add_sublayer(&mark);
        mark
    });
    Drawn { layer: root, face: rounded, name, corner, mark }
}
