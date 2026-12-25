//! What a search in the settings led to: its row is scrolled to and lights up for a moment.

use crate::design::color;
use gpui::{App, Bounds, Global, IntoElement, Pixels, SharedString, Window, canvas, fill, prelude::*, px};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::Theme;

/// How long it stays lit, and how long that takes to fade.
const LIT: Duration = Duration::from_millis(900);
const FADE: Duration = Duration::from_millis(600);

pub struct Found {
    label: SharedString,
    since: Instant,
    /// Where it was drawn last.
    place: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Whether the timer that ends the static hold has been scheduled.
    scheduled: Rc<Cell<bool>>,
}

impl Global for Found {}

pub fn look_for(label: SharedString, cx: &mut App) {
    let since = cx.background_executor().now();
    cx.set_global(Found { label, since, place: Rc::default(), scheduled: Rc::default() });
}

pub fn forget(cx: &mut App) {
    if cx.has_global::<Found>() {
        cx.remove_global::<Found>();
    }
}

/// Where the row is, once it was drawn.
pub fn place(cx: &App) -> Option<Bounds<Pixels>> {
    cx.try_global::<Found>()?.place.get()
}

/// The light behind what is called `label`, if that is what was looked for. It goes `beyond` its edges. For a `relative` parent.
pub fn light(label: &str, radius: f32, beyond: f32, window: &Window, cx: &App) -> Option<impl IntoElement + use<>> {
    let found = cx.try_global::<Found>().filter(|found| found.label == label)?;
    let elapsed = cx.background_executor().now().saturating_duration_since(found.since);
    let gone = elapsed.saturating_sub(LIT);
    let left = 1.0 - (gone.as_secs_f32() / FADE.as_secs_f32()).min(1.0);
    let light = color(cx.global::<Theme>().tint, window, cx).opacity(0.24 * left);
    let (place, scheduled, since) = (found.place.clone(), found.scheduled.clone(), found.since);
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
        place.set(Some(bounds));
        if left > 0.0 {
            window.paint_quad(fill(bounds.dilate(px(beyond)), light).corner_radii(px(radius)));
        }
        if elapsed < LIT {
            if !scheduled.replace(true) {
                let wait = LIT - elapsed;
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(wait).await;
                    cx.update(|cx| {
                        if cx.try_global::<Found>().is_some_and(|found| found.since == since) {
                            cx.refresh_windows();
                        }
                    });
                })
                .detach();
            }
        } else if left > 0.0 {
            window.request_animation_frame();
        } else if cx.try_global::<Found>().is_some_and(|found| found.since == since) {
            cx.remove_global::<Found>();
        }
    };
    Some(canvas(|_, _, _| {}, paint).absolute().inset_0())
}
