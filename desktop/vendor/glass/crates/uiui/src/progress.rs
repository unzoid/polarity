//! UiUi's ProgressView. The animated value and opacity start from what is on screen.

use crate::Artwork;
use crate::colors::DynamicColor;
use crate::control::{Control, Environment, Extent, Host, Moment, control_view};
use gpui::{Context, StatefulInteractiveElement, Window};
use uiui_render::color::Color;
use uiui_render::geometry::{Affine, Rect, Size, rect, size};
use uiui_render::layer::{Contents, Layer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProgressViewStyle {
    #[default]
    Default,
    Bar,
}

#[derive(Default)]
struct Strip {
    layer: Layer,
    tint: Option<DynamicColor>,
    image: Option<Artwork>,
    configured: Option<(f64, bool, bool, bool, Option<Color>)>,
}

impl Strip {
    fn configure(&mut self, env: &Environment, fallback: DynamicColor, height: f64, bar: bool, rtl: bool) {
        let color = if let Some(image) = &self.image {
            image.template.then(|| env.tint.resolve(env.appearance))
        } else {
            Some(self.tint.unwrap_or(fallback).resolve(env.appearance))
        };
        let state = (height, bar, rtl, self.image.is_some(), color);
        if self.configured == Some(state) {
            return;
        }
        self.configured = Some(state);
        self.layer.set_corner_radius(if bar || self.image.is_some() { 0.0 } else { height * 0.5 });
        let flip = bar && rtl && self.image.is_some();
        self.layer.set_transform(if flip { Affine::scale(-1.0, 1.0) } else { Affine::IDENTITY });
        if let Some(image) = &self.image {
            self.layer.set_background(Color::CLEAR);
            self.layer.set_contents(image.contents(env));
        } else {
            self.layer.set_contents(Contents::None);
            self.layer.set_background(color.unwrap_or(Color::CLEAR));
        }
    }
}

struct Transition {
    start: f64,
    duration: f64,
    from: f64,
    alpha: f64,
}

pub struct ProgressView {
    host: Host,
    layer: Layer,
    track: Strip,
    fill: Strip,
    progress: f64,
    displayed: f64,
    alpha: f64,
    animation: Option<Transition>,
    style: ProgressViewStyle,
    rtl: bool,
    /// Whether that is as it was asked for, and not as in the window.
    is_turned: bool,
    last_fill: Option<(Rect, f64)>,
}

control_view!(ProgressView);

fn opacity(value: f64) -> f64 {
    if value > 0.0 { 1.0 } else { 0.0 }
}

impl ProgressView {
    pub fn new(style: ProgressViewStyle, _: &mut Context<Self>) -> Self {
        let layer = Layer::new();
        let track = Strip::default();
        let fill = Strip::default();
        layer.add_sublayer(&track.layer);
        layer.add_sublayer(&fill.layer);
        Self {
            host: Host::default(),
            layer,
            track,
            fill,
            progress: 0.0,
            displayed: 0.0,
            alpha: 0.0,
            animation: None,
            style,
            rtl: false,
            is_turned: false,
            last_fill: None,
        }
    }

    pub fn progress(&self) -> f64 {
        self.progress
    }
    pub fn style(&self) -> ProgressViewStyle {
        self.style
    }
    pub fn is_animating(&self) -> bool {
        self.animation.is_some()
    }

    pub fn set_progress(&mut self, value: f64, animated: bool, cx: &mut Context<Self>) {
        let target = if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) };
        if target == self.progress && (animated || !self.is_animating()) {
            return;
        }
        self.progress = target;
        let mut duration = (target - self.displayed).abs();
        if target == 0.0 || self.alpha == 0.0 {
            duration = duration.max(0.2);
        }
        if animated && duration > 0.0 {
            self.animation =
                Some(Transition { start: self.host.now(cx), duration, from: self.displayed, alpha: self.alpha });
        } else {
            self.animation = None;
            self.displayed = target;
            self.alpha = opacity(target);
        }
        cx.notify();
    }

    pub fn set_style(&mut self, style: ProgressViewStyle, cx: &mut Context<Self>) {
        self.style = style;
        cx.notify();
    }

    pub fn set_right_to_left(&mut self, rtl: bool, cx: &mut Context<Self>) {
        (self.rtl, self.is_turned) = (rtl, true);
        cx.notify();
    }

    pub fn set_progress_tint(&mut self, tint: Option<DynamicColor>, cx: &mut Context<Self>) {
        self.fill.tint = tint;
        self.fill.image = None;
        self.fill.configured = None;
        cx.notify();
    }

    pub fn set_track_tint(&mut self, tint: Option<DynamicColor>, cx: &mut Context<Self>) {
        self.track.tint = tint;
        self.track.image = None;
        self.track.configured = None;
        cx.notify();
    }

    pub fn set_progress_image(&mut self, image: Option<Artwork>, cx: &mut Context<Self>) {
        self.fill.image = image;
        self.fill.tint = None;
        self.fill.configured = None;
        cx.notify();
    }

    pub fn set_track_image(&mut self, image: Option<Artwork>, cx: &mut Context<Self>) {
        self.track.image = image;
        self.track.tint = None;
        self.track.configured = None;
        cx.notify();
    }
}

