//! One level of a menu: its rows, the highlight and the scroll indicator, without the glass. A port
//! of UiUi's `ListView` (MIT, Copyright (c) 2026 ktiays).

use crate::animation::{Animated, Spring, ease_in_out};
use crate::colors::DynamicColor;
use crate::control::Environment;
use crate::glass::Appearance;
use crate::ink::{self, Ink};
use crate::menu::{Menu, MenuItem, MenuLayout};
use crate::symbol::{Symbol, SymbolWeight, center_on_pixels};
use crate::text::{Alignment, Paragraph, TextStyle, text_layer};
use gpui::{FontWeight, SharedString, Window, is_right_to_left};
use uiui_render::color::Color;
use uiui_render::geometry::{Affine, Point, Rect, Size, point, rect};
use uiui_render::layer::{CornerCurve, Glyph, Layer};

pub(super) const WIDTH: f64 = 250.0;
pub(super) const MOST_HEIGHT: f64 = 520.0;
pub(super) const SECTION_INSET: f64 = 10.0;
pub(super) const HIGHLIGHT_INSET: f64 = 10.0;
const SEPARATOR_INSET: f64 = 24.0;
const PADDING: f64 = 28.0;
const CHECK_COLUMN: f64 = 15.0;
const IMAGE_COLUMN: f64 = 40.0;
const IMAGE_OFFSET: f64 = -8.0;
/// Between a picture and the text.
const PICTURE_GAP: f64 = 10.0;
/// How far pictures stick out of the column of text.
const PICTURE_OFFSET: f64 = -2.0;
const SPACING: f64 = 4.0;
const CHECK_OFFSET: f64 = 6.0;
const CHEVRON_OFFSET: f64 = 11.0;
const GUTTER: f64 = 12.0;
const TOP_TO_BASELINE: f64 = 27.0;
const TITLE_TO_SUBTITLE: f64 = 19.0;
const BASELINE_TO_BOTTOM: f64 = 15.0;
const SUBTITLE_TO_BOTTOM: f64 = 14.0;
const GROUP_INSET: f64 = 8.0;
const CAPTION_BASELINE: f64 = 56.0;
const CAPTION_TO_BOTTOM: f64 = 21.0;
const CAPTION_MARGIN: f64 = 2.0;
const SMALL_ROW: f64 = 52.0;
const ROW_RADIUS: f64 = 22.0;
const GROUP_RADIUS: f64 = 24.0;
const MOST_LINES: usize = 3;
/// The part of a decoration's symbol that its text size asks for.
const DECORATION_SIZE: f64 = 15.0 * 0.8;
const CHEVRON_WIDTH: f64 = 7.0;
const CHEVRON_FROM_TRAILING: f64 = CHEVRON_OFFSET + (PADDING + GUTTER) / 2.0;

const TITLE: TextStyle = TextStyle::BODY;
const EMPHASIZED: TextStyle = TextStyle::BODY.weight(FontWeight::SEMIBOLD);
const SUBTITLE: TextStyle = TextStyle::FOOTNOTE;
const HEADER: TextStyle = TextStyle::FOOTNOTE.weight(FontWeight::MEDIUM);
const CAPTION: TextStyle = TextStyle::CAPTION.weight(FontWeight::MEDIUM);

/// Where a row starts its text, its symbol and its check mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Leading {
    text: f64,
    image: Option<f64>,
    check: f64,
}

/// Something in the list that can be chosen.
pub(super) struct Entry {
    pub item: MenuItem,
    /// Whether this is the title of a submenu, which leads back.
    pub is_header: bool,
    /// In the points of the scrolled content.
    pub frame: Rect,
    pub leading: Leading,
    highlight: Rect,
    radius: f64,
    layer: Layer,
}

/// The title of a submenu, drawn once as itself and once as the row it grew out of.
struct Header {
    title: HeaderPart,
    row: HeaderPart,
    chevron: Layer,
    shift: f64,
}

struct HeaderPart {
    layer: Layer,
    text: Layer,
    width: f64,
}

struct Highlight {
    layer: Layer,
    frame: [Animated; 4],
    opacity: Animated,
    radius: f64,
}

impl Highlight {
    fn new(environment: &Environment) -> Self {
        let layer = Layer::new();
        layer.set_corner_curve(CornerCurve::Continuous);
        layer.set_background(Color::BLACK);
        layer.set_filters(vec![ink::shade(environment.appearance)]);
        layer.set_opacity(0.0);
        Self { layer, frame: Default::default(), opacity: Animated::default(), radius: 0.0 }
    }

