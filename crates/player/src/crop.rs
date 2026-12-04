//! Autocrop: which black bars to remove, and the zoom that removes them.

use std::collections::VecDeque;

use serde_json::Value;

use crate::bars::Measured;

/// Per-frame cropdetect filter (`reset=1`: stateless; [`CropTracker`] tracks history).
pub const CROPDETECT: &str = "@autocrop:lavfi=[cropdetect=limit=0.09:round=2:reset=1]";
/// Lower threshold for HDR (PQ/HLG) where dark picture sits nearer black.
pub const CROPDETECT_HDR: &str = "@autocrop:lavfi=[cropdetect=limit=0.07:round=2:reset=1]";

/// The cropdetect filter for video with this `video-params/gamma`.
pub fn cropdetect_for(gamma: Option<&str>) -> &'static str {
    match gamma {
        Some("pq" | "hlg") => CROPDETECT_HDR,
        _ => CROPDETECT,
    }
}

/// cropdetect's reading from `vf-metadata/autocrop`.
pub fn cropdetect_reading(meta: &Value) -> Option<Rect> {
    let num =
        |k: &str| meta.get(format!("lavfi.cropdetect.{k}")).and_then(Value::as_str).and_then(|v| v.parse::<i64>().ok());
    Some(Rect { w: num("w")?, h: num("h")?, x: num("x")?, y: num("y")? })
}

/// Whether `zoom` is worth sending after `sent` (>=1% size change, or back to 0).
pub fn zoom_changed(sent: Option<(u64, f64)>, load: u64, zoom: f64) -> bool {
    match sent {
        Some((l, s)) if l == load => {
            if zoom == 0.0 {
                s != 0.0
            } else {
                ((zoom - s) * std::f64::consts::LN_2).abs() >= 0.01
            }
        }
        _ => true,
    }
}

/// `video-zoom` (log2 scale) that makes the picture inside `bars` fill the window.
pub fn zoom_for(
    (v, h): (i64, i64),
    (w, hgt): (i64, i64),
    (dw, dh): (i64, i64),
    (win_w, win_h): (i64, i64),
    fill: bool,
) -> f64 {
    if v <= 0 && h <= 0 {
        return 0.0;
    }
    let (sx, sy) = (dw as f64 / w as f64, dh as f64 / hgt as f64);
    let scale = |pw: f64, ph: f64| {
        let (x, y) = (win_w as f64 / pw, win_h as f64 / ph);
        if fill {
            x.max(y)
        } else {
            x.min(y)
        }
    };
    let full = scale(dw as f64, dh as f64);
    let picture = scale((w - 2 * h) as f64 * sx, (hgt - 2 * v) as f64 * sy);
    (picture / full).log2().max(0.0)
}

/// Frame-by-frame `video-zoom` emitter: jumps on every bar/load/window change, skips <1% drift.
#[derive(Debug, Clone, Default)]
pub struct CropZoom {
    load: Option<u64>,
    window: (i64, i64),
    sent: Option<f64>,
}

impl CropZoom {
    pub fn next(&mut self, load: u64, window: (i64, i64), target: f64, changed: bool) -> Option<f64> {
        let fresh = self.load != Some(load) || self.window != window;
        (self.load, self.window) = (Some(load), window);
        let worth = match self.sent {
            None => true,
            Some(s) if fresh || changed => (s - target).abs() >= 1e-6,
            Some(s) => zoom_changed(Some((load, s)), load, target),
        };
        worth.then(|| {
            self.sent = Some(target);
            target
        })
    }

    pub fn unsent(&mut self) {
        self.sent = None;
    }
}

/// A picture area in video pixels, as cropdetect reports it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub w: i64,
    pub h: i64,
    pub x: i64,
    pub y: i64,
}

const CROP_HISTORY: usize = 12;
pub const LEAD_FRAMES: i64 = 4;
const KNOWN_FRAMES: usize = 2;
const COMMON_FRAMES: usize = 4;
pub(crate) const EDGE_SLACK: i64 = 4;
const STATIC_LOCK_FRAMES: usize = 6;
const STATIC_LOCK_DEADZONE: i64 = 6;
const COMMON_ASPECTS: &[f64] = &[1.33, 1.37, 1.43, 1.5, 1.66, 1.78, 1.85, 1.9, 2.0, 2.2, 2.35, 2.39, 2.4, 2.55, 2.76];

pub const OPENING_SAMPLES: usize = 8;
pub const OPENING_AGREE: usize = 5;

pub(crate) fn even_slack(dim: i64) -> i64 {
    ((dim as f64 * 0.02).round() as i64).max(EDGE_SLACK)
}

pub(crate) fn valid_rect(r: Rect, (fw, fh): (i64, i64)) -> bool {
    r.w > 0 && r.h > 0 && r.x >= 0 && r.y >= 0 && r.x + r.w <= fw && r.y + r.h <= fh
}

pub(crate) fn rect_bars(r: Rect, (fw, fh): (i64, i64)) -> [i64; 4] {
    [r.y, fh - r.y - r.h, r.x, fw - r.x - r.w]
}

