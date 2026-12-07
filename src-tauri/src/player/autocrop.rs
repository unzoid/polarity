//! Autocrop: zooming past the black bars, frame by frame (the rules are
//! `polar_player::crop`; this is the mpv side). Bars are read by cropdetect
//! inside mpv and by our own detector (`polar_player::bars`) from
//! screenshots, as `polar_player::sampler` decides: around cropdetect's
//! changes by default, every frame on macOS and with the setting.
//! `polar_player::frames` says which bars the frame on screen gets.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use polar_player::bars::{banding_score, levels_for, Levels, Measured, DEBAND_OFF_SCORE, DEBAND_ON_SCORE};
use polar_player::crop::{cropdetect_for, cropdetect_reading, zoom_for, CropZoom, Rect, CROPDETECT};
use polar_player::frames::{Ask, Frames, Jumps};
use polar_player::sampler::Sampler;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::sync::mpsc;

use super::preroll::{ahead, stop_ahead, Opening};
use super::Mpv;
use crate::locks::Locked;
use crate::AppState;

/// Property-change ids from here up are autocrop's own observations: the
/// reader hands them to the running [`autocrop`] task instead of the UI.
pub(super) const CROP_OBSERVE_BASE: u64 = 1 << 32;
/// Sentinel IDs for the primary player observations (`pause`, `seeking`) shared with
/// autocrop by `read_loop`. `time-pos` keeps its own observation registered immediately after
/// `vf-metadata/autocrop` so each frame's cropdetect reading arrives strictly before its tick.
pub(super) const CROP_SHARED_PAUSE: u64 = 2;
pub(super) const CROP_SHARED_SEEKING: u64 = 3;

/// Cached event-driven geometry state updated via `observe_property` (eliminates 16 req/s polling).
#[derive(Default)]
struct GeomState {
    size: Option<(i64, i64)>,
    display: Option<(i64, i64)>,
    window: Option<(i64, i64)>,
    fill: bool,
    filter: Option<&'static str>,
    levels: Option<Levels>,
    frame: f64,
}

impl GeomState {
    fn update_params(&mut self, params: &Value) {
        let int = |k: &str| params.get(k).and_then(Value::as_i64).filter(|n| *n > 0);
        match (int("w"), int("h"), int("dw"), int("dh")) {
            (Some(w), Some(h), Some(dw), Some(dh)) => {
                self.size = Some((w, h));
                self.display = Some((dw, dh));
                let gamma = params.get("gamma").and_then(Value::as_str);
                self.filter = Some(cropdetect_for(gamma));
                self.levels = Some(levels_for(gamma));
            }
            _ => {
                self.size = None;
                self.display = None;
            }
        }
    }

    fn update_osd(&mut self, osd: &Value) {
        let int = |k: &str| osd.get(k).and_then(Value::as_i64).filter(|n| *n > 0);
        self.window = int("w").zip(int("h"));
    }

    fn update_fps(&mut self, fps: &Value) {
        let f = fps.as_f64().filter(|f| (1.0..=300.0).contains(f)).unwrap_or(24.0);
        self.frame = 1.0 / f;
    }

    fn update_panscan(&mut self, val: &Value) {
        self.fill = val.as_f64().is_some_and(|p| p > 0.5);
    }

    fn geometry(&self) -> Option<CropGeometry> {
        Some(CropGeometry {
            size: self.size?,
            display: self.display?,
            window: self.window?,
            fill: self.fill,
            filter: self.filter.unwrap_or(CROPDETECT),
            levels: self.levels.unwrap_or_else(|| levels_for(None)),
            frame: if self.frame > 0.0 { self.frame } else { 1.0 / 24.0 },
        })
    }
}

/// Ensures `Mpv::crop_active` is cleared on exit without clobbering a newer autocrop run.
struct CropActiveGuard {
    active: std::sync::Arc<std::sync::atomic::AtomicU64>,
    run: u64,
}
impl Drop for CropActiveGuard {
    fn drop(&mut self) {
        let _ = self.active.compare_exchange(self.run, 0, Ordering::AcqRel, Ordering::Relaxed);
    }
}