    fn show(&mut self, frame: Rect, radius: f64) {
        let target = [frame.origin.x, frame.origin.y, frame.size.width, frame.size.height];
        for (value, target) in self.frame.iter_mut().zip(target) {
            if self.opacity.value < 0.01 { value.set(target) } else { value.target = target }
        }
        self.radius = radius.min(frame.size.shorter_side() / 2.0);
        self.opacity.target = 1.0;
        self.place();
    }

    fn hide_at_once(&mut self) {
        self.opacity.set(0.0);
        self.place();
    }

    fn advance(&mut self, time: f64) -> bool {
        let mut moves = false;
        for value in &mut self.frame {
            value.advance(Spring::from_response(0.12, 1.0), time);
            moves |= value.settle(0.01, 0.1);
        }
        self.opacity.advance(Spring::from_response(0.3, 1.0), time);
        moves |= self.opacity.settle(0.001, 0.01);
        self.place();
        moves
    }

    fn place(&self) {
        let [x, y, width, height] = self.frame.map(|value| value.value);
        self.layer.set_frame(rect(x, y, width.max(0.0), height.max(0.0)));
        self.layer.set_corner_radius(self.radius);
        self.layer.set_opacity(self.opacity.value);
    }
}

/// Fades in, waits and fades out.
struct Indicator {
    layer: Layer,
    elapsed: f64,
    fade_in: f64,
    fade_out: f64,
}

const INDICATOR_WAIT: f64 = 1.0;

impl Indicator {
    fn opacity(&self) -> f64 {
        let part = |time: f64, whole: f64| if whole > 0.0 { ease_in_out(time / whole) } else { 1.0 };
        part(self.elapsed, self.fade_in) * (1.0 - ease_in_out((self.elapsed - INDICATOR_WAIT) / self.fade_out))
    }

    fn restart(&mut self, fade_in: f64, fade_out: f64) {
        (self.elapsed, self.fade_in, self.fade_out) = (0.0, fade_in, fade_out);
    }
}

pub(super) struct MenuList {
    layer: Layer,
    content: Layer,
    pub entries: Vec<Entry>,
    /// The rows that fade while a submenu closes.
    plain: Vec<Layer>,
    header: Option<Header>,
    highlight: Highlight,
    highlighted: Option<usize>,
    indicator: Indicator,
    height: f64,
    visible: f64,
    offset: f64,
}

/// Collects the rows from top to bottom.
struct Builder<'a> {
    environment: &'a Environment,
    window: &'a Window,
    content: Layer,
    entries: Vec<Entry>,
    plain: Vec<Layer>,
    content_leading: f64,
    content_trailing: f64,
    check: f64,
    /// Some rows have pictures, so all of them keep as much room as the widest has.
    pictures: Option<f64>,
    y: f64,
}

