//! The `mpv_*` commands the page calls: whether mpv can play here, load,
//! allow-listed commands and properties, picture/sound presets, stop, and a
//! snapshot of the frame for blurred overlays.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use polar_player::allow::{check_command, check_property, is_web_url};
use polar_player::crop::{zoom_for, CROPDETECT};
use polar_player::thumbs::{ThumbResponse, ThumbUnavailable};
use polar_player::tune::{FrameRateMatch, Tune};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State, WebviewWindow};

use super::autocrop::{auto_deband, autocrop};
#[cfg(windows)]
use super::mpv_binary;
#[cfg(mpv_apple)]
use super::mpv_library;
use super::preroll::{opening, Lookahead, Opening};
use super::{invalidate_probe, thumbs, Mpv, SourceInfo, REQUEST_TIMEOUT, SLOW_REQUEST_TIMEOUT};
use crate::commands::CmdError;
use crate::locks::Locked;
use crate::AppState;

/// Whether mpv can be the player here: it must be installed and able to draw
/// into our window, which only Windows (`--wid`), macOS, iOS and Android (libmpv
/// in the app) can do so far (see [`window_id`]). Elsewhere the player uses the
/// webview's `<video>`.
#[tauri::command(async)]
pub fn mpv_available() -> bool {
    #[cfg(mpv_apple)]
    return mpv_library().is_some();
    #[cfg(windows)]
    return mpv_binary().is_some();
    #[cfg(target_os = "android")]
    return super::android::available();
    #[cfg(not(any(windows, mpv_in_app)))]
    false
}

/// Whether keyless native scrub thumbnails can run on this device (an `mpv` executable is available).
#[tauri::command(async)]
pub fn mpv_thumbs_available() -> bool {
    thumbs::available()
}

/// Grab (or return from cache) a keyless scrub thumbnail near `time_s` for the video playing in mpv.
/// The page passes only timestamps: the active stream URL and headers come from [`Mpv::source`].
#[tauri::command]
pub async fn mpv_thumb(state: State<'_, AppState>, time_s: f64, duration_s: f64) -> Result<ThumbResponse, String> {
    let load = state.mpv.loads.load(Ordering::SeqCst);
    let source = state.mpv.source.locked().clone().filter(|s| s.load == load);
    let Some(source) = source else {
        return Ok(ThumbResponse::Unavailable { reason: ThumbUnavailable::NoSource });
    };
    Ok(state.mpv.thumbs.grab(source, time_s, duration_s, &state.mpv.buffering).await)
}

/// Whether autocrop's lookahead reads ahead in the video playing now, or
/// why it can't (Settings → Advanced shows it under the setting); `None`
/// with no video, autocrop or lookahead, or before it starts.
#[tauri::command]
pub fn mpv_lookahead(state: State<'_, AppState>) -> Option<Lookahead> {
    let load = state.mpv.loads.load(Ordering::SeqCst);
    let tune = *state.mpv.tuned.locked();
    (*state.mpv.lookahead.locked()).filter(|(l, _)| *l == load && tune.autocrop && tune.lookahead).map(|(_, s)| s)
}

/// Hide the system's bars while the player is open (no-op on desktop and Android; native iOS lives in `apple/`).
#[tauri::command]
pub fn player_system_bars(hidden: bool) {
    let _ = hidden;
}

/// Keep the screen from dimming and locking while a video plays, and let it again when it stops.
/// Backed by `crate::keep_awake` (macOS IOKit + NSProcessInfo + DeclareUserActivity; Windows
/// `SetThreadExecutionState`; Android uses the JS bridge in `src/lib/platform/back.ts`).
#[tauri::command]
pub fn player_keep_awake(on: bool) {
    crate::keep_awake::set_frontend(on);
}