pub(crate) fn area_ok((fw, fh): (i64, i64), (v, h): (i64, i64)) -> bool {
    (fw - 2 * h) * (fh - 2 * v) * 10 >= fw * fh * 4
}

pub(crate) fn axis_dim((fw, fh): (i64, i64), axis: usize) -> i64 {
    if axis == 0 {
        fh
    } else {
        fw
    }
}

fn axis_min(bars: [i64; 4], axis: usize) -> i64 {
    bars[2 * axis].min(bars[2 * axis + 1])
}

fn crisp_axes(measured: Option<Measured>) -> [bool; 2] {
    measured.map_or([false; 2], |m| [m.crisp[0] && m.crisp[1], m.crisp[2] && m.crisp[3]])
}

/// Pre-roll probe timestamps over the opening 3 minutes from `start` (skipping first 10 s at start 0).
pub fn opening_points(duration: Option<f64>, start: f64) -> Vec<f64> {
    let Some(d) = duration.filter(|d| d.is_finite()) else {
        return Vec::new();
    };
    let from = if start > 1.0 { start } else { 10.0 };
    let to = (d - 5.0).min(from + 180.0);
    if to - from < 15.0 {
        return Vec::new();
    }
    (0..OPENING_SAMPLES).map(|i| from + (to - from) * (i as f64 + 0.5) / OPENING_SAMPLES as f64).collect()
}

/// Opening bars from pre-roll keyframe readings (>=5/8 crisp, even, agreeing within `EDGE_SLACK`).
pub fn opening_bars(full: (i64, i64), readings: &[Option<Measured>]) -> (i64, i64) {
    let need = (readings.len() * OPENING_AGREE).div_ceil(OPENING_SAMPLES).max(1);
    let axis_bars = |axis: usize| {
        let dim = axis_dim(full, axis);
        let even = even_slack(dim);
        let votes: Vec<i64> = readings
            .iter()
            .flatten()
            .filter(|m| m.crisp[2 * axis] && m.crisp[2 * axis + 1])
            .filter_map(|m| {
                let b = rect_bars(m.rect, full);
                let (s0, s1) = (b[2 * axis], b[2 * axis + 1]);
                ((s0 - s1).abs() <= even && s0.min(s1) * 100 >= dim).then_some(s0.min(s1))
            })
            .collect();
        let agree = |v: i64| votes.iter().filter(move |&&o| (o - v).abs() <= EDGE_SLACK);
        votes
            .iter()
            .filter(|&&v| agree(v).count() >= need)
            .max_by_key(|&&v| agree(v).count())
            .and_then(|&v| agree(v).min().copied())
            .unwrap_or(0)
    };
    let bars = (axis_bars(0), axis_bars(1));
    if area_ok(full, bars) {
        bars
    } else {
        (0, 0)
    }
}

/// Whether `readings` (so far, out of [`OPENING_SAMPLES`]) already guarantees a
/// final consensus (`OPENING_AGREE` agreeing crisp readings) OR makes consensus
/// impossible even if all remaining samples agreed (allowing the pre-roll probe
/// to exit early instead of blocking TTFF for remaining keyframes).
pub fn opening_decided(full: (i64, i64), readings: &[Option<Measured>]) -> bool {
    if readings.len() >= OPENING_SAMPLES {
        return true;
    }
    let remaining = OPENING_SAMPLES - readings.len();
    let (fw, fh) = full;
    let axis_state = |axis: usize| {
        let dim = if axis == 0 { fh } else { fw };
        let even = ((dim as f64 * 0.02).round() as i64).max(EDGE_SLACK);
        let votes: Vec<i64> = readings
            .iter()
            .flatten()
            .filter(|m| m.crisp[2 * axis] && m.crisp[2 * axis + 1])
            .filter_map(|m| {
                let r = m.rect;
                let (a, b) = if axis == 0 { (r.y, fh - r.y - r.h) } else { (r.x, fw - r.x - r.w) };
                ((a - b).abs() <= even && a.min(b) * 100 >= dim).then_some(a.min(b))
            })
            .collect();
        let best =
            votes.iter().map(|&v| votes.iter().filter(|&&o| (o - v).abs() <= EDGE_SLACK).count()).max().unwrap_or(0);
        // Settled with bars once >= OPENING_AGREE agree, OR settled with no bars once impossible to reach OPENING_AGREE.
        (best >= OPENING_AGREE, best + remaining < OPENING_AGREE)
    };
    let (v_won, v_lost) = axis_state(0);
    let (h_won, h_lost) = axis_state(1);
    (v_won || v_lost) && (h_won || h_lost)
}

/// Per-frame black-bar state machine (fast uncrop on reveal, held/crisp crop, animated bar follow).
#[derive(Debug, Default)]
pub struct CropTracker {
    load: u64,
    full: (i64, i64),
    recent: VecDeque<[i64; 4]>,
    crisp: [bool; 2],
    crisp_run: [usize; 2],
    follow: [bool; 2],
    static_lock: [usize; 2],
    shown: (i64, i64),
    known: [Vec<i64>; 2],
    change: Option<Why>,
    cut: Option<Why>,
}