impl Builder<'_> {
    /// Where something as wide as this is that would be at `x` in a row from left to right. Menus lie above
    /// everything, also above what keeps its direction, so they go by the language alone.
    fn across(&self, x: f64, wide: f64) -> f64 {
        if is_right_to_left() { WIDTH - x - wide } else { x }
    }

    /// The glyphs of a text that begins `x` from where rows begin.
    fn lines(&self, text: &Paragraph, x: f64, baseline: f64) -> Vec<Glyph> {
        let side = if is_right_to_left() { Alignment::Trailing } else { Alignment::Leading };
        text.glyphs(self.across(x, text.width()), baseline, text.width(), side)
    }

    fn text(&self, text: &SharedString, style: TextStyle, width: f64, lines: usize) -> Paragraph {
        Paragraph::new(text, style, width, lines, self.window)
    }

    fn row(&mut self, height: f64) -> (Layer, Rect) {
        let area = rect(0.0, 0.0, WIDTH, height);
        let layer = Layer::new();
        layer.set_frame(area.offset(point(0.0, self.y)));
        self.content.add_sublayer(&layer);
        self.y += height;
        (layer, area)
    }

    fn separator(&mut self) {
        let layer = Layer::new();
        layer.set_frame(rect(SEPARATOR_INSET, self.y, WIDTH - 2.0 * SEPARATOR_INSET, 1.0));
        let white = if self.environment.appearance == Appearance::Dark { 1.0 } else { 0.0 };
        layer.set_background(Color::white(white, 0.08));
        self.content.add_sublayer(&layer);
        self.plain.push(layer);
        self.y += 1.0;
    }

    fn heading(&mut self, text: &SharedString, top: f64, bottom: f64) {
        let text = self.text(text, HEADER, WIDTH - self.content_leading - self.content_trailing, 20);
        let first = text.ascent().round();
        let (layer, area) = self.row(top + first + text.drop() + bottom);
        let (ink, color) = Ink::Secondary.layer(&layer, area, self.environment.appearance, false);
        ink.add_sublayer(&text_layer(self.lines(&text, self.content_leading, top + first), color));
        self.plain.push(layer);
    }

    fn leading(&self, item: &MenuItem, image_column: bool) -> Leading {
        if let Some(wide) = self.pictures {
            let from = self.content_leading + PICTURE_OFFSET;
            Leading { text: from + wide + PICTURE_GAP, image: Some(from + wide / 2.0), check: self.check }
        } else if item.shown_symbol().is_some() || image_column {
            Leading {
                text: self.content_leading + IMAGE_COLUMN + SPACING + IMAGE_OFFSET,
                image: Some(self.content_leading + IMAGE_COLUMN / 2.0 + IMAGE_OFFSET),
                check: self.check,
            }
        } else {
            Leading { text: self.content_leading, image: None, check: self.check }
        }
    }

    fn decoration(&self, symbol: Symbol, center: Point, color: Color) -> Layer {
        let layer = symbol.layer(DECORATION_SIZE, SymbolWeight::Semibold, color, self.environment.display_scale);
        center_on_pixels(&layer, center, self.environment);
        layer
    }

    /// Shapes a row's title and optional subtitle once, returning them with the row height.
    fn shape_label(&self, item: &MenuItem, leading: Leading, style: TextStyle) -> (Paragraph, Option<Paragraph>, f64) {
        let badge = item.badge.as_ref().map_or(0.0, |badge| self.text(badge, SUBTITLE, WIDTH, 1).width() + GUTTER);
        let width = WIDTH - leading.text - trailing(item) - badge;
        let title = self.text(&item.title, style, width, MOST_LINES);
        let text = TOP_TO_BASELINE + title.drop();
        let (subtitle, height) = match &item.subtitle {
            Some(subtitle) => {
                let subtitle = self.text(subtitle, SUBTITLE, width, MOST_LINES);
                let height = text + TITLE_TO_SUBTITLE + subtitle.drop() + SUBTITLE_TO_BOTTOM;
                (Some(subtitle), height)
            }
            None => (None, text + BASELINE_TO_BOTTOM),
        };
        (title, subtitle, height)
    }

    /// Draws a row's symbol, pre-shaped title and subtitle. Returns the layer of the title and its width.
    #[allow(clippy::too_many_arguments)]
    fn place_label(
        &self,
        parent: &Layer,
        item: &MenuItem,
        area: Rect,
        leading: Leading,
        style: TextStyle,
        title: Paragraph,
        subtitle: Option<Paragraph>,
        flat: bool,
    ) -> (Layer, f64) {
        let appearance = self.environment.appearance;
        let kind = ink(item);
        let (ink, color) = kind.layer(parent, area, appearance, flat);
        let (side, start) = if is_right_to_left() { (Alignment::Trailing, 1.0) } else { (Alignment::Leading, 0.0) };
        let text = text_layer(title.glyphs(0.0, TOP_TO_BASELINE, title.width(), side), color);
        text.set_anchor_point(point(start, 0.5));
        text.set_frame(rect(self.across(leading.text, title.width()), 0.0, title.width(), area.size.height));
        ink.add_sublayer(&text);
        if let Some(picture) = &item.picture
            && let Some(x) = leading.image
        {
            let layer = picture.layer(appearance);
            let Size { width, height } = picture.size();
            let corner = point(self.across(x - width / 2.0, width), (area.size.height - height) / 2.0);
            let corner = point(self.environment.to_pixel(corner.x), self.environment.to_pixel(corner.y));
            layer.set_frame(Rect { origin: corner, size: picture.size() });
            parent.add_sublayer(&layer);
        } else if let Some(symbol) = item.shown_symbol()
            && let Some(x) = leading.image
        {
            let weight = if style == EMPHASIZED { SymbolWeight::Semibold } else { SymbolWeight::Regular };
            let icon = symbol.layer(TITLE.size, weight, color, self.environment.display_scale);
            center_on_pixels(&icon, point(self.across(x, 0.0), area.size.height / 2.0), self.environment);
            ink.add_sublayer(&icon);
        }
        if item.checked {
            ink.add_sublayer(&self.decoration(
                Symbol::CHECKMARK,
                point(self.across(leading.check, 0.0), area.size.height / 2.0),
                color,
            ));
        }
        if let Some(badge) = &item.badge {
            let kind = if item.enabled { Ink::Secondary } else { Ink::Tertiary };
            let (ink, color) = kind.layer(parent, area, appearance, flat);
            let badge = self.text(badge, SUBTITLE, WIDTH, 1);
            let x = WIDTH - trailing(item) - badge.width();
            ink.add_sublayer(&text_layer(self.lines(&badge, x, TOP_TO_BASELINE), color));
        }
        if let Some(subtitle) = subtitle {
            let kind = if item.enabled { Ink::Secondary } else { Ink::Tertiary };
            let (ink, color) = kind.layer(parent, area, appearance, flat);
            let baseline = TOP_TO_BASELINE + title.drop() + TITLE_TO_SUBTITLE;
            ink.add_sublayer(&text_layer(self.lines(&subtitle, leading.text, baseline), color));
        }
        (text, title.width())
    }

    fn enter(&mut self, item: &MenuItem, is_header: bool, frame: Rect, leading: Leading, layer: Layer) {
        self.entries.push(Entry {
            item: item.clone(),
            is_header,
            frame,
            leading,
            highlight: rect(
                frame.origin.x + HIGHLIGHT_INSET,
                frame.origin.y,
                frame.size.width - 2.0 * HIGHLIGHT_INSET,
                frame.size.height,
            ),
            radius: ROW_RADIUS,
            layer,
        });
    }

    fn item(&mut self, item: &MenuItem, image_column: bool) {
        let leading = self.leading(item, image_column);
        let y = self.y;
        let (title, subtitle, height) = self.shape_label(item, leading, TITLE);
        let (layer, area) = self.row(height);
        self.place_label(&layer, item, area, leading, TITLE, title, subtitle, false);
        if item.submenu.is_some() {
            let (ink, color) = Ink::Label.layer(&layer, area, self.environment.appearance, false);
            let center = point(self.across(WIDTH - CHEVRON_FROM_TRAILING, 0.0), area.size.height / 2.0);
            ink.add_sublayer(&self.decoration(Symbol::CHEVRON, center, color));
        }
        self.plain.push(layer.clone());
        self.enter(item, false, area.offset(point(0.0, y)), leading, layer);
    }

    fn header(&mut self, item: &MenuItem, from: Leading) -> Header {
        let image = item.symbol.map(|_| PADDING + IMAGE_COLUMN / 2.0 + IMAGE_OFFSET);
        let text = if image.is_some() { PADDING + IMAGE_COLUMN + SPACING + IMAGE_OFFSET } else { PADDING };
        let own = Leading { text, image, check: self.check };
        let y = self.y;
        let (own_title, own_subtitle, height) = self.shape_label(item, own, EMPHASIZED);
        let (from_title, from_subtitle, _) = self.shape_label(item, from, TITLE);
        let (row, area) = self.row(height);
        let title_layer = Layer::new();
        title_layer.set_frame(area);
        row.add_sublayer(&title_layer);
        let (title_text, title_width) =
            self.place_label(&title_layer, item, area, own, EMPHASIZED, own_title, own_subtitle, true);
        let copy_layer = Layer::new();
        copy_layer.set_frame(area);
        row.add_sublayer(&copy_layer);
        let (copy_text, copy_width) =
            self.place_label(&copy_layer, item, area, from, TITLE, from_title, from_subtitle, true);
        let title = HeaderPart { layer: title_layer, text: title_text, width: title_width };
        let copy = HeaderPart { layer: copy_layer, text: copy_text, width: copy_width };
        let chevron = self.decoration(
            Symbol::CHEVRON,
            point(self.across(WIDTH - CHEVRON_FROM_TRAILING, 0.0), area.size.height / 2.0),
            Ink::Label.color(self.environment.appearance),
        );
        row.add_sublayer(&chevron);
        self.enter(item, true, area.offset(point(0.0, y)), own, row);
        let shift = from.text - own.text;
        Header { title, row: copy, chevron, shift: if is_right_to_left() { -shift } else { shift } }
    }

    fn group(&mut self, items: &[MenuItem], layout: MenuLayout) {
        let available = WIDTH - 2.0 * GROUP_INSET;
        let width = (available / items.len() as f64).floor();
        let rest = available - width * items.len() as f64;
        let widths = (0..items.len()).map(|index| if index == items.len() / 2 { width + rest } else { width });
        let medium = layout == MenuLayout::Medium;
        let captions: Vec<_> = items
            .iter()
            .zip(widths)
            .map(|(item, width)| (item, width, self.text(&item.title, CAPTION, width - 2.0 * CAPTION_MARGIN, 2)))
            .collect();
        let height = if medium {
            let drop = captions.iter().map(|(_, _, caption)| caption.drop()).fold(0.0, f64::max);
            CAPTION_BASELINE + drop + CAPTION_TO_BOTTOM
        } else {
            SMALL_ROW
        };
        let y = self.y;
        let (row, area) = self.row(height);
        let mut x = GROUP_INSET;
        for (item, width, caption) in captions {
            let cell = rect(self.across(x, width), 0.0, width, height);
            x += width;
            let highlight = rect(cell.min_x() + 2.0, SECTION_INSET, width - 4.0, height - 2.0 * SECTION_INSET);
            let layer = Layer::new();
            layer.set_frame(area);
            row.add_sublayer(&layer);
            if item.checked {
                let fill = Layer::new();
                fill.set_frame(highlight);
                fill.set_corner_curve(CornerCurve::Continuous);
                fill.set_corner_radius(GROUP_RADIUS.min(highlight.size.shorter_side() / 2.0));
                fill.set_background(DynamicColor::TERTIARY_SYSTEM_FILL.resolve(self.environment.appearance));
                layer.add_sublayer(&fill);
            }
            let (ink, color) = ink(item).layer(&layer, area, self.environment.appearance, false);
            if let Some(symbol) = item.shown_symbol() {
                let icon = symbol.layer(TITLE.size, SymbolWeight::Regular, color, self.environment.display_scale);
                let middle = if medium { CAPTION_BASELINE / 2.0 } else { height / 2.0 };
                center_on_pixels(&icon, point(cell.center().x, middle), self.environment);
                ink.add_sublayer(&icon);
            }
            if medium {
                let start = cell.min_x() + CAPTION_MARGIN;
                let glyphs = caption.glyphs(start, CAPTION_BASELINE, width - 2.0 * CAPTION_MARGIN, Alignment::Center);
                ink.add_sublayer(&text_layer(glyphs, color));
            }
            let leading = Leading { text: cell.min_x(), image: None, check: self.check };
            self.entries.push(Entry {
                item: item.clone(),
                is_header: false,
                frame: cell.offset(point(0.0, y)),
                leading,
                highlight: highlight.offset(point(0.0, y)),
                radius: GROUP_RADIUS,
                layer,
            });
        }
        self.plain.push(row);
    }
}

