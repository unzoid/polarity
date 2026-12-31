//! What a window has at its top: something to move it by, and its buttons, as Windows has them, in the colours of
//! the app. macOS puts its own there. Linux gets the same as Windows, but nobody there does what they are for.

use gpui::{App, Div, Stateful, Window, WindowControlArea, div, prelude::*};
#[cfg(not(target_os = "macos"))]
use {
    crate::design::{BAR, color},
    gpui::{Bounds, ContentMask, Hsla, PathBuilder, Pixels, Role, canvas, point, px, quad, size},
    polarity_backend::words::t,
    uiui::colors::DynamicColor,
};

#[cfg(not(target_os = "macos"))]
const WIDTH: f32 = 40.0;
/// What is seen below the mouse, as round as with the buttons beside it.
#[cfg(not(target_os = "macos"))]
const PLATE: f32 = 36.0;
#[cfg(not(target_os = "macos"))]
const GLYPH: f32 = 10.0;
/// From the last of them to the edge of the window, as far as it is to the upper one.
#[cfg(not(target_os = "macos"))]
const BESIDE: f32 = (BAR - WIDTH) / 2.0;
/// The same to what is seen below the mouse on it.
pub const INSET: f32 = if cfg!(target_os = "macos") { 0.0 } else { 16.0 };
/// How much of the bar all of them take, on the right and on the left.
#[cfg(not(target_os = "macos"))]
pub const BUTTONS: f32 = 3.0 * WIDTH + BESIDE;
#[cfg(target_os = "macos")]
pub const BUTTONS: f32 = 12.0;
const LEFT: f32 = if cfg!(target_os = "macos") { 92.0 } else { 0.0 };

/// Pictures can be made without them, as a Mac shows an app in full screen: `POLARITY_BARE=1`.
pub fn is_bare() -> bool {
    cfg!(feature = "picture") && std::env::var_os("POLARITY_BARE").is_some()
}

/// How much of that is where the bar begins, which is at the right in some languages.
pub fn before() -> f32 {
    if gpui::is_right_to_left() { 0.0 } else { LEFT }
}

/// How much of it is where the bar ends.
pub fn after() -> f32 {
    LEFT - before()
}

/// The window is moved by it.
pub fn drags(id: &'static str) -> Stateful<Div> {
    let area = div().id(id).window_control_area(WindowControlArea::Drag);
    #[cfg(not(windows))]
    let area = area.on_mouse_down(gpui::MouseButton::Left, |press, window, _| match press.click_count {
        2 if cfg!(target_os = "macos") => window.titlebar_double_click(),
        2 => window.zoom_window(),
        _ => window.start_window_move(),
    });
    area
}

/// What a window without a frame is made larger and smaller by. Only Linux has none of its own.
pub fn edges(window: &Window) -> Vec<Stateful<Div>> {
    #[cfg(target_os = "linux")]
    if let gpui::Decorations::Client { .. } = window.window_decorations()
        && !window.is_maximized()
        && !window.is_fullscreen()
    {
        use gpui::{CursorStyle, ResizeEdge};
        const SIDE: f32 = 5.0;
        const CORNER: f32 = 14.0;
        let edge = |id: &'static str, edge: ResizeEdge, cursor: CursorStyle| {
            let area = div().id(id).absolute().occlude().cursor(cursor);
            area.on_mouse_down(gpui::MouseButton::Left, move |_, window, _| window.start_window_resize(edge))
        };
        let corner = |id, side, cursor| edge(id, side, cursor).size(px(CORNER));
        return vec![
            edge("top edge", ResizeEdge::Top, CursorStyle::ResizeUpDown).top_0().left_0().w_full().h(px(SIDE)),
            edge("bottom edge", ResizeEdge::Bottom, CursorStyle::ResizeUpDown).bottom_0().left_0().w_full().h(px(SIDE)),
            edge("left edge", ResizeEdge::Left, CursorStyle::ResizeLeftRight).top_0().left_0().h_full().w(px(SIDE)),
            edge("right edge", ResizeEdge::Right, CursorStyle::ResizeLeftRight).top_0().right_0().h_full().w(px(SIDE)),
            corner("top left", ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight).top_0().left_0(),
            corner("top right", ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft)
                .top_0()
                .right_0()
                .size(px(SIDE)),
            corner("bottom left", ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft).bottom_0().left_0(),
            corner("bottom right", ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight).bottom_0().right_0(),
        ];
    }
    let _ = window;
    Vec::new()
}

#[cfg(target_os = "macos")]
pub const GLASS: [f32; 2] = [0.0; 2];

/// macOS has them on the left, and draws them itself.
#[cfg(target_os = "macos")]
pub fn buttons(_: f32, _: [f32; 2], _: &Window, _: &App) -> impl IntoElement + use<> {
    gpui::Empty
}

#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Line,
    Square,
    /// One square before another.
    Squares,
    Cross,
}

