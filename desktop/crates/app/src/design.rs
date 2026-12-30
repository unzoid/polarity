//! The few measures, letters and colours everything in the window is made with.

use crate::spinner;
use crate::steer::reach;
use gpui::{
    AnyView, App, Bounds, Context, ElementId, Entity, FocusHandle, FontWeight, Hsla, MouseButton, Pixels, SharedString,
    Window, canvas, div, prelude::*, px,
};
use polarity_backend::backend::Settings;
use polarity_backend::memory::Memory;
use polarity_backend::player::DYSLEXIC_FILES;
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;
use uiui::animation::{Animated, Spring};
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::{flow, moves};
use uiui::geometry::{Rect, Size, rect, size};
use uiui::glass::Appearance;
use uiui::layer::{Contents, CornerCurve, ImageData, Layer};
use uiui::letters::morph;
use uiui::text::{Alignment, Paragraph, TextStyle, text_layer};
use uiui::{GlassButton, GlassButtonEvent, Sheet, Theme, Zoom};

/// The bar at the top of the window. The buttons of the window are as high.
pub const BAR: f32 = 68.0;
/// From the bar to the picture at the top of a page.
pub const BELOW_BAR: f32 = 10.0;
/// How far a sheet stays from the upper and the lower edge of the window.
pub const SHEET_EDGE: f32 = 52.0;
/// Between two cards, and between two rows of them.
pub const GAP: f32 = 20.0;
/// Between two parts of a page.
pub const SECTION_GAP: f32 = 40.0;
/// From the title of a part to what is in it.
pub const HEADING_GAP: f32 = 14.0;
/// How far a page comes from the side it lies on.
pub const SLIDE: f64 = 36.0;
pub const CARD_RADIUS: f64 = 16.0;
pub const HERO_RADIUS: f64 = 28.0;
/// From the edge of a card to what is on it.
pub const CARD_INSET: f64 = 16.0;

pub const DISPLAY: TextStyle = TextStyle::new(44.0, 50.0).weight(FontWeight::BOLD).tracking(-0.022);
pub const PAGE_TITLE: TextStyle = TextStyle::new(34.0, 41.0).weight(FontWeight::BOLD).tracking(-0.022);
pub const TITLE: TextStyle = TextStyle::new(22.0, 28.0).weight(FontWeight::BOLD).tracking(-0.018);
pub const HEADLINE: TextStyle = TextStyle::BODY.weight(FontWeight::SEMIBOLD).tracking(-0.012);
pub const SMALL_HEADLINE: TextStyle = TextStyle::new(14.0, 18.0).weight(FontWeight::SEMIBOLD);

/// Cards on a sheet are three in a row, whatever they show.
pub const COLUMNS: usize = 3;
pub const SMALL_GAP: f32 = 14.0;
/// From the edge of a sheet to what is on it.
pub const SHEET_INSET: f32 = 28.0;

/// All sheets are as wide. The library puts them in the middle, as far from the upper edge as from the lower one.
pub fn sheet_width(window: &Window) -> f32 {
    (f32::from(window.viewport_size().width) * 0.56).clamp(680.0, 960.0).round()
}

pub fn sheet_height(window: &Window) -> f32 {
    f32::from(window.viewport_size().height) - 2.0 * SHEET_EDGE
}

/// The picture at the top of a title's sheet. It has the shape of a card as long as there is room.
pub fn header(window: &Window) -> Size {
    let width = sheet_width(window);
    size(width.into(), (width * 9.0 / 16.0).min(sheet_height(window) * 0.62).round().into())
}

/// How large a logo gets at most on that picture, and how far it is from its lower edge.
pub const HEADER_LOGO: [f64; 2] = [340.0, 112.0];
pub const HEADER_INSET: f64 = 22.0;
/// A line of text has room below its letters, so a name goes this much lower than a logo.
pub const NAME_DROP: f64 = 6.0;

/// A view on a sheet over the page, which grows out of what `zoom` says. `focus` hears of its keys.
pub fn sheet(
    view: impl Into<AnyView>,
    label: impl Into<SharedString>,
    focus: FocusHandle,
    zoom: Zoom,
    window: &Window,
) -> Sheet {
    // Higher than any window, which means as high as there is room.
    Sheet::new(view, label).size(gpui::size(px(sheet_width(window)), px(1e5))).zoom(zoom).focus(focus)
}

