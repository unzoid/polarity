//! Line icons drawn for this port. UiUi expects symbols from the system, which can't be shipped.

use crate::colors::DynamicColor;
use crate::control::Environment;
use gpui::{IntoElement, ParentElement, Styled, canvas, div, px};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::Hash;
use std::rc::Rc;
use uiui_render::color::Color;
use uiui_render::geometry::{Point, rect};
use uiui_render::layer::{Contents, ImageData, Layer};

/// An icon as SVG path data in a square of 24, which is as large as 17 point text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Symbol {
    strokes: &'static str,
    fills: &'static str,
    turns: bool,
}

const SIDE: f64 = 24.0;
const TEXT_SIZE: f64 = 17.0;

/// How thick the lines are, in the units of the paths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum SymbolWeight {
    #[default]
    Regular,
    Medium,
    Semibold,
}

impl SymbolWeight {
    fn stroke(self) -> f32 {
        match self {
            Self::Regular => 1.5,
            Self::Medium => 1.8,
            Self::Semibold => 2.6,
        }
    }
}

macro_rules! symbols {
    ($($name:ident: $strokes:literal, $fills:literal;)*) => {
        impl Symbol {
            $(pub const $name: Self = Self::new($strokes, $fills);)*

            /// All of them, with their names.
            pub const ALL: &'static [(&'static str, Self)] = &[$((stringify!($name), Self::$name),)*];
        }
    };
}