/// What [`autocrop`] needs to know about the video and the window.
#[derive(Debug, Clone, Copy)]
struct CropGeometry {
    /// Frame size in video pixels, and as displayed (non-square pixels).
    size: (i64, i64),
    display: (i64, i64),
    window: (i64, i64),
    /// The player's Fill is on (mpv's `panscan`, #183): the picture covers the window.
    fill: bool,
    /// The cropdetect filter this video needs ([`cropdetect_for`]), and our
    /// detector's levels.
    filter: &'static str,
    levels: Levels,
    /// How long a frame lasts, in seconds (1/24 when mpv doesn't say).
    frame: f64,
}

/// A screenshot read by our detector, for the load and frame size it was taken in.
struct Shot {
    load: u64,
    size: (i64, i64),
    /// The [`Ask`] it answers (the frame on screen while paused), if any.
    still: Option<u64>,
    /// The pts of the frame read, when it's sure (macOS: `time-pos` the
    /// same before and after reading it), for [`Sampler::predict`].
    pts: Option<f64>,
    /// The reading (`Some(None)`: a black frame), `None` if no frame came.
    measured: Option<Option<Measured>>,
    /// CAMBI-inspired banding score computed on the same decoded frame (for `DebandMode::Auto`).
    banding: Option<f32>,
    /// True when the shot was taken solely for periodic auto-deband sampling (do not feed autocrop).
    deband_only: bool,
    /// Bytes mpv wrote for it (none on macOS, where it comes in memory).
    written: u64,
    /// Time spent reading it here (the file and our detector).
    ours: Duration,
}

/// How often `DebandMode::Auto` samples a frame when autocrop is off or settled (`AroundChanges`).
const AUTO_DEBAND_EVERY: Duration = Duration::from_secs(4);

fn next_deband_state(currently_on: bool, score: f32) -> bool {
    if currently_on {
        score >= DEBAND_OFF_SCORE
    } else {
        score >= DEBAND_ON_SCORE
    }
}

/// Take a screenshot of the frame shown now and read it with our detector:
/// an uncompressed PNG mpv writes to this app's folder, read and deleted.
#[cfg(not(mpv_apple))]
async fn take_shot(app: AppHandle, load: u64, g: CropGeometry, still: Option<u64>, deband_only: bool) -> Shot {
    use std::sync::atomic::AtomicU64;

    use polar_player::bars::detect;
    use polar_player::png::decode_stored;

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut shot = Shot {
        load,
        size: g.size,
        still,
        pts: None,
        measured: None,
        banding: None,
        deband_only,
        written: 0,
        ours: Duration::ZERO,
    };
    let Ok(dir) = super::shots_dir() else { return shot };
    let path = dir.join(format!("autocrop-{}.png", NEXT.fetch_add(1, Ordering::Relaxed)));
    let mpv = &app.state::<AppState>().mpv;
    let taken = mpv.request(json!(["screenshot-to-file", path.to_string_lossy(), "video"])).await;
    let started = Instant::now();
    let bytes = tokio::fs::read(&path).await.ok();
    let _ = tokio::fs::remove_file(&path).await;
    let Some(bytes) = bytes.filter(|_| taken.is_ok()) else { return shot };
    shot.written = bytes.len() as u64;
    let check_banding = deband_only || mpv.tuned.locked().deband.is_auto();
    let parsed = tokio::task::spawn_blocking(move || {
        let img = decode_stored(&bytes)?;
        let frame = img.frame();
        let measured = if deband_only {
            None
        } else {
            Some(detect(&frame, g.levels).map(|m| m.scaled((img.w as i64, img.h as i64), g.size)))
        };
        let banding = check_banding.then(|| banding_score(&frame));
        Some((measured, banding))
    })
    .await
    .ok()
    .flatten();
    if let Some((m, b)) = parsed {
        shot.measured = m;
        shot.banding = b;
    }
    shot.ours = started.elapsed();
    shot
}

/// Lightweight banding-only frame sample for standalone `DebandMode::Auto` (when autocrop is off).
#[cfg(not(mpv_apple))]
async fn take_banding_shot(app: &AppHandle) -> Option<f32> {
    use std::sync::atomic::AtomicU64;

    use polar_player::png::decode_stored;

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = super::shots_dir().ok()?.join(format!("deband-{}.png", NEXT.fetch_add(1, Ordering::Relaxed)));
    let mpv = &app.state::<AppState>().mpv;
    let taken = mpv.request(json!(["screenshot-to-file", path.to_string_lossy(), "video"])).await;
    let bytes = tokio::fs::read(&path).await.ok();
    let _ = tokio::fs::remove_file(&path).await;
    let bytes = bytes.filter(|_| taken.is_ok())?;
    tokio::task::spawn_blocking(move || {
        let img = decode_stored(&bytes)?;
        Some(banding_score(&img.frame()))
    })
    .await
    .ok()
    .flatten()
}