/// Which rule changed the bars on a frame, for logging and [`CropTracker::on_cut`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Keyframe,
    Window,
    Cut,
    Follow,
    Late,
    Known,
    Still,
}

impl Why {
    pub fn describe(self) -> &'static str {
        match self {
            Why::Keyframe => "on the cut: jump (lookahead, keyframe)",
            Why::Window => "on the cut: jump (lookahead, found between keyframes)",
            Why::Cut => "on the cut: jump (this frame's reading)",
            Why::Follow => "following animated bars: frame by frame",
            Why::Late => "away from the cut: jump (a late reading)",
            Why::Known => "on the frame shown: jump (lookahead, read for this frame)",
            Why::Still => "on the frame shown: jump (paused, this frame's reading)",
        }
    }
}

impl CropTracker {
    pub fn bars(&self, load: u64) -> (i64, i64) {
        if load == self.load {
            self.shown
        } else {
            (0, 0)
        }
    }

    pub fn open(&mut self, load: u64, full: (i64, i64), bars: (i64, i64)) {
        *self = CropTracker { load, full, shown: bars, ..Default::default() };
        self.remember_known([bars.0, bars.1]);
    }

    pub fn update(&mut self, load: u64, full: (i64, i64), display: (i64, i64), reading: Option<Rect>) {
        self.feed(load, full, display, reading, [false; 2], true);
    }

    pub fn update_measured(&mut self, load: u64, full: (i64, i64), display: (i64, i64), measured: Option<Measured>) {
        self.feed(load, full, display, measured.map(|m| m.rect), crisp_axes(measured), true);
    }

    pub fn update_late(&mut self, load: u64, full: (i64, i64), display: (i64, i64), measured: Option<Measured>) {
        self.feed(load, full, display, measured.map(|m| m.rect), crisp_axes(measured), false);
    }

    fn is_known(&self, axis: usize, b: i64) -> bool {
        self.known[axis].iter().any(|k| (k - b).abs() <= EDGE_SLACK)
    }

    fn remember_known(&mut self, bars: [i64; 2]) {
        for (axis, b) in bars.into_iter().enumerate() {
            if b > 0 && !self.is_known(axis, b) {
                self.known[axis].push(b);
            }
        }
    }

    fn clear_history(&mut self) {
        (self.recent, self.crisp, self.crisp_run, self.follow, self.static_lock) =
            (VecDeque::new(), [false; 2], [0; 2], [false; 2], [0; 2]);
    }

    fn feed(
        &mut self,
        load: u64,
        full: (i64, i64),
        display: (i64, i64),
        reading: Option<Rect>,
        crisp: [bool; 2],
        exact: bool,
    ) {
        if load != self.load || full != self.full {
            *self = CropTracker { load, full, ..Default::default() };
        }
        let cut = self.cut.take();
        self.change = cut;
        let Some(r) = reading.filter(|&r| valid_rect(r, full)) else {
            return;
        };
        if self.recent.len() == CROP_HISTORY {
            self.recent.pop_front();
        }
        self.recent.push_back(rect_bars(r, full));
        self.crisp = crisp;
        for (run, c) in self.crisp_run.iter_mut().zip(crisp) {
            *run = if c { *run + 1 } else { 0 };
        }

        let shown = [self.shown.0, self.shown.1];
        let mut next = shown;
        let mut tracked = [false; 2];
        let newest = self.recent.back().copied().unwrap_or([0; 4]);
        for axis in 0..2 {
            let was = self.follow[axis];
            self.follow[axis] = (was || self.animated(axis)) && self.crisp_edges(axis) == Some(false);
            tracked[axis] = self.follow[axis] || (was && self.crisp_edges(axis) == Some(true));
            let cur_bar = axis_min(newest, axis);
            if tracked[axis] {
                self.static_lock[axis] = 0;
                next[axis] = cur_bar;
            } else {
                let locked = shown[axis] > 0 && self.static_lock[axis] >= STATIC_LOCK_FRAMES;
                let dead = |c: i64| locked && c > 0 && (c - shown[axis]).abs() <= STATIC_LOCK_DEADZONE;
                if let Some(b) = self
                    .revealed(axis, shown[axis])
                    .or_else(|| self.settled(axis, shown, display))
                    .filter(|&b| !dead(b))
                {
                    next[axis] = b;
                }
                if next[axis] != shown[axis] || next[axis] == 0 {
                    self.static_lock[axis] = 0;
                } else if (cur_bar - shown[axis]).abs() <= EDGE_SLACK {
                    self.static_lock[axis] = self.static_lock[axis].saturating_add(1);
                }
            }
        }
        for axis in 0..2 {
            if next[axis] > shown[axis] && !self.follow[axis] && !self.is_known(axis, next[axis]) {
                self.known[axis].push(next[axis]);
            }
        }
        let previous = (self.recent.len() >= 2).then(|| self.recent[self.recent.len() - 2]);
        let moved: Vec<usize> = (0..2).filter(|&axis| next[axis] != shown[axis]).collect();
        let on_frame = |axis: usize| {
            previous
                .is_none_or(|p| (0..2).any(|side| (p[2 * axis + side] - newest[2 * axis + side]).abs() > EDGE_SLACK))
        };
        if cut.is_none() && !moved.is_empty() {
            self.change = Some(if moved.iter().all(|&axis| tracked[axis]) {
                Why::Follow
            } else if exact && moved.iter().all(|&axis| self.follow[axis] || on_frame(axis)) {
                Why::Cut
            } else {
                Why::Late
            });
        }
        self.shown = (next[0], next[1]);
    }

