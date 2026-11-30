//! The `mpv_*` commands the page calls: whether mpv can play here, load,
//! allow-listed commands and properties, picture/sound presets, stop, and a
//! snapshot of the frame for blurred overlays.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use polar_player::allow::{check_command, check_property, is_web_url};
use polar_player::crop::{zoom_for, CROPDETECT};
use polar_player::thumbs::{ThumbResponse, ThumbUnavailable};
use polar_player::tune::Tune;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State, WebviewWindow};

use super::autocrop::{autocrop, panscan_fills};
#[cfg(windows)]
use super::mpv_binary;
#[cfg(mpv_apple)]
use super::mpv_library;
use super::preroll::{opening, Lookahead, Opening};
use super::{thumbs, SourceInfo};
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
    Ok(state.mpv.thumbs.grab(source, time_s, duration_s).await)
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

/// Hide the system's bars while the player is open, and show them again when it closes. On
/// iPhones and iPads: the status bar, and the home indicator until the screen is touched
/// (ios/system_bars.m). Elsewhere nothing changes.
#[tauri::command]
pub fn player_system_bars(hidden: bool) {
    #[cfg(target_os = "ios")]
    {
        extern "C" {
            fn polar_set_system_bars_hidden(hide: std::ffi::c_int);
        }
        unsafe { polar_set_system_bars_hidden(hidden.into()) }
    }
    #[cfg(not(target_os = "ios"))]
    let _ = hidden;
}

/// Keep the screen from dimming and locking while a video plays, and let it again when it stops. On
/// iPhones and iPads the idle timer (ios/system_bars.m); on a Mac a display-sleep activity
/// (macos/power.m), since libmpv drawing through the render API doesn't hold one itself. Android's
/// comes through the page's bridge (src/lib/platform/back.ts); Windows' mpv process holds its own.
#[tauri::command]
pub fn player_keep_awake(on: bool) {
    #[cfg(target_os = "ios")]
    {
        extern "C" {
            fn polar_set_keep_awake(on: std::ffi::c_int);
        }
        unsafe { polar_set_keep_awake(on.into()) }
    }
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn polar_macos_set_keep_awake(on: std::ffi::c_int);
        }
        unsafe { polar_macos_set_keep_awake(on.into()) }
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    let _ = on;
}

/// The screen's brightness from 0 to 1, for the player's swipe on the left half: on iPhones and iPads
/// (ios/brightness.m). Android's comes through the page's bridge (src/lib/platform/brightness.ts);
/// elsewhere there is none to read.
#[tauri::command]
pub fn player_brightness() -> Option<f64> {
    #[cfg(target_os = "ios")]
    {
        extern "C" {
            fn polar_screen_brightness() -> f64;
        }
        let level = unsafe { polar_screen_brightness() };
        return level.is_finite().then(|| level.clamp(0.0, 1.0));
    }
    #[cfg(not(target_os = "ios"))]
    None
}

/// Set the screen's brightness while the player is open (`level` from 0 to 1), or give back the
/// one it had (`None`). iOS puts the old level back by itself while the app is in the background
/// (ios/brightness.m). Elsewhere nothing changes.
#[tauri::command]
pub fn player_set_brightness(level: Option<f64>) {
    #[cfg(target_os = "ios")]
    {
        extern "C" {
            fn polar_set_screen_brightness(level: f64);
        }
        let level = level.filter(|l| l.is_finite()).map_or(-1.0, |l| l.clamp(0.0, 1.0));
        unsafe { polar_set_screen_brightness(level) }
    }
    #[cfg(not(target_os = "ios"))]
    let _ = level;
}

