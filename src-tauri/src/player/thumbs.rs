//! Keyless native scrub thumbnails (`thumbfast`-style fallback when Seekr has no
//! sprite track).
//!
//! Spawns a single lightweight headless `mpv` worker lazily on the first hover
//! request (desktop, when an `mpv` executable is available), scales keyframes
//! down to 320px inside mpv, captures tiny ~8–12 KiB JPEGs, caches them in a
//! memory-bounded LRU ([`polar_player::thumbs::ThumbCache`]), coalesces rapid
//! hover sweeps ("latest wins"), and shuts the worker down automatically after
//! 45 seconds of idle time, on stop, or on app exit.

use std::sync::Arc;

use polar_player::thumbs::ThumbResponse;

use super::SourceInfo;

/// Whether this device can generate keyless native thumbnails.
pub(super) fn available() -> bool {
    imp::available()
}

/// Kill any running thumbnail worker processes immediately (app exit).
pub(super) fn kill_all() {
    imp::kill_all();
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
    pub(super) async fn grab(&self, source: SourceInfo, time_s: f64, duration_s: f64) -> ThumbResponse {
        imp::grab(&self.inner, source, time_s, duration_s).await
    }
}

#[cfg(not(desktop))]
mod imp {
    use polar_player::thumbs::{ThumbResponse, ThumbUnavailable};

    use crate::player::SourceInfo;

    #[derive(Default)]
    pub(super) struct Inner;

    pub(super) fn available() -> bool {
        false
    }

    pub(super) fn kill_all() {}

    pub(super) fn reset(_inner: &Inner, _load: u64) {}

    pub(super) fn stop(_inner: &Inner) {}

    pub(super) async fn grab(_inner: &Inner, _source: SourceInfo, _time_s: f64, _duration_s: f64) -> ThumbResponse {
        ThumbResponse::Unavailable { reason: ThumbUnavailable::ThisDevice }
    }
}