    /// Apply a lookahead cut scheduled on the frame about to be fed.
    pub fn cut(&mut self, load: u64, full: (i64, i64), bars: [Option<i64>; 2], why: Why) {
        if load != self.load || full != self.full {
            return;
        }
        let shown = [self.shown.0, self.shown.1];
        let before = self.recent.back();
        let mut next = shown;
        for axis in 0..2 {
            let Some(b) = bars[axis].filter(|b| (b - shown[axis]).abs() > EDGE_SLACK) else { continue };
            if before.is_some_and(|p| (axis_min(*p, axis) - b).abs() <= EDGE_SLACK) {
                continue;
            }
            next[axis] = b;
        }
        if next == shown || !area_ok(full, (next[0], next[1])) {
            return;
        }
        self.remember_known(next);
        self.clear_history();
        self.shown = (next[0], next[1]);
        self.cut = Some(why);
    }

    /// While following animated bars: show them where they stand on the frame the zoom lands on.
    pub fn lead(&mut self, load: u64, full: (i64, i64), at: Rect) {
        if load != self.load || full != self.full {
            return;
        }
        let bars = rect_bars(at, full).map(|b| b.max(0));
        let newest = self.recent.back().copied().unwrap_or([0; 4]);
        let mut shown = [self.shown.0, self.shown.1];
        for axis in (0..2).filter(|&axis| self.follow[axis]) {
            let dim = axis_dim(full, axis);
            let (b, seen) = (axis_min(bars, axis), axis_min(newest, axis));
            if (b - seen).abs() * 100 <= dim * 3 * LEAD_FRAMES && (dim - 2 * b) * 10 >= dim * 4 {
                shown[axis] = b;
            }
        }
        if (shown[0], shown[1]) != self.shown {
            self.shown = (shown[0], shown[1]);
            self.change = self.change.or(Some(Why::Follow));
        }
    }

    /// After a seek or frame step: show known `bars` at once, forgetting prior frame history.
    pub fn show(&mut self, load: u64, full: (i64, i64), bars: (i64, i64)) {
        self.jumped(load, full);
        self.change = (bars != self.shown).then_some(Why::Known);
        self.remember_known([bars.0, bars.1]);
        self.shown = bars;
    }

    /// Paused on an unread frame: judge its own crisp reading as a first frame.
    pub fn still(&mut self, load: u64, full: (i64, i64), display: (i64, i64), measured: Option<Measured>) {
        self.jumped(load, full);
        self.feed(load, full, display, measured.map(|m| m.rect), crisp_axes(measured), true);
        if self.change.is_some() {
            self.change = Some(Why::Still);
        }
    }

    fn jumped(&mut self, load: u64, full: (i64, i64)) {
        if load != self.load || full != self.full {
            *self = CropTracker { load, full, ..Default::default() };
        }
        self.clear_history();
        (self.change, self.cut) = (None, None);
    }

    pub fn on_cut(&self) -> bool {
        self.change.is_some_and(|w| w != Why::Late)
    }

    pub fn changed(&self) -> Option<Why> {
        self.change
    }

    pub fn following(&self) -> bool {
        self.follow[0] || self.follow[1]
    }

    fn animated(&self, axis: usize) -> bool {
        let dim = axis_dim(self.full, axis);
        if self.crisp_run[axis] < 3 || self.recent.len() < 3 {
            return false;
        }
        let last: Vec<&[i64; 4]> = self.recent.iter().rev().take(3).collect();
        let steps: [i64; 4] = [
            last[0][2 * axis] - last[1][2 * axis],
            last[1][2 * axis] - last[2][2 * axis],
            last[0][2 * axis + 1] - last[1][2 * axis + 1],
            last[1][2 * axis + 1] - last[2][2 * axis + 1],
        ];
        let way = steps[0].signum();
        way != 0 && steps.iter().all(|d| d.signum() == way && d.abs() * 100 <= dim * 3)
    }

    fn crisp_edges(&self, axis: usize) -> Option<bool> {
        let dim = axis_dim(self.full, axis);
        let mut last = self.recent.iter().rev();
        let (Some(a), Some(b)) = (last.next(), last.next()) else { return None };
        let held = a[2 * axis] == b[2 * axis] && a[2 * axis + 1] == b[2 * axis + 1];
        (self.crisp[axis] && (dim - 2 * axis_min(*a, axis)) * 10 >= dim * 4).then_some(held)
    }

    fn revealed(&self, axis: usize, shown: i64) -> Option<i64> {
        let dim = axis_dim(self.full, axis);
        let mut last = self.recent.iter().rev().map(|r| axis_min(*r, axis));
        let newest = last.next().filter(|&t| t < shown - EDGE_SLACK)?;
        let newest = if newest * 100 < dim { 0 } else { newest };
        if newest == 0 || self.is_known(axis, newest) {
            return Some(newest);
        }
        let before = last.next().filter(|&t| t < shown - EDGE_SLACK)?;
        Some(newest.min(before))
    }