/// Load `url` (optionally starting at `start` seconds) and play. With `probe_id`,
/// the link check reports its steps as `player://probe` events. `headers` are
/// the stream's `behaviorHints.proxyHeaders.request`; only those
/// `polar_player::headers` passes reach the link check and mpv. `link`: a link the user chose
/// (Watch a Link), checked without the placeholder rule for add-on streams (#474).
/// `owner`: the page's player that asks, so a load it no longer wants is dropped (`polar_player::turns`).
/// `user_config`: mpv reads the user's own mpv folder (desktop; restarted with or without it when that changes).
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
    headers: Option<std::collections::HashMap<String, String>>,
    link: Option<bool>,
    owner: Option<u64>,
    user_config: Option<bool>,
) -> Result<(), CmdError> {
    state.mpv.turns.ask(owner);
    // Web streams, a finished download, or a file the user opened - never any other path on disk.
    let downloaded = app.state::<Arc<crate::downloads::Downloads>>().owns(&url);
    let opened = app.state::<Arc<crate::local_files::LocalFiles>>().owns(&url);
    if !is_web_url(&url) && !downloaded && !opened {
        return Err(CmdError::Unsupported("only http(s) streams, downloads and files you opened can be played".into()));
    }
    // Ours as they are: a download, a file the user opened, or the torrent engine's loopback link.
    let torrent = crate::torrent::owns(&app, &url);
    let local = downloaded || opened || torrent;
    // A link that's not ready yet, or a placeholder clip in place of the video.
    let headers =
        if local { Vec::new() } else { polar_player::headers::playback_headers(&headers.unwrap_or_default()) };
    let url = if local {
        url
    } else {
        crate::streamcheck::prepare(&app, &url, headers.clone(), probe_id, link.unwrap_or(false)).await?
    };
    // Where the check ended up must still be a web link (it refuses redirects off the web itself).
    if !local && !is_web_url(&url) {
        return Err(CmdError::Unsupported("only http(s) streams, downloads and files you opened can be played".into()));
    }
    if !state.mpv.turns.wanted(owner) {
        return Ok(());
    }
    state.mpv.touch();
    state.mpv.ensure(&app, &window, user_config.unwrap_or(false)).await.map_err(CmdError::Player)?;
    let mut options = String::new();
    if let Some(s) = start.filter(|s| *s > 1.0) {
        options = format!("start={s:.2}");
    }
    // A file the user opened: subtitles beside it ("Film.srt", "Film.en.srt") load with it.
    if opened {
        options = if options.is_empty() { "sub-auto=fuzzy".into() } else { format!("{options},sub-auto=fuzzy") };
    }
    // The link check and starting mpv took a while: a player picked since then is the one to load.
    if !state.mpv.turns.wanted(owner) {
        return Ok(());
    }
    // A new file is measured afresh (autocrop): drop the last one's crop.
    let load = state.mpv.loads.fetch_add(1, Ordering::SeqCst) + 1;
    state.mpv.held.store(false, Ordering::SeqCst);
    state.mpv.playhead.store(f64::NAN.to_bits(), Ordering::SeqCst);
    state.mpv.request(json!(["set_property", "video-zoom", 0])).await.ok();
    // The add-on's headers for this source, or none left over from the last one.
    let fields = polar_player::headers::mpv_fields(&headers);
    *state.mpv.source.locked() = Some(SourceInfo { load, url: url.clone(), fields: fields.clone(), torrent });
    state.mpv.thumbs.reset(load);
    // Autocrop: probe the opening while this load buffers, and start paused
    // until the probe is done or out of time (docs/autocrop.md §3).
    let probe = state.mpv.tuned.locked().autocrop.then(|| {
        *state.mpv.opening.locked() = Some(Opening::Probing(load));
        tauri::async_runtime::spawn(opening(url.clone(), fields.clone(), start.unwrap_or(0.0)))
    });
    if !state.mpv.turns.wanted(owner) {
        return Ok(());
    }
    state.mpv.turns.opened(owner);
    let loaded = load_paused(&state, &url, fields, &options, probe.is_some()).await;
    let found = match probe {
        Some(task) if loaded.is_ok() => task.await.ok().flatten(),
        // The probe stops by itself once its wait is over.
        _ => None,
    };
    // Stopped or superseded while loading paused or probing the opening: don't zoom, unpause or show mpv.
    if !state.mpv.turns.wanted(owner) {
        {
            let mut slot = state.mpv.opening.locked();
            if matches!(*slot, Some(Opening::Probing(l)) if l == load) {
                *slot = None;
            }
        }
        if state.mpv.turns.may_stop(owner) {
            state.mpv.set_visible(false).await;
            let _ = state.mpv.request(json!(["stop"])).await;
            state.mpv.turns.stopped_by(owner);
        }
        return Ok(());
    }
    if let Some(f) = found {
        if let Ok(osd) = state.mpv.request(json!(["get_property", "osd-dimensions"])).await {
            let int = |k: &str| osd.get(k).and_then(Value::as_i64).filter(|n| *n > 0);
            if let (Some(w), Some(h)) = (int("w"), int("h")) {
                let zoom = zoom_for(f.bars, f.full, f.display, (w, h), panscan_fills(&state.mpv).await);
                state.mpv.request(json!(["set_property", "video-zoom", zoom])).await.ok();
            }
        }
    }
    {
        let mut slot = state.mpv.opening.locked();
        if matches!(*slot, Some(Opening::Probing(l)) if l == load) {
            *slot = found.map(|f| Opening::Ready { load, full: f.full, bars: f.bars });
        }
    }
    loaded?;
    state.mpv.request(json!(["set_property", "pause", false])).await.map_err(CmdError::Player)?;
    state.mpv.set_visible(true).await;
    Ok(())
}