/// Shared cached reader of the running in-app Apple player's frames, keyed by `Mpv::conn_gen`.
#[cfg(mpv_apple)]
static APPLE_FRAMES: std::sync::Mutex<Option<(u64, std::sync::Arc<super::apple::Frames>)>> =
    std::sync::Mutex::new(None);

#[cfg(mpv_apple)]
fn cached_for_gen<T: Clone>(
    slot: &mut Option<(u64, T)>,
    key: u64,
    open: impl FnOnce() -> Option<T>,
) -> Option<(u64, T)> {
    if key == 0 {
        return None;
    }
    match slot.as_ref() {
        Some((k, f)) if *k == key => Some((key, f.clone())),
        _ => {
            let f = open()?;
            *slot = Some((key, f.clone()));
            Some((key, f))
        }
    }
}

#[cfg(mpv_apple)]
fn clear_for_gen<T>(slot: &mut Option<(u64, T)>, key: u64) {
    if slot.as_ref().is_some_and(|(k, _)| *k == key) {
        *slot = None;
    }
}

#[cfg(mpv_apple)]
fn clear_apple_frames_if(key: u64) {
    clear_for_gen(&mut APPLE_FRAMES.locked(), key);
}

#[cfg(mpv_apple)]
async fn apple_frames(app: &AppHandle) -> Option<(u64, std::sync::Arc<super::apple::Frames>)> {
    use std::sync::Arc;

    use super::{Conn, Engine};

    let state = app.state::<AppState>();
    let guard = state.mpv.conn.lock().await;
    let Conn { engine: Engine::InApp(player), closed, .. } = guard.as_ref()? else { return None };
    if closed.load(Ordering::Acquire) {
        return None;
    }
    let key = state.mpv.conn_gen.load(Ordering::Acquire);
    cached_for_gen(&mut APPLE_FRAMES.locked(), key, || player.frames().map(Arc::new))
}

/// Read the frame shown now with our detector, in memory: libmpv runs in
/// the app here ([`super::apple::Frames`]).
#[cfg(mpv_apple)]
async fn take_shot(app: AppHandle, load: u64, g: CropGeometry, still: Option<u64>, deband_only: bool) -> Shot {
    use polar_player::bars::detect;
    use polar_player::lookahead::PTS_SLACK;

    let mut shot = Shot {
        load,
        size: g.size,
        still,
        pts: None,
        measured: None,
        banding: None,
        deband_only,
        written: 0,
        ours: Duration::ZERO,
    };
    let time_pos = || async {
        let mpv = &app.state::<AppState>().mpv;
        mpv.request(json!(["get_property", "time-pos"])).await.ok().and_then(|t| t.as_f64())
    };
    let check_banding = deband_only || app.state::<AppState>().mpv.tuned.locked().deband.is_auto();
    let Some((key, frames)) = apple_frames(&app).await else { return shot };
    let started = Instant::now();
    let before = if deband_only { None } else { time_pos().await };
    let read = tokio::task::spawn_blocking(move || {
        frames.read(|frame| {
            let measured = if deband_only {
                None
            } else {
                Some(detect(&frame, g.levels).map(|m| m.scaled((frame.w as i64, frame.h as i64), g.size)))
            };
            let banding = check_banding.then(|| banding_score(&frame));
            (measured, banding)
        })
    })
    .await
    .ok()
    .flatten();
    if read.is_none() {
        // The player may have gone: drop only this generation's reader so a newer player isn't evicted.
        clear_apple_frames_if(key);
    }
    // A new frame shown meanwhile: which of the two was read isn't sure.
    if !deband_only {
        let after = time_pos().await;
        shot.pts = before.zip(after).filter(|(b, a)| (a - b).abs() <= PTS_SLACK).map(|(b, _)| b);
    }
    if let Some((m, b)) = read {
        shot.measured = m;
        shot.banding = b;
    }
    shot.ours = started.elapsed();
    shot
}