/// A button of glass that does something with the view it is on.
pub fn button<V: 'static>(
    make: impl FnOnce(&mut Context<GlassButton>) -> GlassButton,
    window: &mut Window,
    cx: &mut Context<V>,
    act: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> Entity<GlassButton> {
    let button = cx.new(make);
    cx.subscribe_in(&button, window, move |view, _, event: &GlassButtonEvent, window, cx| {
        if *event == GlassButtonEvent::Pressed {
            act(view, window, cx);
        }
    })
    .detach();
    button
}

/// A button of glass the arrow keys can go to. While it waits there is a spinner on it.
pub fn glass(button: &Entity<GlassButton>, window: &mut Window, cx: &mut App) -> gpui::Div {
    let (waits, is_prominent) = {
        let button = button.read(cx);
        (button.shows_busy(), button.is_prominent())
    };
    let ink = if is_prominent { gpui::white() } else { color(DynamicColor::LABEL, window, cx) };
    let spinner = flow("spinner").keeps_size().items(waits.then(|| ("spinner", spinner::SMALL.sized(18.0, ink))));
    let above = div()
        .id(("waits", button.entity_id()))
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(spinner);
    reach(button, window, cx).child(above)
}

/// How pictures of episodes are that nobody has seen, as they could tell too much.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stills {
    Shown,
    /// Out of focus.
    Dim,
    /// The picture of the show is there instead.
    Hidden,
}

/// What the settings change in how pages look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Looks {
    /// How many more cards are beside each other than there would be.
    pub columns: isize,
    pub shows_going: bool,
    pub stills: Stills,
    pub hides_words: bool,
}

thread_local! {
    static LOOKS: Cell<Looks> = const { Cell::new(Looks { columns: 0, shows_going: true, stills: Stills::Shown, hides_words: false }) };
}

/// Read for every frame, so it isn't looked up in the settings each time.
pub fn looks() -> Looks {
    LOOKS.get()
}

/// Where cards go in a window of some width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub width: f32,
    pub margin: f32,
    pub columns: usize,
    pub card: Size,
}

impl Grid {
    pub fn of(width: f32) -> Self {
        let margin = if width < 900.0 { 24.0 } else { 40.0 };
        let columns: usize = match width {
            ..1000.0 => 3,
            ..1560.0 => 4,
            ..2000.0 => 5,
            ..2600.0 => 6,
            ..3200.0 => 7,
            ..3800.0 => 8,
            _ => 9,
        };
        let columns = columns.saturating_add_signed(looks().columns).max(2);
        let room = width - 2.0 * margin - GAP * (columns - 1) as f32;
        let card = (room / columns as f32).floor();
        Self { width, margin, columns, card: size(card.into(), (card * 9.0 / 16.0).round().into()) }
    }

    /// From one card to the next.
    pub fn step(&self) -> f32 {
        self.card.width as f32 + GAP
    }

    /// From one row to the next.
    pub fn row(&self) -> f32 {
        self.card.height as f32 + GAP
    }

    /// Where a card is, from the left of the window and from the first row.
    pub fn place(&self, index: usize) -> [f32; 2] {
        let (row, column) = (index / self.columns, index % self.columns);
        [self.margin + column as f32 * self.step(), row as f32 * self.row()]
    }

    /// Which of `count` cards are seen in a room of `height` that begins `from` below the first row.
    pub fn seen(&self, count: usize, from: f32, height: f32) -> std::ops::Range<usize> {
        let first = (from / self.row()).floor().max(0.0) as usize;
        let last = ((from + height) / self.row()).ceil().max(0.0) as usize;
        (first * self.columns).min(count)..(last * self.columns).min(count)
    }
}

/// The font Polarity has of its own, and what the settings write for the other one.
const FAMILY: &str = "Polarity Sans";
pub const INTER: &str = "inter";

/// Call it once, before opening windows.
pub fn add_fonts(cx: &App) -> anyhow::Result<()> {
    let own: [&[u8]; 4] = [
        include_bytes!("../fonts/PolaritySans-Regular.ttf"),
        include_bytes!("../fonts/PolaritySans-Medium.ttf"),
        include_bytes!("../fonts/PolaritySans-SemiBold.ttf"),
        include_bytes!("../fonts/PolaritySans-Bold.ttf"),
    ];
    let all = own.into_iter().chain(DYSLEXIC_FILES.map(|(_, bytes)| bytes));
    cx.text_system().add_fonts(all.map(Cow::Borrowed).collect())
}

