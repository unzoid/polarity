//! A keyboard on the screen for whatever field is written in, for those who only have a controller.

use crate::board::{GAP, KEY, Letter, key};
use crate::design::color;
use crate::steer::step;
use gpui::{
    Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton, Role, SharedString,
    Window, div, prelude::*, px,
};
use polarity_backend::words::t;
use std::time::Instant;
use uiui::animation::{Animated, Spring};
use uiui::colors::DynamicColor;
use uiui::{GlassPanel, TextField};

/// The signs are those of addresses and links.
const ROWS: [&str; 4] = ["abcdefghijklm", "nopqrstuvwxyz", "0123456789@.-", "_:/?=&+!',#%~"];
const COUNT: f32 = 13.0;
const INSET: f32 = 20.0;
const LINE: f32 = 44.0;
const WIDTH: f32 = COUNT * KEY[0] + (COUNT - 1.0) * GAP;
const HEIGHT: f32 = 2.0 * INSET + LINE + 5.0 * (KEY[1] + GAP) + 6.0;
const BELOW: f32 = 28.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Letter(Letter),
    Capital,
    Done,
}

/// Nothing more is written. The field gets the focus back, and Enter if somebody is done with it.
pub struct Put {
    pub is_done: bool,
}

pub struct Pen {
    pub field: Entity<TextField>,
    focus: FocusHandle,
    glass: GlassPanel,
    /// The next letter is a large one.
    is_capital: bool,
    has_begun: bool,
    risen: Animated,
    drawn: Option<Instant>,
}

impl EventEmitter<Put> for Pen {}

impl Focusable for Pen {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Pen {
    pub fn new(field: Entity<TextField>, cx: &mut Context<Self>) -> Self {
        cx.observe(&field, |_, _, cx| cx.notify()).detach();
        Self {
            field,
            focus: cx.focus_handle(),
            glass: GlassPanel::rounded(28.0),
            is_capital: false,
            has_begun: false,
            risen: Animated { target: 1.0, ..Animated::default() },
            drawn: None,
        }
    }

    pub fn press(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) {
        match press {
            Press::Letter(Letter::Erase) => self.field.update(cx, |field, cx| field.erase(window, cx)),
            Press::Letter(Letter::Of(letter)) => {
                let letter = if std::mem::take(&mut self.is_capital) { letter.to_ascii_uppercase() } else { letter };
                self.field.update(cx, |field, cx| field.write(letter.encode_utf8(&mut [0; 4]), window, cx));
            }
            Press::Capital => self.is_capital = !self.is_capital,
            Press::Done => cx.emit(Put { is_done: true }),
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        match stroke.key.as_str() {
            "escape" => cx.emit(Put { is_done: false }),
            way @ ("left" | "right" | "up" | "down") => {
                if step(way, &self.focus, window, cx).is_none() && !self.focus_first(window, cx) {
                    return cx.stop_propagation();
                }
            }
            "backspace" => self.press(Press::Letter(Letter::Erase), window, cx),
            // They press the key with the focus.
            "enter" | "space" => return,
            // A real keyboard can be used all the same.
            _ if !stroke.modifiers.control && !stroke.modifiers.platform => {
                if let Some(typed) = stroke.key_char.clone() {
                    self.field.update(cx, |field, cx| field.write(&typed, window, cx));
                }
            }
            _ => {}
        }
        cx.stop_propagation();
    }

    /// Goes to the first letter, if nothing here has the focus. Returns whether it did.
    fn focus_first(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.focus.is_focused(window) {
            return false;
        }
        window.focus_next(cx);
        true
    }
}

fn letter_label(ch: char) -> SharedString {
    const ASCII: &str =
        " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~";
    if (' '..='~').contains(&ch) {
        let idx = (ch as u8 - b' ') as usize;
        return SharedString::new_static(&ASCII[idx..idx + 1]);
    }
    ch.to_string().into()
}

impl Render for Pen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !std::mem::replace(&mut self.has_begun, true) {
            // The letters can be gone to once they were drawn.
            cx.on_next_frame(window, |pen, window, cx| {
                pen.focus_first(window, cx);
                window.show_focus();
            });
        }
        let now = cx.background_executor().now();
        let since = self.drawn.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64().min(0.05));
        self.drawn = Some(now);
        if cx.reduce_motion() {
            self.risen = Animated::at(1.0);
        }
        self.risen.advance(Spring::from_response(0.3, 1.0), since);
        if self.risen.settle(0.001, 0.01) {
            window.request_animation_frame();
        }
        let risen = self.risen.value.clamp(0.0, 1.0) as f32;
        self.glass.set_opacity(f64::from(risen));

        let own = cx.weak_entity();
        let told = move |press, window: &mut Window, cx: &mut gpui::App| {
            drop(own.update(cx, |pen, cx| pen.press(press, window, cx)))
        };
        let mut keys = div().flex().flex_col().gap(px(GAP));
        for letters in ROWS {
            let mut row = div().flex().gap(px(GAP));
            for letter in letters.chars() {
                let shown = if self.is_capital { letter.to_ascii_uppercase() } else { letter };
                row = row.child(key(letter_label(shown), Press::Letter(Letter::Of(letter)), KEY[0], &told, window, cx));
            }
            keys = keys.child(row);
        }
        let wide = (WIDTH - 3.0 * GAP) / 4.0;
        let capital = if self.is_capital { t("Small Letters") } else { t("Capital") };
        let last = [
            (capital, Press::Capital),
            (t("Space"), Press::Letter(Letter::Of(' '))),
            (t("Delete"), Press::Letter(Letter::Erase)),
            (t("Done"), Press::Done),
        ];
        let mut row = div().flex().gap(px(GAP));
        for (name, press) in last {
            row = row.child(key(name.into(), press, wide, &told, window, cx));
        }

        let field = self.field.read(cx);
        let (words, name) = (field.shown(), field.placeholder().clone());
        let [ink, faint, dim] = [DynamicColor::LABEL, DynamicColor::SECONDARY_LABEL, DynamicColor::SYSTEM_BACKGROUND]
            .map(|ink| color(ink, window, cx));
        let tint = color(cx.global::<uiui::Theme>().tint, window, cx);
        let is_empty = words.is_empty();
        let line = div()
            .h(px(LINE))
            .mb(px(12.0))
            .px(px(8.0))
            .flex()
            .items_center()
            // The end is what somebody writes at.
            .justify_start()
            .overflow_hidden()
            .text_size(px(22.0))
            .line_height(px(28.0))
            .font_weight(FontWeight::SEMIBOLD)
            .when(!is_empty, |line| {
                line.child(div().min_w_0().flex().justify_end().overflow_hidden().child(div().flex_none().child(words)))
            })
            .child(div().flex_none().w(px(2.0)).h(px(26.0)).mx(px(2.0)).rounded_full().bg(tint))
            .when(is_empty, |line| line.text_color(faint).child(name.clone()));
        div()
            .id("pen")
            .role(Role::Group)
            .aria_label(name)
            .absolute()
            .inset_0()
            .occlude()
            .bg(dim.opacity(0.5 * risen))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(Put { is_done: false })))
            .child(
                div()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::key))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .absolute()
                    .bottom(px(BELOW - (1.0 - risen) * 40.0))
                    .left(px((f32::from(window.viewport_size().width) - WIDTH) / 2.0 - INSET))
                    .w(px(WIDTH + 2.0 * INSET))
                    .h(px(HEIGHT))
                    .p(px(INSET))
                    .child(self.glass.element())
                    .child(div().relative().opacity(risen).text_color(ink).child(line).child(keys.child(row))),
            )
    }
}
