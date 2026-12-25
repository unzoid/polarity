//! What goes on to the right: how far it has moved, and the arrows that come with the mouse.

use crate::scroll::{Scroll, ways};
use gpui::{Bounds, Context, Entity, Pixels, ScrollEvent, Window, div, prelude::*, px};
use polarity_backend::words::t;
use std::cell::Cell;
use std::time::Instant;
use uiui::animation::{Animated, Spring};
use uiui::{GlassButton, GlassButtonEvent, Symbol};

const ARROW: f32 = 44.0;

pub struct Strip {
    pub scroll: Scroll,
    arrows: [Entity<GlassButton>; 2],
    /// How much of the arrows is seen.
    shown: Animated,
    hovered: bool,
    drawn: Option<Instant>,
    /// From one card to the next, and how many are seen whole.
    step: f64,
    whole: usize,
    last_opacity: [Cell<Option<f64>>; 2],
}

/// A way to the right as one along the row, which goes on to the left where it begins at the right.
fn onward<T: std::ops::Neg<Output = T>>(right: T) -> T {
    if gpui::is_right_to_left() { -right } else { right }
}

/// A view with a strip on it.
pub trait Strips: 'static {
    fn strip(&mut self) -> &mut Strip;
}

impl Strip {
    pub fn new<V: Strips>(cx: &mut Context<V>) -> Self {
        let arrows = [(crate::symbols::BACK, t("Back")), (Symbol::CHEVRON, t("Forward"))]
            .map(|(symbol, label)| cx.new(|cx| GlassButton::symbol(symbol, label, cx)));
        for (arrow, way) in arrows.iter().zip([-1.0, 1.0]) {
            cx.subscribe(arrow, move |view, _, event: &GlassButtonEvent, cx| {
                if *event == GlassButtonEvent::Pressed {
                    view.strip().page(way, cx.background_executor().now());
                    cx.notify();
                }
            })
            .detach();
        }
        Self {
            scroll: Scroll::default(),
            arrows,
            shown: Animated::default(),
            hovered: false,
            drawn: None,
            step: 1.0,
            whole: 1,
            last_opacity: [const { Cell::new(None) }; 2],
        }
    }

    /// Goes on by as many cards as are seen whole.
    fn page(&mut self, way: f64, now: Instant) {
        let to = self.scroll.target() + way * self.step * self.whole as f64;
        self.scroll.go((to / self.step).round() * self.step, now);
    }

    /// Brings a card at `place` between two edges, all as they are in the window.
    pub fn reveal(&mut self, place: Bounds<Pixels>, [left, right]: [Pixels; 2], now: Instant) {
        let hidden = f32::from((place.right() - right).max(px(0.0)) - (left - place.left()).max(px(0.0)));
        if hidden != 0.0 {
            self.scroll.go(f64::from(self.scroll.offset(1.0) + onward(hidden)), now);
        }
    }

    /// Tells it what is on it now: `count` cards from `step` to `step`, with `gap` between them, in `room`.
    /// Returns how far they have moved.
    pub fn advance(&mut self, count: usize, step: f32, gap: f32, room: f32, window: &mut Window, now: Instant) -> f32 {
        (self.step, self.whole) = (step.into(), (((room + gap) / step) as usize).max(1));
        self.scroll.set_limit(f64::from(count as f32 * step - gap - room).max(0.0));
        let time = self.drawn.map_or(0.0, |drawn| now.saturating_duration_since(drawn).as_secs_f64().min(0.05));
        self.shown.target = if self.hovered && count > 0 { 1.0 } else { 0.0 };
        self.shown.advance(Spring::from_response(0.22, 1.0), time);
        let moves = [self.scroll.advance(now), self.shown.settle(0.01, 0.1)].contains(&true);
        self.drawn = moves.then_some(now);
        if moves {
            window.request_animation_frame();
        }
        self.scroll.offset(window.scale_factor())
    }

    /// The arrows over cards of some height, each half beyond the edges, which are `inset` from those of the view.
    pub fn arrows<V>(&self, height: f32, inset: f32, cx: &mut Context<V>) -> impl Iterator<Item = gpui::Div> + use<V> {
        let (shown, offset) = (self.shown.value, f64::from(self.scroll.offset(1.0)));
        let sides = [offset > 0.5, offset < self.scroll.limit() - 0.5];
        let arrows = [(self.arrows[0].clone(), sides[0]), (self.arrows[1].clone(), sides[1])];
        for (index, (arrow, on)) in arrows.iter().enumerate() {
            let opacity = if *on { shown } else { 0.0 };
            if self.last_opacity[index].get() != Some(opacity) {
                self.last_opacity[index].set(Some(opacity));
                arrow.update(cx, |arrow, cx| arrow.set_opacity(opacity, cx));
            }
        }
        arrows.into_iter().enumerate().map(move |(index, (arrow, on))| {
            let place = div().absolute().top(px((height - ARROW) / 2.0));
            let place =
                if index == 0 { place.left(px(inset - ARROW / 2.0)) } else { place.right(px(inset - ARROW / 2.0)) };
            place.when(on && shown > 0.02, |view| view.child(arrow))
        })
    }

    pub fn hover(&mut self, hovered: bool) {
        self.hovered = hovered;
    }

    /// Returns whether the event was one to the side.
    pub fn wheel(&mut self, event: &ScrollEvent, now: Instant) -> bool {
        let ([right, down], exact) = ways(&event.delta);
        let is_own = right.abs() > down.abs();
        if is_own {
            self.scroll.wheel(onward(right), exact, now);
        }
        is_own
    }
}
