//! Rules, quantization, LRU cache and circuit breaker for keyless native scrub
//! thumbnails (`thumbfast`-style fallback when Seekr has no sprite track).
//!
//! Pure logic — no mpv process, no disk I/O, no Tauri — so every edge case is
//! unit-tested across all platforms.

use std::collections::VecDeque;

use serde::Serialize;

/// Target width (in pixels) for scaled thumbnail captures. 320px stays sharp on
/// HiDPI displays at 240px CSS width while keeping each JPEG around ~8–12 KiB.
pub const THUMB_MAX_WIDTH: u32 = 320;

/// Maximum number of decoded thumbnails kept in memory for the active video.
pub const CACHE_MAX_ENTRIES: usize = 120;

/// Hard memory ceiling for cached data URLs (4 MiB).
pub const CACHE_MAX_BYTES: usize = 4 * 1024 * 1024;

/// Consecutive refused/timed-out seeks before marking a source unseekable.
pub const MAX_REFUSALS: u32 = 3;

/// Consecutive worker reopens before giving up on a broken source.
pub const MAX_REOPENS: u32 = 2;

/// Why native scrub thumbnails cannot run for the current playback load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThumbUnavailable {
    /// Platform runs without a standalone mpv subprocess (iOS / Android).
    ThisDevice,
    /// No mpv executable was found on this system.
    NoReader,
    /// Nothing is currently loaded in mpv.
    NoSource,
    /// Torrent playback: random remote seeks would starve sequential piece buffering.
    Torrent,
    /// Live or zero-duration stream: nothing ahead to scrub.
    Live,
    /// The host rejected a second connection (single-connection link or expired URL).
    NotOpened,
    /// Repeated seeks failed or timed out (unindexed or non-range-seekable source).
    NoSeeking,
    /// The worker failed repeatedly after reopening.
    Stopped,
}

/// One decoded thumbnail tile kept in the cache.
#[derive(Debug, Clone, PartialEq)]
pub struct ThumbFrame {
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    pub pts: f64,
}

/// Wire response returned by the `mpv_thumb` command.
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
    /// A newer hover/scrub request replaced this one before it could finish.
    Superseded,
    /// Native thumbnails cannot run for this video; the UI collapses the preview cleanly.
    Unavailable { reason: ThumbUnavailable },
}

impl ThumbResponse {
    pub fn ready(frame: ThumbFrame, bucket: u32) -> Self {
        Self::Ready { data_url: frame.data_url, width: frame.width, height: frame.height, pts: frame.pts, bucket }
    }
}

/// Adaptive bucket width (seconds) for a video of length `duration`.
/// Keeps cache density high on short clips and prevents thrashing on 3-hour films.
pub fn bucket_step(duration: f64) -> f64 {
    if !duration.is_finite() || duration <= 0.0 {
        return 5.0;
    }
    if duration < 300.0 {
        2.0
    } else if duration < 1800.0 {
        4.0
    } else if duration < 5400.0 {
        5.0
    } else {
        8.0
    }
}

/// Map a requested hover timestamp (`time_s`) into a deterministic `(bucket, target_s)`
/// pair clamped inside `[0, max(0, duration - 0.5)]`.
///
/// Returns `None` for non-finite inputs or non-positive durations (live streams).
pub fn quantize(time_s: f64, duration: f64) -> Option<(u32, f64)> {
    if !time_s.is_finite() || !duration.is_finite() || duration <= 0.0 {
        return None;
    }
    let max_t = (duration - 0.5).max(0.0);
    let clamped = time_s.clamp(0.0, max_t);
    let step = bucket_step(duration);
    let bucket = (clamped / step).round().max(0.0) as u32;
    let target = ((bucket as f64) * step).min(max_t);
    Some((bucket, target))
}

/// Compute aspect-accurate thumbnail display dimensions from mpv's `video-params`
/// (`w`, `h`, display `dw`, `dh`), capping width at [`THUMB_MAX_WIDTH`].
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
    // Keep even dimensions so aspect scaling aligns cleanly with video filters.
    let even = |v: f64| ((v.round() as u32) & !1).max(16);
    (even(out_w), even(out_h))
}

