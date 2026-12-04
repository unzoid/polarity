//! Embedded mpv playback engine.
//!
//! WebView2's `<video>` can't decode much of what add-ons link to: HEVC in MKV,
//! AC3/E-AC3/DTS/TrueHD audio (files play silently), PGS/ASS subtitles. mpv
//! plays all of it, so when it's available it becomes the player and the
//! React UI simply draws on top:
//!
//!   * mpv renders into the app window itself, underneath a transparent
//!     webview — the page turns transparent while playing. On Windows mpv is
//!     its own process drawing into our HWND (`--wid`). On macOS a window
//!     handle can't be shared with another process, so libmpv runs inside the
//!     app and draws into a layer under the webview (`macos/mpv_view.m`).
//!     On iOS libmpv runs inside the app the same way, behind the web view
//!     (`ios/mpv_view.m`, [`apple`] for both). On Android libmpv also runs
//!     inside the app, drawing into a surface behind the webview ([`android`]).
//!   * We drive it over its JSON IPC (a named pipe on Windows, a Unix socket
//!     elsewhere): commands go in with a
//!     `request_id`, replies and property changes come back as lines.
//!   * Observed properties are forwarded to the UI as `mpv://property`
//!     events (high-frequency ones throttled), lifecycle events as `mpv://event`.
//!
//! The process is started on first playback and kept alive (idle, black,
//! hidden under opaque pages) so the next title starts instantly; it's shut
//! down after a few idle minutes (to give its memory back) and when the app exits.
//!
//! Here: [`Mpv`], the engines and the IPC reader. [`commands`] holds the
//! `mpv_*` commands, [`autocrop`] the black-bar zoom, [`preroll`] its probe of
//! the opening, [`ipc`] the transport, [`background`] the system's Now Playing
//! controls and playing on in the background on phones (#461).

#[cfg(target_os = "android")]
mod android;
#[cfg(mpv_apple)]
mod apple;
#[cfg(target_os = "android")]
pub use android::preload;
mod autocrop;
pub mod background;
mod commands;
mod ipc;
mod preroll;
mod thumbs;

pub use commands::*;

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Child;
#[cfg(desktop)]
use std::process::{Command, Stdio};
#[cfg(desktop)]
use std::sync::atomic::AtomicU8;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, WriteHalf};
use tokio::sync::{mpsc, oneshot, Mutex, Notify};

use autocrop::{CROP_OBSERVE_BASE, CROP_SHARED_PAUSE, CROP_SHARED_SEEKING};
use ipc::Stream as IpcStream;

use polar_player::lookahead::Schedule;
use polar_player::tune::Tune;

use crate::locks::Locked;
use crate::AppState;

/// Properties observed for the UI (`mpvMedia.ts`). Unused properties (`volume`, `mute`, and
/// desktop `speed`) are intentionally omitted so slider drags never round-trip dead IPC events.
const OBSERVED: &[&str] = &[
    "pause",
    "time-pos",
    "duration",
    "paused-for-cache",
    "seeking",
    "eof-reached",
    "demuxer-cache-time",
    // For the loading screen's step log.
    "cache-buffering-state",
    "file-format",
    "track-list",
    "chapter-list",
    "aid",
    "sid",
    #[cfg(any(target_os = "ios", target_os = "android"))]
    "speed",
];
/// Frames mpv dropped or showed late, for the watch log (#424) only.
const WATCHED: &[&str] = &["frame-drop-count", "decoder-frame-drop-count", "vo-delayed-frame-count"];
/// Properties that change every frame; the UI interpolates between updates.
const THROTTLED: &[(&str, u64)] = &[
    ("time-pos", 250),
    ("demuxer-cache-time", 1000),
    ("cache-buffering-state", 250),
    ("duration", 1000),
    ("frame-drop-count", 1000),
    ("decoder-frame-drop-count", 1000),
    ("vo-delayed-frame-count", 1000),
];
/// Fields of mpv's `track-list` entries consumed by `MpvTrack` in `mpvMedia.ts`.
const TRACK_LIST_FIELDS: &[&str] = &[
    "id",
    "type",
    "title",
    "lang",
    "codec",
    "external",
    "external-filename",
    "selected",
    "main-selection",
    "demux-channel-count",
    "forced",
    "hearing-impaired",
    "visual-impaired",
    "codec-profile",
    "dolby-vision-profile",
];
pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// Timeout for slow network-backed mpv commands (e.g. remote `sub-add`).
pub(super) const SLOW_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// How long an idle mpv is kept around after playback stops. Re-using it saves
/// ~150 ms of startup; past this it's not worth the GPU/RAM it holds.
const IDLE_SHUTDOWN: Duration = Duration::from_secs(5 * 60);

/// Cached `MODERN_ARGS` compatibility for the desktop `mpv` binary (0 = unknown, 1 = yes, 2 = no).
#[cfg(desktop)]
static MODERN_SUPPORT: AtomicU8 = AtomicU8::new(0);

#[cfg(desktop)]
pub(super) fn try_modern_args() -> bool {
    MODERN_SUPPORT.load(Ordering::Relaxed) != 2
}

#[cfg(desktop)]
pub(super) fn note_modern_args(supported: bool) {
    MODERN_SUPPORT.store(if supported { 1 } else { 2 }, Ordering::Relaxed);
}

/// Options only newer mpv builds know. An unknown option is fatal at startup,
/// so if a user's older mpv (found on PATH) exits immediately, we retry without them.
const MODERN_ARGS: &[&str] = &[
    // mpv's built-in Lua scripts each run their own VM + thread (~6 MiB,
    // 5 threads together). Our UI replaces all of them.
    "--load-stats-overlay=no",
    "--load-console=no",
    "--load-select=no",
    "--load-commands=no",
    "--load-positioning=no",
    "--load-auto-profiles=no",
];

type Pending = Arc<StdMutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// The mpv process, shared so it can be killed while the connection is busy (see [`Mpv::kill`]).
type Process = Arc<StdMutex<Child>>;

static SCRATCH: OnceLock<PathBuf> = OnceLock::new();

/// Use `dir` for mpv's control socket and snapshots instead of the system's temporary folder,
/// which apps can't write to on Android.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_scratch_dir(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = SCRATCH.set(dir);
}

/// Where mpv's control socket and snapshots go.
fn scratch_dir() -> PathBuf {
    SCRATCH.get().cloned().unwrap_or_else(std::env::temp_dir)
}

