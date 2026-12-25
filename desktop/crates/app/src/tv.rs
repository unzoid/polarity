//! The app on a television: it fills the screen, and all of it is large enough to be read from a couch.

use gpui::{App, Global, Window};
use uiui::Theme;

/// How wide a page is then, whatever the screen has.
const WIDTH: f32 = 1200.0;

#[derive(Clone, Copy, Default)]
pub struct Tv {
    is_on: bool,
    /// The window filled the screen before.
    was_full: bool,
    /// It does by now. Windows takes a moment for it.
    is_full: bool,
}

impl Global for Tv {}

pub fn is_on(cx: &App) -> bool {
    cx.try_global::<Tv>().is_some_and(|tv| tv.is_on)
}

pub fn set(on: bool, window: &mut Window, cx: &mut App) {
    if on == is_on(cx) {
        return;
    }
    let is_full = window.is_fullscreen();
    let was_full = cx.try_global::<Tv>().is_some_and(|tv| tv.was_full);
    turn(if on { Tv { is_on: true, was_full: is_full, is_full } } else { Tv::default() }, cx);
    if is_full != (on || was_full) {
        window.toggle_fullscreen();
    }
    window.set_zoom(zoom(on, window));
}

fn turn(tv: Tv, cx: &mut App) {
    cx.set_global(tv);
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    cx.set_global(Theme { lights_focus: tv.is_on, ..theme });
}

/// Follows the window. One that no longer fills the screen isn't on a television.
pub fn follow(window: &mut Window, cx: &mut App) {
    let Some(tv) = cx.try_global::<Tv>().copied().filter(|tv| tv.is_on) else { return };
    let is_full = window.is_fullscreen();
    if tv.is_full && !is_full {
        turn(Tv::default(), cx);
    } else if is_full && !tv.is_full {
        turn(Tv { is_full, ..tv }, cx);
    }
    window.set_zoom(zoom(is_on(cx), window));
}

fn zoom(is_on: bool, window: &Window) -> f32 {
    let width = f32::from(window.viewport_size().width) * window.zoom();
    if is_on { larger(width) } else { 1.0 }
}

fn larger(width: f32) -> f32 {
    (width / WIDTH).clamp(1.0, 4.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        Context, MouseButton, MouseDownEvent, Pixels, Point, Render, TestAppContext, VisualTestContext, div, point,
        prelude::*, px, size,
    };

    struct Page(Option<Point<Pixels>>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().on_mouse_down(
                MouseButton::Left,
                cx.listener(|page, event: &MouseDownEvent, _, _| page.0 = Some(event.position)),
            )
        }
    }

    #[gpui::test]
    fn the_window_is_full_and_large_until_it_is_left(cx: &mut TestAppContext) {
        let window = cx.add_window(|window, cx| {
            cx.observe_window_bounds(window, |_, window, cx| follow(window, cx)).detach();
            Page(None)
        });
        let mut view = VisualTestContext::from_window(window.into(), cx);
        view.simulate_resize(size(px(2400.0), px(1350.0)));
        let state = |view: &mut VisualTestContext| {
            view.update(|window, cx| (is_on(cx), window.is_fullscreen(), window.viewport_size().width))
        };
        view.update(|window, cx| set(true, window, cx));
        view.run_until_parked();
        assert_eq!(state(&mut view), (true, true, px(WIDTH)));
        view.simulate_mouse_down(point(px(1000.0), px(500.0)), MouseButton::Left, Default::default());
        assert_eq!(window.read_with(cx, |page, _| page.0).unwrap(), Some(point(px(500.0), px(250.0))));
        // Such as with a button of the player.
        view.update(|window, _| window.toggle_fullscreen());
        view.run_until_parked();
        assert_eq!(state(&mut view), (false, false, px(2400.0)));
        view.update(|window, cx| set(true, window, cx));
        view.run_until_parked();
        view.update(|window, cx| set(false, window, cx));
        view.run_until_parked();
        assert_eq!(state(&mut view), (false, false, px(2400.0)));
    }

    #[test]
    fn a_page_is_as_wide_on_every_television() {
        assert_eq!([1920.0, 2560.0, 3840.0].map(|width: f32| (width / larger(width)).round()), [WIDTH; 3]);
        assert_eq!(larger(1000.0), 1.0, "nothing gets smaller");
    }
}
