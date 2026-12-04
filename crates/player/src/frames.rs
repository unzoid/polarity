//! Coordinates [`CropTracker`], [`Sampler`], and [`Schedule`] for every frame on screen,
//! distinguishing continuous playback from seeks and frame steps.

use crate::bars::Measured;
use crate::crop::{CropTracker, Rect, Why};
use crate::lookahead::{Schedule, PTS_SLACK};
use crate::sampler::{Feed, Sampler, Sampling};

const PLAYING_GAP: f64 = 0.5;

/// What the engine should do for the frame just handed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Nothing,
    Still(u64),
    Hold(u64),
}

#[derive(Debug)]
pub struct Frames {
    pub tracker: CropTracker,
    pub sampler: Sampler,
    last: Option<f64>,
    still: Option<(u64, f64)>,
    holding: bool,
    shots: u64,
}

impl Frames {
    pub fn new(sampling: Sampling) -> Self {
        Frames {
            tracker: CropTracker::default(),
            sampler: Sampler::new(sampling),
            last: None,
            still: None,
            holding: false,
            shots: 0,
        }
    }

    pub fn reset(&mut self) {
        self.sampler.reset();
        (self.last, self.still, self.holding) = (None, None, false);
    }

    pub fn holding(&self) -> bool {
        self.holding
    }

    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        load: u64,
        (full, display): ((i64, i64), (i64, i64)),
        pts: f64,
        paused: bool,
        frame: f64,
        live: Option<Rect>,
        mut ahead: Option<&mut Schedule>,
        hold: bool,
    ) -> Ask {
        let last = self.last.replace(pts);
        let playing_on =
            !paused && !self.holding && last.is_some_and(|l| pts > l + PTS_SLACK && pts - l <= PLAYING_GAP);
        if playing_on {
            self.still = None;
            let next = pts + frame;
            let due = ahead.as_deref_mut().and_then(|s| {
                s.take(load, next)
                    .map(|c| (c, Why::Keyframe))
                    .or_else(|| s.found(load, next, live).map(|c| (c, Why::Window)))
            });
            if let Some((change, why)) = due {
                self.tracker.cut(load, full, change.bars, if change.exact() { Why::Window } else { why });
            }
            match self.sampler.frame(live, self.tracker.following()) {
                Feed::Cropdetect(r) => self.tracker.update(load, full, display, r),
                Feed::Measured(m) => self.tracker.update_late(load, full, display, m),
                Feed::Wait => self.tracker.update(load, full, display, None),
            }
            if self.tracker.following() {
                if let Some(at) = self.sampler.lead(live, next) {
                    self.tracker.lead(load, full, at);
                }
            }
            return Ask::Nothing;
        }
        if paused && last.is_some_and(|l| (l - pts).abs() <= PTS_SLACK) {
            self.tracker.show(load, full, self.tracker.bars(load));
            return Ask::Nothing;
        }
        self.sampler.reset();
        let at = if paused { pts } else { pts + frame };
        let known = ahead.as_deref_mut().and_then(|s| {
            s.rewind(load, at);
            if paused {
                s.want(load, &[pts + frame, pts - frame]);
            }
            s.bars_at(load, at)
        });
        self.tracker.show(load, full, known.unwrap_or_else(|| self.tracker.bars(load)));
        if paused {
            self.ask(pts, false)
        } else if known.is_none() && hold && ahead.is_some() {
            self.ask(pts, true)
        } else {
            Ask::Nothing
        }
    }

    pub fn shot(
        &mut self,
        load: u64,
        (full, display): ((i64, i64), (i64, i64)),
        shot: Option<u64>,
        pts: Option<f64>,
        measured: Option<Measured>,
        ahead: Option<&mut Schedule>,
    ) -> bool {
        let Some(n) = shot else {
            self.sampler.measured(pts, measured);
            return false;
        };
        let Some((_, pts)) = self.still.filter(|(asked, _)| *asked == n) else { return false };
        self.still = None;
        if let Some(s) = ahead {
            s.frame(load, pts, measured);
        }
        self.tracker.still(load, full, display, measured);
        std::mem::take(&mut self.holding)
    }

    pub fn give_up(&mut self) -> bool {
        self.still = None;
        std::mem::take(&mut self.holding)
    }

    fn ask(&mut self, pts: f64, hold: bool) -> Ask {
        self.shots += 1;
        self.still = Some((self.shots, pts));
        self.holding = hold;
        if hold {
            Ask::Hold(self.shots)
        } else {
            Ask::Still(self.shots)
        }
    }
}

