//! The knob that lifts into a piece of glass, from UiUi's LiquidLensView.

mod flex;
mod material;

use self::flex::Flex;
pub(crate) use self::flex::soft_limit;
use self::material::{Look, Material};
use crate::animation::{Animated, Spring};
use crate::control::{Environment, Moment};
use uiui_render::color::Color;
#[cfg(test)]
use uiui_render::geometry::Affine;
use uiui_render::geometry::{Point, Rect, Size, point, rect, size};
use uiui_render::layer::{CompositingMode, CornerCurve, Layer, PortalLayer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LensStyle {
    /// The knob of a slider or a switch.
    Small,
    /// The selection of a segmented control or a bar.
    Large,
    /// Always glass, always as large as it rests, and in its place among the layers.
    Steady,
}

/// The spring a lens lifts with, for everything that moves along with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LensSpring {
    pub response: f64,
    pub damping: f64,
    pub impulse: f64,
}

impl LensSpring {
    pub fn spring(self) -> Spring {
        Spring::from_response(self.response, self.damping)
    }
}

/// The shadow of a resting lens. It is not drawn under the lens itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RestingShadow {
    pub color: Color,
    pub opacity: f64,
    pub radius: f64,
    pub offset: Point,
}

/// A lens that was lifted stays up for at least this long, so a tap shows it.
const HANG_TIME: f64 = 0.22;

pub(crate) struct LiquidLens {
    style: LensStyle,
    layer: Layer,
    material: Material,
    /// The lens again, for the overlay above the window.
    overlay: PortalLayer,
    cutout: Option<Layer>,
    flex: Flex,
    /// From the resting to the lifted size.
    expansion: Animated,
    expansion_spring: Spring,
    /// From the resting to the lifted look.
    lift: Animated,
    lift_spring: Spring,
    lifted: bool,
    lifted_at: Option<f64>,
    lowers_at: Option<f64>,
    advanced_at: Option<f64>,
    center: Point,
    resting: Size,
    enlarged: Size,
    pub fill: Option<Color>,
    pub shadow: Option<RestingShadow>,
    pub tint: Color,
    pub warps_below: bool,
    environment: Option<Environment>,
}

impl LiquidLens {
    pub fn new(style: LensStyle) -> Self {
        let layer = Layer::new();
        let material = Material::new(style);
        material.add_to(&layer);
        let overlay = PortalLayer::new();
        overlay.set_source(Some(material.layer()));
        overlay.set_matches_position(true);
        overlay.set_matches_transform(true);
        let rest = Spring::from_response(0.25, 1.0);
        let is_steady = style == LensStyle::Steady;
        let lift = Animated::at(if is_steady { 1.0 } else { 0.0 });
        Self {
            style,
            layer,
            material,
            overlay,
            cutout: None,
            flex: Flex::default(),
            expansion: lift,
            expansion_spring: rest,
            lift,
            lift_spring: rest,
            lifted: false,
            lifted_at: None,
            lowers_at: None,
            advanced_at: None,
            center: point(0.0, 0.0),
            resting: size(37.0, 24.0),
            enlarged: size(58.0, 115.0 / 3.0),
            fill: None,
            shadow: None,
            tint: Color::CLEAR,
            warps_below: true,
            environment: None,
        }
    }

    pub fn layer(&self) -> &Layer {
        &self.layer
    }

    /// What is drawn above the window while the lens is lifted.
    pub fn overlay(&self) -> Option<Layer> {
        self.is_overlaid().then(|| (*self.overlay).clone())
    }

    /// The overlay takes over at once. If both were seen, the glass above would blur what the one below shows.
    fn is_overlaid(&self) -> bool {
        self.style != LensStyle::Steady && self.lift.value > 0.0
    }

    pub fn set_content(&mut self, content: Option<&Layer>) {
        self.material.set_content(content);
    }

    /// Cuts the lens out of `container`, which has the lens's coordinates and is a picture of its
    /// own, so what lies there does not show through the glass.
    pub fn cut_out_of(&mut self, container: &Layer) {
        let cutout = Layer::new();
        cutout.set_background(Color::WHITE);
        cutout.set_compositing_mode(CompositingMode::DestinationOut);
        cutout.set_corner_curve(CornerCurve::Continuous);
        container.add_sublayer(&cutout);
        self.cutout = Some(cutout);
    }

