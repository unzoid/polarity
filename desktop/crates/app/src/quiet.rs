//! Controls that are only words or an icon until the mouse is over them.

use crate::design::{self, color};
use crate::steer::spot;
use gpui::{App, FocusHandle, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*, px};
use uiui::colors::DynamicColor;
use uiui::letters::morph;
use uiui::{Symbol, Theme};

pub const HEIGHT: f32 = 32.0;
pub const RADIUS: f32 = 10.0;
/// How large a button with only an icon is.
pub const TOOL: f32 = 36.0;
const INSET: f32 = 12.0;

/// A button that is only an icon.
pub fn tool(
    id: &'static str,
    symbol: Symbol,
    label: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let focus = window
        .use_keyed_state((gpui::ElementId::from("focus"), id), cx, |_, cx| cx.focus_handle().tab_stop(true))
        .read(cx)
        .clone();
    tool_with(&focus, id, symbol, label, window, cx)
}

/// The same with a focus that is known elsewhere.
pub fn tool_with(
    focus: &FocusHandle,
    id: &'static str,
    symbol: Symbol,
    label: &'static str,
    window: &Window,
    cx: &App,
) -> Stateful<gpui::Div> {
    let ink = if is_lit(focus, window, cx) { DynamicColor::SYSTEM_BACKGROUND } else { DynamicColor::LABEL };
    tool_bare(focus, id, label, window, cx).child(symbol.icon(14.0, ink))
}

/// The same with nothing in it yet.
pub fn tool_bare(
    focus: &FocusHandle,
    id: &'static str,
    label: &'static str,
    window: &Window,
    cx: &App,
) -> Stateful<gpui::Div> {
    let ink = color(DynamicColor::LABEL, window, cx);
    let [hover, press] =
        [DynamicColor::TERTIARY_SYSTEM_FILL, DynamicColor::SYSTEM_FILL].map(|fill| color(fill, window, cx));
    let (ring, is_lit) = (design::focus(window, cx), is_lit(focus, window, cx));
    let light = ink;
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .track_focus(focus)
        .flex_none()
        .w(px(TOOL))
        .h(px(TOOL))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(ink)
        .hover(move |style| style.bg(hover))
        .active(move |style| style.bg(press))
        .map(|view| match is_lit {
            true => view.bg(light),
            false => view.focus_visible(move |style| style.border_2().border_color(ring)),
        })
}

/// Whether something with `focus` is to be filled with light, as the buttons of the library are.
pub fn is_lit(focus: &FocusHandle, window: &Window, cx: &App) -> bool {
    cx.global::<Theme>().lights_focus && focus.is_focused(window) && window.is_focus_visible()
}

/// One of several things to choose, with how many there are of it.
pub fn chip(
    id: impl Into<SharedString>,
    name: impl Into<SharedString>,
    count: Option<usize>,
    chosen: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let name = name.into();
    plain_chip(id, name.clone(), chosen, window, cx)
        .child(div().min_w_0().truncate().child(name))
        .children(count.map(|count| div().flex_none().opacity(0.55).child(morph("count", count.to_string()))))
}

/// The same with nothing on it yet.
pub fn plain_chip(
    id: impl Into<SharedString>,
    name: impl Into<SharedString>,
    chosen: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let id = id.into();
    let tint = color(cx.global::<Theme>().tint, window, cx);
    let label = color(DynamicColor::LABEL, window, cx);
    let (ground, hover, ink) = if chosen {
        (tint, tint.opacity(0.88), gpui::white())
    } else {
        let [ground, hover] =
            [DynamicColor::TERTIARY_SYSTEM_FILL, DynamicColor::SYSTEM_FILL].map(|fill| color(fill, window, cx));
        (ground, hover, label)
    };
    let (focus, place) = spot(&id, window, cx);
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .aria_selected(chosen)
        .track_focus(&focus)
        .relative()
        .flex_none()
        .max_w_full()
        .h(px(HEIGHT))
        .px(px(INSET))
        .rounded(px(RADIUS))
        .flex()
        .items_center()
        .gap(px(7.0))
        .fades()
        .bg(ground)
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.border_2().border_color(label))
        .text_size(px(13.0))
        .line_height(px(17.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .child(place)
}
