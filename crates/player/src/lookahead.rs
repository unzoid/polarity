//! Autocrop lookahead: turns ahead-of-playhead keyframe readings into scheduled
//! bar changes ([`Schedule`]), exact cut searches ([`CutSearch`]), and a per-pts [`Timeline`].

use std::collections::VecDeque;

use crate::bars::Measured;
use crate::crop::{area_ok, axis_dim, even_slack, rect_bars, valid_rect, Rect, EDGE_SLACK};

/// How far ahead of the playhead the lookahead reads (seconds).
pub const AHEAD_SECS: f64 = 60.0;
/// Maximum pts difference (seconds) still treated as the same frame.
pub const PTS_SLACK: f64 = 0.005;

/// Bar change due at `pts` (`None` on an axis = unchanged; `after == Some(pts)` = exact cut).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Change {
    pub pts: f64,
    pub bars: [Option<i64>; 2],
    pub after: Option<f64>,
}

impl Change {
    pub fn exact(&self) -> bool {
        self.after == Some(self.pts)
    }
}

/// Read bar spans by pts, kept across seeks for immediate restore on seek/step.
#[derive(Debug, Default, Clone)]
pub struct Timeline {
    spans: Vec<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    from: f64,
    to: f64,
    bars: (i64, i64),
}

const SPANS: usize = 8192;

impl Timeline {
    pub fn insert(&mut self, from: f64, to: f64, bars: (i64, i64)) {
        if let Some(last) = self.spans.last_mut() {
            if last.bars == bars && from <= last.to + PTS_SLACK && to >= last.from - PTS_SLACK {
                (last.from, last.to) = (last.from.min(from), last.to.max(to));
                return;
            }
        }
        if self.spans.len() == SPANS {
            self.spans.remove(0);
        }
        self.spans.push(Span { from, to, bars });
    }

    pub fn bars_at(&self, pts: f64) -> Option<(i64, i64)> {
        self.spans.iter().rev().find(|s| pts >= s.from - PTS_SLACK && pts <= s.to + PTS_SLACK).map(|s| s.bars)
    }
}

fn same_bars(a: (i64, i64), b: (i64, i64)) -> bool {
    (a.0 - b.0).abs() <= EDGE_SLACK && (a.1 - b.1).abs() <= EDGE_SLACK
}

/// Binary search for the exact cut frame between two keyframes (or spot-check between matching ones).
#[derive(Debug, Clone, PartialEq)]
pub struct CutSearch {
    pub old: (f64, (i64, i64)),
    pub new: (f64, (i64, i64)),
    pub from: f64,
    pub to: f64,
    floor: f64,
    ceil: f64,
    reads: u32,
    failed: bool,
    checking: bool,
}

const SEARCH_READS: u32 = 16;
pub const CHECK_AFTER: f64 = 1.0;

impl CutSearch {
    pub fn new(old: (f64, (i64, i64)), new: (f64, (i64, i64))) -> Self {
        CutSearch {
            old,
            new,
            from: old.0,
            to: new.0,
            floor: old.0,
            ceil: new.0,
            reads: 0,
            failed: false,
            checking: false,
        }
    }

    pub fn check(from: f64, to: f64, bars: (i64, i64)) -> Self {
        CutSearch { checking: true, ..CutSearch::new((from, bars), (to, bars)) }
    }

    pub fn next(&self, frame: f64) -> Option<f64> {
        if self.checking {
            return (self.reads == 0 && self.to - self.from > CHECK_AFTER + frame).then_some(self.from + CHECK_AFTER);
        }
        if self.failed || self.reads >= SEARCH_READS || self.found(frame) {
            return None;
        }
        Some((self.floor + self.ceil) / 2.0)
    }

    fn split(&mut self, at: f64, pts: f64, other: (i64, i64)) -> CutSearch {
        let mut rest = CutSearch::new((pts, other), self.new);
        (rest.to, rest.floor) = (self.to, pts.max(at));
        (self.new, self.to, self.ceil) = ((pts, other), pts, pts.min(at));
        rest
    }

