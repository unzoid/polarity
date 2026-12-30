//! UiUi's Slider, SliderDataModel and SliderGlassVisualElement.

use crate::Artwork;
use crate::animation::{Animated, Spring};
use crate::colors::DynamicColor;
use crate::control::{Control, Environment, Extent, Host, Moment, Phase, Touch, ValueChanged, control_view};
use crate::lens::{LensStyle, LiquidLens, RestingShadow};
use gpui::{Context, EventEmitter, StatefulInteractiveElement, Window};
use uiui_render::color::Color;
use uiui_render::geometry::{Rect, Size, point, rect, size};
use uiui_render::layer::{Contents, CornerCurve, Layer};

const THUMB: Size = size(37.0, 24.0);
const STRETCH: f64 = 12.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SliderStyle {
    #[default]
    Default,
    Thumbless,
}

struct Pan {
    last_x: f64,
    time: f64,
    target: f64,
    previous_speed: Option<f64>,
    velocity: f64,
    pending_event: bool,
    moved: bool,
}

impl Pan {
    fn drag(&mut self, touch: Touch, direction: f64, width: f64) {
        let delta = (touch.location.x - self.last_x) * direction;
        let dt = touch.time - self.time;
        if dt > 0.0 {
            // UiUi's PanGestureRecognizer weights the two latest samples 80/20.
            let speed = delta / dt;
            self.velocity = self.previous_speed.map_or(speed, |previous| 0.8 * previous + 0.2 * speed);
            self.previous_speed = Some(speed);
        }
        self.last_x = touch.location.x;
        self.time = touch.time;
        self.target += delta / width;
        self.moved = true;
    }

    fn release(&self, displayed: f64, width: f64, now: f64) -> f64 {
        // A stationary mouse sends no more samples. Discard old velocity after the
        // same pause UiUi uses for scroll gestures, so holding still stops a fling.
        if now - self.time > 0.13 {
            return self.target;
        }
        let projected = 0.099 * self.velocity;
        if projected.abs() >= 10.0 { displayed + projected / width } else { self.target }
    }
}

/// A range control. The default range is 0 to 1. User changes emit `ValueChanged<f64>`.
pub struct Slider {
    host: Host,
    value: f64,
    min: f64,
    max: f64,
    continuous: bool,
    enabled: bool,
    rtl: bool,
    /// Whether that is as it was asked for, and not as in the window.
    is_turned: bool,
    only_sideways: bool,
    takes_track: bool,
    style: SliderStyle,
    minimum_tint: Option<DynamicColor>,
    maximum_tint: Option<DynamicColor>,
    thumb_tint: Option<DynamicColor>,
    images: [Option<Artwork>; 2],
    thumb_image: Option<Artwork>,
    layer: Layer,
    clip: Layer,
    track: Layer,
    bar: Layer,
    icons: [Layer; 2],
    thumb: Layer,
    lens: LiquidLens,
    pan: Option<Pan>,
    position: Animated,
    spring: Spring,
    scale: Animated,
    advanced_at: Option<f64>,
    nominal: Rect,
    last_layout: Option<(
        Size,
        Environment,
        SliderStyle,
        bool,
        Option<DynamicColor>,
        Option<DynamicColor>,
        Option<DynamicColor>,
        bool,
    )>,
    last_present: Option<(Rect, u64, u64, bool, SliderStyle, bool)>,
}

control_view!(Slider);
#[cfg(test)]
mod tests;
impl EventEmitter<ValueChanged<f64>> for Slider {}