symbols! {
    ARCHIVE: "M4.4 4.6h15.2a.9.9 0 0 1 .9.9v2a.9.9 0 0 1-.9.9H4.4a.9.9 0 0 1-.9-.9v-2a.9.9 0 0 1 .9-.9z \
        M5.1 8.6v8.7a2.2 2.2 0 0 0 2.2 2.2h9.4a2.2 2.2 0 0 0 2.2-2.2V8.6M9.7 12.3h4.6", "";
    BUBBLE: "M7.2 4.4h9.6a3.4 3.4 0 0 1 3.4 3.4v5.8a3.4 3.4 0 0 1-3.4 3.4h-2.3L12 20.2 9.5 17H7.2a3.4 3.4 0 0 1 \
        -3.4-3.4V7.8a3.4 3.4 0 0 1 3.4-3.4z", "";
    BUTTON: "M8 6.6h8a5.4 5.4 0 0 1 0 10.8H8A5.4 5.4 0 0 1 8 6.6zM8.8 12h6.4", "";
    CHECKMARK: "M5 12.8l4.5 5.5L18.8 5.7", "";
    CHEVRONS: "M7.4 9.4L12 4.8l4.6 4.6M7.4 14.6l4.6 4.6 4.6-4.6", "";
    CLOCK: "M12 3.2a8.8 8.8 0 1 1 0 17.6 8.8 8.8 0 0 1 0-17.6zM12 6.9V12l3.4 2.2", "";
    COPY: "M5.4 7.6h3.9l5 5v6.7a1.9 1.9 0 0 1-1.9 1.9h-7a1.9 1.9 0 0 1-1.9-1.9V9.5a1.9 1.9 0 0 1 1.9-1.9z \
        M9.2 7.8v3.1a1.7 1.7 0 0 0 1.7 1.7h3.2M9.4 7.4V4.7a1.9 1.9 0 0 1 1.9-1.9h4l5.1 5v6.7a1.9 1.9 0 0 1-1.9 1.9 \
        h-3.9M15.2 3v3.1a1.7 1.7 0 0 0 1.7 1.7h3.3", "";
    DIALOG: "M6.4 5.6h11.2a3 3 0 0 1 3 3v6.8a3 3 0 0 1-3 3H6.4a3 3 0 0 1-3-3V8.6a3 3 0 0 1 3-3zM6.8 14.7h4M13.2 14.7h4 \
        M8.6 9.6h6.8", "";
    DROP: "M12 3.2c3.3 4.2 5.9 7.5 5.9 11.1a5.9 5.9 0 0 1-11.8 0C6.1 10.7 8.7 7.4 12 3.2z",
        "M7.4 14c2.6-1.6 5.6 1.6 9.3 0a4.7 4.7 0 0 1-9.3 0z";
    DUPLICATE: "M10.9 8.4h7.2a2.5 2.5 0 0 1 2.5 2.5v7.2a2.5 2.5 0 0 1-2.5 2.5h-7.2a2.5 2.5 0 0 1-2.5-2.5v-7.2a2.5 2.5 \
        0 0 1 2.5-2.5zM8.4 15.6H5.9a2.5 2.5 0 0 1-2.5-2.5V5.9a2.5 2.5 0 0 1 2.5-2.5h7.2a2.5 2.5 0 0 1 2.5 2.5v2.5 \
        M14.5 11.6v5.8M11.6 14.5h5.8", "";
    ELLIPSIS: "", "M4.2 9.8a2.2 2.2 0 1 1 0 4.4 2.2 2.2 0 0 1 0-4.4zM12 9.8a2.2 2.2 0 1 1 0 4.4 2.2 2.2 0 0 1 0-4.4z \
        M19.8 9.8a2.2 2.2 0 1 1 0 4.4 2.2 2.2 0 0 1 0-4.4z";
    HEART: "M12 20.2C7.2 16.6 3.6 13.4 3.6 9.3A4.6 4.6 0 0 1 12 6.7a4.6 4.6 0 0 1 8.4 2.6c0 4.1-3.6 7.3-8.4 10.9z", "";
    HEART_FILL: "", "M12 20.9C7 17.2 2.9 13.7 2.9 9.3A5.2 5.2 0 0 1 12 5.7a5.2 5.2 0 0 1 9.1 3.6c0 4.4-4.1 7.9-9.1 11.6z";
    HOUSE_FILL: "M1.8 12.1L12 3.1l10.2 9", "M17.9 3.9h2.9v6.2l-2.9-2.6zM12 6.2l8.3 7.3v7.3a1.5 1.5 0 0 1-1.5 1.5H5.2a1.5 1.5 0 0 1 \
        -1.5-1.5v-7.3zM10.2 14.4a.8.8 0 0 0-.8.8v5.2h5.2v-5.2a.8.8 0 0 0-.8-.8z";
    MAGNIFYING_GLASS: "M10.2 3.4a6.8 6.8 0 1 1 0 13.6 6.8 6.8 0 0 1 0-13.6z", "M16.2 14.5l5.4 5.4a1.35 1.35 0 0 1-1.9 1.9l-5.4-5.4z";
    MENU: "M4 6.5h16M4 12h16M4 17.5h10", "";
    PASTE: "M8.4 4.9H7.1a2.1 2.1 0 0 0-2.1 2.1v11.7a2.1 2.1 0 0 0 2.1 2.1h9.8a2.1 2.1 0 0 0 2.1-2.1V7a2.1 2.1 0 0 0 \
        -2.1-2.1h-1.3M8.7 11.4h6.6M8.7 15.4h4.4",
        "M10.2 2.6h3.6a1.6 1.6 0 0 1 1.6 1.6v1.2a1.4 1.4 0 0 1-1.4 1.4h-4a1.4 1.4 0 0 1-1.4-1.4V4.2a1.6 1.6 0 0 1 1.6-1.6z";
    PERSON_CIRCLE: "M12 2.9a9.1 9.1 0 1 1 0 18.2 9.1 9.1 0 0 1 0-18.2z", "M12 6.4a3.3 3.5 0 1 1 0 7 3.3 3.5 0 0 1 0-7z \
        M12 14.7c3.3 0 5.5 1.5 6.3 3.4a8.8 8.8 0 0 1-12.6 0c.8-1.9 3-3.4 6.3-3.4z";
    PHOTO: "M6.4 4.8h11.2a3 3 0 0 1 3 3v8.4a3 3 0 0 1-3 3H6.4a3 3 0 0 1-3-3V7.8a3 3 0 0 1 3-3zM3.8 16.4l4.5-4.3 3.7 3.4 \
        3-2.7 5.2 4.4", "M15.6 7.6a1.5 1.5 0 1 1 0 3 1.5 1.5 0 0 1 0-3z";
    PIN: "M8.1 3.3h7.8M9.4 3.5l.4 6.2c-2 1-3.4 2.5-3.4 4.6h11.2c0-2.1-1.4-3.6-3.4-4.6l.4-6.2M12 14.5v6.6", "";
    PLUS: "M12 4v16M4 12h16", "";
    POPOVER: "M6.4 4.4h11.2a3 3 0 0 1 3 3v6.2a3 3 0 0 1-3 3h-3L12 19.8l-2.6-3.2h-3a3 3 0 0 1-3-3V7.4a3 3 0 0 1 3-3z \
        M7.6 10.5h8.8", "";
    PROGRESS: "M12 3.6a8.4 8.4 0 1 1-8.4 8.4", "";
    RESET: "M4.8 5v4.6h4.6M5.2 9.4a7.8 7.8 0 1 1-1 4", "";
    SCISSORS: "M5.6 5.4a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5zM5.6 13.6a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5z \
        M7.8 9.2l13 7.1M7.8 14.8l13-7.1", "";
    SEGMENTS: "M7.6 7h8.8a5 5 0 0 1 0 10H7.6a5 5 0 0 1 0-10z", "M7.6 8.8h3.8a1 1 0 0 1 1 1v4.4a1 1 0 0 1-1 1H7.6a3.2 3.2 0 0 1 0-6.4z";
    SHARE: "M8.6 9.4H7.1a2 2 0 0 0-2 2v7.2a2 2 0 0 0 2 2h9.8a2 2 0 0 0 2-2v-7.2a2 2 0 0 0-2-2h-1.5M12 14.8V3.5 \
        M8.7 6.7L12 3.4l3.3 3.3", "";
    SHEET: "M6.2 4h11.6a2.6 2.6 0 0 1 2.6 2.6v10.8a2.6 2.6 0 0 1-2.6 2.6H6.2a2.6 2.6 0 0 1-2.6-2.6V6.6A2.6 2.6 0 0 1 6.2 4z \
        M10 12.4h4", "M4.4 9.8h15.2v1.2H4.4z";
    SLIDERS: "M3 6.6h9.2M17 6.6h4M3 12h3.4M11.2 12H21M3 17.4h9.2M17 17.4h4M14.6 4.6a2 2 0 1 1 0 4 2 2 0 0 1 0-4z \
        M8.8 10a2 2 0 1 1 0 4 2 2 0 0 1 0-4zM14.6 15.4a2 2 0 1 1 0 4 2 2 0 0 1 0-4z", "";
    SORT: "M7.4 19.4V4.6M3.1 8.8l4.3-4.4 4.3 4.4M16.6 4.6v14.8M12.3 15.2l4.3 4.4 4.3-4.4", "";
    SPEAKER: "M4 9.7h2.8l4.4-3.9v12.4l-4.4-3.9H4zM14.6 9.2a4 4 0 0 1 0 5.6M17.2 6.6a7.6 7.6 0 0 1 0 10.8", "";
    SPEAKER_LOW: "M4 9.7h2.8l4.4-3.9v12.4l-4.4-3.9H4zM14.6 9.2a4 4 0 0 1 0 5.6", "";
    SWITCH: "M8 7.2h8a4.8 4.8 0 0 1 0 9.6H8a4.8 4.8 0 0 1 0-9.6z", "M16 9a3 3 0 1 1 0 6 3 3 0 0 1 0-6z";
    TABS: "M6.6 5.4h10.8a3 3 0 0 1 3 3v7.2a3 3 0 0 1-3 3H6.6a3 3 0 0 1-3-3V8.4a3 3 0 0 1 3-3zM3.8 14h16.4",
        "M7.6 15.4a.9.9 0 1 1 0 1.8.9.9 0 0 1 0-1.8zM12 15.4a.9.9 0 1 1 0 1.8.9.9 0 0 1 0-1.8zM16.4 15.4a.9.9 0 1 1 0 1.8 \
        .9.9 0 0 1 0-1.8z";
    TRASH: "M4 6.4h16M9 6.2V4.6a1.5 1.5 0 0 1 1.5-1.5h3A1.5 1.5 0 0 1 15 4.6v1.6M5.6 6.6l.8 12.2a2 2 0 0 0 2 1.9h7.2a2 2 \
        0 0 0 2-1.9l.8-12.2M9.3 10l.3 7M12 10v7M14.7 10l-.3 7", "";
    XMARK: "M5.6 5.6l12.8 12.8M18.4 5.6L5.6 18.4", "";
}

