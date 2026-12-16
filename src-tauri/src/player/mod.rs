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
    "cache-buffering-state",
    "file-format",
    "track-list",
    "chapter-list",
    "aid",
    "sid",
    #[cfg(target_os = "android")]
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
#[cfg_attr(mpv_in_app, allow(dead_code))]
static MODERN_SUPPORT: AtomicU8 = AtomicU8::new(0);

/// Cached `--curl-enabled=no` compatibility for the desktop `mpv` binary (0 = unknown, 1 = yes, 2 = no).
/// mpv 0.42+ defaults to `stream_curl`, which ignores `--stream-lavf-o` and exhausts retries with
/// zero backoff; disabling it routes HTTP/HLS through FFmpeg's `stream_lavf` with exponential backoff.
#[cfg(desktop)]
#[cfg_attr(mpv_in_app, allow(dead_code))]
static CURL_DISABLE_SUPPORT: AtomicU8 = AtomicU8::new(0);

#[cfg(desktop)]
#[cfg_attr(mpv_in_app, allow(dead_code))]
pub(super) fn try_modern_args() -> bool {
    MODERN_SUPPORT.load(Ordering::Relaxed) != 2
}

#[cfg(desktop)]
#[cfg_attr(mpv_in_app, allow(dead_code))]
pub(super) fn note_modern_args(supported: bool) {
    MODERN_SUPPORT.store(if supported { 1 } else { 2 }, Ordering::Relaxed);
}

#[cfg(desktop)]
#[cfg_attr(mpv_in_app, allow(dead_code))]
pub(super) fn try_disable_curl() -> bool {
    CURL_DISABLE_SUPPORT.load(Ordering::Relaxed) != 2
}

#[cfg(desktop)]
#[cfg_attr(mpv_in_app, allow(dead_code))]
pub(super) fn note_disable_curl(supported: bool) {
    CURL_DISABLE_SUPPORT.store(if supported { 1 } else { 2 }, Ordering::Relaxed);
}

/// FFmpeg/libavformat HTTP reconnect options (`%19%` length-quoted so commas inside
/// `reconnect_on_http_error` stay a single AVOption value in both CLI and `mpv_set_option_string`).
#[cfg_attr(not(desktop), allow(dead_code))]
pub(super) const LAVF_RECONNECT_OPTS: &str = "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,\
    reconnect_on_http_error=%19%429,500,502,503,504,reconnect_delay_max=15,reconnect_delay_total_max=60";

/// Static mpv options for embedded playback (no OSC/OSD, bounded cache, clean subtitles, uncompressed PNG shots).
const BASE_MPV_ARGS: &[&str] = &[
    "--idle=yes",
    "--keep-open=yes",
    "--force-window=yes",
    "--background-color=#000000",
    // Room for Settings → Subtitles & Audio's "Volume goes up to" 200% (lib/playback/volume.ts):
    // the page never sends more than its own limit.
    "--volume-max=200",
    "--cache=yes",
    "--cache-pause-initial=no",
    "--demuxer-max-back-bytes=32MiB",
    "--demuxer-seekable-cache=yes",
    "--demuxer-lavf-analyzeduration=1.5",
    "--demuxer-lavf-probesize=2097152",
    // Transparently resume HTTP/1.1 CDN drops, transient 429/5xx, and HLS segment failures via
    // FFmpeg's exponential backoff (for both direct streams and HLS child demuxer fetches).
    "--stream-lavf-o=reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_on_http_error=%19%429,500,502,503,504,reconnect_delay_max=15,reconnect_delay_total_max=60",
    "--demuxer-lavf-o=reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_on_http_error=%19%429,500,502,503,504,reconnect_delay_max=15,reconnect_delay_total_max=60",
    "--network-timeout=30",
    // Check https certificates: older mpv builds (one found on PATH, say) don't by default.
    "--tls-verify=yes",
    "--ytdl=no",
    "--sub-auto=no",
    "--audio-file-auto=no",
    // Embedded MKV subtitles: preroll active cues on track switch / seek so the spoken line shows immediately.
    "--demuxer-mkv-subtitle-preroll=yes",
    "--demuxer-mkv-subtitle-preroll-secs=2",
    // Subtitles: clean white type with a soft shadow, like the web player.
    "--sub-font=Segoe UI Semibold",
    "--sub-font-size=52",
    "--sub-border-size=1.6",
    "--sub-shadow-offset=1",
    "--sub-color=#FFFFFFFF",
    "--screenshot-format=jpg",
    "--screenshot-jpeg-quality=70",
    // Autocrop's screenshots for our detector (autocrop.rs): PNG stored, not compressed, 8 bits.
    "--screenshot-png-compression=0",
    "--screenshot-png-filter=0",
    "--screenshot-high-bit-depth=no",
    "--screenshot-tag-colorspace=no",
];

/// Options only newer mpv builds know (disables mpv's built-in Lua script VMs). An unknown option is fatal at
/// startup, so if an older mpv on PATH exits immediately, we retry without them.
const MODERN_ARGS: &[&str] = &[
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
static RUNTIME_DIR: StdMutex<Option<PathBuf>> = StdMutex::new(None);

/// Use `dir` for mpv's control socket and snapshots instead of the system's temporary folder,
/// which apps can't write to on Android.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_scratch_dir(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = SCRATCH.set(dir);
}

fn random_u64() -> u64 {
    #[cfg(unix)]
    {
        use std::io::Read;
        let mut bytes = [0u8; 8];
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            if f.read_exact(&mut bytes).is_ok() {
                return u64::from_ne_bytes(bytes);
            }
        }
    }
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut h = RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.finish()
}

/// Max byte length of a Unix temp dir base before falling back to `/tmp`, keeping worst-case
/// `<base>/p-<16hex>/ahead-99999.sock` (`+36` bytes) safely below macOS's 103-byte `sun_path` cap.
#[cfg(unix)]
const MAX_UNIX_TMP_BASE_LEN: usize = 60;

fn choose_runtime_base(tmp: PathBuf) -> PathBuf {
    #[cfg(unix)]
    {
        if tmp.as_os_str().len() > MAX_UNIX_TMP_BASE_LEN && std::path::Path::new("/tmp").is_dir() {
            return PathBuf::from("/tmp");
        }
    }
    tmp
}

fn runtime_dir_base() -> PathBuf {
    if let Some(dir) = SCRATCH.get() {
        let _ = std::fs::create_dir_all(dir);
        return dir.clone();
    }
    choose_runtime_base(std::env::temp_dir())
}

fn is_valid_private_dir(dir: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(dir) else { return false };
    if !meta.is_dir() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: `geteuid` is always safe and cannot fail.
        let euid = unsafe { libc::geteuid() };
        if meta.uid() != euid || (meta.mode() & 0o077) != 0 {
            return false;
        }
    }
    true
}

pub(super) fn private_dir_builder() -> std::fs::DirBuilder {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut b = std::fs::DirBuilder::new();
        b.mode(0o700);
        b
    }
    #[cfg(not(unix))]
    {
        std::fs::DirBuilder::new()
    }
}

fn create_private_dir(base: &std::path::Path) -> std::io::Result<PathBuf> {
    let builder = private_dir_builder();
    for _ in 0..64 {
        let candidate = base.join(format!("p-{:016x}", random_u64()));
        match builder.create(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "couldn't create a private mpv runtime directory"))
}

/// This app's private per-process folder (`0700`, random suffix) for mpv's IPC sockets,
/// screenshots, and snapshots. Created lazily on first use and removed in [`Mpv::kill`].
pub(super) fn runtime_dir() -> std::io::Result<PathBuf> {
    let mut slot = RUNTIME_DIR.locked();
    if let Some(dir) = slot.as_ref() {
        if is_valid_private_dir(dir) {
            return Ok(dir.clone());
        }
    }
    let base = runtime_dir_base();
    let dir = create_private_dir(&base)?;
    *slot = Some(dir.clone());
    Ok(dir)
}

/// Private per-process folder for mpv's screenshots and snapshots.
pub(super) fn shots_dir() -> std::io::Result<PathBuf> {
    runtime_dir()
}

fn cleanup_runtime_dir() {
    if let Some(dir) = RUNTIME_DIR.locked().take() {
        let _ = std::fs::remove_dir_all(dir);
    }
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
    _ipc: ipc::EndpointGuard,
    writer: WriteHalf<IpcStream>,
    pending: Pending,
    /// Set before an intentional kill so the reader doesn't report a crash.
    quiet: Arc<AtomicBool>,
    /// Set by the reader when the IPC connection ends.
    closed: Arc<AtomicBool>,
}

/// An autocrop run's number and the channel its observed properties go to.
type CropSink = (u64, mpsc::UnboundedSender<(u64, Value)>);

/// Active playback source details shared with autocrop's lookahead, the
/// keyless native thumbnail worker, and probe-cache invalidation on error.
#[derive(Debug, Clone)]
pub(super) struct SourceInfo {
    pub load: u64,
    pub url: String,
    pub fields: Vec<String>,
    /// Original pre-redirect URL for probed HTTP streams, used to invalidate `PROBE_CACHE` on failure.
    pub probe_url: Option<String>,
    /// Original headers passed to `polar_addon::probe` for cache invalidation.
    pub probe_headers: Vec<(String, String)>,
    #[cfg_attr(not(desktop), allow(dead_code))]
    pub torrent: bool,
}

