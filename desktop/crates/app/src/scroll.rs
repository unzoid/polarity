//! Scrolling that glides from notch to notch of a wheel, and follows a touchpad as it is. A thin bar shows
//! where one is while something moves.

use crate::design::color;
use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, Entity, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, ScrollDelta,
    Task, Window, canvas, div, prelude::*, px,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::animation::{Animated, Spring};
use uiui::colors::DynamicColor;

/// How far one notch of a wheel goes. Windows calls it three lines.
const NOTCH: f64 = 108.0;
const LINES: f64 = 3.0;
/// How long the bar stays when nothing moves any more, and how long it takes to go.
const STAY: Duration = Duration::from_millis(900);
const FADE: Duration = Duration::from_millis(250);
/// How wide the bar is, how far from the edge, and where the mouse finds it.
const BAR: f32 = 7.0;
const EDGE: f32 = 3.0;
const REACH: f32 = 15.0;
const SHORTEST: f32 = 40.0;

/// Tells how high the element around it is. A view that hears so while it is drawn is drawn once more.
pub fn measure<V: 'static>(height: &Rc<Cell<f32>>, cx: &Context<V>) -> impl IntoElement + use<V> {
    let (measured, own) = (height.clone(), cx.entity().downgrade());
    let look = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut gpui::App| {
        let height = f32::from(bounds.size.height);
        if (measured.replace(height) - height).abs() > 0.5 {
            window.on_next_frame(move |_, cx| {
                own.update(cx, |_, cx| cx.notify()).ok();
            });
        }
    };
    canvas(|_, _, _| {}, look).absolute().inset_0()
}

fn glide() -> Spring {
    Spring::from_response(0.24, 1.0)
}

#[derive(Default)]
pub struct Scroll {
    way: Animated,
    limit: f64,
    at: Option<Instant>,
    bar: Bar,
}

#[derive(Default)]
struct BarState {
    moved: Cell<Option<Instant>>,
    fade_done: Cell<bool>,
    has_timer: Cell<bool>,
    hovered: Cell<bool>,
    held: Cell<bool>,
    value: Cell<f64>,
    limit: Cell<f64>,
}

struct BarView {
    state: Rc<BarState>,
    track: Rc<Cell<Bounds<Pixels>>>,
    waits: Option<Task<()>>,
}

impl BarView {
    fn new(state: Rc<BarState>, track: Rc<Cell<Bounds<Pixels>>>) -> Self {
        Self { state, track, waits: None }
    }

    fn cancel_hide(&mut self) {
        self.waits = None;
        self.state.has_timer.set(false);
    }