impl Slider {
    pub fn new(value: f64, _: &mut Context<Self>) -> Self {
        let [layer, clip, track, bar, thumb] = std::array::from_fn(|_| Layer::new());
        clip.set_masks_to_bounds(true);
        clip.set_corner_curve(CornerCurve::Continuous);
        bar.set_corner_curve(CornerCurve::Continuous);
        clip.add_sublayer(&track);
        clip.add_sublayer(&bar);
        layer.add_sublayer(&clip);
        let icons = std::array::from_fn(|_| {
            let icon = Layer::new();
            layer.add_sublayer(&icon);
            icon
        });
        let mut lens = LiquidLens::new(LensStyle::Small);
        lens.warps_below = false;
        layer.add_sublayer(lens.layer());
        lens.layer().add_sublayer(&thumb);
        let value = if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) };
        Self {
            host: Host::default(),
            value,
            min: 0.0,
            max: 1.0,
            continuous: true,
            enabled: true,
            rtl: false,
            is_turned: false,
            only_sideways: false,
            takes_track: false,
            style: SliderStyle::Default,
            minimum_tint: None,
            maximum_tint: None,
            thumb_tint: None,
            images: [None, None],
            thumb_image: None,
            layer,
            clip,
            track,
            bar,
            icons,
            thumb,
            lens,
            pan: None,
            position: Animated::at(value),
            spring: Spring::from_response(0.4, 0.8),
            scale: Animated::at(1.0),
            advanced_at: None,
            nominal: Rect::default(),
            last_layout: None,
            last_present: None,
        }
    }

    /// Leaves the keys up and down to what is around it, for a slider among other rows.
    pub fn only_sideways(mut self) -> Self {
        self.only_sideways = true;
        self
    }

    /// A press beside the knob brings it there, for a slider one sets by the eye.
    pub fn takes_track(mut self) -> Self {
        self.takes_track = true;
        self
    }

    /// Around the knob, for a finger.
    fn thumb_area(&self) -> Rect {
        let lens = self.lens.rect();
        let w = lens.size.width.max(48.0);
        let h = lens.size.height.max(48.0);
        rect(lens.center().x - w / 2.0, lens.center().y - h / 2.0, w, h)
    }

    pub fn value(&self) -> f64 {
        self.value
    }
    pub fn minimum_value(&self) -> f64 {
        self.min
    }
    pub fn maximum_value(&self) -> f64 {
        self.max
    }
    pub fn is_tracking(&self) -> bool {
        self.pan.is_some()
    }
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    pub fn is_continuous(&self) -> bool {
        self.continuous
    }
    pub fn style(&self) -> SliderStyle {
        self.style
    }

    fn normalized(&self) -> f64 {
        if self.max > self.min { (self.value - self.min) / (self.max - self.min) } else { 0.0 }
    }

    pub fn set_value(&mut self, value: f64, animated: bool, cx: &mut Context<Self>) {
        self.value = value.max(self.min).min(self.max);
        let target = self.normalized();
        if animated {
            self.spring = Spring::from_response(0.4, 0.8);
            self.position.target = target;
        } else {
            self.position.set(target);
        }
        if let Some(pan) = &mut self.pan {
            pan.target = target;
            pan.pending_event = false;
        }
        cx.notify();
    }

    pub fn set_minimum_value(&mut self, min: f64, cx: &mut Context<Self>) {
        if !min.is_finite() || min == self.min {
            return;
        }
        self.min = min;
        self.max = self.max.max(min);
        self.set_value(self.value, false, cx);
    }

    pub fn set_maximum_value(&mut self, max: f64, cx: &mut Context<Self>) {
        if !max.is_finite() || max == self.max {
            return;
        }
        self.max = max;
        self.min = self.min.min(max);
        self.set_value(self.value, false, cx);
    }

    pub fn set_continuous(&mut self, continuous: bool) {
        self.continuous = continuous;
    }

    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        if !enabled && self.pan.take().is_some() {
            self.position.set(self.normalized());
            self.scale.set(1.0);
            self.lens.jump(false);
        }
        cx.notify();
    }

    pub fn set_right_to_left(&mut self, rtl: bool, cx: &mut Context<Self>) {
        (self.rtl, self.is_turned) = (rtl, true);
        cx.notify();
    }

    pub fn set_style(&mut self, style: SliderStyle, cx: &mut Context<Self>) {
        if self.style == style {
            return;
        }
        self.style = style;
        let bare = style == SliderStyle::Thumbless;
        self.scale.set(if bare && self.is_tracking() { 2.4 } else { 1.0 });
        self.lens.jump(!bare && self.is_tracking());
        self.lens.layer().set_hidden(bare);
        cx.notify();
    }

    pub fn set_minimum_track_tint(&mut self, tint: Option<DynamicColor>, cx: &mut Context<Self>) {
        self.minimum_tint = tint;
        cx.notify();
    }

    pub fn set_maximum_track_tint(&mut self, tint: Option<DynamicColor>, cx: &mut Context<Self>) {
        self.maximum_tint = tint;
        cx.notify();
    }

    pub fn set_thumb_tint(&mut self, tint: Option<DynamicColor>, cx: &mut Context<Self>) {
        self.thumb_image = None;
        self.thumb_tint = tint;
        self.last_layout = None;
        self.last_present = None;
        cx.notify();
    }

    pub fn set_thumb_image(&mut self, image: Option<Artwork>, cx: &mut Context<Self>) {
        self.thumb_tint = None;
        self.thumb_image = image;
        self.last_layout = None;
        self.last_present = None;
        cx.notify();
    }

    pub fn set_value_images(&mut self, minimum: Option<Artwork>, maximum: Option<Artwork>, cx: &mut Context<Self>) {
        self.images = [minimum, maximum];
        self.last_layout = None;
        self.last_present = None;
        cx.notify();
    }

    fn input(&mut self, target: f64, cx: &mut Context<Self>) {
        let value = self.min + target.clamp(0.0, 1.0) * (self.max - self.min);
        if self.value == value {
            return;
        }
        self.value = value;
        if !self.continuous
            && let Some(pan) = &mut self.pan
        {
            pan.pending_event = true;
        } else {
            cx.emit(ValueChanged(value));
        }
    }

    fn adjust(&mut self, value: f64, cx: &mut Context<Self>) {
        let old = self.value;
        self.set_value(value, true, cx);
        if self.value != old {
            cx.emit(ValueChanged(self.value));
        }
    }

    fn insets(&self) -> [f64; 2] {
        self.images.each_ref().map(|image| image.as_ref().map_or(0.0, |i| i.size.width + 11.0))
    }

    fn present(&mut self, moving: bool) {
        let nominal = self.nominal;
        let bare = self.style == SliderStyle::Thumbless;
        let u = self.position.value;
        let t = if self.max > self.min { u.clamp(0.0, 1.0) } else { 0.0 };
        let past = (u - u.clamp(0.0, 1.0)) * nominal.size.width;
        let overflow = STRETCH * (1.0 - 1.0 / (0.55 * past.abs() / STRETCH + 1.0));
        let shift = 0.77 * overflow.copysign(past) * if self.rtl { -1.0 } else { 1.0 };
        let w = nominal.size.width + 0.73 * overflow;
        let h = nominal.size.height * self.scale.value;
        let squished = (h * 0.92).min(h - 4.0).max(0.0);
        let h = h + (squished - h) * overflow / STRETCH;
        let x = nominal.center().x - w / 2.0 + shift;
        let y = nominal.center().y - h / 2.0;
        self.clip.set_frame(rect(x, y, w, h));
        self.track.set_frame(rect(0.0, 0.0, w, h));
        let resting = self.thumb_image.as_ref().map_or(THUMB, |image| image.size);
        // Fade out the thumb inset in the first and last 2% of travel.
        let inset = if bare { 0.0 } else { resting.width * (t.min(1.0 - t) / 0.02).min(1.0) };
        let fill = (inset * 0.5 + t * (w - inset)).clamp(0.0, w);
        self.bar.set_frame(rect(if self.rtl { w - fill } else { 0.0 }, 0.0, fill, h));
        for layer in [&self.clip, &self.bar] {
            layer.set_corner_radius(w.min(h) / 2.0);
        }

        for (index, image) in self.images.iter().enumerate() {
            if let Some(image) = image {
                let left = (index == 0) != self.rtl;
                let origin = if left { x - 11.0 - image.size.width } else { x + w + 11.0 };
                self.icons[index].set_frame(rect(
                    origin,
                    nominal.center().y - image.size.height / 2.0,
                    image.size.width,
                    image.size.height,
                ));
            }
        }
        if !bare {
            let visual = if self.rtl { 1.0 - t } else { t };
            let snap = |p: f64| if moving || self.is_tracking() { p } else { p.round() };
            let center = point(
                snap(x + (w - resting.width) * visual) + resting.width / 2.0,
                snap(nominal.center().y - resting.height / 2.0) + resting.height / 2.0,
            );
            let lifted =
                if self.thumb_image.is_some() { resting } else { size(resting.width * 1.55, resting.height * 1.55) };
            self.lens.set_geometry(center, resting, lifted);
            self.thumb.set_frame(Rect::from_size(resting));
        }
    }
}

