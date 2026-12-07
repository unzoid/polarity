//! Keyless native scrub thumbnails (`thumbfast`-style fallback when Seekr has no
//! sprite track).
//!
//! Spawns a single lightweight headless `mpv` worker lazily on the first hover
//! request (desktop, when an `mpv` executable is available), scales keyframes
//! down to 320px inside mpv, captures tiny ~8–12 KiB JPEGs, caches them in a
//! memory-bounded LRU ([`polar_player::thumbs::ThumbCache`]), coalesces rapid
//! hover sweeps ("latest wins"), and shuts the worker down automatically after
//! 45 seconds of idle time, on stop, or on app exit.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use polar_player::thumbs::ThumbResponse;

use super::SourceInfo;

/// Whether this device can generate keyless native thumbnails.
pub(super) fn available() -> bool {
    imp::available()
}

/// Per-app thumbnail engine owned by [`super::Mpv`].
#[derive(Default)]
pub(super) struct ThumbEngine {
    inner: Arc<imp::Inner>,
}

impl ThumbEngine {
    /// Reset state for a new playback load: cancels any queued hover, clears the
    /// cache and circuit breaker for `load`, and lets the worker unload the old file.
    pub(super) fn reset(&self, load: u64) {
        imp::reset(&self.inner, load);
    }

    /// Stop playback: cancels pending requests and tears down any idle worker
    /// right away so no background `mpv` sits around while browsing.
    pub(super) fn stop(&self) {
        imp::stop(&self.inner);
    }

    /// Grab (or return from LRU cache) a thumbnail near `time_s` for `source`.
    /// Yields without opening a remote connection while main playback is `buffering`.
    pub(super) async fn grab(
        &self,
        source: SourceInfo,
        time_s: f64,
        duration_s: f64,
        buffering: &Arc<AtomicBool>,
    ) -> ThumbResponse {
        imp::grab(&self.inner, source, time_s, duration_s, buffering).await
    }
}

#[cfg(not(desktop))]
mod imp {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    use polar_player::thumbs::{ThumbResponse, ThumbUnavailable};

    use crate::player::SourceInfo;

    #[derive(Default)]
    pub(super) struct Inner;

    pub(super) fn available() -> bool {
        false
    }

    pub(super) fn reset(_inner: &Inner, _load: u64) {}

    pub(super) fn stop(_inner: &Inner) {}

    pub(super) async fn grab(
        _inner: &Inner,
        _source: SourceInfo,
        _time_s: f64,
        _duration_s: f64,
        _buffering: &Arc<AtomicBool>,
    ) -> ThumbResponse {
        ThumbResponse::Unavailable { reason: ThumbUnavailable::ThisDevice }
    }
}

