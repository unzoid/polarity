//! Quantization, LRU cache, and circuit breaker for keyless native scrub thumbnails.

use std::collections::VecDeque;

use serde::Serialize;

pub const THUMB_MAX_WIDTH: u32 = 320;
pub const CACHE_MAX_ENTRIES: usize = 120;
pub const CACHE_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_REFUSALS: u32 = 3;
pub const MAX_REOPENS: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThumbUnavailable {
    ThisDevice,
    NoReader,
    NoSource,
    Torrent,
    Live,
    NotOpened,
    NoSeeking,
    Stopped,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThumbFrame {
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    pub pts: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum ThumbResponse {
    Ready {
        #[serde(rename = "dataUrl")]
        data_url: String,
        width: u32,
        height: u32,
        pts: f64,
        bucket: u32,
    },
    Superseded,
    Unavailable {
        reason: ThumbUnavailable,
    },
}

impl ThumbResponse {
    pub fn ready(frame: ThumbFrame, bucket: u32) -> Self {
        Self::Ready { data_url: frame.data_url, width: frame.width, height: frame.height, pts: frame.pts, bucket }
    }
}

pub fn bucket_step(duration: f64) -> f64 {
    if !duration.is_finite() || duration <= 0.0 {
        5.0
    } else if duration < 300.0 {
        2.0
    } else if duration < 1800.0 {
        4.0
    } else if duration < 5400.0 {
        5.0
    } else {
        8.0
    }
}

pub fn quantize(time_s: f64, duration: f64) -> Option<(u32, f64)> {
    if !time_s.is_finite() || !duration.is_finite() || duration <= 0.0 {
        return None;
    }
    let max_t = (duration - 0.5).max(0.0);
    let step = bucket_step(duration);
    let bucket = (time_s.clamp(0.0, max_t) / step).round().max(0.0) as u32;
    Some((bucket, ((bucket as f64) * step).min(max_t)))
}

pub fn display_size(w: i64, h: i64, dw: i64, dh: i64) -> (u32, u32) {
    let (aw, ah) = if dw > 0 && dh > 0 {
        (dw as f64, dh as f64)
    } else if w > 0 && h > 0 {
        (w as f64, h as f64)
    } else {
        return (THUMB_MAX_WIDTH, ((THUMB_MAX_WIDTH * 9 / 16) & !1).max(16));
    };
    let max_w = THUMB_MAX_WIDTH as f64;
    let out_w = if aw > max_w { max_w } else { aw.max(32.0) };
    let out_h = (out_w * (ah / aw)).round().clamp(16.0, max_w);
    let even = |v: f64| ((v.round() as u32) & !1).max(16);
    (even(out_w), even(out_h))
}

#[derive(Debug, Clone)]
struct Entry {
    bucket: u32,
    frame: ThumbFrame,
    bytes: usize,
}

/// Bounded per-load LRU thumbnail cache.
#[derive(Debug, Clone)]
pub struct ThumbCache {
    load: u64,
    max_entries: usize,
    max_bytes: usize,
    bytes: usize,
    entries: VecDeque<Entry>,
}

impl Default for ThumbCache {
    fn default() -> Self {
        Self::new(CACHE_MAX_ENTRIES, CACHE_MAX_BYTES)
    }
}

impl ThumbCache {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self { load: 0, max_entries, max_bytes, bytes: 0, entries: VecDeque::new() }
    }

    pub fn get(&mut self, load: u64, bucket: u32) -> Option<ThumbFrame> {
        if self.load != load {
            return None;
        }
        let idx = self.entries.iter().position(|e| e.bucket == bucket)?;
        let entry = self.entries.remove(idx)?;
        let frame = entry.frame.clone();
        self.entries.push_back(entry);
        Some(frame)
    }

    pub fn insert(&mut self, load: u64, bucket: u32, frame: ThumbFrame) {
        if self.load != load {
            self.clear_for(load);
        }
        let bytes = frame.data_url.len();
        if bytes > self.max_bytes {
            return;
        }
        if let Some(old) = self.entries.iter().position(|e| e.bucket == bucket).and_then(|i| self.entries.remove(i)) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
        }
        self.entries.push_back(Entry { bucket, frame, bytes });
        self.bytes += bytes;
        while self.entries.len() > self.max_entries || self.bytes > self.max_bytes {
            let Some(evicted) = self.entries.pop_front() else { break };
            self.bytes = self.bytes.saturating_sub(evicted.bytes);
        }
    }

    pub fn clear_for(&mut self, load: u64) {
        self.load = load;
        self.entries.clear();
        self.bytes = 0;
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

/// Per-load failure circuit breaker that resets on every new video load.
#[derive(Debug, Clone, Default)]
pub struct CircuitBreaker {
    load: u64,
    refusals: u32,
    reopens: u32,
    tripped: Option<ThumbUnavailable>,
}

impl CircuitBreaker {
    fn sync(&mut self, load: u64) {
        if self.load != load {
            self.reset(load);
        }
    }

    pub fn tripped(&mut self, load: u64) -> Option<ThumbUnavailable> {
        self.sync(load);
        self.tripped
    }

    pub fn trip(&mut self, load: u64, reason: ThumbUnavailable) -> ThumbUnavailable {
        self.sync(load);
        self.tripped = Some(reason);
        reason
    }

    pub fn note_success(&mut self, load: u64) {
        self.sync(load);
        self.refusals = 0;
    }

    pub fn note_refusal(&mut self, load: u64) -> Option<ThumbUnavailable> {
        self.sync(load);
        self.refusals += 1;
        if self.refusals >= MAX_REFUSALS {
            self.tripped = Some(ThumbUnavailable::NoSeeking);
        }
        self.tripped
    }

    pub fn note_reopen(&mut self, load: u64) -> Option<ThumbUnavailable> {
        self.sync(load);
        self.reopens += 1;
        if self.reopens > MAX_REOPENS {
            self.tripped = Some(ThumbUnavailable::Stopped);
        }
        self.tripped
    }

    pub fn reset(&mut self, load: u64) {
        *self = Self { load, ..Self::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(tag: &str, pts: f64) -> ThumbFrame {
        ThumbFrame { data_url: format!("data:image/jpeg;base64,{tag}"), width: 320, height: 180, pts }
    }

    #[test]
    fn bucket_steps_quantize_and_display_size() {
        for (dur, want) in [(120.0, 2.0), (1200.0, 4.0), (3600.0, 5.0), (7200.0, 8.0), (0.0, 5.0), (f64::NAN, 5.0)] {
            assert_eq!(bucket_step(dur), want);
        }
        for (t, d, want) in [
            (f64::NAN, 100.0, None),
            (10.0, 0.0, None),
            (10.0, f64::INFINITY, None),
            (-5.0, 1200.0, Some((0, 0.0))),
            (10.1, 1200.0, Some((3, 12.0))),
            (9.9, 1200.0, Some((2, 8.0))),
        ] {
            assert_eq!(quantize(t, d), want);
        }
        let (b, t) = quantize(1250.0, 1200.0).unwrap();
        assert!(b == 300 && (t - 1199.5).abs() < 1e-6);
        for (w, h, dw, dh, want) in [
            (1920, 1080, 1920, 1080, (320, 180)),
            (3840, 1608, 3840, 1608, (320, 134)),
            (720, 480, 854, 480, (320, 180)),
            (160, 120, 160, 120, (160, 120)),
            (0, 0, 0, 0, (320, 180)),
        ] {
            assert_eq!(display_size(w, h, dw, dh), want);
        }
    }

    #[test]
    fn cache_lru_bytes_and_circuit_breaker() {
        let mut cache = ThumbCache::new(3, 1024);
        for (b, tag) in [(0, "aaaa"), (1, "bbbb"), (2, "cccc")] {
            cache.insert(1, b, tile(tag, b as f64 * 5.0));
        }
        assert!(cache.get(1, 0).is_some());
        cache.insert(1, 3, tile("dddd", 15.0));
        assert!(
            cache.len() == 3 && cache.get(1, 1).is_none() && [0, 2, 3].into_iter().all(|b| cache.get(1, b).is_some())
        );
        cache.insert(2, 0, tile("eeee", 0.0));
        assert!(cache.len() == 1 && cache.get(1, 0).is_none() && cache.get(2, 0).is_some());

        let one = tile("0123456789", 0.0);
        let one_len = one.data_url.len();
        let mut cache = ThumbCache::new(100, one_len * 2);
        for b in 0..3 {
            cache.insert(1, b, one.clone());
        }
        assert_eq!((cache.len(), cache.bytes(), cache.get(1, 0).is_none()), (2, one_len * 2, true));

        let mut cb = CircuitBreaker::default();
        assert_eq!((cb.tripped(1), cb.note_refusal(1), cb.note_refusal(1)), (None, None, None));
        cb.note_success(1);
        assert_eq!(
            (cb.note_refusal(1), cb.note_refusal(1), cb.note_refusal(1)),
            (None, None, Some(ThumbUnavailable::NoSeeking))
        );
        assert_eq!(cb.tripped(1), Some(ThumbUnavailable::NoSeeking));
        assert_eq!(
            (cb.tripped(2), cb.note_reopen(2), cb.note_reopen(2), cb.note_reopen(2)),
            (None, None, None, Some(ThumbUnavailable::Stopped))
        );
    }
}