/// Colours, letters and movement as the settings want them, or in the appearance the command line asks for.
pub fn dress(settings: &Settings, memory: &Memory, wanted: Option<Appearance>, cx: &mut App) {
    LOOKS.set(Looks {
        columns: match settings.card_size.as_str() {
            "small" => 1,
            "large" => -1,
            _ => 0,
        },
        shows_going: settings.show_continue_watching,
        stills: match (settings.hide_episode_thumbs, memory.blurs_stills) {
            (false, _) => Stills::Shown,
            (true, true) => Stills::Dim,
            (true, false) => Stills::Hidden,
        },
        hides_words: settings.hide_episode_descriptions,
    });
    uiui::set_font((settings.ui_font != INTER).then_some(FAMILY));
    let appearance = wanted.or(match settings.color_scheme.as_str() {
        "light" => Some(Appearance::Light),
        "system" => None,
        _ => Some(Appearance::Dark),
    });
    uiui::set_deep(memory.deepens_dark);
    let theme = Theme { appearance, ..cx.try_global::<Theme>().copied().unwrap_or_default() };
    cx.set_global(theme);
    match settings.reduce_motion.as_str() {
        "on" => cx.set_reduce_motion(true),
        "off" => cx.set_reduce_motion(false),
        _ => {}
    }
    cx.refresh_windows();
}

pub fn appearance(window: &Window, cx: &App) -> Appearance {
    cx.try_global::<Theme>().and_then(|theme| theme.appearance).unwrap_or_else(|| match window.appearance() {
        gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight => Appearance::Light,
        gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark => Appearance::Dark,
    })
}

pub fn color(color: DynamicColor, window: &Window, cx: &App) -> Hsla {
    color.hsla(appearance(window, cx))
}

/// What stands for the keyboard's focus. It has to be seen from a couch on a television.
pub fn focus(window: &Window, cx: &App) -> Hsla {
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    color(if theme.lights_focus { DynamicColor::LABEL } else { theme.tint }, window, cx)
}

/// Counts how often a list that is scrolled changed, for the flow it is in. What comes into an empty one is
/// in the places that were kept for it.
#[derive(Default)]
pub struct Turns {
    order: Vec<SharedString>,
    count: usize,
}

impl Turns {
    pub fn of(&mut self, order: impl Iterator<Item = SharedString>) -> usize {
        let mut idx = 0;
        let mut next: Option<Vec<SharedString>> = None;
        for item in order {
            if let Some(vec) = &mut next {
                vec.push(item);
            } else if self.order.get(idx) != Some(&item) {
                let mut vec = Vec::with_capacity(self.order.len().max(idx + 1));
                vec.extend(self.order[..idx].iter().cloned());
                vec.push(item);
                next = Some(vec);
            }
            idx += 1;
        }
        if let Some(vec) = next {
            self.count += usize::from(!self.order.is_empty());
            self.order = vec;
        } else if idx != self.order.len() {
            self.count += usize::from(!self.order.is_empty());
            self.order.truncate(idx);
        }
        self.count
    }
}

/// Goes to `to` instead of being there at once, and draws the window again until it is. What `id` is for is there from the start.
pub fn glide(id: impl Into<ElementId>, to: f64, window: &mut Window, cx: &mut App) -> f64 {
    glide_with(id, to, moves(), window, cx)
}

/// The same on another spring.
pub fn glide_with(id: impl Into<ElementId>, to: f64, spring: Spring, window: &mut Window, cx: &mut App) -> f64 {
    let state = window.use_keyed_state(id, cx, |_, _| (Animated::at(to), None::<Instant>));
    let (now, is_still) = (cx.background_executor().now(), cx.reduce_motion());
    let (value, goes_on) = state.update(cx, |(value, last), _| {
        value.target = to;
        if is_still {
            *value = Animated::at(to);
        }
        value.advance(spring, last.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64().min(0.05)));
        let goes_on = value.settle(0.002, 0.02);
        *last = goes_on.then_some(now);
        (value.value, goes_on)
    });
    if goes_on {
        window.request_animation_frame();
    }
    value
}