    pub fn read(&mut self, at: f64, pts: f64, bars: FrameBars) -> Option<CutSearch> {
        self.reads += 1;
        if self.checking {
            let inside = pts > self.old.0 + PTS_SLACK && pts < self.new.0 - PTS_SLACK;
            let Some(Some(other)) = bars.filter(|_| inside) else { return None };
            if same_bars(other, self.old.1) {
                return None;
            }
            self.checking = false;
            return Some(self.split(at, pts, other));
        }
        if pts <= self.old.0 + PTS_SLACK {
            self.floor = self.floor.max(at);
        } else if pts >= self.new.0 - PTS_SLACK {
            self.ceil = self.ceil.min(at);
        } else {
            match bars {
                Some(Some(b)) if same_bars(b, self.old.1) => (self.old.0, self.floor) = (pts, pts.max(at)),
                Some(Some(b)) if !same_bars(b, self.new.1) => return Some(self.split(at, pts, b)),
                Some(_) => (self.new.0, self.ceil) = (pts, pts.min(at)),
                None => self.failed = true,
            }
        }
        None
    }

    pub fn cut(&self, frame: f64) -> Option<f64> {
        (!self.failed && !self.checking && self.found(frame)).then_some(self.new.0)
    }

    fn found(&self, frame: f64) -> bool {
        self.new.0 - self.old.0 <= frame * 1.5 || self.ceil - self.floor < frame * 0.5
    }
}

type FrameBars = Option<Option<(i64, i64)>>;

#[derive(Debug, Clone, Copy)]
struct Run {
    bars: i64,
    from: f64,
    confirmed: bool,
    after: Option<f64>,
    first: bool,
}

/// Upcoming bar changes, cut searches, and frame timeline fed by ahead-of-playhead keyframes.
#[derive(Debug, Default)]
pub struct Schedule {
    load: u64,
    full: (i64, i64),
    runs: [Option<Run>; 2],
    seen: [Option<f64>; 2],
    last: [Option<i64>; 2],
    live: Option<Option<Rect>>,
    due: VecDeque<Change>,
    read: Option<f64>,
    shown: Option<f64>,
    past: Vec<Change>,
    timeline: Timeline,
    last_key: Option<(f64, FrameBars)>,
    searches: VecDeque<CutSearch>,
    /// True once keyframes have actually shown differing bar sizes in this load;
    /// single-aspect videos skip `CutSearch::check` on agreeing pairs so a 3rd
    /// software-decoding mpv process is never spawned unnecessarily.
    mixed_aspect: bool,
    wanted: Vec<f64>,
}

impl Schedule {
    pub fn new(load: u64, full: (i64, i64), bars: (i64, i64)) -> Self {
        Schedule { load, full, last: [Some(bars.0), Some(bars.1)], ..Default::default() }
    }

    pub fn restart(&mut self) {
        (self.runs, self.seen, self.due, self.read, self.shown, self.live) =
            ([None; 2], [None; 2], VecDeque::new(), None, None, None);
        (self.past, self.last_key, self.searches) = (Vec::new(), None, VecDeque::new());
    }

    pub fn rewind(&mut self, load: u64, pts: f64) {
        if load != self.load || self.shown.is_none_or(|s| pts >= s - PTS_SLACK) {
            return;
        }
        let again: Vec<Change> = self.past.iter().filter(|c| c.pts > pts + PTS_SLACK).copied().collect();
        self.past.retain(|c| c.pts <= pts + PTS_SLACK);
        for c in again.into_iter().rev() {
            let at = self.due.iter().position(|d| d.pts > c.pts + PTS_SLACK).unwrap_or(self.due.len());
            if !self.due.iter().any(|d| (d.pts - c.pts).abs() <= PTS_SLACK) {
                self.due.insert(at, c);
            }
        }
        self.shown = Some(pts);
    }

    pub fn bars_at(&self, load: u64, pts: f64) -> Option<(i64, i64)> {
        (load == self.load).then(|| self.timeline.bars_at(pts)).flatten()
    }

    pub fn frame_bars(&self, measured: Option<Measured>) -> FrameBars {
        let Some(m) = measured else { return Some(None) };
        match self.readings(m) {
            [Some((v, cv)), Some((h, ch))] if (v == 0 || cv) && (h == 0 || ch) => Some(Some((v, h))),
            _ => None,
        }
    }