impl Control for ProgressView {
    fn host(&mut self) -> &mut Host {
        &mut self.host
    }
    fn layer(&self) -> &Layer {
        &self.layer
    }
    fn is_enabled(&self) -> bool {
        false
    }

    fn semantics(&self, view: gpui::Stateful<gpui::Div>, _: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        view.role(gpui::Role::ProgressIndicator)
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(1.0)
            .aria_numeric_value(self.progress)
    }

    fn extent(&mut self, env: &Environment, _: &Window) -> Extent {
        let height = match self.style {
            ProgressViewStyle::Default => 4.0,
            ProgressViewStyle::Bar => (2.5 * env.display_scale).ceil() / env.display_scale,
        };
        Extent::Stretching(size(160.0, height))
    }

    fn layout(&mut self, size: Size, env: &Environment, _: &Window) {
        if !self.is_turned {
            self.rtl = env.right_to_left;
        }
        self.layer.set_frame(Rect::from_size(size));
        self.track.layer.set_frame(Rect::from_size(size));
        let bar = self.style == ProgressViewStyle::Bar;
        let track = if bar { DynamicColor::CLEAR } else { DynamicColor::SYSTEM_FILL };
        self.track.configure(env, track, size.height, bar, self.rtl);
        self.fill.configure(env, env.tint, size.height, bar, self.rtl);
    }

    fn advance(&mut self, moment: Moment) -> bool {
        if let Some(animation) = &self.animation {
            let time = (moment.time - animation.start).max(0.0);
            let target_alpha = opacity(self.progress);
            if time + 1e-6 >= animation.duration {
                self.displayed = self.progress;
                self.alpha = target_alpha;
                self.animation = None;
            } else {
                let t = time / animation.duration;
                self.displayed = animation.from + t * (self.progress - animation.from);
                self.alpha = animation.alpha + t * (target_alpha - animation.alpha);
            }
        }
        let size = self.layer.bounds().size;
        let minimum = if self.fill.image.is_some() { 0.0 } else { size.height * 2.0 };
        let width = (size.width * self.displayed).round().max(minimum);
        let frame = rect(if self.rtl { size.width - width } else { 0.0 }, 0.0, width, size.height);
        let state = (frame, self.alpha);
        if self.last_fill != Some(state) {
            self.last_fill = Some(state);
            self.fill.layer.set_frame(frame);
            self.fill.layer.set_opacity(self.alpha);
        }
        self.is_animating()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::bench;

    #[gpui::test]
    fn small_changes_fade_at_zero_and_retarget_without_a_jump(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, size(200.0, 20.0), |cx| ProgressView::new(ProgressViewStyle::Default, cx));
        b.update(|p, cx| {
            p.set_right_to_left(true, cx);
            p.set_progress(0.02, true, cx);
        });
        b.wait(0.1);
        assert!(b.read(|p| (p.alpha - 0.5).abs() < 1e-5));
        assert_eq!(b.read(|p| p.fill.layer.bounds().size), size(8.0, 4.0));
        assert_eq!(b.read(|p| p.fill.layer.position().x), 196.0);
        b.update(|p, cx| p.set_progress(0.0, true, cx));
        b.wait(0.1);
        assert!(b.read(|p| (p.alpha - 0.25).abs() < 1e-5));
        b.wait(0.2);
        assert_eq!(b.read(|p| p.fill.layer.opacity()), 0.0);
        assert!(!b.is_moving());
    }

    #[gpui::test]
    fn bar_rounds_to_pixels_and_handles_nonfinite_values(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, size(200.0, 20.0), |cx| ProgressView::new(ProgressViewStyle::Bar, cx));
        b.update(|p, cx| p.set_progress(f64::INFINITY, false, cx));
        b.wait(0.05);
        assert_eq!(b.read(|p| p.fill.layer.bounds().size), size(200.0, 3.0));
        b.update(|p, cx| p.set_progress(f64::NAN, false, cx));
        assert_eq!(b.read(ProgressView::progress), 0.0);
    }
}
