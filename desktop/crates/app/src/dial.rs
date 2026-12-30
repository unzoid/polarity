//! The ring that tells how a download is doing. It turns while nothing has come yet, then fills up, and
//! at the end it is a disc.

use crate::design::{appearance, color};
use crate::spinner::turns;
use crate::steer::spot;
use crate::store::Store;
use crate::symbols;
use gpui::{App, Bounds, Div, ElementId, MouseButton, Pixels, Role, SharedString, Stateful, Window, canvas, div};
use gpui::{prelude::*, px};
use polarity_backend::downloads::{Download, State, fraction};
use polarity_backend::words::t;
use std::cell::{Cell, OnceCell};
use std::f64::consts::TAU;
use std::rc::Rc;
use std::time::Instant;
use uiui::animation::{Animated, Spring};
use uiui::colors::DynamicColor;
use uiui::geometry::{Affine, Point, point, rect};
use uiui::glass::Appearance;
use uiui::layer::Layer;
use uiui::{Symbol, Theme};

/// How large it is where there is room, and the button around it.
pub const SIDE: f64 = 26.0;
pub const BUTTON: f32 = 40.0;
/// How much of the ring is there while it turns.
const TURNING: f64 = 0.3;
/// So much is seen from the first byte on.
const LEAST: f64 = 0.02;

const DOWN: Symbol = Symbol::new("M12 4.6v14M5.8 12.6L12 18.8l6.2-6.2", "");

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stand {
    /// There is none yet, but there can be.
    Offered,
    /// Others are fetched before it.
    Queued,
    /// Nothing of it came so far.
    Waits,
    /// How much of it is here, from 0 to 1.
    Going(f64),
    Paused(f64),
    Failed(f64),
    Done,
}

impl Stand {
    pub fn of(download: &Download) -> Self {
        let part = fraction(download);
        match download.state {
            State::Done => Self::Done,
            State::Downloading if download.received == 0 => Self::Waits,
            State::Downloading => Self::Going(part),
            State::Paused => Self::Paused(part),
            State::Failed => Self::Failed(part),
        }
    }

    /// How it stands with a film or an episode.
    pub fn of_video(video: &str, store: &Store) -> Self {
        match store.download(video) {
            Some(download) => Self::of(download),
            None if store.backend.is_queued(video) => Self::Queued,
            None => Self::Offered,
        }
    }

    /// What a press does.
    pub fn deed(self) -> &'static str {
        match self {
            Self::Offered => t("Download"),
            Self::Queued => t("Waiting to download"),
            Self::Waits | Self::Going(_) => t("Pause Download"),
            Self::Paused(_) => t("Resume Download"),
            Self::Failed(_) => t("Try Again"),
            Self::Done => t("Downloaded"),
        }
    }

    /// Whether it is under way and can be paused.
    fn runs(self) -> bool {
        matches!(self, Self::Waits | Self::Going(_))
    }

    fn length(self) -> f64 {
        match self {
            Self::Offered | Self::Queued => 0.0,
            Self::Waits => TURNING,
            Self::Going(part) | Self::Paused(part) | Self::Failed(part) => part.max(LEAST),
            Self::Done => 1.0,
        }
    }
}

/// How far everything that waits has turned. It is the same for all, so that one can take the place of another.
fn phase(now: Instant) -> f64 {
    thread_local!(static BEGAN: OnceCell<Instant> = const { OnceCell::new() });
    let began = BEGAN.with(|began| *began.get_or_init(|| now));
    turns(now.saturating_duration_since(began).as_secs_f64())
}

/// How it is seen on the way from one stand to the next.
#[derive(Clone, Copy, Debug)]
struct Look {
    angle: Animated,
    length: Animated,
    /// How much of the ring there is at all, and of the disc.
    ring: Animated,
    disc: Animated,
    /// How much each of these is so, which the mark in the middle and the colour go by.
    queued: Animated,
    paused: Animated,
    failed: Animated,
    /// Whether it can be paused.
    runs: Animated,
    at: Option<Instant>,
}