/// Hide the pointer over the playing video while the controls are hidden, and show it again. On a
/// Mac it's hidden natively too (macos/cursor.m), so it hides again after a full screen Space
/// switch; elsewhere the page's `cursor: none` is enough.
#[tauri::command]
pub fn player_set_cursor_hidden(window: WebviewWindow, hidden: bool) {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn polar_macos_set_cursor_hidden(nswindow: *mut std::ffi::c_void, hidden: std::ffi::c_int);
        }
        let w = window.clone();
        let _ = window.run_on_main_thread(move || {
            if let Ok(ns) = w.ns_window() {
                unsafe { polar_macos_set_cursor_hidden(ns, hidden.into()) }
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, hidden);
}

/// The screen's brightness from 0 to 1, for the player's swipe on the left half. Android's comes
/// through the page's bridge (src/lib/platform/brightness.ts); elsewhere there is none to read.
#[tauri::command]
pub fn player_brightness() -> Option<f64> {
    None
}

/// Set the screen's brightness while the player is open (no-op on desktop and Android; native iOS lives in `apple/`).
#[tauri::command]
pub fn player_set_brightness(level: Option<f64>) {
    let _ = level;
}

/// Pre-warm mpv (spawn process / init libmpv and subscribe to observed properties) so cold start
/// overlaps with stream fetching or `torrent_open` instead of blocking first-frame startup serially.
#[tauri::command]
pub async fn mpv_warm(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    user_config: Option<bool>,
) -> Result<(), CmdError> {
    state.mpv.touch();
    state.mpv.ensure(&app, &window, user_config.unwrap_or(false)).await.map_err(CmdError::Player)?;
    let _life = state.mpv.lifecycle_lock.lock().await;
    maybe_schedule_idle_locked(&app, &state.mpv);
    Ok(())
}

/// Schedule idle shutdown while the caller already holds `mpv.lifecycle_lock`.
fn maybe_schedule_idle_locked(app: &AppHandle, mpv: &Mpv) {
    if mpv.is_connected() && mpv.active_owner.load(Ordering::Acquire) == 0 {
        mpv.schedule_idle_shutdown(app);
    }
}

/// Schedule idle shutdown if mpv was started/warmed and nobody currently owns playback (serialized
/// under `lifecycle_lock` so it can never race past an active `mpv_load`'s `touch()`).
async fn maybe_schedule_idle_on_abort(app: &AppHandle, mpv: &Mpv) {
    let _life = mpv.lifecycle_lock.lock().await;
    maybe_schedule_idle_locked(app, mpv);
}

/// If an earlier source is still loaded in mpv when a new `mpv_load` begins, stop it immediately
/// (concurrently with `streamcheck::prepare`) so old audio never plays while the replacement
/// stream is probing or resolving.
async fn stop_previous_if_loaded(mpv: &Mpv, owner: Option<u64>, turn: Option<u64>) {
    if !mpv.turns.has_loaded() {
        return;
    }
    let _life = mpv.lifecycle_lock.lock().await;
    if !mpv.turns.wanted_turn(owner, turn) || !mpv.turns.has_loaded() {
        return;
    }
    mpv.turns.clear_loaded();
    mpv.active_owner.store(0, Ordering::Release);
    mpv.awaiting_start_load.store(0, Ordering::Release);
    mpv.buffering.store(false, Ordering::Release);
    crate::keep_awake::set_native_mpv(false);
    mpv.thumbs.stop();
    super::preroll::stop_ahead(mpv);
    *mpv.source.locked() = None;
    *mpv.ahead.locked() = None;
    *mpv.opening.locked() = None;
    mpv.held.store(false, Ordering::SeqCst);
    mpv.playhead.store(f64::NAN.to_bits(), Ordering::SeqCst);
    mpv.ahead_notify.notify_one();
    if !mpv.is_connected() {
        mpv.teardown_disconnected().await;
        return;
    }
    mpv.set_visible(false).await;
    if let Err(err) = mpv.request(json!(["stop"])).await {
        tracing::warn!("mpv_load: pre-probe stop failed ({err}); tearing down mpv instance");
        mpv.force_teardown().await;
    }
}

/// Load `url` (optionally starting at `start` seconds) and play. With `probe_id`,
/// the link check reports its steps as `player://probe` events. `headers` are
/// the stream's `behaviorHints.proxyHeaders.request`; only those
/// `polar_player::headers` passes reach the link check and mpv. `link`: a link the user chose
/// (Watch a Link), checked without the placeholder rule for add-on streams (#474).
/// `owner`: the page's player that asks, so a load it no longer wants is dropped (`polar_player::turns`).
/// `turn`: optional monotonic per-owner sequence number so same-owner stops never race past reloads.
/// `user_config`: mpv reads the user's own mpv folder (desktop; restarted with or without it when that changes).
/// `initial_props`: optional allow-listed mpv properties pipelined into the `loadfile` IPC batch.
/// `start_paused`: optional flag to start paused without an unpause-then-repause flash.
#[tauri::command]
// The webview's arguments, plus the three Tauri hands in.
#[allow(clippy::too_many_arguments)]
pub async fn mpv_load(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    url: String,
    start: Option<f64>,
    probe_id: Option<u32>,
    headers: Option<HashMap<String, String>>,
    link: Option<bool>,
    owner: Option<u64>,
    turn: Option<u64>,
    user_config: Option<bool>,
    initial_props: Option<HashMap<String, Value>>,
    start_paused: Option<bool>,
) -> Result<(), CmdError> {
    const ONLY_ALLOWED: &str = "only http(s) streams, downloads and files you opened can be played";
    state.mpv.turns.ask_turn(owner, turn);
    // Validate any pipelined initial properties against the allowlist up front.
    let mut validated_props = Vec::new();
    let mut initial_pause_prop = None;
    if let Some(props) = initial_props {
        for (name, val) in props {
            check_property(&name).map_err(CmdError::Unsupported)?;
            if name == "pause" {
                initial_pause_prop = val.as_bool();
                continue;
            }
            validated_props.push((name, val));
        }
        validated_props.sort_by(|a, b| a.0.cmp(&b.0));
    }
    let final_pause = start_paused.unwrap_or(false) || initial_pause_prop == Some(true);

    // Web streams, a finished download, or a file the user opened - never any other path on disk.
    let downloaded = app.state::<Arc<crate::downloads::Downloads>>().owns(&url);
    let opened = app.state::<Arc<crate::local_files::LocalFiles>>().owns(&url);
    if !is_web_url(&url) && !downloaded && !opened {
        return Err(CmdError::Unsupported(ONLY_ALLOWED.into()));
    }
    // Ours as they are: a download, a file the user opened, or the torrent engine's loopback link.
    let torrent = crate::torrent::owns(&app, &url);
    let local = downloaded || opened || torrent;
    let orig_url = url.clone();
    // A link that's not ready yet, or a placeholder clip in place of the video.
    let headers =
        if local { Vec::new() } else { polar_player::headers::playback_headers(&headers.unwrap_or_default()) };
    state.mpv.touch();
    let user_config = user_config.unwrap_or(false);
    // Run the link check concurrently with stopping any earlier stream and ensuring mpv is ready
    // OUTSIDE `lifecycle_lock` so process/libmpv init hides behind the first RTT and old audio
    // stops immediately instead of playing through slow probes.
    let url = if local {
        stop_previous_if_loaded(&state.mpv, owner, turn).await;
        state.mpv.ensure(&app, &window, user_config).await.map_err(CmdError::Player)?;
        url
    } else {
        let (prepared, ensured) = tokio::join!(
            crate::streamcheck::prepare(&app, &url, headers.clone(), probe_id, link.unwrap_or(false)),
            async {
                stop_previous_if_loaded(&state.mpv, owner, turn).await;
                state.mpv.ensure(&app, &window, user_config).await
            },
        );
        let url = match prepared {
            Ok(url) => url,
            Err(err) => {
                // Don't leave a cold-started mpv running indefinitely when the link check fails.
                if ensured.is_ok() {
                    maybe_schedule_idle_on_abort(&app, &state.mpv).await;
                }
                return Err(err);
            }
        };
        ensured.map_err(CmdError::Player)?;
        url
    };
    // Where the check ended up must still be a web link (it refuses redirects off the web itself).
    if !local && !is_web_url(&url) {
        maybe_schedule_idle_on_abort(&app, &state.mpv).await;
        return Err(CmdError::Unsupported(ONLY_ALLOWED.into()));
    }
    // The link check and starting mpv took a while: a player picked since then is the one to load.
    if !state.mpv.turns.wanted_turn(owner, turn) {
        maybe_schedule_idle_on_abort(&app, &state.mpv).await;
        return Ok(());
    }

    let mut options = String::new();
    if let Some(s) = start.filter(|s| *s > 1.0) {
        options = format!("start={s:.2}");
    }
    // A file the user opened: subtitles beside it ("Film.srt", "Film.en.srt") load with it.
    if opened {
        options = if options.is_empty() { "sub-auto=fuzzy".into() } else { format!("{options},sub-auto=fuzzy") };
    }
    let fields = polar_player::headers::mpv_fields(&headers);

    // Phase 1 commit (serialized with `mpv_stop` via `lifecycle_lock`, CRITICAL-1).
    let (load, probe) = {
        let _life = state.mpv.lifecycle_lock.lock().await;
        if !state.mpv.turns.wanted_turn(owner, turn) {
            maybe_schedule_idle_locked(&app, &state.mpv);
            return Ok(());
        }
        state.mpv.touch();
        // Apply any known user `Tune` BEFORE `loadfile` (and after any prior `mpv_stop` cadence reset)
        // so audio/video filters, HDR, Frame Rate Match and autocrop are active from frame 1.
        let desired = *state.mpv.desired_tune.locked();
        if let Some(desired) = desired {
            let _ = apply_tune(&app, &state.mpv, desired).await;
        }
        if !state.mpv.turns.wanted_turn(owner, turn) {
            maybe_schedule_idle_locked(&app, &state.mpv);
            return Ok(());
        }
        // A new file is measured afresh (autocrop): drop the last one's crop.
        let load = state.mpv.loads.fetch_add(1, Ordering::SeqCst) + 1;
        super::preroll::stop_ahead(&state.mpv);
        state.mpv.held.store(false, Ordering::SeqCst);
        state.mpv.buffering.store(false, Ordering::Release);
        state.mpv.playhead.store(f64::NAN.to_bits(), Ordering::SeqCst);
        *state.mpv.source.locked() = Some(SourceInfo {
            load,
            url: url.clone(),
            fields: fields.clone(),
            probe_url: (!local).then(|| orig_url.clone()),
            probe_headers: headers.clone(),
            torrent,
        });
        state.mpv.thumbs.reset(load);
        let tuned_now = *state.mpv.tuned.locked();
        // Autocrop: probe the opening while this load buffers, and start paused
        // until the probe is done or out of time (docs/autocrop.md §3).
        // Never probe torrents: random remote seeks starve sequential piece startup.
        let probe = (!torrent && tuned_now.autocrop).then(|| {
            *state.mpv.opening.locked() = Some(Opening::Probing(load));
            tauri::async_runtime::spawn(opening(url.clone(), fields.clone(), start.unwrap_or(0.0)))
        });

        state.mpv.turns.opened_turn(owner, turn);
        state.mpv.set_active_owner(owner);
        // Gate stale pre-`start-file` events from any prior stream until mpv starts `load`.
        state.mpv.awaiting_start_load.store(load, Ordering::Release);
        // Cancel any idle shutdown timer AFTER setting `active_owner` (and after `apply_tune().await`).
        state.mpv.touch();
        let loaded = load_paused(
            &state,
            &url,
            fields,
            &options,
            tuned_now.deband.mpv_deband(),
            &validated_props,
            probe.is_some(),
            final_pause,
        )
        .await;

        if let Err(err) = loaded {
            if !local {
                invalidate_probe(&orig_url, Some(&url), &headers);
            }
            cleanup_failed_load_owner(&state.mpv, owner, turn, load);
            maybe_schedule_idle_locked(&app, &state.mpv);
            return Err(err);
        }

        // Fast path (no autocrop opening probe): `pause=final_pause` was already pipelined in
        // `load_paused`'s single batch, so show the video layer under the same `lifecycle_lock` and finish!
        if probe.is_none() {
            state.mpv.set_visible(true).await;
            return Ok(());
        }
        (load, probe)
    };

    // Await slow network opening probe OUTSIDE `lifecycle_lock` so stop/supersede never stalls.
    let found = match probe {
        Some(task) => task.await.ok().flatten(),
        None => None,
    };

    // Phase 2 commit (re-acquire `lifecycle_lock` and re-check ownership).
    let _life = state.mpv.lifecycle_lock.lock().await;
    if !state.mpv.turns.wanted_turn(owner, turn) {
        {
            let mut slot = state.mpv.opening.locked();
            if matches!(*slot, Some(Opening::Probing(l)) if l == load) {
                *slot = None;
            }
        }
        if state.mpv.turns.may_stop_turn(owner, turn) {
            state.mpv.turns.stopped_by_turn(owner, turn);
            state.mpv.clear_active_owner(owner);
            let _ = state.mpv.awaiting_start_load.compare_exchange(load, 0, Ordering::AcqRel, Ordering::Relaxed);
            state.mpv.schedule_idle_shutdown(&app);
            state.mpv.set_visible(false).await;
            if state.mpv.request(json!(["stop"])).await.is_err() {
                state.mpv.force_teardown().await;
            }
        }
        return Ok(());
    }
    let mut initial_zoom = None;
    if let Some(f) = found {
        if let Ok(results) = state
            .mpv
            .request_batch(&[json!(["get_property", "osd-dimensions"]), json!(["get_property", "panscan"])])
            .await
        {
            let osd = results.first().and_then(|r| r.as_ref().ok());
            let fill = results.get(1).and_then(|r| r.as_ref().ok()).and_then(Value::as_f64).is_some_and(|p| p > 0.5);
            if let Some(osd) = osd {
                let int = |k: &str| osd.get(k).and_then(Value::as_i64).filter(|n| *n > 0);
                if let (Some(w), Some(h)) = (int("w"), int("h")) {
                    let zoom = zoom_for(f.bars, f.full, f.display, (w, h), fill);
                    if zoom != 0.0 {
                        initial_zoom = Some(zoom);
                    }
                }
            }
        }
    }
    {
        let mut slot = state.mpv.opening.locked();
        if matches!(*slot, Some(Opening::Probing(l)) if l == load) {
            *slot = found.map(|f| Opening::Ready { load, full: f.full, bars: f.bars });
        }
    }
    state.mpv.touch();
    let finish_res = if let Some(z) = initial_zoom {
        state.mpv.zoom_nonzero.store(true, Ordering::Relaxed);
        state
            .mpv
            .request_batch(&[json!(["set_property", "video-zoom", z]), json!(["set_property", "pause", final_pause])])
            .await
            .map_err(CmdError::Player)
            .and_then(|results| match results.get(1) {
                Some(Err(e)) => Err(CmdError::Player(e.clone())),
                _ => Ok(()),
            })
    } else {
        state.mpv.set_prop("pause", final_pause).await.map_err(CmdError::Player)
    };
    if let Err(err) = finish_res {
        if !local {
            invalidate_probe(&orig_url, Some(&url), &headers);
        }
        cleanup_failed_load_owner(&state.mpv, owner, turn, load);
        maybe_schedule_idle_locked(&app, &state.mpv);
        return Err(err);
    }
    state.mpv.set_visible(true).await;
    Ok(())
}

/// Clears `opening`, `turns`, `awaiting_start_load`, and `active_owner` when either Phase 1 or
/// Phase 2 of `mpv_load` fails after `opened(owner)` / `set_active_owner(owner)` ran, so idle
/// shutdown is never blocked.
fn cleanup_failed_load_owner(mpv: &Mpv, owner: Option<u64>, turn: Option<u64>, load: u64) {
    let _ = mpv.awaiting_start_load.compare_exchange(load, 0, Ordering::AcqRel, Ordering::Relaxed);
    {
        let mut slot = mpv.opening.locked();
        if matches!(*slot, Some(Opening::Probing(l) | Opening::Ready { load: l, .. }) if l == load) {
            *slot = None;
        }
    }
    if mpv.turns.may_stop_turn(owner, turn) {
        mpv.turns.stopped_by_turn(owner, turn);
        mpv.clear_active_owner(owner);
    }
}

fn loadfile_cmd(url: &str, options: &str, modern: bool) -> Value {
    if modern {
        json!(["loadfile", url, "replace", -1, options])
    } else {
        json!(["loadfile", url, "replace", options])
    }
}

/// Builds the single pipelined IPC batch for `load_paused`: returns `(command, required)` pairs.
#[allow(clippy::too_many_arguments)]
fn build_load_batch(
    zoom_nonzero: bool,
    url: &str,
    fields: Vec<String>,
    options: &str,
    deband: &str,
    initial_props: &[(String, Value)],
    probing_opening: bool,
    start_paused: bool,
    modern_loadfile: bool,
) -> Vec<(Value, bool)> {
    let mut batch = Vec::with_capacity(14 + initial_props.len());
    if zoom_nonzero {
        batch.push((json!(["set_property", "video-zoom", 0]), false));
    }
    let has_prop = |name: &str| initial_props.iter().any(|(k, _)| k == name);
    // Reset persistent per-file track, picture, A-B loop, and deband state so Episode N's
    // adjustments never leak onto Episode N+1 (HIGH-5).
    if !has_prop("aid") {
        batch.push((json!(["set_property", "aid", "auto"]), false));
    }
    if !has_prop("sid") {
        batch.push((json!(["set_property", "sid", "auto"]), false));
    }
    if !has_prop("secondary-sid") {
        batch.push((json!(["set_property", "secondary-sid", "no"]), false));
    }
    for prop in ["brightness", "contrast", "saturation", "gamma"] {
        if !has_prop(prop) {
            batch.push((json!(["set_property", prop, 0]), false));
        }
    }
    for prop in ["ab-loop-a", "ab-loop-b"] {
        if !has_prop(prop) {
            batch.push((json!(["set_property", prop, "no"]), false));
        }
    }
    batch.push((json!(["set_property", "deband", deband]), false));
    for (name, value) in initial_props {
        batch.push((json!(["set_property", name, value]), false));
    }
    batch.push((json!(["set_property", "http-header-fields", fields]), true));
    let load_paused_before = probing_opening || start_paused;
    if load_paused_before {
        batch.push((json!(["set_property", "pause", true]), true));
    }
    batch.push((loadfile_cmd(url, options, modern_loadfile), true));
    if !load_paused_before {
        batch.push((json!(["set_property", "pause", false]), true));
    }
    batch
}

/// Send headers, reset per-file track/zoom/picture/A-B/deband state, apply initial props, and load
/// `url` in a single pipelined IPC batch. Automatically retries the alternate `loadfile` arity
/// (mpv 0.38+ 5-arg vs pre-0.38 4-arg) if mpv rejects the parameter count.
#[allow(clippy::too_many_arguments)]
async fn load_paused(
    state: &AppState,
    url: &str,
    fields: Vec<String>,
    options: &str,
    deband: &str,
    initial_props: &[(String, Value)],
    probing_opening: bool,
    start_paused: bool,
) -> Result<(), CmdError> {
    let zoom_nonzero = state.mpv.zoom_nonzero.swap(false, Ordering::Relaxed);
    let modern_loadfile = state.mpv.loadfile_modern.load(Ordering::Acquire);
    let batch = build_load_batch(
        zoom_nonzero,
        url,
        fields,
        options,
        deband,
        initial_props,
        probing_opening,
        start_paused,
        modern_loadfile,
    );
    let load_idx = batch.iter().position(|(c, _)| c.get(0).and_then(Value::as_str) == Some("loadfile"));
    let cmds: Vec<Value> = batch.iter().map(|(c, _)| c.clone()).collect();
    let results = state.mpv.request_batch(&cmds).await.map_err(CmdError::Player)?;
    for (i, (res, (_, required))) in results.into_iter().zip(batch.iter()).enumerate() {
        if Some(i) == load_idx {
            if let Err(err) = res {
                if err.contains("invalid parameter") {
                    let retry_modern = !modern_loadfile;
                    let mut retry_cmds = vec![loadfile_cmd(url, options, retry_modern)];
                    if !(probing_opening || start_paused) {
                        retry_cmds.push(json!(["set_property", "pause", false]));
                    }
                    let retry_results = state.mpv.request_batch(&retry_cmds).await.map_err(CmdError::Player)?;
                    for retry_res in retry_results {
                        retry_res.map_err(CmdError::Player)?;
                    }
                    state.mpv.loadfile_modern.store(retry_modern, Ordering::Release);
                    return Ok(());
                }
                return Err(CmdError::Player(err));
            }
        } else if *required {
            res.map_err(CmdError::Player)?;
        }
    }
    Ok(())
}

fn check_sub_add_url(offered: &polar_addon::offered::Offered, url: &str) -> Result<reqwest::Url, String> {
    if url.trim() != url {
        return Err("subtitles must be an http(s) URL".into());
    }
    if !offered.was_offered(url) {
        return Err("not a subtitle an addon offered".into());
    }
    let parsed = reqwest::Url::parse(url).map_err(|_| "subtitles must be an http(s) URL".to_owned())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("subtitles must be an http(s) URL".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("subtitle URL must not include credentials".into());
    }
    if polar_addon::net_guard::is_always_blocked_url(&parsed) {
        return Err("subtitle URL points to a blocked network address".into());
    }
    Ok(parsed)
}

async fn verify_sub_add_dns(parsed: &reqwest::Url) -> Result<(), String> {
    let blocked = if polar_addon::net_guard::is_non_public_host_literal(parsed) {
        polar_addon::net_guard::url_resolves_always_blocked(parsed, polar_addon::net_guard::DEFAULT_DNS_TIMEOUT).await
    } else {
        polar_addon::net_guard::url_resolves_non_public_fail_closed(parsed, polar_addon::net_guard::DEFAULT_DNS_TIMEOUT)
            .await
    };
    if blocked {
        return Err("subtitle URL resolves to a blocked network address".into());
    }
    Ok(())
}

/// An allow-listed mpv command, e.g. `["seek", 10, "relative"]`.
/// When `owner` is provided and no longer owns playback, silently returns `Ok(Null)` so stale
/// unmounted `MpvMedia` calls never mutate the new episode (CRITICAL-4).
#[tauri::command]
pub async fn mpv_command(state: State<'_, AppState>, args: Vec<Value>, owner: Option<u64>) -> Result<Value, String> {
    check_command(&args)?;
    let sub_add_url = if args.first().and_then(Value::as_str) == Some("sub-add") {
        let url = args.get(1).and_then(Value::as_str).ok_or("subtitles must be an http(s) URL")?;
        Some(check_sub_add_url(&state.subtitle_urls, url)?)
    } else {
        None
    };
    if !state.mpv.owns(owner) {
        return Ok(Value::Null);
    }
    if let Some(parsed) = sub_add_url.as_ref() {
        verify_sub_add_dns(parsed).await?;
        if !state.mpv.owns(owner) {
            return Ok(Value::Null);
        }
    }
    let timeout = if sub_add_url.is_some() { SLOW_REQUEST_TIMEOUT } else { REQUEST_TIMEOUT };
    state.mpv.request_with_timeout(Value::Array(args), timeout).await
}

#[tauri::command]
pub async fn mpv_set(state: State<'_, AppState>, name: String, value: Value, owner: Option<u64>) -> Result<(), String> {
    check_property(&name)?;
    if !state.mpv.owns(owner) {
        return Ok(());
    }
    state.mpv.set_prop(&name, value).await
}

/// Apply [`Tune`] to the running mpv. Takes effect immediately (audio
/// filters, decoding, debanding) or from the next read-ahead (cache).
#[tauri::command]
pub async fn mpv_tune(app: AppHandle, state: State<'_, AppState>, tune: Tune) -> Result<(), String> {
    // Always record the latest desired tune so cold-start `Mpv::ensure` launches with it directly.
    *state.mpv.desired_tune.locked() = Some(tune);
    if !state.mpv.is_connected() {
        return Ok(());
    }
    apply_tune(&app, &state.mpv, tune).await
}

/// Serialized, batched application of `tune` onto a live `mpv` instance.
async fn apply_tune(app: &AppHandle, mpv: &Mpv, tune: Tune) -> Result<(), String> {
    let _guard = mpv.tune_lock.lock().await;
    if !mpv.is_connected() {
        return Ok(());
    }
    let was = *mpv.tuned.locked();
    if was == tune {
        return Ok(());
    }

    // Collect (command, required) pairs so all diffs flush in one IPC batch.
    let mut batch: Vec<(Value, bool)> = Vec::new();

    if was.audio_filters() != tune.audio_filters() {
        batch.push((json!(["set_property", "af", tune.audio_filters()]), true));
    }
    if was.drc_scale() != tune.drc_scale() {
        // Native AC-3/E-AC-3 decoder DRC: best-effort so older mpv builds still succeed.
        batch.push((json!(["set_property", "ad-lavc-o", tune.drc_scale()]), false));
    }
    #[cfg(target_os = "android")]
    let mode = tune.android_hwdec();
    #[cfg(not(target_os = "android"))]
    let mode = tune.hwdec_mode();
    let prev_hwdec = *mpv.hwdec_active.locked();
    if prev_hwdec != mode {
        batch.push((json!(["set_property", "hwdec", mode]), true));
    }
    if was.cropdetect() != tune.cropdetect() {
        let cmd =
            if tune.cropdetect() { json!(["vf", "add", CROPDETECT]) } else { json!(["vf", "remove", "@autocrop"]) };
        batch.push((cmd, true));
    }
    if was.autocrop != tune.autocrop {
        if !tune.autocrop {
            mpv.zoom_nonzero.store(false, Ordering::Relaxed);
            batch.push((json!(["set_property", "video-zoom", 0]), true));
        }
        // Dialogue placed and sized by the window rather than the (zoomed)
        // picture, so cropping never moves, grows or stretches it. See
        // [`zoom_for`]. Positioned signs still follow the picture.
        batch.push((json!(["set_property", "sub-ass-force-margins", tune.autocrop]), true));
        batch.push((json!(["set_property", "sub-ass-scale-with-window", tune.autocrop]), true));
    }
    if was.deband != tune.deband {
        batch.push((json!(["set_property", "deband", tune.deband.mpv_deband()]), true));
    }
    if was.spdif() != tune.spdif() {
        batch.push((json!(["set_property", "audio-spdif", tune.spdif()]), true));
    }
    let mut hdr_auto_idx = None;
    if was.hdr != tune.hdr {
        let hint = tune.hdr.colorspace_hint();
        if hint == "auto" {
            hdr_auto_idx = Some(batch.len());
        }
        batch.push((json!(["set_property", "target-colorspace-hint", hint]), hint != "auto"));
        // Dynamic HDR→SDR peak tracking when tone-mapping to SDR; best-effort for older mpv.
        for &(prop, val) in tune.hdr.tone_mapping_props() {
            batch.push((json!(["set_property", prop, val]), false));
        }
    }
    if was.sub_hdr != tune.sub_hdr {
        // An older mpv (one found on PATH) may not have it: it keeps its own.
        batch.push((json!(["set_property", "sub-hdr-peak", tune.sub_hdr.peak()]), false));
    }
    if was.frame_rate_props() != tune.frame_rate_props() {
        for &(prop, val) in tune.frame_rate_props() {
            batch.push((json!(["set_property", prop, val]), false));
        }
    }
    if was.buffer != tune.buffer {
        let (secs, bytes) = tune.cache();
        let hyst = tune.cache_hysteresis_secs();
        batch.push((json!(["set_property", "cache-secs", secs]), true));
        batch.push((json!(["set_property", "demuxer-max-bytes", bytes]), true));
        batch.push((json!(["set_property", "demuxer-hysteresis-secs", hyst]), false));
    }

    if !batch.is_empty() {
        let cmds: Vec<Value> = batch.iter().map(|(c, _)| c.clone()).collect();
        let results = mpv.request_batch(&cmds).await?;
        let mut fallback_hdr_no = false;
        for (i, (res, (_, required))) in results.into_iter().zip(batch.iter()).enumerate() {
            if Some(i) == hdr_auto_idx && res.is_err() {
                fallback_hdr_no = true;
            } else if *required {
                res?;
            }
        }
        if fallback_hdr_no {
            // "auto" is new in mpv 0.40: an older mpv (one found on PATH) is told "no", its own default.
            mpv.set_prop("target-colorspace-hint", "no").await?;
        }
    }

    #[cfg(target_os = "android")]
    if was.frame_rate_match != tune.frame_rate_match || was.fullscreen != tune.fullscreen {
        if tune.fullscreen && tune.frame_rate_match != FrameRateMatch::Off {
            let fps = mpv
                .get_prop("container-fps")
                .await
                .ok()
                .and_then(|v| v.as_f64())
                .filter(|f| f.is_finite() && (12.0..=120.0).contains(f))
                .unwrap_or(0.0) as f32;
            let seamless = tune.frame_rate_match == FrameRateMatch::Seamless;
            let _ = tokio::task::spawn_blocking(move || super::android::set_surface_frame_rate(fps, seamless)).await;
        } else {
            let _ = tokio::task::spawn_blocking(|| super::android::set_surface_frame_rate(0.0, true)).await;
        }
    }
    *mpv.hwdec_active.locked() = mode;
    *mpv.tuned.locked() = tune;
    if tune.autocrop && !was.autocrop {
        let run = mpv.autocrop_run.fetch_add(1, Ordering::SeqCst) + 1;
        tauri::async_runtime::spawn(autocrop(app.clone(), run));
    }
    let need_deband = tune.deband.is_auto() && !tune.autocrop;
    let was_deband = was.deband.is_auto() && !was.autocrop;
    if need_deband && !was_deband {
        let run = mpv.deband_run.fetch_add(1, Ordering::SeqCst) + 1;
        tauri::async_runtime::spawn(auto_deband(app.clone(), run));
    }
    Ok(())
}

/// Apply the loaded video's `container-fps` to Android's surface frame rate once `file-loaded` or
/// `video-reconfig` fires (when `apply_tune` ran before the stream's FPS was known).
#[cfg(target_os = "android")]
pub(super) async fn sync_android_frame_rate(mpv: &Mpv) {
    let tune = *mpv.tuned.locked();
    if !tune.fullscreen || tune.frame_rate_match == FrameRateMatch::Off {
        return;
    }
    let fps = mpv
        .get_prop("container-fps")
        .await
        .ok()
        .and_then(|v| v.as_f64())
        .filter(|f| f.is_finite() && (12.0..=120.0).contains(f))
        .unwrap_or(0.0) as f32;
    if fps <= 0.0 {
        return;
    }
    // Re-check after await in case playback stopped or tune changed while querying mpv.
    let tune = *mpv.tuned.locked();
    if !mpv.is_connected() || !tune.fullscreen || tune.frame_rate_match == FrameRateMatch::Off {
        return;
    }
    let seamless = tune.frame_rate_match == FrameRateMatch::Seamless;
    let _ = tokio::task::spawn_blocking(move || super::android::set_surface_frame_rate(fps, seamless)).await;
}

/// Resets `tuned.frame_rate_match` to `Off` when cadence is active and returns whether
/// `video-sync=audio` / `interpolation=no` must be sent to mpv. Keeping `tuned` in sync
/// ensures `apply_tune` re-applies Frame Rate Match on the next episode (HIGH-5).
fn clear_cadence_in_tuned(tuned: &mut Tune) -> bool {
    if tuned.frame_rate_match != FrameRateMatch::Off {
        tuned.frame_rate_match = FrameRateMatch::Off;
        true
    } else {
        false
    }
}

/// Stop playback but keep mpv alive (idle) for the next title.
#[tauri::command]
pub async fn mpv_stop(
    app: AppHandle,
    state: State<'_, AppState>,
    owner: Option<u64>,
    turn: Option<u64>,
) -> Result<(), String> {
    let _life = state.mpv.lifecycle_lock.lock().await;
    // A player that was left: mpv has its successor's file by now, which isn't its to stop.
    if !state.mpv.turns.may_stop_turn(owner, turn) {
        return Ok(());
    }
    state.mpv.turns.stopped_by_turn(owner, turn);
    state.mpv.clear_active_owner(owner);
    state.mpv.awaiting_start_load.store(0, Ordering::Release);
    state.mpv.buffering.store(false, Ordering::Release);
    crate::keep_awake::set_native_mpv(false);
    state.mpv.thumbs.stop();
    super::preroll::stop_ahead(&state.mpv);
    *state.mpv.source.locked() = None;
    *state.mpv.ahead.locked() = None;
    *state.mpv.opening.locked() = None;
    state.mpv.held.store(false, Ordering::SeqCst);
    state.mpv.playhead.store(f64::NAN.to_bits(), Ordering::SeqCst);
    state.mpv.ahead_notify.notify_one();
    if !state.mpv.is_connected() {
        state.mpv.teardown_disconnected().await;
        return Ok(());
    }
    #[cfg(target_os = "android")]
    let _ = tokio::task::spawn_blocking(|| super::android::set_surface_frame_rate(0.0, true)).await;
    state.mpv.schedule_idle_shutdown(&app);
    state.mpv.set_visible(false).await;
    let _tune_guard = state.mpv.tune_lock.lock().await;
    let reset_cadence = clear_cadence_in_tuned(&mut state.mpv.tuned.locked());
    let stop_res = if reset_cadence {
        state
            .mpv
            .request_batch(&[
                json!(["set_property", "video-sync", "audio"]),
                json!(["set_property", "interpolation", "no"]),
                json!(["stop"]),
            ])
            .await
            .and_then(|results| results.into_iter().last().unwrap_or(Ok(Value::Null)).map(|_| ()))
    } else {
        state.mpv.request(json!(["stop"])).await.map(|_| ())
    };
    if let Err(err) = stop_res {
        tracing::warn!("mpv_stop: stop command failed ({err}); tearing down mpv instance so audio cannot leak");
        state.mpv.force_teardown().await;
        return Err(err);
    }
    Ok(())
}

/// Save the picture on screen (with its subtitles) as a JPEG in Pictures/Polarity, named after `title` and
/// the time `at` (seconds): the viewer's own screenshot. Returns the file's name; [`mpv_screenshot_reveal`]
/// shows it. The page names nothing on disk: the folder is fixed and the title becomes a plain file name.
#[tauri::command]
pub async fn mpv_screenshot(
    app: AppHandle,
    state: State<'_, AppState>,
    title: String,
    at: f64,
) -> Result<String, CmdError> {
    use polar_player::shots::{shot_name, unused_path};
    let dir = app.path().picture_dir().map_err(|e| CmdError::Save(e.to_string()))?.join("Polarity");
    tokio::fs::create_dir_all(&dir).await.map_err(|e| CmdError::Save(e.to_string()))?;
    let mpv = &state.mpv;
    let _guard = mpv.shot_lock.lock().await;
    let path = unused_path(&dir, &shot_name(&title, at));
    // Full quality for this one; the frosted overlays' snapshots go back to their small files.
    let _ = mpv.set_prop("screenshot-jpeg-quality", 95).await;
    let taken = mpv.request(json!(["screenshot-to-file", path.to_string_lossy(), "subtitles"])).await;
    let _ = mpv.set_prop("screenshot-jpeg-quality", 70).await;
    drop(_guard);
    taken.map_err(CmdError::Player)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    *mpv.last_shot.locked() = Some(path);
    Ok(name)
}

/// The subtitle files the dialog offers: those mpv reads as text or as pictures.
const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "smi", "txt"];