    pub fn push_search(&mut self, load: u64, search: CutSearch) {
        if load == self.load {
            self.searches.push_front(search);
        }
    }

    pub fn take_search(&mut self, load: u64) -> Option<CutSearch> {
        (load == self.load).then(|| self.searches.pop_front()).flatten()
    }

    pub fn searched(&mut self, load: u64, search: &CutSearch, frame: f64) {
        let Some(cut) = search.cut(frame).filter(|_| load == self.load) else { return };
        self.timeline.insert(search.from, search.old.0, search.old.1);
        self.timeline.insert(cut, search.to, search.new.1);
        let keyframe = self.due.iter().position(|c| (c.pts - search.to).abs() <= PTS_SLACK);
        let c = match keyframe.and_then(|at| self.due.remove(at)) {
            Some(mut c) => {
                (c.pts, c.after) = (cut, Some(cut));
                c
            }
            None if self.shown.is_none_or(|s| cut > s + PTS_SLACK) => {
                let (old, new) = (search.old.1, search.new.1);
                let axis = |o: i64, n: i64| ((o - n).abs() > EDGE_SLACK).then_some(n);
                Change { pts: cut, bars: [axis(old.0, new.0), axis(old.1, new.1)], after: Some(cut) }
            }
            None => return,
        };
        let at = self.due.iter().position(|d| d.pts > cut).unwrap_or(self.due.len());
        self.due.insert(at, c);
    }

    pub fn want(&mut self, load: u64, frames: &[f64]) {
        if load == self.load {
            self.wanted = frames.iter().copied().filter(|&p| self.timeline.bars_at(p).is_none()).collect();
        }
    }

    pub fn take_wanted(&mut self, load: u64) -> Option<f64> {
        (load == self.load && !self.wanted.is_empty()).then(|| self.wanted.remove(0))
    }

    pub fn frame(&mut self, load: u64, pts: f64, measured: Option<Measured>) {
        if let Some(Some(bars)) = self.frame_bars(measured).filter(|_| load == self.load) {
            self.timeline.insert(pts, pts, bars);
        }
    }

    pub fn read_to(&self) -> Option<f64> {
        self.read
    }

    pub fn wants_more(&self, playhead: f64) -> bool {
        self.read.is_none_or(|r| r < playhead + AHEAD_SECS)
    }

    pub fn pending(&self) -> impl Iterator<Item = &Change> {
        self.due.iter()
    }

    pub fn keyframe(&mut self, load: u64, pts: f64, measured: Option<Measured>) {
        if load != self.load || self.read.is_some_and(|r| pts <= r + PTS_SLACK) {
            return;
        }
        self.read = Some(pts);
        let bars = self.frame_bars(measured);
        if let Some(Some(b)) = bars {
            self.timeline.insert(pts, pts, b);
        }
        if let (Some((last, Some(Some(old)))), Some(Some(new))) = (self.last_key, bars) {
            if same_bars(old, new) {
                self.timeline.insert(last, pts, new);
                if self.mixed_aspect {
                    self.searches.push_back(CutSearch::check(last, pts, new));
                }
            } else {
                self.mixed_aspect = true;
                self.searches.push_back(CutSearch::new((last, old), (pts, new)));
            }
        }
        self.last_key = Some((pts, bars));
        let Some(m) = measured else { return };
        for (axis, reading) in self.readings(m).into_iter().enumerate() {
            let Some((bars, crisp)) = reading else { continue };
            let after = self.seen[axis].replace(pts);
            match &mut self.runs[axis] {
                Some(run) if (run.bars - bars).abs() <= EDGE_SLACK => {
                    let (from, bars, first) = (run.from, run.bars.min(bars), run.first);
                    if !run.confirmed {
                        run.confirmed = true;
                        let earlier = run.after;
                        self.schedule(axis, from, bars, earlier, first);
                    }
                    self.schedule(axis, pts, bars, after, false);
                }
                run => {
                    let first = run.is_none();
                    *run = Some(Run { bars, from: pts, confirmed: crisp, after, first });
                    if crisp {
                        self.schedule(axis, pts, bars, after, first);
                    }
                }
            }
        }
    }