/// Entry stored inside [`ThumbCache`].
#[derive(Debug, Clone)]
struct Entry {
    bucket: u32,
    frame: ThumbFrame,
    bytes: usize,
}

/// Bounded LRU thumbnail cache scoped to one playback `load`.
/// Switching to a new `load` drops the previous load's tiles immediately so
/// frames from an earlier video can never leak across loads.
#[derive(Debug, Clone)]
pub struct ThumbCache {
    load: u64,
    max_entries: usize,
    max_bytes: usize,
    bytes: usize,
    /// Back = most recently used, front = least recently used.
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

    /// Look up `bucket` for `load`, promoting it to most-recently-used on hit.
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

    /// Insert or replace `bucket` for `load`, evicting oldest tiles to respect
    /// both `max_entries` and `max_bytes`.
    pub fn insert(&mut self, load: u64, bucket: u32, frame: ThumbFrame) {
        if self.load != load {
            self.clear_for(load);
        }
        let bytes = frame.data_url.len();
        if bytes > self.max_bytes {
            return;
        }
        if let Some(idx) = self.entries.iter().position(|e| e.bucket == bucket) {
            if let Some(old) = self.entries.remove(idx) {
                self.bytes = self.bytes.saturating_sub(old.bytes);
            }
        }
        self.entries.push_back(Entry { bucket, frame, bytes });
        self.bytes += bytes;
        while self.entries.len() > self.max_entries || self.bytes > self.max_bytes {
            let Some(evicted) = self.entries.pop_front() else { break };
            self.bytes = self.bytes.saturating_sub(evicted.bytes);
        }
    }

    /// Drop all entries and bind the cache to `load`.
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

/// Per-load failure tracker that stops hammering unseekable or single-connection
/// sources while resetting cleanly on every new video load.
#[derive(Debug, Clone, Default)]
pub struct CircuitBreaker {
    load: u64,
    refusals: u32,
    reopens: u32,
    tripped: Option<ThumbUnavailable>,
}

impl CircuitBreaker {
    /// Ensure state belongs to `load`, resetting counters if the load changed.
    fn sync(&mut self, load: u64) {
        if self.load != load {
            self.load = load;
            self.refusals = 0;
            self.reopens = 0;
            self.tripped = None;
        }
    }

    /// Current terminal unavailability reason for `load`, if tripped.
    pub fn tripped(&mut self, load: u64) -> Option<ThumbUnavailable> {
        self.sync(load);
        self.tripped
    }

    /// Immediately mark `load` unavailable with `reason` (e.g. `Live`, `NotOpened`).
    pub fn trip(&mut self, load: u64, reason: ThumbUnavailable) -> ThumbUnavailable {
        self.sync(load);
        self.tripped = Some(reason);
        reason
    }

    /// Record a successful frame grab, clearing consecutive seek refusals.
    pub fn note_success(&mut self, load: u64) {
        self.sync(load);
        self.refusals = 0;
    }

    /// Record a refused or timed-out seek. Returns `Some(NoSeeking)` once
    /// [`MAX_REFUSALS`] consecutive seeks fail.
    pub fn note_refusal(&mut self, load: u64) -> Option<ThumbUnavailable> {
        self.sync(load);
        self.refusals += 1;
        if self.refusals >= MAX_REFUSALS {
            self.tripped = Some(ThumbUnavailable::NoSeeking);
        }
        self.tripped
    }

    /// Record a worker reopen after disconnect/EOF. Returns `Some(Stopped)` once
    /// [`MAX_REOPENS`] reopens are exceeded.
    pub fn note_reopen(&mut self, load: u64) -> Option<ThumbUnavailable> {
        self.sync(load);
        self.reopens += 1;
        if self.reopens > MAX_REOPENS {
            self.tripped = Some(ThumbUnavailable::Stopped);
        }
        self.tripped
    }