/// Send the headers and load `url`, paused if `paused` (else playing from
/// the next `pause` change on).
async fn load_paused(
    state: &AppState,
    url: &str,
    fields: Vec<String>,
    options: &str,
    paused: bool,
) -> Result<(), CmdError> {
    state.mpv.request(json!(["set_property", "http-header-fields", fields])).await.map_err(CmdError::Player)?;
    if paused {
        state.mpv.request(json!(["set_property", "pause", true])).await.map_err(CmdError::Player)?;
    }
    state.mpv.request(json!(["loadfile", url, "replace", -1, options])).await.map_err(CmdError::Player)?;
    Ok(())
}

/// An allow-listed mpv command, e.g. `["seek", 10, "relative"]`.
#[tauri::command]
pub async fn mpv_command(state: State<'_, AppState>, args: Vec<Value>) -> Result<Value, String> {
    check_command(&args)?;
    state.mpv.request(Value::Array(args)).await
}

#[tauri::command]
pub async fn mpv_set(state: State<'_, AppState>, name: String, value: Value) -> Result<(), String> {
    check_property(&name)?;
    state.mpv.request(json!(["set_property", name, value])).await.map(|_| ())
}

/// Apply [`Tune`] to the running mpv. Takes effect immediately (audio
/// filters, decoding, debanding) or from the next read-ahead (cache).
#[tauri::command]
pub async fn mpv_tune(app: AppHandle, state: State<'_, AppState>, tune: Tune) -> Result<(), String> {
    if state.mpv.conn.lock().await.is_none() {
        return Ok(());
    }
    let mpv = &state.mpv;
    let was = *mpv.tuned.locked();
    if was == tune {
        return Ok(());
    }
    if was.audio_filters() != tune.audio_filters() {
        mpv.request(json!(["set_property", "af", tune.audio_filters()])).await?;
    }
    if was.drc_scale() != tune.drc_scale() {
        // Native AC-3/E-AC-3 decoder DRC: best-effort so older mpv builds still succeed.
        let _ = mpv.request(json!(["set_property", "ad-lavc-o", tune.drc_scale()])).await;
    }
    if was.hwdec_mode() != tune.hwdec_mode() {
        #[cfg(target_os = "android")]
        let mode = tune.android_hwdec();
        #[cfg(target_os = "ios")]
        let mode = tune.ios_hwdec();
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let mode = tune.hwdec_mode();
        mpv.request(json!(["set_property", "hwdec", mode])).await?;
    }
    // cropdetect runs unless our detector reads every frame (Tune::cropdetect).
    if was.cropdetect() != tune.cropdetect() {
        if tune.cropdetect() {
            mpv.request(json!(["vf", "add", CROPDETECT])).await?;
        } else {
            mpv.request(json!(["vf", "remove", "@autocrop"])).await?;
        }
    }
    if was.autocrop != tune.autocrop {
        if !tune.autocrop {
            mpv.request(json!(["set_property", "video-zoom", 0])).await?;
        }
        // Dialogue placed and sized by the window rather than the (zoomed)
        // picture, so cropping never moves, grows or stretches it. See
        // [`zoom_for`]. Positioned signs still follow the picture.
        mpv.request(json!(["set_property", "sub-ass-force-margins", tune.autocrop])).await?;
        mpv.request(json!(["set_property", "sub-ass-scale-with-window", tune.autocrop])).await?;
    }
    if was.deband != tune.deband {
        mpv.request(json!(["set_property", "deband", tune.deband.mpv_deband()])).await?;
    }
    if was.spdif() != tune.spdif() {
        mpv.request(json!(["set_property", "audio-spdif", tune.spdif()])).await?;
    }
    if was.hdr != tune.hdr {
        let hint = tune.hdr.colorspace_hint();
        // "auto" is new in mpv 0.40: an older mpv (one found on PATH) is told "no", its own default.
        if mpv.request(json!(["set_property", "target-colorspace-hint", hint])).await.is_err() && hint == "auto" {
            mpv.request(json!(["set_property", "target-colorspace-hint", "no"])).await?;
        }
        // Dynamic HDR→SDR peak tracking when tone-mapping to SDR; best-effort for older mpv.
        for &(prop, val) in tune.hdr.tone_mapping_props() {
            let _ = mpv.request(json!(["set_property", prop, val])).await;
        }
    }
    if was.sub_hdr != tune.sub_hdr {
        // An older mpv (one found on PATH) may not have it: it keeps its own.
        let _ = mpv.request(json!(["set_property", "sub-hdr-peak", tune.sub_hdr.peak()])).await;
    }
    if was.frame_rate_props() != tune.frame_rate_props() {
        for &(prop, val) in tune.frame_rate_props() {
            let _ = mpv.request(json!(["set_property", prop, val])).await;
        }
    }
    #[cfg(target_os = "android")]
    if was.frame_rate_match != tune.frame_rate_match || was.fullscreen != tune.fullscreen {
        if tune.fullscreen && tune.frame_rate_match != polar_player::tune::FrameRateMatch::Off {
            let fps = mpv
                .request(json!(["get_property", "container-fps"]))
                .await
                .ok()
                .and_then(|v| v.as_f64())
                .filter(|f| f.is_finite() && (12.0..=120.0).contains(f))
                .unwrap_or(0.0) as f32;
            let seamless = tune.frame_rate_match == polar_player::tune::FrameRateMatch::Seamless;
            super::android::set_surface_frame_rate(fps, seamless);
        } else {
            super::android::set_surface_frame_rate(0.0, true);
        }
    }
    if was.buffer != tune.buffer {
        let (secs, bytes) = tune.cache();
        mpv.request(json!(["set_property", "cache-secs", secs])).await?;
        mpv.request(json!(["set_property", "demuxer-max-bytes", bytes])).await?;
    }
    *mpv.tuned.locked() = tune;
    if tune.autocrop && !was.autocrop {
        let run = mpv.autocrop_run.fetch_add(1, Ordering::SeqCst) + 1;
        tauri::async_runtime::spawn(autocrop(app, run));
    }
    Ok(())
}