/// This app's own folder for mpv's screenshots and snapshots: one per running app, so two
/// copies (or another user's, in a shared `/tmp`) never write over each other's files.
pub(super) fn shots_dir() -> PathBuf {
    scratch_dir().join(format!("polar-mpv-{}", std::process::id()))
}

/// What runs mpv: its own process, or (macOS, iOS, Android) libmpv inside the app.
enum Engine {
    #[cfg_attr(mpv_in_app, allow(dead_code))]
    Process(Process),
    #[cfg(mpv_apple)]
    InApp(apple::Player),
    #[cfg(target_os = "android")]
    InApp(android::Player),
}

impl Engine {
    fn alive(&mut self) -> bool {
        match self {
            Engine::Process(child) => matches!(child.locked().try_wait(), Ok(None)),
            #[cfg(mpv_in_app)]
            Engine::InApp(_) => true,
        }
    }

    fn kill(self) {
        match self {
            Engine::Process(child) => kill_process(&child),
            #[cfg(mpv_in_app)]
            Engine::InApp(player) => drop(player),
        }
    }
}

struct Conn {
    /// Started with the user's own mpv folder ([`user_config_dir`]).
    user_config: bool,
    engine: Engine,
    writer: WriteHalf<IpcStream>,
    pending: Pending,
    /// Set before an intentional kill so the reader doesn't report a crash.
    quiet: Arc<AtomicBool>,
    /// Set by the reader when the IPC connection ends.
    closed: Arc<AtomicBool>,
}

/// An autocrop run's number and the channel its observed properties go to.
type CropSink = (u64, mpsc::UnboundedSender<(u64, Value)>);

/// Active playback source details shared with autocrop's lookahead and the
/// keyless native thumbnail worker.
#[derive(Debug, Clone)]
pub(super) struct SourceInfo {
    pub load: u64,
    pub url: String,
    pub fields: Vec<String>,
    #[cfg_attr(not(desktop), allow(dead_code))]
    pub torrent: bool,
}

#[derive(Default)]
pub struct Mpv {
    conn: Mutex<Option<Conn>>,
    /// Lock-free view of whether `conn` is live, so hot paths (autocrop, `mpv_tune`, `mpv_stop`)
    /// never contend on `conn` just to check `is_none()`.
    pub(super) connected: Arc<AtomicBool>,
    next_id: AtomicU64,
    /// Bumped on every load/stop; an idle-shutdown timer only fires if it's unchanged.
    idle_gen: AtomicU64,
    /// What mpv is currently tuned to, so `mpv_tune` only sends changes:
    /// re-setting `hwdec` to the same value can still reinitialise decoding.
    pub(super) tuned: StdMutex<Tune>,
    /// The latest `Tune` requested by the UI (even before mpv started), so cold start launches
    /// with the right `hwdec`/cache/filters and never reinitialises decoding mid-stream.
    pub(super) desired_tune: StdMutex<Option<Tune>>,
    /// The exact `hwdec` value currently configured in the running mpv instance.
    pub(super) hwdec_active: StdMutex<&'static str>,
    /// Serialises concurrent `mpv_tune` calls so overlapping `loadedmetadata`/`tracks` events
    /// never apply duplicate `vf add` or `hwdec` changes.
    pub(super) tune_lock: Mutex<()>,
    /// Whether `video-zoom` may currently be non-zero (avoids redundant `set_property video-zoom 0` on load).
    pub(super) zoom_nonzero: AtomicBool,
    /// Bumped on every `mpv_load`, so autocrop measures each load afresh
    /// (the same URL played again included).
    loads: AtomicU64,
    /// Which player asked for a load last and whose file mpv has, so a player
    /// that was left can't load over or stop its successor (`polar_player::turns`).
    turns: polar_player::turns::Turns,
    /// Bumped each time an autocrop loop starts; an older loop sees it and
    /// stops, so switching autocrop off and on quickly can't leave two running.
    autocrop_run: AtomicU64,
    /// Shared with `read_loop`: non-zero holds the active autocrop run id so `read_loop` forwards
    /// `time-pos`/`pause`/`seeking` to `crop_events` before UI throttling, and an exiting older
    /// run never clears a newer run's active flag.
    pub(super) crop_active: Arc<AtomicU64>,
    /// Where the reader sends autocrop's observed properties: the running
    /// task's number and channel ([`CROP_OBSERVE_BASE`]).
    crop_events: StdMutex<Option<CropSink>>,
    /// The current load's opening crop from the pre-roll probe, for the
    /// autocrop loop to start its tracker with.
    opening: StdMutex<Option<preroll::Opening>>,
    /// The current load's link and header fields, for lookahead and native scrub thumbnails.
    source: StdMutex<Option<SourceInfo>>,
    /// Keyless native scrub thumbnail engine (fallback when Seekr has no sprite track).
    thumbs: thumbs::ThumbEngine,
    /// The lookahead's bar changes ahead of the playhead (docs/autocrop.md §4).
    ahead: StdMutex<Option<Schedule>>,
    /// Wakes `preroll::read_ahead` immediately on seeks or wanted frames instead of waiting for sleep.
    pub(super) ahead_notify: Notify,
    /// Whether the lookahead reads ahead in this load, or why not, by load.
    lookahead: StdMutex<Option<(u64, preroll::Lookahead)>>,
    /// Bumped each time a lookahead reader starts; an older reader sees it
    /// and stops, leaving the newer one's schedule and state alone.
    ahead_reader: AtomicU64,
    /// The `time-pos` of the frame shown last, as `f64` bits (NaN: none
    /// yet this load), from the autocrop loop for the lookahead.
    playhead: AtomicU64,
    /// The running mpv process, also held by its `Conn`; see [`Mpv::kill`].
    process: StdMutex<Option<Process>>,
    /// Autocrop paused playback until a screenshot is read (#424): the
    /// reader marks `pause` changes as held until mpv plays on, so the
    /// player doesn't take them for the viewer's pause.
    held: AtomicBool,
    /// The viewer's last saved screenshot, for "Show in folder" ([`mpv_screenshot_reveal`]).
    last_shot: StdMutex<Option<PathBuf>>,
    /// Serialises JPEG screenshots ([`mpv_screenshot`]) and overlay snapshots ([`mpv_snapshot`]) so
    /// raising `screenshot-jpeg-quality` to 95 and putting 70 back never interleaves with a snapshot.
    shot_lock: Mutex<()>,
}

