//! Selects which reading of each frame (cropdetect or our screenshot detector) feeds
//! [`CropTracker`](crate::crop::CropTracker), and extrapolates animated bar edges when needed.

use crate::bars::Measured;
use crate::crop::{Rect, EDGE_SLACK as SLACK};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sampling {
    AroundChanges,
    EveryFrameAndCropdetect,
    EveryFrame,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Feed {
    Cropdetect(Option<Rect>),
    Measured(Option<Measured>),
    Wait,
}

pub const STILL_SHOTS: usize = 3;
pub const SHOT_WAIT_FRAMES: usize = 12;
const PREDICT_SPAN: f64 = 0.25;

#[derive(Debug, Clone)]
pub struct Sampler {
    sampling: Sampling,
    active: bool,
    last_reading: Option<Rect>,
    pending: Option<Option<Measured>>,
    last_measured: Option<Option<Rect>>,
    still: usize,
    waited: usize,
    timed: [Option<(f64, Rect)>; 2],
}

impl Sampler {
    pub fn new(sampling: Sampling) -> Self {
        Sampler {
            sampling,
            active: false,
            last_reading: None,
            pending: None,
            last_measured: None,
            still: 0,
            waited: 0,
            timed: [None; 2],
        }
    }

    pub fn sampling(&self) -> Sampling {
        self.sampling
    }

    pub fn wants_shot(&self) -> bool {
        self.sampling != Sampling::AroundChanges || self.active
    }

    pub fn measured(&mut self, pts: Option<f64>, measured: Option<Measured>) {
        self.pending = Some(measured);
        self.timed = match (pts, measured) {
            (Some(pts), Some(m)) => [self.timed[1], Some((pts, m.rect))],
            _ => [None; 2],
        };
    }

    pub fn lead(&self, live: Option<Rect>, next: f64) -> Option<Rect> {
        match self.sampling {
            Sampling::EveryFrame => self.predict(next),
            _ => live,
        }
    }

    /// Extrapolate outward-moving edges from the last two timed screenshots to `next`.
    pub fn predict(&self, next: f64) -> Option<Rect> {
        let [Some((p0, a)), Some((p1, b))] = self.timed else { return None };
        let (span, ahead) = (p1 - p0, next - p1);
        if span <= f64::EPSILON || span > PREDICT_SPAN || !(0.0..=PREDICT_SPAN).contains(&ahead) {
            return None;
        }
        let (from, to, out) = (rect_edges(a), rect_edges(b), [-1, 1, -1, 1]);
        let mut at = to;
        for i in 0..4 {
            let step = (to[i] - from[i]) as f64 / span * ahead;
            if step * out[i] as f64 > 0.0 {
                at[i] = to[i] + step.round() as i64;
            }
        }
        let [top, bottom, left, right] = at;
        Some(Rect { x: left.max(0), y: top.max(0), w: right - left.max(0), h: bottom - top.max(0) })
    }

    pub fn reset(&mut self) {
        *self = Sampler::new(self.sampling);
    }

    pub fn frame(&mut self, reading: Option<Rect>, following: bool) -> Feed {
        let changed = !same_rect(self.last_reading, reading);
        self.last_reading = reading;
        if let Some(m) = self.pending.take() {
            self.waited = 0;
            let rect = m.map(|m| m.rect);
            let agrees = self.last_measured.is_some_and(|last| same_rect(last, rect));
            self.still = if agrees && !following { self.still + 1 } else { 0 };
            self.last_measured = Some(rect);
            if self.sampling == Sampling::AroundChanges && self.still + 1 >= STILL_SHOTS {
                self.stop();
            }
            return Feed::Measured(m);
        }
        match self.sampling {
            Sampling::EveryFrame | Sampling::EveryFrameAndCropdetect => Feed::Wait,
            Sampling::AroundChanges if self.active => {
                self.waited += 1;
                if self.waited < SHOT_WAIT_FRAMES {
                    return Feed::Wait;
                }
                self.stop();
                Feed::Cropdetect(reading)
            }
            Sampling::AroundChanges => {
                if changed {
                    self.active = true;
                }
                Feed::Cropdetect(reading)
            }
        }
    }

    fn stop(&mut self) {
        (self.active, self.last_measured, self.still, self.waited) = (false, None, 0, 0);
    }
}

fn rect_edges(r: Rect) -> [i64; 4] {
    [r.y, r.y + r.h, r.x, r.x + r.w]
}

fn same_rect(a: Option<Rect>, b: Option<Rect>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => rect_edges(a).into_iter().zip(rect_edges(b)).all(|(x, y)| (x - y).abs() <= SLACK),
        (None, None) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{measured_v, rect_v as rect, FPS24 as F};

    fn ours(bars: i64) -> Measured {
        measured_v(bars, true).unwrap()
    }

    fn settled() -> Sampler {
        let mut s = Sampler::new(Sampling::AroundChanges);
        assert_eq!(s.frame(Some(rect(0)), false), Feed::Cropdetect(Some(rect(0))));
        for _ in 0..STILL_SHOTS {
            s.measured(None, Some(ours(0)));
            assert_eq!(s.frame(Some(rect(0)), false), Feed::Measured(Some(ours(0))));
        }
        assert!(!s.wants_shot());
        s
    }

    #[test]
    fn around_changes_transitions_timeouts_and_reset() {
        let mut s = settled();
        for b in [0, 2] {
            assert_eq!(s.frame(Some(rect(b)), false), Feed::Cropdetect(Some(rect(b))));
            assert!(!s.wants_shot());
        }
        assert_eq!(s.frame(Some(rect(140)), false), Feed::Cropdetect(Some(rect(140))));
        assert!(s.wants_shot() && s.frame(Some(rect(140)), false) == Feed::Wait);
        for i in 0..STILL_SHOTS {
            s.measured(None, Some(ours(138)));
            assert_eq!(s.frame(Some(rect(140)), false), Feed::Measured(Some(ours(138))));
            if i == 0 {
                assert_eq!(s.frame(Some(rect(140)), false), Feed::Wait);
            }
            assert_eq!(s.wants_shot(), i + 1 < STILL_SHOTS);
        }
        assert_eq!(s.frame(Some(rect(140)), false), Feed::Cropdetect(Some(rect(140))));

        let mut s = settled();
        s.frame(Some(rect(100)), false);
        for bars in [100, 104, 110, 116, 122, 128] {
            s.measured(None, Some(ours(bars)));
            assert_eq!(s.frame(Some(rect(bars)), false), Feed::Measured(Some(ours(bars))));
            assert!(s.wants_shot());
        }
        for _ in 0..5 {
            s.measured(None, Some(ours(128)));
            s.frame(Some(rect(128)), true);
            assert!(s.wants_shot());
        }

        let mut s = settled();
        s.frame(Some(rect(140)), false);
        for _ in 1..SHOT_WAIT_FRAMES {
            assert_eq!(s.frame(Some(rect(140)), false), Feed::Wait);
        }
        assert_eq!(s.frame(Some(rect(140)), false), Feed::Cropdetect(Some(rect(140))));
        assert!(!s.wants_shot());

        s.frame(Some(rect(140)), false);
        s.measured(None, Some(ours(140)));
        s.reset();
        assert!(!s.wants_shot() && s.sampling() == Sampling::AroundChanges);
        assert_eq!(s.frame(Some(rect(140)), false), Feed::Cropdetect(Some(rect(140))));
    }

    #[test]
    fn every_frame_predict_and_lead() {
        let mut s = Sampler::new(Sampling::EveryFrame);
        assert!(s.wants_shot() && s.frame(None, false) == Feed::Wait);
        s.measured(None, None);
        assert_eq!(s.frame(None, false), Feed::Measured(None));
        for _ in 0..10 {
            s.measured(None, Some(ours(140)));
            assert_eq!(s.frame(None, false), Feed::Measured(Some(ours(140))));
            assert!(s.wants_shot());
        }
        assert_eq!(s.frame(None, false), Feed::Wait);

        let mut s = Sampler::new(Sampling::EveryFrame);
        s.measured(Some(0.0), Some(ours(100)));
        assert_eq!(s.predict(3.0 * F), None);
        s.measured(Some(F), Some(ours(96)));
        assert_eq!(s.predict(4.0 * F), Some(rect(84)));
        s.measured(Some(2.0 * F), Some(ours(100)));
        assert_eq!(s.predict(5.0 * F), Some(rect(100)));
        s.measured(Some(3.0 * F), Some(Measured { rect: Rect { y: 90, h: 1080 - 200, ..rect(0) }, crisp: [true; 4] }));
        assert_eq!(s.predict(4.0 * F), Some(Rect { y: 80, h: 1080 - 190, ..rect(0) }));

        let mut s = Sampler::new(Sampling::EveryFrame);
        s.measured(Some(0.0), Some(ours(8)));
        s.measured(Some(F), Some(ours(4)));
        assert_eq!(s.predict(4.0 * F).map(|r| (r.y, r.x)), Some((0, 0)));

        let mut s = Sampler::new(Sampling::EveryFrame);
        for (pts, m, next) in [
            (Some(0.0), Some(ours(100)), None),
            (None, Some(ours(96)), None),
            (Some(2.0 * F), Some(ours(92)), Some(3.0 * F)),
            (Some(3.0 * F), Some(ours(88)), None),
            (Some(4.0 * F), None, None),
            (Some(5.0 * F), Some(ours(80)), Some(6.0 * F)),
            (Some(5.0 * F + PREDICT_SPAN + F), Some(ours(60)), Some(7.0 * F + PREDICT_SPAN)),
            (Some(8.0 * F + PREDICT_SPAN), Some(ours(56)), Some(9.0 * F + 2.0 * PREDICT_SPAN)),
        ] {
            s.measured(pts, m);
            if let Some(n) = next {
                assert_eq!(s.predict(n), None);
            }
        }
        s.reset();
        assert_eq!(s.predict(0.0), None);

        for sampling in [Sampling::AroundChanges, Sampling::EveryFrameAndCropdetect] {
            let mut s = Sampler::new(sampling);
            s.measured(Some(0.0), Some(ours(100)));
            s.measured(Some(F), Some(ours(96)));
            assert_eq!((s.lead(Some(rect(90)), 2.0 * F), s.lead(None, 2.0 * F)), (Some(rect(90)), None));
        }
        let mut s = Sampler::new(Sampling::EveryFrame);
        s.measured(Some(0.0), Some(ours(100)));
        s.measured(Some(F), Some(ours(96)));
        assert_eq!(s.lead(None, 2.0 * F), Some(rect(92)));
        assert!(s.wants_shot() && Sampler::new(Sampling::EveryFrameAndCropdetect).wants_shot());
    }
}