/// Lightweight in-memory banding-only frame sample for standalone `DebandMode::Auto` on Apple.
#[cfg(mpv_apple)]
async fn take_banding_shot(app: &AppHandle) -> Option<f32> {
    let (key, frames) = apple_frames(app).await?;
    let score = tokio::task::spawn_blocking(move || frames.read(|frame| banding_score(&frame))).await.ok().flatten();
    if score.is_none() {
        clear_apple_frames_if(key);
    }
    score
}

/// Periodic banding detector for `DebandMode::Auto` when `autocrop` is off.
pub(super) async fn auto_deband(app: AppHandle, run: u64) {
    let mut last_load = 0u64;
    let mut auto_deband_active = false;
    let mut delay = Duration::from_secs(1);
    loop {
        tokio::time::sleep(delay).await;
        delay = AUTO_DEBAND_EVERY;
        let state = app.state::<AppState>();
        let mpv = &state.mpv;
        let tune = *mpv.tuned.locked();
        if !tune.deband.is_auto()
            || tune.autocrop
            || !mpv.is_connected()
            || mpv.deband_run.load(Ordering::SeqCst) != run
        {
            break;
        }
        let load = mpv.loads.load(Ordering::SeqCst);
        if load == 0 {
            auto_deband_active = false;
            last_load = 0;
            continue;
        }
        if load != last_load {
            auto_deband_active = false;
            last_load = load;
        }
        let Ok(vals) =
            mpv.request_batch(&[json!(["get_property", "pause"]), json!(["get_property", "idle-active"])]).await
        else {
            continue;
        };
        let paused = vals.first().and_then(|r| r.as_ref().ok()).and_then(Value::as_bool).unwrap_or(true);
        let idle = vals.get(1).and_then(|r| r.as_ref().ok()).and_then(Value::as_bool).unwrap_or(true);
        if paused || idle {
            continue;
        }
        let Some(score) = take_banding_shot(&app).await else {
            continue;
        };
        let tune_now = *mpv.tuned.locked();
        if !tune_now.deband.is_auto()
            || tune_now.autocrop
            || !mpv.is_connected()
            || mpv.deband_run.load(Ordering::SeqCst) != run
            || mpv.loads.load(Ordering::SeqCst) != load
        {
            continue;
        }
        let next_on = next_deband_state(auto_deband_active, score);
        if next_on != auto_deband_active {
            auto_deband_active = next_on;
            let _ = mpv.set_prop("deband", if next_on { "yes" } else { "no" }).await;
        }
    }
}

/// A screenshot that hasn't come back after this long no longer holds up the next.
const SHOT_GIVE_UP: Duration = Duration::from_secs(2);
/// How often the screenshots' cost goes to the log.
const COST_EVERY: Duration = Duration::from_secs(10);

/// What our detector's screenshots cost, logged every [`COST_EVERY`] while
/// they're taken (docs/autocrop.md §2, measured on the desktop build).
#[derive(Default)]
struct Cost {
    since: Option<Instant>,
    shots: u64,
    written: u64,
    ours: Duration,
}

impl Cost {
    fn add(&mut self, shot: &Shot) {
        self.since.get_or_insert_with(Instant::now);
        self.shots += 1;
        self.written += shot.written;
        self.ours += shot.ours;
        let Some(since) = self.since.filter(|s| s.elapsed() >= COST_EVERY) else { return };
        let secs = since.elapsed().as_secs_f64();
        tracing::info!(
            "autocrop: {:.1} screenshots/s, {:.1} MB/s written, {:.1} ms each reading them here",
            self.shots as f64 / secs,
            self.written as f64 / secs / 1e6,
            self.ours.as_secs_f64() * 1000.0 / self.shots as f64,
        );
        *self = Cost::default();
    }
}

