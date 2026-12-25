//! Springs, and the speed of something that moves. Ported from UiUi's `Source/Animation` (MIT,
//! Copyright (c) 2026 ktiays). Times are in seconds.

use std::collections::VecDeque;
use std::f64::consts::TAU;
use uiui_render::geometry::{Point, point};

/// How a value is pulled to its target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// Positive while the spring oscillates, zero at critical damping, negative beyond.
    frequency: f64,
    decay: f64,
}

impl Spring {
    pub fn from_response(response: f64, damping: f64) -> Self {
        let frequency = TAU * (1.0 - damping * damping).abs().sqrt() / response;
        Self { frequency: if damping > 1.0 { -frequency } else { frequency }, decay: TAU * damping / response }
    }

    /// `bounce` runs from -1, which creeps, over 0, which stops without a bounce, to 1.
    pub fn new(duration: f64, bounce: f64) -> Self {
        let bounce = bounce.clamp(-0.999, 1.0);
        Self::from_response(duration, if bounce < 0.0 { 1.0 / (bounce + 1.0) } else { 1.0 - bounce })
    }

    /// For a mass of one.
    pub fn stiffness(self) -> f64 {
        self.frequency * self.frequency.abs() + self.decay * self.decay
    }

    /// The value and speed after `time` on the way from 0 to `target`, started at `velocity`.
    pub fn step(self, target: f64, velocity: f64, time: f64) -> (f64, f64) {
        let (w, c) = (self.frequency, self.decay);
        if w > 0.0 {
            let (sine, cosine) = (w * time).sin_cos();
            let decayed = (-c * time).exp();
            let k = target * c - velocity;
            let value = target - (k * sine / w + target * cosine) * decayed;
            let speed = (k * (c * sine - w * cosine) / w + target * (w * sine + c * cosine)) * decayed;
            return (value, speed);
        }
        if w < 0.0 {
            let (slow, fast) = (-w - c, w - c);
            let (a, b) = ((slow * time).exp(), (fast * time).exp());
            let inv = 0.5 / w;
            let value = target * (((c - w) * a + slow * b) * inv + 1.0) - velocity * (a - b) * inv;
            let speed = target * ((c - w) * slow * a + slow * fast * b) * inv - velocity * (slow * a - fast * b) * inv;
            return (value, speed);
        }
        let decayed = (-c * time).exp();
        let k = target * c - velocity;
        (target - (target + k * time) * decayed, (k * (c * time - 1.0) + target * c) * decayed)
    }

    /// The way from 0 to `target` after `time`, started at `velocity`.
    pub fn value(self, target: f64, velocity: f64, time: f64) -> f64 {
        self.step(target, velocity, time).0
    }

    pub fn velocity(self, target: f64, velocity: f64, time: f64) -> f64 {
        self.step(target, velocity, time).1
    }

    /// When a way of 1 from rest is over, up to a thousandth. This is UiUi's estimate, which
    /// searches in tenths of a second when nothing oscillates.
    pub fn settling_duration(self) -> f64 {
        const EPSILON: f64 = 0.001;
        if self.decay == 0.0 {
            return f64::INFINITY;
        }
        if self.frequency > 0.0 {
            return (-(EPSILON / (self.decay + 1.0)).ln() / self.decay).max(0.0);
        }
        let (mut best_time, mut best_distance, mut time) = (-1.0, f64::INFINITY, 0.0);
        for _ in 0..1024 {
            let distance = (self.value(1.0, 0.0, time) - 1.0).abs();
            if best_distance >= EPSILON {
                if distance < best_distance {
                    (best_time, best_distance) = (time, distance);
                }
            } else if distance >= EPSILON {
                best_distance = f64::INFINITY;
            } else if time - best_time > 1.0 {
                return best_time;
            }
            time += 0.1;
        }
        0.0
    }
}

/// The Bézier curve from (0, 0) to (1, 1) with the control points `first` and `second`.
fn bezier(part: f64, first: [f64; 2], second: [f64; 2]) -> f64 {
    let along = |t: f64, axis: usize| {
        let rest = 1.0 - t;
        3.0 * rest * rest * t * first[axis] + 3.0 * rest * t * t * second[axis] + t * t * t
    };
    let part = part.clamp(0.0, 1.0);
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..32 {
        let middle = (low + high) / 2.0;
        if along(middle, 0) < part { low = middle } else { high = middle }
    }
    along((low + high) / 2.0, 1)
}

/// The curve of UIKit's plain animations.
pub fn ease_in_out(part: f64) -> f64 {
    bezier(part, [0.42, 0.0], [0.58, 1.0])
}

/// The curve of Core Animation's plain animations.
pub fn ease(part: f64) -> f64 {
    bezier(part, [0.25, 0.1], [0.25, 1.0])
}

/// A value on its way to a target. A new target keeps its speed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Animated {
    pub value: f64,
    pub velocity: f64,
    pub target: f64,
}

impl Animated {
    pub fn at(value: f64) -> Self {
        Self { value, velocity: 0.0, target: value }
    }

    /// Jumps to `value` and rests there.
    pub fn set(&mut self, value: f64) {
        *self = Self::at(value);
    }

    /// Gives the value a push towards a new target, on top of what the spring does.
    pub fn retarget(&mut self, target: f64, spring: Spring, impulse: f64) {
        self.velocity += (target - self.target) * spring.stiffness() * impulse;
        self.target = target;
    }

    pub fn advance(&mut self, spring: Spring, time: f64) {
        let way = self.target - self.value;
        if time == 0.0 || (way == 0.0 && self.velocity == 0.0) {
            return;
        }
        let (moved, speed) = spring.step(way, self.velocity, time);
        self.velocity = speed;
        self.value += moved;
    }

