//! Torrent streams from the user's own add-ons, played through
//! `polar_torrent`'s engine. The engine starts the first time one is played
//! (no peer traffic before that) and keeps its cache in the app's cache
//! folder. Desktop and Android (#207); iOS says it can't.
//!
//! The player calls `torrent_open` instead of using the stream's link, gets
//! a loopback link back, and `torrent_close` when it closes. Each step of
//! opening goes to the loading screen as a `player://torrent` event.
//!
//! On Android the engine never runs unseen: closing the player stops it
//! entirely unless the user keeps sharing, and MainActivity.kt calls
//! `TorrentEngine.background()` once the app has been in the background for
//! a short while, which stops it (and empties the cache) whatever the
//! settings, telling the player with `player://torrent-stopped`.

use polar_addon::Stream;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::commands::CmdError;

/// The user's torrent settings (Settings → Sources), sent with each call.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TorrentLimits {
    /// 0 = no limit.
    pub cache_gb: f64,
    /// Download cap in megabits per second; 0 = no limit.
    pub download_mbps: f64,
    /// Upload cap in megabits per second; 0 = disable uploading.
    pub upload_mbps: f64,
    pub keep_sharing: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentLink {
    pub url: String,
    pub size: u64,
}

/// Optional episode context passed from the player for season-pack file selection when `fileIdx` is omitted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TorrentEpisodeHint {
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub absolute: Option<Vec<u32>>,
}