/// A subtitle file the user picks in the system's dialog, added to what mpv plays and shown (desktop). Only
/// the dialog's answer reaches mpv: the page can't name a file. False when the dialog is cancelled.
#[tauri::command]
pub async fn mpv_subtitle_pick(app: AppHandle, state: State<'_, AppState>) -> Result<bool, CmdError> {
    #[cfg(desktop)]
    {
        use tauri_plugin_dialog::DialogExt;
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog().file().set_title("Add a subtitle file").add_filter("Subtitles", SUBTITLE_EXTENSIONS).pick_file(
            move |picked| {
                let _ = tx.send(picked);
            },
        );
        let Some(path) = rx.await.ok().flatten().and_then(|p| p.into_path().ok()) else { return Ok(false) };
        state.mpv.request(json!(["sub-add", path.to_string_lossy(), "select"])).await.map_err(CmdError::Player)?;
        Ok(true)
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, state, SUBTITLE_EXTENSIONS);
        Err(CmdError::Unsupported("Adding a subtitle file isn't available on this device yet.".into()))
    }
}

/// Open the user's own mpv folder (made, with a starter mpv.conf, if it isn't there yet).
#[tauri::command]
pub fn mpv_config_folder(app: AppHandle) -> Result<(), CmdError> {
    let dir =
        super::ensure_user_config_dir(&app).ok_or_else(|| CmdError::Save("couldn't make the mpv folder".into()))?;
    tauri_plugin_opener::open_path(dir, None::<&str>).map_err(|e| CmdError::Other(e.to_string()))
}