impl Control for Slider {
    fn key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let step = (self.max - self.min) / 100.0;
        let horizontal = if self.rtl { -step } else { step };
        let value = match event.keystroke.key.as_str() {
            "left" => self.value - horizontal,
            "right" => self.value + horizontal,
            "up" | "down" if self.only_sideways => return false,
            "up" => self.value + step,
            "down" => self.value - step,
            "home" => self.min,
            "end" => self.max,
            _ => return false,
        };
        self.adjust(value, cx);
        true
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
    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn semantics(&self, view: gpui::Stateful<gpui::Div>, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        use gpui::AccessibleAction::{Decrement, Increment, SetValue};
        let step = (self.max - self.min) / 100.0;
        let mut view = view
            .role(gpui::Role::Slider)
            .aria_numeric_value(self.value)
            .aria_min_numeric_value(self.min)
            .aria_max_numeric_value(self.max)
            .aria_numeric_value_step(step)
            .aria_disabled(!self.enabled)
            .aria_orientation(gpui::Orientation::Horizontal);
        if self.enabled && step > 0.0 {
            for action in [Increment, Decrement, SetValue] {
                let slider = cx.entity();
                view = view.on_a11y_action(action, move |data, _, cx| {
                    slider.update(cx, |slider, cx| {
                        if !slider.enabled {
                            return;
                        }
                        let old = slider.value;
                        let value = match (action, data) {
                            (Increment, _) => old + step,
                            (Decrement, _) => old - step,
                            (SetValue, Some(gpui::accesskit::ActionData::NumericValue(value))) => *value,
                            _ => return,
                        };
                        slider.adjust(value, cx);
                    });
                });
            }
        }
        view
    }