/// Drops any memoized `polar_addon::probe` cache entries for a failed HTTP stream.
pub(super) fn invalidate_probe(url: &str, final_url: Option<&str>, headers: &[(String, String)]) {
    crate::streamcheck::invalidate(url);
    polar_addon::probe::invalidate(url, headers);
    if let Ok(parsed) = reqwest::Url::parse(url) {
        if parsed.as_str() != url {
            crate::streamcheck::invalidate(parsed.as_str());
            polar_addon::probe::invalidate(parsed.as_str(), headers);
        }
    }
    if let Some(f) = final_url.filter(|f| *f != url) {
        crate::streamcheck::invalidate(f);
        polar_addon::probe::invalidate(f, headers);
    }
}

/// Invalidates any memoized probe entry for the currently loaded HTTP stream.
fn invalidate_active_source(app: &AppHandle) {
    if let Some(src) = app.state::<AppState>().mpv.source.locked().clone() {
        if let Some(orig) = src.probe_url.as_deref() {
            invalidate_probe(orig, Some(&src.url), &src.probe_headers);
        } else if !src.torrent && polar_player::allow::is_web_url(&src.url) {
            crate::streamcheck::invalidate(&src.url);
        }
    }
}

#[derive(Default)]
pub struct Mpv {
    conn: Mutex<Option<Conn>>,
    /// Serializes `mpv_stop` and `mpv_load` commit sections so an old episode's `stop` /
    /// `set_visible(false)` / `schedule_idle_shutdown` can never interleave after a new `loadfile`.
    pub(super) lifecycle_lock: Mutex<()>,
    /// Monotonic connection generation (`0` = disconnected, non-zero = active connection).
    /// `read_loop` clears via `compare_exchange(my_gen, 0)` so an exiting old reader never
    /// clobbers a newer connection.
    pub(super) conn_gen: Arc<AtomicU64>,
    conn_seq: AtomicU64,
    /// Active owner id (`0` = none), updated on `opened(owner)` / `stopped_by(owner)` and
    /// attached to every `mpv://property` and `mpv://event` emission.
    pub(super) active_owner: Arc<AtomicU64>,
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
    /// Whether the running mpv accepts the 0.38+ 5-arg `loadfile <url> replace -1 <options>` form.
    pub(super) loadfile_modern: AtomicBool,
    /// Bumped on every `mpv_load`, so autocrop measures each load afresh
    /// (the same URL played again included) and `read_loop` tags events with the active load.
    pub(super) loads: Arc<AtomicU64>,
    /// Set to `load` right before `loadfile` is sent and cleared by `read_loop` once mpv emits
    /// `start-file` for that load, preventing trailing events/properties from the previous file
    /// from being stamped with the new `owner`/`load`.
    pub(super) awaiting_start_load: Arc<AtomicU64>,
    /// Which player asked for a load last and whose file mpv has, so a player
    /// that was left can't load over or stop its successor (`polar_player::turns`).
    turns: polar_player::turns::Turns,
    /// Bumped each time an autocrop loop starts; an older loop sees it and
    /// stops, so switching autocrop off and on quickly can't leave two running.
    autocrop_run: AtomicU64,
    /// Bumped each time a standalone `auto_deband` loop starts (when `DebandMode::Auto` is on without autocrop).
    pub(super) deband_run: AtomicU64,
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
    /// Cancelled and dropped by `preroll::stop_ahead` so active lookahead readers exit immediately.
    pub(super) ahead_cancel: StdMutex<Option<tokio::sync::watch::Sender<bool>>>,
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
    /// Shared with `read_loop`: true while mpv reports `paused-for-cache=true`, so sidecar
    /// readers (`thumbs`, `preroll::ahead`) yield bandwidth instead of competing with main playback.
    pub(super) buffering: Arc<AtomicBool>,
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
    pub(super) fn is_connected(&self) -> bool {
        self.conn_gen.load(Ordering::Acquire) != 0
    }

    #[cfg_attr(any(not(desktop), mpv_in_app), allow(dead_code))]
    pub(super) fn is_buffering(&self) -> bool {
        self.buffering.load(Ordering::Acquire)
    }

    pub(super) fn set_active_owner(&self, owner: Option<u64>) {
        self.active_owner.store(owner.unwrap_or(0), Ordering::Release);
    }

    pub(super) fn clear_active_owner(&self, owner: Option<u64>) {
        match owner {
            Some(o) => {
                let _ = self.active_owner.compare_exchange(o, 0, Ordering::AcqRel, Ordering::Relaxed);
            }
            None => self.active_owner.store(0, Ordering::Release),
        }
    }

    /// Whether `owner` is allowed to mutate mpv (`mpv_set` / `mpv_command`).
    /// `None` is always allowed (legacy callers); `Some(o)` must still be wanted and not
    /// superseded by another active owner.
    pub(super) fn owns(&self, owner: Option<u64>) -> bool {
        let Some(o) = owner else { return true };
        if !self.turns.wanted(Some(o)) {
            return false;
        }
        let active = self.active_owner.load(Ordering::Acquire);
        active == 0 || active == o
    }

    /// Start mpv embedded in `window` if it isn't running yet, or again if it runs with the user's own
    /// mpv folder and `user_config` asks for none, or the other way round.
    pub(super) async fn ensure(
        &self,
        app: &AppHandle,
        window: &WebviewWindow,
        user_config: bool,
    ) -> Result<(), String> {
        // Phones and TV boxes: there's no folder there a user could put things in.
        let user_config = user_config && cfg!(not(target_os = "android"));
        let mut guard = self.conn.lock().await;
        if let Some(conn) = guard.as_mut() {
            if !conn.closed.load(Ordering::Acquire) && conn.engine.alive() && conn.user_config == user_config {
                return Ok(());
            }
        }
        if let Some(stale) = guard.take() {
            self.conn_gen.store(0, Ordering::Release);
            self.buffering.store(false, Ordering::Release);
            crate::keep_awake::set_native_mpv(false);
            stale.quiet.store(true, Ordering::Release);
            stale.engine.kill();
        }

        // Launch with the user's full known `Tune` (if `mpv_tune` already ran on mount) so cold start
        // needs 0 extra `apply_tune` IPC round-trips and avoids mid-stream `hwdec`/`af`/cache reinit.
        let desired = self.desired_tune.locked().unwrap_or_default();
        #[cfg(target_os = "android")]
        let hwdec = desired.android_hwdec();
        #[cfg(not(target_os = "android"))]
        let hwdec = desired.hwdec_mode();

        // Unique per-connection endpoint avoids racing an asynchronously-exiting old libmpv on macOS.
        let my_gen = self.conn_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let pipe = ipc::EndpointGuard::new(ipc::endpoint(&format!("mpv-{my_gen}")).map_err(|e| e.to_string())?);
        let shots = shots_dir().map_err(|e| e.to_string())?;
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
        let mut base =
            vec![format!("--input-ipc-server={}", pipe.as_str()), "--profile=libmpv".into(), config[0].clone()];
        base.extend(BASE_MPV_ARGS.iter().map(|&s| s.to_owned()));
        base.extend(desired.launch_args(cfg!(target_os = "android")));
        base.extend([
            format!("--gpu-shader-cache-dir={}", shader_cache.display()),
            format!("--screenshot-directory={}", shots.display()),
        ]);
        base.extend(config.iter().skip(1).cloned());
        // Fonts the app ships for subtitles (OpenDyslexic): mpv otherwise
        // only finds the ones installed on the system.
        if let Some(fonts) = bundled_fonts(app) {
            base.push(format!("--sub-fonts-dir={}", fonts.display()));
        }
        // Phones and TV boxes: smaller back buffer to fit inside tight memory budgets.
        #[cfg(target_os = "android")]
        base.extend(["--demuxer-max-back-bytes=16MiB".into()]);
        let modern_extra = desired.modern_launch_args();
        let (engine, client, used_modern) = start_engine(window, base, &modern_extra, pipe.as_str()).await?;
        *self.process.locked() = match &engine {
            Engine::Process(child) => Some(child.clone()),
            #[cfg(mpv_in_app)]
            Engine::InApp(_) => None,
        };
        let (reader, writer) = tokio::io::split(client);
        let pending: Pending = Arc::default();
        let quiet = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let applied_tune = desired.applied_at_launch(used_modern);
        let mut conn = Conn {
            user_config: config[0] == "--config=yes",
            engine,
            _ipc: pipe,
            writer,
            pending: pending.clone(),
            quiet: quiet.clone(),
            closed: closed.clone(),
        };
        // Publish baseline tune state and `conn_gen` BEFORE starting `read_loop`, then register
        // `observe_property` while still holding `self.conn` so no concurrent `mpv_load` can run
        // before properties are observed and a failed observe batch never caches a broken `Conn`.
        *self.tuned.locked() = applied_tune;
        *self.hwdec_active.locked() = hwdec;
        self.zoom_nonzero.store(false, Ordering::Relaxed);
        self.loadfile_modern.store(used_modern, Ordering::Release);
        self.buffering.store(false, Ordering::Release);
        self.awaiting_start_load.store(0, Ordering::Release);
        self.conn_gen.store(my_gen, Ordering::Release);
        tokio::spawn(read_loop(
            app.clone(),
            BufReader::with_capacity(32 * 1024, reader),
            pending,
            quiet,
            closed,
            self.conn_gen.clone(),
            my_gen,
            self.crop_active.clone(),
            self.active_owner.clone(),
            self.loads.clone(),
            self.awaiting_start_load.clone(),
            self.buffering.clone(),
        ));

        let watched = if WATCH_LOG { WATCHED } else { &[] };
        let observe_cmds: Vec<Value> = OBSERVED
            .iter()
            .chain(watched)
            .enumerate()
            .map(|(i, name)| json!(["observe_property", i + 1, name]))
            .collect();
        let observe_res = self.send_batch_on(&mut conn, &observe_cmds, REQUEST_TIMEOUT).await.and_then(|results| {
            for res in results {
                res?;
            }
            Ok(())
        });
        if let Err(err) = observe_res {
            clear_conn_gen(&self.conn_gen, my_gen);
            self.buffering.store(false, Ordering::Release);
            crate::keep_awake::set_native_mpv(false);
            *self.process.locked() = None;
            conn.quiet.store(true, Ordering::Release);
            conn.engine.kill();
            return Err(err);
        }

        *guard = Some(conn);
        drop(guard);

        if applied_tune.autocrop {
            let run = self.autocrop_run.fetch_add(1, Ordering::SeqCst) + 1;
            tauri::async_runtime::spawn(autocrop::autocrop(app.clone(), run));
        } else if applied_tune.deband.is_auto() {
            let run = self.deband_run.fetch_add(1, Ordering::SeqCst) + 1;
            tauri::async_runtime::spawn(autocrop::auto_deband(app.clone(), run));
        }
        Ok(())
    }

