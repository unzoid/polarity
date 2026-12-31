//! What the pointer is doing now, from its last few places.

use crate::types::Vec2;

/// A pause this long ends a movement. A mouse at rest sends nothing.
const PAUSE_S: f64 = 0.150;
/// Places closer together in time than this count as one. A fast mouse sends its moves in bursts.
const BURST_S: f64 = 0.0005;
/// The speed is taken over this long. Two samples of a slow mouse fit in it.
const SPEED_WINDOW_S: f64 = 0.028;
const KEPT: usize = 64;
/// Turning back this far counts as a turn, less is a tremble of the hand.
const TURN_PX: f64 = 8.0;
/// Two turns of one direction within this long are a shake. A correction at the end of a movement is one turn.
const SHAKE_S: f64 = 0.350;

#[derive(Clone, Copy, Debug, Default)]
struct Sample {
    at_s: f64,
    pos: Vec2,
}

/// One direction, left and right or up and down.
#[derive(Clone, Copy, Debug)]
struct Axis {
    /// The furthest place in the present direction.
    furthest: f64,
    way: f64,
    turns_s: [f64; 2],
}

impl Axis {
    const fn at(place: f64) -> Self {
        Self { furthest: place, way: 0.0, turns_s: [f64::NEG_INFINITY; 2] }
    }

    fn push(&mut self, place: f64, now_s: f64) {
        let on = place - self.furthest;
        if on * self.way > 0.0 {
            self.furthest = place;
        } else if on.abs() >= TURN_PX {
            if self.way != 0.0 {
                self.turns_s = [self.turns_s[1], now_s];
            }
            self.way = on.signum();
            self.furthest = place;
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Motion {
    samples: [Sample; KEPT],
    len: usize,
    began: Sample,
    axes: [Axis; 2],
    pub velocity: Vec2,
    /// The highest speed of this movement.
    pub peak: f64,
    /// How far this movement got from where it began.
    pub reach: f64,
}

impl Motion {
    pub fn new() -> Self {
        Self {
            samples: [Sample::default(); KEPT],
            len: 0,
            began: Sample::default(),
            axes: [Axis::at(0.0); 2],
            velocity: Vec2::ZERO,
            peak: 0.0,
            reach: 0.0,
        }
    }

    pub fn samples(&self) -> impl Iterator<Item = Vec2> + '_ {
        self.samples[..self.len].iter().map(|sample| sample.pos)
    }

    pub fn pos(&self) -> Option<Vec2> {
        self.len.checked_sub(1).map(|last| self.samples[last].pos)
    }

    pub fn age_s(&self) -> f64 {
        self.len.checked_sub(1).map_or(0.0, |last| self.samples[last].at_s - self.began.at_s)
    }

    pub fn is_shaking(&self) -> bool {
        let Some(last) = self.len.checked_sub(1) else { return false };
        self.axes.iter().any(|axis| self.samples[last].at_s - axis.turns_s[0] < SHAKE_S)
    }

    /// Whether `pos` was taken. A place out of order or without a number is not.
    pub fn push(&mut self, pos: Vec2, now_s: f64) -> bool {
        if !(pos.x.is_finite() && pos.y.is_finite() && now_s.is_finite()) {
            return false;
        }
        let sample = Sample { at_s: now_s, pos };
        match self.len.checked_sub(1).map(|last| self.samples[last].at_s) {
            Some(before) if now_s < before => return false,
            Some(before) if now_s - before <= PAUSE_S => {
                if now_s - before < BURST_S && self.len > 1 {
                    // The burst keeps the time it began, or a mouse that never pauses would stay on one sample.
                    self.samples[self.len - 1].pos = pos;
                } else {
                    if self.len == KEPT {
                        self.samples.copy_within(1.., 0);
                        self.len -= 1;
                    }
                    self.samples[self.len] = sample;
                    self.len += 1;
                }
            }
            _ => {
                *self = Self::new();
                self.samples[0] = sample;
                self.len = 1;
                self.began = sample;
                self.axes = [Axis::at(pos.x), Axis::at(pos.y)];
                return true;
            }
        }
        self.axes[0].push(pos.x, now_s);
        self.axes[1].push(pos.y, now_s);
        self.velocity = self.slope();
        self.peak = self.peak.max(self.velocity.norm());
        self.reach = self.reach.max(pos.dist(self.began.pos));
        true
    }

    /// The straight line that fits the latest places best, as distance for each second.
    fn slope(&self) -> Vec2 {
        let kept = &self.samples[..self.len];
        let newest = kept[self.len - 1].at_s;
        let from = kept.partition_point(|sample| newest - sample.at_s > SPEED_WINDOW_S).min(self.len.saturating_sub(2));
        let kept = &kept[from..];
        let count = kept.len() as f64;
        let mean_s = kept.iter().map(|sample| sample.at_s - newest).sum::<f64>() / count;
        let mean = kept.iter().fold(Vec2::ZERO, |sum, sample| sum + sample.pos).scale(1.0 / count);
        let (mut spread, mut along) = (0.0, Vec2::ZERO);
        for sample in kept {
            let off_s = sample.at_s - newest - mean_s;
            spread += off_s * off_s;
            along = along + (sample.pos - mean).scale(off_s);
        }
        if spread > 0.0 { along.scale(1.0 / spread) } else { Vec2::ZERO }
    }
}