    fn extent(&mut self, _: &Environment, _: &Window) -> Extent {
        let height = self.images.iter().flatten().fold(34.0_f64, |h, image| h.max(image.size.height));
        Extent::Stretching(size(THUMB.width + self.insets().iter().sum::<f64>(), height))
    }

    fn layout(&mut self, size: Size, env: &Environment, _: &Window) {
        if !self.is_turned {
            self.rtl = env.right_to_left;
        }
        let key =
            (size, *env, self.style, self.enabled, self.minimum_tint, self.maximum_tint, self.thumb_tint, self.rtl);
        if self.last_layout == Some(key) {
            return;
        }
        self.last_layout = Some(key);
        self.last_present = None;
        self.layer.set_frame(Rect::from_size(size));
        self.layer.set_opacity(if self.enabled { 1.0 } else { 0.5 });
        let [min, max] = self.insets();
        let h = if self.style == SliderStyle::Thumbless { 7.0 } else { 6.0 };
        self.nominal =
            rect(if self.rtl { max } else { min }, (size.height - h) / 2.0, (size.width - min - max).max(0.0), h);
        let tint = self.minimum_tint.unwrap_or(env.tint);
        self.track
            .set_background(self.maximum_tint.unwrap_or(DynamicColor::LABEL.with_alpha(0.1)).resolve(env.appearance));
        self.bar.set_background(tint.resolve(env.appearance));
        self.lens.set_environment(*env);
        self.lens.tint = self.thumb_tint.unwrap_or(tint).resolve(env.appearance);
        self.lens.fill = Some(if self.thumb_image.is_some() {
            Color::CLEAR
        } else {
            self.thumb_tint.unwrap_or(DynamicColor::WHITE).resolve(env.appearance)
        });
        self.lens.shadow = self.thumb_image.is_none().then_some(RestingShadow {
            color: Color::BLACK,
            opacity: 0.14,
            radius: 5.0,
            offset: point(0.0, 1.0),
        });
        for (layer, image) in self.icons.iter().zip(&self.images).chain([(&self.thumb, &self.thumb_image)]) {
            layer.set_contents(image.as_ref().map_or(Contents::None, |i| i.contents(env)));
            layer.set_hidden(image.is_none());
        }
    }

