//! The first lines of a longer text, and all of it once somebody asks.

use crate::design::{appearance, paragraph, text_in};
use crate::steer::spot;
use gpui::{Context, Role, SharedString, Stateful, Window, canvas, div, prelude::*, px};
use std::rc::Rc;
use std::time::Instant;
use uiui::Theme;
use uiui::animation::Animated;
use uiui::colors::DynamicColor;
use uiui::flow::{flow, moves};
use uiui::text::{Paragraph, TextStyle};

pub const WORDS: TextStyle = TextStyle::new(15.0, 21.0);
/// How much is seen before somebody asks for more.
const FEW: usize = 2;
const MOST: usize = 14;

/// Draws an already-shaped paragraph inside a box of `height`.
pub(crate) fn paint_words(text: Rc<Paragraph>, height: f32, color: DynamicColor) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let color = color.resolve(appearance(window, cx));
            let layer = text_in(&text, bounds, color, window);
            uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
        },
    )
    .w_full()
    .h(px(height))
}

#[derive(Default)]
pub struct Reading {
    is_open: bool,
    /// How high it is, which goes from one text to another, and how far it is open.
    height: Option<Animated>,
    part: Animated,
    last: Option<Instant>,
    /// Cached shaped paragraphs so scrolling and expand/collapse animation never re-shape unchanged text.
    cached_text: SharedString,
    cached_room: u32,
    cached_scale: u32,
    all: Option<(Rc<Paragraph>, f32, usize)>,
    few: Option<(Rc<Paragraph>, f32)>,
}

impl Reading {
    /// The text in a `room` as wide as that, and how high it is.
    pub fn view<V: 'static>(
        &mut self,
        text: impl Into<SharedString>,
        room: f32,
        window: &mut Window,
        cx: &mut Context<V>,
        own: fn(&mut V) -> &mut Self,
    ) -> (Stateful<gpui::Div>, f32) {
        let text = text.into();
        let (room_bits, scale_bits) = (room.to_bits(), crate::design::lettering(window));
        if self.all.is_none()
            || self.cached_room != room_bits
            || self.cached_scale != scale_bits
            || self.cached_text != text
        {
            let all_p = Rc::new(paragraph(&text, WORDS, room.into(), MOST, window));
            let all_lines = all_p.line_count();
            let all_h = all_lines as f32 * WORDS.line_height as f32;
            let few = (all_lines > FEW).then(|| {
                let few_p = Rc::new(paragraph(&text, WORDS, room.into(), FEW, window));
                let few_h = few_p.line_count() as f32 * WORDS.line_height as f32;
                (few_p, few_h)
            });
            self.cached_text = text.clone();
            self.cached_room = room_bits;
            self.cached_scale = scale_bits;
            self.all = Some((all_p, all_h, all_lines));
            self.few = few;
        }
        let (is_long, to) = {
            let (_, all_h, all_lines) = self.all.as_ref().expect("populated above");
            let is_long = *all_lines > FEW;
            let to = self.few.as_ref().filter(|_| !self.is_open).map_or(*all_h, |(_, h)| *h);
            (is_long, to)
        };
        let height = self.advance(to, window, cx);
        let (all_p, all_h, _) = self.all.as_ref().expect("populated above");

        // The first lines are the same in both. One of the two is always seen whole, so that they stay as they are.
        let part = if is_long { self.part.value.clamp(0.0, 1.0) as f32 } else { 1.0 };
        let layer = |words: &Rc<Paragraph>, h: f32, seen: f32| {
            (seen > 0.0).then(|| {
                div().absolute().top_0().left_0().w_full().opacity(seen).child(paint_words(
                    Rc::clone(words),
                    h,
                    DynamicColor::LABEL,
                ))
            })
        };
        let all_layer = layer(all_p, *all_h, (2.0 * part).min(1.0));
        let few_layer = self.few.as_ref().and_then(|(few_p, few_h)| layer(few_p, *few_h, (2.0 - 2.0 * part).min(1.0)));
        let words = div().size_full().relative().children(all_layer).children(few_layer);
        let (focus, place) = spot(&"overview".into(), window, cx);
        let tint = crate::design::color(cx.global::<Theme>().tint, window, cx);
        let view = div()
            .id("overview")
            .h(px(height))
            .when(self.last.is_some(), |view| view.overflow_hidden())
            .child(flow("words").size_full().keeps_size().item(self.cached_text.clone(), words))
            .when(is_long, |view| {
                view.role(Role::Button)
                    .track_focus(&focus)
                    .child(place)
                    .focus_visible(move |style| style.text_color(tint))
                    .aria_label(if self.is_open { "Less" } else { "More" })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let reading = own(view);
                        reading.is_open = !reading.is_open;
                        cx.notify();
                    }))
            });
        (view, height)
    }

    fn advance<V: 'static>(&mut self, to: f32, window: &Window, cx: &mut Context<V>) -> f32 {
        let (now, open) = (cx.background_executor().now(), f64::from(u8::from(self.is_open)));
        let time = self.last.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64().min(0.05));
        let height = self.height.get_or_insert(Animated::at(to.into()));
        (height.target, self.part.target) = (to.into(), open);
        if cx.reduce_motion() {
            (*height, self.part) = (Animated::at(to.into()), Animated::at(open));
        }
        height.advance(moves(), time);
        self.part.advance(moves(), time);
        let goes_on = height.settle(0.1, 2.0) | self.part.settle(0.002, 0.02);
        self.last = goes_on.then_some(now);
        if goes_on {
            window.request_animation_frame();
        }
        let scale = window.scale_factor();
        (height.value as f32 * scale).round() / scale
    }
}