type Key = (Symbol, SymbolWeight, u32, bool);

const MAX_SYMBOL_IMAGES: usize = 128;
const MAX_DRAWING_IMAGES: usize = 32;

struct LruCache<K, V> {
    map: HashMap<K, (u64, V)>,
    tick: u64,
    cap: usize,
}

impl<K: Eq + Hash + Clone, V: Clone> LruCache<K, V> {
    fn new(cap: usize) -> Self {
        Self { map: HashMap::new(), tick: 0, cap }
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }

    fn get(&mut self, key: &K) -> Option<V> {
        let tick = self.next_tick();
        let entry = self.map.get_mut(key)?;
        entry.0 = tick;
        Some(entry.1.clone())
    }

    fn insert(&mut self, key: K, value: V) {
        if self.map.len() >= self.cap && !self.map.contains_key(&key) {
            if let Some(oldest) = self.map.iter().min_by_key(|(_, (used, _))| *used).map(|(k, _)| k.clone()) {
                self.map.remove(&oldest);
            }
        }
        let tick = self.next_tick();
        self.map.insert(key, (tick, value));
    }
}

thread_local! {
    static IMAGES: RefCell<LruCache<Key, Rc<ImageData>>> = RefCell::new(LruCache::new(MAX_SYMBOL_IMAGES));
}