    pub fn take(&mut self, load: u64, pts: f64) -> Option<Change> {
        if load != self.load {
            return None;
        }
        let shown = self.shown.replace(pts);
        let mut now = None;
        while let Some(c) = self.due.front().copied().filter(|c| c.pts <= pts + PTS_SLACK) {
            if shown.is_none_or(|s| c.pts > s + PTS_SLACK) {
                now = Some(c);
            }
            self.due.pop_front();
            self.past.push(c);
        }
        if self.past.len() > SPANS {
            self.past.drain(..self.past.len() - SPANS);
        }
        now
    }

    pub fn found(&mut self, load: u64, pts: f64, live: Option<Rect>) -> Option<Change> {
        let before = self.live.replace(live).flatten();
        let c = *self.due.front().filter(|_| load == self.load)?;
        let after = c.after?;
        if pts <= after + PTS_SLACK || pts >= c.pts - PTS_SLACK {
            return None;
        }
        let shows = |r: Option<Rect>| {
            let Some(r) = r else { return false };
            let reading = self.readings(Measured { rect: r, crisp: [false; 4] });
            (0..2).all(|axis| {
                c.bars[axis].is_none_or(|b| reading[axis].is_some_and(|(live, _)| (live - b).abs() <= EDGE_SLACK))
            })
        };
        let c = (shows(live) && !shows(before)).then(|| self.due.pop_front()).flatten()?;
        self.past.push(c);
        Some(c)
    }

    fn readings(&self, m: Measured) -> [Option<(i64, bool)>; 2] {
        if !valid_rect(m.rect, self.full) {
            return [None; 2];
        }
        let edges = rect_bars(m.rect, self.full);
        let axis = |axis: usize| {
            let dim = axis_dim(self.full, axis);
            let (a, b) = (edges[2 * axis], edges[2 * axis + 1]);
            if a.max(b) * 100 < dim {
                return Some((0, true));
            }
            ((a - b).abs() <= even_slack(dim) && a.min(b) * 100 >= dim)
                .then_some((a.min(b), m.crisp[2 * axis] && m.crisp[2 * axis + 1]))
        };
        let both = [axis(0), axis(1)];
        let bars = (both[0].map_or(0, |b| b.0), both[1].map_or(0, |b| b.0));
        if area_ok(self.full, bars) {
            both
        } else {
            [None; 2]
        }
    }