impl Look {
    fn of(stand: Stand, now: Instant) -> Self {
        let yes = |is_so: bool| Animated::at(f64::from(u8::from(is_so)));
        Self {
            angle: Animated::at(if stand == Stand::Waits { phase(now) } else { 0.0 }),
            length: Animated::at(stand.length()),
            ring: yes(stand != Stand::Offered),
            disc: yes(stand == Stand::Done),
            queued: yes(stand == Stand::Queued),
            paused: yes(matches!(stand, Stand::Paused(_))),
            failed: yes(matches!(stand, Stand::Failed(_))),
            runs: yes(stand.runs()),
            at: None,
        }
    }

    /// Returns whether it goes on.
    fn advance(&mut self, stand: Stand, now: Instant, is_still: bool) -> bool {
        if is_still && stand != Stand::Waits {
            *self = Self::of(stand, now);
            return false;
        }
        let time = self.at.map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64().min(0.05));
        self.length.target = stand.length();
        self.ring.target = f64::from(u8::from(stand != Stand::Offered));
        self.disc.target = f64::from(u8::from(stand == Stand::Done));
        self.queued.target = f64::from(u8::from(stand == Stand::Queued));
        self.paused.target = f64::from(u8::from(matches!(stand, Stand::Paused(_))));
        self.failed.target = f64::from(u8::from(matches!(stand, Stand::Failed(_))));
        self.runs.target = f64::from(u8::from(stand.runs()));
        // What comes with each new number is less than a pixel, and not worth a way there.
        if (self.length.target - self.length.value).abs() < 0.006 && self.length.velocity == 0.0 {
            self.length.set(self.length.target);
        }
        if stand == Stand::Waits {
            self.angle.set(phase(now));
        } else {
            // It turns on to the top, never back.
            if self.angle.target == self.angle.value && self.angle.value.fract() != 0.0 {
                self.angle.velocity = 1.6;
                self.angle.target = (self.angle.value + 0.3).ceil();
            }
            self.angle.advance(Spring::from_response(0.55, 1.0), time);
        }
        self.length.advance(Spring::from_response(0.5, 1.0), time);
        self.ring.advance(Spring::from_response(0.3, 0.9), time);
        // The ring closes before the disc comes.
        if self.disc.target == 0.0 || self.length.value > 0.97 {
            self.disc.advance(Spring::from_response(0.34, 0.62), time);
        }
        let mut moves = stand == Stand::Waits;
        for mark in [&mut self.queued, &mut self.paused, &mut self.failed, &mut self.runs] {
            mark.advance(Spring::from_response(0.26, 1.0), time);
            moves |= mark.settle(0.004, 0.02);
        }
        for (way, near) in [(&mut self.length, 0.002), (&mut self.ring, 0.004), (&mut self.disc, 0.004)] {
            moves |= way.settle(near, 0.02);
        }
        if stand != Stand::Waits && !self.angle.settle(0.001, 0.02) {
            self.angle.set(0.0);
        } else {
            moves = true;
        }
        self.at = moves.then_some(now);
        moves
    }
}

/// It on a square of `side`, from the upper left corner on.
fn draw(look: &Look, side: f64, tint: DynamicColor, light: Appearance, scale: f64) -> Layer {
    let whole = Layer::new();
    whole.set_frame(rect(0.0, 0.0, side, side));
    let middle = point(side / 2.0, side / 2.0);
    let ink = tint.resolve(light).mix(DynamicColor::ORANGE.resolve(light), look.failed.value);
    let line = (side * 0.105).max(2.0);
    let (ring, disc) = (look.ring.value.clamp(0.0, 1.0), look.disc.value.max(0.0));
    if ring > 0.0 && disc < 1.0 {
        let quiet = 1.0 - 0.45 * look.paused.value;
        for (part, seen, turn) in [(1.0, 0.24, 0.0), (look.length.value, quiet, look.angle.value.fract())] {
            if part <= 0.0 {
                continue;
            }
            let arc = uiui::arc(part, side, line, ink, scale);
            arc.set_position(middle);
            arc.set_opacity(seen * ring);
            arc.set_transform(Affine::rotation(turn * TAU));
            whole.add_sublayer(&arc);
        }
    }
    let put = |symbol: Symbol, size: f64, color, seen: f64, large: f64| {
        let mark = symbol.mark(size, color, scale);
        mark.set_position(middle);
        mark.set_opacity(seen.clamp(0.0, 1.0));
        mark.set_transform(Affine::scale(large, large));
        whole.add_sublayer(&mark);
    };
    if disc > 0.0 {
        let own = Layer::new();
        own.set_bounds(rect(0.0, 0.0, side, side));
        own.set_position(middle);
        own.set_corner_radius(side / 2.0);
        own.set_background(ink);
        own.set_transform(Affine::scale(disc, disc));
        own.set_opacity((disc * 3.0).min(1.0));
        whole.add_sublayer(&own);
        put(DOWN, side * 0.46, uiui::color::Color::WHITE, disc * 2.0 - 0.6, disc);
    }
    let [queued, paused, failed] = [look.queued, look.paused, look.failed].map(|mark| mark.value.clamp(0.0, 1.0));
    // One that waited grows no second mark when it is paused.
    let down = queued.max(paused);
    for (symbol, seen, there) in [(DOWN, (0.45 * queued).max(paused), down), (Symbol::RESET, failed, failed)] {
        if there > 0.0 {
            put(symbol, side * 0.42, ink, seen * ring, swapped(there));
        }
    }
    whole
}