#[cfg(not(target_os = "macos"))]
impl Mark {
    /// Fills whole pixels, which the letters of a font don't at this size. It has the colour of text.
    fn paint(self, bounds: Bounds<Pixels>, window: &mut Window) {
        let ink = window.text_style().color;
        let scale = window.scale_factor();
        let snap = |at: Pixels| px((f32::from(at) * scale).round() / scale);
        let thick = px(scale.round().max(1.0) / scale);
        let whole = Bounds::new(point(snap(bounds.left()), snap(bounds.top())), bounds.size.map(snap));
        let square = |frame: Bounds<Pixels>, window: &mut Window| {
            let none = gpui::transparent_black();
            window.paint_quad(quad(frame, px(2.0), none, thick, ink, gpui::BorderStyle::Solid));
        };
        match self {
            Self::Line => {
                let top = snap(whole.center().y - thick / 2.0);
                let line = Bounds::new(point(whole.left(), top), size(whole.size.width, thick));
                window.paint_quad(gpui::fill(line, ink));
            }
            Self::Square => square(whole, window),
            Self::Squares => {
                let apart = snap(px(2.0));
                let small = whole.size.map(|side| side - apart);
                square(Bounds::new(whole.origin + point(px(0.0), apart), small), window);
                // Of the one behind only two edges are seen.
                let behind = Bounds::new(whole.origin + point(apart, px(0.0)), small);
                let above = Bounds::new(whole.origin, size(whole.size.width, apart));
                let beside = Bounds::new(point(whole.right() - apart, whole.top()), size(apart, small.height));
                for bounds in [above, beside] {
                    window.with_content_mask(Some(ContentMask { bounds }), |window| square(behind, window));
                }
            }
            Self::Cross => {
                let [left, right] = [whole.left(), whole.right()];
                let [top, bottom] = [whole.top(), whole.bottom()];
                for (from, to) in [(point(left, top), point(right, bottom)), (point(right, top), point(left, bottom))] {
                    let mut line = PathBuilder::stroke(thick * 1.15);
                    line.move_to(from);
                    line.line_to(to);
                    if let Ok(line) = line.build() {
                        window.paint_path(line, ink);
                    }
                }
            }
        }
    }
}

/// How large the glass is they are on over a film.
#[cfg(not(target_os = "macos"))]
pub const GLASS: [f32; 2] = [3.0 * WIDTH - (WIDTH - PLATE), PLATE];

/// They are as white as what is behind them is `dark`, whatever the pages are. `moved` is how far they are to the left
/// and down from their own place. The last one still reaches to the corner, where nobody can miss it.
///
/// Windows only hears of the one that maximizes, for the layouts it shows over it. Over the others it would show
/// its own old labels.
#[cfg(not(target_os = "macos"))]
pub fn buttons(dark: f32, moved: [f32; 2], window: &Window, cx: &App) -> impl IntoElement + use<> {
    let glyphs = if window.is_window_active() { DynamicColor::LABEL } else { DynamicColor::SECONDARY_LABEL };
    let whiter = |own: Hsla| Hsla { l: own.l + (1.0 - own.l) * dark, s: own.s * (1.0 - dark), ..own };
    let label = whiter(color(DynamicColor::LABEL, window, cx));
    let hover = color(DynamicColor::TERTIARY_SYSTEM_FILL, window, cx);
    let button = |area, name: &'static str, mark: Mark| {
        let closes = area == WindowControlArea::Close;
        let is_native = cfg!(windows) && area == WindowControlArea::Max;
        div()
            .id(name)
            .group(name)
            .role(Role::Button)
            .aria_label(name)
            .map(|button| match is_native {
                true => button.window_control_area(area),
                false => button.on_click(move |_, window, cx| match area {
                    WindowControlArea::Min => window.minimize_window(),
                    WindowControlArea::Close => window.close_window(cx),
                    _ => window.zoom_window(),
                }),
            })
            .w(px(WIDTH + if closes { BESIDE + moved[0] } else { 0.0 }))
            .h_full()
            .flex()
            .items_center()
            .pl(px((WIDTH - PLATE) / 2.0))
            .child(
                div()
                    // Without one, what is on it keeps its colour.
                    .id("plate")
                    .size(px(PLATE))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .group_hover(name, move |style| style.bg(hover).text_color(label))
                    .child(
                        canvas(|_, _, _| {}, move |bounds, (), window, _| mark.paint(bounds, window)).size(px(GLYPH)),
                    ),
            )
    };
    let (name, mark) =
        if window.is_maximized() { (t("Restore"), Mark::Squares) } else { (t("Maximize"), Mark::Square) };
    div()
        .absolute()
        .top_0()
        .right_0()
        .h(px(BAR + 2.0 * moved[1]))
        .flex()
        .occlude()
        .text_color(whiter(color(glyphs, window, cx)))
        .child(button(WindowControlArea::Min, t("Minimize"), Mark::Line))
        .child(button(WindowControlArea::Max, name, mark))
        .child(button(WindowControlArea::Close, t("Close"), Mark::Cross))
}