    pub(super) async fn set_prop(&self, name: &str, value: impl serde::Serialize) -> Result<(), String> {
        self.request(json!(["set_property", name, value])).await.map(|_| ())
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(super) async fn get_prop(&self, name: &str) -> Result<Value, String> {
        self.request(json!(["get_property", name])).await
    }

    pub(super) async fn request(&self, command: Value) -> Result<Value, String> {
        self.request_with_timeout(command, REQUEST_TIMEOUT).await
    }

    /// Tears down a connection whose pipe write timed out (possibly leaving partial JSON framing)
    /// so no subsequent request writes onto a desynced stream and `is_connected()` immediately clears.
    fn teardown_poisoned(&self, guard: &mut Option<Conn>) {
        self.awaiting_start_load.store(0, Ordering::Release);
        if let Some(conn) = guard.take() {
            conn.closed.store(true, Ordering::Release);
            self.conn_gen.store(0, Ordering::Release);
            self.buffering.store(false, Ordering::Release);
            crate::keep_awake::set_native_mpv(false);
            *self.process.locked() = None;
            conn.quiet.store(true, Ordering::Release);
            conn.pending.locked().clear();
            conn.engine.kill();
        }
    }

    /// Forcefully destroys the active mpv instance (used when `stop` fails or times out so a
    /// wedged engine can never continue playing audio in the background).
    pub(super) async fn force_teardown(&self) {
        let mut guard = self.conn.lock().await;
        self.teardown_poisoned(&mut guard);
    }

    /// Destroys any lingering `Conn` whose IPC reader has already exited so no orphaned engine
    /// survives a stop.
    pub(super) async fn teardown_disconnected(&self) {
        let mut guard = self.conn.lock().await;
        if guard.as_ref().is_some_and(|c| c.closed.load(Ordering::Acquire) || !self.is_connected()) {
            self.teardown_poisoned(&mut guard);
        }
    }

    pub(super) async fn request_with_timeout(&self, command: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        // Serialize JSON before acquiring the connection lock so other tasks aren't stalled on CPU work.
        let mut line = serde_json::to_vec(&json!({ "command": command, "request_id": id })).unwrap();
        line.push(b'\n');
        let (tx, rx) = oneshot::channel();
        let deadline = tokio::time::Instant::now() + timeout;
        let pending = {
            let mut guard =
                tokio::time::timeout_at(deadline, self.conn.lock()).await.map_err(|_| "mpv didn't respond")?;
            let conn = guard.as_mut().ok_or("mpv isn't running")?;
            if conn.closed.load(Ordering::Acquire) {
                return Err("mpv stopped".into());
            }
            conn.pending.locked().insert(id, tx);
            match tokio::time::timeout_at(deadline, conn.writer.write_all(&line)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    conn.pending.locked().remove(&id);
                    conn.closed.store(true, Ordering::Release);
                    return Err(e.to_string());
                }
                Err(_) => {
                    conn.pending.locked().remove(&id);
                    // Cancelling a wedged pipe write may leave partial JSON framing; tear down now.
                    self.teardown_poisoned(&mut guard);
                    return Err("mpv didn't respond".into());
                }
            }
            conn.pending.clone()
        };
        // The reader answers, or drops every waiting request when mpv goes away (no 5 s wait then).
        match tokio::time::timeout_at(deadline, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("mpv stopped".into()),
            Err(_) => {
                pending.locked().remove(&id);
                Err("mpv didn't respond".into())
            }
        }
    }

    /// Writes `commands` onto an already-locked `conn` and awaits all replies within `timeout`.
    async fn send_batch_on(
        &self,
        conn: &mut Conn,
        commands: &[Value],
        timeout: Duration,
    ) -> Result<Vec<Result<Value, String>>, String> {
        if commands.is_empty() {
            return Ok(Vec::new());
        }
        if conn.closed.load(Ordering::Acquire) {
            return Err("mpv stopped".into());
        }
        let mut buf = Vec::with_capacity(commands.len() * 64);
        let mut ids = Vec::with_capacity(commands.len());
        let mut receivers = Vec::with_capacity(commands.len());
        {
            let mut map = conn.pending.locked();
            for cmd in commands {
                let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
                serde_json::to_writer(&mut buf, &json!({ "command": cmd, "request_id": id })).unwrap();
                buf.push(b'\n');
                let (tx, rx) = oneshot::channel();
                ids.push(id);
                map.insert(id, tx);
                receivers.push(rx);
            }
        }
        let deadline = tokio::time::Instant::now() + timeout;
        match tokio::time::timeout_at(deadline, conn.writer.write_all(&buf)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                let mut map = conn.pending.locked();
                for id in &ids {
                    map.remove(id);
                }
                conn.closed.store(true, Ordering::Release);
                return Err(e.to_string());
            }
            Err(_) => {
                let mut map = conn.pending.locked();
                for id in &ids {
                    map.remove(id);
                }
                conn.closed.store(true, Ordering::Release);
                return Err("mpv didn't respond".into());
            }
        }
        let pending = conn.pending.clone();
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
        let deadline = tokio::time::Instant::now() + REQUEST_TIMEOUT;
        let pending = {
            let mut guard =
                tokio::time::timeout_at(deadline, self.conn.lock()).await.map_err(|_| "mpv didn't respond")?;
            let conn = guard.as_mut().ok_or("mpv isn't running")?;
            if conn.closed.load(Ordering::Acquire) {
                return Err("mpv stopped".into());
            }
            {
                let mut map = conn.pending.locked();
                for (id, tx) in senders {
                    map.insert(id, tx);
                }
            }
            match tokio::time::timeout_at(deadline, conn.writer.write_all(&buf)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    let mut map = conn.pending.locked();
                    for id in &ids {
                        map.remove(id);
                    }
                    conn.closed.store(true, Ordering::Release);
                    return Err(e.to_string());
                }
                Err(_) => {
                    {
                        let mut map = conn.pending.locked();
                        for id in &ids {
                            map.remove(id);
                        }
                    }
                    self.teardown_poisoned(&mut guard);
                    return Err("mpv didn't respond".into());
                }
            }
            conn.pending.clone()
        };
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
        self.conn_gen.store(0, Ordering::Release);
        self.active_owner.store(0, Ordering::Release);
        self.awaiting_start_load.store(0, Ordering::Release);
        self.buffering.store(false, Ordering::Release);
        crate::keep_awake::set_native_mpv(false);
        preroll::stop_ahead(self);
        match self.conn.try_lock() {
            Ok(mut guard) => {
                if let Some(conn) = guard.take() {
                    conn.quiet.store(true, Ordering::Release);
                    conn.engine.kill();
                }
            }
            Err(_) => {
                if let Some(child) = self.process.locked().take() {
                    kill_process(&child);
                }
            }
        }
        #[cfg(desktop)]
        ipc::kill_all_headless();
        cleanup_runtime_dir();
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
        self.idle_gen.fetch_add(1, Ordering::AcqRel);
    }

    /// Shut mpv down if nothing plays for `IDLE_SHUTDOWN`: an idle mpv still
    /// holds its swapchain, decoder pools and ~40+ MiB of RAM.
    fn schedule_idle_shutdown(&self, app: &AppHandle) {
        let generation = self.idle_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let app = app.clone();
        tokio::spawn(async move {
            tokio::time::sleep(IDLE_SHUTDOWN).await;
            let mpv = &app.state::<AppState>().mpv;
            // Serialize with `mpv_load`/`mpv_stop` and never kill an owned active session.
            let _life = mpv.lifecycle_lock.lock().await;
            if !should_idle_shutdown(
                mpv.active_owner.load(Ordering::Acquire),
                mpv.idle_gen.load(Ordering::Acquire),
                generation,
            ) {
                return;
            }
            let mut guard = mpv.conn.lock().await;
            if !should_idle_shutdown(
                mpv.active_owner.load(Ordering::Acquire),
                mpv.idle_gen.load(Ordering::Acquire),
                generation,
            ) {
                return;
            }
            if let Some(conn) = guard.take() {
                mpv.conn_gen.store(0, Ordering::Release);
                mpv.active_owner.store(0, Ordering::Release);
                mpv.buffering.store(false, Ordering::Release);
                crate::keep_awake::set_native_mpv(false);
                conn.quiet.store(true, Ordering::Release);
                conn.engine.kill();
            }
        });
    }
}