fn ink(item: &MenuItem) -> Ink {
    match (item.enabled, item.destructive) {
        (false, _) => Ink::Tertiary,
        (true, true) => Ink::Red,
        (true, false) => Ink::Title,
    }
}

/// The room a row keeps free behind its text.
fn trailing(item: &MenuItem) -> f64 {
    if item.submenu.is_some() { CHEVRON_FROM_TRAILING + CHEVRON_WIDTH / 2.0 + SPACING } else { PADDING }
}

impl MenuList {
    /// `header` is the item a submenu belongs to and where the row of that item starts.
    pub fn new(menu: &Menu, header: Option<(&MenuItem, Leading)>, environment: &Environment, window: &Window) -> Self {
        let sections: Vec<_> = menu.sections.iter().filter(|section| !section.items.is_empty()).collect();
        // What is side by side shows that it is checked in another way.
        let rows = |layout: MenuLayout, items: &[MenuItem]| match layout {
            MenuLayout::Rows => 0,
            MenuLayout::Medium => items.len().min(3),
            MenuLayout::Small => items.len().min(4),
        };
        let checks = sections
            .iter()
            .flat_map(|section| &section.items[rows(section.layout, &section.items)..])
            // The text stays where it is when the first one of a menu that stays open is checked.
            .any(|item| item.checked || item.keeps_open);
        let opens = sections.iter().flat_map(|section| &section.items).any(|item| item.submenu.is_some());
        let pictures = sections.iter().flat_map(|section| &section.items).filter_map(|item| item.picture.as_ref());
        let content_leading = PADDING + if checks { CHECK_COLUMN } else { 0.0 };
        let content = Layer::new();
        content.set_anchor_point(point(0.0, 0.0));
        let highlight = Highlight::new(environment);
        content.add_sublayer(&highlight.layer);
        let mut builder = Builder {
            environment,
            window,
            content: content.clone(),
            entries: Vec::new(),
            plain: Vec::new(),
            content_leading,
            content_trailing: PADDING + if opens { GUTTER } else { 0.0 },
            check: environment.to_pixel(content_leading * 0.5 + CHECK_OFFSET),
            pictures: pictures.map(|picture| picture.size().width).reduce(f64::max),
            y: 0.0,
        };
        let header = header.map(|(item, leading)| {
            builder.y += SECTION_INSET;
            let header = builder.header(item, leading);
            builder.y += SECTION_INSET;
            if !sections.is_empty() {
                builder.separator();
            }
            header
        });
        if header.is_none()
            && let Some(title) = &menu.title
        {
            builder.heading(title, 20.0, 8.0);
        }
        for (index, section) in sections.iter().enumerate() {
            if index > 0 {
                builder.separator();
            }
            let side_by_side = rows(section.layout, &section.items);
            if side_by_side == 0 {
                builder.y += SECTION_INSET;
            }
            if let Some(title) = &section.title {
                builder.heading(title, 12.0, 16.0);
            }
            let (group, below) = section.items.split_at(side_by_side);
            if !group.is_empty() {
                builder.group(group, section.layout);
            }
            let images = below.iter().filter(|item| item.symbol.is_some()).count();
            for item in below {
                builder.item(item, images > below.len() - images);
            }
            if !below.is_empty() {
                builder.y += SECTION_INSET;
            }
        }
        let Builder { entries, plain, y: height, .. } = builder;
        let layer = Layer::new();
        layer.add_sublayer(&content);
        let indicator = Layer::new();
        indicator.set_corner_curve(CornerCurve::Continuous);
        indicator.set_corner_radius(1.5);
        indicator.set_background(match environment.appearance {
            Appearance::Light => Color::white(0.0, 0.35),
            Appearance::Dark => Color::white(1.0, 0.5),
        });
        layer.add_sublayer(&indicator);
        let mut list = Self {
            layer,
            content,
            entries,
            plain,
            header,
            highlight,
            highlighted: None,
            indicator: Indicator { layer: indicator, elapsed: f64::INFINITY, fade_in: 0.0, fade_out: 0.5 },
            height,
            visible: 0.0,
            offset: 0.0,
        };
        list.content.set_bounds(rect(0.0, 0.0, WIDTH, height));
        list.set_expansion(1.0, false);
        list.set_visible(height.min(MOST_HEIGHT));
        list
    }

