//! Where goes what the user takes away. The chosen cards leave the page and wait in a bin, and fall into it once
//! that is confirmed. Otherwise they fly back to where they were.

use crate::card::Taken;
use crate::design::{TITLE, appearance, begin, button, color, heading, raster};
use gpui::{
    App, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable as _, KeyDownEvent, SharedString, Window,
    canvas, div, prelude::*, px,
};
use polarity_backend::words::t;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::time::Instant;
use uiui::animation::{Animated, Spring, ease};
use uiui::colors::DynamicColor;
use uiui::filter::Filter;
use uiui::flow::travels;
use uiui::geometry::{Affine, Point, Rect, point, rect};
use uiui::glass::Appearance;
use uiui::layer::{BackdropLayer, Contents, ImageData, Layer};
use uiui::{GlassButton, GlassButtonSize};

/// What is about to go away.
pub struct Throw {
    /// The cards that stand for it. Those that are seen fly into the bin.
    pub cards: Vec<ElementId>,
    pub title: SharedString,
    pub message: SharedString,
    pub action: &'static str,
    /// Takes it away.
    pub then: Box<dyn Fn(&mut App)>,
}

impl fmt::Debug for Throw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Throw").field("title", &self.title).finish_non_exhaustive()
    }
}

/// The bin, in the points it is drawn in: how large it is, the front of its rim, and its floor.
const BIN: [f64; 2] = [176.0, 196.0];
const RIM: f64 = 35.0;
const FLOOR: f64 = 180.0;
const FRONT: &str =
    "M6 22 A82 13 0 0 0 170 22 L153 166 C152 177 148 181 140 183 Q88 191 36 183 C28 181 24 177 23 166 Z";
const FRONT_RIM: &str = "M6 22 A82 13 0 0 0 170 22";
const BACK_RIM: &str = "M6 22 A82 13 0 0 1 170 22";
/// How wide a card is in the bin, and how much of it looks out.
const WIDE: f64 = 128.0;
const OUT: f64 = 0.58;
/// How the cards lie in it, the first one in front: to the side, down, and turned in degrees.
const FAN: [[f64; 3]; 3] = [[-2.0, 0.0, -3.0], [18.0, -12.0, 9.0], [-19.0, -8.0, -10.0]];
/// How far above it they gather before they drop, and when they do, in seconds.
const ABOVE: f64 = 74.0;
const DROPS: f64 = 0.15;
/// How long after another one a card goes.
const APART: f64 = 0.025;

/// How long everything takes to come and to go, how long a card falls, and how long the bin stays after that.
const COMES: f64 = 0.27;
const GOES: f64 = 0.25;
const FALLS: f64 = 0.13;
const STAYS: f64 = 0.15;

/// How blurred the page is in the end, before it is gone.
const BLUR: f64 = 24.0;
const WORDS: f64 = 100.0;
const HEAD: f64 = 56.0;
const BUTTON: f64 = 300.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Open,
    /// They fall, for this long already.
    Falls(f64),
    /// It is done, and all of this goes.
    Leaves,
    /// Nothing was taken away.
    Returns,
}

struct Flown {
    taken: Taken,
    /// Where it was, and how large.
    from: Point,
    part: f64,
    /// From the page to above the bin, and from there into it.
    way: Animated,
    drop: Animated,
}

/// There is nothing left of it to see.
pub struct Emptied;

pub struct Bin {
    throw: Rc<Throw>,
    flown: Vec<Flown>,
    phase: Phase,
    remove: Entity<GlassButton>,
    cancel: Entity<GlassButton>,
    focus: FocusHandle,
    at: Option<Instant>,
    /// Since it came.
    time: f64,
    /// How far it has come, from 0 to 1.
    shown: f64,
    /// The bin gives way a little when something lands in it.
    thud: Animated,
}

impl EventEmitter<Emptied> for Bin {}

/// How much of something is seen that comes between two points of the way.
fn ramp(way: f64, from: f64, to: f64) -> f64 {
    ease(((way - from) / (to - from)).clamp(0.0, 1.0))
}