fn stream_filename(stream: &Stream) -> Option<String> {
    stream
        .behavior_hints
        .as_ref()
        .and_then(|h| h.get("filename"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn build_request(
    info_hash: String,
    file_idx: Option<usize>,
    sources: Vec<String>,
    filename: Option<String>,
    episode_hint: Option<TorrentEpisodeHint>,
) -> polar_torrent::Request {
    let episode_hint = episode_hint.map(|h| polar_torrent::EpisodeHint {
        season: h.season,
        episode: h.episode,
        absolute: h.absolute.unwrap_or_default(),
    });
    polar_torrent::Request { info_hash, file_idx, sources, filename, episode_hint }
}

mod engine {
    use std::num::NonZeroU32;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
    use std::sync::Arc;

    use polar_torrent::{Engine, Limits};
    use tauri::{AppHandle, Manager};

    use crate::locks::Locked;

    use super::TorrentLimits;

    #[derive(serde::Serialize, Clone)]
    pub struct StepEvent {
        pub id: u32,
        pub step: polar_torrent::Step,
    }

    /// Monotonic step and generation guard serializing `torrent_open` commits and `torrent_close`
    /// so a stale or fire-and-forget close never tears down a newer episode and a cancelled open
    /// never leaks a running download.
    pub struct StepTracker {
        generation: AtomicU64,
        last_step_id: AtomicU32,
        closed_through_step: AtomicU32,
        op_lock: tokio::sync::Mutex<()>,
    }

    impl Default for StepTracker {
        fn default() -> Self {
            Self {
                generation: AtomicU64::new(0),
                last_step_id: AtomicU32::new(0),
                closed_through_step: AtomicU32::new(0),
                op_lock: tokio::sync::Mutex::new(()),
            }
        }
    }

    impl StepTracker {
        fn is_step_closed(&self, step_id: u32) -> bool {
            let closed = self.closed_through_step.load(Ordering::Acquire);
            closed > 0 && step_id <= closed
        }

        /// Marks a new `torrent_open` generation and records its `step_id`.
        /// Returns `None` if `step_id` was already closed or superseded by a newer `step_id`.
        pub fn begin_open(&self, step_id: u32) -> Option<u64> {
            if self.is_step_closed(step_id) {
                return None;
            }
            let prev = self.last_step_id.fetch_max(step_id, Ordering::AcqRel);
            if prev > step_id {
                return None;
            }
            let gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
            if self.is_step_closed(step_id) {
                return None;
            }
            Some(gen)
        }

        pub fn current_gen(&self) -> u64 {
            self.generation.load(Ordering::Acquire)
        }

        pub fn is_open_cancelled(&self, gen: u64, step_id: u32) -> bool {
            self.generation.load(Ordering::Acquire) != gen || self.is_step_closed(step_id)
        }

        /// Advances the generation to cancel any in-flight `torrent_open` (e.g. app backgrounding or exit).
        pub fn cancel_all(&self) {
            self.generation.fetch_add(1, Ordering::AcqRel);
        }

        /// True when `step_id` was cancelled by a close and no newer `torrent_open` started.
        #[cfg(test)]
        pub fn closed_without_successor(&self, gen: u64, step_id: u32) -> bool {
            self.generation.load(Ordering::Acquire) == gen && self.is_step_closed(step_id)
        }

        /// Records a `torrent_close` for `step_id`. Returns `true` if stale (`last_step_id > s`).
        pub fn record_close(&self, step_id: Option<u32>) -> bool {
            if let Some(s) = step_id {
                self.closed_through_step.fetch_max(s, Ordering::AcqRel);
                self.last_step_id.load(Ordering::Acquire) > s
            } else {
                false
            }
        }

        /// Re-checks under `op_lock` whether `torrent_close` should proceed.
        pub fn should_close(&self, step_id: Option<u32>, snap_gen: u64) -> bool {
            if let Some(s) = step_id {
                self.last_step_id.load(Ordering::Acquire) <= s
            } else {
                snap_gen != 0 && self.generation.load(Ordering::Acquire) == snap_gen
            }
        }

        pub async fn lock_op(&self) -> tokio::sync::MutexGuard<'_, ()> {
            self.op_lock.lock().await
        }
    }

    /// The engine while it runs. Starting and stopping take `turn`, so a new
    /// engine never starts while the last one is still emptying the cache.
    pub struct Torrents {
        dir: PathBuf,
        engine: std::sync::Mutex<Option<Arc<Engine>>>,
        turn: tokio::sync::Mutex<()>,
        /// Monotonic generation, step tracking, and `op_lock` for open/close coordination.
        tracker: StepTracker,
    }

    pub fn manage(app: &AppHandle, cache: PathBuf) {
        app.manage(Torrents {
            dir: cache.join("torrent-cache"),
            engine: std::sync::Mutex::new(None),
            turn: tokio::sync::Mutex::new(()),
            tracker: StepTracker::default(),
        });
        #[cfg(target_os = "android")]
        let _ = super::android::APP.set(app.clone());
    }

    pub fn begin_open(app: &AppHandle, step_id: u32) -> Option<u64> {
        let torrents = app.try_state::<Torrents>()?;
        torrents.tracker.begin_open(step_id)
    }

    pub fn current_gen(app: &AppHandle) -> Option<u64> {
        app.try_state::<Torrents>().map(|t| t.tracker.current_gen())
    }

    pub fn cancel_all(app: &AppHandle) {
        if let Some(torrents) = app.try_state::<Torrents>() {
            torrents.tracker.cancel_all();
        }
    }

    pub fn is_open_cancelled(app: &AppHandle, gen: u64, step_id: u32) -> bool {
        app.try_state::<Torrents>().is_none_or(|t| t.tracker.is_open_cancelled(gen, step_id))
    }

    /// True if an engine is already stored OR an in-flight `Engine::start_with` currently holds `turn`.
    pub fn is_running_or_starting(app: &AppHandle) -> bool {
        let Some(torrents) = app.try_state::<Torrents>() else { return false };
        torrents.engine.locked().is_some() || torrents.turn.try_lock().is_err()
    }

    pub fn record_close(app: &AppHandle, step_id: Option<u32>) -> bool {
        app.try_state::<Torrents>().is_none_or(|t| t.tracker.record_close(step_id))
    }

    pub fn should_close(app: &AppHandle, step_id: Option<u32>, snap_gen: u64) -> bool {
        app.try_state::<Torrents>().is_some_and(|t| t.tracker.should_close(step_id, snap_gen))
    }

    pub async fn with_op_lock<F, Fut, R>(app: &AppHandle, f: F) -> Option<R>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = R>,
    {
        let torrents = app.try_state::<Torrents>()?;
        let _guard = torrents.tracker.lock_op().await;
        Some(f().await)
    }

    /// The running engine, started if it isn't (or restarted when `disable_upload` changed).
    pub async fn engine(app: &AppHandle, disable_upload: bool) -> Result<Arc<Engine>, String> {
        let torrents = app.state::<Torrents>();
        let _turn = torrents.turn.lock().await;
        if let Some(existing) = started(app) {
            if existing.upload_disabled() == disable_upload {
                return Ok(existing);
            }
            let old = torrents.engine.locked().take();
            if let Some(old) = old {
                old.shutdown().await;
            }
        }
        let opts = polar_torrent::Options { disable_upload, ..polar_torrent::Options::default() };
        let engine = Engine::start_with(torrents.dir.clone(), opts)
            .await
            .map(Arc::new)
            .map_err(|e| format!("The torrent engine didn't start: {e}"))?;
        *torrents.engine.locked() = Some(engine.clone());
        Ok(engine)
    }

    /// The engine if it runs, without starting it.
    pub fn started(app: &AppHandle) -> Option<Arc<Engine>> {
        app.try_state::<Torrents>()?.engine.locked().clone()
    }

    /// Stop the engine, kept torrents too, and empty its cache; the next
    /// torrent starts a new one. Whether one was running.
    pub async fn stop(app: &AppHandle) -> bool {
        stop_inner(app, None).await
    }

    /// Like [`stop`], but aborts without touching the engine if `generation` advanced
    /// (a newer `torrent_open` arrived while waiting).
    #[cfg(target_os = "android")]
    pub async fn stop_if_gen(app: &AppHandle, expected_gen: u64) -> bool {
        stop_inner(app, Some(expected_gen)).await
    }

    async fn stop_inner(app: &AppHandle, expected_gen: Option<u64>) -> bool {
        let Some(torrents) = app.try_state::<Torrents>() else { return false };
        if expected_gen.is_none() {
            torrents.tracker.cancel_all();
        } else if expected_gen.is_some_and(|g| torrents.tracker.current_gen() != g) {
            return false;
        }
        let _turn = torrents.turn.lock().await;
        if expected_gen.is_some_and(|g| torrents.tracker.current_gen() != g) {
            return false;
        }
        let engine = torrents.engine.locked().take();
        match engine {
            Some(engine) => {
                engine.shutdown().await;
                true
            }
            None => false,
        }
    }

    pub fn limits(l: TorrentLimits) -> Limits {
        let cache_bytes = if l.cache_gb > 0.0 { (l.cache_gb * 1e9) as u64 } else { 0 };
        let bps = |mbps: f64| NonZeroU32::new((mbps * 125_000.0).min(f64::from(u32::MAX)) as u32);
        let disable_upload = l.upload_mbps <= 0.0;
        Limits {
            cache_bytes,
            download_bps: bps(l.download_mbps),
            upload_bps: if disable_upload { None } else { bps(l.upload_mbps) },
            disable_upload,
            keep_sharing: l.keep_sharing && !disable_upload,
        }
    }
}

pub use engine::manage;

/// Android: the activity's background timer (gen/android MainActivity.kt).
#[cfg(target_os = "android")]
mod android {
    use jni::objects::JObject;
    use jni::JNIEnv;
    use tauri::{AppHandle, Emitter};

    pub static APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

    /// The app has been in the background for the grace period: stop the
    /// engine whatever the settings, and tell a player still open.
    #[no_mangle]
    pub extern "system" fn Java_app_getpolar_desktop_TorrentEngine_background<'a>(
        _env: JNIEnv<'a>,
        _this: JObject<'a>,
    ) {
        let Some(app) = APP.get().cloned() else { return };
        // Advance StepTracker immediately so any in-flight `torrent_open` aborts before committing.
        super::engine::cancel_all(&app);
        if !super::engine::is_running_or_starting(&app) {
            return;
        }
        tauri::async_runtime::spawn(async move {
            // The player hears first, so the dead link's error doesn't send it on to the next source.
            let _ = app.emit("player://torrent-stopped", ());
            if super::engine::stop(&app).await {
                tracing::info!("torrent engine stopped: the app was in the background");
            }
        });
    }
}

/// Start playing `stream`'s torrent (replacing the one playing) and return
/// the link the player opens. Steps go out as `player://torrent` with `step_id`.
#[tauri::command]
pub async fn torrent_open(
    app: AppHandle,
    stream: Stream,
    limits: TorrentLimits,
    step_id: u32,
    episode_hint: Option<TorrentEpisodeHint>,
) -> Result<TorrentLink, CmdError> {
    use std::sync::Arc;
    use tauri::Emitter;

    let info_hash =
        stream.info_hash.clone().ok_or_else(|| CmdError::Unsupported("This source isn't a torrent.".into()))?;
    let filename = stream_filename(&stream);
    let request = build_request(
        info_hash,
        stream.file_idx.map(|i| i as usize),
        stream.sources.unwrap_or_default(),
        filename,
        episode_hint,
    );
    let parsed_limits = engine::limits(limits);
    let Some(gen) = engine::begin_open(&app, step_id) else {
        return Err(CmdError::Source("Cancelled by a newer source.".into()));
    };
    let engine = engine::engine(&app, parsed_limits.disable_upload).await.map_err(CmdError::Source)?;
    // Reserve our exact engine generation under `op_lock` only if this open is still live and
    // targets the active engine instance, so a stale open can never bump `engine.generation` or
    // evict a newer torrent.
    let eng_gen = engine::with_op_lock(&app, || async {
        if engine::is_open_cancelled(&app, gen, step_id) {
            return None;
        }
        if !engine::started(&app).is_some_and(|cur| Arc::ptr_eq(&cur, &engine)) {
            return None;
        }
        Some(engine.reserve_generation())
    })
    .await
    .flatten();
    let Some(eng_gen) = eng_gen else {
        return Err(CmdError::Source("Cancelled by a newer source.".into()));
    };
    let emitter = app.clone();
    let on_step: polar_torrent::OnStep = Arc::new(move |step| {
        let _ = emitter.emit("player://torrent", engine::StepEvent { id: step_id, step });
    });
    let opened =
        engine.open_for_generation(eng_gen, &request, parsed_limits, on_step).await.map_err(CmdError::Source)?;
    // Serialize commit check with `torrent_close` / superseding opens: whenever cancelled (or the
    // engine was replaced), close our exact `eng_gen` (which is a safe no-op if a newer generation
    // already superseded `eng_gen`, and tears down our torrent if no successor replaced it).
    let cancelled = engine::with_op_lock(&app, || async {
        let superseded_engine = !engine::started(&app).is_some_and(|cur| Arc::ptr_eq(&cur, &engine));
        if engine::is_open_cancelled(&app, gen, step_id) || superseded_engine {
            let cancel_limits = polar_torrent::Limits { keep_sharing: false, ..parsed_limits };
            engine.close_if_generation(eng_gen, cancel_limits).await;
            true
        } else {
            false
        }
    })
    .await
    .unwrap_or(true);
    if cancelled {
        return Err(CmdError::Source("Cancelled by a newer source.".into()));
    }
    Ok(TorrentLink { url: opened.url, size: opened.size })
}

/// The player closed: stop the torrent (and delete its files) unless the
/// user keeps sharing after playback. Optional `step_id` guards against a stale
/// fire-and-forget close arriving after a newer `torrent_open`.
#[tauri::command]
pub async fn torrent_close(app: AppHandle, limits: TorrentLimits, step_id: Option<u32>) {
    if engine::record_close(&app, step_id) {
        return;
    }
    let Some(snap_gen) = engine::current_gen(&app) else { return };
    if step_id.is_none() && snap_gen == 0 {
        return;
    }
    let parsed_limits = engine::limits(limits);
    let closed_gen = engine::with_op_lock(&app, || async {
        let eng_and_gen = engine::started(&app).map(|eng| (eng.current_generation(), eng));
        if !engine::should_close(&app, step_id, snap_gen) {
            return None;
        }
        let close_gen = engine::current_gen(&app)?;
        if let Some((eng_gen, eng)) = eng_and_gen {
            eng.close_if_generation(eng_gen, parsed_limits).await;
        }
        Some(close_gen)
    })
    .await
    .flatten();
    let Some(_close_gen) = closed_gen else { return };
    #[cfg(target_os = "android")]
    if !parsed_limits.keep_sharing {
        // Defer full engine shutdown briefly so rapid source switching reuses the warm
        // engine & DHT without hitting `Session::stop()`'s 1 s sleep; if the player truly
        // closed, the engine shuts down cleanly so it never runs unseen.
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
            let _ = engine::stop_if_gen(&handle, _close_gen).await;
        });
    }
}