    pub fn layer(&self) -> &Layer {
        &self.layer
    }

    /// The height of the whole list, as far as a menu shows it.
    pub fn height(&self) -> f64 {
        self.height.min(MOST_HEIGHT)
    }

    pub fn set_visible(&mut self, height: f64) {
        self.visible = height;
        self.scroll_to(self.offset);
    }

    /// Goes on where the list was that this one stands in for.
    pub fn take_over(&mut self, old: &Self) {
        (self.highlight.frame, self.highlight.opacity) = (old.highlight.frame, old.highlight.opacity);
        (self.highlight.opacity.target, self.highlight.radius) = (0.0, old.highlight.radius);
        self.highlight.place();
        self.set_visible(old.visible.min(self.height()));
        self.scroll_to(old.offset);
    }

    pub fn scrolls(&self) -> bool {
        self.height > self.visible + 0.5
    }

    fn scroll_to(&mut self, offset: f64) {
        self.offset = offset.clamp(0.0, (self.height - self.visible).max(0.0));
        self.content.set_position(point(0.0, -self.offset));
        let track = self.visible - 66.0;
        let length = (self.visible / self.height * track).round().max(36.0);
        let way = if self.scrolls() { self.offset / (self.height - self.visible) } else { 0.0 };
        self.indicator.layer.set_hidden(!self.scrolls());
        let side = if is_right_to_left() { 3.0 } else { WIDTH - 6.0 };
        self.indicator.layer.set_frame(rect(side, (33.0 + (track - length) * way).round(), 3.0, length));
        self.indicator.layer.set_opacity(self.indicator.opacity());
    }