/// Whether this build keeps a watch log (#424): a dev build, or one made with `bun tauri dev`.
const WATCH_LOG: bool = crate::dev_channel::DEV || cfg!(debug_assertions);

/// A line for the watch log; other builds send nothing.
pub(super) fn watch(app: &AppHandle, text: impl Into<String>) {
    if WATCH_LOG {
        let _ = app.emit("mpv://watch", json!({ "text": text.into() }));
    }
}

fn kill_process(child: &Process) {
    let mut child = child.locked();
    let _ = child.kill();
    let _ = child.wait();
}

/// The mpv executable's file name here.
const MPV_EXE: &str = if cfg!(windows) { "mpv.exe" } else { "mpv" };

/// mpv: next to our binary (bundled), on PATH, or a standard install.
/// Cached once found (verified still on disk) so repeated availability checks don't re-stat every PATH entry.
#[cfg_attr(mpv_in_app, allow(dead_code))]
pub fn mpv_binary() -> Option<PathBuf> {
    static CACHED: StdMutex<Option<PathBuf>> = StdMutex::new(None);
    if let Some(found) = CACHED.locked().clone() {
        if found.is_file() {
            return Some(found);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(MPV_EXE));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|p| p.join(MPV_EXE)));
    }
    #[cfg(windows)]
    {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
                candidates.push(base.join("MPV Player").join("mpv.exe"));
                candidates.push(base.join("mpv").join("mpv.exe"));
                candidates.push(base.join("Programs").join("mpv").join("mpv.exe"));
            }
        }
        if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            candidates.push(home.join("scoop").join("apps").join("mpv").join("current").join("mpv.exe"));
        }
    }
    // Apps launched from Finder don't get the shell's PATH, so Homebrew's
    // and MacPorts' bins (and mpv.app) are looked up by name.
    #[cfg(target_os = "macos")]
    {
        candidates.push("/opt/homebrew/bin/mpv".into());
        candidates.push("/usr/local/bin/mpv".into());
        candidates.push("/opt/local/bin/mpv".into());
        candidates.push("/Applications/mpv.app/Contents/MacOS/mpv".into());
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            candidates.push(home.join("Applications/mpv.app/Contents/MacOS/mpv"));
        }
    }
    let found = candidates.into_iter().find(|p| p.is_file());
    if let Some(path) = &found {
        *CACHED.locked() = Some(path.clone());
    }
    found
}

/// The fonts bundled for subtitles (tauri.conf.json `bundle.resources`):
/// in the app's resources, or next to the binary in a dev build.
fn bundled_fonts(app: &AppHandle) -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from));
    [app.path().resource_dir().ok(), exe_dir]
        .into_iter()
        .flatten()
        .map(|d| d.join("fonts"))
        .find(|d| d.join("OpenDyslexic-Regular.otf").is_file())
}

/// libmpv on macOS: bundled in the app, or from Homebrew / MacPorts
/// (`brew install mpv` installs it alongside the mpv command). Cached once found.
#[cfg(target_os = "macos")]
pub fn mpv_library() -> Option<PathBuf> {
    const LIB: &str = "libmpv.2.dylib";
    static CACHED: StdMutex<Option<PathBuf>> = StdMutex::new(None);
    if let Some(found) = CACHED.locked().clone() {
        if found.is_file() {
            return Some(found);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)) {
        candidates.push(dir.join("../Frameworks").join(LIB));
        candidates.push(dir.join(LIB));
    }
    for prefix in ["/opt/homebrew/lib", "/usr/local/lib", "/opt/local/lib"] {
        candidates.push(PathBuf::from(prefix).join(LIB));
    }
    let found = candidates.into_iter().find(|p| p.is_file());
    if let Some(path) = &found {
        *CACHED.locked() = Some(path.clone());
    }
    found
}

/// libmpv on iOS: the framework embedded in the app (scripts/ios-mpv.sh builds it).
#[cfg(target_os = "ios")]
pub fn mpv_library() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join("Frameworks/Libmpv.framework/Libmpv")).filter(|p| p.is_file())
}

/// The native view mpv draws into (`--wid`).
#[cfg_attr(mpv_in_app, allow(dead_code))]
fn window_id(window: &WebviewWindow) -> Result<String, String> {
    #[cfg(windows)]
    {
        Ok((window.hwnd().map_err(|e| e.to_string())?.0 as isize).to_string())
    }
    #[cfg(target_os = "macos")]
    {
        Ok((window.ns_view().map_err(|e| e.to_string())? as usize).to_string())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = window;
        Err("the built-in mpv player isn't supported on this system yet".into())
    }
}

#[cfg(not(mpv_in_app))]
/// Rendering: Direct3D 11 on Windows (lighter than Vulkan, zero-copy with
/// d3d11va); elsewhere mpv's own choice for the platform.
fn gpu_args() -> Vec<String> {
    if cfg!(windows) {
        vec!["--gpu-api=d3d11".into()]
    } else {
        Vec::new()
    }
}

/// Settings → Advanced → "Use my own mpv settings" (desktop): the folder mpv then reads its config,
/// input.conf, scripts and shaders from, as mpv's own `~~/`. The page can switch it on but never writes
/// in it: what runs there is only what the user put there.
pub(super) fn user_config_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("mpv"))
}

/// What a new folder starts with, so the user knows what it is when they open it.
const USER_CONFIG_README: &str = "\
# Polarity reads this file, and input.conf, scripts/ and shaders/ in this folder, when
# Settings → Advanced → \"Use my own mpv settings\" is on. Changes apply from the next video.
#
# Polarity's own options come after this file and win where they meet (the window, the
# controls, the cache). Shaders: put them in shaders/ and name them here, for example
#   glsl-shaders=~~/shaders/your-shader.glsl
";

/// The folder, made (with a starter mpv.conf) if it isn't there yet.
pub(super) fn ensure_user_config_dir(app: &AppHandle) -> Option<PathBuf> {
    let dir = user_config_dir(app)?;
    std::fs::create_dir_all(dir.join("shaders")).ok()?;
    let conf = dir.join("mpv.conf");
    if !conf.exists() {
        let _ = std::fs::write(&conf, USER_CONFIG_README);
    }
    Some(dir)
}