/// While autocrop is on: mpv reports cropdetect's reading whenever it
/// changes, the playback position once per displayed frame and whether
/// it's paused, observed in that order so each frame's reading arrives
/// before its tick. [`Frames`] says which bars each frame gets: playing
/// on, the next frame's, from cropdetect's reading or our detector's from a
/// screenshot ([`take_shot`], one at a time, as [`Sampler`] says) and the
/// changes the lookahead ([`preroll::ahead`](super::preroll::ahead))
/// scheduled on it; after a seek or a frame step, the bars the lookahead
/// read for that frame, checked (paused) by a screenshot of it, or
/// playback held until that screenshot is read. [`CropZoom`] sends the
/// zoom, always as a jump. Each change is logged with the rule that made
/// it. While paused no frames come and nothing changes, except keeping the
/// zoom right for the window.
pub(super) async fn autocrop(app: AppHandle, run: u64) {
    // Register `vf-metadata/autocrop` immediately before `time-pos` so mpv delivers each frame's
    // cropdetect reading before its tick. `pause` and `seeking` are shared from `read_loop`.
    let meta_id = CROP_OBSERVE_BASE + run * 8;
    let frame_id = meta_id + 1;
    let params_id = meta_id + 2;
    let osd_id = meta_id + 3;
    let fps_id = meta_id + 4;
    let panscan_id = meta_id + 5;
    let obs = [
        (meta_id, "vf-metadata/autocrop"),
        (frame_id, "time-pos"),
        (params_id, "video-params"),
        (osd_id, "osd-dimensions"),
        (fps_id, "container-fps"),
        (panscan_id, "panscan"),
    ];
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut geom = GeomState::default();
    let mut paused = false;
    let _active_guard = {
        let state = app.state::<AppState>();
        *state.mpv.crop_events.locked() = Some((run, tx));
        state.mpv.crop_active.store(run, Ordering::Release);
        let guard = CropActiveGuard { active: state.mpv.crop_active.clone(), run };
        let observe_cmds: Vec<Value> = obs.iter().map(|(id, prop)| json!(["observe_property", id, prop])).collect();
        let _ = state.mpv.request_batch(&observe_cmds).await;
        // Seed current geometry & pause state once in a single batched read.
        if let Ok(vals) = state
            .mpv
            .request_batch(&[
                json!(["get_property", "video-params"]),
                json!(["get_property", "osd-dimensions"]),
                json!(["get_property", "container-fps"]),
                json!(["get_property", "panscan"]),
                json!(["get_property", "pause"]),
            ])
            .await
        {
            if let Some(Ok(v)) = vals.first() {
                geom.update_params(v);
            }
            if let Some(Ok(v)) = vals.get(1) {
                geom.update_osd(v);
            }
            if let Some(Ok(v)) = vals.get(2) {
                geom.update_fps(v);
            }
            if let Some(Ok(v)) = vals.get(3) {
                geom.update_panscan(v);
            }
            if let Some(Ok(v)) = vals.get(4) {
                paused = v.as_bool().unwrap_or(false);
            }
        }
        guard
    };
    let mut frames = Frames::new(app.state::<AppState>().mpv.tuned.locked().sampling());
    let mut reading: Option<Rect> = None;
    // Which jumps may hold playback: those mpv sought to (#424).
    let mut jumps = Jumps::default();
    let mut zoom = CropZoom::default();
    // Fit and Fill switch at once (panscan does): the zoom follows at once too.
    let mut filled: Option<bool> = None;
    let mut filter = CROPDETECT; // what mpv_tune added
    let mut opened = 0; // the last load checked for opening bars
    let mut reading_ahead = None; // the load the lookahead was started for, while its setting stays on
    let (shot_tx, mut shot_rx) = mpsc::unbounded_channel::<Shot>();
    let mut in_flight: Option<Instant> = None; // the screenshot on its way, since when
    let mut auto_deband_active = false;
    let mut last_deband_check: Option<Instant> = None;
    let mut cost = Cost::default();
    loop {
        let event = tokio::select! {
            e = tokio::time::timeout(Duration::from_millis(500), rx.recv()) => e,
            Some(shot) = shot_rx.recv() => {
                in_flight = None;
                cost.add(&shot);
                let state = app.state::<AppState>();
                let mpv = &state.mpv;
                let load = mpv.loads.load(Ordering::SeqCst);
                if let Some(score) = shot.banding {
                    last_deband_check = Some(Instant::now());
                    if shot.load == load && mpv.tuned.locked().deband.is_auto() {
                        let next_on = next_deband_state(auto_deband_active, score);
                        if next_on != auto_deband_active {
                            auto_deband_active = next_on;
                            let _ = mpv.set_prop("deband", if next_on { "yes" } else { "no" }).await;
                        }
                    }
                }
                if shot.deband_only {
                    continue;
                }
                let Some(g) = geom.geometry().filter(|g| shot.load == load && g.size == shot.size) else {
                    if frames.give_up() {
                        paused = false;
                        let _ = mpv.set_prop("pause", false).await;
                    }
                    continue;
                };
                let play_on = match shot.measured {
                    Some(m) => {
                        let mut ahead = mpv.ahead.locked();
                        frames.shot(load, (g.size, g.display), shot.still, shot.pts, m, ahead.as_mut())
                    }
                    None => shot.still.is_some() && frames.give_up(),
                };
                if shot.still.is_some() {
                    send_zoom(mpv, &frames, &mut zoom, load, g).await;
                }
                if play_on {
                    paused = false;
                    let _ = mpv.set_prop("pause", false).await;
                }
                continue;
            }
        };
        let state = app.state::<AppState>();
        let mpv = &state.mpv;
        let tune = *mpv.tuned.locked();
        if !tune.autocrop || mpv.autocrop_run.load(Ordering::SeqCst) != run {
            break;
        }
        if !tune.deband.is_auto() {
            auto_deband_active = false;
            last_deband_check = None;
        }
        // The setting changed (mpv_tune may have added or removed cropdetect): read afresh.
        if tune.sampling() != frames.sampler.sampling() {
            frames.sampler = Sampler::new(tune.sampling());
            (filter, reading) = (CROPDETECT, None);
        }
        // Lock-free connection check (eliminates 60 Hz `conn.lock()` contention).
        if !mpv.is_connected() {
            break;
        }
        let mut geom_changed = false;
        let frame = match event {
            Ok(None) => break, // a newer run took over
            Ok(Some((id, data))) if id == meta_id => {
                reading = cropdetect_reading(&data);
                continue;
            }
            Ok(Some((id, data))) if id == params_id => {
                geom.update_params(&data);
                geom_changed = true;
                None
            }
            Ok(Some((id, data))) if id == osd_id => {
                geom.update_osd(&data);
                geom_changed = true;
                None
            }
            Ok(Some((id, data))) if id == fps_id => {
                geom.update_fps(&data);
                continue;
            }
            Ok(Some((id, data))) if id == panscan_id => {
                geom.update_panscan(&data);
                geom_changed = true;
                None
            }
            Ok(Some((id, data))) if id == CROP_SHARED_PAUSE => {
                paused = data.as_bool().unwrap_or(false);
                continue;
            }
            Ok(Some((id, data))) if id == CROP_SHARED_SEEKING => {
                jumps.seeking(data.as_bool() == Some(true));
                mpv.ahead_notify.notify_one();
                continue;
            }
            Ok(Some((id, data))) if id == frame_id => data.as_f64(),
            Ok(Some(_)) => continue,
            Err(_) => None, // nothing for 500 ms: paused
        };
        let load = mpv.loads.load(Ordering::SeqCst);
        if let Some(t) = frame {
            mpv.playhead.store(t.to_bits(), Ordering::SeqCst);
        }
        let Some(g) = geom.geometry() else {
            continue; // between files: nothing to measure
        };
        // HDR and SDR need different thresholds: swap the filter when the video's changes.
        // Serialize against `apply_tune` via `tune_lock` so disabling autocrop can't be raced
        // by a stale `@autocrop` `vf add`.
        if tune.cropdetect() && g.filter != filter {
            let _tune = mpv.tune_lock.lock().await;
            if !mpv.is_connected() || mpv.autocrop_run.load(Ordering::SeqCst) != run || !mpv.tuned.locked().cropdetect()
            {
                continue;
            }
            let results =
                mpv.request_batch(&[json!(["vf", "remove", "@autocrop"]), json!(["vf", "add", g.filter])]).await;
            if results.ok().and_then(|r| r.get(1).cloned()).is_some_and(|r| r.is_ok()) {
                filter = g.filter;
                reading = None;
            }
            continue;
        }
        // The pre-roll probe's opening bars: wait for them (the load is
        // paused meanwhile), then start this load's tracker with them.
        if opened != load {
            {
                let mut slot = mpv.opening.locked();
                match *slot {
                    Some(Opening::Probing(l)) if l == load => continue,
                    Some(Opening::Ready { load: l, full, bars }) if l == load => {
                        frames.tracker.open(load, full, bars);
                        *slot = None;
                    }
                    _ => {}
                }
            }
            opened = load;
            jumps.reset();
            frames.reset();
            reading_ahead = None;
            auto_deband_active = false;
            last_deband_check = None;
        }
        // The lookahead starts with the load (from its opening bars), or
        // later when its setting turns on mid-video (from the bars shown
        // then), and stops when it turns off. Skip torrents so random remote
        // seeks never starve sequential piece buffering.
        if !tune.lookahead {
            if reading_ahead.take().is_some() {
                stop_ahead(mpv);
            }
        } else if reading_ahead != Some(load) {
            reading_ahead = Some(load);
            let bars = frames.tracker.bars(load);
            let source = mpv.source.locked().clone().filter(|s| s.load == load && !s.torrent);
            if let Some(s) = source {
                tauri::async_runtime::spawn(ahead(app.clone(), run, load, s.url, s.fields, bars));
            }
        }
        // A screenshot held playback for too long: play on without it.
        if frames.holding() && in_flight.is_none_or(|t| t.elapsed() >= SHOT_GIVE_UP) && frames.give_up() {
            paused = false;
            let _ = mpv.set_prop("pause", false).await;
        }
        if let Some(t) = frame {
            let live = reading.filter(|_| tune.cropdetect());
            let (may_hold, before) = jumps.frame(t);
            let ask = {
                let mut ahead = mpv.ahead.locked();
                let ask = frames.frame(
                    load,
                    (g.size, g.display),
                    t,
                    paused,
                    g.frame,
                    live,
                    ahead.as_mut(),
                    tune.lookahead && may_hold,
                );
                if paused || may_hold {
                    mpv.ahead_notify.notify_one();
                }
                ask
            };
            if let Some(why) = frames.tracker.changed() {
                let (v, h) = frames.tracker.bars(load);
                let on = if paused { t } else { t + g.frame };
                tracing::info!("autocrop: bars {v}/{h} px from {on:.3} s, {}", why.describe());
                super::watch(&app, format!("autocrop: bars {v}/{h} px from {on:.3} s, {}", why.describe()));
            }
            let still = match ask {
                Ask::Nothing => None,
                Ask::Still(n) => Some(n),
                Ask::Hold(n) => {
                    // Paused first, so the frame after this one waits for its crop. Not the viewer's pause (mod.rs, `held`).
                    paused = true;
                    let from = before.map_or("the start".to_owned(), |b| format!("{b:.3} s"));
                    super::watch(
                        &app,
                        format!("autocrop: held playback at {t:.3} s (from {from}) until a screenshot is read"),
                    );
                    mpv.held.store(true, Ordering::SeqCst);
                    let _ = mpv.set_prop("pause", true).await;
                    Some(n)
                }
            };
            let wanted_crop = still.is_some() || frames.sampler.wants_shot();
            let wanted_deband = !wanted_crop
                && tune.deband.is_auto()
                && !paused
                && last_deband_check.is_none_or(|t| t.elapsed() >= AUTO_DEBAND_EVERY);
            if (wanted_crop || wanted_deband)
                && (still.is_some() || in_flight.is_none_or(|t| t.elapsed() >= SHOT_GIVE_UP))
            {
                in_flight = Some(Instant::now());
                let deband_only = !wanted_crop;
                if deband_only {
                    last_deband_check = Some(Instant::now());
                }
                let (app, tx) = (app.clone(), shot_tx.clone());
                tauri::async_runtime::spawn(async move {
                    let _ = tx.send(take_shot(app, load, g, still, deband_only).await);
                });
            }
        }
        let switched = filled.is_some_and(|f| f != g.fill);
        filled = Some(g.fill);
        if switched || geom_changed {
            if switched {
                zoom.unsent();
            }
            send_zoom(mpv, &frames, &mut zoom, load, g).await;
        } else if frame.is_some() {
            send_zoom(mpv, &frames, &mut zoom, load, g).await;
        }
    }
    let state = app.state::<AppState>();
    let mut is_current_run = false;
    {
        let mut slot = state.mpv.crop_events.locked();
        if slot.as_ref().is_some_and(|(r, _)| *r == run) {
            *slot = None;
            is_current_run = true;
        }
    }
    if is_current_run {
        stop_ahead(&state.mpv);
    }
    if state.mpv.held.swap(false, Ordering::SeqCst) {
        let _ = state.mpv.set_prop("pause", false).await;
    }
    let unobserve_cmds: Vec<Value> = obs.iter().map(|(id, _)| json!(["unobserve_property", id])).collect();
    let _ = state.mpv.request_batch(&unobserve_cmds).await;
}