    fn arm_hide(&mut self, wait: Duration, cx: &mut Context<Self>) {
        if self.waits.is_some() {
            return;
        }
        self.state.has_timer.set(true);
        self.waits = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(wait).await;
            view.update(cx, |view, cx| {
                view.cancel_hide();
                if view.state.hovered.get() || view.state.held.get() || view.state.limit.get() <= 0.0 {
                    return;
                }
                let now = cx.background_executor().now();
                let Some(moved) = view.state.moved.get() else { return };
                let remaining = (moved + STAY + Duration::from_millis(10)).saturating_duration_since(now);
                if remaining > Duration::ZERO {
                    view.arm_hide(remaining, cx);
                } else {
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn shown(&mut self, now: Instant) -> f32 {
        if self.state.hovered.get() || self.state.held.get() {
            self.state.moved.set(Some(now));
            self.state.fade_done.set(false);
            self.cancel_hide();
            return 1.0;
        }
        let Some(moved) = self.state.moved.get() else {
            self.cancel_hide();
            return 0.0;
        };
        let gone = now.saturating_duration_since(moved).saturating_sub(STAY);
        if gone >= FADE {
            self.state.moved.set(None);
            self.state.fade_done.set(true);
            self.cancel_hide();
            return 0.0;
        }
        1.0 - (gone.as_secs_f32() / FADE.as_secs_f32()).min(1.0)
    }
}

impl Render for BarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let shown = self.shown(now);
        let limit = self.state.limit.get();
        if limit <= 0.0 {
            self.cancel_hide();
        } else if shown > 0.0 && shown < 1.0 {
            self.cancel_hide();
            let own = cx.entity().downgrade();
            window.on_next_frame(move |_, cx| {
                own.update(cx, |_, cx| cx.notify()).ok();
            });
        } else if shown == 1.0
            && !self.state.hovered.get()
            && !self.state.held.get()
            && let Some(moved) = self.state.moved.get()
        {
            let wait = (moved + STAY + Duration::from_millis(10)).saturating_duration_since(now);
            self.arm_hide(wait, cx);
        }
        let (state, track) = (self.state.clone(), self.track.clone());
        let prepaint_track = track.clone();
        canvas(
            move |bounds, _, _| prepaint_track.set(bounds),
            move |bounds, (), window, cx| {
                let limit = state.limit.get();
                if limit <= 0.0 {
                    return;
                }
                let now = cx.background_executor().now();
                let is_strong = state.hovered.get() || state.held.get();
                let shown = if is_strong {
                    1.0
                } else if let Some(moved) = state.moved.get() {
                    let gone = now.saturating_duration_since(moved).saturating_sub(STAY);
                    if gone >= FADE { 0.0 } else { 1.0 - (gone.as_secs_f32() / FADE.as_secs_f32()).min(1.0) }
                } else {
                    0.0
                };
                if shown > 0.0 {
                    let track_height = f32::from(track.get().size.height);
                    let length =
                        (track_height * track_height / (track_height + limit as f32)).max(SHORTEST).min(track_height);
                    let part = (state.value.get() / limit).clamp(0.0, 1.0);
                    let from = (track_height - length) * part as f32;
                    let ink =
                        color(DynamicColor::LABEL, window, cx).opacity(shown * if is_strong { 0.6 } else { 0.38 });
                    let rim = color(DynamicColor::SYSTEM_BACKGROUND, window, cx).opacity(shown * 0.3);
                    let origin = gpui::point(bounds.right() - px(EDGE + BAR), bounds.top() + px(from));
                    let thumb = Bounds::new(origin, gpui::size(px(BAR), px(length)));
                    window.paint_quad(gpui::fill(thumb.dilate(px(0.5)), rim).corner_radii(px(BAR / 2.0 + 0.5)));
                    window.paint_quad(gpui::fill(thumb, ink).corner_radii(px(BAR / 2.0)));
                }
            },
        )
        .size_full()
    }
}

#[derive(Default)]
struct Bar {
    /// Where the content was when the bar was last drawn, and when it last moved.
    before: f64,
    moved: Option<Instant>,
    hovered: bool,
    /// How far below its upper end somebody holds it.
    held: Option<f32>,
    track: Rc<Cell<Bounds<Pixels>>>,
    shared: Rc<BarState>,
    view: Option<Entity<BarView>>,
}

/// A view with a list in it that scrolls.
pub trait Scrolls: 'static {
    fn scroll(&mut self) -> &mut Scroll;
}

impl Scroll {
    /// How far the content has moved, in whole pixels.
    pub fn offset(&self, scale: f32) -> f32 {
        let scale = f64::from(scale);
        ((self.way.value * scale).round() / scale) as f32
    }

    pub fn target(&self) -> f64 {
        self.way.target
    }

    pub fn limit(&self) -> f64 {
        self.limit
    }

    /// How much there is to scroll over. What is beyond the end now comes back into sight.
    pub fn set_limit(&mut self, limit: f64) {
        self.limit = limit.max(0.0);
        if self.way.target > self.limit {
            self.way.set(self.limit);
        }
    }

    pub fn jump(&mut self, to: f64) {
        self.way.set(to.clamp(0.0, self.limit));
        self.at = None;
    }

    pub fn go(&mut self, to: f64, now: Instant) {
        self.way.target = to.clamp(0.0, self.limit);
        self.at.get_or_insert(now);
    }

    /// Moves by a wheel or a touchpad along one axis. Returns whether there was anything left to go.
    pub fn wheel(&mut self, delta: f64, exact: bool, now: Instant) -> bool {
        if delta == 0.0 {
            return false;
        }
        let to = (self.way.target - delta).clamp(0.0, self.limit);
        if to == self.way.target {
            return false;
        }
        if exact {
            self.jump(to)
        } else {
            self.go(to, now)
        }
        true
    }

    /// Returns whether it goes on in the next frame.
    pub fn advance(&mut self, now: Instant) -> bool {
        let Some(before) = self.at else { return false };
        self.way.advance(glide(), now.duration_since(before).as_secs_f64().min(0.1));
        let moves = self.way.settle(0.3, 12.0);
        self.at = moves.then_some(now);
        moves
    }
}

impl Scroll {
    /// Where the list is seen in the window, by what the bar was last drawn along.
    pub fn room(&self) -> Bounds<Pixels> {
        let track = self.bar.track.get();
        Bounds { origin: gpui::point(px(0.0), track.origin.y), size: gpui::size(track.right(), track.size.height) }
    }