    /// What it is cut out of comes back while it fades.
    pub fn set_opacity(&self, opacity: f64) {
        for layer in [Some(&self.layer), self.cutout.as_ref()].into_iter().flatten() {
            layer.set_opacity(opacity);
        }
    }

    pub fn set_geometry(&mut self, center: Point, resting: Size, enlarged: Size) {
        (self.center, self.resting, self.enlarged) = (center, resting, enlarged);
    }

    pub fn set_environment(&mut self, environment: Environment) {
        self.environment = Some(environment);
    }

    #[cfg(test)]
    pub fn is_lifted(&self) -> bool {
        self.lifted
    }

    /// 0 at the resting size, 1 at the lifted size, and a little more while it swings.
    pub fn expansion(&self) -> f64 {
        self.expansion.value
    }

    /// The spring the lens goes to `lifted` with.
    pub fn spring(&self, lifted: bool) -> LensSpring {
        match (self.style, lifted) {
            (LensStyle::Small, true) => LensSpring { response: 0.27, damping: 0.625, impulse: 0.032 },
            (LensStyle::Small, false) => LensSpring { response: 0.5, damping: 0.7, impulse: 0.016 },
            (LensStyle::Large | LensStyle::Steady, _) => LensSpring { response: 0.25, damping: 1.0, impulse: 0.0 },
        }
    }

    /// Lifts or lowers the lens. One that was lifted a moment ago waits before it goes down.
    pub fn set_lifted(&mut self, lifted: bool, now: f64) {
        if self.lifted == lifted {
            if lifted && self.lowers_at.take().is_some() {
                self.lifted_at = Some(now);
            }
            return;
        }
        self.lowers_at = None;
        if lifted {
            self.lifted_at = Some(now);
        } else if let Some(at) = self.lifted_at
            && now < at + HANG_TIME
        {
            self.lowers_at = Some(at + HANG_TIME);
            return;
        }
        self.retarget(lifted);
    }

    /// Without any animation.
    pub fn jump(&mut self, lifted: bool) {
        self.lifted_at = None;
        self.lowers_at = None;
        self.advanced_at = None;
        self.lifted = lifted;
        let value = f64::from(u8::from(lifted));
        self.expansion.set(value);
        self.lift.set(value);
        self.flex = Flex::default();
        self.flex.set_active(lifted);
    }

    fn retarget(&mut self, lifted: bool) {
        self.lifted = lifted;
        let target = f64::from(u8::from(lifted));
        let spring = self.spring(lifted);
        self.expansion_spring = spring.spring();
        self.expansion.retarget(target, self.expansion_spring, spring.impulse);
        // On the way down the glass fades on a calmer spring than the size.
        if lifted {
            self.lift_spring = spring.spring();
            self.lift.retarget(target, self.lift_spring, spring.impulse);
            self.flex.set_active(true);
        } else {
            self.lift_spring = Spring::from_response(0.4, 1.0);
            self.lift.retarget(target, self.lift_spring, 0.0);
        }
    }

    fn step(&mut self, interval: f64) -> bool {
        self.expansion.advance(self.expansion_spring, interval);
        self.lift.advance(self.lift_spring, interval);
        // Both have to be asked.
        self.expansion.settle(0.00001, 0.0001) | self.lift.settle(0.00001, 0.0001)
    }

    /// Returns whether the lens still moves. It has to be called after its geometry is set.
    pub fn advance(&mut self, moment: Moment) -> bool {
        if self.style == LensStyle::Steady {
            self.show();
            return false;
        }
        let interval = self.advanced_at.map_or(0.0, |before| (moment.time - before).max(0.0));
        self.advanced_at = Some(moment.time);
        let mut moves = match self.lowers_at {
            Some(at) if moment.time >= at => {
                // The springs run up to the moment the lens lowers, then towards their new target.
                let before = (at - (moment.time - interval)).clamp(0.0, interval);
                self.step(before);
                self.lowers_at = None;
                self.retarget(false);
                self.step(interval - before)
            }
            _ => self.step(interval),
        };
        if !self.lifted && !moves {
            self.flex.set_active(false);
        }
        let model = if self.lifted { self.enlarged } else { self.resting };
        moves |= self.flex.advance(model, moment.origin + self.center, moment.time, interval);
        self.show();
        let goes_on = moves || self.lifted || self.lowers_at.is_some();
        if !goes_on {
            self.advanced_at = None;
        }
        goes_on
    }

