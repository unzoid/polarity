//! Letters to go to with the arrows, for writing without a keyboard.

use crate::caps;
use crate::design::{color, focus as focus_color};
use crate::steer::spot;
use gpui::{
    App, ElementId, FontWeight, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, Role, SharedString, Window, div,
    prelude::*, px,
};
use polarity_backend::words::t;
use uiui::colors::DynamicColor;

/// In the order of the alphabet, which takes the fewest steps for those who don't type.
const ROWS: [&str; 3] = ["abcdefghijklm", "nopqrstuvwxyz", "0123456789"];
pub const KEY: [f32; 2] = [52.0, 40.0];
pub const GAP: f32 = 6.0;
pub const HEIGHT: f32 = 3.0 * KEY[1] + 2.0 * GAP;
/// How much smaller a key is while it is held down.
const SINKS: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Letter {
    Of(char),
    Erase,
}

impl Letter {
    pub fn write(self, words: &mut String) {
        match self {
            Self::Of(letter) => words.push(letter),
            Self::Erase => drop(words.pop()),
        }
    }
}

fn letter_id(letter: Letter) -> SharedString {
    match letter {
        Letter::Erase => SharedString::from("letter Erase"),
        Letter::Of(ch) => {
            const IDS: [&str; 37] = [
                "letter Of('a')",
                "letter Of('b')",
                "letter Of('c')",
                "letter Of('d')",
                "letter Of('e')",
                "letter Of('f')",
                "letter Of('g')",
                "letter Of('h')",
                "letter Of('i')",
                "letter Of('j')",
                "letter Of('k')",
                "letter Of('l')",
                "letter Of('m')",
                "letter Of('n')",
                "letter Of('o')",
                "letter Of('p')",
                "letter Of('q')",
                "letter Of('r')",
                "letter Of('s')",
                "letter Of('t')",
                "letter Of('u')",
                "letter Of('v')",
                "letter Of('w')",
                "letter Of('x')",
                "letter Of('y')",
                "letter Of('z')",
                "letter Of('0')",
                "letter Of('1')",
                "letter Of('2')",
                "letter Of('3')",
                "letter Of('4')",
                "letter Of('5')",
                "letter Of('6')",
                "letter Of('7')",
                "letter Of('8')",
                "letter Of('9')",
                "letter Of(' ')",
            ];
            match ch {
                'a'..='z' => SharedString::from(IDS[(ch as u8 - b'a') as usize]),
                '0'..='9' => SharedString::from(IDS[26 + (ch as u8 - b'0') as usize]),
                ' ' => SharedString::from(IDS[36]),
                other => SharedString::from(format!("letter {:?}", Letter::Of(other))),
            }
        }
    }
}

fn letter_label(ch: char) -> SharedString {
    const LABELS: [&str; 36] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V",
        "W", "X", "Y", "Z", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
    ];
    match ch {
        'a'..='z' => SharedString::from(LABELS[(ch as u8 - b'a') as usize]),
        '0'..='9' => SharedString::from(LABELS[26 + (ch as u8 - b'0') as usize]),
        other => other.to_uppercase().to_string().into(),
    }
}