    fn settled(&self, axis: usize, shown: [i64; 2], (dw, dh): (i64, i64)) -> Option<i64> {
        let (fw, fh) = self.full;
        let dim = axis_dim(self.full, axis);
        let edge = |n: usize, side: usize| self.recent.iter().rev().take(n).map(move |r| r[2 * axis + side]);
        let held = [1, KNOWN_FRAMES, COMMON_FRAMES, CROP_HISTORY]
            .into_iter()
            .take_while(|&n| {
                self.recent.len() >= n
                    && (0..2)
                        .all(|side| edge(n, side).max().unwrap_or(0) - edge(n, side).min().unwrap_or(0) <= EDGE_SLACK)
            })
            .last()?;
        if held < KNOWN_FRAMES && !self.crisp[axis] {
            return None;
        }
        let (a, b) = (edge(held, 0).min().unwrap_or(0), edge(held, 1).min().unwrap_or(0));
        if (a - b).abs() > even_slack(dim) {
            return None;
        }
        let bars = if a.min(b) * 100 >= dim { a.min(b) } else { 0 };
        if (bars - shown[axis]).abs() <= EDGE_SLACK {
            return None;
        }
        let mut both = shown;
        both[axis] = bars;
        if !area_ok(self.full, (both[0], both[1])) {
            return None;
        }
        if bars < shown[axis] {
            return Some(bars);
        }
        let (pw, ph) = (fw - 2 * both[1], fh - 2 * both[0]);
        let shape = (pw as f64 * dw as f64 / fw as f64) / (ph as f64 * dh as f64 / fh as f64);
        let common = COMMON_ASPECTS.iter().any(|c| (shape / c - 1.0).abs() <= 0.02);
        let needed = match (self.crisp[axis], common, self.is_known(axis, bars)) {
            (true, true, _) => 1,
            (true, false, _) | (false, _, true) => KNOWN_FRAMES,
            (false, true, false) => COMMON_FRAMES,
            (false, false, false) => CROP_HISTORY,
        };
        (held >= needed).then_some(bars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{crisp_v, measured_v, rect_v, FPS24, FULL, HD, SCOPE};

    fn feed(t: &mut CropTracker, readings: &[Option<Rect>]) -> Vec<(i64, i64)> {
        readings
            .iter()
            .map(|r| {
                t.update(1, HD, HD, *r);
                t.bars(1)
            })
            .collect()
    }

    fn parse_fixture(src: &str) -> Vec<(f64, Option<Rect>)> {
        let rect = |s: &str| {
            let (w, rest) = s.split_once('x')?;
            let mut n = rest.split('+').map(|v| v.parse::<i64>().ok());
            Some(Rect { w: w.parse().ok()?, h: n.next()??, x: n.next()??, y: n.next()?? })
        };
        src.lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let (t, r) = l.split_once(' ')?;
                Some((t.parse().ok()?, rect(r)))
            })
            .collect()
    }

    #[test]
    fn follows_real_sdr_and_hdr_clips() {
        let frames = parse_fixture(include_str!("testdata/autocrop_frames.txt"));
        assert!(frames.len() > 500);
        let mut t = CropTracker::default();
        let shown: Vec<_> = frames
            .iter()
            .map(|(time, r)| {
                t.update(1, HD, HD, *r);
                (*time, t.bars(1))
            })
            .collect();
        assert!(shown.iter().all(|(_, b)| *b == (0, 0) || *b == (140, 0)), "{shown:?}");
        let at =
            |from: f64, to: f64| shown.iter().filter(move |(time, _)| *time >= from && *time < to).map(|(_, b)| *b);
        assert!(at(3.958 + 3.0 * FPS24 + 0.001, 9.95).all(|b| b == (140, 0)), "{shown:?}");
        assert!(at(9.958, 13.95).all(|b| b == (0, 0)), "{shown:?}");
        let first = frames.iter().find(|(t, r)| *t > 14.0 && r.is_some_and(|r| r.y == 140 && r.h == 800)).unwrap().0;
        assert!(at(first + FPS24 + 0.001, 19.95).all(|b| b == (140, 0)), "{shown:?}");
        assert!(at(19.958, 99.0).all(|b| b == (0, 0)), "{shown:?}");

        let (uhd, mut t) = ((3840, 2160), CropTracker::default());
        let shown: Vec<_> = parse_fixture(include_str!("testdata/autocrop_hdr.txt"))
            .into_iter()
            .map(|(time, r)| {
                t.update(1, uhd, uhd, r);
                (time, t.bars(1))
            })
            .collect();
        assert!(shown.iter().filter(|(time, _)| *time < 174.0).all(|(_, b)| *b == (0, 0)));
        let cropped: Vec<_> = shown.iter().filter(|(time, _)| *time >= 175.0).map(|(_, b)| *b).collect();
        assert!(!cropped.is_empty() && cropped.iter().all(|&(v, h)| (262..=268).contains(&v) && h == 0), "{shown:?}");
        for (g, want) in [
            (Some("pq"), CROPDETECT_HDR),
            (Some("hlg"), CROPDETECT_HDR),
            (Some("bt.1886"), CROPDETECT),
            (None, CROPDETECT),
        ] {
            assert_eq!(cropdetect_for(g), want);
        }
    }