    /// Lands on the target once the value is within `distance` of it and slower than `speed`.
    /// Returns whether it still moves.
    pub fn settle(&mut self, distance: f64, speed: f64) -> bool {
        let moves = (self.value - self.target).abs() >= distance || self.velocity.abs() >= speed;
        if !moves {
            self.set(self.target);
        }
        moves
    }
}

/// Speed and acceleration of a point that is sampled now and then.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub velocity: Point,
    pub acceleration: Point,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    time: f64,
    position: Point,
    motion: Motion,
}

/// Turns the positions of a moving view into its [`Motion`]: smoothed, over the last samples, and
/// with an acceleration that is positive whenever the view gets faster in either direction.
#[derive(Clone, Debug, Default)]
pub struct MotionTracker {
    samples: VecDeque<Sample>,
    position: Option<Point>,
    velocity: Option<Point>,
    acceleration: Option<Point>,
}

const SAMPLES: usize = 5;
const WINDOW: f64 = 0.05;
const SMOOTHING: f64 = 0.3;

fn smooth(input: Point, previous: &mut Option<Point>) -> Point {
    let output = previous.map_or(input, |previous| {
        point(
            SMOOTHING * input.x + (1.0 - SMOOTHING) * previous.x,
            SMOOTHING * input.y + (1.0 - SMOOTHING) * previous.y,
        )
    });
    *previous = Some(output);
    output
}

impl MotionTracker {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn sample(&mut self, position: Point, time: f64) -> Motion {
        if let Some(last) = self.samples.back() {
            if time - last.time < 0.0001 {
                return last.motion;
            }
            if time - last.time > WINDOW {
                self.reset();
            }
        }
        let position = smooth(position, &mut self.position);
        let mut motion = Motion::default();
        if let Some(last) = self.samples.back() {
            let interval = time - last.time;
            let rate = |now: f64, before: f64| (now - before) / interval;
            motion.velocity =
                smooth(point(rate(position.x, last.position.x), rate(position.y, last.position.y)), &mut self.velocity);
            let before = last.motion.velocity;
            motion.acceleration = smooth(
                point(rate(motion.velocity.x.abs(), before.x.abs()), rate(motion.velocity.y.abs(), before.y.abs())),
                &mut self.acceleration,
            );
        }
        while self.samples.front().is_some_and(|first| time - first.time > WINDOW || self.samples.len() >= SAMPLES) {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample { time, position, motion });
        motion
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(actual: f64, expected: f64) {
        assert!((actual - expected).abs() <= 1e-9 * expected.abs().max(1.0), "{actual} is not {expected}");
    }

    /// Rows of UiUi's `SpringReference.h`: the value and the speed after 0.2 seconds on the way to
    /// 1.2 with a start speed of 0.1, the stiffness, and the settling time.
    #[test]
    fn springs_move_as_the_reference_does() {
        let rows = [
            (Spring::new(0.5, 0.0), 0.8601188787463077, 3.0576820811770435, 157.91367041742973, 0.8),
            (Spring::new(0.7, 0.2), 0.7335374463664996, 3.7432199543353395, 80.56819919256618, 1.2546741644341552),
            (
                Spring::from_response(0.4, 0.8),
                1.1075939431289532,
                2.4074466459317763,
                246.74011002723387,
                0.7572074350261636,
            ),
            (Spring::from_response(1.0, 1.0), 0.43497965863019794, 2.689320121755417, 39.47841760435743, 1.5),
            // The reference adds the target to the speed of a creeping spring by mistake, as UiUi's
            // own test notes, and squares its frequency with the wrong sign.
            (Spring::new(0.7, -0.2), 0.5617811332707573, 3.918503301573137 - 1.2, 80.5681991925662, 1.7),
            (Spring::from_response(0.2, 1.8), 1.0036547407838583, 3.0710945844978093 - 1.2, 986.9604401089358, 0.8),
        ];
        for (spring, value, velocity, stiffness, settled) in rows {
            near(spring.value(1.2, 0.1, 0.2), value);
            near(spring.velocity(1.2, 0.1, 0.2), velocity);
            near(spring.stiffness(), stiffness);
            near(spring.settling_duration(), settled);
        }
    }

    #[test]
    fn easing_starts_and_ends_slowly() {
        near(ease_in_out(0.0), 0.0);
        near(ease_in_out(1.0), 1.0);
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-6 && ease_in_out(0.1) < 0.03);
    }

    #[test]
    fn small_steps_end_where_one_large_step_does() {
        let spring = Spring::from_response(0.3, 0.7);
        let mut small = Animated { target: 5.0, ..Animated::at(1.0) };
        let mut large = small;
        for _ in 0..24 {
            small.advance(spring, 1.0 / 240.0);
        }
        large.advance(spring, 0.1);
        near(small.value, large.value);
        near(small.velocity, large.velocity);
    }

    /// The numbers of UiUi's `VelocityIntegratorTests.cpp`.
    #[test]
    fn motion_is_smoothed_over_a_short_window() {
        let mut tracker = MotionTracker::default();
        tracker.sample(point(0.0, 0.0), 1.0);
        let motion = tracker.sample(point(10.0, 0.0), 1.01);
        assert!((motion.velocity.x - 300.0).abs() < 1e-6 && (motion.acceleration.x - 30000.0).abs() < 1e-6);
        let motion = tracker.sample(point(30.0, 0.0), 1.02);
        assert!((motion.velocity.x - 453.0).abs() < 1e-6 && (motion.acceleration.x - 25590.0).abs() < 1e-6);
        assert_eq!(tracker.sample(point(1000.0, 0.0), 1.02), motion);
        assert_eq!(tracker.sample(point(1000.0, 0.0), 2.0), Motion::default());
    }
}