impl Mpv {
    /// Start mpv embedded in `window` if it isn't running yet, or again if it runs with the user's own
    /// mpv folder and `user_config` asks for none, or the other way round.
    async fn ensure(&self, app: &AppHandle, window: &WebviewWindow, user_config: bool) -> Result<(), String> {
        // Phones and TV boxes: there's no folder there a user could put things in.
        let user_config = user_config && cfg!(not(any(target_os = "android", target_os = "ios")));
        let mut guard = self.conn.lock().await;
        if let Some(conn) = guard.as_mut() {
            if !conn.closed.load(Ordering::Relaxed) && conn.engine.alive() && conn.user_config == user_config {
                return Ok(());
            }
        }
        if let Some(stale) = guard.take() {
            self.connected.store(false, Ordering::Release);
            stale.quiet.store(true, Ordering::Relaxed);
            stale.engine.kill();
        }

        // Launch with the user's known `Tune` (if `mpv_tune` already ran on mount) so cold start
        // avoids mid-stream `hwdec`/`af`/cache reinitialization.
        let desired = self.desired_tune.locked().unwrap_or_default();
        let (cache_secs, cache_bytes) = desired.cache();
        let cache_hyst = desired.cache_hysteresis_secs();
        #[cfg(target_os = "android")]
        let hwdec = desired.android_hwdec();
        #[cfg(target_os = "ios")]
        let hwdec = desired.ios_hwdec();
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let hwdec = desired.hwdec_mode();

        let pipe = ipc::endpoint("mpv");
        let shots = shots_dir();
        let _ = std::fs::create_dir_all(&shots);
        // Compiled shaders persist here, so the first frame after an app
        // restart doesn't wait on shader compilation.
        let shader_cache = app.path().app_cache_dir().unwrap_or_else(|_| shots.clone()).join("mpv-shaders");
        let _ = std::fs::create_dir_all(&shader_cache);

        // Ignore a user's own mpv.conf and scripts from their mpv install: heavy shaders or interpolation
        // from a desktop setup don't belong in the embed. Only a folder of Polarity's own, when asked for.
        let config = match user_config.then(|| ensure_user_config_dir(app)).flatten() {
            Some(dir) => vec!["--config=yes".to_string(), format!("--config-dir={}", dir.display())],
            None => vec!["--config=no".to_string()],
        };
        let mut base: Vec<String> = vec![
            format!("--input-ipc-server={pipe}"),
            "--profile=libmpv".into(), // no OSC/OSD/default key bindings — our UI does that
            config[0].clone(),
            "--idle=yes".into(),
            "--keep-open=yes".into(),
            "--force-window=yes".into(),
            format!("--hwdec={hwdec}"), // zero-copy d3d11va / videotoolbox / mediacodec
            format!("--gpu-shader-cache-dir={}", shader_cache.display()),
            "--background-color=#000000".into(),
            // Room for Settings → Subtitles & Audio's "Volume goes up to" 200% (lib/playback/volume.ts):
            // the page never sends more than its own limit.
            "--volume-max=200".into(),
            // Cache: sized from `Tune::cache()` with hysteresis strictly below both `cache-secs`
            // and 4K byte-cap duration so high-bitrate streams and Small buffer never drain to 0 s.
            "--cache=yes".into(),
            format!("--cache-secs={cache_secs}"),
            format!("--demuxer-max-bytes={cache_bytes}"),
            "--demuxer-max-back-bytes=32MiB".into(),
            format!("--demuxer-hysteresis-secs={cache_hyst}"),
            "--demuxer-seekable-cache=yes".into(),
            // Transparently resume HTTP/1.1 CDN drops mid-stream via Range requests.
            "--stream-lavf-o=reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=2".into(),
            "--network-timeout=15".into(),
            // Check https certificates: older mpv builds (one found on PATH, say) don't by default.
            "--tls-verify=yes".into(),
            "--ytdl=no".into(),
            "--sub-auto=no".into(),
            "--audio-file-auto=no".into(),
            // Embedded MKV subtitles: preroll active cues on track switch / seek so the spoken line shows immediately.
            "--demuxer-mkv-subtitle-preroll=yes".into(),
            "--demuxer-mkv-subtitle-preroll-secs=2".into(),
            // Subtitles: clean white type with a soft shadow, like the web player.
            "--sub-font=Segoe UI Semibold".into(),
            "--sub-font-size=52".into(),
            "--sub-border-size=1.6".into(),
            "--sub-shadow-offset=1".into(),
            "--sub-color=#FFFFFFFF".into(),
            "--screenshot-format=jpg".into(),
            "--screenshot-jpeg-quality=70".into(),
            // Autocrop's screenshots for our detector (autocrop.rs): PNG
            // stored, not compressed, 8 bits, read by polar_player::png.
            "--screenshot-png-compression=0".into(),
            "--screenshot-png-filter=0".into(),
            "--screenshot-high-bit-depth=no".into(),
            "--screenshot-tag-colorspace=no".into(),
            format!("--screenshot-directory={}", shots.display()),
        ];
        // The user's own folder, when it's in use (config[0] is --config itself).
        base.extend(config.iter().skip(1).cloned());
        // Fonts the app ships for subtitles (OpenDyslexic): mpv otherwise
        // only finds the ones installed on the system.
        if let Some(fonts) = bundled_fonts(app) {
            base.push(format!("--sub-fonts-dir={}", fonts.display()));
        }
        // Phones and TV boxes: smaller back buffer to fit inside tight memory budgets.
        #[cfg(target_os = "android")]
        base.extend(["--demuxer-max-back-bytes=16MiB".into()]);
        // iPhones and iPads: their cache, audio output, certificates and VideoToolbox frames.
        #[cfg(target_os = "ios")]
        {
            base.extend(polar_player::tune::IOS_ARGS.iter().map(|a| a.to_string()));
            // Re-apply user's chosen buffer/hwdec over IOS_ARGS defaults.
            base.push(format!("--demuxer-max-bytes={cache_bytes}"));
            base.push(format!("--hwdec={hwdec}"));
        }
        let (engine, client) = start_engine(window, base, &pipe).await?;
        *self.process.locked() = match &engine {
            Engine::Process(child) => Some(child.clone()),
            #[cfg(mpv_in_app)]
            Engine::InApp(_) => None,
        };
        let (reader, writer) = tokio::io::split(client);
        let pending: Pending = Arc::default();
        let quiet = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        // Publish `conn` and baseline tune state BEFORE flipping `connected = true` and starting
        // `read_loop`, so a concurrent `mpv_tune` can never observe `connected == true` with stale state.
        *guard = Some(Conn { user_config: config[0] == "--config=yes", engine, writer, pending: pending.clone(), quiet: quiet.clone(), closed: closed.clone() });
        *self.tuned.locked() = Tune { buffer: desired.buffer, hwdec: desired.hwdec, ..Tune::default() };
        *self.hwdec_active.locked() = hwdec;
        self.zoom_nonzero.store(false, Ordering::Relaxed);
        self.connected.store(true, Ordering::Release);
        tokio::spawn(read_loop(
            app.clone(),
            BufReader::with_capacity(32 * 1024, reader),
            pending,
            quiet,
            closed,
            self.connected.clone(),
            self.crop_active.clone(),
        ));
        drop(guard);

        let watched = if WATCH_LOG { WATCHED } else { &[] };
        let observe_cmds: Vec<Value> = OBSERVED
            .iter()
            .chain(watched)
            .enumerate()
            .map(|(i, name)| json!(["observe_property", i + 1, name]))
            .collect();
        for res in self.request_batch(&observe_cmds).await? {
            res?;
        }
        Ok(())
    }

