//! Autocrop's pre-roll probe (docs/autocrop.md §3): while the player
//! buffers, a second mpv with no picture or sound measures keyframes over
//! the film's opening, so the crop is right on the first frame. Then the
//! lookahead (§4): another such probe reads keyframes ahead of the
//! playhead, so a change of bars lands on the cut.
//!
//! mpv's JSON IPC can't carry `screenshot-raw`'s bytes, so each keyframe is
//! written as an uncompressed PNG ([`polar_player::png`]) to this app's
//! screenshot folder, read and deleted.

use serde::Serialize;
use tauri::{AppHandle, Manager};

use super::Mpv;
use crate::locks::Locked;
use crate::AppState;

/// Whether the lookahead reads ahead in the video playing now, or why it
/// can't: logged, and shown under its setting (Settings → Advanced).
/// With mpv inside the app only [`Lookahead::ThisDevice`] is ever said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(mpv_in_app, allow(dead_code))]
pub enum Lookahead {
    /// Reading keyframes ahead of the playhead.
    Reading,
    /// mpv runs inside the app here, with no second instance to read with.
    #[cfg_attr(not(mpv_in_app), allow(dead_code))]
    ThisDevice,
    /// The second mpv didn't start.
    NoReader,
    /// The source didn't open a second time (one connection per link, or the link expired).
    NotOpened,
    /// A live stream: nothing ahead to read.
    Live,
    /// The source can't be sought keyframe by keyframe (no index, or no range requests).
    NoSeeking,
    /// The source stopped answering the second reader, and kept failing when opened again.
    Stopped,
}

impl Lookahead {
    fn describe(self) -> &'static str {
        match self {
            Lookahead::Reading => "reading keyframes ahead",
            Lookahead::ThisDevice => "not on this device (no second player)",
            Lookahead::NoReader => "off: the second mpv didn't start",
            Lookahead::NotOpened => "off: the source didn't open a second time",
            Lookahead::Live => "off: a live stream, nothing ahead to read",
            Lookahead::NoSeeking => "off: the source can't be sought by keyframe",
            Lookahead::Stopped => "off: the source stopped answering the second reader",
        }
    }
}

/// Note the lookahead's state for `load`, if that's still the load playing
/// and `reader` the newest reader.
fn report(app: &AppHandle, reader: u64, load: u64, state: Option<Lookahead>) {
    use std::sync::atomic::Ordering;
    let mpv = &app.state::<AppState>().mpv;
    let mut slot = mpv.lookahead.locked();
    if mpv.loads.load(Ordering::SeqCst) != load || mpv.ahead_reader.load(Ordering::SeqCst) != reader {
        return;
    }
    if let Some(s) = state.filter(|s| slot.is_none_or(|(l, was)| l != load || was != *s)) {
        tracing::info!("autocrop lookahead: {}", s.describe());
        super::watch(app, format!("autocrop lookahead: {}", s.describe()));
    }
    *slot = state.map(|s| (load, s));
}

/// A load's opening crop, handed from `mpv_load` to the autocrop loop.

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Opening {
    /// The probe of this load is still running: hold the tracker back.
    Probing(u64),
    /// This load starts with `bars` removed from frames of size `full`.
    Ready { load: u64, full: (i64, i64), bars: (i64, i64) },
}

/// What the probe found: the frame size, its display size and the bars at
/// least 5 of 8 keyframes agree on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Found {
    pub full: (i64, i64),
    pub display: (i64, i64),
    pub bars: (i64, i64),
}

/// The opening bars of `url` (sent with header `fields`, played from
/// `start` s), or `None` when the probe can't run here or finds none clear
/// within 700 ms.
pub(super) async fn opening(url: String, fields: Vec<String>, start: f64) -> Option<Found> {
    imp::opening(url, fields, start).await
}

/// Per-reader cancellation handle signalled and dropped by [`stop_ahead`].
#[derive(Clone)]
pub(super) struct Cancel(tokio::sync::watch::Receiver<bool>);

#[cfg_attr(mpv_in_app, allow(dead_code))]
impl Cancel {
    pub(super) fn is_cancelled(&self) -> bool {
        *self.0.borrow() || self.0.has_changed().is_err()
    }

