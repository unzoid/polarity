//! Where the pointer will come to rest, and how sure that is.
//!
//! The pointer goes on for a moment at its present speed. Around that place lies a normal spread, wider the further
//! ahead it looks and wider along the way than across it. A card gets the part of the spread that falls on it.

use crate::motion::Motion;
use crate::types::{Rect, Vec2};

/// These come from recordings of 61 people. `examples/replay.rs` checks them against recordings of others.
const AHEAD_S: f64 = 0.055;
const ALONG_PX: f64 = 18.0;
const ALONG_PART: f64 = 0.4;
const ACROSS_PX: f64 = 13.0;
const ACROSS_PART: f64 = 0.2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Landing {
    pub center: Vec2,
    /// The direction of travel, one long.
    pub way: Vec2,
    pub along: f64,
    pub across: f64,
}

impl Landing {
    pub(crate) fn of(motion: &Motion) -> Option<Self> {
        let speed = motion.velocity.norm();
        let way = if speed > 0.0 { motion.velocity.scale(1.0 / speed) } else { Vec2::new(1.0, 0.0) };
        let ahead = speed * AHEAD_S;
        Some(Self {
            center: motion.pos()? + way.scale(ahead),
            way,
            along: ALONG_PX + ALONG_PART * ahead,
            across: ACROSS_PX + ACROSS_PART * ahead,
        })
    }

    /// The part of the spread that falls on `card`, from 0 to 1. The spread is laid straight along the window, which
    /// is exact for a movement along it and close for one across.
    pub(crate) fn share(&self, card: Rect) -> f64 {
        let wide = (self.along * self.way.x).hypot(self.across * self.way.y);
        let high = (self.along * self.way.y).hypot(self.across * self.way.x);
        let part = |from: f64, to: f64, center: f64, spread: f64| {
            below((to - center) / spread) - below((from - center) / spread)
        };
        part(card.x, card.right(), self.center.x, wide) * part(card.y, card.bottom(), self.center.y, high)
    }
}

/// The part of a normal spread below `x`, to 7 digits (Abramowitz and Stegun, 7.1.26).
fn below(x: f64) -> f64 {
    let z = x.abs() * std::f64::consts::FRAC_1_SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * z);
    let sum =
        t * (0.254_829_592 + t * (-0.284_496_736 + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    let above = 0.5 * sum * (-z * z).exp();
    if x < 0.0 { above } else { 1.0 - above }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_next_to_each_other_share_the_whole_spread() {
        let landing = Landing { center: Vec2::new(310.0, 205.0), way: Vec2::new(0.6, 0.8), along: 60.0, across: 20.0 };
        let share = |x: f64, y: f64| landing.share(Rect::new(x, y, 1000.0, 1000.0));
        let whole = share(-690.0, -795.0) + share(310.0, -795.0) + share(-690.0, 205.0) + share(310.0, 205.0);
        assert!((whole - 1.0).abs() < 1e-6, "{whole}");
        assert!((share(310.0, 205.0) - 0.25).abs() < 1e-6);
        assert!(share(2000.0, 205.0) < 1e-6);
    }
}