    #[test]
    fn tracker_cadence_flashes_subtitles_static_lock_and_loads() {
        let mut t = CropTracker::default();
        assert_eq!(feed(&mut t, &[Some(FULL); 6]).last(), Some(&(0, 0)));
        assert_eq!(feed(&mut t, &[Some(SCOPE); 3]).last(), Some(&(0, 0)));
        assert_eq!(feed(&mut t, &[Some(SCOPE)]).last(), Some(&(140, 0)));
        assert_eq!(feed(&mut t, &[Some(FULL)]).last(), Some(&(0, 0)));
        assert_eq!(feed(&mut t, &[Some(SCOPE)]).last(), Some(&(0, 0)));
        assert_eq!(feed(&mut t, &[Some(SCOPE)]).last(), Some(&(140, 0)));

        // Flash in a bar & black frames keep bars; burnt-in subtitles reveal then re-crop.
        let flash = Rect { w: 1920, h: 960, x: 0, y: 60 };
        let black = Rect { w: -1918, h: -1078, x: 1920, y: 1080 };
        let readings = [Some(flash), Some(SCOPE), None, Some(black), Some(black), Some(flash), Some(SCOPE)];
        assert!(feed(&mut t, &readings).iter().all(|b| *b == (140, 0)));
        let subtitles = Rect { w: 1920, h: 880, x: 0, y: 140 };
        assert_eq!(feed(&mut t, &[Some(subtitles); 2]).last(), Some(&(60, 0)));
        assert_eq!(feed(&mut t, &[Some(SCOPE); 3]).last(), Some(&(140, 0)));

        // Odd shapes need CROP_HISTORY; lopsided scenes never crop.
        let mut t = CropTracker::default();
        feed(&mut t, &[Some(FULL); 3]);
        assert!(feed(&mut t, &[Some(rect_v(90)); 11]).iter().all(|b| *b == (0, 0)));
        assert_eq!(feed(&mut t, &[Some(rect_v(90))]).last(), Some(&(90, 0)));
        let lopsided = Rect { w: 1920, h: 900, x: 0, y: 30 };
        assert!(feed(&mut CropTracker::default(), &[Some(lopsided); 20]).iter().all(|b| *b == (0, 0)));

        // Static-lock dead-zone suppresses 6px noisy drift without blocking cuts.
        let mut t = CropTracker::default();
        feed(&mut t, &[Some(SCOPE); 12]);
        for drift in [134, 146] {
            assert!(feed(&mut t, &[Some(rect_v(drift)); 6]).iter().all(|b| *b == (140, 0)));
        }
        assert_eq!(feed(&mut t, &[Some(FULL)]).last(), Some(&(0, 0)));

        // New loads and frame-size changes reset cleanly.
        feed(&mut t, &[Some(SCOPE); 5]);
        assert_eq!((t.bars(1), t.bars(2)), ((140, 0), (0, 0)));
        t.update(2, HD, HD, Some(SCOPE));
        assert_eq!(t.bars(2), (0, 0));
        feed(&mut t, &[Some(SCOPE); 5]);
        t.update(1, (3840, 2160), (3840, 2160), Some(SCOPE));
        assert_eq!(t.bars(1), (0, 0));
    }