/// How far the mouse pushes `view` in, from 0 to 1, for what is drawn on it.
pub fn push(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> (f64, Pushed) {
    let id = id.into();
    let held = window.use_keyed_state((id.clone(), "held"), cx, |_, _| false);
    let to = f64::from(*held.read(cx));
    let value = glide_with((id, "pushed"), to, Spring::from_response(0.22, 1.0), window, cx);
    (value.clamp(0.0, 1.0), Pushed(held))
}

/// Whether the mouse holds something down.
pub struct Pushed(Entity<bool>);

impl Pushed {
    pub fn by<E: InteractiveElement>(self, view: E) -> E {
        let [down, up, out] = [true, false, false].map(|to| {
            let held = self.0.clone();
            move |cx: &mut App| {
                if *held.read(cx) != to {
                    held.update(cx, |held, cx| {
                        *held = to;
                        cx.notify();
                    });
                }
            }
        });
        view.on_mouse_down(MouseButton::Left, move |_, _, cx| down(cx))
            .on_mouse_up(MouseButton::Left, move |_, _, cx| up(cx))
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| out(cx))
    }
}

/// The nearest place between two pixels.
pub fn snap(value: f64, window: &Window) -> f64 {
    let scale = f64::from(window.scale_factor());
    (value * scale).round() / scale
}

/// Something else whenever text that is kept has to be shaped again.
pub fn lettering(window: &Window) -> u32 {
    window.scale_factor().to_bits() ^ uiui::font_turn()
}

/// Text in the font of the app, also where no element is being painted.
pub fn paragraph(text: &SharedString, style: TextStyle, width: f64, lines: usize, window: &Window) -> Paragraph {
    Paragraph::with_font(text, uiui::font(), style, width, lines, window)
}

/// Text as a layer, its first line beginning at `y`.
pub fn text_at(text: &Paragraph, x: f64, y: f64, color: Color, window: &Window) -> Layer {
    let baseline = snap(y + text.baseline_in_line(), window);
    let side = if window.is_right_to_left() { Alignment::Trailing } else { Alignment::Leading };
    text_layer(text.glyphs(x, baseline, text.width(), side), color)
}

/// The same at the top of a place, where one begins to read.
pub fn text_in(text: &Paragraph, place: Bounds<Pixels>, color: Color, window: &Window) -> Layer {
    let free = f64::from(f32::from(place.size.width)) - text.width();
    let x = if window.is_right_to_left() { free } else { 0.0 };
    text_at(text, snap(x, window), 0.0, color, window)
}

/// Where something `wide` is in a picture as wide as `whole`, when it is `x` from where one begins to read.
pub fn begin(x: f64, wide: f64, whole: f64) -> f64 {
    if gpui::is_right_to_left() { whole - x - wide } else { x }
}

/// Something with round corners, and the layer for what is in it. All of that is cut at once. Cut one by
/// one, the lower things would shine through the upper ones along the edge.
pub fn rounded(frame: Rect, radius: f64) -> [Layer; 2] {
    let [clip, inside] = std::array::from_fn(|_| Layer::new());
    clip.set_frame(frame);
    clip.set_corner_radius(radius);
    clip.set_corner_curve(CornerCurve::Continuous);
    clip.set_masks_to_bounds(true);
    inside.set_frame(Rect::from_size(frame.size));
    inside.set_isolates(true);
    clip.add_sublayer(&inside);
    [clip, inside]
}

/// The picture of a drawing, in pixels.
pub fn raster(svg: &[u8], width: u32, height: u32, renderer: &gpui::SvgRenderer) -> Option<Rc<ImageData>> {
    let drawing = renderer.parse_svg(svg).ok()?;
    let extent = gpui::size(gpui::DevicePixels(width as i32), gpui::DevicePixels(height as i32));
    let image = renderer.render_parsed(&drawing, gpui::SvgSize::ExactSize(extent)).ok()?;
    let extent = image.size(0);
    let (width, height) = (extent.width.0 as u32, extent.height.0 as u32);
    let mut pixels = image.as_bytes(0)?.to_vec();
    // GPUI keeps the alpha apart from the colours, and layers want them multiplied by it.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        pixel[..3].iter_mut().for_each(|value| *value = ((u16::from(*value) * alpha + 127) / 255) as u8);
    }
    Some(Rc::new(ImageData::new(width, height, pixels)))
}

/// A fade between two colours, from the top of `frame` to its bottom.
pub fn fade(frame: Rect, from: Color, to: Color) -> Layer {
    let layer = Layer::new();
    layer.set_frame(frame);
    layer.set_contents(Contents::Gradient {
        colors: [from, to],
        start: uiui::geometry::point(0.5, 0.0),
        end: uiui::geometry::point(0.5, 1.0),
    });
    layer
}

