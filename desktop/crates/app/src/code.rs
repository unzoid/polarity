//! Six cells for the code out of a mail, or four for the one on a TV. A ring slides from cell to cell and back again when the code was wrong.

use crate::design::color;
use gpui::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, MouseButton, SharedString,
    Window, div, prelude::*, px,
};
use std::time::Instant;
use uiui::animation::{Animated, Spring};
use uiui::colors::DynamicColor;
use uiui::{TextField, TextFieldEvent, TextFieldStyle, Theme};

const LENGTH: usize = 6;
const SHORT: usize = 4;
const CELL: [f32; 2] = [46.0, 50.0];
const RADIUS: f32 = 13.0;
const GAP: f32 = 8.0;
/// The line between the first three cells and the others.
const DASH: [f32; 2] = [10.0, 2.0];
/// How long a digit comes in, and how long it goes.
const COMES: f64 = 0.14;
const GOES: f64 = 0.12;
/// How long the ring stays at a cell on its way back.
const SWEEP: f64 = 0.034;
/// How long the cells shake after that, how far, and how often.
const SHAKE: f64 = 0.38;
const FAR: f64 = 8.0;
const TIMES: f64 = 2.5;

pub enum Typed {
    Changed,
    /// All digits are there.
    Full(String),
    Cancelled,
}

/// A digit in place of another one, or of none.
#[derive(Clone, Copy, Default)]
struct Cell {
    now: Option<char>,
    before: Option<char>,
    since: Option<Instant>,
}

pub struct Code {
    /// Nobody sees it. It knows about keyboards, the clipboard and controllers.
    field: Entity<TextField>,
    cells: [Cell; LENGTH],
    /// How many of them there are.
    length: usize,
    ring: Animated,
    /// How much of the ring is seen, and how red it is.
    seen: Animated,
    red: Animated,
    /// How bright the cells are.
    light: Animated,
    /// The code that was wrong, while the ring goes back over it.
    refused: Option<(String, Instant)>,
    shaken: Option<Instant>,
    is_wrong: bool,
    /// Somebody else looks at the code, and it can't be changed.
    is_busy: bool,
    /// What was typed so far.
    kept: String,
    at: Option<Instant>,
}

impl EventEmitter<Typed> for Code {}

impl Focusable for Code {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

/// Where a cell begins. Six of them are read as twice three.
fn left(index: usize, length: usize) -> f32 {
    let is_after = length == LENGTH && index >= LENGTH / 2;
    index as f32 * (CELL[0] + GAP) + if is_after { DASH[0] + GAP } else { 0.0 }
}

/// The digits in what was typed or pasted.
fn digits(text: &str, length: usize) -> String {
    text.chars().filter(char::is_ascii_digit).take(length).collect()
}

/// How many cells still have their digit, `time` after the code was refused.
fn kept(time: f64, length: usize) -> usize {
    length.saturating_sub((time / SWEEP) as usize)
}

fn out(part: f64) -> f64 {
    1.0 - (1.0 - part.clamp(0.0, 1.0)).powi(3)
}

fn mix(from: Hsla, to: Hsla, part: f32) -> Hsla {
    let (from, to) = (from.to_rgb(), to.to_rgb());
    let between = |from: f32, to: f32| from + (to - from) * part;
    gpui::Rgba {
        r: between(from.r, to.r),
        g: between(from.g, to.g),
        b: between(from.b, to.b),
        a: between(from.a, to.a),
    }
    .into()
}

impl Code {
    pub fn new(label: &'static str, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| TextField::new(label, cx).style(TextFieldStyle::Bare));
        cx.subscribe(&field, |code, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed => code.typed(cx),
            TextFieldEvent::Submitted => code.submit(cx),
            TextFieldEvent::Cancelled => cx.emit(Typed::Cancelled),
        })
        .detach();
        Self {
            field,
            cells: Default::default(),
            length: LENGTH,
            ring: Animated::default(),
            seen: Animated::default(),
            red: Animated::default(),
            light: Animated::at(1.0),
            refused: None,
            shaken: None,
            is_wrong: false,
            is_busy: false,
            kept: String::new(),
            at: None,
        }
    }

    /// Only four cells.
    pub fn short(mut self) -> Self {
        self.length = SHORT;
        self
    }