fn key_inner<T: Copy + 'static>(
    id: SharedString,
    name: SharedString,
    means: T,
    width: f32,
    told: &(impl Fn(T, &mut Window, &mut App) + Clone + 'static),
    window: &mut Window,
    cx: &mut App,
) -> gpui::Div {
    let light = focus_color(window, cx);
    // White stands for the focus on a television, and the tint elsewhere.
    let on_light = if cx.global::<uiui::Theme>().lights_focus {
        color(DynamicColor::SYSTEM_BACKGROUND, window, cx)
    } else {
        gpui::white()
    };
    let [ground, hover, ink] = [DynamicColor::TERTIARY_SYSTEM_FILL, DynamicColor::SYSTEM_FILL, DynamicColor::LABEL]
        .map(|fill| color(fill, window, cx));
    let (focus, place) = spot(&id, window, cx);
    // Down from the moment the mouse, Enter, Space or the button of a controller goes down until it comes up. One
    // that came up before it was seen goes all the way down first.
    let hold = window.use_keyed_state((ElementId::from(id.clone()), "down"), cx, |_, _| Hold::default());
    let Hold { is_down, is_up } = *hold.read(cx);
    let shown = (is_down || is_up) && focus.is_focused(window);
    let pressed = caps::pressed(format!("{id} pressed").into(), shown, window, cx);
    if is_up && (pressed >= 0.9 || !shown) {
        hold.update(cx, |hold, _| hold.is_up = false);
        window.request_animation_frame();
    }
    let sunk = SINKS * pressed;
    let set = move |is_down: bool| {
        let hold = hold.clone();
        move |cx: &mut App| {
            hold.update(cx, |hold, cx| {
                if hold.is_down != is_down {
                    *hold = Hold { is_down, is_up: !is_down };
                    cx.notify();
                }
            })
        }
    };
    let (press, let_go, slip, types, lifts) = (set(true), set(false), set(false), set(true), set(false));
    let told = told.clone();
    let key = div()
        .id(id)
        .role(Role::Button)
        .aria_label(name.clone())
        .track_focus(&focus)
        .w(px(width * (1.0 - sunk)))
        .h(px(KEY[1] * (1.0 - sunk)))
        .rounded(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(ground)
        .hover(move |style| style.bg(hover))
        // Seen from far away, a thin line around it would not be enough.
        .focus_visible(move |style| style.bg(light).text_color(on_light))
        .text_size(px(17.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .child(name)
        .on_mouse_down(MouseButton::Left, move |_, _, cx| press(cx))
        .on_mouse_up(MouseButton::Left, move |_, _, cx| let_go(cx))
        .on_mouse_up_out(MouseButton::Left, move |_, _, cx| slip(cx))
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            if presses(&event.keystroke) && !event.is_held {
                types(cx);
            }
        })
        .on_key_up(move |event: &KeyUpEvent, _, cx| {
            if presses(&event.keystroke) {
                lifts(cx);
            }
        })
        .on_click(move |_, window, cx| told(means, window, cx));
    // It gets smaller around its middle, and takes the same room all the time.
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(KEY[1]))
        .flex()
        .items_center()
        .justify_center()
        .child(place)
        .child(key)
}

#[derive(Clone, Copy, Default)]
struct Hold {
    is_down: bool,
    /// It came up, and is still on its way down.
    is_up: bool,
}

/// Whether it is a key that clicks what has the focus.
fn presses(stroke: &Keystroke) -> bool {
    matches!(stroke.key.as_str(), "enter" | "space") && !stroke.modifiers.modified()
}

pub fn key<T: Copy + std::fmt::Debug + 'static>(
    name: SharedString,
    means: T,
    width: f32,
    told: &(impl Fn(T, &mut Window, &mut App) + Clone + 'static),
    window: &mut Window,
    cx: &mut App,
) -> gpui::Div {
    // The name may change while it has the focus.
    let id = SharedString::from(format!("letter {means:?}"));
    key_inner(id, name, means, width, told, window, cx)
}

pub fn board(
    window: &mut Window,
    cx: &mut App,
    told: impl Fn(Letter, &mut Window, &mut App) + Clone + 'static,
) -> gpui::Div {
    let mut board = div().flex().flex_col().gap(px(GAP));
    for (index, letters) in ROWS.into_iter().enumerate() {
        let mut row = div().flex().gap(px(GAP));
        for letter in letters.chars() {
            let means = Letter::Of(letter);
            row = row.child(key_inner(letter_id(means), letter_label(letter), means, KEY[0], &told, window, cx));
        }
        if index == ROWS.len() - 1 {
            // Both end where the other rows do.
            let width = (3.0 * KEY[0] + GAP) / 2.0;
            let space = Letter::Of(' ');
            row = row.child(key_inner(letter_id(space), t("Space").into(), space, width, &told, window, cx));
            row = row.child(key_inner(
                letter_id(Letter::Erase),
                t("Delete").into(),
                Letter::Erase,
                width,
                &told,
                window,
                cx,
            ));
        }
        board = board.child(row);
    }
    board
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_written_and_erased() {
        let mut words = "é".to_owned();
        for letter in [Letter::Of('a'), Letter::Of(' '), Letter::Erase, Letter::Erase, Letter::Erase, Letter::Erase] {
            letter.write(&mut words);
        }
        assert_eq!(words, "");
        assert!(ROWS[..2].iter().all(|row| row.len() == 13) && ROWS[2].len() == 10);
    }
}