    pub(super) async fn cancelled(&mut self) {
        if self.is_cancelled() {
            return;
        }
        loop {
            match self.0.changed().await {
                Ok(()) => {
                    if *self.0.borrow() {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    }
}

#[cfg_attr(mpv_in_app, allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
enum Step<T> {
    Done(T),
    TimedOut,
    Cancelled,
}

#[cfg_attr(mpv_in_app, allow(dead_code))]
async fn timed<F: std::future::Future>(cancel: &mut Cancel, limit: std::time::Duration, fut: F) -> Step<F::Output> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => Step::Cancelled,
        res = tokio::time::timeout(limit, fut) => match res {
            Ok(v) => Step::Done(v),
            Err(_) => Step::TimedOut,
        },
    }
}

/// Read keyframes of `load` (`url` with header `fields`, opened with
/// `bars` removed) ahead of the playhead into `Mpv::ahead`, while autocrop
/// run `run` lasts on this load and [`stop_ahead`] isn't called (the
/// setting turned off, or a newer reader).
pub(super) fn ahead(
    app: AppHandle,
    run: u64,
    load: u64,
    url: String,
    fields: Vec<String>,
    bars: (i64, i64),
) -> impl std::future::Future<Output = ()> + Send + 'static {
    let (reader, cancel) = start_ahead(&app.state::<AppState>().mpv);
    async move {
        let ended = imp::ahead(&app, run, reader, load, url, fields, bars, cancel).await;
        report(&app, reader, load, ended.err());
    }
}

/// Stop the lookahead reader running, if any, and forget what it said;
/// the number the next reader takes.
pub(super) fn stop_ahead(mpv: &Mpv) -> u64 {
    let mut slot = mpv.lookahead.locked();
    *slot = None;
    let next = mpv.ahead_reader.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    if let Some(tx) = mpv.ahead_cancel.locked().take() {
        let _ = tx.send(true);
    }
    mpv.ahead_notify.notify_one();
    next
}

fn start_ahead(mpv: &Mpv) -> (u64, Cancel) {
    let mut slot = mpv.lookahead.locked();
    *slot = None;
    let next = mpv.ahead_reader.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let (tx, rx) = tokio::sync::watch::channel(false);
    if let Some(old) = mpv.ahead_cancel.locked().replace(tx) {
        let _ = old.send(true);
    }
    mpv.ahead_notify.notify_one();
    (next, Cancel(rx))
}

#[cfg(mpv_in_app)]
mod imp {
    use tauri::AppHandle;

    use super::{Cancel, Found, Lookahead};

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn ahead(
        _app: &AppHandle,
        _run: u64,
        _reader: u64,
        _load: u64,
        _url: String,
        _fields: Vec<String>,
        _bars: (i64, i64),
        _cancel: Cancel,
    ) -> Result<(), Lookahead> {
        Err(Lookahead::ThisDevice)
    }

    /// libmpv runs inside the app on macOS, iOS and Android, with no second instance to probe with yet.
    pub(super) async fn opening(_url: String, _fields: Vec<String>, _start: f64) -> Option<Found> {
        None
    }
}

#[cfg(not(mpv_in_app))]
mod imp {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use polar_player::bars::{detect, levels_for, Levels, Measured};
    use polar_player::crop::{opening_bars, opening_decided, opening_points};
    use polar_player::lookahead::{CutSearch, Schedule, PTS_SLACK};
    use polar_player::png::decode_stored;
    use serde_json::{json, Value};
    use tauri::{AppHandle, Manager};
    use tokio::sync::mpsc;

    use super::{report, timed, Cancel, Found, Lookahead, Step};
    use crate::locks::Locked;
    use crate::player::ipc::HeadlessMpv;
    use crate::AppState;

    /// Downscaled probe width: shrinks 4K uncompressed PNG disk I/O from ~25 MB to ~0.7 MB (35×)
    /// while `Measured::scaled` maps detected bars cleanly back to full video pixels.
    const PROBE_SCALE_WIDTH: u32 = 640;

