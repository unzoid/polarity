//! A switch that turns one thing on or off, from UiUi's Switch and SwitchModernVisualElement.

use crate::animation::{Animated, Spring};
use crate::colors::DynamicColor;
use crate::control::{Control, Environment, Extent, Host, Moment, Phase, Touch, ValueChanged, control_view};
use crate::lens::{LensStyle, LiquidLens};
use gpui::{Context, EventEmitter, Window};
use uiui_render::color::Color;
use uiui_render::geometry::{Size, point, rect, size};
use uiui_render::layer::{Contents, CornerCurve, Layer};

const SIZE: Size = size(63.0, 28.0);
const KNOB: Size = size(37.0, 24.0);
const PRESSED_KNOB: Size = size(58.0, 115.0 / 3.0);
/// Where the middle of the knob rests while the switch is off and on.
const ENDS: [f64; 2] = [20.5, 42.5];
/// The strip of colour that slides through the track: solid up to the first place, gone from the
/// second on.
const STRIP: Size = size(630.0, 31.0);
const STRIP_FADE: [f64; 2] = [62.8, 566.8];
/// How far a finger moves to change the switch without letting go.
const DRAG: f64 = 25.0;

#[derive(Clone, Copy, Debug)]
struct Press {
    started_at: f64,
    started_on: bool,
    /// From where the next change is measured.
    changed_at: f64,
    /// Whether letting go changes the switch.
    toggles: bool,
    moved: f64,
}

/// A slide of the coloured strip, which ends at a fixed time.
#[derive(Clone, Copy, Debug)]
struct Slide {
    spring: Spring,
    left: f64,
}

/// `cx.new(|cx| Switch::new(true, cx))` makes one. It emits [`ValueChanged<bool>`] when somebody
/// changes it.
pub struct Switch {
    host: Host,
    on: bool,
    enabled: bool,
    on_tint: DynamicColor,
    layer: Layer,
    /// The visible part of `layer`, in the middle of the place the switch was given.
    body: Layer,
    track: Layer,
    strip_clip: Layer,
    strip: Layer,
    lens: LiquidLens,
    knob: Animated,
    strip_position: Animated,
    slide: Option<Slide>,
    press: Option<Press>,
    /// What was last told to those who listen.
    sent: bool,
    /// The change that waits for the next frame, and whether it is animated.
    pending: Option<bool>,
    advanced_at: Option<f64>,
    environment: Option<Environment>,
    last_shown: Option<(bool, Color, Color, bool, bool, u64)>,
}

control_view!(Switch);
impl EventEmitter<ValueChanged<bool>> for Switch {}

