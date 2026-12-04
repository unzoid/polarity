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

#[cfg(not(target_os = "ios"))]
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

    /// The engine while it runs. Starting and stopping take `turn`, so a new
    /// engine never starts while the last one is still emptying the cache.
    pub struct Torrents {
        dir: PathBuf,
        engine: std::sync::Mutex<Option<Arc<Engine>>>,
        turn: tokio::sync::Mutex<()>,
        /// Bumped on every `torrent_open` so a stale fire-and-forget `torrent_close` or
        /// deferred Android teardown never kills a newly opened stream.
        generation: AtomicU64,
        last_step_id: AtomicU32,
    }

    pub fn manage(app: &AppHandle, cache: PathBuf) {
        app.manage(Torrents {
            dir: cache.join("torrent-cache"),
            engine: std::sync::Mutex::new(None),
            turn: tokio::sync::Mutex::new(()),
            generation: AtomicU64::new(0),
            last_step_id: AtomicU32::new(0),
        });
        #[cfg(target_os = "android")]
        let _ = super::android::APP.set(app.clone());
    }

    /// Marks a new `torrent_open` generation and records its `step_id`.
    pub fn begin_open(app: &AppHandle, step_id: u32) -> u64 {
        let Some(torrents) = app.try_state::<Torrents>() else { return 0 };
        torrents.last_step_id.store(step_id, Ordering::Release);
        torrents.generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn current_gen(app: &AppHandle) -> Option<u64> {
        app.try_state::<Torrents>().map(|t| t.generation.load(Ordering::Acquire))
    }

    pub fn is_stale_step(app: &AppHandle, step_id: Option<u32>) -> bool {
        let Some(step_id) = step_id else { return false };
        app.try_state::<Torrents>().is_some_and(|t| t.last_step_id.load(Ordering::Acquire) != step_id)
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
        if expected_gen.is_some_and(|g| torrents.generation.load(Ordering::Acquire) != g) {
            return false;
        }
        let _turn = torrents.turn.lock().await;
        if expected_gen.is_some_and(|g| torrents.generation.load(Ordering::Acquire) != g) {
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

#[cfg(not(target_os = "ios"))]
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
        if super::engine::started(&app).is_none() {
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
) -> Result<TorrentLink, CmdError> {
    #[cfg(not(target_os = "ios"))]
    {
        use std::sync::Arc;
        use tauri::Emitter;

        let info_hash = stream.info_hash.ok_or_else(|| CmdError::Unsupported("This source isn't a torrent.".into()))?;
        let request = polar_torrent::Request {
            info_hash,
            file_idx: stream.file_idx.map(|i| i as usize),
            sources: stream.sources.unwrap_or_default(),
        };
        let parsed_limits = engine::limits(limits);
        let gen = engine::begin_open(&app, step_id);
        let engine = engine::engine(&app, parsed_limits.disable_upload).await.map_err(CmdError::Source)?;
        if engine::current_gen(&app) != Some(gen) {
            return Err(CmdError::Source("Cancelled by a newer source.".into()));
        }
        let emitter = app.clone();
        let on_step: polar_torrent::OnStep = Arc::new(move |step| {
            let _ = emitter.emit("player://torrent", engine::StepEvent { id: step_id, step });
        });
        let opened = engine.open(&request, parsed_limits, on_step).await.map_err(CmdError::Source)?;
        Ok(TorrentLink { url: opened.url, size: opened.size })
    }
    #[cfg(target_os = "ios")]
    {
        let _ = (app, stream, limits, step_id);
        Err(CmdError::Unsupported("Torrent sources don't play on iPhone and iPad.".into()))
    }
}

/// The player closed: stop the torrent (and delete its files) unless the
/// user keeps sharing after playback. Optional `step_id` guards against a stale
/// fire-and-forget close arriving after a newer `torrent_open`.
#[tauri::command]
pub async fn torrent_close(app: AppHandle, limits: TorrentLimits, step_id: Option<u32>) {
    #[cfg(not(target_os = "ios"))]
    {
        if engine::is_stale_step(&app, step_id) {
            return;
        }
        let Some(gen) = engine::current_gen(&app) else { return };
        if let Some(eng) = engine::started(&app) {
            // Re-check generation right before closing so a racing `torrent_open` is never killed.
            if engine::current_gen(&app) != Some(gen) {
                return;
            }
            eng.close(engine::limits(limits)).await;
        }
        #[cfg(target_os = "android")]
        if !limits.keep_sharing {
            // Defer full engine shutdown briefly so rapid source switching reuses the warm
            // engine & DHT without hitting `Session::stop()`'s 1 s sleep; if the player truly
            // closed, the engine shuts down cleanly so it never runs unseen.
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                let _ = engine::stop_if_gen(&handle, gen).await;
            });
        }
    }
    #[cfg(target_os = "ios")]
    let _ = (app, limits, step_id);
}

/// Whether `url` is a link the engine handed out (played as is: no link
/// check, no add-on headers).
pub fn owns(app: &AppHandle, url: &str) -> bool {
    #[cfg(not(target_os = "ios"))]
    return engine::started(app).is_some_and(|e| e.owns(url));
    #[cfg(target_os = "ios")]
    {
        let _ = (app, url);
        false
    }
}

/// App exit: stop the engine and empty its cache, waiting a few seconds at most.
pub fn shutdown(app: &AppHandle) {
    #[cfg(not(target_os = "ios"))]
    if engine::started(app).is_some() {
        tauri::async_runtime::block_on(async {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(3), engine::stop(app)).await;
        });
    }
    #[cfg(target_os = "ios")]
    let _ = app;
}

#[cfg(all(test, not(target_os = "ios")))]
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
}
