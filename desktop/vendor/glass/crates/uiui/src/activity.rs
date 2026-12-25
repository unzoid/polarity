//! UiUi's eight-spoke ActivityIndicatorView.

use crate::colors::DynamicColor;
use crate::control::{Control, Environment, Extent, Host, Moment, control_view};
use gpui::{Context, StatefulInteractiveElement, Task, Window};
use std::f64::consts::{FRAC_PI_4, PI};
use std::time::Duration;
use uiui_render::geometry::{Affine, Rect, Size, point, rect, size};
use uiui_render::layer::Layer;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActivityIndicatorViewStyle {
    #[default]
    Medium,
    Large,
}

const STEP: f64 = 0.8 / 16.0;
const ALPHA: [f64; 16] =
    [1.0, 0.915, 0.830, 0.745, 0.660, 0.575, 0.490, 0.405, 0.320, 0.320, 0.320, 0.320, 0.320, 0.320, 0.320, 0.320];

pub struct ActivityIndicatorView {
    host: Host,
    layer: Layer,
    spokes: [Layer; 8],
    style: ActivityIndicatorViewStyle,
    color: Option<DynamicColor>,
    hides_when_stopped: bool,
    running: bool,
    step: usize,
    next_tick: Option<f64>,
    wake: Option<Task<()>>,
    laid_out: Option<(Size, ActivityIndicatorViewStyle, f64, uiui_render::color::Color)>,
    drawn_step: Option<(usize, f32)>,
}

control_view!(ActivityIndicatorView);

impl ActivityIndicatorView {
    pub fn new(style: ActivityIndicatorViewStyle, _: &mut Context<Self>) -> Self {
        let layer = Layer::new();
        let spokes = std::array::from_fn(|_| {
            let spoke = Layer::new();
            layer.add_sublayer(&spoke);
            spoke
        });
        Self {
            host: Host::default(),
            layer,
            spokes,
            style,
            color: None,
            hides_when_stopped: true,
            running: false,
            step: 0,
            next_tick: None,
            wake: None,
            laid_out: None,
            drawn_step: None,
        }
    }

    pub fn is_animating(&self) -> bool {
        self.running
    }
    pub fn hides_when_stopped(&self) -> bool {
        self.hides_when_stopped
    }
    pub fn color(&self) -> DynamicColor {
        self.color.unwrap_or(DynamicColor::SECONDARY_LABEL)
    }
    pub fn style(&self) -> ActivityIndicatorViewStyle {
        self.style
    }

    pub fn set_style(&mut self, style: ActivityIndicatorViewStyle, cx: &mut Context<Self>) {
        self.style = style;
        cx.notify();
    }

    pub fn set_color(&mut self, color: Option<DynamicColor>, cx: &mut Context<Self>) {
        self.color = color;
        cx.notify();
    }

    pub fn set_hides_when_stopped(&mut self, hides: bool, cx: &mut Context<Self>) {
        self.hides_when_stopped = hides;
        cx.notify();
    }

    pub fn start_animating(&mut self, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        self.running = true;
        cx.notify();
    }

    pub fn stop_animating(&mut self, cx: &mut Context<Self>) {
        self.running = false;
        self.wake = None;
        self.next_tick = None;
        cx.notify();
    }

    fn side(&self) -> f64 {
        match self.style {
            ActivityIndicatorViewStyle::Medium => 20.0,
            ActivityIndicatorViewStyle::Large => 37.0,
        }
    }
}

impl Control for ActivityIndicatorView {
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
        if self.running { view.role(gpui::Role::ProgressIndicator) } else { view }
    }

    fn extent(&mut self, _: &Environment, _: &Window) -> Extent {
        Extent::Fixed(size(self.side(), self.side()))
    }

    // One wake per visible step. Re-arm only on render so detached views stop scheduling work.
    fn prepare(&mut self, cx: &mut Context<Self>) {
        if !self.running {
            return;
        }
        let now = self.host.now(cx);
        let next = *self.next_tick.get_or_insert(now);
        if now + 1e-9 < next && self.wake.is_some() {
            return;
        }
        let steps = if now + 1e-9 >= next { ((now - next) / STEP + 1e-9).floor() as usize + 1 } else { 0 };
        self.step = (self.step + steps) % ALPHA.len();
        let deadline = next + steps as f64 * STEP;
        self.next_tick = Some(deadline);
        let timer = cx.background_executor().timer(Duration::from_secs_f64((deadline - now).max(0.0)));
        self.wake = Some(cx.spawn(async move |entity, cx| {
            timer.await;
            entity
                .update(cx, |indicator, cx| {
                    indicator.wake = None;
                    cx.notify();
                })
                .ok();
        }));
    }

    fn layout(&mut self, bounds: Size, env: &Environment, _: &Window) {
        let color = self.color().resolve(env.appearance);
        let geom = (bounds, self.style, env.display_scale, color);
        let geom_changed = self.laid_out != Some(geom);
        if geom_changed {
            self.laid_out = Some(geom);
            self.layer.set_frame(Rect::from_size(bounds));
            let (radius, length, thickness) = match self.style {
                ActivityIndicatorViewStyle::Medium => (10.0, env.to_pixel(6.5), 2.5),
                ActivityIndicatorViewStyle::Large => (17.5, 12.0, 5.0),
            };
            let center = point(
                ((bounds.width - self.side()) * 0.5).floor() + radius,
                ((bounds.height - self.side()) * 0.5).floor() + radius,
            );
            let distance = radius - length * 0.5;
            let solid = color.with_alpha(1.0);
            for (index, spoke) in self.spokes.iter().enumerate() {
                let angle = PI + index as f64 * FRAC_PI_4;
                spoke.set_bounds(rect(0.0, 0.0, length, thickness));
                spoke.set_position(center + point(distance * angle.cos(), distance * angle.sin()));
                spoke.set_corner_radius(thickness * 0.5);
                spoke.set_transform(Affine::rotation(angle));
                spoke.set_background(solid);
            }
        }
        self.layer.set_hidden(!self.running && self.hides_when_stopped);
        let step_state = (self.step, color.alpha);
        if geom_changed || self.drawn_step != Some(step_state) {
            self.drawn_step = Some(step_state);
            for (index, spoke) in self.spokes.iter().enumerate() {
                let phase = (self.step + 16 - 2 * index) % 16;
                spoke.set_opacity(f64::from(color.alpha) * 0.85 * ALPHA[phase]);
            }
        }
    }

    fn advance(&mut self, _: Moment) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::bench;

    #[gpui::test]
    fn spinner_ticks_twenty_times_a_second_and_can_freeze(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, size(37.0, 37.0), |cx| ActivityIndicatorView::new(ActivityIndicatorViewStyle::Large, cx));
        assert!(b.read(|a| a.layer.hidden()));
        b.update(|a, cx| {
            a.set_hides_when_stopped(false, cx);
            a.start_animating(cx);
        });
        b.wait(0.025);
        assert_eq!(b.read(|a| a.step), 1);
        b.wait(0.25);
        assert_eq!(b.read(|a| a.step), 6);
        b.wait(0.8);
        assert_eq!(b.read(|a| a.step), 6);
        b.update(|a, cx| a.stop_animating(cx));
        b.wait(0.3);
        assert!(b.read(|a| !a.layer.hidden() && a.step == 6));
        assert!(!b.is_moving());
        b.update(|a, cx| a.set_hides_when_stopped(true, cx));
        b.wait(0.025);
        assert!(b.read(|a| a.layer.hidden()));
    }
}