    pub fn text(&self, cx: &App) -> String {
        self.field.read(cx).text().to_owned()
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        let written = self.text(cx);
        let kept: String = if self.is_busy { self.kept.clone() } else { digits(&written, self.length) };
        if kept != written {
            self.field.update(cx, |field, cx| field.set_text(kept.clone(), cx));
        }
        if self.is_busy {
            return;
        }
        let was_full = std::mem::replace(&mut self.kept, kept).len() == self.length;
        (self.refused, self.shaken, self.is_wrong) = (None, None, false);
        cx.emit(Typed::Changed);
        if !was_full {
            self.submit(cx);
        }
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let code = self.text(cx);
        if code.len() == self.length && !self.is_busy {
            cx.emit(Typed::Full(code));
        }
    }

    pub fn set_busy(&mut self, is_busy: bool, cx: &mut Context<Self>) {
        self.is_busy = is_busy;
        cx.notify();
    }

    /// Begins anew.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.set_text("", cx));
        (self.cells, self.ring) = (Default::default(), Animated::default());
        self.kept.clear();
        (self.refused, self.shaken, self.is_wrong, self.is_busy) = (None, None, false, false);
        self.red.set(0.0);
        cx.notify();
    }

    /// The code was wrong.
    pub fn refuse(&mut self, cx: &mut Context<Self>) {
        self.refused = Some((std::mem::take(&mut self.kept), cx.background_executor().now()));
        self.field.update(cx, |field, cx| field.set_text("", cx));
        (self.is_wrong, self.is_busy) = (true, false);
        cx.notify();
    }

    /// The digits that are seen now.
    fn shown_digits(&mut self, still: bool, now: Instant, cx: &App) -> ([Option<char>; LENGTH], usize) {
        let mut out = [None; LENGTH];
        let mut len = 0;
        if let Some((code, since)) = &self.refused {
            let left = kept(now.saturating_duration_since(*since).as_secs_f64(), self.length);
            if left > 0 && !still {
                for ch in code.chars().take(left.min(LENGTH)) {
                    out[len] = Some(ch);
                    len += 1;
                }
                return (out, len);
            }
            (self.refused, self.shaken) = (None, (!still).then_some(now));
        }
        for ch in self.field.read(cx).text().chars().take(LENGTH) {
            out[len] = Some(ch);
            len += 1;
        }
        (out, len)
    }

    /// Goes on to `now`. Returns whether anything moves.
    fn advance(&mut self, has_focus: bool, still: bool, now: Instant, cx: &App) -> bool {
        let (shown, shown_len) = self.shown_digits(still, now, cx);
        for (index, cell) in self.cells.iter_mut().enumerate() {
            let digit = shown[index];
            if cell.now != digit {
                *cell = Cell { now: digit, before: cell.now, since: (!still).then_some(now) };
            }
            cell.since = cell.since.filter(|since| now.saturating_duration_since(*since).as_secs_f64() < COMES);
        }
        self.shaken = self.shaken.filter(|since| now.saturating_duration_since(*since).as_secs_f64() < SHAKE);
        let time = self.at.map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64().min(0.05));
        // On its way back the ring is at the last digit there is, and else at the next one.
        let place = if self.refused.is_some() { shown_len.saturating_sub(1) } else { shown_len.min(self.length - 1) };
        self.ring.target = left(place, self.length).into();
        self.seen.target = if has_focus && !self.is_busy { 1.0 } else { 0.0 };
        self.red.target = if self.is_wrong { 1.0 } else { 0.0 };
        self.light.target = if self.is_busy { 0.55 } else { 1.0 };
        if still {
            for value in [&mut self.ring, &mut self.seen, &mut self.red, &mut self.light] {
                value.set(value.target);
            }
        }
        self.ring.advance(Spring::from_response(0.252, 0.643), time);
        self.seen.advance(Spring::from_response(0.2, 1.0), time);
        self.red.advance(Spring::from_response(0.16, 1.0), time);
        self.light.advance(Spring::from_response(0.24, 1.0), time);
        let moves = self.ring.settle(0.02, 0.5)
            | self.seen.settle(0.004, 0.04)
            | self.red.settle(0.004, 0.04)
            | self.light.settle(0.004, 0.04);
        let moves = moves
            || self.refused.is_some()
            || self.shaken.is_some()
            || self.cells.iter().any(|cell| cell.since.is_some());
        self.at = moves.then_some(now);
        moves
    }
}