impl Switch {
    pub fn new(on: bool, _: &mut Context<Self>) -> Self {
        let [layer, body, track, strip_clip, strip] = std::array::from_fn(|_| Layer::new());
        layer.add_sublayer(&body);
        body.add_sublayer(&track);
        body.add_sublayer(&strip_clip);
        for layer in [&track, &strip_clip] {
            layer.set_frame(rect(0.0, 0.0, SIZE.width, SIZE.height));
            layer.set_corner_radius(SIZE.height / 2.0);
            layer.set_corner_curve(CornerCurve::Continuous);
        }
        strip_clip.add_sublayer(&strip);
        let lens = LiquidLens::new(LensStyle::Small);
        body.add_sublayer(lens.layer());
        Self {
            host: Host::default(),
            on,
            enabled: true,
            on_tint: DynamicColor::GREEN,
            layer,
            body,
            track,
            strip_clip,
            strip,
            lens,
            knob: Animated::default(),
            strip_position: Animated::default(),
            slide: None,
            press: None,
            sent: on,
            pending: Some(false),
            advanced_at: None,
            environment: None,
            last_shown: None,
        }
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Emits nothing: who calls this knows the new value.
    pub fn set_on(&mut self, on: bool, animated: bool, cx: &mut Context<Self>) {
        self.sent = on;
        if self.on != on {
            self.on = on;
            self.change(animated);
            cx.notify();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        if !enabled && let Some(press) = self.press.take() {
            self.on = press.started_on;
            self.change(true);
        }
        cx.notify();
    }

    /// The colour of the track while the switch is on. It is green at first.
    pub fn set_on_tint(&mut self, tint: impl Into<DynamicColor>, cx: &mut Context<Self>) {
        self.on_tint = tint.into();
        cx.notify();
    }

    fn change(&mut self, animated: bool) {
        // A jump that was not drawn yet stays a jump.
        self.pending = Some(animated && self.pending != Some(false));
    }

    fn knob_target(&self, environment: &Environment) -> f64 {
        let at = |on: bool| ENDS[usize::from(on)];
        let (position, width) = match self.press {
            Some(press) => {
                let wanted = at(press.started_on) + press.moved;
                let kept = wanted.clamp(ENDS[0], ENDS[1]);
                (kept + rubber_band(wanted - kept), PRESSED_KNOB.width)
            }
            None => (at(self.on), KNOB.width),
        };
        environment.to_pixel(position - width / 2.0) + width / 2.0
    }

    /// Starts the way to the state of now.
    fn retarget(&mut self, animated: bool, environment: &Environment, now: f64) {
        self.knob.target = self.knob_target(environment);
        let strip = if self.on { STRIP.width / 2.0 } else { SIZE.width - STRIP.width / 2.0 };
        if !animated {
            self.knob.set(self.knob.target);
            self.strip_position.set(strip);
            self.slide = None;
            self.lens.jump(self.press.is_some());
            return;
        }
        let spring = Spring::from_response(if self.on { 0.68 } else { 0.4 }, 1.0);
        self.strip_position = Animated { velocity: 0.0, target: strip, ..self.strip_position };
        self.slide = Some(Slide { spring, left: spring.settling_duration() });
        self.lens.set_lifted(self.press.is_some(), now);
    }

    fn show(&mut self) {
        let Some(environment) = self.environment else { return };
        let on = self.on_tint.resolve(environment.appearance);
        let off = DynamicColor::TERTIARY_LABEL.resolve(environment.appearance);
        let slides = self.slide.is_some();
        let strip_bits = if slides { self.strip_position.value.to_bits() } else { 0 };
        let key = (self.enabled, on, off, self.on, slides, strip_bits);
        if self.last_shown == Some(key) {
            return;
        }
        self.last_shown = Some(key);
        self.body.set_opacity(if self.enabled { 1.0 } else { 0.5 });
        self.track.set_background(off);
        self.strip_clip.set_background(if self.on && !slides { on } else { Color::CLEAR });
        self.strip_clip.set_masks_to_bounds(slides);
        self.strip.set_hidden(!slides);
        let is_mirrored = environment.right_to_left;
        let middle = if is_mirrored { SIZE.width - self.strip_position.value } else { self.strip_position.value };
        self.strip.set_frame(rect(middle - STRIP.width / 2.0, 0.0, STRIP.width, STRIP.height));
        self.strip.set_contents(if slides {
            let [start, end] =
                STRIP_FADE.map(|x| x / STRIP.width).map(|x| point(if is_mirrored { 1.0 - x } else { x }, 0.0));
            Contents::Gradient { colors: [on, on.with_alpha(0.0)], start, end }
        } else {
            Contents::None
        });
        self.lens.tint = if self.on { on } else { off };
    }
}

/// How far the knob gives in to a pull past its end: at most 12 points.
fn rubber_band(past: f64) -> f64 {
    let most = 12f64.copysign(past);
    most * (1.0 - 1.0 / (past / most * 0.55 + 1.0))
}

impl Control for Switch {
    fn key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if !matches!(event.keystroke.key.as_str(), "space" | "enter") {
            return false;
        }
        if !event.is_held {
            self.set_on(!self.on, true, cx);
            cx.emit(ValueChanged(self.on));
        }
        true
    }
    fn semantics(&self, view: gpui::Stateful<gpui::Div>, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        use gpui::prelude::*;
        let entity = cx.entity();
        let view = view.role(gpui::Role::Switch).aria_toggled(self.on.into()).aria_disabled(!self.enabled);
        if !self.enabled {
            return view;
        }
        view.on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
            entity.update(cx, |switch, cx| {
                if switch.enabled {
                    switch.set_on(!switch.on, true, cx);
                    cx.emit(ValueChanged(switch.on));
                }
            });
        })
    }

    fn host(&mut self) -> &mut Host {
        &mut self.host
    }

    fn layer(&self) -> &Layer {
        &self.layer
    }

    fn overlay(&self) -> Option<Layer> {
        self.lens.overlay()
    }

    fn extent(&mut self, _: &Environment, _: &Window) -> Extent {
        Extent::Fixed(SIZE)
    }

    fn layout(&mut self, size: Size, environment: &Environment, _: &Window) {
        self.layer.set_frame(rect(0.0, 0.0, size.width, size.height));
        let (x, y) = ((size.width - SIZE.width) / 2.0, (size.height - SIZE.height) / 2.0);
        self.body.set_frame(rect(environment.to_pixel(x), environment.to_pixel(y), SIZE.width, SIZE.height));
        self.environment = Some(*environment);
        self.lens.set_environment(*environment);
        self.lens.fill = Some(Color::WHITE);
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn advance(&mut self, moment: Moment) -> bool {
        let Some(environment) = self.environment else { return false };
        let interval = self.advanced_at.map_or(0.0, |before| (moment.time - before).max(0.0));
        self.advanced_at = Some(moment.time);
        self.knob.advance(Spring::from_response(0.3, 1.0), interval);
        if let Some(slide) = &mut self.slide {
            self.strip_position.advance(slide.spring, interval.min(slide.left));
            slide.left -= interval;
            if slide.left <= 0.0 {
                self.strip_position.set(self.strip_position.target);
                self.slide = None;
            }
        }
        if let Some(animated) = self.pending.take() {
            self.retarget(animated, &environment, moment.time);
        }
        let knob_moves = self.knob.settle(0.0001, 0.001);
        self.show();
        let knob = if environment.right_to_left { SIZE.width - self.knob.value } else { self.knob.value };
        self.lens.set_geometry(point(knob, SIZE.height / 2.0), KNOB, PRESSED_KNOB);
        let lens_moves = self.lens.advance(moment);
        let goes_on = knob_moves || lens_moves || self.slide.is_some();
        if !goes_on {
            self.advanced_at = None;
        }
        goes_on
    }

    fn touch(&mut self, touch: Touch, cx: &mut Context<Self>) {
        if !self.enabled {
            return;
        }
        if touch.phase == Phase::Cancelled {
            if let Some(press) = self.press.take() {
                self.on = press.started_on;
                self.change(true);
            }
            return;
        }
        // On is at the end of a row, which is the left where rows begin at the right.
        let is_mirrored = self.environment.is_some_and(|environment| environment.right_to_left);
        let x = if is_mirrored { -touch.location.x } else { touch.location.x };
        if touch.phase == Phase::Began {
            self.press = Some(Press { started_at: x, started_on: self.on, changed_at: 0.0, toggles: true, moved: 0.0 });
            return self.change(true);
        }
        let Some(press) = &mut self.press else { return };
        press.moved = x - press.started_at;
        let since = press.moved - press.changed_at;
        let changes = if self.on { since < -DRAG } else { since > DRAG };
        if changes {
            press.changed_at = press.moved;
            press.toggles = false;
        }
        let ends = touch.phase != Phase::Moved;
        if changes || (ends && press.toggles) {
            self.on = !self.on;
            self.change(true);
        } else if let Some(environment) = self.environment {
            self.knob.target = self.knob_target(&environment);
        }
        if ends {
            self.press = None;
            self.change(true);
            if self.sent != self.on {
                self.sent = self.on;
                cx.emit(ValueChanged(self.on));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::bench;

    #[gpui::test]
    fn escape_cancels_then_space_toggles(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, SIZE, |cx| Switch::new(false, cx));
        let events = b.told::<ValueChanged<bool>>();
        b.press(20.0, 14.0);
        b.keys("escape");
        b.release(20.0, 14.0);
        assert!(events.borrow().is_empty());
        b.keys("space");
        assert_eq!(&*events.borrow(), &[ValueChanged(true)]);
    }

    #[gpui::test]
    fn a_click_can_finish_before_the_next_frame(cx: &mut gpui::TestAppContext) {
        let mut bench = bench(cx, SIZE, |cx| Switch::new(false, cx));
        bench.press(20.0, 14.0);
        bench.release_now(20.0, 14.0);
        bench.wait(2.0);
        assert!(bench.read(|s| s.on && s.press.is_none()));
        assert!(!bench.is_moving());
    }

    #[gpui::test]
    fn a_click_turns_it_on_and_tells_once(cx: &mut gpui::TestAppContext) {
        let mut bench = bench(cx, SIZE, |cx| Switch::new(false, cx));
        let told = bench.told::<ValueChanged<bool>>();
        bench.press(20.0, 14.0);
        bench.wait(0.05);
        assert!(!bench.read(|switch| switch.is_on()), "it changes when the button is let go");
        bench.release(20.0, 14.0);
        bench.wait(2.0);
        assert!(bench.read(|switch| switch.is_on()));
        assert_eq!(told.borrow().iter().map(|told| told.0).collect::<Vec<_>>(), [true]);
        assert_eq!(bench.read(|switch| switch.knob.value), ENDS[1]);
        assert!(!bench.is_moving(), "a switch at rest costs no frames");
    }

    #[gpui::test]
    fn a_drag_changes_it_before_the_release(cx: &mut gpui::TestAppContext) {
        let mut bench = bench(cx, SIZE, |cx| Switch::new(false, cx));
        let told = bench.told::<ValueChanged<bool>>();
        bench.press(20.0, 14.0);
        bench.drag(60.0, 14.0);
        bench.wait(0.1);
        assert!(bench.read(|switch| switch.is_on()));
        assert!(told.borrow().is_empty());
        bench.drag(10.0, 14.0);
        bench.release(10.0, 14.0);
        bench.wait(2.0);
        assert!(!bench.read(|switch| switch.is_on()));
        assert!(told.borrow().is_empty(), "it is what it was before");
    }

    #[gpui::test]
    fn a_disabled_switch_ignores_clicks(cx: &mut gpui::TestAppContext) {
        let mut bench = bench(cx, SIZE, |cx| Switch::new(false, cx));
        bench.update(|switch, cx| switch.set_enabled(false, cx));
        bench.click(20.0, 14.0);
        assert!(!bench.read(|switch| switch.is_on()));
    }

    #[test]
    fn a_pull_past_the_end_gives_in_less_and_less() {
        assert_eq!(rubber_band(0.0), 0.0);
        assert!((rubber_band(12.0) - 12.0 * (1.0 - 1.0 / 1.55)).abs() < 1e-9);
        assert!(rubber_band(-1000.0) > -12.0);
    }
}
