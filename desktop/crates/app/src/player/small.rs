//! The film in a small window above all others, for somebody who does something else meanwhile.
//!
//! It is the window of the app itself that gets small. So the film goes on without a gap, and with all its light.

use super::{Player, Stage, Stand};
use crate::{shell, tv};
use gpui::{App, AsyncWindowContext, Bounds, Context, DisplayId, Pixels, Size, Task, Window, point, px, size};
use polarity_backend::memory::Place;
use std::time::Duration;

/// How wide it is before somebody changes it, and at least.
const WIDE: f32 = 480.0;
const LEAST: f32 = 280.0;
/// It never takes more of the screen than this.
const MOST: f32 = 0.6;
/// From the corner of the screen it comes up in.
const APART: f32 = 24.0;
/// How often a window is looked at that goes somewhere else, and for how long. Leaving full screen takes a moment.
const PACE: Duration = Duration::from_millis(40);
const TRIES: usize = 60;
/// Some systems put windows where they want. After so many wishes it stays there.
const WISHES: usize = 6;
/// No frame around a window is thicker than this.
const FRAME: f32 = 64.0;

pub(super) struct Small {
    /// What is remembered of the whole window if the app closes now.
    place: Option<Place>,
    /// Where the window was.
    whole: Bounds<Pixels>,
    screen: Option<DisplayId>,
    was_maximized: bool,
    was_full: bool,
    /// Where the window was is only known once it no longer fills the screen.
    was_unknown: bool,
    is_leaving: bool,
    moving: Task<()>,
}

/// What comes once the window is as it was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Then {
    GoOn,
    FillScreen,
    Close,
}

/// As small as a window for a film gets that is `shape` times as wide as high.
fn least(shape: f64) -> Size<Pixels> {
    size(px(LEAST), px((LEAST / shape as f32).round()))
}

/// Where the small window goes: where the last one was, or into the lower right corner.
fn frame(shape: f64, before: Option<&Place>, room: Bounds<Pixels>) -> Bounds<Pixels> {
    let (shape, least) = (shape as f32, least(shape));
    let most = room.size.map(|side| f32::from(side) * MOST);
    let width = before.map_or(WIDE, |before| before.width).min(most.width).min(most.height * shape);
    let width = width.max(least.width.into()).round();
    let extent = size(px(width), px((width / shape).round()));
    let last = room.bottom_right() - point(extent.width, extent.height);
    let origin = before.map_or(last - point(px(APART), px(APART)), |before| point(px(before.x), px(before.y)));
    Bounds::new(origin.min(&last).max(&room.origin), extent)
}

fn is_near(one: Bounds<Pixels>, other: Bounds<Pixels>) -> bool {
    let near = |one: Pixels, other: Pixels| (one - other).abs() <= px(2.0);
    near(one.left(), other.left())
        && near(one.top(), other.top())
        && near(one.right(), other.right())
        && near(one.bottom(), other.bottom())
}

/// Waits until the window neither fills the screen nor is maximized. macOS moves a maximized one like any other.
async fn is_free(cx: &mut AsyncWindowContext) {
    let mut asked = false;
    for _ in 0..TRIES {
        let is_free = cx.update(|window, _| {
            let is_maximized = !cfg!(target_os = "macos") && window.is_maximized();
            if is_maximized && !window.is_fullscreen() && !std::mem::replace(&mut asked, true) {
                window.zoom_window();
            }
            !is_maximized && !window.is_fullscreen()
        });
        if is_free.unwrap_or(true) {
            return;
        }
        cx.background_executor().timer(PACE).await;
    }
}

/// What to ask for next so the window at `now` gets to `to`. Some Linux systems put their frame where the
/// window should be, and the window beside it. They get asked for that much less.
fn wish(asked: Bounds<Pixels>, now: Bounds<Pixels>, to: Bounds<Pixels>) -> Bounds<Pixels> {
    let off = to.origin - now.origin;
    let has_size = is_near(Bounds::new(to.origin, now.size), to);
    if has_size && off.x.abs() <= px(FRAME) && off.y.abs() <= px(FRAME) {
        Bounds::new(asked.origin + off, to.size)
    } else {
        to
    }
}