    pub(super) async fn request(&self, command: Value) -> Result<Value, String> {
        self.request_with_timeout(command, REQUEST_TIMEOUT).await
    }

    pub(super) async fn request_with_timeout(&self, command: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        // Serialize JSON before acquiring the connection lock so other tasks aren't stalled on CPU work.
        let mut line = serde_json::to_vec(&json!({ "command": command, "request_id": id })).unwrap();
        line.push(b'\n');
        let (tx, rx) = oneshot::channel();
        let pending = {
            let mut guard = self.conn.lock().await;
            let conn = guard.as_mut().ok_or("mpv isn't running")?;
            conn.pending.locked().insert(id, tx);
            if let Err(e) = conn.writer.write_all(&line).await {
                conn.pending.locked().remove(&id);
                return Err(e.to_string());
            }
            conn.pending.clone()
        };
        // The reader answers, or drops every waiting request when mpv goes away (no 5 s wait then).
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("mpv stopped".into()),
            Err(_) => {
                pending.locked().remove(&id);
                Err("mpv didn't respond".into())
            }
        }
    }

    /// Pipeline multiple IPC commands in a single `write_all` syscall and a single `conn` lock
    /// acquisition, awaiting all replies concurrently.
    pub(super) async fn request_batch(&self, commands: &[Value]) -> Result<Vec<Result<Value, String>>, String> {
        if commands.is_empty() {
            return Ok(Vec::new());
        }
        let mut buf = Vec::with_capacity(commands.len() * 64);
        let mut ids = Vec::with_capacity(commands.len());
        let mut senders = Vec::with_capacity(commands.len());
        let mut receivers = Vec::with_capacity(commands.len());
        for cmd in commands {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
            serde_json::to_writer(&mut buf, &json!({ "command": cmd, "request_id": id })).unwrap();
            buf.push(b'\n');
            let (tx, rx) = oneshot::channel();
            ids.push(id);
            senders.push((id, tx));
            receivers.push(rx);
        }
        let pending = {
            let mut guard = self.conn.lock().await;
            let conn = guard.as_mut().ok_or("mpv isn't running")?;
            {
                let mut map = conn.pending.locked();
                for (id, tx) in senders {
                    map.insert(id, tx);
                }
            }
            if let Err(e) = conn.writer.write_all(&buf).await {
                let mut map = conn.pending.locked();
                for id in &ids {
                    map.remove(id);
                }
                return Err(e.to_string());
            }
            conn.pending.clone()
        };
        let deadline = tokio::time::Instant::now() + REQUEST_TIMEOUT;
        let results = futures::future::join_all(ids.into_iter().zip(receivers).map(|(id, rx)| {
            let pending = pending.clone();
            async move {
                match tokio::time::timeout_at(deadline, rx).await {
                    Ok(Ok(result)) => result,
                    Ok(Err(_)) => Err("mpv stopped".into()),
                    Err(_) => {
                        pending.locked().remove(&id);
                        Err("mpv didn't respond".into())
                    }
                }
            }
        }))
        .await;
        Ok(results)
    }

    /// Stop mpv for good (the app is closing). The connection may be busy with a request, so
    /// the process is killed directly then: it must never outlive the app.
    pub fn kill(&self) {
        self.connected.store(false, Ordering::Release);
        match self.conn.try_lock() {
            Ok(mut guard) => {
                if let Some(conn) = guard.take() {
                    conn.quiet.store(true, Ordering::Relaxed);
                    conn.engine.kill();
                }
            }
            Err(_) => {
                if let Some(child) = self.process.locked().take() {
                    kill_process(&child);
                }
            }
        }
        preroll::kill_all();
        thumbs::kill_all();
        let _ = std::fs::remove_dir_all(shots_dir());
    }

    /// Show or hide the video layer (macOS and iOS, where it's ours to manage; on
    /// Windows mpv's child window and on Android its surface simply sit under the page).
    async fn set_visible(&self, visible: bool) {
        #[cfg(mpv_apple)]
        if let Some(Conn { engine: Engine::InApp(player), .. }) = self.conn.lock().await.as_ref() {
            player.set_visible(visible);
        }
        #[cfg(not(mpv_apple))]
        let _ = visible;
    }

    /// Cancel any pending idle shutdown (a new title is starting).
    fn touch(&self) {
        self.idle_gen.fetch_add(1, Ordering::Relaxed);
    }

    /// Shut mpv down if nothing plays for `IDLE_SHUTDOWN`: an idle mpv still
    /// holds its swapchain, decoder pools and ~40+ MiB of RAM.
    fn schedule_idle_shutdown(&self, app: &AppHandle) {
        let generation = self.idle_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let app = app.clone();
        tokio::spawn(async move {
            tokio::time::sleep(IDLE_SHUTDOWN).await;
            let mpv = &app.state::<AppState>().mpv;
            let mut guard = mpv.conn.lock().await;
            if mpv.idle_gen.load(Ordering::Relaxed) != generation {
                return;
            }
            if let Some(conn) = guard.take() {
                mpv.connected.store(false, Ordering::Release);
                conn.quiet.store(true, Ordering::Relaxed);
                conn.engine.kill();
            }
        });
    }
}