fn draw(symbol: Symbol, weight: SymbolWeight, side: u32, mirrored: bool) -> Option<ImageData> {
    use resvg::{tiny_skia, usvg};
    let mut svg = String::with_capacity(symbol.fills.len() + symbol.strokes.len() + 192);
    let _ = write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\"><path d=\"{}\"/><path d=\"{}\" \
         fill=\"none\" stroke=\"#000\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>",
        symbol.fills,
        symbol.strokes,
        weight.stroke(),
    );
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(side, side)?;
    let scale = side as f32 / SIDE as f32;
    let place = if mirrored {
        tiny_skia::Transform::from_row(-scale, 0.0, 0.0, scale, side as f32, 0.0)
    } else {
        tiny_skia::Transform::from_scale(scale, scale)
    };
    resvg::render(&tree, place, &mut pixmap.as_mut());
    // All of it is black, so the order of the colours makes no difference.
    Some(ImageData { width: side, height: side, pixels: pixmap.take() })
}

impl Symbol {
    /// Leads on, so it turns.
    pub const CHEVRON: Self = Self::new("M8.3 4.3l7.5 7.7-7.5 7.7", "").turning();
    pub const CHEVRON_DOWN: Self = Self::new("M4.3 8.6l7.7 7.5 7.7-7.5", "");

    /// Paths may be empty. Strokes get round ends.
    pub const fn new(strokes: &'static str, fills: &'static str) -> Self {
        Self { strokes, fills, turns: false }
    }

    /// Points the other way where windows are laid out from right to left, as an arrow back or on does.
    pub const fn turning(self) -> Self {
        Self { turns: true, ..self }
    }

    /// Points the same way everywhere.
    pub const fn fixed(self) -> Self {
        Self { turns: false, ..self }
    }

    /// A square layer next to text of `text_size` points, in one colour.
    pub(crate) fn layer(self, text_size: f64, weight: SymbolWeight, color: Color, display_scale: f64) -> Layer {
        let pixels = (text_size / TEXT_SIZE * SIDE * display_scale).round().max(1.0);
        let side = pixels as u32;
        let mirrored = self.turns && gpui::is_right_to_left();
        let key = (self, weight, side, mirrored);
        let image = IMAGES.with_borrow_mut(|images| images.get(&key)).or_else(|| {
            let image = Rc::new(draw(self, weight, side, mirrored)?);
            IMAGES.with_borrow_mut(|images| images.insert(key, image.clone()));
            Some(image)
        });
        let layer = Layer::new();
        layer.set_bounds(rect(0.0, 0.0, pixels / display_scale, pixels / display_scale));
        if let Some(data) = image {
            layer.set_contents(Contents::Image { data, tint: Some(color) });
        }
        layer
    }

    /// A layer as large as a bold icon next to text of `text_size` points, to be put on a picture.
    pub fn mark(self, text_size: f64, color: Color, display_scale: f64) -> Layer {
        self.layer(text_size, SymbolWeight::Semibold, color, display_scale)
    }

    /// The same with the thin lines of [`Symbol::icon`].
    pub fn line(self, text_size: f64, color: Color, display_scale: f64) -> Layer {
        self.layer(text_size, SymbolWeight::Regular, color, display_scale)
    }

    /// An element as large as an icon next to text of `text_size` points.
    pub fn icon(self, text_size: f32, color: DynamicColor) -> impl IntoElement {
        let side = px((f64::from(text_size) / TEXT_SIZE * SIDE) as f32);
        div().flex_none().size(side).child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    let environment = Environment::of(window, cx);
                    let color = color.resolve(environment.appearance);
                    let layer = self.layer(text_size.into(), SymbolWeight::Regular, color, environment.display_scale);
                    place(&layer, rect(0.0, 0.0, 0.0, 0.0).origin);
                    uiui_render::paint(&layer, bounds.origin, bounds, window);
                },
            )
            .size_full(),
        )
    }
}