/// Send the zoom for the tracker's bars, if it differs from what mpv has.
async fn send_zoom(mpv: &Mpv, frames: &Frames, zoom: &mut CropZoom, load: u64, g: CropGeometry) {
    let target = zoom_for(frames.tracker.bars(load), g.size, g.display, g.window, g.fill);
    if let Some(z) = zoom.next(load, g.window, target, frames.tracker.changed().is_some()) {
        if mpv.set_prop("video-zoom", z).await.is_ok() {
            mpv.zoom_nonzero.store(z != 0.0, Ordering::Relaxed);
        } else {
            zoom.unsent();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_deband_hysteresis_requires_on_and_off_thresholds() {
        assert!(!next_deband_state(false, DEBAND_ON_SCORE - 0.1));
        assert!(next_deband_state(false, DEBAND_ON_SCORE));
        // Stays enabled in the hysteresis band between OFF and ON thresholds.
        assert!(next_deband_state(true, DEBAND_OFF_SCORE));
        assert!(next_deband_state(true, (DEBAND_OFF_SCORE + DEBAND_ON_SCORE) * 0.5));
        assert!(!next_deband_state(true, DEBAND_OFF_SCORE - 0.1));
    }

    #[cfg(mpv_apple)]
    #[test]
    fn apple_frames_cache_rotates_on_conn_gen_change_and_ignores_stale_clear() {
        let mut slot: Option<(u64, u32)> = None;
        let mut opens = 0u32;
        assert_eq!(
            cached_for_gen(&mut slot, 0, || {
                opens += 1;
                Some(opens)
            }),
            None
        );
        assert_eq!(opens, 0);

        // Generation 1 opens once and reuses cached handle.
        assert_eq!(
            cached_for_gen(&mut slot, 1, || {
                opens += 1;
                Some(opens)
            }),
            Some((1, 1))
        );
        assert_eq!(
            cached_for_gen(&mut slot, 1, || {
                opens += 1;
                Some(opens)
            }),
            Some((1, 1))
        );
        assert_eq!(opens, 1);

        // Restarting mpv bumps conn_gen to 2 -> opens a fresh reader instead of reusing stale gen 1.
        assert_eq!(
            cached_for_gen(&mut slot, 2, || {
                opens += 1;
                Some(opens)
            }),
            Some((2, 2))
        );
        assert_eq!(opens, 2);

        // Stale gen-1 read failure must not evict gen-2's live reader.
        clear_for_gen(&mut slot, 1);
        assert_eq!(slot, Some((2, 2)));

        // Gen-2 failure evicts gen-2.
        clear_for_gen(&mut slot, 2);
        assert_eq!(slot, None);
    }

    #[tokio::test]
    async fn tune_lock_serializes_cropdetect_disable_against_filter_swap() {
        use std::sync::Arc;
        let mpv = Arc::new(Mpv::default());
        mpv.conn_gen.store(1, Ordering::Release);
        mpv.autocrop_run.store(1, Ordering::SeqCst);
        mpv.tuned.locked().autocrop = true;

        // Hold `tune_lock` as `apply_tune` does while disabling autocrop.
        let tune_guard = mpv.tune_lock.lock().await;
        let mpv_swap = Arc::clone(&mpv);
        let swap_task = tokio::spawn(async move {
            let _tune = mpv_swap.tune_lock.lock().await;
            mpv_swap.is_connected()
                && mpv_swap.autocrop_run.load(Ordering::SeqCst) == 1
                && mpv_swap.tuned.locked().cropdetect()
        });
        tokio::task::yield_now().await;
        mpv.tuned.locked().autocrop = false;
        drop(tune_guard);

        assert!(!swap_task.await.unwrap(), "filter swap must see disabled cropdetect after tune_lock");
    }
}