/// Start mpv for `window` with `base` options and connect to its IPC.
#[cfg(not(mpv_in_app))]
async fn start_engine(
    window: &WebviewWindow,
    mut base: Vec<String>,
    pipe: &str,
) -> Result<(Engine, IpcStream), String> {
    let bin = mpv_binary().ok_or("mpv isn't installed")?;
    base.push(format!("--wid={}", window_id(window)?));
    base.push("--vo=gpu-next".into());
    base.extend(gpu_args());
    let (child, client) = if try_modern_args() {
        match launch(&bin, &base, true, pipe).await? {
            Some(ok) => {
                note_modern_args(true);
                ok
            }
            // Exited during startup: most likely an older mpv that rejects a newer option.
            None => {
                note_modern_args(false);
                launch(&bin, &base, false, pipe).await?.ok_or("mpv exited during startup")?
            }
        }
    } else {
        launch(&bin, &base, false, pipe).await?.ok_or("mpv exited during startup")?
    };
    Ok((Engine::Process(Arc::new(StdMutex::new(child))), client))
}

/// macOS: libmpv in-process, drawing through its render API (`vo=libmpv`).
#[cfg(target_os = "macos")]
async fn start_engine(window: &WebviewWindow, base: Vec<String>, pipe: &str) -> Result<(Engine, IpcStream), String> {
    let lib = mpv_library().ok_or("mpv isn't installed")?;
    let nswindow = window.ns_window().map_err(|e| e.to_string())? as usize;
    // "--name=value" → (name, value). An option this libmpv doesn't know is
    // only logged, so the newer ones can always go in.
    let options: Vec<(String, String)> = base
        .iter()
        .map(String::as_str)
        .chain(MODERN_ARGS.iter().copied())
        .chain(["--vo=libmpv"])
        .filter_map(|a| a.strip_prefix("--")?.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let player = tokio::task::spawn_blocking(move || apple::Player::start(&lib, nswindow, &options))
        .await
        .map_err(|e| e.to_string())??;
    Ok((Engine::InApp(player), connect_in_app(pipe).await?))
}

/// iOS: libmpv in-process as on macOS, drawing behind the web view (`ios/mpv_view.m`). Its
/// control connection is one end of a socket pair handed to mpv (`--input-ipc-client`) rather
/// than a socket file: the app's folder paths can be longer than a socket's name may be (104
/// bytes), on the simulator always.
#[cfg(target_os = "ios")]
async fn start_engine(window: &WebviewWindow, base: Vec<String>, _pipe: &str) -> Result<(Engine, IpcStream), String> {
    use std::os::fd::AsRawFd;

    let lib = mpv_library().ok_or("this build has no libmpv")?;
    let webview = web_view(window).await?;
    let (ours, theirs) = std::os::unix::net::UnixStream::pair().map_err(|e| e.to_string())?;
    ours.set_nonblocking(true).map_err(|e| e.to_string())?;
    let client = IpcStream::from_std(ours).map_err(|e| e.to_string())?;
    let fd = format!("--input-ipc-client=fd://{}", theirs.as_raw_fd());
    let options: Vec<(String, String)> = base
        .iter()
        .map(String::as_str)
        .filter(|a| !a.starts_with("--input-ipc-server="))
        .chain(MODERN_ARGS.iter().copied())
        .chain(["--vo=libmpv", fd.as_str()])
        .filter_map(|a| a.strip_prefix("--")?.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let player = tokio::task::spawn_blocking(move || apple::Player::start(&lib, webview, &options))
        .await
        .map_err(|e| e.to_string())??;
    // mpv owns its end now and closes it when it quits; until it started, dropping it here closed it.
    std::mem::forget(theirs);
    Ok((Engine::InApp(player), client))
}

/// The window's `WKWebView`, which the video goes behind on iOS.
#[cfg(target_os = "ios")]
async fn web_view(window: &WebviewWindow) -> Result<usize, String> {
    let (tx, rx) = oneshot::channel();
    window
        .with_webview(move |webview| {
            let _ = tx.send(webview.inner() as usize);
        })
        .map_err(|e| e.to_string())?;
    rx.await.map_err(|_| "the web view went away".to_owned())
}

/// Whether VideoToolbox was decoding when the app last left the foreground ([`hardware_decoding_back`]).
#[cfg(target_os = "ios")]
static DECODING_IN_HARDWARE: AtomicBool = AtomicBool::new(false);

/// What mpv decodes with: `hwdec-current`, "no" for software. None: nothing playing, or no mpv.
#[cfg(target_os = "ios")]
async fn decoder_now(mpv: &Mpv) -> Option<String> {
    mpv.request(json!(["get_property", "hwdec-current"])).await.ok()?.as_str().map(str::to_owned)
}

/// The app is leaving the foreground (the window's Suspended event, applicationWillResignActive): note whether VideoToolbox decodes.
#[cfg(target_os = "ios")]
pub fn note_decoder(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let hardware = decoder_now(&app.state::<AppState>().mpv).await.is_some_and(|d| d != "no");
        DECODING_IN_HARDWARE.store(hardware, Ordering::Relaxed);
    });
}

/// iOS takes VideoToolbox away from an app in the background: mpv then falls back to decoding in
/// software, and stays there for the rest of the video (#416). Back in the foreground (the window's Resumed event, applicationWillEnterForeground),
/// hardware decoding is asked for again if it was in use before and mpv has fallen back since. Turned
/// off and on, as setting the same value again isn't sure to restart the decoder.
#[cfg(target_os = "ios")]
pub fn hardware_decoding_back(app: &AppHandle) {
    if !DECODING_IN_HARDWARE.swap(false, Ordering::Relaxed) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mpv = &app.state::<AppState>().mpv;
        // mpv notices the decoder is gone only when it next decodes: a few looks, then leave it.
        for wait in [1, 2, 4] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let mode = mpv.tuned.locked().ios_hwdec();
            let Some(decoder) = decoder_now(mpv).await else { return };
            if mode == "no" {
                return;
            }
            if decoder == "no" {
                let _ = mpv.request(json!(["set_property", "hwdec", "no"])).await;
                let _ = mpv.request(json!(["set_property", "hwdec", mode])).await;
                return;
            }
        }
    });
}