#[cfg(desktop)]
mod imp {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};
    use std::time::Duration;

    use base64::Engine as _;
    use polar_player::thumbs::{
        display_size, quantize, CircuitBreaker, ThumbCache, ThumbFrame, ThumbResponse, ThumbUnavailable,
        THUMB_MAX_WIDTH,
    };
    use serde_json::{json, Value};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, ReadHalf, WriteHalf};
    use tokio::sync::{oneshot, Notify};

    use crate::locks::Locked;
    use crate::player::ipc::{self, Stream};
    use crate::player::{
        kill_process, launch, mpv_binary, note_modern_args, shots_dir, try_modern_args, Process, SourceInfo,
    };

    /// Shut down the headless thumbnail mpv after this much idle time.
    const IDLE_TIMEOUT: Duration = Duration::from_secs(45);
    /// Maximum wait for opening the stream in the second reader.
    const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
    /// Maximum wait for a single keyframe seek.
    const SEEK_TIMEOUT: Duration = Duration::from_secs(4);
    /// Maximum wait for writing one scaled JPEG screenshot.
    const SHOT_TIMEOUT: Duration = Duration::from_secs(3);

    /// All live thumbnail mpv processes, so [`kill_all`] never leaves an orphan on exit.
    static RUNNING: StdMutex<Vec<(u64, Process)>> = StdMutex::new(Vec::new());

    pub(super) fn available() -> bool {
        mpv_binary().is_some()
    }

    pub(super) fn kill_all() {
        for (_, child) in RUNNING.locked().drain(..) {
            kill_process(&child);
        }
    }

    struct PendingJob {
        gen: u64,
        source: SourceInfo,
        bucket: u32,
        target_s: f64,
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

    pub(super) async fn grab(inner: &Arc<Inner>, source: SourceInfo, time_s: f64, duration_s: f64) -> ThumbResponse {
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

        inner.stop_requested.store(false, Ordering::SeqCst);
        let gen = inner.gen.load(Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        let job = PendingJob { gen, source, bucket, target_s, reply: tx };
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

    enum OpenOutcome {
        Ok(OpenedVideo),
        Live,
        Failed,
    }

    async fn worker_loop(inner: Arc<Inner>) {
        let mut guard = RunningGuard { inner: inner.clone(), armed: true };
        let mut worker: Option<ThumbWorker> = None;
        let mut opened: Option<OpenedVideo> = None;
        let mut opened_gen = inner.gen.load(Ordering::SeqCst);

        loop {
            if inner.stop_requested.load(Ordering::SeqCst) {
                opened = None;
                drop(worker.take());
                // Disarm before releasing the flag so a newly spawned worker can't be clobbered.
                guard.armed = false;
                inner.worker_running.store(false, Ordering::SeqCst);
                if inner.pending.locked().is_some()
                    && !inner.stop_requested.load(Ordering::SeqCst)
                    && inner.worker_running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok()
                {
                    guard.armed = true;
                    continue;
                }
                break;
            }

            let job = inner.pending.locked().take();
            let Some(job) = job else {
                // If a reset happened while idle, unload the previous stream so we don't hold its socket.
                let cur_gen = inner.gen.load(Ordering::SeqCst);
                if cur_gen != opened_gen {
                    opened = None;
                    opened_gen = cur_gen;
                    if let Some(w) = worker.as_mut() {
                        let _ = w.command(json!(["stop"])).await;
                    }
                }
                if tokio::time::timeout(IDLE_TIMEOUT, inner.notify.notified()).await.is_err() {
                    // Idle timeout: tear down worker to release RAM and any open connection.
                    opened = None;
                    drop(worker.take());
                    // Race-free exit: disarm, release flag, and re-check pending.
                    guard.armed = false;
                    inner.worker_running.store(false, Ordering::SeqCst);
                    if inner.pending.locked().is_some()
                        && !inner.stop_requested.load(Ordering::SeqCst)
                        && inner
                            .worker_running
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                    {
                        guard.armed = true;
                        continue;
                    }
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

            // Bail early if a newer load or hover replaced this job while we were opening.
            if job.gen != inner.gen.load(Ordering::SeqCst) || inner.pending.locked().is_some() {
                let _ = job.reply.send(ThumbResponse::Superseded);
                continue;
            }

            let w = worker.as_mut().unwrap();
            let v = opened.as_mut().unwrap();

            // Seek unless already sitting on this keyframe.
            let already_here = v.last_pts.is_some_and(|p| (p - job.target_s).abs() < 0.4);
            let seek_ok = if already_here {
                Ok(true)
            } else {
                match tokio::time::timeout(SEEK_TIMEOUT, w.seek(job.target_s)).await {
                    Ok(res) => res,
                    Err(_) => Ok(false),
                }
            };

            match seek_ok {
                Ok(true) => {}
                Ok(false) => {
                    if let Some(reason) = inner.breaker.locked().note_refusal(job.source.load) {
                        opened = None;
                        drop(worker.take());
                        let _ = job.reply.send(ThumbResponse::Unavailable { reason });
                    } else {
                        let _ = job.reply.send(ThumbResponse::Superseded);
                    }
                    continue;
                }
                Err(()) => {
                    // EOF or broken pipe: drop worker and let circuit breaker decide whether to retry.
                    opened = None;
                    drop(worker.take());
                    if let Some(reason) = inner.breaker.locked().note_reopen(job.source.load) {
                        let _ = job.reply.send(ThumbResponse::Unavailable { reason });
                    } else {
                        let _ = job.reply.send(ThumbResponse::Superseded);
                    }
                    continue;
                }
            }

            // Bail early if a newer hover or load arrived while seeking (avoids wasted JPEG capture + disk I/O).
            if job.gen != inner.gen.load(Ordering::SeqCst) || inner.pending.locked().is_some() {
                let _ = job.reply.send(ThumbResponse::Superseded);
                continue;
            }

            // Capture the scaled JPEG frame.
            let pts = w
                .command(json!(["get_property", "time-pos"]))
                .await
                .and_then(|t| t.as_f64())
                .filter(|t| t.is_finite())
                .unwrap_or(job.target_s);
            let shot = tokio::time::timeout(SHOT_TIMEOUT, w.capture_jpeg()).await.ok().flatten();
            let Some(bytes) = shot else {
                if let Some(reason) = inner.breaker.locked().note_refusal(job.source.load) {
                    opened = None;
                    drop(worker.take());
                    let _ = job.reply.send(ThumbResponse::Unavailable { reason });
                } else {
                    let _ = job.reply.send(ThumbResponse::Superseded);
                }
                continue;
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
    struct ThumbWorker {
        n: u64,
        child: Process,
        dir: PathBuf,
        reader: BufReader<ReadHalf<Stream>>,
        writer: WriteHalf<Stream>,
        next: u64,
        shots: u64,
        events: Vec<String>,
        line: String,
    }

    impl Drop for ThumbWorker {
        fn drop(&mut self) {
            kill_process(&self.child);
            RUNNING.locked().retain(|(n, _)| *n != self.n);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl ThumbWorker {
        async fn start() -> Option<Self> {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let bin = mpv_binary()?;
            let pipe = ipc::endpoint(&format!("thumb-{n}"));
            let dir = shots_dir().join(format!("thumb-{n}"));
            std::fs::create_dir_all(&dir).ok()?;

            let scale_vf = format!("--vf=scale={THUMB_MAX_WIDTH}:-2");
            let base: Vec<String> = vec![
                format!("--input-ipc-server={pipe}"),
                "--config=no".into(),
                "--idle=yes".into(),
                "--pause=yes".into(),
                "--terminal=no".into(),
                "--vo=null".into(),
                "--ao=null".into(),
                "--aid=no".into(),
                "--sid=no".into(),
                "--hr-seek=no".into(),
                "--vd-lavc-skipframe=nonkey".into(),
                "--hwdec=no".into(),
                "--cache=no".into(),
                "--demuxer-max-bytes=8MiB".into(),
                "--demuxer-readahead-secs=1".into(),
                "--network-timeout=10".into(),
                "--tls-verify=yes".into(),
                "--ytdl=no".into(),
                "--sub-auto=no".into(),
                "--audio-file-auto=no".into(),
                "--screenshot-sw=yes".into(),
                "--screenshot-format=jpg".into(),
                "--screenshot-jpeg-quality=72".into(),
                "--screenshot-high-bit-depth=no".into(),
                "--screenshot-tag-colorspace=no".into(),
            ];
            let mut scaled = base.clone();
            scaled.push(scale_vf);

            let (child, client) = if try_modern_args() {
                match launch(&bin, &scaled, true, &pipe).await.ok()? {
                    Some(ok) => {
                        note_modern_args(true);
                        ok
                    }
                    None => match launch(&bin, &scaled, false, &pipe).await.ok()? {
                        Some(ok) => {
                            note_modern_args(false);
                            ok
                        }
                        None => launch(&bin, &base, false, &pipe).await.ok()??,
                    },
                }
            } else {
                match launch(&bin, &scaled, false, &pipe).await.ok()? {
                    Some(ok) => ok,
                    None => launch(&bin, &base, false, &pipe).await.ok()??,
                }
            };
            let (reader, writer) = tokio::io::split(client);
            let child: Process = Arc::new(StdMutex::new(child));
            RUNNING.locked().push((n, child.clone()));
            Some(Self {
                n,
                child,
                dir,
                reader: BufReader::new(reader),
                writer,
                next: 0,
                shots: 0,
                events: Vec::new(),
                line: String::with_capacity(256),
            })
        }

        async fn command(&mut self, command: Value) -> Option<Value> {
            self.next += 1;
            let mut line = serde_json::to_vec(&json!({ "command": command, "request_id": self.next })).ok()?;
            line.push(b'\n');
            self.writer.write_all(&line).await.ok()?;
            loop {
                let msg = self.message().await?;
                if msg.get("request_id").and_then(Value::as_u64) == Some(self.next) {
                    return (msg.get("error").and_then(Value::as_str) == Some("success"))
                        .then(|| msg.get("data").cloned().unwrap_or(Value::Null));
                }
            }
        }

        async fn event(&mut self, names: &[&str]) -> Option<String> {
            loop {
                if let Some(e) = self.events.iter().find(|e| names.contains(&e.as_str())) {
                    return Some(e.clone());
                }
                self.message().await?;
            }
        }

        fn forget(&mut self) {
            self.events.clear();
        }

        async fn message(&mut self) -> Option<Value> {
            loop {
                self.line.clear();
                if self.reader.read_line(&mut self.line).await.ok()? == 0 {
                    return None;
                }
                if let Ok(msg) = serde_json::from_str::<Value>(&self.line) {
                    if let Some(e) = msg.get("event").and_then(Value::as_str) {
                        self.events.push(e.to_owned());
                    }
                    return Some(msg);
                }
            }
        }

        async fn open(&mut self, load: u64, url: &str, fields: &[String]) -> OpenOutcome {
            if self.command(json!(["set_property", "http-header-fields", fields])).await.is_none() {
                return OpenOutcome::Failed;
            }
            self.forget();
            if self.command(json!(["loadfile", url, "replace"])).await.is_none() {
                return OpenOutcome::Failed;
            }
            if self.event(&["playback-restart", "end-file"]).await.as_deref() != Some("playback-restart") {
                return OpenOutcome::Failed;
            }
            let duration = self
                .command(json!(["get_property", "duration"]))
                .await
                .and_then(|d| d.as_f64())
                .filter(|d| d.is_finite() && *d > 0.0);
            if duration.is_none() {
                return OpenOutcome::Live;
            }
            let params = self.command(json!(["get_property", "video-params"])).await;
            let int = |k: &str| params.as_ref().and_then(|p| p.get(k)).and_then(Value::as_i64).unwrap_or(0);
            let size = display_size(int("w"), int("h"), int("dw"), int("dh"));
            OpenOutcome::Ok(OpenedVideo { load, size, last_pts: None })
        }

        async fn seek(&mut self, to: f64) -> Result<bool, ()> {
            self.forget();
            if self.command(json!(["seek", to, "absolute+keyframes"])).await.is_none() {
                return Ok(false);
            }
            match self.event(&["playback-restart", "end-file"]).await.as_deref() {
                Some("playback-restart") => Ok(true),
                _ => Err(()),
            }
        }

        async fn capture_jpeg(&mut self) -> Option<Vec<u8>> {
            self.shots += 1;
            let path = self.dir.join(format!("{}.jpg", self.shots));
            self.command(json!(["screenshot-to-file", path.to_string_lossy(), "video"])).await?;
            let bytes = tokio::fs::read(&path).await.ok();
            let _ = tokio::fs::remove_file(&path).await;
            bytes.filter(|b| !b.is_empty())
        }
    }
}