fn should_idle_shutdown(active_owner: u64, current_gen: u64, expected_gen: u64) -> bool {
    active_owner == 0 && current_gen == expected_gen
}

/// Start mpv for `window` with `base` options and connect to its IPC.
/// Returns `(engine, stream, used_modern)`.
#[cfg(not(mpv_in_app))]
async fn start_engine(
    window: &WebviewWindow,
    mut base: Vec<String>,
    modern_extra: &[String],
    pipe: &str,
) -> Result<(Engine, IpcStream, bool), String> {
    let bin = mpv_binary().ok_or("mpv isn't installed")?;
    base.push(format!("--wid={}", window_id(window)?));
    base.push("--vo=gpu-next".into());
    base.extend(gpu_args());
    let (child, client, used_modern) = if try_modern_args() {
        let mut with_no_curl = Vec::with_capacity(modern_extra.len() + 1);
        with_no_curl.extend_from_slice(modern_extra);
        let tried_no_curl = try_disable_curl();
        if tried_no_curl {
            with_no_curl.push("--curl-enabled=no".into());
        }
        match launch_with_extra(&bin, &base, true, &with_no_curl, pipe).await? {
            Some((child, client)) => {
                note_modern_args(true);
                if tried_no_curl {
                    note_disable_curl(true);
                }
                (child, client, true)
            }
            None if tried_no_curl => {
                // Retry with modern args but without `--curl-enabled=no` so mpv 0.38–0.40 on PATH
                // keeps `MODERN_ARGS` + HDR flags instead of dropping all modern features.
                note_disable_curl(false);
                match launch_with_extra(&bin, &base, true, modern_extra, pipe).await? {
                    Some((child, client)) => {
                        note_modern_args(true);
                        (child, client, true)
                    }
                    None => {
                        note_modern_args(false);
                        let (child, client) = launch_with_extra(&bin, &base, false, &[], pipe)
                            .await?
                            .ok_or("mpv exited during startup")?;
                        (child, client, false)
                    }
                }
            }
            // Exited during startup: most likely an older mpv that rejects a newer option.
            None => {
                note_modern_args(false);
                let (child, client) =
                    launch_with_extra(&bin, &base, false, &[], pipe).await?.ok_or("mpv exited during startup")?;
                (child, client, false)
            }
        }
    } else {
        let (child, client) =
            launch_with_extra(&bin, &base, false, &[], pipe).await?.ok_or("mpv exited during startup")?;
        (child, client, false)
    };
    Ok((Engine::Process(Arc::new(StdMutex::new(child))), client, used_modern))
}

/// "--name=value" → (name, value) for in-app libmpv engines.
#[cfg(any(mpv_in_app, test))]
fn parse_mpv_options<'a>(
    base: &'a [String],
    modern_extra: &'a [String],
    skip_ipc_server: bool,
    extra: &[&'a str],
) -> Vec<(String, String)> {
    base.iter()
        .map(String::as_str)
        .filter(|a| !skip_ipc_server || !a.starts_with("--input-ipc-server="))
        .chain(MODERN_ARGS.iter().copied())
        .chain(modern_extra.iter().map(String::as_str))
        .chain(extra.iter().copied())
        .filter_map(|a| a.strip_prefix("--")?.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_extra_args(ca_file: Option<&std::path::Path>) -> Vec<String> {
    let mut args = vec!["--vo=libmpv".to_owned(), "--curl-enabled=no".to_owned()];
    args.extend(ca_file.map(|ca| format!("--tls-ca-file={}", ca.display())));
    args
}

/// macOS: libmpv in-process, drawing through its render API (`vo=libmpv`).
#[cfg(target_os = "macos")]
async fn start_engine(
    window: &WebviewWindow,
    base: Vec<String>,
    modern_extra: &[String],
    pipe: &str,
) -> Result<(Engine, IpcStream, bool), String> {
    let lib = mpv_library().ok_or("mpv isn't installed")?;
    let nswindow = window.ns_window().map_err(|e| e.to_string())? as usize;
    let extra = macos_extra_args(polar_player::certs::macos_mpv_ca_file().as_deref());
    let extra: Vec<&str> = extra.iter().map(String::as_str).collect();
    let options = parse_mpv_options(&base, modern_extra, false, &extra);
    let player = tokio::task::spawn_blocking(move || apple::Player::start(&lib, nswindow, &options))
        .await
        .map_err(|e| e.to_string())??;
    Ok((Engine::InApp(player), connect_in_app(pipe).await?, true))
}

/// Android: libmpv in-process, drawing into the surface behind the webview ([`android`]).
#[cfg(target_os = "android")]
async fn start_engine(
    window: &WebviewWindow,
    base: Vec<String>,
    modern_extra: &[String],
    pipe: &str,
) -> Result<(Engine, IpcStream, bool), String> {
    let config = window.app_handle().path().app_data_dir().map_err(|e| e.to_string())?.join("mpv");
    let options = parse_mpv_options(&base, modern_extra, false, &["--curl-enabled=no"]);
    let player = tokio::task::spawn_blocking(move || android::Player::start(&config, &options))
        .await
        .map_err(|e| e.to_string())??;
    Ok((Engine::InApp(player), connect_in_app(pipe).await?, true))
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
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(format!("mpv control socket rejected: {e}"));
            }
            Err(_) if started.elapsed() < Duration::from_secs(5) => {
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                backoff_ms = (backoff_ms * 2).min(15);
            }
            Err(e) => return Err(format!("mpv didn't open its control socket: {e}")),
        }
    }
}

/// Kills and reaps a newly spawned mpv child if `launch_with_extra` is cancelled before connect completes.
#[cfg(desktop)]
struct ChildGuard(Option<Child>);

#[cfg(desktop)]
impl ChildGuard {
    fn take(mut self) -> Child {
        self.0.take().expect("child guard already taken")
    }
}

#[cfg(desktop)]
impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Spawn mpv and connect to its IPC pipe. `Ok(None)` means mpv exited before
/// the pipe appeared, so the caller can retry with fallback options immediately.
#[cfg(desktop)]
async fn launch(
    bin: &PathBuf,
    base: &[String],
    modern: bool,
    pipe: &str,
) -> Result<Option<(Child, IpcStream)>, String> {
    launch_with_extra(bin, base, modern, &[], pipe).await
}