    fn schedule(&mut self, axis: usize, pts: f64, bars: i64, after: Option<f64>, first: bool) {
        if first && self.last[axis].is_some_and(|l| (l - bars).abs() <= EDGE_SLACK) {
            return;
        }
        self.last[axis] = Some(bars);
        let at = self.due.iter().position(|c| c.pts > pts - PTS_SLACK).unwrap_or(self.due.len());
        match self.due.get_mut(at).filter(|c| (c.pts - pts).abs() <= PTS_SLACK) {
            Some(c) => {
                c.bars[axis] = Some(bars);
                c.after = c.after.zip(after).map(|(a, b)| a.max(b));
            }
            None => {
                let mut c = Change { pts, bars: [None; 2], after };
                c.bars[axis] = Some(bars);
                self.due.insert(at, c);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crop::{CropTracker, Rect, Why};
    use crate::test_util::{crisp_v, measured_v as bars, rect_v, resolve_searches, FPS24, FULL, HD, SCOPE};

    fn run_queue(mut queue: Vec<CutSearch>, truth: impl Fn(usize) -> FrameBars) -> Vec<(usize, (i64, i64))> {
        let mut cuts = Vec::new();
        while let Some(mut s) = queue.pop() {
            while let Some(at) = s.next(FPS24) {
                let n = (at / FPS24 + 1e-9).floor() as usize;
                queue.extend(s.read(at, n as f64 * FPS24, truth(n)));
            }
            if let Some(c) = s.cut(FPS24) {
                cuts.push(((c / FPS24).round() as usize, s.new.1));
            }
        }
        cuts.sort();
        cuts
    }

    fn search(s: &mut CutSearch, cut: usize, (v, w): (i64, i64), floor: bool) -> usize {
        let mut reads = 0;
        while let Some(at) = s.next(FPS24) {
            let n = if floor { (at / FPS24 + 1e-9).floor() } else { (at / FPS24 - 1e-9).ceil() } as usize;
            assert_eq!(s.read(at, n as f64 * FPS24, Some(Some((if n < cut { v } else { w }, 0)))), None);
            reads += 1;
        }
        reads
    }

    #[test]
    fn schedule_keyframe_confirmation_filtering_and_axes() {
        let mut s = Schedule::new(1, HD, (0, 0));
        s.keyframe(1, 2.0, bars(0, false));
        s.keyframe(1, 4.5, bars(140, true));
        let at = Change { pts: 4.5, bars: [Some(140), Some(0)], after: Some(2.0) };
        assert_eq!(s.pending().collect::<Vec<_>>(), [&at]);
        assert_eq!((s.take(1, 4.4583), s.take(1, 4.5), s.take(1, 4.5417)), (None, Some(at), None));

        // Unclear bars wait for confirmation; re-reads are also scheduled.
        let mut s = Schedule::new(1, HD, (0, 0));
        s.keyframe(1, 4.5, bars(142, false));
        assert_eq!(s.pending().count(), 0);
        s.keyframe(1, 6.0, None);
        s.keyframe(1, 8.0, bars(140, false));
        assert_eq!(s.pending().next(), Some(&Change { pts: 4.5, bars: [Some(140), None], after: None }));
        s.keyframe(1, 10.0, bars(140, true));
        assert_eq!(
            s.pending().map(|c| (c.pts, c.bars[0], c.after)).collect::<Vec<_>>(),
            [(4.5, Some(140), None), (8.0, Some(140), Some(4.5)), (10.0, Some(140), Some(8.0))]
        );

        // Known bars, uneven, too-small, out-of-order, and foreign loads schedule nothing new.
        let mut s = Schedule::new(1, HD, (140, 0));
        let uneven = Some(Measured { rect: Rect { w: 1920, h: 700, x: 0, y: 300 }, crisp: [true; 4] });
        for (load, pts, m) in [
            (1, 1.0, bars(140, true)),
            (1, 2.0, uneven),
            (1, 3.0, uneven),
            (1, 4.0, bars(400, true)),
            (1, 0.5, bars(0, true)),
            (2, 5.0, bars(0, true)),
        ] {
            s.keyframe(load, pts, m);
        }
        assert!(s.pending().all(|c| c.bars == [None, Some(0)]), "{:?}", s.pending().collect::<Vec<_>>());

        // Back to full frame and both axes on one cut.
        let mut s = Schedule::new(1, HD, (140, 0));
        s.keyframe(1, 3.0, bars(0, false));
        s.keyframe(1, 7.0, Some(Measured { rect: Rect { w: 1440, h: 800, x: 240, y: 140 }, crisp: [true; 4] }));
        assert_eq!(
            s.pending().copied().collect::<Vec<_>>(),
            [
                Change { pts: 3.0, bars: [Some(0), None], after: None },
                Change { pts: 7.0, bars: [Some(140), Some(240)], after: Some(3.0) }
            ]
        );
    }

    #[test]
    fn schedule_past_drop_seek_restart_and_live_window_found() {
        let mut s = Schedule::new(1, HD, (0, 0));
        s.take(1, 4.0);
        s.take(1, 5.0);
        s.keyframe(1, 4.5, bars(140, false));
        s.keyframe(1, 8.0, bars(140, false));
        assert_eq!(s.pending().map(|c| c.pts).collect::<Vec<_>>(), [4.5, 8.0]);
        assert_eq!(s.take(1, 5.0417), None);
        assert_eq!(s.pending().map(|c| c.pts).collect::<Vec<_>>(), [8.0]);

        let mut s = Schedule::new(1, HD, (0, 0));
        s.keyframe(1, 30.0, bars(140, true));
        assert!(s.wants_more(0.0));
        s.keyframe(1, 61.0, bars(140, true));
        assert!(!s.wants_more(0.5));
        s.restart();
        assert_eq!((s.pending().count(), s.read_to()), (0, None));
        s.keyframe(1, 20.0, bars(140, true));
        assert_eq!(s.pending().count(), 0);
        s.keyframe(1, 25.0, bars(0, true));
        assert_eq!(s.take(1, 25.0), Some(Change { pts: 25.0, bars: [Some(0), Some(0)], after: Some(20.0) }));

        let mut s = Schedule::new(1, HD, (0, 0));
        s.keyframe(1, 0.0, bars(0, true));
        s.keyframe(1, 10.0, bars(140, true));
        assert_eq!((s.take(1, 0.0), s.found(1, 0.0, Some(SCOPE)), s.take(1, 3.0)), (None, None, None));
        for live in [Some(FULL), None, Some(rect_v(190))] {
            assert_eq!(s.found(1, 3.0, live), None);
        }
        let at = Change { pts: 10.0, bars: [Some(140), Some(0)], after: Some(0.0) };
        assert_eq!((s.found(1, 3.0417, Some(SCOPE)), s.take(1, 10.0)), (Some(at), None));
        s.restart();
        s.keyframe(1, 20.0, bars(0, true));
        assert_eq!((s.found(1, 19.0, Some(FULL)), s.take(1, 20.0).map(|c| c.after)), (None, Some(None)));
    }

    #[test]
    fn cut_search_and_timeline_exact_cuts() {
        for floor in [true, false] {
            for cut in [1, 2, 3, 100, 239, 240] {
                let mut s = CutSearch::new((0.0, (0, 0)), (240.0 * FPS24, (140, 0)));
                let reads = search(&mut s, cut, (0, 140), floor);
                assert_eq!(s.cut(FPS24).map(|c| (c / FPS24).round() as usize), Some(cut));
                assert!(reads <= 10);
            }
        }
        let adj = CutSearch::new((1.0, (0, 0)), (1.0 + FPS24, (140, 0)));
        assert_eq!((adj.next(FPS24), adj.cut(FPS24)), (None, Some(1.0 + FPS24)));
        let mut fail = CutSearch::new((0.0, (0, 0)), (10.0, (140, 0)));
        let at = fail.next(FPS24).unwrap();
        fail.read(at, 5.0, None);
        assert_eq!((fail.next(FPS24), fail.cut(FPS24)), (None, None));

        let mid = |n| {
            Some(Some(match n {
                0..=59 => (0, 0),
                60..=129 => (100, 0),
                _ => (140, 0),
            }))
        };
        assert_eq!(
            run_queue(vec![CutSearch::new((0.0, (0, 0)), (240.0 * FPS24, (140, 0)))], mid),
            [(60, (100, 0)), (130, (140, 0))]
        );
        let chk = |n| Some(Some(if (10..100).contains(&n) { (140, 0) } else { (0, 0) }));
        assert_eq!(run_queue(vec![CutSearch::check(0.0, 240.0 * FPS24, (0, 0))], chk), [(10, (140, 0)), (100, (0, 0))]);
        let blk = |n| match n {
            0..=99 => Some(Some((0, 0))),
            100..=110 => Some(None),
            _ => Some(Some((140, 0))),
        };
        assert_eq!(run_queue(vec![CutSearch::new((0.0, (0, 0)), (240.0 * FPS24, (140, 0)))], blk), [(100, (140, 0))]);

        let mut s = Schedule::new(1, HD, (0, 0));
        s.keyframe(1, 0.0, bars(0, false));
        s.keyframe(1, 240.0 * FPS24, bars(140, true));
        s.keyframe(1, 480.0 * FPS24, bars(140, true));
        assert_eq!(
            (s.bars_at(1, 300.0 * FPS24), s.bars_at(1, 0.0), s.bars_at(1, 100.0 * FPS24), s.bars_at(2, 300.0 * FPS24)),
            (Some((140, 0)), Some((0, 0)), None, None)
        );
        let (mut srch, mut check) = (s.take_search(1).unwrap(), s.take_search(1).unwrap());
        assert_eq!((check.next(FPS24), s.take_search(1)), (Some(240.0 * FPS24 + CHECK_AFTER), None));
        assert_eq!(check.read(11.0, 11.0, Some(Some((140, 0)))), None);
        assert_eq!((check.next(FPS24), check.cut(FPS24)), (None, None));
        search(&mut srch, 100, (0, 140), true);
        s.searched(1, &srch, FPS24);
        assert_eq!(
            (s.bars_at(1, 99.0 * FPS24), s.bars_at(1, 100.0 * FPS24), s.bars_at(1, 239.0 * FPS24)),
            (Some((0, 0)), Some((140, 0)), Some((140, 0)))
        );
        assert_eq!(s.take(1, 99.0 * FPS24), None);
        let c = s.take(1, 100.0 * FPS24).unwrap();
        assert!((c.pts - 100.0 * FPS24).abs() < 1e-9 && c.exact() && c.bars[0] == Some(140));
        assert_eq!(s.found(1, 100.0 * FPS24, None), None);
        s.rewind(1, 99.0 * FPS24);
        assert_eq!(s.take(1, 100.0 * FPS24).map(|c| c.exact()), Some(true));
        s.want(1, &[1000.0 * FPS24, 100.0 * FPS24]);
        assert_eq!((s.take_wanted(1), s.take_wanted(1)), (Some(1000.0 * FPS24), None));
        s.frame(1, 1000.0 * FPS24, bars(140, true));
        s.frame(1, 1001.0 * FPS24, bars(140, false));
        assert_eq!((s.bars_at(1, 1000.0 * FPS24), s.bars_at(1, 1001.0 * FPS24)), (Some((140, 0)), None));
    }

    #[derive(Clone, Copy)]
    enum Gop {
        Encoder,
        EveryOtherCut,
    }

    fn episode(gop: Gop) -> (Vec<i64>, Vec<bool>, Vec<usize>) {
        let mut seed = 7u32;
        let mut rnd = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        let (mut frames, mut cuts, mut b) = (Vec::new(), Vec::new(), 0);
        for shot in 0..120 {
            if shot > 0 {
                cuts.push(frames.len());
                b = [0, 140, 100].into_iter().filter(|&x| x != b).nth(rnd(2) as usize).unwrap();
            }
            let len = if shot % 8 == 7 { 8 + rnd(13) } else { 40 + rnd(161) } as usize;
            frames.extend(std::iter::repeat_n(b, len));
        }
        let (mut key, mut last) = (vec![false; frames.len()], 0);
        for (i, k) in key.iter_mut().enumerate() {
            let cut = cuts.iter().position(|&c| c == i);
            let on_cut = match gop {
                Gop::Encoder => cut.is_some() && i - last >= 24,
                Gop::EveryOtherCut => cut.is_some_and(|n| n % 2 == 1),
            };
            if i == 0 || on_cut || i - last >= 250 {
                (*k, last) = (true, i);
            }
        }
        (frames, key, cuts)
    }

    fn landed_on_cut(gop: Gop, lookahead: bool, exact: bool) -> f64 {
        use crate::sampler::{Feed, Sampler, Sampling};
        let (frames, key, cuts) = episode(gop);
        let mut t = CropTracker::default();
        t.open(1, HD, (0, 0));
        let (mut s, mut sampler) = (Schedule::new(1, HD, (0, 0)), Sampler::new(Sampling::AroundChanges));
        let (mut read, mut shot, mut on_cut) = (0, None::<(usize, i64)>, Vec::new());
        for (i, &b) in frames.iter().enumerate() {
            let pts = i as f64 * FPS24;
            while lookahead && read < frames.len() && (read as f64 * FPS24) < pts + AHEAD_SECS {
                if key[read] {
                    s.keyframe(1, read as f64 * FPS24, crisp_v(frames[read]));
                }
                read += 1;
            }
            if exact {
                resolve_searches(&mut s, |n| crisp_v(frames[n]));
            }
            let live = Some(rect_v(b));
            if let Some((c, why)) =
                s.take(1, pts).map(|c| (c, Why::Keyframe)).or(s.found(1, pts, live).map(|c| (c, Why::Window)))
            {
                t.cut(1, HD, c.bars, why);
            }
            if let Some((_, sb)) = shot.filter(|(at, _)| *at == i) {
                sampler.measured(None, crisp_v(sb));
                shot = None;
            }
            match sampler.frame(live, t.following()) {
                Feed::Cropdetect(r) => t.update(1, HD, HD, r),
                Feed::Measured(m) => t.update_late(1, HD, HD, m),
                Feed::Wait => t.update(1, HD, HD, None),
            }
            if sampler.wants_shot() && shot.is_none() {
                shot = Some((i + 2, b));
            }
            if cuts.contains(&i) {
                on_cut.push(t.bars(1).0 == b && t.on_cut());
            }
        }
        on_cut.iter().filter(|&&l| l).count() as f64 / on_cut.len() as f64
    }

    #[test]
    fn with_the_lookahead_changes_land_on_their_cut() {
        let (_, key, cuts) = episode(Gop::Encoder);
        assert!(cuts.iter().filter(|&&c| !key[c]).count() * 10 >= cuts.len());
        for (gop, min_on) in [(Gop::Encoder, 0.9), (Gop::EveryOtherCut, 0.85)] {
            let (on, off) = (landed_on_cut(gop, true, false), landed_on_cut(gop, false, false));
            assert!(on >= min_on && off < on - 0.3, "on={on} off={off}");
        }
        let exact = (landed_on_cut(Gop::Encoder, true, true), landed_on_cut(Gop::EveryOtherCut, true, true));
        assert!(exact.0 >= 0.99 && exact.1 >= 0.9, "{exact:?}");
    }

    #[test]
    fn tracker_and_schedule_cut_interactions() {
        let step = |t: &mut CropTracker, s: &mut Schedule, pts: f64, live: Option<Measured>| {
            if let Some(c) = s.take(1, pts) {
                t.cut(1, HD, c.bars, Why::Keyframe);
            }
            t.update_measured(1, HD, HD, live);
            (t.bars(1), t.on_cut())
        };
        let fresh = || {
            let mut t = CropTracker::default();
            t.open(1, HD, (0, 0));
            (t, Schedule::new(1, HD, (0, 0)))
        };
        let (mut t, mut s) = fresh();
        s.keyframe(1, 4.0, bars(170, false));
        s.keyframe(1, 6.0, bars(170, false));
        assert_eq!(step(&mut t, &mut s, 4.0 - FPS24, bars(0, false)), ((0, 0), false));
        assert_eq!(step(&mut t, &mut s, 4.0, bars(170, false)), ((170, 0), true));
        assert_eq!(step(&mut t, &mut s, 4.0 + FPS24, bars(170, false)), ((170, 0), false));
        s.keyframe(1, 9.0, bars(0, true));
        step(&mut t, &mut s, 9.0 - FPS24, bars(170, false));
        assert_eq!(step(&mut t, &mut s, 9.0, None), ((0, 0), true));

        let (mut t, mut s) = fresh();
        s.keyframe(1, 4.0, bars(140, true));
        assert_eq!(step(&mut t, &mut s, 4.0, bars(0, false)), ((0, 0), true));

        let (mut t, mut s) = fresh();
        s.keyframe(1, 4.0, bars(170, false));
        s.keyframe(1, 6.0, bars(170, false));
        step(&mut t, &mut s, 4.0 - 2.0 * FPS24, bars(170, false));
        step(&mut t, &mut s, 4.0 - FPS24, bars(170, false));
        assert_eq!(step(&mut t, &mut s, 4.0, bars(170, false)), ((0, 0), false));
    }

    #[test]
    fn single_aspect_agreeing_keyframes_do_not_enqueue_exact_checks() {
        let f = 1.0 / 24.0;
        let mut s = Schedule::new(1, HD, (140, 0));
        s.keyframe(1, 0.0, bars(140, true));
        s.keyframe(1, 240.0 * f, bars(140, true));
        s.keyframe(1, 480.0 * f, bars(140, true));
        assert_eq!(s.take_search(1), None, "constant-aspect film should not spawn exact CutSearch::check");
        assert_eq!(s.bars_at(1, 300.0 * f), Some((140, 0)));
    }
}