/// Moves the window. Systems do that when they like, and may be busy with something else.
async fn go(to: Bounds<Pixels>, screen: Option<DisplayId>, cx: &mut AsyncWindowContext) {
    let mut asked = None;
    for _ in 0..WISHES {
        let is_there = cx.update(|window, _| {
            let now = window.bounds();
            let is_there = is_near(now, to);
            if !is_there {
                let next = asked.map_or(to, |asked| wish(asked, now, to));
                window.set_bounds(next, screen);
                asked = Some(next);
            }
            is_there
        });
        if is_there.unwrap_or(true) {
            return;
        }
        cx.background_executor().timer(PACE).await;
    }
}

impl Player {
    pub fn is_small(&self) -> bool {
        self.small.is_some()
    }

    /// Where the whole window belongs while only a small one is there.
    pub fn whole_place(&self) -> Option<Place> {
        self.small.as_ref()?.place.clone()
    }

    pub(super) fn can_shrink(window: &Window, cx: &App) -> bool {
        window.can_float() && !tv::is_on(cx)
    }

    /// Makes the window small, or as it was.
    pub(super) fn turn_small(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_small() {
            return self.grow(Then::GoOn, window, cx);
        }
        if self.stand != Stand::Fills || self.stage != Stage::Playing || !Self::can_shrink(window, cx) {
            return;
        }
        let was_full = window.is_fullscreen();
        self.small = Some(Small {
            place: shell::place(window, cx),
            whole: window.window_bounds().get_bounds(),
            screen: window.display(cx).map(|screen| screen.id()),
            was_maximized: !cfg!(target_os = "macos") && window.is_maximized(),
            was_full,
            was_unknown: was_full,
            is_leaving: false,
            moving: Task::ready(()),
        });
        self.rest(cx);
        window.focus(&self.focus, cx);
        window.set_native_titlebar_visibility(false);
        if was_full {
            window.toggle_fullscreen();
        }
        let before = self.store.read(cx).backend.memory().small_window;
        self.fit_small(before, window, cx);
    }

    /// Another film may have another shape.
    pub(super) fn reshape(&mut self, shape: f64, window: &mut Window, cx: &mut Context<Self>) {
        if self.small.as_ref().is_some_and(|small| !small.is_leaving) && (shape - self.shape).abs() > 0.01 {
            self.shape = shape;
            self.fit_small(shell::place(window, cx), window, cx);
        }
        self.shape = shape;
    }

    fn fit_small(&mut self, before: Option<Place>, window: &mut Window, cx: &mut Context<Self>) {
        let screens = cx.displays();
        let named = before.as_ref().and_then(|before| {
            screens.iter().find(|screen| screen.uuid().is_ok_and(|id| id.to_string() == before.screen)).cloned()
        });
        // A place on a screen that is gone is none.
        let before = before.filter(|_| named.is_some());
        let Some(screen) = named.or_else(|| window.display(cx)) else { return };
        let (to, least, id) =
            (frame(self.shape, before.as_ref(), screen.visible_bounds()), least(self.shape), screen.id());
        let moving = cx.spawn_in(window, async move |player, cx| {
            is_free(cx).await;
            let goes = player.update_in(cx, |player, window, _| {
                let Some(small) = player.small.as_mut().filter(|small| !small.is_leaving) else { return false };
                if std::mem::take(&mut small.was_unknown) {
                    small.whole = window.window_bounds().get_bounds();
                }
                window.set_floating(Some(least));
                true
            });
            if goes.unwrap_or(false) {
                go(to, Some(id), cx).await;
            }
        });
        if let Some(small) = &mut self.small {
            small.moving = moving;
        }
    }