impl Bin {
    pub fn new(throw: Rc<Throw>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let action = throw.action;
        let remove = button(
            |cx| GlassButton::title(action, cx).size(GlassButtonSize::Large).destructive().wide(),
            window,
            cx,
            |bin: &mut Self, _, cx| bin.confirm(cx),
        );
        let cancel = button(
            |cx| GlassButton::title(t("Cancel"), cx).size(GlassButtonSize::Large).wide(),
            window,
            cx,
            |bin: &mut Self, _, cx| bin.cancel(cx),
        );
        let seen = throw.cards.iter().filter_map(|id| Taken::of(id, window, cx));
        let seen: Vec<_> = seen.take(FAN.len()).collect();
        let flown: Vec<_> = seen
            .into_iter()
            .map(|taken| {
                let at = taken.place(cx);
                taken.lend(true, cx);
                Flown {
                    from: middle(at),
                    part: f64::from(f32::from(at.size.width)) / taken.extent.width,
                    taken,
                    way: Animated { target: 1.0, ..Animated::default() },
                    drop: Animated::default(),
                }
            })
            .collect();
        // Nobody deletes anything by a second press of the same key.
        window.focus(&cancel.focus_handle(cx), cx);
        Self {
            throw,
            flown,
            phase: Phase::Open,
            remove,
            cancel,
            focus: cx.focus_handle(),
            at: None,
            time: 0.0,
            shown: 0.0,
            thud: Animated::default(),
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.phase == Phase::Open {
            self.phase = Phase::Falls(0.0);
            cx.notify();
        }
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.phase == Phase::Open {
            self.phase = Phase::Returns;
            for flown in &mut self.flown {
                flown.way.target = 0.0;
                // The page can have another size by now.
                let at = flown.taken.place(cx);
                flown.from = middle(at);
                flown.part = f64::from(f32::from(at.size.width)) / flown.taken.extent.width;
            }
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => self.cancel(cx),
            "tab" | "up" | "down" => {
                let [remove, cancel] = [&self.remove, &self.cancel].map(|button| button.focus_handle(cx));
                window.focus(if cancel.is_focused(window) { &remove } else { &cancel }, cx);
            }
            _ => {}
        }
        // Nothing below hears of keys.
        cx.stop_propagation();
    }

    /// Goes on to `now`. Returns whether it goes on after that.
    fn advance(&mut self, now: Instant, still: bool, cx: &mut Context<Self>) -> bool {
        let time = self.at.map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64().min(0.05));
        self.time += time;
        let mut moves = false;
        match &mut self.phase {
            Phase::Open => {}
            Phase::Falls(since) => {
                let whole = if still { 0.0 } else { FALLS + APART * self.flown.len().saturating_sub(1) as f64 };
                let before = std::mem::replace(since, *since + time);
                if before < whole && *since >= whole && !self.flown.is_empty() {
                    self.thud.velocity = 4.2;
                }
                if *since >= whole + STAYS {
                    self.phase = Phase::Leaves;
                    (self.throw.then)(cx);
                }
                moves = true;
            }
            Phase::Leaves | Phase::Returns => moves = true,
        }
        let is_going = matches!(self.phase, Phase::Leaves | Phase::Returns);
        self.shown = match is_going {
            true => (self.shown - time / GOES).max(0.0),
            false => (self.shown + time / COMES).min(1.0),
        };
        moves |= self.shown < 1.0;
        for (index, flown) in self.flown.iter_mut().enumerate() {
            if self.phase != Phase::Returns && self.time > DROPS + APART * index as f64 {
                flown.drop.target = 1.0;
            }
            if still {
                flown.way.set(1.0);
                flown.drop.set(1.0);
                continue;
            }
            let spring = if is_going { travels() } else { Spring::from_response(0.25, 1.0) };
            flown.way.advance(spring, time);
            flown.drop.advance(Spring::from_response(0.3, 0.58), time);
            moves |= flown.way.settle(0.0005, 0.005) | flown.drop.settle(0.001, 0.01);
            // It waits for the time to drop.
            moves |= self.phase == Phase::Open && flown.drop.target == 0.0;
        }
        self.thud.advance(Spring::from_response(0.24, 0.45), time);
        moves |= self.thud.settle(0.001, 0.01);
        let is_home = self.phase == Phase::Leaves || still || self.flown.iter().all(|flown| flown.way.value == 0.0);
        if is_going && self.shown == 0.0 && is_home {
            for flown in &self.flown {
                flown.taken.lend(false, cx);
            }
            cx.emit(Emptied);
            return false;
        }
        self.at = moves.then_some(now);
        moves
    }