    /// The lens without its flex.
    pub fn rect(&self) -> Rect {
        let side = |resting: f64, enlarged: f64| (resting + (enlarged - resting) * self.expansion.value).max(0.0);
        let size = size(side(self.resting.width, self.enlarged.width), side(self.resting.height, self.enlarged.height));
        rect(self.center.x - size.width / 2.0, self.center.y - size.height / 2.0, size.width, size.height)
    }

    /// The lens as it is drawn.
    #[cfg(test)]
    pub fn drawn_rect(&self) -> Rect {
        let rect = self.rect();
        self.flex_transform(rect.center()).bounding_box(rect)
    }

    #[cfg(test)]
    fn flex_transform(&self, center: Point) -> Affine {
        Affine::translation(center.x, center.y)
            .after(self.flex.transform())
            .after(Affine::translation(-center.x, -center.y))
    }

    fn show(&mut self) {
        let Some(environment) = self.environment else { return };
        let rect = self.rect();
        for layer in [Some(&self.layer), self.cutout.as_ref()].into_iter().flatten() {
            layer.set_bounds(Rect::from_size(rect.size));
            layer.set_position(self.center);
            layer.set_transform(self.flex.transform());
        }
        if let Some(cutout) = &self.cutout {
            cutout.set_corner_radius(rect.size.height / 2.0);
        }
        self.material.update(Look {
            size: rect.size,
            lift: self.lift.value.clamp(0.0, 1.0),
            expansion: self.expansion.value,
            style: self.style,
            warps_below: self.warps_below,
            fill: self.fill,
            shadow: self.shadow,
            tint: self.tint,
            environment,
        });
        self.overlay.set_frame(Rect::from_size(rect.size));
        self.material.set_overlaid(self.is_overlaid());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colors::DynamicColor;
    use crate::glass::Appearance;

    fn lens() -> LiquidLens {
        let mut lens = LiquidLens::new(LensStyle::Small);
        lens.set_environment(Environment {
            appearance: Appearance::Light,
            display_scale: 1.0,
            tint: DynamicColor::BLUE,
            is_deep: false,
            is_lit: false,
            right_to_left: false,
        });
        lens
    }

    fn run(lens: &mut LiquidLens, from: f64, to: f64) -> bool {
        let frames = ((to - from) * 240.0).round() as u32;
        let mut goes_on = true;
        for frame in 0..=frames {
            goes_on = lens.advance(Moment { time: from + f64::from(frame) / 240.0, origin: point(0.0, 0.0) });
        }
        goes_on
    }

    #[test]
    fn pressing_again_cancels_the_scheduled_drop() {
        let mut lens = lens();
        lens.set_lifted(true, 0.0);
        lens.set_lifted(false, 0.05);
        lens.set_lifted(true, 0.1);
        run(&mut lens, 0.1, 0.5);
        assert!(lens.is_lifted());
    }

    #[test]
    fn a_tap_shows_the_lens_for_a_moment() {
        let mut lens = lens();
        lens.set_lifted(true, 0.0);
        run(&mut lens, 0.0, 0.05);
        lens.set_lifted(false, 0.05);
        run(&mut lens, 0.05, 0.2);
        assert!(lens.is_lifted() && lens.expansion() > 0.9, "{}", lens.expansion());
        assert!(!run(&mut lens, 0.2, 3.0));
        assert!(!lens.is_lifted());
        assert_eq!((lens.expansion(), lens.overlay()), (0.0, None));
    }

    #[test]
    fn a_held_lens_has_its_full_size() {
        let mut lens = lens();
        lens.set_geometry(point(30.0, 14.0), size(37.0, 24.0), size(58.0, 38.0));
        lens.set_lifted(true, 0.0);
        assert!(run(&mut lens, 0.0, 2.0), "a lifted lens keeps watching its place");
        assert_eq!(lens.drawn_rect(), rect(1.0, -5.0, 58.0, 38.0));
        assert!(lens.overlay().is_some());
    }
}