/// How large a mark is of which so much is there.
fn swapped(there: f64) -> f64 {
    0.6 + 0.4 * there
}

/// The ring by itself.
pub fn dial(id: impl Into<ElementId>, stand: Stand, side: f64, window: &mut Window, cx: &mut App) -> Div {
    let look = look(id.into(), stand, window, cx);
    shown(look, side, window, cx)
}

/// How the ring of `id` looks now. It is asked once in each frame.
fn look(id: ElementId, stand: Stand, window: &mut Window, cx: &mut App) -> Look {
    let (now, is_still) = (cx.background_executor().now(), cx.reduce_motion());
    let state = window.use_keyed_state((id, "dial"), cx, |_, _| Look::of(stand, now));
    let (look, moves) = state.update(cx, |look, _| {
        let moves = look.advance(stand, now, is_still);
        (*look, moves)
    });
    if moves {
        window.request_animation_frame();
    }
    look
}

fn shown(look: Look, side: f64, window: &Window, cx: &App) -> Div {
    let (tint, light) = (cx.global::<Theme>().tint, appearance(window, cx));
    div().flex_none().size(px(side as f32)).child(
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let layer = draw(&look, side, tint, light, window.scale_factor().into());
                uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
            },
        )
        .size_full(),
    )
}

/// Where the middle of a ring is, once it was painted.
pub type Place = Rc<Cell<Option<Point>>>;

/// Tells `place` where it is itself.
pub fn tells(place: Place) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), _, _| {
            let middle = bounds.center();
            place.set(Some(point(f32::from(middle.x).into(), f32::from(middle.y).into())));
        },
    )
    .absolute()
    .inset_0()
}

/// The ring as a button. The caller says what a click does.
pub fn button(id: SharedString, stand: Stand, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let own = SharedString::from(format!("{id} dial"));
    let (focus, place) = spot(&own, window, cx);
    let (hover, ring) = (color(DynamicColor::SYSTEM_FILL, window, cx), crate::design::focus(window, cx));
    let look = look(own.clone().into(), stand, window, cx);
    let over = |seen: f64| div().absolute().inset_0().flex().items_center().justify_center().opacity(seen as f32);
    let (offered, runs) = (1.0 - look.ring.value, look.runs.value.min(1.0));
    div()
        .id(own.clone())
        .group(own.clone())
        .role(Role::Button)
        .aria_label(stand.deed())
        .track_focus(&focus)
        .relative()
        .flex_none()
        .size(px(BUTTON))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.border_2().border_color(ring))
        .child(place)
        .child(shown(look, SIDE, window, cx))
        .when(offered > 0.0, |view| {
            view.child(over(offered).child(symbols::TRAY.icon(17.0, DynamicColor::SECONDARY_LABEL)))
        })
        .when(runs > 0.0, |view| {
            // It is there with the mouse at once, and leaves its place to the next mark in its own time.
            let pause = div().opacity(0.0).group_hover(own.clone(), |style| style.opacity(1.0));
            view.child(over(runs).child(pause.child(symbols::PAUSE.icon(10.0, cx.global::<Theme>().tint))))
        })
        // What it lies on may not take it for a press on itself.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// A ring on its way from one place to another.
pub struct Flight {
    pub video: String,
    from: Point,
    pub to: Place,
    begun: Instant,
}