/// Whether `url` is a link the engine handed out (played as is: no link
/// check, no add-on headers).
pub fn owns(app: &AppHandle, url: &str) -> bool {
    engine::started(app).is_some_and(|e| e.owns(url))
}

/// App exit: stop the engine and empty its cache, waiting a few seconds at most.
pub fn shutdown(app: &AppHandle) {
    engine::cancel_all(app);
    if engine::is_running_or_starting(app) {
        tauri::async_runtime::block_on(async {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(3), engine::stop(app)).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_from_settings() {
        let l =
            engine::limits(TorrentLimits { cache_gb: 2.5, download_mbps: 8.0, upload_mbps: 4.0, keep_sharing: true });
        assert_eq!(l.cache_bytes, 2_500_000_000);
        assert_eq!(l.download_bps.map(|r| r.get()), Some(1_000_000));
        assert_eq!(l.upload_bps.map(|r| r.get()), Some(500_000));
        assert!(!l.disable_upload);
        assert!(l.keep_sharing);
        let zero_upload = engine::limits(TorrentLimits { keep_sharing: true, ..TorrentLimits::default() });
        assert_eq!(
            (
                zero_upload.cache_bytes,
                zero_upload.download_bps,
                zero_upload.upload_bps,
                zero_upload.disable_upload,
                zero_upload.keep_sharing,
            ),
            (0, None, None, true, false)
        );
    }

    #[test]
    fn stale_step_close_never_kills_newer_episode() {
        let tracker = engine::StepTracker::default();
        let g1 = tracker.begin_open(1).expect("ep1 open");
        let g2 = tracker.begin_open(2).expect("ep2 open");
        assert_ne!(g1, g2);
        // Late close for ep1 must be recognized as stale and rejected.
        assert!(tracker.record_close(Some(1)));
        assert!(!tracker.should_close(Some(1), g2));
        // ep2 remains live and uncancelled.
        assert!(!tracker.is_open_cancelled(g2, 2));
        // Closing ep2 itself succeeds.
        assert!(!tracker.record_close(Some(2)));
        assert!(tracker.should_close(Some(2), g2));
    }

    #[test]
    fn close_before_or_during_open_aborts_open_without_leak() {
        let tracker = engine::StepTracker::default();
        // Close arrives before open starts: open is rejected immediately.
        assert!(!tracker.record_close(Some(1)));
        assert!(tracker.begin_open(1).is_none());

        // Close arrives while open(2) is in flight: open detects cancellation without successor.
        let g2 = tracker.begin_open(2).expect("ep2 open");
        assert!(!tracker.record_close(Some(2)));
        assert!(tracker.is_open_cancelled(g2, 2));
        assert!(tracker.closed_without_successor(g2, 2));

        // Once ep3 starts, ep2 is cancelled WITH a successor so ep2 must NOT close ep3.
        let g3 = tracker.begin_open(3).expect("ep3 open");
        assert!(tracker.is_open_cancelled(g2, 2));
        assert!(!tracker.closed_without_successor(g2, 2));
        assert!(!tracker.is_open_cancelled(g3, 3));
    }

    #[test]
    fn legacy_none_close_aborts_if_newer_open_started() {
        let tracker = engine::StepTracker::default();
        assert!(!tracker.should_close(None, 0));
        let g1 = tracker.begin_open(1).expect("ep1");
        assert!(tracker.should_close(None, g1));
        let _g2 = tracker.begin_open(2).expect("ep2");
        assert!(!tracker.should_close(None, g1));
    }

    #[test]
    fn episode_hint_deserializes_camel_case_and_partial_fields() {
        let full: TorrentEpisodeHint = serde_json::from_str(r#"{"season":3,"episode":17,"absolute":[54]}"#).unwrap();
        assert_eq!(full, TorrentEpisodeHint { season: Some(3), episode: Some(17), absolute: Some(vec![54]) });
        let partial: TorrentEpisodeHint = serde_json::from_str(r#"{"season":2}"#).unwrap();
        assert_eq!(partial, TorrentEpisodeHint { season: Some(2), episode: None, absolute: None });
        let nulls: TorrentEpisodeHint =
            serde_json::from_str(r#"{"season":null,"episode":null,"absolute":null}"#).unwrap();
        assert_eq!(nulls, TorrentEpisodeHint::default());
    }

    #[test]
    fn cancel_all_cancels_inflight_open_without_blocking_future_opens() {
        let tracker = engine::StepTracker::default();
        let g1 = tracker.begin_open(1).expect("ep1");
        assert!(!tracker.is_open_cancelled(g1, 1));
        tracker.cancel_all();
        assert!(tracker.is_open_cancelled(g1, 1));
        // Future opens after returning to foreground still succeed.
        let g2 = tracker.begin_open(2).expect("ep2");
        assert!(g2 > g1);
        assert!(!tracker.is_open_cancelled(g2, 2));
    }

    #[test]
    fn extracts_trimmed_filename_from_behavior_hints() {
        let mut s = Stream::default();
        assert_eq!(stream_filename(&s), None);
        s.behavior_hints = Some(serde_json::json!({ "filename": "  Silver.Harbor.S02E05.1080p.mkv  " }));
        assert_eq!(stream_filename(&s).as_deref(), Some("Silver.Harbor.S02E05.1080p.mkv"));
        s.behavior_hints = Some(serde_json::json!({ "filename": "   " }));
        assert_eq!(stream_filename(&s), None);
    }
}