    /// How much of the bar is seen.
    fn shown(&mut self, now: Instant) -> f32 {
        let is_new = (self.way.value - self.bar.before).abs() > 0.5;
        self.bar.before = self.way.value;
        if is_new || self.bar.hovered || self.bar.held.is_some() {
            self.bar.moved = Some(now);
            self.bar.shared.fade_done.set(false);
        } else if self.bar.shared.fade_done.take() {
            self.bar.moved = None;
        }
        let Some(moved) = self.bar.moved else { return 0.0 };
        let gone = now.saturating_duration_since(moved).saturating_sub(STAY);
        if gone >= FADE {
            self.bar.moved = None;
        }
        1.0 - (gone.as_secs_f32() / FADE.as_secs_f32()).min(1.0)
    }

    /// Where the bar is on a track of some height: its upper end and its length.
    fn thumb(&self, track: f32) -> [f32; 2] {
        let length = (track * track / (track + self.limit as f32)).max(SHORTEST).min(track);
        let part = if self.limit > 0.0 { (self.way.value / self.limit).clamp(0.0, 1.0) } else { 0.0 };
        [(track - length) * part as f32, length]
    }

    /// Moves so that the upper end of the bar is there.
    fn drag(&mut self, top: f32) {
        let track = f32::from(self.bar.track.get().size.height);
        let [_, length] = self.thumb(track);
        if track > length {
            self.jump(f64::from(top / (track - length)) * self.limit);
        }
    }
}

/// The bar at the right edge of a list, from so far below the top of its view to so far above the bottom.
pub fn scroll_bar<V: Scrolls>(
    scroll: &mut Scroll,
    [top, bottom]: [f32; 2],
    _window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let now = cx.background_executor().now();
    let shown = scroll.shown(now);
    let limit = scroll.limit;
    let is_hovered = scroll.bar.hovered;
    let is_held = scroll.bar.held.is_some();
    scroll.bar.shared.moved.set(scroll.bar.moved);
    scroll.bar.shared.hovered.set(is_hovered);
    scroll.bar.shared.held.set(is_held);
    scroll.bar.shared.value.set(scroll.way.value);
    scroll.bar.shared.limit.set(limit);
    let view = scroll
        .bar
        .view
        .get_or_insert_with(|| {
            let (shared, track) = (scroll.bar.shared.clone(), scroll.bar.track.clone());
            cx.new(|_| BarView::new(shared, track))
        })
        .clone();
    if limit > 0.0
        && shown == 1.0
        && !is_hovered
        && !is_held
        && !scroll.bar.shared.has_timer.get()
        && let Some(moved) = scroll.bar.moved
    {
        let wait = (moved + STAY + Duration::from_millis(10)).saturating_duration_since(now);
        view.update(cx, |view, cx| view.arm_hide(wait, cx));
    }
    let held = scroll.bar.held;
    let strip = div().id("scroll bar").absolute().top(px(top)).bottom(px(bottom)).right_0().w(px(REACH)).child(view);
    if limit <= 0.0 {
        return strip.into_any_element();
    }
    let strip = if let Some(held) = held {
        let own = cx.entity().downgrade();
        strip.child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let (moves, ends) = (own.clone(), own.clone());
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            moves
                                .update(cx, |view, cx| {
                                    view.scroll().drag(f32::from(event.position.y - bounds.top()) - held);
                                    cx.notify();
                                })
                                .ok();
                            cx.stop_propagation();
                        }
                    });
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            ends.update(cx, |view, cx| {
                                let scroll = view.scroll();
                                scroll.bar.held = None;
                                scroll.bar.moved = Some(cx.background_executor().now());
                                scroll.bar.shared.held.set(false);
                                scroll.bar.shared.moved.set(scroll.bar.moved);
                                if let Some(bar_view) = scroll.bar.view.clone() {
                                    let wait = STAY + Duration::from_millis(10);
                                    bar_view.update(cx, |bar_view, cx| {
                                        if !bar_view.state.hovered.get() {
                                            bar_view.arm_hide(wait, cx);
                                        }
                                        cx.notify();
                                    });
                                }
                                cx.notify();
                            })
                            .ok();
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
    } else {
        strip
    };
    strip
        .block_mouse_except_scroll()
        .on_hover(cx.listener(|view, hovered, _, cx| {
            let scroll = view.scroll();
            if scroll.bar.hovered == *hovered {
                return;
            }
            let now = cx.background_executor().now();
            scroll.bar.hovered = *hovered;
            scroll.bar.moved = Some(now);
            scroll.bar.shared.hovered.set(*hovered);
            scroll.bar.shared.moved.set(Some(now));
            scroll.bar.shared.fade_done.set(false);
            if let Some(bar_view) = scroll.bar.view.clone() {
                bar_view.update(cx, |bar_view, cx| {
                    if *hovered {
                        bar_view.cancel_hide();
                    } else if !bar_view.state.held.get() {
                        bar_view.arm_hide(STAY + Duration::from_millis(10), cx);
                    }
                    cx.notify();
                });
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|view, event: &gpui::MouseDownEvent, _, cx| {
                let scroll = view.scroll();
                let track = scroll.bar.track.get();
                let at = f32::from(event.position.y - track.top());
                let [from, length] = scroll.thumb(track.size.height.into());
                // Beside the bar it comes to where the mouse is.
                let held = if (from..from + length).contains(&at) { at - from } else { length / 2.0 };
                scroll.bar.held = Some(held);
                scroll.bar.shared.held.set(true);
                scroll.drag(at - held);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .into_any_element()
}

/// How far an event wants to go to the right and down, and whether that is exact. Touchpads tell Windows
/// parts of a notch.
pub fn ways(delta: &ScrollDelta) -> ([f64; 2], bool) {
    match delta {
        ScrollDelta::Pixels(way) => ([way.x, way.y].map(|way| f32::from(way).into()), true),
        ScrollDelta::Lines(way) => {
            let notches = [way.x, way.y].map(|lines| f64::from(lines) / LINES);
            let exact = notches.iter().all(|way| way.abs() < 0.9);
            (notches.map(|way| way * NOTCH), exact)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_wheel_glides_to_where_all_its_notches_lead() {
        let start = Instant::now();
        let mut scroll = Scroll::default();
        scroll.set_limit(1000.0);
        assert!(scroll.wheel(-NOTCH, false, start));
        let mut now = start;
        let mut frames = 0;
        let mut last = 0.0;
        while scroll.advance(now) || frames == 0 {
            if frames == 3 {
                assert!(scroll.wheel(-NOTCH, false, now));
            }
            assert!(scroll.offset(1.0) >= last, "it never goes back");
            last = scroll.offset(1.0);
            now += Duration::from_millis(5);
            frames += 1;
            assert!(frames < 400, "it comes to rest");
        }
        assert_eq!(scroll.offset(1.0), 2.0 * NOTCH as f32);
        assert!(!scroll.wheel(NOTCH * 0.0, false, now));
    }

    #[test]
    fn a_touchpad_is_followed_at_once_and_ends_are_told() {
        let mut scroll = Scroll::default();
        scroll.set_limit(50.0);
        let (ways, exact) = ways(&ScrollDelta::Lines(gpui::point(0.0, -0.3)));
        assert!(exact);
        assert!(scroll.wheel(ways[1], exact, Instant::now()));
        assert!((scroll.offset(1.0) - 11.0).abs() < 0.5);
        assert!(!scroll.advance(Instant::now()), "nothing glides on");
        scroll.jump(50.0);
        assert!(!scroll.wheel(-10.0, true, Instant::now()), "nothing is left below");
        scroll.set_limit(20.0);
        assert_eq!(scroll.offset(1.0), 20.0);
    }

    #[test]
    fn the_bar_goes_where_it_is_dragged_and_leaves_after_a_while() {
        let mut scroll = Scroll::default();
        scroll.set_limit(3000.0);
        scroll.bar.track.set(Bounds::new(gpui::point(px(900.0), px(64.0)), gpui::size(px(15.0), px(600.0))));
        let now = Instant::now();
        assert_eq!(scroll.shown(now), 0.0, "nothing has moved");
        let [_, length] = scroll.thumb(600.0);
        assert_eq!(length, 100.0);
        scroll.drag(250.0);
        assert_eq!(scroll.offset(1.0), 1500.0);
        assert_eq!(scroll.thumb(600.0)[0], 250.0);
        scroll.drag(900.0);
        assert_eq!(scroll.offset(1.0), 3000.0);
        assert_eq!(scroll.shown(now), 1.0);
        assert_eq!(scroll.shown(now + STAY), 1.0);
        assert_eq!(scroll.shown(now + STAY + FADE), 0.0);
    }
}