const SEEK_LIKE: f64 = 2.0;

/// Decides whether a jump in `time-pos` may hold playback (seek, load start, rewind, or >2 s jump).
#[derive(Debug)]
pub struct Jumps {
    seeking: bool,
    sought: bool,
    last: Option<f64>,
}

impl Default for Jumps {
    fn default() -> Self {
        Jumps { seeking: false, sought: true, last: None }
    }
}

impl Jumps {
    pub fn reset(&mut self) {
        *self = Jumps::default();
    }

    pub fn seeking(&mut self, on: bool) {
        self.seeking = on;
        self.sought |= on;
    }

    pub fn frame(&mut self, pts: f64) -> (bool, Option<f64>) {
        let before = self.last.replace(pts);
        let may = self.sought || self.seeking || before.is_none_or(|b| pts < b || pts - b > SEEK_LIKE);
        self.sought = self.seeking;
        (may, before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crop::{zoom_for, CropZoom};
    use crate::test_util::{crisp_v as ours, rect_v as rect, resolve_searches, FPS24 as F, HD};

    const SIZES: ((i64, i64), (i64, i64)) = (HD, HD);
    const CUT: usize = 100;

    fn bars_at(n: usize) -> i64 {
        if n < CUT {
            0
        } else {
            140
        }
    }

    fn show(f: &mut Frames, mut s: Option<&mut Schedule>, n: usize, paused: bool) -> (i64, Option<Why>, Ask) {
        let live = Some(rect(bars_at(n + usize::from(!paused))));
        let ask = f.frame(1, SIZES, n as f64 * F, paused, F, live, s.as_deref_mut(), true);
        let mut why = f.tracker.changed();
        if let Ask::Still(shot) | Ask::Hold(shot) = ask {
            f.shot(1, SIZES, Some(shot), None, ours(bars_at(n)), s);
            why = f.tracker.changed().or(why);
        }
        (f.tracker.bars(1).0, why, ask)
    }

    fn opened(with_ahead: bool) -> (Frames, Schedule) {
        let mut f = Frames::new(Sampling::AroundChanges);
        f.tracker.open(1, HD, (0, 0));
        let mut s = Schedule::new(1, HD, (0, 0));
        if with_ahead {
            for k in (0..=480).step_by(240) {
                s.keyframe(1, k as f64 * F, ours(bars_at(k)));
            }
            resolve_searches(&mut s, |n| ours(bars_at(n)));
        }
        (f, s)
    }

    fn animated(from: i64, to: i64, n: usize) -> i64 {
        let moved = 4 * n.saturating_sub(40) as i64;
        if to < from {
            (from - moved).max(to)
        } else {
            (from + moved).min(to)
        }
    }

    fn play_animated(sampling: Sampling, bars: impl Fn(usize) -> i64) -> Vec<(i64, i64, bool)> {
        let mut f = Frames::new(sampling);
        f.tracker.open(1, HD, (bars(0), 0));
        let cropdetect = sampling != Sampling::EveryFrame;
        (0..120)
            .map(|n| {
                if n >= 2 {
                    f.shot(1, SIZES, None, (!cropdetect).then_some((n - 2) as f64 * F), ours(bars(n - 2)), None);
                }
                let live = cropdetect.then(|| rect(bars(n + 1)));
                assert_eq!(f.frame(1, SIZES, n as f64 * F, false, F, live, None, true), Ask::Nothing);
                (bars(n + 1), f.tracker.bars(1).0, f.tracker.following())
            })
            .collect()
    }

    #[test]
    fn animated_bars_follow_with_and_without_cropdetect() {
        for (from, to) in [(140, 40), (40, 140)] {
            let played = play_animated(Sampling::EveryFrameAndCropdetect, |n| animated(from, to, n));
            let first = played.iter().position(|p| p.2).expect("followed");
            assert!(first <= 46);
            assert!(played[first..].iter().all(|&(want, shown, _)| shown == want));
        }
        for (from, to, exact_until) in [(140, 40, Some(64)), (40, 140, None)] {
            let played = play_animated(Sampling::EveryFrame, |n| animated(from, to, n));
            let first = played.iter().position(|p| p.2).expect("followed");
            assert!(first <= 46);
            for (n, &(want, shown, _)) in played.iter().enumerate().skip(first) {
                assert!(shown <= want && want - shown <= 12, "frame {n}");
                if exact_until.is_some_and(|u| n < u) {
                    assert_eq!(shown, want, "frame {n}");
                }
            }
            assert!(played[70..].iter().all(|&(want, shown, _)| shown == want));
        }
    }

    #[test]
    fn playback_stepping_and_late_reading() {
        let (mut f, mut s) = opened(true);
        for n in 0..200 {
            let (bars, why, _) = show(&mut f, Some(&mut s), n, false);
            if n > 0 {
                assert_eq!(bars, bars_at(n + 1), "frame {}", n + 1);
                if n + 1 == CUT {
                    assert_eq!(why, Some(Why::Window));
                }
            }
        }

        let (mut f, mut s) = opened(true);
        for n in 0..=110 {
            show(&mut f, Some(&mut s), n, false);
        }
        for n in (95..=109).rev().chain(96..=105) {
            let (bars, why, ask) = show(&mut f, Some(&mut s), n, true);
            assert!(bars == bars_at(n) && matches!(ask, Ask::Still(_)));
            if n == 99 || n == 100 {
                assert!(why == Some(Why::Known) || why.is_none());
            }
        }
        for n in 106..=120 {
            assert_eq!(show(&mut f, Some(&mut s), n, false).0, bars_at(n + 1));
        }

        let (mut f, _) = opened(false);
        for n in 0..=98 {
            show(&mut f, None, n, false);
        }
        assert_eq!(show(&mut f, None, 99, true).0, 0);
        assert_eq!(show(&mut f, None, 100, true), (140, Some(Why::Still), Ask::Still(2)));
        assert_eq!(show(&mut f, None, 99, true), (0, Some(Why::Still), Ask::Still(3)));

        let (mut f, _) = opened(false);
        let (mut zoom, window, mut sent) = (CropZoom::default(), (2000, 837), Vec::new());
        for n in 0..140 {
            f.frame(1, SIZES, n as f64 * F, false, F, Some(rect(bars_at(n + 1))), None, false);
            let target = zoom_for(f.tracker.bars(1), HD, HD, window, false);
            if let Some(z) = zoom.next(1, window, target, f.tracker.changed().is_some()) {
                sent.push((n, z, f.tracker.changed()));
            }
        }
        assert!(sent.len() == 2 && sent[1].1 > 0.0 && sent[1].2.is_some());
    }

    #[test]
    fn seeks_holds_and_jumps() {
        let (mut f, mut s) = opened(true);
        for n in 0..=10 {
            show(&mut f, Some(&mut s), n, false);
        }
        assert_eq!(show(&mut f, Some(&mut s), 300, false), (140, Some(Why::Known), Ask::Nothing));
        assert_eq!(show(&mut f, Some(&mut s), 50, false), (0, Some(Why::Known), Ask::Nothing));
        let Ask::Hold(shot) = f.frame(1, SIZES, 2000.0 * F, false, F, Some(rect(140)), Some(&mut s), true) else {
            panic!("expected Hold");
        };
        assert!(f.holding() && f.shot(1, SIZES, Some(shot), None, ours(140), Some(&mut s)));
        assert_eq!((f.tracker.bars(1).0, f.holding()), (140, false));

        let (mut f, _) = opened(false);
        show(&mut f, None, 10, false);
        assert_eq!(show(&mut f, None, 2000, false).2, Ask::Nothing);

        let (mut f, mut s) = opened(true);
        show(&mut f, Some(&mut s), 10, false);
        assert!(matches!(f.frame(1, SIZES, 2000.0 * F, false, F, None, Some(&mut s), true), Ask::Hold(_)));
        assert!(f.give_up() && !f.holding());

        let mut j = Jumps::default();
        assert_eq!(j.frame(10.0), (true, None));
        for (pts, want) in [(10.04, false), (11.0, false), (11.04, false)] {
            assert_eq!(j.frame(pts).0, want);
        }
        j.seeking(true);
        j.seeking(false);
        assert_eq!((j.frame(300.0).0, j.frame(300.04).0), (true, false));
        j.seeking(true);
        assert!(j.frame(500.0).0);
        j.seeking(false);
        for (pts, want) in [(500.04, true), (500.08, false), (400.0, true), (400.04, false), (403.0, true)] {
            assert_eq!(j.frame(pts).0, want);
        }
        j.reset();
        assert!(j.frame(0.0).0);
    }
}