/// Android: libmpv in-process, drawing into the surface behind the webview ([`android`]).
#[cfg(target_os = "android")]
async fn start_engine(window: &WebviewWindow, base: Vec<String>, pipe: &str) -> Result<(Engine, IpcStream), String> {
    let config = window.app_handle().path().app_data_dir().map_err(|e| e.to_string())?.join("mpv");
    let options: Vec<(String, String)> = base
        .iter()
        .map(String::as_str)
        .chain(MODERN_ARGS.iter().copied())
        .filter_map(|a| a.strip_prefix("--")?.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let player = tokio::task::spawn_blocking(move || android::Player::start(&config, &options))
        .await
        .map_err(|e| e.to_string())??;
    Ok((Engine::InApp(player), connect_in_app(pipe).await?))
}

/// Connect to the IPC socket of a libmpv running in the app. It's up once mpv_initialize has
/// returned, but give it a moment.
#[cfg(any(target_os = "macos", target_os = "android"))]
async fn connect_in_app(pipe: &str) -> Result<IpcStream, String> {
    let started = Instant::now();
    let mut backoff_ms = 2u64;
    loop {
        match ipc::connect(pipe).await {
            Ok(client) => return Ok(client),
            Err(_) if started.elapsed() < Duration::from_secs(5) => {
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                backoff_ms = (backoff_ms * 2).min(15);
            }
            Err(e) => return Err(format!("mpv didn't open its control socket: {e}")),
        }
    }
}

/// Spawn mpv and connect to its IPC pipe. `Ok(None)` means mpv exited before
/// the pipe appeared (only reported when `modern` is set, so the caller can
/// retry without the newer options).
#[cfg(desktop)]
async fn launch(
    bin: &PathBuf,
    base: &[String],
    modern: bool,
    pipe: &str,
) -> Result<Option<(Child, IpcStream)>, String> {
    let mut cmd = Command::new(bin);
    cmd.args(base);
    if modern {
        cmd.args(MODERN_ARGS);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash
    }
    let mut child = cmd.spawn().map_err(|e| {
        tracing::error!("couldn't start mpv: {e}");
        format!("couldn't start mpv: {e}")
    })?;

    // The pipe appears once mpv has initialised. Exponential backoff avoids wasting 15 ms per spawn.
    let started = Instant::now();
    let mut backoff_ms = 2u64;
    loop {
        match ipc::connect(pipe).await {
            Ok(c) => return Ok(Some((child, c))),
            Err(_) if modern && matches!(child.try_wait(), Ok(Some(_))) => return Ok(None),
            Err(_) if started.elapsed() < Duration::from_secs(8) => {
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                backoff_ms = (backoff_ms * 2).min(15);
            }
            Err(e) => {
                let _ = child.kill();
                tracing::error!("mpv didn't open its control pipe: {e}");
                return Err(format!("mpv didn't open its control pipe: {e}"));
            }
        }
    }
}

/// The video path last logged, so a reconfigure that changes nothing (a resize) logs nothing.
static VIDEO_PATH: StdMutex<String> = StdMutex::new(String::new());
/// Coalesces rapid `video-reconfig` events (e.g. during window resize drags) into one log check.
static VIDEO_PATH_PENDING: AtomicBool = AtomicBool::new(false);

/// Logs how mpv decodes and draws the video now, when that changed (#416: a colour cast is then
/// readable from the device's log).
async fn log_video_path(app: AppHandle) {
    tokio::time::sleep(Duration::from_millis(200)).await;
    VIDEO_PATH_PENDING.store(false, Ordering::Release);
    let state = app.state::<AppState>();
    let cmds: Vec<Value> = polar_player::video_path::PROPERTIES.iter().map(|n| json!(["get_property", n])).collect();
    let Ok(results) = state.mpv.request_batch(&cmds).await else { return };
    let values: Vec<Value> = results.into_iter().map(|r| r.unwrap_or(Value::Null)).collect();
    if values.get(1).is_none_or(Value::is_null) {
        return; // no video (audio only, or already stopped)
    }
    let line = polar_player::video_path::describe(&values[0], &values[1], &values[2]);
    let mut last = VIDEO_PATH.locked();
    if *last != line {
        tracing::info!("video: {line}");
        *last = line;
    }
}

/// Strip mpv's verbose `track-list` objects down to the fields `MpvTrack` actually reads.
fn project_track_list(data: &Value) -> Value {
    let Some(arr) = data.as_array() else { return data.clone() };
    Value::Array(
        arr.iter()
            .map(|item| {
                let Some(obj) = item.as_object() else { return item.clone() };
                let mut slim = serde_json::Map::with_capacity(TRACK_LIST_FIELDS.len());
                for &k in TRACK_LIST_FIELDS {
                    if let Some(v) = obj.get(k) {
                        slim.insert(k.to_owned(), v.clone());
                    }
                }
                Value::Object(slim)
            })
            .collect(),
    )
}

async fn read_loop(
    app: AppHandle,
    mut reader: BufReader<tokio::io::ReadHalf<IpcStream>>,
    pending: Pending,
    quiet: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    connected: Arc<AtomicBool>,
    crop_active: Arc<AtomicU64>,
) {
    let mut last_emit: HashMap<&'static str, Instant> = HashMap::new();
    let mut last_tracks: Option<Value> = None;
    let mut buffering = false;
    let mut last_cache_pct: Option<i64> = None;
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let crop_on = crop_active.load(Ordering::Relaxed) != 0;
        // Fast path: drop throttled high-frequency property updates (e.g. 60 fps time-pos) before parsing JSON.
        // Never skip `time-pos` when autocrop is active — autocrop needs every displayed frame's timestamp.
        if line.contains("\"event\":\"property-change\"") && !line.contains("\"request_id\"") {
            let mut skip = false;
            for &(prop, every) in THROTTLED {
                if crop_on && prop == "time-pos" {
                    continue;
                }
                // Match `"name":"<prop>"` directly without heap allocation.
                if line.contains(prop)
                    && last_emit.get(prop).is_some_and(|t| t.elapsed() < Duration::from_millis(every))
                {
                    if let Some(i) = line.find("\"name\":") {
                        let tail = line[i + 7..].trim_start();
                        if tail.starts_with('"')
                            && tail[1..].starts_with(prop)
                            && tail.as_bytes().get(1 + prop.len()) == Some(&b'"')
                        {
                            skip = true;
                            break;
                        }
                    }
                }
            }
            if skip {
                continue;
            }
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };

        if let Some(id) = msg.get("request_id").and_then(Value::as_u64) {
            if let Some(tx) = pending.locked().remove(&id) {
                let ok = msg.get("error").and_then(Value::as_str) == Some("success");
                let result = if ok {
                    Ok(msg.get("data").cloned().unwrap_or(Value::Null))
                } else {
                    Err(msg.get("error").and_then(Value::as_str).unwrap_or("error").to_owned())
                };
                let _ = tx.send(result);
            }
            continue;
        }

        match msg.get("event").and_then(Value::as_str) {
            Some("property-change") => {
                if let Some(id) = msg.get("id").and_then(Value::as_u64).filter(|id| *id >= CROP_OBSERVE_BASE) {
                    if let Some((_, tx)) = app.state::<AppState>().mpv.crop_events.locked().as_ref() {
                        let _ = tx.send((id, msg.get("data").cloned().unwrap_or(Value::Null)));
                    }
                    continue;
                }
                let name = msg.get("name").and_then(Value::as_str).unwrap_or_default();
                let data = msg.get("data");
                // Share the primary `pause` and `seeking` observations with autocrop (`time-pos` has
                // its own observation registered immediately after `vf-metadata/autocrop` so each
                // frame's cropdetect reading arrives strictly before its tick).
                if crop_on {
                    let shared_id = match name {
                        "pause" => Some(CROP_SHARED_PAUSE),
                        "seeking" => Some(CROP_SHARED_SEEKING),
                        _ => None,
                    };
                    if let Some(sid) = shared_id {
                        if let Some((_, tx)) = app.state::<AppState>().mpv.crop_events.locked().as_ref() {
                            let _ = tx.send((sid, data.cloned().unwrap_or(Value::Null)));
                        }
                    }
                }
                // Flush `time-pos` throttle on seek landing or pause so the UI receives the exact
                // trailing position immediately instead of waiting up to 250 ms.
                if (name == "seeking" && data.and_then(Value::as_bool) == Some(false))
                    || (name == "pause" && data.and_then(Value::as_bool) == Some(true))
                {
                    last_emit.remove("time-pos");
                }
                if name == "paused-for-cache" {
                    buffering = data.and_then(Value::as_bool).unwrap_or(false);
                }
                if name == "cache-buffering-state" {
                    let pct = data.and_then(Value::as_f64).map(|v| v.round() as i64);
                    if !buffering && pct == Some(100) && last_cache_pct == Some(100) {
                        continue;
                    }
                    last_cache_pct = pct;
                }
                if let Some(&(prop, every)) = THROTTLED.iter().find(|(n, _)| *n == name) {
                    let now = Instant::now();
                    if last_emit.get(prop).is_some_and(|t| now.duration_since(*t) < Duration::from_millis(every)) {
                        continue;
                    }
                    last_emit.insert(prop, now);
                }
                if name == "pause" && app.state::<AppState>().mpv.held.load(Ordering::SeqCst) {
                    // Playing on ends the hold; the user's pause would come as a change to true, after it.
                    if data.and_then(Value::as_bool) != Some(true) {
                        app.state::<AppState>().mpv.held.store(false, Ordering::SeqCst);
                    }
                    let _ = app.emit("mpv://property", json!({ "name": name, "data": data, "held": true }));
                    continue;
                }
                #[cfg(any(target_os = "ios", target_os = "android"))]
                if let Some(data) = data {
                    background::observe(name, data);
                }
                // `speed` is only observed on mobile for Now Playing; the WebView does not listen to it.
                if name == "speed" {
                    continue;
                }
                if name == "track-list" {
                    let projected = data.map(project_track_list).unwrap_or(Value::Null);
                    if last_tracks.as_ref() == Some(&projected) {
                        continue;
                    }
                    last_tracks = Some(projected.clone());
                    let _ = app.emit("mpv://property", json!({ "name": name, "data": projected }));
                    continue;
                }
                let _ = app.emit("mpv://property", json!({ "name": name, "data": data }));
            }
            Some(event) => {
                match event {
                    "video-reconfig" => {
                        if !VIDEO_PATH_PENDING.swap(true, Ordering::AcqRel) {
                            tokio::spawn(log_video_path(app.clone()));
                        }
                    }
                    "playback-restart" => {
                        last_emit.remove("time-pos");
                    }
                    "start-file" | "file-loaded" => {
                        last_emit.remove("duration");
                        last_emit.remove("time-pos");
                        last_tracks = None;
                        last_cache_pct = None;
                    }
                    _ => {}
                }
                // In release builds (`!WATCH_LOG`), only forward the 3 lifecycle events `mpvMedia.ts` handles.
                let emit_event = WATCH_LOG
                    || matches!(event, "file-loaded" | "shutdown")
                    || (event == "end-file" && msg.get("reason").and_then(Value::as_str) == Some("error"));
                if emit_event {
                    let _ = app.emit("mpv://event", &msg);
                }
            }
            None => {}
        }
    }
    closed.store(true, Ordering::Relaxed);
    connected.store(false, Ordering::Release);
    #[cfg(any(target_os = "ios", target_os = "android"))]
    background::stopped();
    // Nothing will answer now: dropping the senders fails every waiting request at once.
    pending.locked().clear();
    if !quiet.load(Ordering::Relaxed) {
        let _ = app.emit("mpv://event", json!({ "event": "shutdown" }));
    }
}

#[cfg(test)]
mod tests {
    use super::project_track_list;
    use serde_json::json;

    #[test]
    fn project_track_list_keeps_only_ui_fields() {
        let raw = json!([{
            "id": 1,
            "type": "audio",
            "title": "English",
            "lang": "eng",
            "codec": "eac3",
            "selected": true,
            "demux-channel-count": 6,
            "decoder-desc": "very verbose ffmpeg decoder string",
            "ff-index": 1,
            "src-id": 1,
            "albumart": false
        }]);
        let slim = project_track_list(&raw);
        let obj = slim[0].as_object().unwrap();
        assert_eq!(obj.get("id"), Some(&json!(1)));
        assert_eq!(obj.get("codec"), Some(&json!("eac3")));
        assert_eq!(obj.get("demux-channel-count"), Some(&json!(6)));
        assert!(!obj.contains_key("decoder-desc"));
        assert!(!obj.contains_key("ff-index"));
        assert!(!obj.contains_key("albumart"));
    }
}