/// Stop playback but keep mpv alive (idle) for the next title.
#[tauri::command]
pub async fn mpv_stop(app: AppHandle, state: State<'_, AppState>, owner: Option<u64>) -> Result<(), String> {
    // A player that was left: mpv has its successor's file by now, which isn't its to stop.
    if !state.mpv.turns.may_stop(owner) {
        return Ok(());
    }
    state.mpv.turns.stopped_by(owner);
    state.mpv.thumbs.stop();
    if state.mpv.conn.lock().await.is_none() {
        return Ok(());
    }
    #[cfg(target_os = "android")]
    super::android::set_surface_frame_rate(0.0, true);
    // Reset display-resample / interpolation when stopping playback so browsing stays clean.
    let _ = state.mpv.request(json!(["set_property", "video-sync", "audio"])).await;
    let _ = state.mpv.request(json!(["set_property", "interpolation", "no"])).await;
    state.mpv.schedule_idle_shutdown(&app);
    state.mpv.set_visible(false).await;
    state.mpv.request(json!(["stop"])).await.map(|_| ())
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
    let _ = mpv.request(json!(["set_property", "screenshot-jpeg-quality", 95])).await;
    let taken = mpv.request(json!(["screenshot-to-file", path.to_string_lossy(), "subtitles"])).await;
    let _ = mpv.request(json!(["set_property", "screenshot-jpeg-quality", 70])).await;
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
    let path = super::shots_dir().join(format!("frame-{}.jpg", NEXT.fetch_add(1, Ordering::Relaxed)));
    let path_str = path.to_string_lossy().to_string();
    let taken = {
        let _guard = state.mpv.shot_lock.lock().await;
        state.mpv.request(json!(["screenshot-to-file", path_str, "video"])).await
    };
    taken?;
    let read = tokio::fs::read(&path).await;
    let _ = tokio::fs::remove_file(&path).await;
    let bytes = read.map_err(|e| e.to_string())?;
    use base64::Engine as _;
    Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}