#[cfg(desktop)]
async fn launch_with_extra(
    bin: &PathBuf,
    base: &[String],
    modern: bool,
    modern_extra: &[String],
    pipe: &str,
) -> Result<Option<(Child, IpcStream)>, String> {
    let mut cmd = Command::new(bin);
    cmd.args(base);
    if modern {
        cmd.args(MODERN_ARGS);
        cmd.args(modern_extra);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash
    }
    let mut child = ChildGuard(Some(cmd.spawn().map_err(|e| {
        tracing::error!("couldn't start mpv: {e}");
        format!("couldn't start mpv: {e}")
    })?));

    // The pipe appears once mpv has initialised. Exponential backoff avoids wasting 15 ms per spawn.
    let started = Instant::now();
    let mut backoff_ms = 2u64;
    loop {
        match ipc::connect(pipe).await {
            Ok(c) => return Ok(Some((child.take(), c))),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                drop(child);
                tracing::error!("mpv control pipe rejected: {e}");
                return Err(format!("mpv control pipe rejected: {e}"));
            }
            Err(_) if child.0.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(Some(_)))) => {
                child.0 = None;
                return Ok(None);
            }
            Err(_) if started.elapsed() < Duration::from_secs(8) => {
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                backoff_ms = (backoff_ms * 2).min(15);
            }
            Err(e) => {
                drop(child);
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

/// Stateful throttle, dedup, position tracking, and duration-transition guard for `read_loop`.
#[derive(Default)]
struct IpcFilter {
    last_emit: HashMap<&'static str, Instant>,
    positive_duration_emitted: bool,
    last_tracks: Option<Value>,
    buffering: bool,
    last_cache_pct: Option<i64>,
    last_time_pos: Option<f64>,
    last_duration: Option<f64>,
}

impl IpcFilter {
    /// Pre-parse fast-path check to drop high-frequency throttled properties without JSON parsing.
    /// Never skips `time-pos` while autocrop is active, and never skips `duration` before a
    /// positive finite duration has been emitted for the current file (HIGH-1).
    fn fast_skip(&self, line: &str, crop_on: bool, now: Instant) -> bool {
        if !line.contains("\"event\":\"property-change\"") || line.contains("\"request_id\"") {
            return false;
        }
        for &(prop, every) in THROTTLED {
            if (crop_on && prop == "time-pos") || (!self.positive_duration_emitted && prop == "duration") {
                continue;
            }
            if line.contains(prop)
                && self
                    .last_emit
                    .get(prop)
                    .is_some_and(|t| now.saturating_duration_since(*t) < Duration::from_millis(every))
            {
                if let Some(i) = line.find("\"name\":") {
                    let tail = line[i + 7..].trim_start();
                    if tail.starts_with('"')
                        && tail[1..].starts_with(prop)
                        && tail.as_bytes().get(1 + prop.len()) == Some(&b'"')
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Returns `true` if a parsed property update should be emitted to the UI.
    fn accept_property(&mut self, name: &str, data: Option<&Value>, now: Instant) -> bool {
        // Flush `time-pos` throttle on seek landing or pause so the UI receives the exact
        // trailing position immediately instead of waiting up to 250 ms.
        if (name == "seeking" && data.and_then(Value::as_bool) == Some(false))
            || (name == "pause" && data.and_then(Value::as_bool) == Some(true))
        {
            self.last_emit.remove("time-pos");
        }
        if name == "time-pos" {
            if let Some(t) = data.and_then(Value::as_f64).filter(|t| t.is_finite() && *t >= 0.0) {
                self.last_time_pos = Some(t);
            }
        }
        if name == "paused-for-cache" {
            self.buffering = data.and_then(Value::as_bool).unwrap_or(false);
        }
        if name == "cache-buffering-state" {
            let pct = data.and_then(Value::as_f64).map(|v| v.round() as i64);
            if !self.buffering && pct == Some(100) && self.last_cache_pct == Some(100) {
                return false;
            }
            self.last_cache_pct = pct;
        }
        if name == "duration" {
            let pos = data.and_then(Value::as_f64).filter(|d| d.is_finite() && *d > 0.0);
            if let Some(d) = pos {
                self.last_duration = Some(d);
            }
            if !self.positive_duration_emitted {
                if pos.is_some() {
                    self.positive_duration_emitted = true;
                    self.last_emit.insert("duration", now);
                }
                return true;
            }
            if self
                .last_emit
                .get("duration")
                .is_some_and(|t| now.saturating_duration_since(*t) < Duration::from_millis(1000))
            {
                return false;
            }
            self.last_emit.insert("duration", now);
            return true;
        }
        if let Some(&(prop, every)) = THROTTLED.iter().find(|(n, _)| *n == name) {
            if self
                .last_emit
                .get(prop)
                .is_some_and(|t| now.saturating_duration_since(*t) < Duration::from_millis(every))
            {
                return false;
            }
            self.last_emit.insert(prop, now);
        }
        true
    }

    /// Deduplicates projected `track-list` updates; returns `Some(projected)` only when changed.
    fn accept_tracks(&mut self, data: Option<&Value>) -> Option<Value> {
        let projected = data.map(project_track_list).unwrap_or(Value::Null);
        if self.last_tracks.as_ref() == Some(&projected) {
            return None;
        }
        self.last_tracks = Some(projected.clone());
        Some(projected)
    }

    fn on_event(&mut self, event: &str) {
        match event {
            "playback-restart" => {
                self.last_emit.remove("time-pos");
            }
            "start-file" => {
                self.positive_duration_emitted = false;
                self.buffering = false;
                self.last_emit.remove("duration");
                self.last_emit.remove("time-pos");
                self.last_tracks = None;
                self.last_cache_pct = None;
                self.last_time_pos = None;
                self.last_duration = None;
            }
            "file-loaded" => {
                self.last_emit.remove("duration");
                self.last_emit.remove("time-pos");
                self.last_tracks = None;
                self.last_cache_pct = None;
            }
            _ => {}
        }
    }
}

/// True when `eof-reached=true` arrives well before the file's end (network drop / truncated read).
fn is_premature_eof(time_pos: Option<f64>, duration: Option<f64>) -> bool {
    match (time_pos, duration) {
        (Some(t), Some(d)) if t.is_finite() && d.is_finite() && d > 60.0 => {
            let margin = (d * 0.05).max(25.0);
            t < d - margin
        }
        _ => false,
    }
}

/// Tracks active in-process/native mpv playback state to drive `crate::keep_awake::set_native_mpv`.
#[derive(Default)]
struct NativeAwakeTracker {
    active_file: bool,
    paused: bool,
    eof: bool,
    on: bool,
}

impl NativeAwakeTracker {
    fn sync(&mut self, owned: bool) -> Option<bool> {
        let want = owned && self.active_file && !self.paused && !self.eof;
        if want != self.on {
            self.on = want;
            Some(want)
        } else {
            None
        }
    }

    fn on_event(&mut self, event: &str, owned: bool) -> Option<bool> {
        match event {
            "start-file" => {
                self.eof = false;
            }
            "file-loaded" | "playback-restart" => {
                self.active_file = true;
                self.eof = false;
            }
            "end-file" | "shutdown" | "idle" => {
                self.active_file = false;
                self.eof = false;
            }
            _ => return None,
        }
        self.sync(owned)
    }

    fn on_property(&mut self, name: &str, data: Option<&Value>, held: bool, owned: bool) -> Option<bool> {
        match name {
            "pause" if !held => {
                self.paused = data.and_then(Value::as_bool).unwrap_or(false);
            }
            "eof-reached" => {
                self.eof = data.and_then(Value::as_bool).unwrap_or(false);
            }
            _ => return None,
        }
        self.sync(owned)
    }
}

fn decode_ipc_line(raw: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(raw)
}

fn is_unexpected_end_file(msg: &Value) -> bool {
    matches!(msg.get("reason").and_then(Value::as_str), Some("error" | "eof" | "unknown"))
}

fn should_forward_event(event: &str, msg: &Value, watch_log: bool) -> bool {
    watch_log
        || matches!(event, "file-loaded" | "playback-restart" | "shutdown")
        || (event == "end-file" && is_unexpected_end_file(msg))
}

fn tag_event(mut msg: Value, owner: u64, load: u64) -> Value {
    if let Some(obj) = msg.as_object_mut() {
        obj.insert("owner".into(), json!(owner));
        obj.insert("load".into(), json!(load));
    }
    msg
}

fn clear_conn_gen(conn_gen: &AtomicU64, my_gen: u64) -> bool {
    conn_gen.compare_exchange(my_gen, 0, Ordering::AcqRel, Ordering::Relaxed).is_ok()
}

fn is_file_scoped_property(name: &str) -> bool {
    matches!(
        name,
        "time-pos"
            | "duration"
            | "paused-for-cache"
            | "seeking"
            | "eof-reached"
            | "demuxer-cache-time"
            | "cache-buffering-state"
            | "file-format"
            | "track-list"
            | "chapter-list"
            | "aid"
            | "sid"
    )
}

fn is_file_scoped_event(event: &str) -> bool {
    matches!(event, "file-loaded" | "playback-restart" | "end-file")
}

/// Suppresses trailing properties/events from a previous file while a newly issued `loadfile`
/// is waiting for mpv's matching `start-file` event, so old-source buffering/EOF/time updates
/// are never stamped with the replacement source's `owner` and `load`.
#[derive(Default)]
struct StartFileGate {
    gated_load: u64,
    min_entry: u64,
    last_reply_entry: u64,
}

impl StartFileGate {
    fn sync(&mut self, awaiting_start_load: &AtomicU64, load: u64) -> bool {
        if load == 0 {
            self.gated_load = 0;
            return false;
        }
        let awaiting = awaiting_start_load.load(Ordering::Acquire);
        if awaiting != load {
            if awaiting == 0 {
                self.gated_load = 0;
            }
            return false;
        }
        if self.gated_load != load {
            self.gated_load = load;
            self.min_entry = self.last_reply_entry.saturating_add(1);
        }
        true
    }

    fn observe_reply(&mut self, data: Option<&Value>, awaiting_start_load: &AtomicU64, load: u64) {
        // Latch `min_entry` BEFORE updating `last_reply_entry` so the current load's own
        // `playlist_entry_id` matches `min_entry` while any earlier load's id is `< min_entry`.
        let _ = self.sync(awaiting_start_load, load);
        if let Some(eid) = data.and_then(|d| d.get("playlist_entry_id")).and_then(Value::as_u64) {
            self.last_reply_entry = self.last_reply_entry.max(eid);
        }
    }

    fn on_start_file(&mut self, msg: &Value, awaiting_start_load: &AtomicU64, load: u64) -> bool {
        if !self.sync(awaiting_start_load, load) {
            return true;
        }
        let ev_entry = msg.get("playlist_entry_id").and_then(Value::as_u64);
        if ev_entry.is_some_and(|e| e < self.min_entry) {
            return false;
        }
        self.gated_load = 0;
        let _ = awaiting_start_load.compare_exchange(load, 0, Ordering::AcqRel, Ordering::Relaxed);
        true
    }
}

#[allow(clippy::too_many_arguments)]
async fn read_loop(
    app: AppHandle,
    mut reader: BufReader<tokio::io::ReadHalf<IpcStream>>,
    pending: Pending,
    quiet: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    conn_gen: Arc<AtomicU64>,
    my_gen: u64,
    crop_active: Arc<AtomicU64>,
    active_owner: Arc<AtomicU64>,
    loads: Arc<AtomicU64>,
    awaiting_start_load: Arc<AtomicU64>,
    buffering: Arc<AtomicBool>,
) {
    let mut filter = IpcFilter::default();
    let mut awake = NativeAwakeTracker::default();
    let mut start_gate = StartFileGate::default();
    let mut paused_for_cache = false;
    let mut seeking_now = false;
    let mut raw = Vec::with_capacity(512);
    let mut exit_err: Option<std::io::Error> = None;
    loop {
        raw.clear();
        match reader.read_until(b'\n', &mut raw).await {
            Ok(0) => break,
            Err(e) => {
                exit_err = Some(e);
                break;
            }
            Ok(_) => {}
        }
        let line = decode_ipc_line(&raw);
        let crop_on = crop_active.load(Ordering::Relaxed) != 0;
        let now = Instant::now();
        if filter.fast_skip(&line, crop_on, now) {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };

        if let Some(id) = msg.get("request_id").and_then(Value::as_u64) {
            let ok = msg.get("error").and_then(Value::as_str) == Some("success");
            if ok {
                let load_now = loads.load(Ordering::Acquire);
                start_gate.observe_reply(msg.get("data"), &awaiting_start_load, load_now);
            }
            if let Some(tx) = pending.locked().remove(&id) {
                let result = if ok {
                    Ok(msg.get("data").cloned().unwrap_or(Value::Null))
                } else {
                    Err(msg.get("error").and_then(Value::as_str).unwrap_or("error").to_owned())
                };
                let _ = tx.send(result);
            }
            continue;
        }

        // A replaced or intentionally stopped connection must never emit stale events/properties
        // (e.g. macOS's async `polar_mpv_destroy` writing `{"event":"shutdown"}` after a new
        // `mpv_load` has already updated `active_owner` and `loads`).
        if quiet.load(Ordering::Acquire) || conn_gen.load(Ordering::Acquire) != my_gen {
            break;
        }

        let owner = active_owner.load(Ordering::Acquire);
        let load = loads.load(Ordering::Acquire);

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
                if start_gate.sync(&awaiting_start_load, load) && is_file_scoped_property(name) {
                    continue;
                }
                if name == "paused-for-cache" || name == "seeking" {
                    if name == "paused-for-cache" {
                        paused_for_cache = data.and_then(Value::as_bool).unwrap_or(false);
                    } else {
                        seeking_now = data.and_then(Value::as_bool).unwrap_or(false);
                    }
                    let is_busy = paused_for_cache || seeking_now;
                    let was_busy = buffering.swap(is_busy, Ordering::AcqRel);
                    if was_busy && !is_busy {
                        app.state::<AppState>().mpv.ahead_notify.notify_one();
                    }
                }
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
                if !filter.accept_property(name, data, now) {
                    continue;
                }
                if name == "eof-reached"
                    && data.and_then(Value::as_bool) == Some(true)
                    && is_premature_eof(filter.last_time_pos, filter.last_duration)
                {
                    tracing::warn!(
                        "mpv: premature eof-reached at {:?}s / {:?}s; invalidating probe cache",
                        filter.last_time_pos,
                        filter.last_duration,
                    );
                    invalidate_active_source(&app);
                }
                if name == "pause" && app.state::<AppState>().mpv.held.load(Ordering::SeqCst) {
                    // Playing on ends the hold; the user's pause would come as a change to true, after it.
                    if data.and_then(Value::as_bool) != Some(true) {
                        app.state::<AppState>().mpv.held.store(false, Ordering::SeqCst);
                    }
                    let _ = app.emit(
                        "mpv://property",
                        json!({ "name": name, "data": data, "held": true, "owner": owner, "load": load }),
                    );
                    continue;
                }
                if let Some(on) = awake.on_property(name, data, false, owner != 0) {
                    crate::keep_awake::set_native_mpv(on);
                }
                #[cfg(target_os = "android")]
                if let Some(data) = data {
                    background::observe(name, data);
                }
                // `speed` is only observed on mobile for Now Playing; the WebView does not listen to it.
                if name == "speed" {
                    continue;
                }
                if name == "track-list" {
                    if let Some(projected) = filter.accept_tracks(data) {
                        let _ = app.emit(
                            "mpv://property",
                            json!({ "name": name, "data": projected, "owner": owner, "load": load }),
                        );
                    }
                    continue;
                }
                let _ = app.emit("mpv://property", json!({ "name": name, "data": data, "owner": owner, "load": load }));
            }
            Some(event) => {
                if event == "start-file" {
                    if !start_gate.on_start_file(&msg, &awaiting_start_load, load) {
                        continue;
                    }
                } else if start_gate.sync(&awaiting_start_load, load) && is_file_scoped_event(event) {
                    continue;
                }
                if event == "video-reconfig" && !VIDEO_PATH_PENDING.swap(true, Ordering::AcqRel) {
                    tokio::spawn(log_video_path(app.clone()));
                }
                #[cfg(target_os = "android")]
                if matches!(event, "file-loaded" | "video-reconfig") {
                    let app_clone = app.clone();
                    tokio::spawn(async move {
                        commands::sync_android_frame_rate(&app_clone.state::<AppState>().mpv).await;
                    });
                }
                if event == "end-file" && is_unexpected_end_file(&msg) && owner != 0 {
                    invalidate_active_source(&app);
                }
                if let Some(on) = awake.on_event(event, owner != 0) {
                    crate::keep_awake::set_native_mpv(on);
                }
                if matches!(event, "start-file" | "end-file") {
                    paused_for_cache = false;
                    seeking_now = false;
                    if buffering.swap(false, Ordering::AcqRel) {
                        app.state::<AppState>().mpv.ahead_notify.notify_one();
                    }
                } else if event == "playback-restart" && seeking_now {
                    seeking_now = false;
                    if !paused_for_cache && buffering.swap(false, Ordering::AcqRel) {
                        app.state::<AppState>().mpv.ahead_notify.notify_one();
                    }
                }
                filter.on_event(event);
                if should_forward_event(event, &msg, WATCH_LOG) {
                    let payload = tag_event(msg, owner, load);
                    let _ = app.emit("mpv://event", &payload);
                }
            }
            None => {}
        }
    }
    closed.store(true, Ordering::Release);
    // Only clear `conn_gen` and emit shutdown if this reader still owns the active connection generation.
    let was_active = clear_conn_gen(&conn_gen, my_gen);
    if was_active {
        buffering.store(false, Ordering::Release);
        crate::keep_awake::set_native_mpv(false);
    }
    #[cfg(target_os = "android")]
    if was_active {
        background::stopped();
    }
    // Nothing will answer now: dropping the senders fails every waiting request at once.
    pending.locked().clear();
    if was_active && !quiet.load(Ordering::Acquire) {
        let proc_status =
            app.state::<AppState>().mpv.process.locked().as_ref().and_then(|p| p.locked().try_wait().ok().flatten());
        match (&exit_err, proc_status) {
            (Some(e), Some(st)) => tracing::warn!("mpv IPC ended unexpectedly ({e}; process {st})"),
            (Some(e), None) => tracing::warn!("mpv IPC read error: {e}"),
            (None, Some(st)) => tracing::warn!("mpv exited unexpectedly ({st})"),
            (None, None) => tracing::warn!("mpv IPC closed unexpectedly"),
        }
        let owner = active_owner.load(Ordering::Acquire);
        let load = loads.load(Ordering::Acquire);
        let _ = app.emit("mpv://event", json!({ "event": "shutdown", "owner": owner, "load": load }));
    }
}

#[cfg(all(test, unix))]
fn make_test_conn(closed_init: bool) -> (Conn, tokio::net::UnixStream, Pending) {
    let (client, peer) = tokio::net::UnixStream::pair().unwrap();
    let (_reader, writer) = tokio::io::split(client);
    let child = std::process::Command::new("sleep")
        .arg("60")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pending: Pending = Arc::default();
    let conn = Conn {
        user_config: false,
        engine: Engine::Process(Arc::new(StdMutex::new(child))),
        _ipc: ipc::EndpointGuard::new(String::new()),
        writer,
        pending: pending.clone(),
        quiet: Arc::new(AtomicBool::new(false)),
        closed: Arc::new(AtomicBool::new(closed_init)),
    };
    (conn, peer, pending)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn macos_options(ca_file: Option<&std::path::Path>) -> Vec<(String, String)> {
        let extra = macos_extra_args(ca_file);
        let extra: Vec<&str> = extra.iter().map(String::as_str).collect();
        parse_mpv_options(&["--tls-verify=yes".to_owned()], &[], false, &extra)
    }

    #[test]
    fn macos_libmpv_options_pass_system_ca_file() {
        let ca = std::path::Path::new("/etc/ssl/cert.pem");
        let options = macos_options(Some(ca));
        assert!(options.contains(&("tls-ca-file".to_owned(), "/etc/ssl/cert.pem".to_owned())));
        assert!(options.contains(&("vo".to_owned(), "libmpv".to_owned())));
        assert!(options.contains(&("curl-enabled".to_owned(), "no".to_owned())));
        assert!(!macos_options(None).iter().any(|(k, _)| k == "tls-ca-file"));
    }

    #[test]
    fn start_file_gate_suppresses_stale_file_events_until_matching_entry_starts() {
        let mut gate = StartFileGate::default();
        let awaiting = AtomicU64::new(1);

        // Load 1: gated until start-file for playlist_entry_id >= 1 arrives.
        assert!(is_file_scoped_property("paused-for-cache"));
        assert!(is_file_scoped_property("seeking"));
        assert!(is_file_scoped_property("time-pos"));
        assert!(!is_file_scoped_property("pause"));
        assert!(is_file_scoped_event("end-file"));
        assert!(is_file_scoped_event("playback-restart"));
        assert!(is_file_scoped_event("file-loaded"));
        assert!(!is_file_scoped_event("shutdown"));

        assert!(gate.sync(&awaiting, 1));
        gate.observe_reply(Some(&json!({ "playlist_entry_id": 1 })), &awaiting, 1);
        assert!(gate.sync(&awaiting, 1));
        assert!(gate.on_start_file(&json!({ "event": "start-file", "playlist_entry_id": 1 }), &awaiting, 1));
        assert_eq!(awaiting.load(Ordering::Acquire), 0);
        assert!(!gate.sync(&awaiting, 1));

        // Load 2: delayed start-file for older entry 1 MUST stay gated until entry 2 starts.
        awaiting.store(2, Ordering::Release);
        assert!(gate.sync(&awaiting, 2));
        assert!(!gate.on_start_file(&json!({ "event": "start-file", "playlist_entry_id": 1 }), &awaiting, 2));
        assert_eq!(awaiting.load(Ordering::Acquire), 2);
        assert!(gate.sync(&awaiting, 2));

        gate.observe_reply(Some(&json!({ "playlist_entry_id": 2 })), &awaiting, 2);
        assert!(gate.on_start_file(&json!({ "event": "start-file", "playlist_entry_id": 2 }), &awaiting, 2));
        assert_eq!(awaiting.load(Ordering::Acquire), 0);
        assert!(!gate.sync(&awaiting, 2));

        // Load 3 (pre-0.38 mpv without playlist_entry_id): start-file still ungates cleanly.
        awaiting.store(3, Ordering::Release);
        assert!(gate.sync(&awaiting, 3));
        assert!(gate.on_start_file(&json!({ "event": "start-file" }), &awaiting, 3));
        assert_eq!(awaiting.load(Ordering::Acquire), 0);
        assert!(!gate.sync(&awaiting, 3));
    }

    #[test]
    fn ipc_filter_start_file_clears_buffering_latch() {
        let mut filter = IpcFilter::default();
        let t0 = Instant::now();
        assert!(filter.accept_property("paused-for-cache", Some(&json!(true)), t0));
        assert!(filter.buffering);
        filter.on_event("start-file");
        assert!(!filter.buffering);
        assert!(filter.accept_property("cache-buffering-state", Some(&json!(100)), t0));
        assert!(!filter.accept_property("cache-buffering-state", Some(&json!(100)), t0));
    }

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

    #[test]
    fn conn_gen_old_read_loop_cannot_clobber_newer_connection() {
        let mpv = Mpv::default();
        assert!(!mpv.is_connected());

        let gen1 = mpv.conn_seq.fetch_add(1, Ordering::Relaxed) + 1;
        mpv.conn_gen.store(gen1, Ordering::Release);
        assert!(mpv.is_connected());

        // Restart spawns gen2 before gen1's read_loop observes EOF.
        let gen2 = mpv.conn_seq.fetch_add(1, Ordering::Relaxed) + 1;
        mpv.conn_gen.store(gen2, Ordering::Release);
        assert!(mpv.is_connected());

        // Exiting gen1 reader must NOT clear gen2!
        assert!(!clear_conn_gen(&mpv.conn_gen, gen1));
        assert!(mpv.is_connected());

        // Exiting gen2 reader cleanly disconnects.
        assert!(clear_conn_gen(&mpv.conn_gen, gen2));
        assert!(!mpv.is_connected());
    }

    #[test]
    fn duration_transition_from_null_or_zero_to_positive_is_never_throttled() {
        let mut filter = IpcFilter::default();
        let t0 = Instant::now();
        filter.on_event("start-file");

        // Initial null and 0 duration updates arrive within 50 ms before real duration.
        let line_null = r#"{"event":"property-change","name":"duration","data":null}"#;
        assert!(!filter.fast_skip(line_null, false, t0));
        assert!(filter.accept_property("duration", Some(&Value::Null), t0));

        let t1 = t0 + Duration::from_millis(20);
        let line_zero = r#"{"event":"property-change","name":"duration","data":0.0}"#;
        assert!(!filter.fast_skip(line_zero, false, t1));
        assert!(filter.accept_property("duration", Some(&json!(0.0)), t1));

        // 50 ms later, real positive duration arrives: MUST NOT be throttled!
        let t2 = t0 + Duration::from_millis(50);
        let line_real = r#"{"event":"property-change","name":"duration","data":1440.0}"#;
        assert!(!filter.fast_skip(line_real, false, t2));
        assert!(filter.accept_property("duration", Some(&json!(1440.0)), t2));

        // Subsequent update 100 ms later (growing live stream) IS throttled.
        let t3 = t2 + Duration::from_millis(100);
        assert!(filter.fast_skip(line_real, false, t3));
        assert!(!filter.accept_property("duration", Some(&json!(1445.0)), t3));

        // After 1000 ms, update passes again.
        let t4 = t2 + Duration::from_millis(1001);
        assert!(!filter.fast_skip(line_real, false, t4));
        assert!(filter.accept_property("duration", Some(&json!(1446.0)), t4));

        // Next episode start-file resets the positive-duration latch.
        filter.on_event("start-file");
        let t5 = t4 + Duration::from_millis(10);
        assert!(!filter.fast_skip(line_real, false, t5));
        assert!(filter.accept_property("duration", Some(&json!(1420.0)), t5));
    }

    #[test]
    fn event_forwarding_includes_playback_restart_and_tags_owner_and_load() {
        assert!(should_forward_event("playback-restart", &json!({"event":"playback-restart"}), false));
        assert!(should_forward_event("file-loaded", &json!({"event":"file-loaded"}), false));
        assert!(should_forward_event("shutdown", &json!({"event":"shutdown"}), false));
        assert!(should_forward_event("end-file", &json!({"event":"end-file","reason":"error"}), false));
        assert!(should_forward_event("end-file", &json!({"event":"end-file","reason":"eof"}), false));
        assert!(should_forward_event("end-file", &json!({"event":"end-file","reason":"unknown"}), false));
        assert!(!should_forward_event("end-file", &json!({"event":"end-file","reason":"stop"}), false));
        assert!(!should_forward_event("end-file", &json!({"event":"end-file","reason":"redirect"}), false));
        assert!(!should_forward_event("end-file", &json!({"event":"end-file","reason":"quit"}), false));

        let tagged = tag_event(json!({"event": "playback-restart"}), 42, 7);
        assert_eq!(tagged.get("owner"), Some(&json!(42)));
        assert_eq!(tagged.get("load"), Some(&json!(7)));
        assert_eq!(tagged.get("event"), Some(&json!("playback-restart")));
    }

    #[test]
    fn premature_eof_detection_distinguishes_drops_from_real_end() {
        assert!(is_premature_eof(Some(300.0), Some(2400.0)));
        assert!(is_premature_eof(Some(2200.0), Some(2400.0))); // 200s short (> 5% = 120s)
        assert!(!is_premature_eof(Some(2350.0), Some(2400.0))); // 50s short (< 5% = 120s)
        assert!(is_premature_eof(Some(10.0), Some(100.0))); // 90s short (> 25s floor)
        assert!(!is_premature_eof(Some(80.0), Some(100.0))); // 20s short (< 25s floor)
        assert!(!is_premature_eof(Some(10.0), Some(45.0))); // short clip <= 60s
        assert!(!is_premature_eof(None, Some(2400.0)));
        assert!(!is_premature_eof(Some(100.0), None));
    }

    #[test]
    fn idle_shutdown_never_kills_owned_session() {
        assert!(should_idle_shutdown(0, 7, 7));
        assert!(!should_idle_shutdown(12345, 7, 7));
        assert!(!should_idle_shutdown(0, 8, 7));
    }

    #[test]
    fn native_awake_tracker_follows_playback_and_ownership() {
        let mut t = NativeAwakeTracker::default();
        assert_eq!(t.on_event("file-loaded", false), None); // unowned
        assert_eq!(t.on_event("file-loaded", true), Some(true));
        // Autocrop held pause does not drop keep-awake.
        assert_eq!(t.on_property("pause", Some(&json!(true)), true, true), None);
        // User pause releases keep-awake; resume re-acquires.
        assert_eq!(t.on_property("pause", Some(&json!(true)), false, true), Some(false));
        assert_eq!(t.on_property("pause", Some(&json!(false)), false, true), Some(true));
        // EOF releases keep-awake; seeking back re-acquires.
        assert_eq!(t.on_property("eof-reached", Some(&json!(true)), false, true), Some(false));
        assert_eq!(t.on_property("eof-reached", Some(&json!(false)), false, true), Some(true));
        // End-file releases keep-awake.
        assert_eq!(t.on_event("end-file", true), Some(false));
    }

    #[test]
    fn decode_ipc_line_survives_invalid_utf8_bytes() {
        let mut raw = br#"{"event":"property-change","name":"track-list","data":[{"title":""#.to_vec();
        raw.extend_from_slice(&[0xff, 0xfe, b'A']);
        raw.extend_from_slice(br#""}]}"#);
        let decoded = decode_ipc_line(&raw);
        let parsed: Value = serde_json::from_str(&decoded).expect("valid JSON after lossy UTF-8");
        assert_eq!(parsed["name"], json!("track-list"));
    }

    #[test]
    fn owner_control_blocks_stale_unmounted_player() {
        let mpv = Mpv::default();
        assert!(mpv.owns(None));
        mpv.turns.ask(Some(101));
        mpv.turns.opened(Some(101));
        mpv.set_active_owner(Some(101));
        assert!(mpv.owns(Some(101)));
        assert!(!mpv.owns(Some(99)));

        // Episode 2 takes over intent: Episode 1 immediately loses control.
        mpv.turns.ask(Some(202));
        assert!(!mpv.owns(Some(101)));
        mpv.turns.opened(Some(202));
        mpv.set_active_owner(Some(202));
        assert!(mpv.owns(Some(202)));
        assert!(!mpv.owns(Some(101)));

        // Stopping Episode 2 revokes Episode 2's control.
        mpv.turns.stopped_by(Some(202));
        mpv.clear_active_owner(Some(202));
        assert!(!mpv.owns(Some(202)));
        assert!(mpv.owns(None));
    }

    #[test]
    fn base_mpv_args_include_fast_startup_and_resilient_network_flags() {
        assert!(BASE_MPV_ARGS.contains(&"--demuxer-lavf-analyzeduration=1.5"));
        assert!(BASE_MPV_ARGS.contains(&"--demuxer-lavf-probesize=2097152"));
        assert!(BASE_MPV_ARGS.contains(&"--cache-pause-initial=no"));
        assert!(BASE_MPV_ARGS.contains(&"--network-timeout=30"));
        let stream_opt = format!("--stream-lavf-o={LAVF_RECONNECT_OPTS}");
        let demux_opt = format!("--demuxer-lavf-o={LAVF_RECONNECT_OPTS}");
        assert!(BASE_MPV_ARGS.contains(&stream_opt.as_str()));
        assert!(BASE_MPV_ARGS.contains(&demux_opt.as_str()));
        assert!(LAVF_RECONNECT_OPTS.contains("reconnect_on_http_error=%19%429,500,502,503,504"));
        assert!(LAVF_RECONNECT_OPTS.contains("reconnect_delay_max=15"));
        assert!(LAVF_RECONNECT_OPTS.contains("reconnect_delay_total_max=60"));
    }

    #[test]
    fn private_runtime_dir_is_0700_short_and_rejects_tampered_paths() {
        let base = std::env::temp_dir().join(format!("polar-test-base-{:016x}", random_u64()));
        std::fs::create_dir_all(&base).unwrap();
        let d1 = create_private_dir(&base).unwrap();
        let d2 = create_private_dir(&base).unwrap();
        assert_ne!(d1, d2);
        assert!(is_valid_private_dir(&d1));

        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let mode = std::fs::symlink_metadata(&d1).unwrap().mode() & 0o777;
            assert_eq!(mode, 0o700, "private runtime dir must be 0700");

            // Symlink pointing to a valid 0700 dir must be rejected.
            let link = base.join("symlink-dir");
            std::os::unix::fs::symlink(&d1, &link).unwrap();
            assert!(!is_valid_private_dir(&link));

            // Loosened permissions must be rejected.
            std::fs::set_permissions(&d1, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(!is_valid_private_dir(&d1));

            // Real IPC endpoint path must fit comfortably under macOS's 104-byte sun_path limit.
            let ep = ipc::endpoint("probe-999").unwrap();
            assert!(ep.len() < 103, "unix socket path too long for sun_path: {} ({})", ep.len(), ep);
            let rd = runtime_dir().unwrap();
            assert!(std::path::Path::new(&ep).starts_with(&rd));

            // Length budget: 60-byte base stays <= 97 bytes; > 60-byte $TMPDIR falls back to /tmp.
            let at_limit = PathBuf::from(format!("/{}", "a".repeat(MAX_UNIX_TMP_BASE_LEN - 1)));
            assert_eq!(at_limit.as_os_str().len(), MAX_UNIX_TMP_BASE_LEN);
            let chosen_ok = choose_runtime_base(at_limit.clone());
            assert_eq!(chosen_ok, at_limit);
            let worst_sock = chosen_ok.join("p-0123456789abcdef").join("ahead-99999.sock");
            assert!(worst_sock.as_os_str().len() <= 97, "worst-case socket path exceeds budget: {:?}", worst_sock);

            for over in [MAX_UNIX_TMP_BASE_LEN + 1, 75, 90] {
                let long_tmp = PathBuf::from(format!("/{}", "a".repeat(over - 1)));
                let fallback = choose_runtime_base(long_tmp);
                assert_eq!(fallback, PathBuf::from("/tmp"));
                let sock = fallback.join("p-0123456789abcdef").join("ahead-99999.sock");
                assert!(sock.as_os_str().len() <= 97);
            }
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn closed_conn_rejects_requests_and_write_timeout_tears_down_poisoned_conn() {
        // 1. A conn already marked `closed` must reject writes immediately.
        let mpv = Mpv::default();
        {
            let (conn, _peer, _) = make_test_conn(true);
            *mpv.conn.lock().await = Some(conn);
            mpv.conn_gen.store(1, Ordering::Release);
            let err1 = mpv.request_with_timeout(json!(["get_property", "pause"]), Duration::from_secs(1)).await;
            assert_eq!(err1.unwrap_err(), "mpv stopped");
            let err2 = mpv.request_batch(&[json!(["get_property", "pause"])]).await;
            assert_eq!(err2.unwrap_err(), "mpv stopped");
            mpv.kill();
        }

        // 2. A write_all timeout on a wedged peer must tear down the poisoned Conn immediately.
        {
            let (conn, _unreadable_peer, pending) = make_test_conn(false);
            let (waiter_tx, waiter_rx) = oneshot::channel();
            pending.locked().insert(999, waiter_tx);
            *mpv.conn.lock().await = Some(conn);
            mpv.conn_gen.store(2, Ordering::Release);

            // Exceed the Unix socket send buffer so write_all blocks until timeout.
            let huge = "x".repeat(8 * 1024 * 1024);
            let err = mpv.request_with_timeout(json!(["set_property", "title", huge]), Duration::from_millis(25)).await;
            assert_eq!(err.unwrap_err(), "mpv didn't respond");
            assert!(!mpv.is_connected(), "conn_gen must be cleared on write timeout");
            assert!(mpv.conn.lock().await.is_none(), "poisoned Conn must be removed immediately");
            assert!(waiter_rx.await.is_err(), "in-flight waiters must be failed immediately");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn teardown_disconnected_and_force_teardown_kill_lingering_conn() {
        let mpv = Mpv::default();

        // 1. Lingering Conn with conn_gen == 0 is torn down by teardown_disconnected().
        {
            let (conn, _peer, _) = make_test_conn(false);
            *mpv.conn.lock().await = Some(conn);
            mpv.conn_gen.store(0, Ordering::Release);
            mpv.awaiting_start_load.store(4, Ordering::Release);
            mpv.buffering.store(true, Ordering::Release);

            mpv.teardown_disconnected().await;
            assert!(mpv.conn.lock().await.is_none());
            assert_eq!(mpv.awaiting_start_load.load(Ordering::Acquire), 0);
            assert!(!mpv.buffering.load(Ordering::Acquire));
        }

        // 2. Healthy connected Conn is preserved by teardown_disconnected(), but killed by force_teardown().
        {
            let (conn, _peer, pending) = make_test_conn(false);
            let (waiter_tx, waiter_rx) = oneshot::channel();
            pending.locked().insert(7, waiter_tx);
            *mpv.conn.lock().await = Some(conn);
            mpv.conn_gen.store(3, Ordering::Release);
            mpv.awaiting_start_load.store(5, Ordering::Release);
            mpv.buffering.store(true, Ordering::Release);

            mpv.teardown_disconnected().await;
            assert!(mpv.conn.lock().await.is_some(), "healthy connected Conn must not be torn down");
            assert!(mpv.is_connected());

            mpv.force_teardown().await;
            assert!(mpv.conn.lock().await.is_none());
            assert!(!mpv.is_connected());
            assert_eq!(mpv.awaiting_start_load.load(Ordering::Acquire), 0);
            assert!(!mpv.buffering.load(Ordering::Acquire));
            assert!(waiter_rx.await.is_err());
        }
    }
}