    /// Scrolls by hand and shows how far. Returns whether anything moved.
    pub fn scroll_by(&mut self, distance: f64) -> bool {
        if !self.scrolls() {
            return false;
        }
        let before = self.offset;
        self.indicator.restart(0.0, 0.25);
        self.scroll_to(self.offset + distance);
        before != self.offset
    }

    pub fn flash_indicator(&mut self) {
        self.indicator.restart(0.5, 0.5);
    }

    pub fn reveal(&mut self, index: usize) {
        let frame = self.entries[index].frame;
        if frame.min_y() < self.offset {
            self.scroll_to(frame.min_y());
        } else if frame.max_y() > self.offset + self.visible {
            self.scroll_to(frame.max_y() - self.visible);
        }
    }

    /// Where an entry is seen, from the corner of the list.
    pub fn shown_frame(&self, index: usize) -> Rect {
        self.entries[index].frame.offset(point(0.0, -self.offset))
    }

    /// The entry at a point of the list that can be chosen.
    pub fn entry_at(&self, at: Point) -> Option<usize> {
        if !rect(0.0, 0.0, WIDTH, self.visible).contains(at) {
            return None;
        }
        let at = point(at.x, at.y + self.offset);
        self.entries.iter().position(|entry| entry.item.enabled && entry.frame.contains(at))
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.item.id == id)
    }

    pub fn highlighted(&self) -> Option<usize> {
        self.highlighted
    }

    pub fn highlight(&mut self, index: Option<usize>) {
        if self.highlighted == index {
            return;
        }
        self.highlighted = index;
        match index {
            Some(index) => self.highlight.show(self.entries[index].highlight, self.entries[index].radius),
            None => self.highlight.opacity.target = 0.0,
        }
    }

    /// The entry after or before the highlighted one, which the arrow keys go to.
    pub fn neighbor(&self, forwards: bool) -> Option<usize> {
        let mut enabled = (0..self.entries.len()).filter(|&index| self.entries[index].item.enabled);
        match (self.highlighted, forwards) {
            (None, true) => enabled.next(),
            (None, false) => enabled.next_back(),
            (Some(current), true) => enabled.find(|&index| index > current).or(Some(current)),
            (Some(current), false) => enabled.take_while(|&index| index < current).last().or(Some(current)),
        }
    }

    pub fn clear_highlight(&mut self) {
        self.highlighted = None;
        self.highlight.hide_at_once();
    }

    /// Hides the rows that submenus grew out of.
    pub fn conceal(&self, is_hidden: impl Fn(&SharedString) -> bool) {
        for entry in &self.entries {
            entry.layer.set_hidden(is_hidden(&entry.item.id));
        }
    }

    pub fn set_opacity(&self, opacity: f64) {
        self.content.set_opacity(opacity);
    }

    /// How far the title of a submenu has come from the row it grows out of.
    pub fn set_expansion(&self, progress: f64, closing: bool) {
        let progress = progress.clamp(0.0, 1.0);
        for layer in &self.plain {
            layer.set_opacity(if closing { progress } else { 1.0 });
        }
        let Some(header) = &self.header else { return };
        let (title, row) = (&header.title, &header.row);
        let stretch = |part: &HeaderPart, x: f64, opacity: f64, scale: f64| {
            part.layer.set_transform(Affine::translation(x, 0.0));
            part.layer.set_opacity(opacity);
            part.text.set_transform(Affine::scale(scale, 1.0));
        };
        let ratio = if title.width > 0.0 && row.width > 0.0 { row.width / title.width } else { 1.0 };
        stretch(title, header.shift * (1.0 - progress), progress, ratio + (1.0 - ratio) * progress);
        stretch(row, -header.shift * progress, 1.0 - progress, 1.0 + (1.0 / ratio - 1.0) * progress);
        let turn = if is_right_to_left() { -1.0 } else { 1.0 };
        header.chevron.set_transform(Affine::rotation(turn * std::f64::consts::FRAC_PI_2 * progress));
    }

    /// Returns whether it goes on.
    pub fn advance(&mut self, time: f64) -> bool {
        let moves = self.highlight.advance(time);
        let fades = self.scrolls() && self.indicator.elapsed < INDICATOR_WAIT + self.indicator.fade_out;
        if fades {
            self.indicator.elapsed += time;
            self.indicator.layer.set_opacity(self.indicator.opacity());
        }
        moves || fades
    }
}