/// How long it is seen.
const FLIES: f64 = 0.62;
/// How far it goes to the side on the way.
const BOW: f64 = 46.0;

impl Flight {
    pub fn new(video: String, from: Point, now: Instant) -> Self {
        Self { video, from, to: Place::default(), begun: now }
    }

    fn time(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.begun).as_secs_f64()
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.time(now) >= FLIES
    }

    /// The ring where it is now. `aside` is how far away from its place the page is that it goes to.
    pub fn element(&self, aside: f64, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let now = cx.background_executor().now();
        let look = Look::of(Stand::Waits, now);
        let (from, to, time) = (self.from, self.to.clone(), self.time(now));
        let (tint, light) = (cx.global::<Theme>().tint, appearance(window, cx));
        window.request_animation_frame();
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let ring = draw(&look, SIDE, tint, light, window.scale_factor().into());
                let all = Layer::new();
                let plate = Layer::new();
                let side = BUTTON.into();
                plate.set_bounds(rect(0.0, 0.0, side, side));
                plate.set_corner_radius(side / 2.0);
                plate.set_background(DynamicColor::TERTIARY_SYSTEM_BACKGROUND.resolve(light));
                all.set_bounds(rect(0.0, 0.0, side, side));
                let (middle, large, off) = match to.get() {
                    Some(to) => {
                        let to = point(to.x - aside, to.y);
                        let along = way(time);
                        let lifted = (along.clamp(0.0, 1.0) * std::f64::consts::PI).sin();
                        let bow = BOW.min((to.y - from.y).abs() * 0.2) * lifted;
                        let x = from.x + (to.x - from.x) * along - if window.is_right_to_left() { -bow } else { bow };
                        (point(x, from.y + (to.y - from.y) * along), 1.0 + 0.22 * lifted, lifted)
                    }
                    // Nobody would see it arrive.
                    None => (from, 1.0 - 0.4 * (time / 0.25).min(1.0), 0.0),
                };
                plate.set_opacity(off);
                plate.set_position(point(side / 2.0, side / 2.0));
                all.add_sublayer(&plate);
                ring.set_position(point(side / 2.0, side / 2.0));
                all.add_sublayer(&ring);
                all.set_position(middle);
                all.set_transform(Affine::scale(large, large));
                if to.get().is_none() {
                    all.set_opacity(1.0 - (time / 0.25).min(1.0));
                }
                uiui::paint(&all, Default::default(), window.content_mask().bounds, window);
            },
        )
        .absolute()
        .inset_0()
    }
}

/// How far a flight is after some time, from 0 to 1.
fn way(time: f64) -> f64 {
    if time <= 0.0 { 0.0 } else { Spring::from_response(0.46, 0.9).value(1.0, 0.0, time) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_ring_that_turns_ends_at_the_top_and_never_goes_back() {
        let mut now = Instant::now();
        let mut look = Look::of(Stand::Waits, now);
        for _ in 0..70 {
            now += Duration::from_millis(8);
            assert!(look.advance(Stand::Waits, now, false));
        }
        let mut before = look.angle.value;
        let mut steps = 0;
        loop {
            now += Duration::from_millis(8);
            steps += 1;
            if !look.advance(Stand::Going(0.4), now, false) {
                break;
            }
            assert!(look.angle.value > before - 0.01 && look.angle.value - before < 0.1, "{before} {look:?}");
            before = look.angle.value;
            assert!(steps < 250, "{look:?}");
        }
        assert_eq!((look.angle.value, look.length.value), (0.0, 0.4));
    }

    #[test]
    fn it_closes_before_it_is_a_disc() {
        let mut now = Instant::now();
        let mut look = Look::of(Stand::Going(0.9), now);
        let mut moves = true;
        while moves {
            now += Duration::from_millis(8);
            moves = look.advance(Stand::Done, now, false);
            assert!(look.disc.value == 0.0 || look.length.value > 0.97, "{look:?}");
        }
        assert_eq!((look.length.value, look.disc.value), (1.0, 1.0));
    }

    #[test]
    fn a_flight_is_there_when_it_is_over() {
        assert_eq!(way(0.0), 0.0);
        assert!((way(FLIES) - 1.0).abs() < 0.012, "{}", way(FLIES));
    }
}