/// A picture of one colour that is no icon, such as a wordmark, as SVG path data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Drawing {
    path: &'static str,
    /// The part of the plane the path is drawn in, as an SVG `viewBox`.
    area: [i32; 4],
    /// How thick its lines are in tenths of a unit. Without any it is filled.
    line: Option<u32>,
}

/// How many lengths an arc can have.
const ARCS: f64 = 240.0;
const MAX_ARC_IMAGES: usize = 320;

thread_local! {
    /// By length, and side and thickness in pixels.
    static ARC_IMAGES: RefCell<LruCache<[u32; 3], Rc<ImageData>>> = RefCell::new(LruCache::new(MAX_ARC_IMAGES));
}

/// The first `part` of a ring, which begins at its top and goes on as a clock does. Its line is `line` thick
/// with round ends, and lies inside a square of `side`.
pub fn arc(part: f64, side: f64, line: f64, color: Color, display_scale: f64) -> Layer {
    let layer = Layer::new();
    layer.set_bounds(rect(0.0, 0.0, side, side));
    let length = (part.clamp(0.0, 1.0) * ARCS).round() as u32;
    let [pixels, thick] = [side, line].map(|own| own * display_scale);
    let key = [length, pixels.round().max(1.0) as u32, (thick * 16.0).round() as u32];
    let image = ARC_IMAGES.with_borrow_mut(|images| images.get(&key)).or_else(|| {
        let image = Rc::new(draw_arc(f64::from(length) / ARCS, key[1], thick)?);
        ARC_IMAGES.with_borrow_mut(|images| images.insert(key, image.clone()));
        Some(image)
    });
    if let Some(data) = image {
        layer.set_contents(Contents::Image { data, tint: Some(color) });
    }
    layer
}

fn draw_arc(part: f64, side: u32, thick: f64) -> Option<ImageData> {
    use resvg::tiny_skia::{LineCap, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};
    let mut pixmap = Pixmap::new(side, side)?;
    let (middle, radius) = (f64::from(side) / 2.0, (f64::from(side) - thick) / 2.0);
    let path = if part >= 1.0 {
        let [from, wide] = [middle - radius, 2.0 * radius].map(|own| own as f32);
        PathBuilder::from_oval(Rect::from_xywh(from, from, wide, wide)?)?
    } else {
        // Short straight pieces, which nobody can tell from a round line at this size.
        let steps = (part * 180.0).ceil().max(1.0) as u32;
        let mut path = PathBuilder::new();
        for step in 0..=steps {
            let turn = part * f64::from(step) / f64::from(steps) * std::f64::consts::TAU;
            let (x, y) = ((middle + radius * turn.sin()) as f32, (middle - radius * turn.cos()) as f32);
            if step == 0 { path.move_to(x, y) } else { path.line_to(x, y) }
        }
        path.finish()?
    };
    let stroke = Stroke { width: thick as f32, line_cap: LineCap::Round, ..Stroke::default() };
    let paint = Paint { anti_alias: true, ..Paint::default() };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    Some(ImageData { width: side, height: side, pixels: pixmap.take() })
}

thread_local! {
    static DRAWINGS: RefCell<LruCache<(Drawing, u32), Rc<ImageData>>> = RefCell::new(LruCache::new(MAX_DRAWING_IMAGES));
}

impl Drawing {
    /// Shapes inside of others are holes.
    pub const fn new(path: &'static str, area: [i32; 4]) -> Self {
        Self { path, area, line: None }
    }

    /// Lines with round ends, so many tenths of a unit thick.
    pub const fn lines(path: &'static str, area: [i32; 4], tenths: u32) -> Self {
        Self { path, area, line: Some(tenths) }
    }

    fn image(self, height: u32) -> Option<Rc<ImageData>> {
        use resvg::{tiny_skia, usvg};
        let key = (self, height);
        if let Some(image) = DRAWINGS.with_borrow_mut(|drawings| drawings.get(&key)) {
            return Some(image);
        }
        let [x, y, wide, high] = self.area;
        let mut svg = String::with_capacity(self.path.len() + 240);
        let _ = write!(
            svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{wide}\" height=\"{high}\" viewBox=\"{x} {y} {wide} {high}\">\
             <path d=\"{}\" ",
            self.path
        );
        let _ = match self.line {
            None => write!(svg, "fill-rule=\"evenodd\"/></svg>"),
            Some(tenths) => write!(
                svg,
                "fill=\"none\" stroke=\"#000\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>",
                f64::from(tenths) / 10.0
            ),
        };
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
        let scale = height as f32 / high as f32;
        let mut pixmap = tiny_skia::Pixmap::new((wide as f32 * scale).ceil() as u32, height)?;
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
        let image = ImageData { width: pixmap.width(), height, pixels: pixmap.take() };
        let image = Rc::new(image);
        DRAWINGS.with_borrow_mut(|drawings| drawings.insert(key, image.clone()));
        Some(image)
    }