    fn advance(&mut self, moment: Moment) -> bool {
        let dt = self.advanced_at.map_or(0.0, |last| (moment.time - last).max(0.0));
        self.position.advance(self.spring, dt);
        self.scale.advance(Spring::from_response(0.8, 0.9), dt);
        let moving = self.position.settle(1e-5, 1e-4) | self.scale.settle(1e-5, 1e-4);
        self.advanced_at = moving.then_some(moment.time);
        let present_key = (
            self.nominal,
            self.position.value.to_bits(),
            self.scale.value.to_bits(),
            self.rtl,
            self.style,
            moving || self.is_tracking(),
        );
        if self.last_present != Some(present_key) {
            self.last_present = Some(present_key);
            self.present(moving);
        }
        let lens = self.style != SliderStyle::Thumbless && self.lens.advance(moment);
        moving || lens
    }

    fn touch_area(&self, size: Size) -> Rect {
        let bounds = Rect::from_size(size);
        if self.style == SliderStyle::Thumbless || self.takes_track {
            return bounds;
        }
        self.thumb_area().intersection(bounds)
    }

    fn touch(&mut self, touch: Touch, cx: &mut Context<Self>) {
        if !self.enabled {
            return;
        }
        let width = self.nominal.size.width;
        let x = touch.location.x;
        let bare = self.style == SliderStyle::Thumbless;
        match touch.phase {
            Phase::Began if width > 0.0 => {
                let on_track = self.takes_track && !self.thumb_area().contains(touch.location);
                let target = if bare || on_track {
                    let t = ((x - self.nominal.min_x()) / width).clamp(0.0, 1.0);
                    if self.rtl { 1.0 - t } else { t }
                } else {
                    self.position.value
                };
                self.pan = Some(Pan {
                    last_x: x,
                    time: touch.time,
                    target,
                    previous_speed: None,
                    velocity: 0.0,
                    pending_event: false,
                    moved: false,
                });
                if bare {
                    self.scale.target = 2.4;
                    self.spring = Spring::from_response(0.4, 0.8);
                    self.position.target = if self.max > self.min { target } else { 0.0 };
                    self.input(target, cx);
                } else {
                    if on_track {
                        self.spring = Spring::from_response(0.3, 1.0);
                        self.position.target = if self.max > self.min { target } else { 0.0 };
                        self.input(target, cx);
                    }
                    self.lens.set_lifted(true, touch.time);
                }
            }
            Phase::Moved if width > 0.0 => {
                let Some(pan) = &mut self.pan else { return };
                let before = pan.target;
                pan.drag(touch, if self.rtl { -1.0 } else { 1.0 }, width);
                // The hand has it at once. Only what was left of a jump to the hand still travels.
                self.position.value += pan.target - before;
                self.spring = Spring::from_response(0.12, 1.0);
                self.position.target = pan.target;
                self.input(self.position.target, cx);
            }
            Phase::Ended | Phase::Cancelled => {
                let Some(pan) = self.pan.take() else { return };
                self.scale.target = 1.0;
                self.lens.set_lifted(false, touch.time);
                let before = self.value;
                if pan.moved {
                    let (target, is_flung) = if touch.phase == Phase::Ended && width > 0.0 && self.max > self.min {
                        let released = pan.release(self.position.value, width, touch.time);
                        (released.clamp(0.0, 1.0), released != pan.target)
                    } else {
                        (self.normalized(), false)
                    };
                    if is_flung {
                        self.position.velocity = pan.velocity / width;
                    }
                    self.spring = Spring::from_response(0.4, 1.0);
                    self.position.target = target;
                    self.value = self.min + target * (self.max - self.min);
                }
                if pan.pending_event || self.value != before {
                    cx.emit(ValueChanged(self.value));
                }
            }
            _ => {}
        }
    }
}