/// Show the last screenshot in the system's file manager.
#[tauri::command]
pub fn mpv_screenshot_reveal(state: State<'_, AppState>) -> Result<(), CmdError> {
    let path = state.mpv.last_shot.locked().clone().ok_or_else(|| CmdError::NotFound("no screenshot yet".into()))?;
    tauri_plugin_opener::reveal_item_in_dir(&path).map_err(|e| CmdError::Other(e.to_string()))
}

/// The current frame as a JPEG data URL — mpv's picture lives in a native
/// window the page can't sample, so overlays blur this snapshot instead.
#[tauri::command]
pub async fn mpv_snapshot(state: State<'_, AppState>) -> Result<String, String> {
    // A file of its own per call: two snapshots at once never read each other's half-written frame.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = super::shots_dir()
        .map_err(|e| e.to_string())?
        .join(format!("frame-{}.jpg", NEXT.fetch_add(1, Ordering::Relaxed)));
    let path_str = path.to_string_lossy().to_string();
    let taken = {
        let _guard = state.mpv.shot_lock.lock().await;
        state.mpv.request(json!(["screenshot-to-file", path_str, "video"])).await
    };
    taken?;
    let read = tokio::fs::read(&path).await;
    let _ = tokio::fs::remove_file(&path).await;
    let bytes = read.map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        use base64::Engine as _;
        format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_batch_resets_tracks_deband_and_pipelines_initial_props_and_unpause() {
        let initial = vec![("sub-scale".into(), json!(1.15)), ("volume".into(), json!(85))];
        let batch = build_load_batch(
            true,
            "https://media.example.invalid/ep2.mkv",
            vec!["Referer: https://example.invalid".into()],
            "start=12.50",
            "no",
            &initial,
            false,
            false,
            true,
        );
        let cmds: Vec<Value> = batch.iter().map(|(c, _)| c.clone()).collect();
        assert_eq!(cmds[0], json!(["set_property", "video-zoom", 0]));
        assert!(cmds.contains(&json!(["set_property", "aid", "auto"])));
        assert!(cmds.contains(&json!(["set_property", "sid", "auto"])));
        assert!(cmds.contains(&json!(["set_property", "secondary-sid", "no"])));
        for prop in ["brightness", "contrast", "saturation", "gamma"] {
            assert!(cmds.contains(&json!(["set_property", prop, 0])), "{prop}");
        }
        assert!(cmds.contains(&json!(["set_property", "ab-loop-a", "no"])));
        assert!(cmds.contains(&json!(["set_property", "ab-loop-b", "no"])));
        assert!(cmds.contains(&json!(["set_property", "deband", "no"])));
        assert!(cmds.contains(&json!(["set_property", "volume", 85])));
        assert!(cmds.contains(&json!(["set_property", "sub-scale", 1.15])));
        // When !probing_opening && !start_paused, `pause=false` is pipelined right after `loadfile`.
        let load_pos = cmds.iter().position(|c| c[0] == "loadfile").unwrap();
        assert_eq!(
            cmds[load_pos],
            json!(["loadfile", "https://media.example.invalid/ep2.mkv", "replace", -1, "start=12.50"])
        );
        assert_eq!(cmds[load_pos + 1], json!(["set_property", "pause", false]));
    }

    #[test]
    fn load_batch_starts_paused_before_loadfile_when_probing_or_start_paused() {
        let initial =
            vec![("aid".into(), json!(2)), ("brightness".into(), json!(10)), ("ab-loop-a".into(), json!(30.0))];
        let batch = build_load_batch(
            false,
            "https://media.example.invalid/ep2.mkv",
            vec![],
            "start=5.00",
            "yes",
            &initial,
            false,
            true,
            false,
        );
        let cmds: Vec<Value> = batch.iter().map(|(c, _)| c.clone()).collect();
        // Explicit props in initial_props suppress their default resets.
        assert!(!cmds.contains(&json!(["set_property", "aid", "auto"])));
        assert!(cmds.contains(&json!(["set_property", "aid", 2])));
        assert!(!cmds.contains(&json!(["set_property", "brightness", 0])));
        assert!(cmds.contains(&json!(["set_property", "brightness", 10])));
        assert!(cmds.contains(&json!(["set_property", "contrast", 0])));
        assert!(!cmds.contains(&json!(["set_property", "ab-loop-a", "no"])));
        assert!(cmds.contains(&json!(["set_property", "ab-loop-a", 30.0])));
        assert!(cmds.contains(&json!(["set_property", "ab-loop-b", "no"])));
        assert!(cmds.contains(&json!(["set_property", "deband", "yes"])));
        let pause_pos = cmds.iter().position(|c| *c == json!(["set_property", "pause", true])).unwrap();
        let load_pos = cmds.iter().position(|c| c[0] == "loadfile").unwrap();
        assert_eq!(
            cmds[load_pos],
            json!(["loadfile", "https://media.example.invalid/ep2.mkv", "replace", "start=5.00"])
        );
        assert!(pause_pos < load_pos);
        assert!(!cmds.contains(&json!(["set_property", "pause", false])));
    }

    #[test]
    fn stop_cadence_reset_keeps_tuned_in_sync_for_next_episode() {
        let desired = Tune { frame_rate_match: FrameRateMatch::Seamless, fullscreen: true, ..Tune::default() };
        let mut active = desired;
        assert_eq!(active.frame_rate_props(), desired.frame_rate_props());
        assert!(clear_cadence_in_tuned(&mut active));
        assert_ne!(active.frame_rate_props(), desired.frame_rate_props());
        assert!(!clear_cadence_in_tuned(&mut active));
    }

    #[tokio::test]
    async fn lifecycle_lock_prevents_old_stop_from_killing_new_episode() {
        let mpv = Arc::new(Mpv::default());
        mpv.turns.ask(Some(1));
        mpv.turns.opened(Some(1));
        mpv.set_active_owner(Some(1));

        let log = Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));

        let stop_task = {
            let mpv = Arc::clone(&mpv);
            let log = Arc::clone(&log);
            tokio::spawn(async move {
                let _life = mpv.lifecycle_lock.lock().await;
                if !mpv.turns.may_stop(Some(1)) {
                    return;
                }
                mpv.turns.stopped_by(Some(1));
                mpv.clear_active_owner(Some(1));
                // Inject async yield where pre-fix `mpv_stop` lost the race to `mpv_load`.
                tokio::task::yield_now().await;
                log.locked().push("visible:false");
                tokio::task::yield_now().await;
                log.locked().push("stop");
            })
        };

        let load_task = {
            let mpv = Arc::clone(&mpv);
            let log = Arc::clone(&log);
            tokio::spawn(async move {
                mpv.turns.ask(Some(2));
                let _life = mpv.lifecycle_lock.lock().await;
                if !mpv.turns.wanted(Some(2)) {
                    return;
                }
                mpv.turns.opened(Some(2));
                mpv.set_active_owner(Some(2));
                log.locked().push("loadfile:ep2");
                log.locked().push("visible:true");
            })
        };

        let (r1, r2) = tokio::join!(stop_task, load_task);
        r1.unwrap();
        r2.unwrap();

        let events = log.locked().clone();
        // Either stop finished completely before loadfile, OR load ran first and stop was skipped:
        // in NEITHER interleaving may `stop` or `visible:false` follow `loadfile:ep2`.
        let load_idx = events.iter().position(|&e| e == "loadfile:ep2").expect("ep2 must load");
        assert!(!events[load_idx + 1..].contains(&"stop"), "stop ran after loadfile: {events:?}");
        assert!(!events[load_idx + 1..].contains(&"visible:false"), "visible:false ran after loadfile: {events:?}");
        assert_eq!(mpv.active_owner.load(Ordering::Acquire), 2);
    }

    #[tokio::test]
    async fn sub_add_requires_offered_url_and_blocks_credentials_and_metadata() {
        let offered = polar_addon::offered::Offered::default();

        // Unoffered URL must be rejected even if public.
        assert!(check_sub_add_url(&offered, "https://203.0.113.10/en.srt").is_err());

        // Offered public IP URL passes both lexical and DNS validation.
        offered.offer(["https://203.0.113.10/en.srt"]);
        let parsed_pub = check_sub_add_url(&offered, "https://203.0.113.10/en.srt").unwrap();
        assert!(verify_sub_add_dns(&parsed_pub).await.is_ok());

        // Offered LAN IP URL (e.g. from a local/LAN addon) is permitted if not metadata/link-local.
        offered.offer(["http://192.168.1.50:8096/subs/en.srt"]);
        let parsed_lan = check_sub_add_url(&offered, "http://192.168.1.50:8096/subs/en.srt").unwrap();
        assert!(verify_sub_add_dns(&parsed_lan).await.is_ok());

        // Even if somehow present in `offered`, credentials and metadata/link-local/0.0.0.0 are blocked.
        for bad in [
            "https://user:pass@203.0.113.10/en.srt",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.100.100.200/latest/meta-data/",
            "http://[fd00:ec2::254]/latest/meta-data/",
            "http://[fe80::1]/subs.srt",
            "http://metadata.google.internal/computeMetadata/v1/",
            "http://0.0.0.0:8080/subs.srt",
        ] {
            offered.offer([bad]);
            assert!(check_sub_add_url(&offered, bad).is_err(), "must reject {bad}");
        }

        // Public hostname failing DNS fails closed.
        let unresolvable = "https://definitely-does-not-exist.invalid/en.srt";
        offered.offer([unresolvable]);
        let parsed_bad = check_sub_add_url(&offered, unresolvable).unwrap();
        assert!(verify_sub_add_dns(&parsed_bad).await.is_err());
    }

    #[test]
    fn failed_load_phase2_cleanup_clears_owner_turns_and_opening() {
        let mpv = Mpv::default();
        mpv.turns.ask(Some(7));
        mpv.turns.opened(Some(7));
        mpv.set_active_owner(Some(7));
        *mpv.opening.locked() = Some(Opening::Ready { load: 3, full: (1920, 1080), bars: (0, 140) });

        cleanup_failed_load_owner(&mpv, Some(7), None, 3);

        assert_eq!(mpv.active_owner.load(Ordering::Acquire), 0);
        assert!(!mpv.turns.wanted(Some(7)));
        assert!(!mpv.owns(Some(7)));
        assert!(mpv.turns.may_stop(Some(99)), "loaded owner must be cleared back to 0");
        assert!(mpv.opening.locked().is_none());

        // Cleaning up a superseded load must not clobber a newer load's opening state or owner.
        mpv.turns.ask(Some(8));
        mpv.turns.opened(Some(8));
        mpv.set_active_owner(Some(8));
        *mpv.opening.locked() = Some(Opening::Probing(4));
        cleanup_failed_load_owner(&mpv, Some(7), None, 3);
        assert_eq!(mpv.active_owner.load(Ordering::Acquire), 8);
        assert_eq!(*mpv.opening.locked(), Some(Opening::Probing(4)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stop_previous_if_loaded_stops_prior_source_and_tears_down_broken_conn() {
        use tokio::io::AsyncBufReadExt;

        let mpv = Mpv::default();

        // 1. Superseded load must NOT stop the active source.
        mpv.turns.ask_turn(Some(1), Some(1));
        mpv.turns.opened_turn(Some(1), Some(1));
        mpv.set_active_owner(Some(1));
        mpv.turns.ask_turn(Some(2), Some(1));
        stop_previous_if_loaded(&mpv, Some(1), Some(1)).await;
        assert!(mpv.turns.has_loaded());
        assert_eq!(mpv.active_owner.load(Ordering::Acquire), 1);

        // 2. Wanted replacement load immediately sends ["stop"] over IPC, clears prior state, and keeps healthy Conn.
        {
            let (conn, peer, pending) = super::super::make_test_conn(false);
            *mpv.conn.lock().await = Some(conn);
            mpv.conn_gen.store(1, Ordering::Release);
            mpv.awaiting_start_load.store(1, Ordering::Release);
            mpv.buffering.store(true, Ordering::Release);
            *mpv.source.locked() = Some(SourceInfo {
                load: 1,
                url: "https://media.example.invalid/old.mkv".into(),
                fields: vec![],
                probe_url: None,
                probe_headers: vec![],
                torrent: false,
            });

            let responder = tokio::spawn(async move {
                let mut reader = tokio::io::BufReader::new(peer);
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                let msg: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(msg["command"], json!(["stop"]));
                let id = msg["request_id"].as_u64().unwrap();
                if let Some(tx) = pending.locked().remove(&id) {
                    let _ = tx.send(Ok(Value::Null));
                }
            });

            stop_previous_if_loaded(&mpv, Some(2), Some(1)).await;
            responder.await.unwrap();

            assert!(!mpv.turns.has_loaded());
            assert_eq!(mpv.active_owner.load(Ordering::Acquire), 0);
            assert_eq!(mpv.awaiting_start_load.load(Ordering::Acquire), 0);
            assert!(!mpv.buffering.load(Ordering::Acquire));
            assert!(mpv.source.locked().is_none());
            assert!(mpv.is_connected(), "healthy Conn stays connected for the replacement load");
            mpv.kill();
        }

        // 3. When IPC stop fails (broken/closed Conn), stop_previous_if_loaded tears down the Conn so old audio cannot leak.
        {
            let (conn, _peer, _) = super::super::make_test_conn(true);
            *mpv.conn.lock().await = Some(conn);
            mpv.conn_gen.store(2, Ordering::Release);
            mpv.turns.ask_turn(Some(3), Some(1));
            mpv.turns.opened_turn(Some(3), Some(1));
            mpv.set_active_owner(Some(3));
            mpv.turns.ask_turn(Some(4), Some(1));

            stop_previous_if_loaded(&mpv, Some(4), Some(1)).await;

            assert!(!mpv.turns.has_loaded());
            assert!(!mpv.is_connected());
            assert!(mpv.conn.lock().await.is_none(), "broken Conn must be torn down when stop fails");
        }
    }
}
