//! Keys, and the buttons of controllers as a plan shows them.

use crate::design::{color, glide_with};
use crate::pad::{Button, Make};
use gpui::{
    AnyElement, App, BoxShadow, Div, ElementId, FontWeight, Hsla, SharedString, Stateful, Window, black, div,
    linear_color_stop, linear_gradient, prelude::*, px, white,
};
use uiui::Drawing;
use uiui::animation::Spring;
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::moves;

/// How high a key is, how much of that is its front, and how far it goes down. Whole pixels at every scale, as it
/// would not look the same in every row otherwise.
const HEIGHT: f32 = 32.0;
const FRONT: f32 = 4.0;
const TRAVEL: f32 = 3.0;
pub const RADIUS: f32 = 8.0;
/// The top of a key, and what it is like below the mouse.
pub const TOP: DynamicColor = DynamicColor { light: Color::hex(0xfafafb), dark: Color::hex(0x434347) };
pub const TOUCHED: DynamicColor = DynamicColor { light: Color::hex(0xededf0), dark: Color::hex(0x515156) };

/// How far down a key is, from 0 to 1.
pub fn pressed(id: SharedString, is_down: bool, window: &mut Window, cx: &mut App) -> f32 {
    let spring = if is_down { Spring::from_response(0.08, 1.0) } else { moves() };
    glide_with(id, f64::from(u8::from(is_down)), spring, window, cx) as f32
}

/// One key of a shortcut. As it is pressed there is less to see of its front.
pub fn key(id: impl Into<ElementId>, pressed: f32, window: &Window, cx: &App) -> Stateful<Div> {
    let is_dark = color(DynamicColor::LABEL, window, cx).l > 0.5;
    let [front, line, below, light] = if is_dark { [0.34, 0.55, 0.42, 0.17] } else { [0.24, 0.14, 0.14, 0.3] };
    let down = TRAVEL * pressed;
    let edge = |y: f32, color: Hsla| BoxShadow::new(px(0.0), px(y), color);
    let shine = linear_gradient(
        180.0,
        linear_color_stop(white().opacity(0.055), 0.0),
        linear_color_stop(white().opacity(0.0), 0.8),
    );
    div()
        .id(id)
        .fades()
        .relative()
        .mt(px(down))
        .h(px(HEIGHT - down))
        .min_w(px(HEIGHT))
        .px(px(10.0))
        .pb(px(FRONT - down))
        .rounded(px(RADIUS))
        .flex()
        .items_center()
        .justify_center()
        .shadow(vec![
            edge(0.0, black().opacity(line)).spread_radius(px(0.75)),
            edge(2.0 - 1.5 * pressed, black().opacity(below)).blur_radius(px(4.0 - 2.0 * pressed)),
            edge(down - FRONT, black().opacity(front)).inset(),
            edge(1.0, white().opacity(light)).inset(),
        ])
        .child(div().absolute().top_0().left_0().right_0().bottom(px(FRONT - down)).rounded(px(RADIUS)).bg(shine))
}

/// How high the drawings of buttons are.
const SIDE: f32 = 28.0;

const fn lines(path: &'static str, tenths: u32) -> Drawing {
    Drawing::lines(path, [0, 0, 28, 28], tenths)
}

const fn wide(path: &'static str) -> Drawing {
    Drawing::lines(path, [0, 0, 32, 28], 14)
}

const RING: Drawing = lines("M2 14a12 12 0 1 0 24 0a12 12 0 1 0-24 0z", 14);
const LEFT_SHOULDER: Drawing =
    wide("M2 19.8v-4.6a9 9 0 0 1 9-9h15.4a3 3 0 0 1 3 3v10.6a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z");
const RIGHT_SHOULDER: Drawing =
    wide("M29.4 19.8v-4.6a9 9 0 0 0-9-9H5a3 3 0 0 0-3 3v10.6a2 2 0 0 0 2 2h23.4a2 2 0 0 0 2-2z");