/// One line of large text, set as tight as its size asks for. GPUI can't change the gaps between letters.
pub fn heading(text: impl Into<SharedString>, style: TextStyle, color: DynamicColor, window: &Window) -> gpui::Div {
    let text = text.into();
    let line = paragraph(&text, style, 1e6, 1, window);
    let (width, height) = (line.width().ceil() as f32, style.line_height as f32);
    div().flex_none().w(px(width)).h(px(height)).child(
        canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let color = color.resolve(appearance(window, cx));
                let layer = text_in(&line, bounds, color, window);
                uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
            },
        )
        .size_full(),
    )
}

/// The same for a line that may say something else later, and turns into that.
pub fn title(id: &'static str, text: impl Into<SharedString>, style: TextStyle) -> gpui::Div {
    div().flex_none().h(px(style.line_height as f32)).child(morph(id, text).style(style))
}

/// A paragraph that knows how high it is before it is placed.
pub struct Words {
    text: Paragraph,
    pub height: f32,
    color: DynamicColor,
    is_centered: bool,
}

impl Words {
    pub fn new(
        text: &SharedString,
        style: TextStyle,
        color: DynamicColor,
        width: f32,
        lines: usize,
        window: &Window,
    ) -> Self {
        let text = paragraph(text, style, width.into(), lines, window);
        let height = text.line_count() as f32 * style.line_height as f32;
        Self { text, height, color, is_centered: false }
    }

    /// Each line in the middle.
    pub fn centered(self) -> Self {
        Self { is_centered: true, ..self }
    }

    pub fn element(self) -> impl IntoElement {
        let Self { text, height, color, is_centered } = self;
        canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let color = color.resolve(appearance(window, cx));
                let layer = if is_centered {
                    let x = snap((f64::from(f32::from(bounds.size.width)) - text.width()) / 2.0, window);
                    let baseline = snap(text.baseline_in_line(), window);
                    text_layer(text.glyphs(x, baseline, text.width(), Alignment::Center), color)
                } else {
                    text_in(&text, bounds, color, window)
                };
                uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
            },
        )
        .w_full()
        .h(px(height))
    }
}

/// A shape with the continuous corners of UIKit, which GPUI's own rounded boxes don't have, behind what is
/// in its `relative` parent.
pub fn plate(color: DynamicColor, radius: f64) -> impl IntoElement {
    canvas(|_, _, _| {}, move |bounds, (), window, cx| plate_at(color, radius)(bounds, 1.0, window, cx))
        .absolute()
        .inset_0()
}

/// Draws the same shape at some place, with some light from 0 to 1.
pub fn plate_at(color: DynamicColor, radius: f64) -> impl FnOnce(Bounds<Pixels>, f32, &mut Window, &mut App) + 'static {
    move |bounds, light, window, cx| {
        let layer = Layer::new();
        let side = |side: Pixels| f64::from(f32::from(side));
        layer.set_frame(rect(0.0, 0.0, side(bounds.size.width), side(bounds.size.height)));
        layer.set_corner_radius(radius);
        layer.set_corner_curve(CornerCurve::Continuous);
        layer.set_background(color.resolve(appearance(window, cx)));
        layer.set_opacity(light.into());
        uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
    }
}

/// `2024-05-17T00:00:00.000Z` as `17 May 2024`.
pub fn day(date: &str) -> Option<String> {
    Some(polarity_backend::words::full_day(date.get(..10)?.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_cards_in_the_window_are_seen() {
        let grid = Grid::of(1600.0);
        let (row, columns) = (grid.row(), grid.columns);
        assert_eq!(grid.seen(500, 0.0, 2.0 * row), 0..2 * columns);
        assert_eq!(grid.seen(500, 1.5 * row, row), columns..3 * columns);
        assert_eq!(grid.seen(500, -200.0, 100.0), 0..0, "the first one is still below");
        assert_eq!(grid.seen(3, 5.0 * row, row), 3..3);
        assert_eq!(grid.place(columns + 1), [grid.margin + grid.step(), row]);
    }

    #[test]
    fn cards_fill_the_width_of_every_window() {
        for width in (760..4000).step_by(7) {
            let grid = Grid::of(width as f32);
            let used = grid.step() * grid.columns as f32 - GAP + 2.0 * grid.margin;
            assert!((0.0..grid.columns as f32).contains(&(width as f32 - used)), "{width}: {used}");
            assert!((210.0..460.0).contains(&grid.card.width), "{width}: cards of {}", grid.card.width);
        }
    }
}