#[cfg(desktop)]
mod imp {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};
    use std::time::Duration;

    use base64::Engine as _;
    use polar_player::thumbs::{
        display_size, quantize, CircuitBreaker, ThumbCache, ThumbFrame, ThumbResponse, ThumbUnavailable,
        THUMB_MAX_WIDTH,
    };
    use serde_json::{json, Value};
    use tokio::sync::{oneshot, Notify};

    use crate::locks::Locked;
    use crate::player::ipc::HeadlessMpv;
    use crate::player::{mpv_binary, SourceInfo};

    /// Shut down the headless thumbnail mpv after this much idle time.
    const IDLE_TIMEOUT: Duration = Duration::from_secs(45);
    /// Maximum wait for opening the stream in the second reader.
    const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
    /// Maximum wait for a single keyframe seek.
    const SEEK_TIMEOUT: Duration = Duration::from_secs(4);
    /// Maximum wait for writing one scaled JPEG screenshot.
    const SHOT_TIMEOUT: Duration = Duration::from_secs(3);

    pub(super) fn available() -> bool {
        mpv_binary().is_some()
    }

    struct PendingJob {
        gen: u64,
        source: SourceInfo,
        bucket: u32,
        target_s: f64,
        buffering: Arc<AtomicBool>,
        reply: oneshot::Sender<ThumbResponse>,
    }

    #[derive(Default)]
    pub(super) struct Inner {
        cache: StdMutex<ThumbCache>,
        breaker: StdMutex<CircuitBreaker>,
        gen: AtomicU64,
        stop_requested: AtomicBool,
        worker_running: AtomicBool,
        pending: StdMutex<Option<PendingJob>>,
        notify: Notify,
    }

    pub(super) fn reset(inner: &Inner, load: u64) {
        inner.gen.fetch_add(1, Ordering::SeqCst);
        inner.cache.locked().clear_for(load);
        inner.breaker.locked().reset(load);
        if let Some(old) = inner.pending.locked().take() {
            let _ = old.reply.send(ThumbResponse::Superseded);
        }
        inner.notify.notify_one();
    }

    pub(super) fn stop(inner: &Inner) {
        inner.stop_requested.store(true, Ordering::SeqCst);
        reset(inner, 0);
    }

    pub(super) async fn grab(
        inner: &Arc<Inner>,
        source: SourceInfo,
        time_s: f64,
        duration_s: f64,
        buffering: &Arc<AtomicBool>,
    ) -> ThumbResponse {
        if source.torrent {
            return ThumbResponse::Unavailable { reason: ThumbUnavailable::Torrent };
        }
        if mpv_binary().is_none() {
            return ThumbResponse::Unavailable { reason: ThumbUnavailable::NoReader };
        }
        if let Some(reason) = inner.breaker.locked().tripped(source.load) {
            return ThumbResponse::Unavailable { reason };
        }
        let Some((bucket, target_s)) = quantize(time_s, duration_s) else {
            return ThumbResponse::Unavailable { reason: ThumbUnavailable::Live };
        };
        if let Some(cached) = inner.cache.locked().get(source.load, bucket) {
            return ThumbResponse::ready(cached, bucket);
        }
        // Yield remote thumbnail grabs while main playback is buffering so a second HTTP
        // connection never steals bandwidth or triggers CDN rate-limits.
        if polar_player::allow::is_web_url(&source.url) && buffering.load(Ordering::Acquire) {
            return ThumbResponse::Superseded;
        }

        inner.stop_requested.store(false, Ordering::SeqCst);
        let gen = inner.gen.load(Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        let job = PendingJob { gen, source, bucket, target_s, buffering: Arc::clone(buffering), reply: tx };
        if let Some(old) = inner.pending.locked().replace(job) {
            let _ = old.reply.send(ThumbResponse::Superseded);
        }

        if inner.worker_running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
            tauri::async_runtime::spawn(worker_loop(inner.clone()));
        }
        inner.notify.notify_one();

        rx.await.unwrap_or(ThumbResponse::Superseded)
    }

    /// Resets `worker_running` on panic/cancel; disarmed before clean handoff so it
    /// never clobbers a newly spawned worker.
    struct RunningGuard {
        inner: Arc<Inner>,
        armed: bool,
    }
    impl Drop for RunningGuard {
        fn drop(&mut self) {
            if self.armed {
                self.inner.worker_running.store(false, Ordering::SeqCst);
            }
        }
    }

    struct OpenedVideo {
        load: u64,
        size: (u32, u32),
        last_pts: Option<f64>,
    }

    impl OpenedVideo {
        /// Returns `true` when already positioned within 0.4 s of `target_s`; otherwise clears
        /// `last_pts` BEFORE seeking so a post-seek supersession bailout never leaves stale PTS.
        fn prepare_seek(&mut self, target_s: f64) -> bool {
            let already_here = self.last_pts.is_some_and(|p| (p - target_s).abs() < 0.4);
            if !already_here {
                self.last_pts = None;
            }
            already_here
        }
    }

    enum OpenOutcome {
        Ok(OpenedVideo),
        Live,
        Failed,
    }

    fn try_exit_worker(
        inner: &Inner,
        guard: &mut RunningGuard,
        opened: &mut Option<OpenedVideo>,
        worker: &mut Option<ThumbWorker>,
    ) -> bool {
        *opened = None;
        drop(worker.take());
        guard.armed = false;
        inner.worker_running.store(false, Ordering::SeqCst);
        if inner.pending.locked().is_some()
            && !inner.stop_requested.load(Ordering::SeqCst)
            && inner.worker_running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok()
        {
            guard.armed = true;
            return false;
        }
        true
    }

    fn finish_failure(
        reason: Option<ThumbUnavailable>,
        reply: oneshot::Sender<ThumbResponse>,
        opened: &mut Option<OpenedVideo>,
        worker: &mut Option<ThumbWorker>,
    ) {
        if let Some(reason) = reason {
            *opened = None;
            drop(worker.take());
            let _ = reply.send(ThumbResponse::Unavailable { reason });
        } else {
            let _ = reply.send(ThumbResponse::Superseded);
        }
    }

    async fn worker_loop(inner: Arc<Inner>) {
        let mut guard = RunningGuard { inner: inner.clone(), armed: true };
        let mut worker: Option<ThumbWorker> = None;
        let mut opened: Option<OpenedVideo> = None;
        let mut opened_gen = inner.gen.load(Ordering::SeqCst);

        loop {
            if inner.stop_requested.load(Ordering::SeqCst) {
                if try_exit_worker(&inner, &mut guard, &mut opened, &mut worker) {
                    break;
                }
                continue;
            }

            // Check generation resets BEFORE popping `pending` so a reset immediately invalidates
            // `opened` (and releases the previous stream's socket) even when a new hover arrived.
            let cur_gen = inner.gen.load(Ordering::SeqCst);
            if cur_gen != opened_gen {
                let had_open = opened.take().is_some();
                opened_gen = cur_gen;
                if had_open {
                    let timed_out = match worker.as_mut() {
                        Some(w) => tokio::time::timeout(SHOT_TIMEOUT, w.0.command(json!(["stop"]))).await.is_err(),
                        None => false,
                    };
                    if timed_out {
                        drop(worker.take());
                    }
                }
            }

            let job = inner.pending.locked().take();
            let Some(job) = job else {
                if inner.gen.load(Ordering::SeqCst) != opened_gen {
                    continue;
                }
                if tokio::time::timeout(IDLE_TIMEOUT, inner.notify.notified()).await.is_err()
                    && try_exit_worker(&inner, &mut guard, &mut opened, &mut worker)
                {
                    break;
                }
                continue;
            };

            if job.gen != inner.gen.load(Ordering::SeqCst) {
                let _ = job.reply.send(ThumbResponse::Superseded);
                continue;
            }
            if let Some(reason) = inner.breaker.locked().tripped(job.source.load) {
                let _ = job.reply.send(ThumbResponse::Unavailable { reason });
                continue;
            }
            if let Some(cached) = inner.cache.locked().get(job.source.load, job.bucket) {
                let _ = job.reply.send(ThumbResponse::ready(cached, job.bucket));
                continue;
            }
            if polar_player::allow::is_web_url(&job.source.url) && job.buffering.load(Ordering::Acquire) {
                let _ = job.reply.send(ThumbResponse::Superseded);
                continue;
            }

            // Start the headless mpv process lazily.
            if worker.is_none() {
                match ThumbWorker::start().await {
                    Some(w) => worker = Some(w),
                    None => {
                        let reason = inner.breaker.locked().trip(job.source.load, ThumbUnavailable::NoReader);
                        let _ = job.reply.send(ThumbResponse::Unavailable { reason });
                        continue;
                    }
                }
            }

            // Open the active video if not yet open (or if load changed).
            let needs_open = opened.as_ref().is_none_or(|o| o.load != job.source.load);
            if needs_open {
                opened = None;
                let w = worker.as_mut().unwrap();
                match tokio::time::timeout(OPEN_TIMEOUT, w.open(job.source.load, &job.source.url, &job.source.fields))
                    .await
                {
                    Ok(OpenOutcome::Ok(v)) => {
                        opened = Some(v);
                        opened_gen = job.gen;
                    }
                    Ok(OpenOutcome::Live) => {
                        let reason = inner.breaker.locked().trip(job.source.load, ThumbUnavailable::Live);
                        let _ = job.reply.send(ThumbResponse::Unavailable { reason });
                        continue;
                    }
                    Ok(OpenOutcome::Failed) | Err(_) => {
                        drop(worker.take());
                        let reason = inner.breaker.locked().trip(job.source.load, ThumbUnavailable::NotOpened);
                        tracing::debug!("scrub thumbnails: source couldn't be opened in second reader");
                        let _ = job.reply.send(ThumbResponse::Unavailable { reason });
                        continue;
                    }
                }
            }

            // Bail early if a newer load or hover replaced this job, or main playback started buffering.
            if job.gen != inner.gen.load(Ordering::SeqCst)
                || inner.pending.locked().is_some()
                || (polar_player::allow::is_web_url(&job.source.url) && job.buffering.load(Ordering::Acquire))
            {
                let _ = job.reply.send(ThumbResponse::Superseded);
                continue;
            }

            let w = worker.as_mut().unwrap();
            let v = opened.as_mut().unwrap();

            // Seek unless already sitting on this keyframe. Clear `last_pts` BEFORE invoking `seek`
            // so a supersession bailout after `seek` returns never leaves a stale timestamp behind.
            let seek_res = if v.prepare_seek(job.target_s) {
                Ok(Ok(true))
            } else {
                tokio::time::timeout(SEEK_TIMEOUT, w.0.seek(job.target_s, "absolute+keyframes")).await
            };

            match seek_res {
                Ok(Ok(true)) => {}
                Ok(Ok(false)) => {
                    let reason = inner.breaker.locked().note_refusal(job.source.load);
                    finish_failure(reason, job.reply, &mut opened, &mut worker);
                    continue;
                }
                Ok(Err(())) | Err(_) => {
                    // Timeout leaves `HeadlessMpv`'s IPC stream/event queue desynced: drop it immediately.
                    opened = None;
                    drop(worker.take());
                    let reason = inner.breaker.locked().note_reopen(job.source.load);
                    finish_failure(reason, job.reply, &mut opened, &mut worker);
                    continue;
                }
            }

            // Bail early if a newer hover or load arrived while seeking (avoids wasted JPEG capture + disk I/O).
            if job.gen != inner.gen.load(Ordering::SeqCst) || inner.pending.locked().is_some() {
                let _ = job.reply.send(ThumbResponse::Superseded);
                continue;
            }

            // Capture the scaled JPEG frame.
            let pts = match tokio::time::timeout(SHOT_TIMEOUT, w.0.command(json!(["get_property", "time-pos"]))).await {
                Ok(val) => val.and_then(|t| t.as_f64()).filter(|t| t.is_finite()).unwrap_or(job.target_s),
                Err(_) => {
                    opened = None;
                    drop(worker.take());
                    let reason = inner.breaker.locked().note_reopen(job.source.load);
                    finish_failure(reason, job.reply, &mut opened, &mut worker);
                    continue;
                }
            };
            let bytes = match tokio::time::timeout(SHOT_TIMEOUT, w.0.screenshot("jpg")).await {
                Ok(Some(bytes)) => bytes,
                Ok(None) => {
                    let reason = inner.breaker.locked().note_refusal(job.source.load);
                    finish_failure(reason, job.reply, &mut opened, &mut worker);
                    continue;
                }
                Err(_) => {
                    opened = None;
                    drop(worker.take());
                    let reason = inner.breaker.locked().note_reopen(job.source.load);
                    finish_failure(reason, job.reply, &mut opened, &mut worker);
                    continue;
                }
            };

            let data_url =
                format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
            let frame = ThumbFrame { data_url, width: v.size.0, height: v.size.1, pts };
            v.last_pts = Some(pts);
            inner.breaker.locked().note_success(job.source.load);
            inner.cache.locked().insert(job.source.load, job.bucket, frame.clone());
            let _ = job.reply.send(ThumbResponse::ready(frame, job.bucket));
        }
    }

    /// Dedicated headless `mpv` subprocess for keyframe JPEG grabs, torn down on drop.
    struct ThumbWorker(HeadlessMpv);

    impl ThumbWorker {
        async fn start() -> Option<Self> {
            let scale_vf = format!("--vf=scale={THUMB_MAX_WIDTH}:-2");
            let base = [
                "--hr-seek=no",
                "--vd-lavc-skipframe=nonkey",
                "--screenshot-format=jpg",
                "--screenshot-jpeg-quality=72",
            ];
            let scaled = [base[0], base[1], base[2], base[3], scale_vf.as_str()];
            HeadlessMpv::start("thumb", &scaled, Some(&base)).await.map(Self)
        }

        async fn open(&mut self, load: u64, url: &str, fields: &[String]) -> OpenOutcome {
            if !self.0.load_url(url, fields).await {
                return OpenOutcome::Failed;
            }
            let duration = self
                .0
                .command(json!(["get_property", "duration"]))
                .await
                .and_then(|d| d.as_f64())
                .filter(|d| d.is_finite() && *d > 0.0);
            if duration.is_none() {
                return OpenOutcome::Live;
            }
            let params = self.0.command(json!(["get_property", "video-params"])).await;
            let int = |k: &str| params.as_ref().and_then(|p| p.get(k)).and_then(Value::as_i64).unwrap_or(0);
            let size = display_size(int("w"), int("h"), int("dw"), int("dh"));
            OpenOutcome::Ok(OpenedVideo { load, size, last_pts: None })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn prepare_seek_clears_last_pts_before_seek_so_supersession_never_leaves_stale_pts() {
            let mut v = OpenedVideo { load: 1, size: (320, 180), last_pts: Some(10.0) };
            // Within 0.4s: reuses current frame and keeps `last_pts`.
            assert!(v.prepare_seek(10.2));
            assert_eq!(v.last_pts, Some(10.0));

            // Seeking elsewhere clears `last_pts` immediately (before the seek + supersession check).
            assert!(!v.prepare_seek(500.0));
            assert_eq!(v.last_pts, None);

            // If that seek was superseded before capture, a later hover back near 10.0 MUST seek again.
            assert!(!v.prepare_seek(10.1));
        }

        #[test]
        fn reset_bumps_gen_and_supersedes_queued_job() {
            let inner = Inner::default();
            let (tx, mut rx) = oneshot::channel();
            *inner.pending.locked() = Some(PendingJob {
                gen: 0,
                source: SourceInfo {
                    load: 1,
                    url: "https://media.example.invalid/ep1.mkv".into(),
                    fields: Vec::new(),
                    probe_url: None,
                    probe_headers: Vec::new(),
                    torrent: false,
                },
                bucket: 1,
                target_s: 10.0,
                buffering: Arc::new(AtomicBool::new(false)),
                reply: tx,
            });
            reset(&inner, 2);
            assert_eq!(inner.gen.load(Ordering::SeqCst), 1);
            assert!(inner.pending.locked().is_none());
            assert!(matches!(rx.try_recv(), Ok(ThumbResponse::Superseded)));
        }
    }
}