    /// A layer `height` points high.
    pub fn mark(self, height: f64, color: Color, display_scale: f64) -> Layer {
        let layer = Layer::new();
        if let Some(data) = self.image((height * display_scale).round().max(1.0) as u32) {
            layer.set_bounds(rect(
                0.0,
                0.0,
                f64::from(data.width) / display_scale,
                f64::from(data.height) / display_scale,
            ));
            layer.set_contents(Contents::Image { data, tint: Some(color) });
        }
        layer
    }

    /// An element `height` points high.
    pub fn element(self, height: f32, color: DynamicColor) -> impl IntoElement {
        let [_, _, wide, high] = self.area;
        let width = height * wide as f32 / high as f32;
        div().flex_none().w(px(width)).h(px(height)).child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    let environment = Environment::of(window, cx);
                    let scale = environment.display_scale;
                    let layer = self.mark(height.into(), color.resolve(environment.appearance), scale);
                    place(&layer, rect(0.0, 0.0, 0.0, 0.0).origin);
                    uiui_render::paint(&layer, bounds.origin, window.content_mask().bounds, window);
                },
            )
            .size_full(),
        )
    }
}

/// Moves a layer so its top left corner is at `corner`.
fn place(layer: &Layer, corner: Point) {
    layer.set_anchor_point(rect(0.0, 0.0, 0.0, 0.0).origin);
    layer.set_position(corner);
}

/// Puts the middle of a layer as close to `center` as whole pixels allow.
pub(crate) fn center_on_pixels(layer: &Layer, center: Point, environment: &Environment) {
    let side = layer.bounds().size;
    let corner = uiui_render::geometry::point(
        environment.to_pixel(center.x - side.width / 2.0),
        environment.to_pixel(center.y - side.height / 2.0),
    );
    layer.set_frame(uiui_render::geometry::Rect { origin: corner, size: side });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arc_begins_at_the_top_and_goes_on_as_a_clock_does() {
        let ink = |part: f64| {
            let image = draw_arc(part, 40, 4.0).unwrap();
            move |x: usize, y: usize| image.pixels[4 * (y * 40 + x) + 3] > 128
        };
        // At the top, on the right, at the bottom and on the left.
        let around = |part: f64| [(24, 2), (37, 20), (20, 37), (2, 20)].map(|(x, y)| ink(part)(x, y));
        assert_eq!(around(0.3), [true, true, false, false]);
        assert_eq!(around(0.6), [true, true, true, false]);
        assert_eq!(around(1.0), [true; 4]);
    }

    #[test]
    fn a_drawing_is_filled_or_only_its_lines() {
        const SQUARE: &str = "M4 4h12v12H4z";
        let area = [0, 0, 20, 20];
        let inks = [Drawing::new(SQUARE, area), Drawing::lines(SQUARE, area, 20)].map(|drawing| {
            let image = drawing.image(20).unwrap();
            [[10, 10], [4, 10], [1, 10]].map(|[x, y]| image.pixels[4 * (y * 20 + x) + 3] > 128)
        });
        assert_eq!(inks, [[true, true, false], [false, true, false]]);
    }

    #[test]
    fn every_symbol_draws_inside_of_its_square() {
        for (name, symbol) in Symbol::ALL {
            let image = draw(*symbol, SymbolWeight::Semibold, 48, false).expect(name);
            let alpha = |x: usize, y: usize| image.pixels[4 * (y * 48 + x) + 3];
            let ink = (0..48 * 48).filter(|at| alpha(at % 48, at / 48) > 128).count();
            assert!(ink > 60, "{name} has {ink} pixels");
            for at in 0..48 {
                let edge = [alpha(at, 0), alpha(at, 47), alpha(0, at), alpha(47, at)];
                assert_eq!(edge, [0; 4], "{name} touches the edge at {at}");
            }
        }
    }
}