    pub fn reset(&mut self, load: u64) {
        self.load = load;
        self.refusals = 0;
        self.reopens = 0;
        self.tripped = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(tag: &str, pts: f64) -> ThumbFrame {
        ThumbFrame { data_url: format!("data:image/jpeg;base64,{tag}"), width: 320, height: 180, pts }
    }

    #[test]
    fn bucket_steps_scale_with_duration() {
        assert_eq!(bucket_step(120.0), 2.0);
        assert_eq!(bucket_step(1200.0), 4.0);
        assert_eq!(bucket_step(3600.0), 5.0);
        assert_eq!(bucket_step(7200.0), 8.0);
        assert_eq!(bucket_step(0.0), 5.0);
        assert_eq!(bucket_step(f64::NAN), 5.0);
    }

    #[test]
    fn quantize_clamps_and_rounds_to_buckets() {
        assert_eq!(quantize(f64::NAN, 100.0), None);
        assert_eq!(quantize(10.0, 0.0), None);
        assert_eq!(quantize(10.0, f64::INFINITY), None);

        // 20 min episode -> 4s step
        assert_eq!(quantize(-5.0, 1200.0), Some((0, 0.0)));
        assert_eq!(quantize(10.1, 1200.0), Some((3, 12.0)));
        assert_eq!(quantize(9.9, 1200.0), Some((2, 8.0)));
        // Near EOF clamps to duration - 0.5
        let (b, t) = quantize(1250.0, 1200.0).unwrap();
        assert_eq!(b, 300);
        assert!((t - 1199.5).abs() < 1e-6);
    }

    #[test]
    fn display_size_preserves_anamorphic_and_caps_width() {
        assert_eq!(display_size(1920, 1080, 1920, 1080), (320, 180));
        // 2.39:1 scope
        assert_eq!(display_size(3840, 1608, 3840, 1608), (320, 134));
        // Anamorphic DVD: stored 720x480, display 854x480
        assert_eq!(display_size(720, 480, 854, 480), (320, 180));
        // Small source isn't upscaled
        assert_eq!(display_size(160, 120, 160, 120), (160, 120));
        // Missing params default to 16:9 at target width
        assert_eq!(display_size(0, 0, 0, 0), (320, 180));
    }

    #[test]
    fn cache_enforces_lru_entry_and_byte_limits() {
        let mut cache = ThumbCache::new(3, 1024);
        cache.insert(1, 0, tile("aaaa", 0.0));
        cache.insert(1, 1, tile("bbbb", 5.0));
        cache.insert(1, 2, tile("cccc", 10.0));
        // Touch bucket 0 so bucket 1 becomes LRU
        assert!(cache.get(1, 0).is_some());
        cache.insert(1, 3, tile("dddd", 15.0));
        assert_eq!(cache.len(), 3);
        assert!(cache.get(1, 1).is_none());
        assert!(cache.get(1, 0).is_some());
        assert!(cache.get(1, 2).is_some());
        assert!(cache.get(1, 3).is_some());

        // Switching load drops previous tiles
        cache.insert(2, 0, tile("eeee", 0.0));
        assert_eq!(cache.len(), 1);
        assert!(cache.get(1, 0).is_none());
        assert!(cache.get(2, 0).is_some());
    }

    #[test]
    fn cache_evicts_by_byte_budget() {
        let one = tile("0123456789", 0.0);
        let one_len = one.data_url.len();
        let mut cache = ThumbCache::new(100, one_len * 2);
        cache.insert(1, 0, one.clone());
        cache.insert(1, 1, one.clone());
        cache.insert(1, 2, one);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.bytes(), one_len * 2);
        assert!(cache.get(1, 0).is_none());
    }

    #[test]
    fn circuit_breaker_trips_and_resets_across_loads() {
        let mut cb = CircuitBreaker::default();
        assert_eq!(cb.tripped(1), None);
        assert_eq!(cb.note_refusal(1), None);
        assert_eq!(cb.note_refusal(1), None);
        // Success resets refusal streak
        cb.note_success(1);
        assert_eq!(cb.note_refusal(1), None);
        assert_eq!(cb.note_refusal(1), None);
        assert_eq!(cb.note_refusal(1), Some(ThumbUnavailable::NoSeeking));
        assert_eq!(cb.tripped(1), Some(ThumbUnavailable::NoSeeking));

        // New load starts clean
        assert_eq!(cb.tripped(2), None);
        assert_eq!(cb.note_reopen(2), None);
        assert_eq!(cb.note_reopen(2), None);
        assert_eq!(cb.note_reopen(2), Some(ThumbUnavailable::Stopped));
    }
}