    /// How long a load waits for the probe, at most; it uses what came by then.
    const BUDGET: Duration = Duration::from_millis(700);
    /// Maximum wait for starting or opening a lookahead/exact headless mpv stream.
    const OPEN_TIMEOUT: Duration = Duration::from_secs(12);
    /// Maximum wait for a single seek in a lookahead/exact headless mpv.
    const SEEK_TIMEOUT: Duration = Duration::from_secs(6);
    /// Maximum wait for a property query or screenshot capture in a lookahead/exact headless mpv.
    const SHOT_TIMEOUT: Duration = Duration::from_secs(4);

    struct AheadCtx<'a> {
        app: &'a AppHandle,
        run: u64,
        reader: u64,
        load: u64,
        url: &'a str,
        fields: &'a [String],
        is_remote: bool,
    }

    impl AheadCtx<'_> {
        fn wanted(&self) -> bool {
            wanted(self.app, self.run, self.reader, self.load)
        }
    }

    /// One keyframe's reading, with the sizes it belongs to.
    type Reading = ((i64, i64), (i64, i64), Option<Measured>);

    pub(super) async fn opening(url: String, fields: Vec<String>, start: f64) -> Option<Found> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        tokio::spawn(probe(url, fields, start, tx));
        let deadline = tokio::time::Instant::now() + BUDGET;
        let mut sizes = None;
        let mut readings = Vec::new();
        while let Ok(Some((full, display, m))) = tokio::time::timeout_at(deadline, rx.recv()).await {
            sizes = Some((full, display));
            readings.push(m);
            // Stop waiting as soon as 5/8 consensus is reached or mathematically impossible.
            if opening_decided(full, &readings) {
                break;
            }
        }
        // The probe sees the channel close and stops: its mpv is killed, its files removed.
        drop(rx);
        let (full, display) = sizes?;
        let bars = opening_bars(full, &readings);
        tracing::debug!("autocrop pre-roll: {} readings, bars {bars:?}", readings.len());
        (bars != (0, 0)).then_some(Found { full, display, bars })
    }

    struct Probe(HeadlessMpv);

    /// A probe's mpv, started with the IPC endpoint and folder named `tag`:
    /// reading only keyframes, or (`exact`) any frame, sought exactly.
    async fn start(tag: &str, exact: bool) -> Option<Probe> {
        let mut args = vec![
            if exact { "--hr-seek=yes" } else { "--hr-seek=no" },
            "--screenshot-format=png",
            "--screenshot-png-compression=0",
            "--screenshot-png-filter=0",
        ];
        if !exact {
            args.push("--vd-lavc-skipframe=nonkey");
        }
        let scale_vf = format!("--vf=scale={PROBE_SCALE_WIDTH}:-2");
        let mut scaled = args.clone();
        scaled.push(scale_vf.as_str());
        HeadlessMpv::start(tag, &scaled, Some(&args)).await.map(Probe)
    }

    /// The video's frame size, display size and black levels, once `url` is open.
    struct Video {
        full: (i64, i64),
        display: (i64, i64),
        levels: Levels,
        duration: Option<f64>,
        /// How long a frame lasts, in seconds (1/24 when mpv doesn't say).
        frame: f64,
    }

    impl Probe {
        async fn prop_f64(&mut self, name: &str) -> Option<f64> {
            self.0.command(json!(["get_property", name])).await.and_then(|v| v.as_f64())
        }

        /// Open `url` (sent with header `fields`), paused on its first frame.
        async fn open(&mut self, url: &str, fields: &[String]) -> Option<Video> {
            if !self.0.load_url(url, fields).await {
                return None;
            }
            let duration = self.prop_f64("duration").await;
            let params = self.0.command(json!(["get_property", "video-params"])).await?;
            let int = |k: &str| params.get(k).and_then(Value::as_i64).filter(|n| *n > 0);
            let (full, display) = ((int("w")?, int("h")?), (int("dw")?, int("dh")?));
            let levels = levels_for(params.get("gamma").and_then(Value::as_str));
            let frame =
                1.0 / self.prop_f64("container-fps").await.filter(|f| (1.0..=300.0).contains(f)).unwrap_or(24.0);
            Some(Video { full, display, levels, duration, frame })
        }

        async fn seek(&mut self, to: f64, how: &str) -> Result<bool, ()> {
            self.0.seek(to, how).await
        }

        /// Our detector's reading of the frame shown now, scaled to the
        /// video's pixels: `Some(None)` for a black frame, `None` if no
        /// screenshot came.
        async fn reading(&mut self, video: &Video) -> Option<Option<Measured>> {
            let bytes = self.0.screenshot("png").await?;
            let (levels, full) = (video.levels, video.full);
            tokio::task::spawn_blocking(move || {
                let img = decode_stored(&bytes)?;
                let shot = (img.w as i64, img.h as i64);
                Some(detect(&img.frame(), levels).map(|m| m.scaled(shot, full)))
            })
            .await
            .ok()?
        }

        /// Seek exactly to `at` (an `exact` probe) and read the frame it
        /// lands on: its pts and our detector's reading.
        async fn frame_at(&mut self, video: &Video, at: f64) -> Option<(f64, Option<Measured>)> {
            if self.seek(at, "absolute+exact").await != Ok(true) {
                return None;
            }
            Some((self.prop_f64("time-pos").await?, self.reading(video).await?))
        }
    }

    /// What the exact probe reads for the lookahead: a frame the engine
    /// wants read before it's shown, or the cut between two keyframes.
    enum Job {
        Frame(f64),
        Search(CutSearch),
    }

    /// The lookahead's exact probe, opened when there's first something
    /// for it to read; `None` once it couldn't be (then nothing is read
    /// exactly, and changes between keyframes are left to the live readings).
    struct Exact {
        probe: Option<Option<(Probe, Video)>>,
    }

    enum RunOutcome {
        Continue,
        TimedOut,
        Cancelled,
    }

    async fn run_search(
        p: &mut Probe,
        video: &Video,
        ctx: &AheadCtx<'_>,
        cancel: &mut Cancel,
        mut search: CutSearch,
    ) -> RunOutcome {
        let mpv = &ctx.app.state::<AppState>().mpv;
        let frame = video.frame;
        if search.to < f64::from_bits(mpv.playhead.load(Ordering::SeqCst)) {
            return RunOutcome::Continue; // shown already
        }
        while let Some(at) = search.next(frame) {
            if cancel.is_cancelled() || !ctx.wanted() {
                return RunOutcome::Cancelled;
            }
            if ctx.is_remote && mpv.is_buffering() {
                if let Some(s) = mpv.ahead.locked().as_mut() {
                    s.push_search(ctx.load, search);
                }
                return RunOutcome::Continue;
            }
            if search.to < f64::from_bits(mpv.playhead.load(Ordering::SeqCst)) {
                return RunOutcome::Continue; // shown already
            }
            let (pts, measured) = match timed(cancel, SEEK_TIMEOUT + SHOT_TIMEOUT, p.frame_at(video, at)).await {
                Step::Done(Some(v)) => v,
                Step::Done(None) => return RunOutcome::Continue,
                Step::TimedOut => return RunOutcome::TimedOut,
                Step::Cancelled => return RunOutcome::Cancelled,
            };
            let mut slot = mpv.ahead.locked();
            let Some(s) = slot.as_mut() else { return RunOutcome::Cancelled };
            if let Some(rest) = search.read(at, pts, s.frame_bars(measured)) {
                s.push_search(ctx.load, rest);
            }
        }
        if let Some(s) = mpv.ahead.locked().as_mut() {
            s.searched(ctx.load, &search, frame);
        }
        RunOutcome::Continue
    }

    impl Exact {
        /// Do `job` for `ctx`, reading frames of `ctx.url`; the result goes to the schedule.
        /// Returns `false` when cancelled so the caller exits and drops both headless probes at once.
        async fn run(&mut self, ctx: &AheadCtx<'_>, cancel: &mut Cancel, job: Job) -> bool {
            let mpv = &ctx.app.state::<AppState>().mpv;
            if cancel.is_cancelled() || !ctx.wanted() {
                return false;
            }
            if ctx.is_remote && mpv.is_buffering() {
                if let Job::Search(search) = job {
                    if let Some(s) = mpv.ahead.locked().as_mut() {
                        s.push_search(ctx.load, search);
                    }
                }
                return true;
            }
            if self.probe.is_none() {
                let mut opened = None;
                let started = match timed(cancel, OPEN_TIMEOUT, self::start("exact", true)).await {
                    Step::Done(p) => p,
                    Step::TimedOut => None,
                    Step::Cancelled => return false,
                };
                if let Some(mut p) = started {
                    match timed(cancel, OPEN_TIMEOUT, p.open(ctx.url, ctx.fields)).await {
                        Step::Done(Some(video)) => opened = Some((p, video)),
                        Step::Done(None) | Step::TimedOut => {}
                        Step::Cancelled => return false,
                    }
                }
                if opened.is_none() {
                    tracing::info!("autocrop lookahead: frames between keyframes can't be read exactly here");
                }
                self.probe = Some(opened);
            }
            let outcome = match self.probe.as_mut() {
                Some(Some((p, video))) => match job {
                    Job::Frame(at) => match timed(cancel, SEEK_TIMEOUT + SHOT_TIMEOUT, p.frame_at(video, at)).await {
                        Step::Done(Some((pts, measured))) => {
                            if let Some(s) = mpv.ahead.locked().as_mut() {
                                s.frame(ctx.load, pts, measured);
                            }
                            RunOutcome::Continue
                        }
                        Step::Done(None) => RunOutcome::Continue,
                        Step::TimedOut => RunOutcome::TimedOut,
                        Step::Cancelled => RunOutcome::Cancelled,
                    },
                    Job::Search(search) => run_search(p, video, ctx, cancel, search).await,
                },
                _ => RunOutcome::Continue,
            };
            match outcome {
                RunOutcome::Continue => true,
                RunOutcome::TimedOut => {
                    // Timeout leaves `HeadlessMpv` IPC desynced: drop it immediately.
                    self.probe = Some(None);
                    true
                }
                RunOutcome::Cancelled => false,
            }
        }
    }

    /// Open `url` in a probe and send a reading of each keyframe at
    /// [`opening_points`], until done or `tx`'s receiver is gone.
    async fn probe(url: String, fields: Vec<String>, start: f64, tx: mpsc::UnboundedSender<Reading>) -> Option<()> {
        let mut p = tokio::select! {
            biased;
            () = tx.closed() => return None,
            res = tokio::time::timeout(BUDGET, self::start("probe", false)) => res.ok()??,
        };
        tokio::select! {
            biased;
            () = tx.closed() => None,
            done = measure(&mut p, url, fields, start, &tx) => done,
        }
    }

    async fn measure(
        p: &mut Probe,
        url: String,
        fields: Vec<String>,
        start: f64,
        tx: &mpsc::UnboundedSender<Reading>,
    ) -> Option<()> {
        let video = p.open(&url, &fields).await?;
        for t in opening_points(video.duration, start) {
            if !p.seek(t, "absolute+keyframes").await.ok()? {
                continue;
            }
            let Some(measured) = p.reading(&video).await else { continue };
            tx.send((video.full, video.display, measured)).ok()?;
        }
        Some(())
    }

    /// The lookahead's first step forward from a keyframe, in seconds:
    /// small, so it doesn't jump past the next keyframe, and doubled up to
    /// [`MAX_STEP`] while mpv lands on the same one again.
    const STEP: f64 = 0.1;
    const MAX_STEP: f64 = 12.8;

    /// Whether lookahead `reader` of autocrop run `run` and `load` should go on.
    fn wanted(app: &AppHandle, run: u64, reader: u64, load: u64) -> bool {
        let mpv = &app.state::<AppState>().mpv;
        let tune = *mpv.tuned.locked();
        tune.autocrop
            && mpv.loads.load(Ordering::SeqCst) == load
            && mpv.ahead_reader.load(Ordering::SeqCst) == reader
            && mpv.crop_events.locked().as_ref().is_some_and(|(r, _)| *r == run)
    }

    /// `Ok` once no longer wanted (the next load, autocrop or the setting
    /// off), else why it stopped.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn ahead(
        app: &AppHandle,
        run: u64,
        reader: u64,
        load: u64,
        url: String,
        fields: Vec<String>,
        bars: (i64, i64),
        cancel: Cancel,
    ) -> Result<(), Lookahead> {
        let ctx = AheadCtx {
            app,
            run,
            reader,
            load,
            url: &url,
            fields: &fields,
            is_remote: polar_player::allow::is_web_url(&url),
        };
        let ended = read_ahead(&ctx, bars, cancel).await;
        let mpv = &app.state::<AppState>().mpv;
        let mut slot = mpv.ahead.locked();
        if mpv.loads.load(Ordering::SeqCst) == load && mpv.ahead_reader.load(Ordering::SeqCst) == reader {
            *slot = None;
        }
        ended
    }

    /// Times the lookahead opens the source again after it stopped
    /// answering (a dropped connection, a source slow to deliver what's
    /// ahead), and seeks refused in a row before it gives up.
    const REOPENS: u32 = 3;
    const REFUSALS: u32 = 5;

    async fn reopen_probe(
        ctx: &AheadCtx<'_>,
        cancel: &mut Cancel,
        p: &mut Probe,
        desynced: bool,
    ) -> Result<bool, Lookahead> {
        if !desynced {
            match timed(cancel, OPEN_TIMEOUT, p.open(ctx.url, ctx.fields)).await {
                Step::Done(Some(_)) => return Ok(true),
                Step::Done(None) | Step::TimedOut => {}
                Step::Cancelled => return Ok(false),
            }
        }
        // Replace a broken or timed-out headless mpv with a fresh process.
        *p = match timed(cancel, OPEN_TIMEOUT, self::start("ahead", false)).await {
            Step::Done(Some(fresh)) => fresh,
            Step::Done(None) | Step::TimedOut => return Err(Lookahead::NoReader),
            Step::Cancelled => return Ok(false),
        };
        match timed(cancel, OPEN_TIMEOUT, p.open(ctx.url, ctx.fields)).await {
            Step::Done(Some(_)) => Ok(true),
            Step::Done(None) | Step::TimedOut => Err(Lookahead::Stopped),
            Step::Cancelled => Ok(false),
        }
    }

    /// The probe follows the playhead: from the keyframe at or before it,
    /// keyframe by keyframe up to [`AHEAD_SECS`](polar_player::lookahead::AHEAD_SECS)
    /// ahead, and from the new place after a seek (back, or past what it
    /// read). Live streams (no duration) have nothing ahead to read.
    async fn read_ahead(ctx: &AheadCtx<'_>, bars: (i64, i64), mut cancel: Cancel) -> Result<(), Lookahead> {
        let mpv = &ctx.app.state::<AppState>().mpv;
        while ctx.is_remote && mpv.is_buffering() {
            if cancel.is_cancelled() || !ctx.wanted() {
                return Ok(());
            }
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Ok(()),
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                _ = mpv.ahead_notify.notified() => {}
            }
        }
        let mut p = match timed(&mut cancel, OPEN_TIMEOUT, self::start("ahead", false)).await {
            Step::Done(Some(p)) => p,
            Step::Done(None) | Step::TimedOut => return Err(Lookahead::NoReader),
            Step::Cancelled => return Ok(()),
        };
        let video = match timed(&mut cancel, OPEN_TIMEOUT, p.open(ctx.url, ctx.fields)).await {
            Step::Done(Some(v)) => v,
            Step::Done(None) | Step::TimedOut => return Err(Lookahead::NotOpened),
            Step::Cancelled => return Ok(()),
        };
        let duration = video.duration.ok_or(Lookahead::Live)?;
        // Opening took a while: it may have been stopped meanwhile.
        if cancel.is_cancelled() || !ctx.wanted() {
            return Ok(());
        }
        *mpv.ahead.locked() = Some(Schedule::new(ctx.load, video.full, bars));
        report(ctx.app, ctx.reader, ctx.load, Some(Lookahead::Reading));
        let mut last_head = f64::NAN;
        let mut step = STEP;
        let mut led = false;
        let (mut reopens, mut refused) = (0, 0);
        // Read to the file's end: nothing more until a seek.
        let mut at_end = false;
        let mut exact = Exact { probe: None };
        while !cancel.is_cancelled() && ctx.wanted() {
            // Pause remote lookahead & exact seeks while main playback is buffering for cache.
            if ctx.is_remote && mpv.is_buffering() {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => return Ok(()),
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                    _ = mpv.ahead_notify.notified() => {}
                }
                continue;
            }
            // Frames a step would show first (the viewer waits on them), then cuts between keyframes.
            let job = mpv.ahead.locked().as_mut().and_then(|s| {
                s.take_wanted(ctx.load).map(Job::Frame).or_else(|| s.take_search(ctx.load).map(Job::Search))
            });
            if let Some(job) = job {
                if !exact.run(ctx, &mut cancel, job).await {
                    return Ok(());
                }
                continue;
            }
            let head = f64::from_bits(mpv.playhead.load(Ordering::SeqCst));
            if !head.is_finite() {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => return Ok(()),
                    _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                    _ = mpv.ahead_notify.notified() => {}
                }
                continue;
            }
            let Some((read, more)) = mpv.ahead.locked().as_ref().map(|s| (s.read_to(), s.wants_more(head))) else {
                return Ok(());
            };
            // A seek moves the playhead back, or on by more than playing
            // would; and once the reading led, the playhead passing it means
            // the same (or reading too slowly): start again from there.
            let jumped = head < last_head - 1.0 || head > last_head + 10.0;
            let seeked = jumped || (led && read.is_some_and(|r| head > r + 1.0));
            last_head = head;
            let fresh = read.is_none() || seeked;
            if fresh {
                (led, at_end) = (false, false);
            }
            let mut desynced = false;
            let sought = if fresh {
                if seeked {
                    mpv.ahead.locked().as_mut().ok_or(Lookahead::Stopped)?.restart();
                }
                match timed(&mut cancel, SEEK_TIMEOUT, p.seek(head, "absolute+keyframes")).await {
                    Step::Done(r) => r,
                    Step::TimedOut => {
                        desynced = true;
                        Err(())
                    }
                    Step::Cancelled => return Ok(()),
                }
            } else if more && !at_end {
                match timed(&mut cancel, SEEK_TIMEOUT, p.seek(step, "relative+keyframes")).await {
                    Step::Done(r) => r,
                    Step::TimedOut => {
                        desynced = true;
                        Err(())
                    }
                    Step::Cancelled => return Ok(()),
                }
            } else {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => return Ok(()),
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                    _ = mpv.ahead_notify.notified() => {}
                }
                continue;
            };
            let landed = match sought {
                Ok(landed) => landed,
                Err(()) => {
                    // Past the last keyframe the file ends: open it again and wait there.
                    let end = !desynced && !fresh && read.is_some_and(|r| r + 2.0 * MAX_STEP >= duration);
                    if !end {
                        reopens += 1;
                        if reopens > REOPENS {
                            return Err(Lookahead::Stopped);
                        }
                        tracing::info!("autocrop lookahead: the source stopped answering, opening it again ({reopens} of {REOPENS})");
                        tokio::select! {
                            biased;
                            () = cancel.cancelled() => return Ok(()),
                            _ = tokio::time::sleep(Duration::from_secs(2 * u64::from(reopens))) => {}
                            _ = mpv.ahead_notify.notified() => {}
                        }
                        if cancel.is_cancelled() || !ctx.wanted() {
                            return Ok(());
                        }
                    }
                    if !reopen_probe(ctx, &mut cancel, &mut p, desynced).await? {
                        return Ok(());
                    }
                    at_end = end;
                    if !end {
                        led = false;
                        step = STEP;
                        mpv.ahead.locked().as_mut().ok_or(Lookahead::Stopped)?.restart();
                    }
                    continue;
                }
            };
            if !landed {
                refused += 1;
                if refused >= REFUSALS {
                    return Err(Lookahead::NoSeeking);
                }
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => return Ok(()),
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                    _ = mpv.ahead_notify.notified() => {}
                }
                continue;
            }
            refused = 0;
            let pts = match timed(&mut cancel, SHOT_TIMEOUT, p.prop_f64("time-pos")).await {
                Step::Done(Some(pts)) => pts,
                Step::Done(None) => continue,
                Step::TimedOut => {
                    reopens += 1;
                    if reopens > REOPENS {
                        return Err(Lookahead::Stopped);
                    }
                    if !reopen_probe(ctx, &mut cancel, &mut p, true).await? {
                        return Ok(());
                    }
                    at_end = false;
                    led = false;
                    step = STEP;
                    mpv.ahead.locked().as_mut().ok_or(Lookahead::Stopped)?.restart();
                    continue;
                }
                Step::Cancelled => return Ok(()),
            };
            if !fresh && read.is_some_and(|r| pts <= r + PTS_SLACK) {
                // The same keyframe again: step further, or wait at the end of the index.
                if step >= MAX_STEP {
                    tokio::select! {
                        biased;
                        () = cancel.cancelled() => return Ok(()),
                        _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                        _ = mpv.ahead_notify.notified() => {}
                    }
                }
                step = (step * 2.0).min(MAX_STEP);
                continue;
            }
            step = STEP;
            led |= pts >= head;
            let measured = match timed(&mut cancel, SHOT_TIMEOUT, p.reading(&video)).await {
                Step::Done(Some(m)) => m,
                Step::Done(None) => continue,
                Step::TimedOut => {
                    reopens += 1;
                    if reopens > REOPENS {
                        return Err(Lookahead::Stopped);
                    }
                    if !reopen_probe(ctx, &mut cancel, &mut p, true).await? {
                        return Ok(());
                    }
                    at_end = false;
                    led = false;
                    step = STEP;
                    mpv.ahead.locked().as_mut().ok_or(Lookahead::Stopped)?.restart();
                    continue;
                }
                Step::Cancelled => return Ok(()),
            };
            let mut slot = mpv.ahead.locked();
            let Some(s) = slot.as_mut() else { return Ok(()) };
            s.keyframe(ctx.load, pts, measured);
            if fresh && pts < head {
                // Shown before the playhead got here: what it changed is the live tracker's.
                s.take(ctx.load, head);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stop_ahead_cancels_active_reader_immediately() {
        let mpv = Mpv::default();
        let (r1, mut c1) = start_ahead(&mpv);
        assert_eq!(r1, 1);
        assert!(!c1.is_cancelled());

        // Starting a newer reader cancels the previous one immediately.
        let (r2, mut c2) = start_ahead(&mpv);
        assert_eq!(r2, 2);
        assert!(c1.is_cancelled());
        tokio::time::timeout(std::time::Duration::from_millis(50), c1.cancelled())
            .await
            .expect("first reader cancels immediately");
        assert!(!c2.is_cancelled());

        // Explicit `stop_ahead` cancels the active reader immediately.
        let r3 = stop_ahead(&mpv);
        assert_eq!(r3, 3);
        assert!(c2.is_cancelled());
        tokio::time::timeout(std::time::Duration::from_millis(50), c2.cancelled())
            .await
            .expect("second reader cancels immediately");
    }

    #[tokio::test]
    async fn timed_cancels_immediately_and_times_out_stalled_future() {
        let mpv = Mpv::default();
        let (_, mut cancel) = start_ahead(&mpv);

        // Stalled future times out promptly.
        let step = timed(&mut cancel, std::time::Duration::from_millis(20), std::future::pending::<()>()).await;
        assert_eq!(step, Step::TimedOut);

        // Dropping cancel sender via `stop_ahead` aborts a long future immediately.
        let cancel_task = tokio::spawn(async move {
            timed(&mut cancel, std::time::Duration::from_secs(60), std::future::pending::<()>()).await
        });
        tokio::task::yield_now().await;
        stop_ahead(&mpv);
        let res = tokio::time::timeout(std::time::Duration::from_millis(100), cancel_task)
            .await
            .expect("timed future must abort promptly on stop_ahead")
            .unwrap();
        assert_eq!(res, Step::Cancelled);
    }
}