    #[test]
    fn crisp_bars_and_animated_following_with_lead() {
        let mut t = CropTracker::default();
        for (m, want) in [
            (measured_v(0, false), (0, 0)),
            (measured_v(140, true), (140, 0)),
            (measured_v(0, false), (0, 0)),
            (measured_v(90, true), (0, 0)),
            (measured_v(90, true), (90, 0)),
        ] {
            t.update_measured(1, HD, HD, m);
            assert_eq!(t.bars(1), want);
        }
        let mut t = CropTracker::default();
        for n in 1..=4 {
            t.update_measured(1, HD, HD, Some(Measured { rect: SCOPE, crisp: [true, false, false, false] }));
            assert_eq!(t.bars(1), if n < 4 { (0, 0) } else { (140, 0) });
        }
        t.update_measured(1, HD, HD, None);
        assert_eq!(t.bars(1), (140, 0));

        // Animated opening, closing, jitter, and non-crisp moves.
        let run = |seq: Vec<i64>| {
            let mut t = CropTracker::default();
            seq.into_iter()
                .map(|v| {
                    t.update_measured(1, HD, HD, crisp_v(v));
                    (v, t.bars(1).0, t.following())
                })
                .collect::<Vec<_>>()
        };
        let open = run((0..=20).map(|i| 140 - 7 * i).chain([0, 0]).collect());
        assert!(open[2..].iter().all(|&(v, b, _)| b == v) && open[2..20].iter().all(|&(_, _, f)| f) && !open[21].2);
        let close = run((0..=14).map(|i| 10 * i).chain([140, 140, 140]).collect());
        assert!(close[3..].iter().all(|&(v, b, _)| b == v) && !close.last().unwrap().2);
        assert!(run(vec![140, 138, 140, 138, 140, 138]).iter().all(|&(_, _, f)| !f));
        let mut t = CropTracker::default();
        for v in [140, 130, 120, 110, 100] {
            t.update(1, HD, HD, Some(rect_v(v)));
            assert!(!t.following());
        }

        // Lead moves only followed bars within LEAD_FRAMES, and coming to rest snaps to readings.
        let mut t = CropTracker::default();
        t.update_measured(1, HD, HD, crisp_v(140));
        t.lead(1, HD, rect_v(120));
        assert_eq!(t.bars(1), (140, 0));
        for v in [136, 132, 128] {
            t.update_late(1, HD, HD, crisp_v(v));
        }
        assert!(t.following());
        t.lead(1, HD, rect_v(116));
        assert_eq!((t.bars(1), t.changed()), ((116, 0), Some(Why::Follow)));
        t.lead(1, HD, rect_v(260));
        t.lead(2, HD, rect_v(110));
        assert_eq!(t.bars(1), (116, 0));

        let mut t = CropTracker::default();
        for v in [140, 136, 132, 128, 124, 120] {
            t.update_measured(1, HD, HD, crisp_v(v));
        }
        t.lead(1, HD, rect_v(112));
        assert_eq!(t.bars(1), (112, 0));
        t.update_measured(1, HD, HD, crisp_v(120));
        assert!(!t.following() && (t.bars(1), t.changed()) == ((120, 0), Some(Why::Follow)));
    }

    #[test]
    fn zoom_calculations_thresholds_and_crop_zoom() {
        let uw = (2000, 837);
        for (bars, win, fill) in [((0, 0), uw, false), ((140, 0), HD, false), ((0, 240), uw, false), ((0, 0), HD, true)]
        {
            assert_eq!(zoom_for(bars, HD, HD, win, fill), 0.0);
        }
        let z = zoom_for((140, 0), HD, HD, uw, false);
        assert!((2f64.powf(z) - (2000.0 / 1920.0) / (837.0 / 1080.0)).abs() < 1e-9);
        assert!((zoom_for((140, 0), (1440, 1080), HD, uw, false) - z).abs() < 1e-9);
        for (bars, expected) in [((140, 0), 1080.0 / 800.0), ((0, 240), 1920.0 / 1440.0)] {
            assert!((2f64.powf(zoom_for(bars, HD, HD, HD, true)) - expected).abs() < 1e-9);
        }
        let (win_w, win_h) = (2000.0, 837.0);
        let scale = (win_w / 1920.0f64).max(win_h / 1080.0) * 2f64.powf(zoom_for((140, 0), HD, HD, uw, true));
        assert!((1920.0 * scale - win_w).abs() < 1e-6 || (800.0 * scale - win_h).abs() < 1e-6);
        assert!(1920.0 * scale >= win_w - 1e-6 && 800.0 * scale >= win_h - 1e-6);

        for (sent, load, zoom, want) in [
            (None, 1, 0.0, true),
            (Some((1, 0.4)), 2, 0.4, true),
            (Some((1, 0.4)), 1, 0.405, false),
            (Some((1, 0.4)), 1, 0.43, true),
            (Some((1, 0.01)), 1, 0.0, true),
            (Some((1, 0.0)), 1, 0.0, false),
        ] {
            assert_eq!(zoom_changed(sent, load, zoom), want);
        }

        let mut cz = CropZoom::default();
        for (load, win, target, changed, want) in [
            (1, uw, 0.0, false, Some(0.0)),
            (1, uw, 0.0, false, None),
            (1, uw, 0.4, true, Some(0.4)),
            (1, uw, 0.4, false, None),
            (1, uw, 0.402, false, None),
            (1, uw, 0.402, true, Some(0.402)),
            (2, uw, 0.3, false, Some(0.3)),
            (2, HD, 0.301, false, Some(0.301)),
        ] {
            assert_eq!(cz.next(load, win, target, changed), want);
        }
        cz.unsent();
        assert_eq!(cz.next(2, HD, 0.301, false), Some(0.301));
    }

