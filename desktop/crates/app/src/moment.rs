//! What is seen when something that happens once in a while was done: a picture in a circle that is glad about it.

use crate::design::appearance;
use crate::spinner::turns;
use gpui::{Context, Window, canvas, div, prelude::*, px};
use std::f64::consts::TAU;
use std::time::Instant;
use uiui::animation::Spring;
use uiui::geometry::{Affine, point, rect};
use uiui::layer::Layer;
use uiui::{Drawing, Symbol, Theme};

/// How large the circle is, and an icon beside text of which size is on it.
pub const SIDE: f32 = 72.0;
const ICON: f64 = 23.0;
/// How long after the end the picture does what it does, so that it is seen.
const LATER: f64 = 0.3;
/// How long the light around it takes, and how far it goes.
const GLOWS: f64 = 0.65;
const FAR: f64 = 60.0;
const DOTS: usize = 10;

const LOCK: Symbol = Symbol::new(
    "M6.8 10.8h10.4a2 2 0 0 1 2 2v5.6a2 2 0 0 1-2 2H6.8a2 2 0 0 1-2-2v-5.6a2 2 0 0 1 2-2z",
    "M6.8 10.8h10.4a2 2 0 0 1 2 2v5.6a2 2 0 0 1-2 2H6.8a2 2 0 0 1-2-2v-5.6a2 2 0 0 1 2-2z",
);
/// One leg of it is longer and stays in the lock when that is open.
const SHACKLE: Symbol = Symbol::new("M8.2 14V7.6a3.8 3.8 0 0 1 7.6 0v3.4", "");
const RAISED: f64 = 3.2;
/// The third of a thin ring, around the circle.
const ARC: Drawing = Drawing::new(
    "M4300.0 2200.0A2100 2100 0 0 1 1150.0 4018.7A80 80 0 0 1 1230.0 3880.1A1940 1940 0 0 0 4140.0 2200.0A80 80 0 0 1 4300.0 2200.0z",
    [0, 0, 4400, 4400],
);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A lock that snaps shut, or springs open.
    Locks,
    Opens,
    Key,
}

/// It waits until it is told that it is done.
pub struct Moment {
    kind: Kind,
    begun: Option<Instant>,
    done: Option<Instant>,
}

/// The way from 0 to 1 `time` after it began.
fn along(spring: Spring, time: f64) -> f64 {
    if time <= 0.0 { 0.0 } else { spring.value(1.0, 0.0, time) }
}

fn out(part: f64) -> f64 {
    1.0 - (1.0 - part.clamp(0.0, 1.0)).powi(3)
}

/// How large the picture is `time` after it snapped: it gives way and comes back a little too far.
fn bump(time: f64) -> f64 {
    const DOWN: f64 = 0.05;
    match time {
        ..=0.0 => 1.0,
        ..=DOWN => 1.0 - 0.1 * time / DOWN,
        _ => 0.9 + 0.1 * along(Spring::from_response(0.28, 0.42), time - DOWN),
    }
}

impl Moment {
    pub fn new(kind: Kind) -> Self {
        Self { kind, begun: None, done: None }
    }

    /// One of something that is done already.
    pub fn done(kind: Kind, cx: &Context<Self>) -> Self {
        Self { done: Some(cx.background_executor().now()), ..Self::new(kind) }
    }

    pub fn finish(&mut self, cx: &mut Context<Self>) {
        self.done.get_or_insert(cx.background_executor().now());
        cx.notify();
    }

    fn is_going(&self, came: f64, since: Option<f64>) -> bool {
        came < 0.8 || since.map_or(self.kind == Kind::Key, |since| since < LATER + 1.2)
    }
}