const DIGIT_LABELS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

fn digit_label(digit: Option<char>) -> SharedString {
    digit
        .and_then(|ch| ch.to_digit(10))
        .map_or(SharedString::new_static("0"), |index| SharedString::new_static(DIGIT_LABELS[index as usize]))
}

/// A digit, `aside` of the middle of its cell in parts of the height. Without one there is a pale zero.
fn glyph(digit: Option<char>, aside: f64, light: f64, inks: [Hsla; 2]) -> Div {
    div()
        .absolute()
        .left_0()
        .top(px(aside as f32 * CELL[1]))
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(inks[usize::from(digit.is_none())])
        .opacity(light as f32)
        .child(digit_label(digit))
}

impl Cell {
    fn view(&self, now: Instant, ground: Hsla, inks: [Hsla; 2]) -> Div {
        let time = self.since.map_or(f64::INFINITY, |since| now.saturating_duration_since(since).as_secs_f64());
        // A new digit comes from below, and one that is taken back goes down again.
        let way = if self.now.is_some() { 1.0 } else { -1.0 };
        let (comes, goes) = (out(time / COMES), (time / GOES).min(1.0));
        div()
            .relative()
            .flex_none()
            .w(px(CELL[0]))
            .h(px(CELL[1]))
            .rounded(px(RADIUS))
            .bg(ground)
            .overflow_hidden()
            .when(goes < 1.0, |cell| cell.child(glyph(self.before, -way * 0.7 * goes * goes, 1.0 - goes, inks)))
            .child(glyph(self.now, way * 0.74 * (1.0 - comes), 0.3 + 0.7 * comes, inks))
    }
}

impl Render for Code {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Its signs are read from left to right in every language.
        let cells = gpui::left_to_right(self.view(window, cx));
        // Fewer of them are in the middle of what asks.
        if self.length == LENGTH {
            cells.into_any_element()
        } else {
            div().flex().justify_center().child(cells).into_any_element()
        }
    }
}