    /// What the page goes away behind.
    fn ground(&self, extent: Rect, still: bool, window: &Window, cx: &App) -> Layer {
        let look = appearance(window, cx);
        let root = Layer::new();
        root.set_frame(extent);
        let ground = DynamicColor::SYSTEM_BACKGROUND.resolve(look);
        let shown = ease(self.shown);
        if shown < 1.0 && !still {
            let blur = BackdropLayer::new();
            blur.set_frame(extent);
            let radius = BLUR * shown;
            blur.set_scale(if radius < 4.0 { 0.5 } else { 0.25 });
            blur.set_filters(vec![Filter::Blur { radius }]);
            root.add_sublayer(&blur);
        }
        let veil = Layer::new();
        veil.set_frame(extent);
        veil.set_background(ground);
        veil.set_opacity(shown);
        root.add_sublayer(&veil);
        root
    }

    /// The bin with the cards, for a window of this size with the bin at `corner`.
    fn picture(&self, extent: Rect, corner: Point, still: bool, window: &Window, cx: &App) -> Layer {
        let look = appearance(window, cx);
        let root = Layer::new();
        root.set_frame(extent);
        let seen = ramp(self.shown, 0.1, 0.8);
        let lands = self.flown.iter().map(|flown| flown.drop.value - 1.0).fold(0.0, f64::max);
        let gives = lands * 0.7 + self.thud.value;
        let small = if still { 1.0 } else { 0.9 + 0.1 * seen };
        let part = [small * (1.0 + 0.3 * gives), small * (1.0 - 0.4 * gives)];
        let [wide, high] = BIN;
        let place = |layer: &Layer| {
            layer.set_bounds(rect(0.0, 0.0, wide, high));
            layer.set_anchor_point(point(0.5, 1.0));
            layer.set_position(point(corner.x + wide / 2.0, corner.y + high));
            layer.set_transform(Affine::scale(part[0], part[1]));
            layer.set_opacity(seen);
        };
        let scale = f64::from(window.scale_factor());
        let own = |piece: Piece| {
            let layer = Layer::new();
            layer.set_frame(rect(0.0, 0.0, wide, high));
            if let Some(data) = drawn(piece, look, scale, cx) {
                layer.set_contents(Contents::Image { data, tint: None });
            }
            layer
        };
        let back = own(Piece::Back);
        place(&back);
        root.add_sublayer(&back);
        for (index, flown) in self.flown.iter().enumerate().rev() {
            root.add_sublayer(&self.place(index, flown, corner, still));
        }
        let front = Layer::new();
        place(&front);
        let frost = BackdropLayer::new();
        frost.set_frame(rect(0.0, 0.0, wide, high));
        frost.set_scale(0.5);
        frost.set_filters(vec![Filter::Blur { radius: 6.0 }]);
        frost.set_mask(Some(own(Piece::Shape)));
        front.add_sublayer(&frost);
        front.add_sublayer(&own(Piece::Front));
        root.add_sublayer(&front);
        root
    }

    /// A card where it is now.
    fn place(&self, index: usize, flown: &Flown, corner: Point, still: bool) -> Layer {
        let Flown { taken, from, part, way, drop } = flown;
        let [side, down, turned] = FAN[index];
        let small = WIDE / taken.extent.width;
        let high = taken.extent.height * small;
        let middle = corner.x + BIN[0] / 2.0;
        let rest = corner.y + RIM + down + high * (0.5 - OUT);
        let (mut x, mut y) = (middle + side, rest - ABOVE * (1.0 - drop.value));
        let (mut turn, mut size, mut seen) = (turned, small, 1.0);
        let fell = match self.phase {
            // The one behind goes first.
            Phase::Falls(since) => {
                let wait = APART * (self.flown.len() - 1 - index) as f64;
                ((since - wait) / FALLS).clamp(0.0, 1.0)
            }
            Phase::Leaves => 1.0,
            _ => 0.0,
        };
        if fell > 0.0 {
            // It is in free fall, and gone before it would be on the floor.
            let far = fell * fell;
            let floor = corner.y + FLOOR - high * 0.45;
            size *= 1.0 - 0.12 * far;
            (x, y) = (x + (middle - x) * far, y + (floor - y) * far);
            turn *= 1.0 - far;
            seen = 1.0 - ramp(fell, 0.6, 1.0);
        }
        if still {
            seen *= self.shown;
        }
        let way = way.value;
        let mix = |from: f64, to: f64| from + (to - from) * way;
        let layer = &taken.picture;
        layer.set_position(point(mix(from.x, x), mix(from.y, y)));
        let size = mix(*part, size);
        layer.set_transform(Affine::rotation((turn * way).to_radians()).after(Affine::scale(size, size)));
        layer.set_opacity(seen);
        if let Some(mark) = &taken.mark {
            mark.set_opacity(1.0 - ramp(way, 0.0, 0.7));
        }
        layer.clone()
    }
}