    /// Makes the window what it was.
    pub(super) fn grow(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_small_place(window, cx);
        let Some(small) = self.small.as_mut().filter(|small| !small.is_leaving) else { return };
        small.is_leaving = true;
        small.moving = Task::ready(());
        let (whole, screen, was_maximized) = (small.whole, small.screen, small.was_maximized);
        let fills = then == Then::FillScreen || small.was_full && !(then == Then::Close && self.was_windowed);
        if then == Then::Close
            && let Some(mpv) = &self.mpv
        {
            mpv.set("pause", true);
        }
        self.rest(cx);
        window.set_floating(None);
        // The window gets there also if another film takes the place of this one.
        let player = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                is_free(cx).await;
                go(whole, screen, cx).await;
                cx.update(|window, cx| {
                    window.set_native_titlebar_visibility(true);
                    if was_maximized && !window.is_maximized() {
                        window.zoom_window();
                    }
                    if fills && !window.is_fullscreen() {
                        window.toggle_fullscreen();
                    }
                    player
                        .update(cx, |player, cx| {
                            player.small = None;
                            cx.notify();
                            if then == Then::Close {
                                player.close(window, cx);
                            }
                        })
                        .ok();
                })
                .ok();
            })
            .detach();
    }

    /// The next one comes up where this one is.
    pub fn keep_small_place(&self, window: &Window, cx: &App) {
        if self.small.as_ref().is_some_and(|small| !small.is_leaving)
            && let Some(place) = shell::place(window, cx)
        {
            self.store.read(cx).backend.remember(|memory| memory.small_window = Some(place));
        }
    }

    /// Hides at once what steers the film, for it is somewhere else now.
    fn rest(&mut self, cx: &mut Context<Self>) {
        (self.is_awake, self.hiding, self.held, self.pressed) = (false, None, None, None);
        (self.seen, self.top) = Default::default();
        self.forget_mouse();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> Bounds<Pixels> {
        Bounds::new(point(px(0.0), px(0.0)), size(px(1920.0), px(1040.0)))
    }

    fn place(x: f32, y: f32, width: f32) -> Place {
        Place { screen: "one".into(), x, y, width, height: 1.0, is_maximized: false }
    }

    #[test]
    fn it_comes_up_in_the_corner_in_the_shape_of_the_film() {
        for shape in [16.0 / 9.0, 2.39, 4.0 / 3.0, 9.0 / 16.0] {
            let own = frame(shape, None, room());
            assert!((f64::from(own.size.width / own.size.height) - shape).abs() < 0.02, "{shape}: {own:?}");
            assert_eq!(own.bottom_right(), point(px(1896.0), px(1016.0)));
        }
        assert_eq!(frame(16.0 / 9.0, None, room()).size, size(px(480.0), px(270.0)));
    }

    #[test]
    fn it_is_where_it_was_as_far_as_the_screen_goes() {
        let own = frame(16.0 / 9.0, Some(&place(100.0, 50.0, 640.0)), room());
        assert_eq!(own, Bounds::new(point(px(100.0), px(50.0)), size(px(640.0), px(360.0))));
        let own = frame(16.0 / 9.0, Some(&place(1900.0, -80.0, 640.0)), room());
        assert_eq!(own.origin, point(px(1280.0), px(0.0)));
        assert_eq!(frame(2.0, Some(&place(0.0, 0.0, 9000.0)), room()).size.width, px(1152.0));
        assert_eq!(frame(2.0, Some(&place(0.0, 0.0, 10.0)), room()).size.width, px(LEAST));
    }

    #[test]
    fn a_frame_does_not_push_the_window_away() {
        let to = Bounds::new(point(px(100.0), px(100.0)), size(px(480.0), px(270.0)));
        let beside = Bounds::new(point(px(106.0), px(127.0)), to.size);
        assert_eq!(wish(to, beside, to).origin, point(px(94.0), px(73.0)));
        let before = Bounds::new(beside.origin, size(px(1280.0), px(820.0)));
        assert_eq!(wish(to, before, to), to);
    }
}