impl Code {
    fn view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (now, still) = (cx.background_executor().now(), cx.reduce_motion());
        let has_focus = self.field.focus_handle(cx).is_focused(window);
        if self.advance(has_focus, still, now, cx) {
            window.request_animation_frame();
        }
        let part = self.shaken.map_or(1.0, |since| now.saturating_duration_since(since).as_secs_f64() / SHAKE);
        let aside = (part * TIMES * std::f64::consts::TAU).sin() * FAR * (1.0 - part).max(0.0);
        let [ground, ink, pale, line, red] = [
            DynamicColor::TERTIARY_SYSTEM_FILL,
            DynamicColor::LABEL,
            DynamicColor::TERTIARY_LABEL,
            DynamicColor::SECONDARY_LABEL,
            DynamicColor::RED,
        ]
        .map(|own| color(own, window, cx));
        let tint = color(cx.try_global::<Theme>().copied().unwrap_or_default().tint, window, cx);
        let ring = mix(tint, red, self.red.value.clamp(0.0, 1.0) as f32);
        let mut row = div().flex().items_center().gap(px(GAP));
        for (index, cell) in self.cells.iter().take(self.length).enumerate() {
            if self.length == LENGTH && index == LENGTH / 2 {
                row = row.child(div().flex_none().w(px(DASH[0])).h(px(DASH[1])).rounded_full().bg(line));
            }
            row = row.child(cell.view(now, ground, [ink, pale]));
        }
        let focus = self.field.focus_handle(cx);
        div()
            .relative()
            .left(px(aside as f32))
            .w(px(left(self.length - 1, self.length) + CELL[0]))
            .h(px(CELL[1]))
            .text_size(px(21.0))
            .line_height(px(26.0))
            .font_weight(FontWeight::SEMIBOLD)
            // The digits are typed one after the other, so there is nowhere to go within them.
            .capture_key_down(|event, _, cx| {
                if matches!(event.keystroke.key.as_str(), "left" | "right" | "home" | "end" | "delete") {
                    cx.stop_propagation();
                }
            })
            .child(div().absolute().inset_0().opacity(0.0).child(self.field.clone()))
            .child(row.opacity(self.light.value.clamp(0.0, 1.0) as f32))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(self.ring.value as f32))
                    .w(px(CELL[0]))
                    .h(px(CELL[1]))
                    .rounded(px(RADIUS))
                    .border_2()
                    .border_color(ring)
                    .opacity(self.seen.value.clamp(0.0, 1.0) as f32),
            )
            .child(div().id("cells").absolute().inset_0().occlude().cursor_text().on_mouse_down(
                MouseButton::Left,
                move |_, window, cx| {
                    window.focus(&focus, cx);
                    cx.stop_propagation();
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{ClipboardItem, TestAppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    fn code(cx: &mut TestAppContext) -> (Entity<Code>, Rc<RefCell<Vec<String>>>, VisualTestContext) {
        let window = cx.add_window(|_, cx| Code::new("Code", cx));
        let code = window.root(cx).unwrap();
        let mut view = VisualTestContext::from_window(window.into(), cx);
        let full = Rc::new(RefCell::new(Vec::new()));
        let heard = full.clone();
        view.update(|window, cx| {
            cx.subscribe(&code, move |_, typed: &Typed, _| {
                if let Typed::Full(code) = typed {
                    heard.borrow_mut().push(code.clone());
                }
            })
            .detach();
            window.focus(&code.focus_handle(cx), cx);
        });
        view.run_until_parked();
        (code, full, view)
    }

    #[gpui::test]
    fn only_digits_count_and_the_last_one_sends_them(cx: &mut TestAppContext) {
        let (code, full, mut cx) = code(cx);
        cx.simulate_input("12a34 5");
        assert_eq!((code.read_with(&cx, |code, cx| code.text(cx)), full.borrow().len()), ("12345".to_owned(), 0));
        cx.simulate_keystrokes("left backspace");
        cx.simulate_input("56789");
        assert_eq!(*full.borrow(), ["123456"]);
        code.update(&mut cx, |code, cx| code.clear(cx));
        cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(" 654-321 ".into())));
        cx.simulate_keystrokes("secondary-v");
        assert_eq!(*full.borrow(), ["123456", "654321"]);
    }

    #[gpui::test]
    fn a_short_one_is_sent_after_four_digits(cx: &mut TestAppContext) {
        let (code, full, mut cx) = code(cx);
        code.update(&mut cx, |code, _| code.length = SHORT);
        cx.simulate_input("1234");
        assert_eq!(*full.borrow(), ["1234"]);
    }

    #[gpui::test]
    fn nothing_changes_while_somebody_looks_at_the_code(cx: &mut TestAppContext) {
        let (code, full, mut cx) = code(cx);
        cx.simulate_input("123456");
        // Also before the last digit was drawn.
        code.update(&mut cx, |code, cx| code.set_busy(true, cx));
        cx.simulate_keystrokes("backspace enter");
        assert_eq!((code.read_with(&cx, |code, cx| code.text(cx)), full.borrow().len()), ("123456".to_owned(), 1));
    }

    #[gpui::test]
    fn a_wrong_code_goes_from_the_last_digit_to_the_first(cx: &mut TestAppContext) {
        let (code, full, mut cx) = code(cx);
        cx.simulate_input("123456");
        cx.run_until_parked_with_frame();
        code.update(&mut cx, |code, cx| code.refuse(cx));
        let shown = |cx: &VisualTestContext| {
            code.read_with(cx, |code, _| code.cells.iter().filter(|cell| cell.now.is_some()).count())
        };
        let mut counts = vec![shown(&cx)];
        for _ in 0..60 {
            cx.executor().advance_clock(Duration::from_millis(5));
            cx.run_until_parked_with_frame();
            counts.push(shown(&cx));
        }
        counts.dedup();
        assert_eq!(counts, [6, 5, 4, 3, 2, 1, 0]);
        // Whoever types on does not have to wait for it.
        cx.simulate_input("111111");
        code.update(&mut cx, |code, cx| code.refuse(cx));
        cx.run_until_parked_with_frame();
        cx.simulate_input("7");
        cx.run_until_parked_with_frame();
        assert_eq!((shown(&cx), full.borrow().len()), (1, 2));
    }

    #[test]
    fn the_cells_lie_beside_each_other() {
        assert_eq!([0, 2, 3, 5].map(|index| left(index, LENGTH)), [0.0, 108.0, 180.0, 288.0]);
        assert_eq!([2, 3].map(|index| left(index, SHORT)), [108.0, 162.0]);
        assert_eq!(digits("12 34-567", LENGTH), "123456");
    }
}