impl Render for Bin {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let still = cx.reduce_motion();
        if self.advance(cx.background_executor().now(), still, cx) {
            window.request_animation_frame();
        }
        let extent = window.viewport_size().map(|side| f64::from(f32::from(side)));
        let whole = WORDS + HEAD + BIN[1] + 22.0 + 2.0 * 44.0 + 10.0;
        let top = ((extent.height - whole) / 2.0).max(20.0);
        let corner = point(((extent.width - BIN[0]) / 2.0).round(), (top + WORDS + HEAD).round());
        let whole = rect(0.0, 0.0, extent.width, extent.height);
        let own = cx.entity();
        let ground = canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let layer = own.read(cx).ground(whole, still, window, cx);
                uiui::paint(&layer, bounds.origin, bounds, window);
            },
        );
        let own = cx.entity();
        let picture = canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let layer = own.read(cx).picture(whole, corner, still, window, cx);
                uiui::paint(&layer, bounds.origin, bounds, window);
            },
        );
        let leaves = matches!(self.phase, Phase::Leaves | Phase::Returns);
        let come = |from: f64, to: f64| {
            let seen = ramp(self.shown, from, to);
            (seen as f32, if still || leaves { 0.0 } else { (10.0 * (1.0 - seen)) as f32 })
        };
        let (words, below) = come(0.2, 1.0);
        let (pressed, lower) = come(0.0, 0.7);
        for button in [&self.remove, &self.cancel] {
            button.update(cx, |button, cx| button.set_opacity(pressed.into(), cx));
        }
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let left = |wide: f64| px(begin((extent.width - wide) / 2.0, wide, extent.width) as f32);
        let words = div()
            .absolute()
            .left(left(400.0))
            .w(px(400.0))
            .top(px(top as f32 + below))
            .h(px(WORDS as f32))
            .opacity(words)
            .flex()
            .flex_col()
            .items_center()
            .justify_end()
            .text_center()
            .child(heading(self.throw.title.clone(), TITLE, DynamicColor::LABEL, window))
            .child(
                div()
                    .mt(px(5.0))
                    .max_w(px(340.0))
                    .text_size(px(15.0))
                    .line_height(px(20.0))
                    .text_color(secondary)
                    .child(self.throw.message.clone()),
            );
        let buttons = div()
            .absolute()
            .left(left(BUTTON))
            .w(px(BUTTON as f32))
            .top(px((corner.y + BIN[1] + 22.0) as f32 + lower))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(self.remove.clone())
            .child(self.cancel.clone());
        div()
            .id("bin")
            .role(gpui::Role::AlertDialog)
            .aria_label(self.throw.title.clone())
            .size_full()
            .relative()
            .occlude()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(ground.absolute().inset_0())
            // The cards fly past in front of the words.
            .child(words)
            .child(picture.absolute().inset_0())
            .child(buttons)
    }
}

