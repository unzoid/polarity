//! How a lifted lens stretches and lags while it moves, from UiUi's FlexInteraction.

use crate::animation::{Animated, Motion, MotionTracker, Spring};
use uiui_render::geometry::{Affine, Point, Size, point};

/// The numbers that depend on the size of the lens.
struct Specification {
    normalization: f64,
    movement: f64,
    minimum: f64,
    maximum: f64,
    response: f64,
    damping: f64,
    tracking_damping: f64,
}

fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from + (to - from) * t
}

fn specification(size: Size) -> Specification {
    let t = ((size.shorter_side() - 37.0) / 33.0).clamp(0.0, 1.0);
    Specification {
        normalization: lerp(2000.0, 2500.0, t),
        movement: lerp(10.0, 100.0, t),
        minimum: lerp(0.9, 0.75, t),
        maximum: lerp(1.1, 1.15, t),
        response: lerp(0.444, 0.5, t),
        damping: lerp(0.56, 1.0, t),
        tracking_damping: lerp(0.56, 0.9, t),
    }
}

/// `value` inside of the limits, and ever slower towards a third of their distance outside.
pub(crate) fn soft_limit(value: f64, lower: f64, upper: f64) -> f64 {
    if upper <= lower {
        return lower;
    }
    let tail = (upper - lower) / 3.0;
    let past = |limit: f64| limit + tail * (0.55 * (value - limit) / tail).tanh();
    if value < lower {
        past(lower)
    } else if value > upper {
        past(upper)
    } else {
        value
    }
}

/// Scale along x and y, then the shift along x and y.
const REST: [f64; 4] = [1.0, 1.0, 0.0, 0.0];

fn target(size: Size, motion: Motion) -> [f64; 4] {
    if size.width <= 0.0 || size.height <= 0.0 {
        return REST;
    }
    let s = specification(size);
    let limits = |side: f64| ((1.0 - s.movement / side).max(s.minimum), (1.0 + s.movement / side).min(s.maximum));
    let ((low_x, high_x), (low_y, high_y)) = (limits(size.width), limits(size.height));
    let along_x = motion.acceleration.x / s.normalization;
    let along_y = motion.acceleration.y / s.normalization;
    let xx = soft_limit(1.0 + along_x * (high_x - 1.0), low_x, high_x);
    let xy = soft_limit(1.0 + along_x * (low_y - 1.0), low_y, high_y);
    let yy = soft_limit(1.0 + along_y * (high_y - 1.0), low_y, high_y);
    let yx = soft_limit(1.0 + along_y * (low_x - 1.0), low_x, high_x);
    [
        xx + yx - 1.0,
        xy + yy - 1.0,
        (1.0 - xx) * size.width * 0.5 * 1f64.copysign(motion.velocity.x),
        (1.0 - yy) * size.height * 0.5 * 1f64.copysign(motion.velocity.y),
    ]
}

/// Samples closer together than this only repeat the noise of the clock.
const SAMPLE_INTERVAL: f64 = 0.4 / 240.0;

#[derive(Debug)]
pub(crate) struct Flex {
    active: bool,
    values: [Animated; 4],
    spring: Spring,
    spring_key: Option<(Size, bool)>,
    tracker: MotionTracker,
    motion: Motion,
    sampled: Option<f64>,
}

impl Default for Flex {
    fn default() -> Self {
        Self {
            active: false,
            values: REST.map(Animated::at),
            spring: Spring::from_response(0.444, 0.56),
            spring_key: None,
            tracker: MotionTracker::default(),
            motion: Motion::default(),
            sampled: None,
        }
    }
}

impl Flex {
    pub fn set_active(&mut self, active: bool) {
        if self.active != active {
            self.active = active;
            self.tracker.reset();
            self.motion = Motion::default();
            self.sampled = None;
        }
    }

    pub fn scale(&self) -> Point {
        point(self.values[0].value, self.values[1].value)
    }

    /// Where the middle of the lens is drawn, seen from where it belongs.
    pub fn shift(&self) -> Point {
        let scale = self.scale();
        point(self.values[2].value * scale.x, self.values[3].value * scale.y)
    }

    pub fn transform(&self) -> Affine {
        let (scale, shift) = (self.scale(), self.shift());
        Affine::translation(shift.x, shift.y).after(Affine::scale(scale.x, scale.y))
    }

    /// `center` is where the middle of the lens belongs in the window. Returns whether it goes on.
    pub fn advance(&mut self, size: Size, center: Point, time: f64, interval: f64) -> bool {
        if !self.active
            && self
                .values
                .iter()
                .zip(REST)
                .all(|(value, rest)| value.value == rest && value.velocity == 0.0 && value.target == rest)
        {
            return false;
        }
        if self.active && self.sampled.is_none_or(|sampled| time - sampled >= SAMPLE_INTERVAL) {
            // Speeds too small to see count as rest, so the springs can settle.
            let rest =
                |value: Point| if value.x.abs() < 1e-3 && value.y.abs() < 1e-3 { point(0.0, 0.0) } else { value };
            let motion = self.tracker.sample(center + self.shift(), time);
            self.motion = Motion { velocity: rest(motion.velocity), acceleration: rest(motion.acceleration) };
            self.sampled = Some(time);
        }
        let mut goes_on = false;
        for value in &mut self.values {
            value.advance(self.spring, interval);
            goes_on |= value.settle(0.00001, 0.0001);
        }
        let targets = if self.active { target(size, self.motion) } else { REST };
        for (value, target) in self.values.iter_mut().zip(targets) {
            goes_on |= value.target != target;
            value.target = target;
        }
        let key = Some((size, self.active));
        if self.spring_key != key {
            self.spring_key = key;
            let s = specification(size);
            self.spring = Spring::from_response(s.response, if self.active { s.tracking_damping } else { s.damping });
        }
        goes_on
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uiui_render::geometry::size;

    const LENS: Size = size(58.0, 38.0);

    #[test]
    fn a_lens_that_speeds_up_gets_longer_and_flatter() {
        let motion = Motion { velocity: point(300.0, 0.0), acceleration: point(2000.0, 0.0) };
        let [x, y, shift, _] = target(LENS, motion);
        assert!(x > 1.0 && y < 1.0, "{x} {y}");
        assert!(shift < 0.0, "it lags behind: {shift}");
    }

    #[test]
    fn it_comes_to_rest_once_the_lens_stops() {
        let mut flex = Flex::default();
        flex.set_active(true);
        let mut time = 0.0;
        let mut stretched: f64 = 0.0;
        for frame in 0..720 {
            time += 1.0 / 240.0;
            let x = (f64::from(frame.min(48)) / 48.0).powi(2) * 200.0;
            let goes_on = flex.advance(LENS, point(x, 0.0), time, 1.0 / 240.0);
            stretched = stretched.max(flex.scale().x);
            assert!(goes_on || !(10..48).contains(&frame));
        }
        assert!(stretched > 1.02, "{stretched}");
        assert_eq!(flex.transform(), Affine::IDENTITY);
    }
}