    #[test]
    fn on_cut_reasons_jumps_and_still_frames() {
        let mut t = CropTracker::default();
        t.update_measured(1, HD, HD, measured_v(140, true));
        assert!(t.on_cut());
        t.update_measured(1, HD, HD, measured_v(140, true));
        assert!(!t.on_cut());
        t.update(1, HD, HD, Some(FULL));
        assert!(t.on_cut());

        let mut t = CropTracker::default();
        let late: Vec<bool> = (0..4)
            .map(|_| {
                t.update(1, HD, HD, Some(SCOPE));
                t.on_cut()
            })
            .collect();
        assert_eq!((t.bars(1), late), ((140, 0), vec![false; 4]));
        feed(&mut t, &[Some(FULL), Some(SCOPE), Some(SCOPE)]);
        assert_eq!((t.bars(1), t.on_cut()), ((140, 0), false));
        t.update(1, HD, HD, None);
        assert!(!t.on_cut());

        let mut t = CropTracker::default();
        feed(&mut t, &[Some(FULL); 3]);
        assert_eq!(t.changed(), None);
        t.update_late(1, HD, HD, measured_v(140, true));
        assert_eq!((t.bars(1), t.changed(), t.on_cut()), ((140, 0), Some(Why::Late), false));

        let mut t = CropTracker::default();
        feed(&mut t, &[Some(FULL); 3]);
        t.update_measured(1, HD, HD, measured_v(140, true));
        assert_eq!((t.changed(), t.on_cut()), (Some(Why::Cut), true));
        t.update(1, HD, HD, Some(FULL));
        assert_eq!(t.changed(), Some(Why::Cut));
        t.cut(1, HD, [Some(140), None], Why::Window);
        t.update(1, HD, HD, None);
        assert_eq!((t.bars(1), t.changed(), t.on_cut()), ((140, 0), Some(Why::Window), true));

        let mut t = CropTracker::default();
        feed(&mut t, &[Some(SCOPE); 5]);
        t.show(1, HD, (0, 0));
        assert_eq!((t.bars(1), t.changed(), t.on_cut()), ((0, 0), Some(Why::Known), true));
        t.show(1, HD, (0, 0));
        assert_eq!(t.changed(), None);
        for (m, want) in [
            (measured_v(140, true), ((140, 0), Some(Why::Still))),
            (measured_v(0, false), ((0, 0), Some(Why::Still))),
            (measured_v(140, false), ((0, 0), None)),
            (None, ((0, 0), None)),
        ] {
            t.still(1, HD, HD, m);
            assert_eq!((t.bars(1), t.changed()), want);
        }
    }

    #[test]
    fn opening_points_bars_and_opened_tracker() {
        let film = opening_points(Some(5400.0), 0.0);
        assert_eq!((film.len(), film[0], film[7]), (OPENING_SAMPLES, 21.25, 178.75));
        let resumed = opening_points(Some(5400.0), 3000.0);
        assert_eq!((resumed[0], resumed[7]), (3011.25, 3168.75));
        assert!(opening_points(Some(65.0), 0.0).iter().all(|t| (10.0..60.0).contains(t)));
        for (dur, start) in [(Some(5400.0), 5390.0), (Some(20.0), 0.0), (None, 0.0), (Some(f64::INFINITY), 0.0)] {
            assert!(opening_points(dur, start).is_empty());
        }

        let (full, c140, c142) = (measured_v(0, false), measured_v(140, true), measured_v(142, true));
        let uneven = Some(Measured { rect: Rect { w: 1920, h: 860, x: 0, y: 140 }, crisp: [true, true, false, false] });
        let boxed = Some(Measured { rect: Rect { w: 1440, h: 800, x: 240, y: 140 }, crisp: [true; 4] });
        for (readings, want) in [
            (vec![c140; 8], (140, 0)),
            (vec![None, None, None, c142, c140, c140, c142, c140], (140, 0)),
            (vec![full, full, full, full, c140, c140, c140, c140], (0, 0)),
            (vec![measured_v(140, false); 8], (0, 0)),
            (vec![uneven; 8], (0, 0)),
            (vec![c140, c140, full], (140, 0)),
            (vec![c140, full, full], (0, 0)),
            (vec![], (0, 0)),
            (vec![boxed; 8], (140, 240)),
        ] {
            assert_eq!(opening_bars(HD, &readings), want);
        }

        let mut t = CropTracker::default();
        t.open(1, HD, (140, 0));
        assert_eq!(t.bars(1), (140, 0));
        assert_eq!(feed(&mut t, &[Some(SCOPE), None, Some(SCOPE)]), vec![(140, 0); 3]);
        assert_eq!(feed(&mut t, &[Some(FULL)]), vec![(0, 0)]);
        assert!(t.on_cut());
        assert_eq!(feed(&mut t, &[Some(SCOPE), Some(SCOPE)]), vec![(0, 0), (140, 0)]);
        t.update(2, HD, HD, Some(SCOPE));
        assert_eq!(t.bars(2), (0, 0));
    }

    #[test]
    fn opening_decided_short_circuits_on_consensus_or_impossibility() {
        let m = |rect: Rect, crisp: bool| Some(Measured { rect, crisp: [crisp, crisp, false, false] });
        let full = Some(Measured { rect: FULL, crisp: [false; 4] });
        // 4 crisp letterbox frames: not yet 5, could still reach 5 -> not decided.
        assert!(!opening_decided(HD, &[m(SCOPE, true); 4]));
        // 5 crisp letterbox frames: vertical won (5 >= 5) and horizontal impossible (0 + 3 < 5) -> decided!
        assert!(opening_decided(HD, &[m(SCOPE, true); 5]));
        // 3 full-frame shots: remaining 5 could still reach 5 -> not decided.
        assert!(!opening_decided(HD, &[full; 3]));
        // 4 full-frame shots: at most 4 votes left (< 5) on both axes -> impossible, decided!
        assert!(opening_decided(HD, &[full; 4]));
    }
}