impl Render for Moment {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (now, still) = (cx.background_executor().now(), cx.reduce_motion());
        let since = |at: Instant| if still { 1e3 } else { now.saturating_duration_since(at).as_secs_f64() };
        let came = since(*self.begun.get_or_insert(now));
        let after = self.done.map(since);
        if !still && self.is_going(came, after) {
            window.request_animation_frame();
        }
        let (kind, tint) =
            (self.kind, cx.try_global::<Theme>().copied().unwrap_or_default().tint.resolve(appearance(window, cx)));
        let snap = after.map_or(-1.0, |after| after - LATER);
        let picture = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let (scale, side) = (f64::from(window.scale_factor()), f64::from(SIDE));
                let middle = point(side / 2.0, side / 2.0);
                let disc = |side: f64, light: f64| {
                    let disc = Layer::new();
                    disc.set_bounds(rect(0.0, 0.0, side, side));
                    disc.set_position(middle);
                    disc.set_corner_radius(side / 2.0);
                    disc.set_background(tint.with_alpha(light as f32));
                    disc
                };
                let all = Layer::new();
                all.set_bounds(rect(0.0, 0.0, side, side));
                all.set_position(middle);
                let large = 0.6 + 0.4 * along(Spring::from_response(0.34, 0.62), came);
                all.set_opacity(out(came / 0.16));
                all.set_transform(Affine::scale(large, large));
                if (0.0..GLOWS).contains(&snap) {
                    let far = out(snap / GLOWS);
                    all.add_sublayer(&disc(side + FAR * far, 0.2 * (1.0 - far)));
                    for index in 0..DOTS {
                        let turn = (index as f64 + 0.5) / DOTS as f64 * TAU;
                        // Every other one goes a little farther.
                        let away = side * 0.5 + (if index % 2 == 0 { 20.0 } else { 30.0 }) * far;
                        let dot = disc(4.0 * (1.0 - far * far), 1.0 - far * far);
                        dot.set_position(point(middle.x + away * turn.cos(), middle.y + away * turn.sin()));
                        all.add_sublayer(&dot);
                    }
                }
                all.add_sublayer(&disc(side, 0.16));
                // What goes around it while somebody waits.
                let waits = if kind == Kind::Key { 1.0 - out(after.unwrap_or(0.0) / 0.2) } else { 0.0 };
                if waits > 0.0 {
                    let arc = ARC.mark(side + 12.0, tint, scale * 2.0);
                    arc.set_position(middle);
                    arc.set_opacity(waits * out((came - 0.15) / 0.2));
                    arc.set_transform(Affine::rotation(turns(came) * TAU));
                    all.add_sublayer(&arc);
                }
                let (icon, bump) = (Layer::new(), bump(snap));
                icon.set_bounds(rect(0.0, 0.0, side, side));
                icon.set_position(middle);
                icon.set_transform(Affine::scale(bump, bump));
                let one = ICON / 17.0;
                let put = |symbol: Symbol, up: f64| {
                    let part = symbol.mark(ICON, tint, scale);
                    part.set_position(point(middle.x, middle.y - up * one));
                    icon.add_sublayer(&part);
                };
                match kind {
                    Kind::Locks | Kind::Opens => {
                        let way = along(Spring::from_response(0.2, 0.55), snap);
                        let raised = if kind == Kind::Locks { 1.0 - way } else { way };
                        put(SHACKLE, RAISED * raised);
                        put(LOCK, 0.0);
                    }
                    Kind::Key => put(crate::symbols::KEY, 0.0),
                }
                all.add_sublayer(&icon);
                uiui::paint(&all, bounds.origin, window.content_mask().bounds, window);
            },
        );
        div().flex_none().size(px(SIDE)).child(picture.size_full())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_gives_way_and_comes_to_rest() {
        assert_eq!((bump(-1.0), bump(0.0)), (1.0, 1.0));
        let sizes: Vec<_> = (0..1200).map(|step| bump(f64::from(step) / 1000.0)).collect();
        assert!(sizes.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.004), "it never jumps");
        assert!(sizes.iter().copied().fold(0.0, f64::max) > 1.01 && (sizes[1199] - 1.0).abs() < 1e-3);
    }
}