/// The cross with the four directions, and the small arrows on it.
const CROSS: [Drawing; 2] = [
    lines(
        "M11.4 3h5.2a1.8 1.8 0 0 1 1.8 1.8v4.8h4.8a1.8 1.8 0 0 1 1.8 1.8v5.2a1.8 1.8 0 0 1-1.8 1.8h-4.8v4.8a1.8 1.8 0 0 1-1.8 1.8\
         h-5.2a1.8 1.8 0 0 1-1.8-1.8v-4.8H4.8A1.8 1.8 0 0 1 3 16.6v-5.2a1.8 1.8 0 0 1 1.8-1.8h4.8V4.8A1.8 1.8 0 0 1 11.4 3z",
        14,
    ),
    lines("M12.7 7.4L14 6l1.3 1.4M12.7 20.6L14 22l1.3-1.4M7.4 12.7L6 14l1.4 1.3M20.6 12.7L22 14l-1.4 1.3", 14),
];
/// A stick from above, and what it stands in.
const STICK: [Drawing; 2] = [
    lines("M7.6 14a6.4 6.4 0 1 0 12.8 0a6.4 6.4 0 1 0-12.8 0z", 14),
    lines("M3 14a11 11 0 1 0 22 0a11 11 0 1 0-22 0z", 14),
];

/// What is on a button that has no letter.
fn sign(button: Button, make: Make) -> Option<Drawing> {
    let path = match (button, make) {
        (Button::A, Make::PlayStation) => "M9.6 9.6l8.8 8.8M18.4 9.6l-8.8 8.8",
        (Button::B, Make::PlayStation) => "M9 14a5 5 0 1 0 10 0a5 5 0 1 0-10 0z",
        (Button::X, Make::PlayStation) => "M9.8 9.8h8.4v8.4H9.8z",
        (Button::Y, Make::PlayStation) => "M14 8.2l5.2 9H8.8z",
        (Button::View, Make::Xbox) => "M12.4 12.4h6.4v6.4h-6.4zM15.6 12V9.2H9.2v6.4H12",
        (Button::View, Make::PlayStation) => "M14 9.2v6M8.6 11.2l2.8 5.2M19.4 11.2l-2.8 5.2",
        (Button::Menu, Make::Xbox | Make::PlayStation) => "M9.5 10.3h9M9.5 14h9M9.5 17.7h9",
        (Button::View, Make::Nintendo) => "M9.6 14h8.8",
        (Button::Menu, Make::Nintendo) => "M9.6 14h8.8M14 9.6v8.8",
        _ => return None,
    };
    Some(lines(path, 15))
}

/// A drawing in the bright lines of what is meant, and one in the quiet ones of what is around it.
fn drawn(meant: Option<Drawing>, around: Drawing) -> Div {
    let layer = |drawing: Drawing, shade| div().absolute().top_0().left_0().child(drawing.element(SIDE, shade));
    div()
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(layer(around, DynamicColor::SECONDARY_LABEL))
        .children(meant.map(|meant| layer(meant, DynamicColor::LABEL)))
}

/// A button. What it is called is on it, or is a sign.
pub fn button(button: Button, make: Make, window: &Window, cx: &App) -> AnyElement {
    let letters = |size: f32| {
        div()
            .text_size(px(size))
            .line_height(px(size + 3.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(DynamicColor::LABEL, window, cx))
            .child(button.name(make))
    };
    let view = match button {
        Button::Lb => drawn(None, LEFT_SHOULDER).w(px(32.0)).child(letters(11.5)),
        Button::Rb => drawn(None, RIGHT_SHOULDER).w(px(32.0)).child(letters(11.5)),
        Button::Left | Button::Right | Button::Up | Button::Down => drawn(Some(CROSS[0]), CROSS[1]).w(px(SIDE)),
        _ => match sign(button, make) {
            Some(sign) => drawn(Some(sign), RING).w(px(SIDE)),
            None => drawn(None, RING).w(px(SIDE)).child(letters(14.0)),
        },
    };
    view.h(px(SIDE)).into_any_element()
}

/// The left stick.
pub fn stick() -> AnyElement {
    drawn(Some(STICK[0]), STICK[1]).size(px(SIDE)).into_any_element()
}