fn middle(at: gpui::Bounds<gpui::Pixels>) -> Point {
    let middle = at.center();
    point(f32::from(middle.x).into(), f32::from(middle.y).into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Piece {
    /// What is seen of the inside, and the shadow below.
    Back,
    /// All of the front, for what is frosted there.
    Shape,
    Front,
}

/// The colors of the bin.
struct Paint {
    /// The far end of the inside and the near one.
    inside: [&'static str; 2],
    body: [&'static str; 2],
    lip: [&'static str; 2],
    shade: [&'static str; 2],
    sheen: &'static str,
    foot: &'static str,
    floor: &'static str,
}

const DARK: Paint = Paint {
    inside: ["#4a4d54", "#7d818a"],
    body: ["#c3c8d2", "0.3"],
    lip: ["#d6dbe4", "0.55"],
    shade: ["#000", "0.2"],
    sheen: "0.1",
    foot: "0.16",
    floor: "0.42",
};
const LIGHT: Paint = Paint {
    inside: ["#c4c9d2", "#e9ebf0"],
    body: ["#fcfcfe", "0.74"],
    lip: ["#e6e9ef", "0.95"],
    shade: ["#969eae", "0.3"],
    sheen: "0.75",
    foot: "0.08",
    floor: "0.16",
};

fn svg(piece: Piece, look: Appearance) -> String {
    let Paint { inside, body, lip, shade, sheen, foot, floor } = if look == Appearance::Dark { DARK } else { LIGHT };
    let [wide, high] = BIN;
    let shapes = match piece {
        Piece::Shape => format!("<path d=\"{FRONT}\"/>"),
        Piece::Back => format!(
            "<defs><linearGradient id=\"i\" x2=\"0\" y2=\"1\"><stop stop-color=\"{}\"/><stop offset=\"1\" stop-color=\"{}\"/>\
             </linearGradient><radialGradient id=\"f\"><stop stop-opacity=\"{floor}\"/><stop offset=\"1\" stop-opacity=\"0\"/>\
             </radialGradient></defs><ellipse cx=\"88\" cy=\"186\" rx=\"76\" ry=\"9\" fill=\"url(#f)\"/>\
             <ellipse cx=\"88\" cy=\"22\" rx=\"82\" ry=\"13\" fill=\"url(#i)\"/>\
             <path d=\"{BACK_RIM}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{}\" stroke-width=\"2.5\"/>",
            inside[0], inside[1], lip[0], lip[1],
        ),
        Piece::Front => {
            let stop = |at: f64, color: &str, seen: &str| {
                format!("<stop offset=\"{at}\" stop-color=\"{color}\" stop-opacity=\"{seen}\"/>")
            };
            let round: String = [
                stop(0.0, shade[0], shade[1]),
                stop(0.16, shade[0], "0"),
                stop(0.26, "#fff", "0"),
                stop(0.4, "#fff", sheen),
                stop(0.58, "#fff", "0"),
                stop(0.8, shade[0], "0"),
                stop(1.0, shade[0], shade[1]),
            ]
            .concat();
            format!(
                "<defs><linearGradient id=\"r\">{round}</linearGradient><linearGradient id=\"b\" x2=\"0\" y2=\"1\">\
                 <stop offset=\"0.7\" stop-opacity=\"0\"/><stop offset=\"1\" stop-opacity=\"{foot}\"/></linearGradient>\
                 <clipPath id=\"c\"><path d=\"{FRONT}\"/></clipPath>\
                 <filter id=\"s\" x=\"-10%\" y=\"-50%\" width=\"120%\" height=\"200%\"><feGaussianBlur stdDeviation=\"2.5\"/>\
                 </filter></defs><path d=\"{FRONT}\" fill=\"{}\" fill-opacity=\"{}\"/><path d=\"{FRONT}\" fill=\"url(#r)\"/>\
                 <path d=\"{FRONT}\" fill=\"url(#b)\"/><g clip-path=\"url(#c)\"><path d=\"{FRONT_RIM}\" \
                 transform=\"translate(0 4)\" fill=\"none\" stroke=\"#000\" stroke-opacity=\"0.18\" stroke-width=\"4\" \
                 filter=\"url(#s)\"/></g><path d=\"{FRONT_RIM}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{}\" \
                 stroke-width=\"2.5\" stroke-linecap=\"round\"/><path d=\"{FRONT_RIM}\" transform=\"translate(0 -0.6)\" \
                 fill=\"none\" stroke=\"#fff\" stroke-opacity=\"0.6\" stroke-width=\"0.75\" stroke-linecap=\"round\"/>",
                body[0], body[1], lip[0], lip[1],
            )
        }
    };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{wide}\" height=\"{high}\" viewBox=\"0 0 {wide} {high}\">\
         {shapes}</svg>"
    )
}

type Drawn = HashMap<(Piece, bool, u32), Option<Rc<ImageData>>>;

thread_local! {
    /// A few small pictures, for as long as the window has the same scale.
    static DRAWN: RefCell<Drawn> = RefCell::default();
}

fn drawn(piece: Piece, look: Appearance, scale: f64, cx: &App) -> Option<Rc<ImageData>> {
    let [wide, high] = BIN.map(|side| (side * scale).round().max(1.0) as u32);
    let key = (piece, look == Appearance::Dark, wide);
    DRAWN.with_borrow_mut(|all| {
        if !all.contains_key(&key) {
            all.retain(|(.., other), _| *other == wide);
            all.insert(key, raster(svg(piece, look).as_bytes(), wide, high, &cx.svg_renderer()));
        }
        all.get(&key).cloned().flatten()
    })
}
