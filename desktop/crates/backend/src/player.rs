//! mpv, in a process of its own. It draws into a window of ours and is steered through a pipe, so neither
//! can take the other down. Only Windows lets another process draw there. Elsewhere mpv is a part of the app
//! (`polarity_film::inside`), and all else is the same.

use crate::backend::Backend;
use crate::bars::{self, Bars};
use crate::keep;
use crate::languages;
use crate::line;
use crate::say;
use crate::sources::Source;
use crate::timing::{Fetched, Film};
use crate::torrents::{EpisodeHint, Playing, Step};
use crate::words::t;
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use polar_app::store::{Settings, SubtitleStyle};
use polar_player::headers::{mpv_fields, playback_headers};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::task::JoinHandle;

/// Goes on with a connection that broke, up to a minute.
const RECONNECT: &str = "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,\
    reconnect_on_http_error=%19%429,500,502,503,504,reconnect_delay_max=15,reconnect_delay_total_max=60";

const ALWAYS: &[&str] = &[
    "--profile=libmpv",
    "--idle=yes",
    "--keep-open=yes",
    "--background-color=#000000",
    "--volume-max=100",
    "--ytdl=no",
    "--tls-verify=yes",
    "--network-timeout=30",
    // Both ways far enough for a few skips in the largest films.
    "--cache=yes",
    "--cache-secs=120",
    "--cache-pause-initial=no",
    "--demuxer-max-bytes=512MiB",
    "--demuxer-max-back-bytes=64MiB",
    "--demuxer-seekable-cache=yes",
    "--demuxer-hysteresis-secs=10",
    "--demuxer-lavf-analyzeduration=1.5",
    "--demuxer-lavf-probesize=2097152",
    "--sub-auto=no",
    "--audio-file-auto=no",
    "--demuxer-mkv-subtitle-preroll=yes",
    "--demuxer-mkv-subtitle-preroll-secs=2",
    "--sub-font-size=52",
];

/// How mpv shows a film in a window of ours.
const IN_A_PROCESS: &[&str] = &["--force-window=yes", "--vo=gpu-next", "--gpu-api=d3d11", "--hwdec=auto-safe"];

/// How it shows one inside the app. On Linux it doesn't know the display that the graphics card's decoder asks for, so
/// that one's frames take a way through memory.
#[cfg(any(not(windows), feature = "inside"))]
const IN_THE_APP: &[&str] =
    &["--vo=libmpv", if cfg!(target_os = "linux") { "--hwdec=auto-copy-safe" } else { "--hwdec=auto-safe" }];

/// The font of subtitles until somebody chooses another one.
pub const FONT: &str = if cfg!(windows) {
    "Segoe UI Semibold"
} else if cfg!(target_os = "macos") {
    "Helvetica Neue"
} else {
    "sans-serif"
};

/// A font for people with dyslexia, which no system has. mpv gets it as files.
pub const DYSLEXIC: &str = "OpenDyslexic";
pub const DYSLEXIC_FILES: [(&str, &[u8]); 2] = [
    ("OpenDyslexic-Regular.otf", include_bytes!("../../../../src-tauri/fonts/OpenDyslexic-Regular.otf")),
    ("OpenDyslexic-Bold.otf", include_bytes!("../../../../src-tauri/fonts/OpenDyslexic-Bold.otf")),
];

/// What a folder for the user's own mpv begins with, so that they know what it is.
const OWN_CONF: &str = "\
# Polarity reads this file, and input.conf, scripts/ and shaders/ in this folder, while
# Settings > Playback > \"Use my own mpv settings\" is on. A change counts from the next film.
#
# What Polarity decides itself goes before this file: the window, the controls and the cache.
# Shaders go into shaders/ and are named here, such as
#   glsl-shaders=~~/shaders/your-shader.glsl
";

/// What only newer versions know. An option mpv doesn't know ends it.
const NEWER: &[&str] = &[
    "--target-colorspace-hint=auto",
    "--curl-enabled=no",
    "--load-stats-overlay=no",
    "--load-console=no",
    "--load-select=no",
    "--load-commands=no",
    "--load-positioning=no",
    "--load-auto-profiles=no",
];

/// Tells the library in mpv who looks at the film (`polarity_film::VARIABLE`).
const FILM: &str = "POLARITY_FILM";

const MIB: u64 = 1024 * 1024;
const LOCAL_FORWARD_BYTES: u64 = 32 * MIB;
const LOCAL_BACK_BYTES: u64 = 16 * MIB;
const STREAM_FORWARD_BYTES: u64 = 512 * MIB;
const STREAM_BACK_DEFAULT_BYTES: u64 = 64 * MIB;
const STREAM_BACK_MIN_BYTES: u64 = 24 * MIB;
const STREAM_BACK_MAX_BYTES: u64 = 256 * MIB;
const BACK_BUFFER_SECS: f64 = 30.0;

const WATCHED: &[&str] = &[
    "time-pos",
    "duration",
    "file-size",
    "pause",
    "paused-for-cache",
    "demuxer-cache-time",
    "eof-reached",
    "track-list",
    "chapter-list",
    "frame-drop-count",
    "container-fps",
];

/// Adaptive backward demuxer buffer for a remote/torrent stream (~30s at average bitrate),
/// clamped to 24..=256 MiB, falling back to 64 MiB when duration or file size is unknown.
fn adaptive_back_bytes(file_size: Option<u64>, duration: f64) -> u64 {
    let Some(size) = file_size.filter(|&size| size > 0) else {
        return STREAM_BACK_DEFAULT_BYTES;
    };
    if !duration.is_finite() || duration <= 0.0 {
        return STREAM_BACK_DEFAULT_BYTES;
    }
    let target = (size as f64 / duration) * BACK_BUFFER_SECS;
    if !target.is_finite() {
        return STREAM_BACK_DEFAULT_BYTES;
    }
    target.round().clamp(STREAM_BACK_MIN_BYTES as f64, STREAM_BACK_MAX_BYTES as f64) as u64
}

/// What a receiver can decode itself.
const PASSED: &str = polar_player::tune::PASSTHROUGH_CODECS;
/// Makes voices louder. With more than two channels they have one of their own, which is where all of them
/// find their place, also those that a film doesn't have.
const VOICES: &str = "lavfi=[pan=5.1|FL=0.7*FL|FR=0.7*FR|FC=1.4*FC|LFE=0.7*LFE|BL=0.5*BL+0.5*SL|BR=0.5*BR+0.5*SR,\
    alimiter=limit=0.95:level=0]";
const VOICES_IN_STEREO: &str = "lavfi=[highpass=f=100,equalizer=f=2500:t=q:w=1.2:g=4,alimiter=limit=0.95:level=0]";

/// So many pictures left out in so many seconds of a film are more than a hiccup. After a skip it takes
/// a moment until they count.
const BEHIND: (i64, f64) = (20, 5.0);
const SETTLES: f64 = 2.0;

/// How long mpv may take to open its pipe.
const PATIENCE: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind {
    Sound,
    Subtitles,
}

/// A language of sound or subtitles that can be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub id: i64,
    pub kind: TrackKind,
    pub language: Option<String>,
    /// What to call it, such as `English`.
    pub name: String,
    /// What sets it apart from others of its language.
    pub about: Option<String>,
    pub is_on: bool,
    /// It is on above the picture, beside another one below.
    pub is_second: bool,
    pub channels: Option<i64>,
    /// It came from an add-on.
    pub is_added: bool,
}

/// Parts of an episode that can be left out, from one second to another.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Segments {
    pub recap: Option<(f64, f64)>,
    pub intro: Option<(f64, f64)>,
    pub outro: Option<(f64, f64)>,
}

impl From<polar_app::introdb::Segments> for Segments {
    fn from(found: polar_app::introdb::Segments) -> Self {
        let part = |span: Option<polar_app::introdb::Span>| span.map(|span| (span.start, span.end));
        Self { recap: part(found.recap), intro: part(found.intro), outro: part(found.outro) }
    }
}

impl Segments {
    /// What the chapters of a film of this length say. Only parts that are as long as such a part can be count, as a
    /// first chapter may be called `Intro` as well.
    pub fn of_chapters(chapters: &[Chapter], length: f64) -> Self {
        let mut found = Self::default();
        let ends = chapters.iter().skip(1).map(|next| next.at).chain([length]);
        for (chapter, end) in chapters.iter().zip(ends) {
            let Some(name) = chapter.name.as_ref().map(|name| name.to_lowercase()) else { continue };
            let is_one_of = |names: &[&str]| {
                names.iter().any(|own| {
                    name.strip_prefix(own).is_some_and(|rest| !rest.starts_with(|next: char| next.is_alphanumeric()))
                })
            };
            let (part, long) = (Some((chapter.at, end)), end - chapter.at);
            let is_early = chapter.at < 0.5 * length;
            if is_one_of(&["credits", "end credits", "closing credits", "ending", "ed", "outro"]) {
                found.outro = found.outro.or(part.filter(|_| chapter.at > 0.75 * length));
            } else if is_one_of(&["recap", "previously"]) {
                found.recap = found.recap.or(part.filter(|_| is_early && (10.0..300.0).contains(&long)));
            } else if is_one_of(&["intro", "opening", "op", "main title", "main titles", "title sequence"]) {
                found.intro = found.intro.or(part.filter(|_| is_early && (15.0..160.0).contains(&long)));
            }
        }
        found
    }

    /// These, and what is missing from others.
    pub fn or(self, other: Self) -> Self {
        Self { recap: self.recap.or(other.recap), intro: self.intro.or(other.intro), outro: self.outro.or(other.outro) }
    }
}

/// A part of a film.
#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    /// Where it begins, in seconds.
    pub at: f64,
    pub name: Option<String>,
}

/// What a chapter is called, if that says more than which one it is. Many are only `Chapter 7` or a time.
fn name_of_chapter(title: &str) -> Option<String> {
    let title = title.trim();
    let first = title.split_whitespace().next()?.trim_end_matches(|letter: char| !letter.is_alphabetic());
    let rest = title[first.len()..].trim_matches(|letter: char| !letter.is_alphabetic());
    let counts = ["chapter", "kapitel", "chapitre", "capítulo", "capitulo", "capitolo", "hoofdstuk", "глава"];
    let says_more = if counts.contains(&first.to_lowercase().as_str()) { rest } else { title };
    says_more.contains(|letter: char| letter.is_alphabetic()).then(|| says_more.to_owned())
}

/// What mpv tells.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// There is a picture, the first one or the first after a skip.
    Shown,
    Position(f64),
    Length(f64),
    /// Until when the film is there already.
    Loaded(f64),
    Paused(bool),
    /// It stands still because the rest of the film is not there yet.
    Waiting(bool),
    Tracks(Vec<Track>),
    Chapters(Vec<Chapter>),
    /// How many pictures it has in a second.
    Rate(f64),
    /// The graphics chip can't draw the film as fast as it goes.
    Behind,
    /// The film is over.
    Ended,
    /// The connection ended long before the film did.
    Dropped,
    Failed(String),
    /// mpv itself is gone.
    Gone,
}

/// Everything mpv needs to play a source. A torrent goes on for as long as this is kept.
pub struct Ready {
    pub film: Film,
    torrent: Option<Playing>,
}

impl Ready {
    pub fn is_torrent(&self) -> bool {
        self.torrent.is_some()
    }

    /// Whether all of it is on this computer.
    pub fn is_file(&self) -> bool {
        self.film.is_file
    }
}

impl Backend {
    /// Checks a link, or begins to fetch a torrent.
    pub fn prepare(
        self: &Arc<Self>,
        source: &Source,
        episode: Option<EpisodeHint>,
        tell: impl Fn(Step) + Send + Sync + 'static,
    ) -> JoinHandle<Result<Ready, String>> {
        let (backend, stream, file) = (self.clone(), source.stream.clone(), source.file.clone());
        self.spawn(async move {
            if let Some(file) = file {
                if !tokio::fs::metadata(&file).await.is_ok_and(|about| about.is_file()) {
                    return Err(t("This file is not there any more.").into());
                }
                let url = file.to_str().ok_or(t("The name of this file can't be read."))?.to_owned();
                return Ok(Ready { film: Film::new(url, Vec::new(), true), torrent: None });
            }
            if stream.info_hash.is_some() {
                let playing = backend.torrents.open(&stream, episode, tell).await?;
                return Ok(Ready { film: Film::new(playing.url.clone(), Vec::new(), false), torrent: Some(playing) });
            }
            let url = stream.url.as_deref().ok_or(t("This source can't be played here."))?;
            let asked = asked_headers(&stream);
            let url = backend.core.probe_stream(url, &asked, None, false).await.map_err(|error| error.to_string())?;
            if !polar_player::allow::is_web_url(&url) {
                return Err(t("This source leads away from the web.").into());
            }
            Ok(Ready { film: Film::new(url, mpv_fields(&playback_headers(&asked)), false), torrent: None })
        })
    }
}

/// What an add-on wants to be sent along with its link.
pub(crate) fn asked_headers(stream: &polar_addon::Stream) -> HashMap<String, String> {
    let hints = stream.behavior_hints.as_ref().and_then(|hints| hints.pointer("/proxyHeaders/request")?.as_object());
    let told = hints.into_iter().flatten();
    told.filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned()))).collect()
}

/// Whether the installed mpv accepted `NEWER` flags. Only cleared after a fallback launch succeeds.
static NEWER_OK: AtomicBool = AtomicBool::new(true);

fn cached_program() -> &'static Mutex<Option<PathBuf>> {
    static PROGRAM: std::sync::OnceLock<Mutex<Option<PathBuf>>> = std::sync::OnceLock::new();
    PROGRAM.get_or_init(|| Mutex::new(None))
}

/// Where mpv is: beside this app, on the path, or where it is usually installed.
pub fn program() -> Option<PathBuf> {
    {
        let guard = cached_program().lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(path) = guard.as_ref()
            && path.is_file()
        {
            return Some(path.clone());
        }
    }
    let name = if cfg!(windows) { "mpv.exe" } else { "mpv" };
    let beside = std::env::current_exe().ok().and_then(|app| Some(app.parent()?.join(name)));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let on_path = std::env::split_paths(&path).map(|folder| folder.join(name));
    let programs = ["LOCALAPPDATA", "ProgramFiles"].into_iter().filter_map(std::env::var_os).map(PathBuf::from);
    let installed = programs
        .flat_map(|root| ["Polarity", "MPV Player", "mpv", "Programs/mpv"].map(|own| root.join(own).join(name)));
    let found = beside.into_iter().chain(installed).chain(on_path).find(|file| file.is_file());
    if let Some(ref found) = found {
        *cached_program().lock().unwrap_or_else(PoisonError::into_inner) = Some(found.clone());
    } else {
        *cached_program().lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
    found
}

/// Colours as mpv writes them, with how much of them is seen first.
fn color(hex: &str, percent: u32) -> String {
    let digits = hex.trim_start_matches('#');
    let digits =
        if digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit()) { digits } else { "FFFFFF" };
    format!("#{:02X}{digits}", percent.min(100) * 255 / 100)
}

/// How subtitles look, as options of mpv.
fn look(style: &SubtitleStyle) -> Vec<(&'static str, String)> {
    let outline = match style.outline.as_str() {
        "none" => 0.0,
        "medium" => 2.6,
        "thick" => 3.8,
        _ => 1.6,
    };
    let is_boxed = style.background > 0;
    let from_file = style.font_from_subtitles.unwrap_or(true);
    vec![
        ("sub-font", if from_file || style.font.is_empty() { FONT.into() } else { style.font.clone() }),
        ("sub-ass-override", if from_file { "scale" } else { "force" }.into()),
        ("sub-scale", format!("{:.2}", f64::from(style.size) / 100.0)),
        ("sub-pos", format!("{}", 100 - style.raise.min(90))),
        ("sub-color", color(&style.color, style.opacity)),
        ("sub-border-color", color(&style.outline_color, style.opacity)),
        ("sub-border-size", format!("{outline}")),
        ("sub-shadow-offset", if outline == 0.0 && !is_boxed { "0" } else { "1" }.into()),
        ("sub-back-color", color("#000000", if is_boxed { style.background } else { 70 })),
        ("sub-border-style", if is_boxed { "background-box" } else { "outline-and-shadow" }.into()),
    ]
}

/// `own` is the folder with what the user wrote for mpv. What is here goes before that.
fn arguments(
    pipe: &str,
    window: Option<isize>,
    settings: &Settings,
    shaders: &Path,
    own: Option<&Path>,
) -> Vec<String> {
    let mut all: Vec<String> = ALWAYS.iter().map(|&argument| argument.to_owned()).collect();
    match own {
        Some(own) => all.extend(["--config=yes".to_owned(), format!("--config-dir={}", own.display())]),
        None => all.push("--config=no".to_owned()),
    }
    all.push(format!("--input-ipc-server={pipe}"));
    all.push(format!("--stream-lavf-o={RECONNECT}"));
    all.push(format!("--demuxer-lavf-o={RECONNECT}"));
    all.push(format!("--gpu-shader-cache-dir={}", shaders.display()));
    all.extend(window.filter(|window| *window != INSIDE).map(|window| format!("--wid={window}")));
    all.extend(look(&settings.subtitle_style).into_iter().map(|(name, value)| format!("--{name}={value}")));
    let code = |language: &str| language.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-');
    if !settings.audio_language.is_empty() && code(&settings.audio_language) {
        all.push(format!("--alang={}", settings.audio_language));
    }
    if settings.subtitle_language.is_empty() {
        all.push("--sid=no".into());
    } else if code(&settings.subtitle_language) {
        all.push(format!("--slang={}", settings.subtitle_language));
        // Those that only translate what is foreign in a film are still shown.
        let matching = if settings.subtitle_mode == "foreign" { "forced" } else { "yes" };
        all.push(format!("--subs-with-matching-audio={matching}"));
    }
    all
}

/// The folder with the font this app has itself, if that is the one somebody wants.
fn own_fonts(style: &SubtitleStyle, cache: &Path) -> Option<PathBuf> {
    if style.font != DYSLEXIC || style.font_from_subtitles.unwrap_or(true) {
        return None;
    }
    let folder = cache.join("fonts");
    std::fs::create_dir_all(&folder).ok()?;
    for (name, bytes) in DYSLEXIC_FILES {
        let file = folder.join(name);
        if file.metadata().is_ok_and(|known| known.len() == bytes.len() as u64) {
            continue;
        }
        if let Err(error) = keep::write(&file, bytes) {
            tracing::warn!("mpv does not get a font: {error}");
        }
    }
    Some(folder)
}

impl Backend {
    /// The folder for what the user writes for mpv, with a first file that says so.
    pub fn own_mpv(&self) -> std::io::Result<PathBuf> {
        let folder = &self.folders.mpv;
        std::fs::create_dir_all(folder.join("shaders"))?;
        let first = folder.join("mpv.conf");
        if !first.exists() {
            std::fs::write(first, OWN_CONF)?;
        }
        Ok(folder.clone())
    }
}

/// Ends with this app, however that ends.
#[cfg(windows)]
fn tie(child: &Child) -> windows::core::Result<()> {
    use std::os::windows::io::AsRawHandle as _;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    let job = JOB.get_or_init(|| {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: The job is new, and Windows only reads the limits during the call.
        unsafe {
            let job = CreateJobObjectW(None, None).ok()?;
            let size = size_of_val(&limits) as u32;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size).ok()?;
            Some(job.0 as usize)
        }
    });
    let Some(job) = job else { return Ok(()) };
    // SAFETY: The job stays open for as long as this app runs, and the process is one of ours.
    unsafe { AssignProcessToJobObject(HANDLE(*job as *mut _), HANDLE(child.as_raw_handle())) }
}

/// Starts mpv. `waits` if everything else on the computer is more urgent.
pub(crate) fn launch(
    program: &Path,
    arguments: &[String],
    newer: &[&str],
    film: Option<&str>,
    waits: bool,
) -> std::io::Result<Child> {
    let mut command = Command::new(program);
    command.envs(film.map(|film| (FILM, film)));
    command.args(arguments).args(newer).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};
        let calm = if waits { BELOW_NORMAL_PRIORITY_CLASS.0 } else { 0 };
        command.creation_flags(CREATE_NO_WINDOW.0 | calm);
    }
    #[cfg(not(windows))]
    let _ = waits;
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            if error.kind() == std::io::ErrorKind::NotFound {
                *cached_program().lock().unwrap_or_else(PoisonError::into_inner) = None;
            }
            return Err(error);
        }
    };
    #[cfg(windows)]
    if let Err(error) = tie(&child) {
        tracing::warn!("mpv might outlive the app: {error}");
    }
    Ok(child)
}

pub(crate) type Process = Arc<Mutex<Option<Child>>>;

/// Waits until mpv listens. `None` if it ended before it did or `stopping` was set. One without a process can't end.
pub(crate) async fn connect(
    process: Option<&Process>,
    stopping: &AtomicBool,
    pipe: &str,
) -> std::io::Result<Option<line::Connection>> {
    let begun = Instant::now();
    let mut delay = Duration::from_millis(5);
    loop {
        if stopping.load(Ordering::Acquire) {
            return Ok(None);
        }
        match line::connect(pipe).await {
            Ok(connection) => return Ok(Some(connection)),
            Err(error) if begun.elapsed() > PATIENCE => return Err(error),
            Err(_) => {}
        }
        let ended =
            process.is_some_and(|process| match process.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
                Some(child) => child.try_wait().map_or(true, |ended| ended.is_some()),
                None => true,
            });
        if ended {
            return Ok(None);
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(Duration::from_millis(50));
    }
}

/// In the place of a window: mpv is a part of the app.
pub const INSIDE: isize = 0;

/// An mpv that runs. It ends with this.
pub struct Player {
    orders: UnboundedSender<Value>,
    process: Process,
    stopping: Arc<AtomicBool>,
    runtime: tokio::runtime::Handle,
    bars: Arc<Mutex<Bars>>,
    bars_on: Arc<AtomicBool>,
    is_local: Arc<AtomicBool>,
    #[cfg(any(not(windows), feature = "inside"))]
    core: Option<Arc<polarity_film::inside::Core>>,
}

impl Drop for Player {
    fn drop(&mut self) {
        // The last one that has it waits until mpv has ended.
        #[cfg(any(not(windows), feature = "inside"))]
        if let Some(core) = self.core.take() {
            self.runtime.spawn_blocking(move || drop(core));
        }
        self.stopping.store(true, Ordering::Release);
        if let Some(mut child) = self.process.lock().unwrap_or_else(PoisonError::into_inner).take() {
            child.kill().ok();
            self.runtime.spawn_blocking(move || child.wait());
        }
    }
}

/// What is said when there is no mpv. Everywhere but on Linux it comes with the app.
pub fn missing() -> String {
    let missing = t("mpv, which plays the films, was not found on this computer.");
    if !cfg!(target_os = "linux") {
        return missing.to_owned();
    }
    let system = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    format!("{missing} {}", say!("Install the package {}, then play it again.", package(&system)))
}

/// What the package with libmpv is called by a Linux that says `system` about itself.
fn package(system: &str) -> &'static str {
    let of = |name: &str| {
        let value = system.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('='));
        value.unwrap_or_default().trim_matches('"')
    };
    let families = [of("ID"), of("ID_LIKE")].join(" ");
    let is_like = |names: &[&str]| families.split(' ').any(|family| names.contains(&family));
    if of("UBUNTU_CODENAME") == "jammy" {
        "libmpv1"
    } else if is_like(&["debian", "ubuntu", "suse", "opensuse"]) {
        "libmpv2"
    } else if is_like(&["fedora", "rhel"]) {
        "mpv-libs"
    } else {
        "mpv"
    }
}

impl Player {
    /// Starts mpv inside a window, or inside the app. Orders can be given at once. `plugin` is a library mpv
    /// loads, and what that has to know.
    pub fn start(
        backend: &Backend,
        window: Option<isize>,
        plugin: Option<(PathBuf, String)>,
        is_anime: bool,
    ) -> anyhow::Result<(Self, UnboundedReceiver<News>)> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let pipe = line::name(&format!("polarity-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let settings = languages::suited(backend.core.settings(), is_anime);
        let shaders = backend.folders.cache.join("shaders");
        let memory = backend.memory();
        let own = memory.has_own_mpv.then_some(backend.folders.mpv.as_path()).filter(|own| own.is_dir());
        let mut arguments = arguments(&pipe, window, &settings, &shaders, own);
        if let Some(fonts) = own_fonts(&settings.subtitle_style, &backend.folders.cache) {
            arguments.push(format!("--sub-fonts-dir={}", fonts.display()));
        }
        if window.is_none() {
            arguments.extend(["--vo=null".into(), "--ao=null".into(), "--force-window=no".into()]);
        }
        #[cfg(any(not(windows), feature = "inside"))]
        if window == Some(INSIDE) {
            arguments.extend(IN_THE_APP.iter().map(|&argument| argument.to_owned()));
        }
        if window.is_some_and(|window| window != INSIDE) {
            arguments.extend(IN_A_PROCESS.iter().map(|&argument| argument.to_owned()));
        }
        if memory.passes_sound {
            arguments.push(format!("--audio-spdif={PASSED}"));
        }
        if memory.spares_graphics {
            arguments.push("--hwdec=no".into());
        }
        let told_film = plugin.map(|(library, name)| {
            arguments.push(format!("--script={}", library.display()));
            name
        });
        let use_newer = NEWER_OK.load(Ordering::Relaxed);
        // The first of them hands HDR on to the screen.
        let newer = if memory.flattens_hdr { &NEWER[1..] } else { NEWER };
        if memory.flattens_hdr {
            arguments.push("--target-colorspace-hint=no".into());
        }
        let initial_newer: &[&str] = if use_newer { newer } else { &[] };
        #[cfg(any(not(windows), feature = "inside"))]
        let core = if window == Some(INSIDE) {
            arguments.extend(initial_newer.iter().map(|&argument| argument.to_owned()));
            Some(polarity_film::inside::Core::new(&arguments, |unknown| tracing::info!("mpv leaves out {unknown}"))?)
        } else {
            None
        };
        let program = program()
            .or_else(|| (window == Some(INSIDE)).then(PathBuf::new))
            .ok_or_else(|| anyhow::anyhow!("mpv is not installed."))?;
        let child = if window == Some(INSIDE) {
            None
        } else {
            Some(launch(&program, &arguments, initial_newer, told_film.as_deref(), false)?)
        };
        let has_process = child.is_some();
        let process: Process = Arc::new(Mutex::new(child));
        let stopping = Arc::new(AtomicBool::new(false));
        let (orders, taken) = unbounded();
        let (told, news) = unbounded();
        let own = process.clone();
        let own_stopping = stopping.clone();
        let runtime = backend.runtime.handle().clone();
        let (bars, answers) = (Arc::<Mutex<Bars>>::default(), orders.clone());
        let bars_on = Arc::new(AtomicBool::new(false));
        let is_local = Arc::new(AtomicBool::new(false));
        let (cut, cut_on, local_flag) = (bars.clone(), bars_on.clone(), is_local.clone());
        backend.spawn(async move {
            let mut connection = connect(has_process.then_some(&own), &own_stopping, &pipe).await;
            let old =
                (has_process && use_newer && matches!(connection, Ok(None)) && !own_stopping.load(Ordering::Acquire))
                    .then(|| own.lock().unwrap_or_else(PoisonError::into_inner).take())
                    .flatten();
            if let Some(mut old) = old {
                // Reap the exited child before replacing it.
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = old.wait();
                })
                .await;
                if own_stopping.load(Ordering::Acquire) {
                    told.unbounded_send(News::Gone).ok();
                    return;
                }
                // An older one may not know all that was asked.
                match launch(&program, &arguments, &[], told_film.as_deref(), false) {
                    Ok(child) => {
                        let stopped = {
                            let mut guard = own.lock().unwrap_or_else(PoisonError::into_inner);
                            if own_stopping.load(Ordering::Acquire) {
                                Some(child)
                            } else {
                                *guard = Some(child);
                                None
                            }
                        };
                        if let Some(mut child) = stopped {
                            child.kill().ok();
                            let _ = tokio::task::spawn_blocking(move || {
                                let _ = child.wait();
                            })
                            .await;
                            told.unbounded_send(News::Gone).ok();
                            return;
                        }
                        connection = connect(Some(&own), &own_stopping, &pipe).await;
                        if matches!(connection, Ok(Some(_))) {
                            NEWER_OK.store(false, Ordering::Release);
                        }
                    }
                    Err(error) => tracing::error!("mpv did not start again: {error}"),
                }
            }
            match connection {
                Ok(Some(connection)) => serve(connection, taken, &told, &cut, &cut_on, &local_flag, answers).await,
                Ok(None) if !own_stopping.load(Ordering::Acquire) => tracing::error!("mpv ended before it listened"),
                Ok(None) => {}
                Err(error) => tracing::error!("mpv does not listen: {error}"),
            }
            told.unbounded_send(News::Gone).ok();
        });
        let player = Self {
            orders,
            process,
            stopping,
            runtime,
            bars,
            bars_on,
            is_local,
            #[cfg(any(not(windows), feature = "inside"))]
            core,
        };
        Ok((player, news))
    }

    /// The mpv inside the app, whose film the app has to draw.
    #[cfg(any(not(windows), feature = "inside"))]
    pub fn core(&self) -> Option<Arc<polarity_film::inside::Core>> {
        self.core.clone()
    }

    fn order(&self, command: Value) {
        self.orders.unbounded_send(command).ok();
    }

    pub fn set(&self, property: &str, value: impl Into<Value>) {
        self.order(json!(["set_property", property, value.into()]));
    }

    /// Plays something instead of what plays now.
    pub fn play(&self, ready: &Ready, from: Option<f64>) {
        let Film { url, headers, is_file, .. } = &ready.film;
        self.is_local.store(*is_file, Ordering::Release);
        if *is_file {
            self.set("demuxer-max-bytes", LOCAL_FORWARD_BYTES);
            self.set("demuxer-max-back-bytes", LOCAL_BACK_BYTES);
        } else {
            self.set("demuxer-max-bytes", STREAM_FORWARD_BYTES);
            self.set("demuxer-max-back-bytes", STREAM_BACK_DEFAULT_BYTES);
        }
        self.set("http-header-fields", headers.clone());
        self.set("pause", false);
        // Its number says nothing about the next film.
        self.choose_second(None);
        let start = from.filter(|from| *from > 1.0).map_or("none".to_owned(), |from| format!("{from:.2}"));
        // Subtitles with the name of a file lie beside it.
        let beside = if *is_file { "exact" } else { "no" };
        let options = json!({ "start": start, "sub-auto": beside });
        self.order(json!({ "name": "loadfile", "url": url, "flags": "replace", "options": options }));
    }

    /// Goes to a time. Exactly there, or to the nearest picture that is quick to show.
    pub fn seek(&self, to: f64, is_exact: bool) {
        self.order(json!(["seek", to, if is_exact { "absolute+exact" } else { "absolute+keyframes" }]));
    }

    /// Draws with less care, for computers that can't keep up.
    pub fn hurry(&self) {
        self.order(json!(["apply-profile", "fast"]));
    }

    /// Ends what plays, and waits for something else.
    pub fn stop(&self) {
        self.order(json!(["stop"]));
    }

    /// Changes to another track, or to none.
    pub fn choose(&self, kind: TrackKind, id: Option<i64>) {
        let property = match kind {
            TrackKind::Sound => "aid",
            TrackKind::Subtitles => "sid",
        };
        self.set(property, id.map_or(json!("no"), Value::from));
    }

    /// Shows other subtitles above the picture as well, or none.
    pub fn choose_second(&self, id: Option<i64>) {
        self.set("secondary-sid", id.map_or(json!("no"), Value::from));
    }

    /// Makes voices louder in a film with so many `channels`, or leaves the sound as it is.
    pub fn lift_voices(&self, channels: Option<i64>) {
        let filter = channels.map_or("", |channels| if channels > 2 { VOICES } else { VOICES_IN_STEREO });
        self.order(json!(["af", "set", filter]));
    }

    /// Cuts black bars that are part of the picture, as far as the window has room for more of it.
    pub fn cut_bars(&self, is_on: bool) {
        self.bars_on.store(is_on, Ordering::Release);
        let orders = self.bars.lock().unwrap_or_else(PoisonError::into_inner).turn(is_on);
        orders.into_iter().for_each(|order| self.order(order));
    }

    /// Shows each picture exactly as long as the others, for screens that go well with the film.
    pub fn keep_pace(&self, is_on: bool) {
        self.set("video-sync", if is_on { "display-resample" } else { "audio" });
    }

    /// Adds those that were fetched for the film.
    pub fn add_subtitles(&self, fetched: &Fetched, language: &str) {
        let name = if fetched.is_timed { t("Timed to this film").into() } else { languages::name_of(language) };
        self.order(json!(["sub-add", fetched.path.to_string_lossy(), "select", name, language]));
    }

    pub fn add_subtitle_file(&self, path: &Path) {
        self.order(json!(["sub-add", path.to_string_lossy(), "select"]));
    }
}

#[derive(Serialize)]
struct ObserveCommand<'a> {
    command: (&'static str, usize, &'a str),
}

#[derive(Serialize)]
struct CommandLine<'a> {
    command: &'a Value,
}

#[derive(Default)]
enum IpcData {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Uint(u64),
    Float(f64),
    Json(Value),
}

impl IpcData {
    fn as_f64(&self) -> Option<f64> {
        match *self {
            Self::Float(v) => Some(v),
            Self::Int(v) => Some(v as f64),
            Self::Uint(v) => Some(v as f64),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Int(v) => Some(v),
            Self::Uint(v) => i64::try_from(v).ok(),
            _ => None,
        }
    }

    fn as_u64(&self) -> Option<u64> {
        match *self {
            Self::Uint(v) => Some(v),
            Self::Int(v) => u64::try_from(v).ok(),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Bool(v) => Some(v),
            _ => None,
        }
    }

    fn as_value(&self) -> &Value {
        match self {
            Self::Json(v) => v,
            _ => &Value::Null,
        }
    }
}

impl<'de> Deserialize<'de> for IpcData {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DataVisitor;

        impl<'de> serde::de::Visitor<'de> for DataVisitor {
            type Value = IpcData;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("mpv IPC property data")
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(IpcData::Null)
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(IpcData::Null)
            }

            fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
                Ok(IpcData::Bool(v))
            }

            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(IpcData::Int(v))
            }

            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
                Ok(IpcData::Uint(v))
            }

            fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
                Ok(IpcData::Float(v))
            }

            fn visit_str<E>(self, _v: &str) -> Result<Self::Value, E> {
                Ok(IpcData::Null)
            }

            fn visit_string<E>(self, _v: String) -> Result<Self::Value, E> {
                Ok(IpcData::Null)
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                Value::deserialize(serde::de::value::SeqAccessDeserializer::new(seq)).map(IpcData::Json)
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                Value::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(IpcData::Json)
            }
        }

        deserializer.deserialize_any(DataVisitor)
    }
}

#[derive(Deserialize)]
struct IpcMessage<'a> {
    #[serde(borrow)]
    event: Option<Cow<'a, str>>,
    #[serde(borrow)]
    name: Option<Cow<'a, str>>,
    #[serde(borrow)]
    reason: Option<Cow<'a, str>>,
    #[serde(borrow)]
    file_error: Option<Cow<'a, str>>,
    #[serde(borrow)]
    error: Option<Cow<'a, str>>,
    #[serde(default)]
    data: IpcData,
}

/// Passes orders on, and tells what mpv answers, until one side is gone.
async fn serve(
    connection: line::Connection,
    mut orders: UnboundedReceiver<Value>,
    told: &UnboundedSender<News>,
    bars: &Mutex<Bars>,
    bars_on: &AtomicBool,
    is_local: &AtomicBool,
    answers: UnboundedSender<Value>,
) {
    let (reader, mut writer) = tokio::io::split(connection);
    let write = async {
        let mut buf = Vec::with_capacity(1024);
        for (index, name) in bars::WATCHED.iter().chain(WATCHED).enumerate() {
            serde_json::to_writer(&mut buf, &ObserveCommand { command: ("observe_property", index + 1, name) })?;
            buf.push(b'\n');
        }
        writer.write_all(&buf).await?;
        while let Some(command) = orders.next().await {
            buf.clear();
            serde_json::to_writer(&mut buf, &CommandLine { command: &command })?;
            buf.push(b'\n');
            writer.write_all(&buf).await?;
        }
        std::io::Result::Ok(())
    };
    let read = async {
        let mut lines = BufReader::new(reader);
        let (mut line, mut listener) = (Vec::new(), Listener::default());
        while lines.read_until(b'\n', &mut line).await? > 0 {
            if let Ok(message) = serde_json::from_slice::<IpcMessage<'_>>(&line) {
                let event = message.event.as_deref();
                let name = message.name.as_deref();
                if let Some(event) = event {
                    let needs_bars = match event {
                        "start-file" => true,
                        "property-change" => match name {
                            Some("video-params" | "osd-dimensions" | "panscan") => true,
                            Some("vf-metadata/autocrop" | "time-pos") => bars_on.load(Ordering::Relaxed),
                            _ => false,
                        },
                        _ => false,
                    };
                    if needs_bars
                        && let Some(order) = about_bars(
                            event,
                            name,
                            message.data.as_value(),
                            &mut bars.lock().unwrap_or_else(PoisonError::into_inner),
                        )
                    {
                        answers.unbounded_send(order).ok();
                    }
                }
                let news = listener.hear_ipc(&message);
                if let Some(back_bytes) = listener.take_adaptive_back_buffer(is_local.load(Ordering::Acquire)) {
                    answers.unbounded_send(json!(["set_property", "demuxer-max-back-bytes", back_bytes])).ok();
                }
                if let Some(news) = news
                    && told.unbounded_send(news).is_err()
                {
                    break;
                }
            }
            line.clear();
        }
        std::io::Result::Ok(())
    };
    let ended = tokio::select! { ended = write => ended, ended = read => ended };
    if let Err(error) = ended {
        tracing::debug!("the pipe to mpv closed: {error}");
    }
}

/// Lets `bars` hear a message.
fn about_bars(event: &str, name: Option<&str>, data: &Value, bars: &mut Bars) -> Option<Value> {
    match event {
        "start-file" => {
            bars.another_film();
            None
        }
        "property-change" => bars.hear(name?, data),
        _ => None,
    }
}

/// Makes news of mpv's messages.
#[derive(Default)]
struct Listener {
    position: f64,
    length: f64,
    file_size: Option<u64>,
    back_buffer_tuned: bool,
    sent_position: Option<f64>,
    sent_loaded: Option<f64>,
    last_tracks: Option<Vec<Track>>,
    /// How many pictures were left out at some moment of the film.
    dropped: Option<(f64, i64)>,
    /// When they begin to count.
    settled: f64,
}

impl Listener {
    fn hear_ipc(&mut self, message: &IpcMessage<'_>) -> Option<News> {
        let Some(event) = message.event.as_deref() else {
            if let Some(error) =
                message.error.as_deref().filter(|error| *error != "success" && *error != "property unavailable")
            {
                tracing::debug!("mpv refused an order: {error}");
            }
            return None;
        };
        match event {
            "start-file" => {
                *self = Self::default();
                None
            }
            "playback-restart" => {
                (self.dropped, self.settled, self.sent_position) = (None, self.position + SETTLES, None);
                Some(News::Shown)
            }
            "end-file" if message.reason.as_deref() == Some("error") => {
                Some(News::Failed(message.file_error.as_deref().unwrap_or("unknown error").to_owned()))
            }
            "property-change" => self.property_ipc(message.name.as_deref()?, &message.data),
            _ => None,
        }
    }

    fn property_ipc(&mut self, name: &str, data: &IpcData) -> Option<News> {
        match name {
            "time-pos" => {
                let pos = data.as_f64()?;
                // Always keep position fresh for eof-reached and frame-drop-count checks.
                self.position = pos;
                let send = match self.sent_position {
                    None => true,
                    Some(prev) => prev.floor() != pos.floor() || (pos - prev).abs() >= 0.25,
                };
                if send {
                    self.sent_position = Some(pos);
                    Some(News::Position(pos))
                } else {
                    None
                }
            }
            "duration" => {
                self.length = data.as_f64()?;
                Some(News::Length(self.length))
            }
            "file-size" => {
                self.file_size = data.as_u64().filter(|&size| size > 0);
                None
            }
            "demuxer-cache-time" => {
                let until = data.as_f64()?;
                let send = self.sent_loaded.is_none_or(|prev| (until - prev).abs() >= 0.5);
                if send {
                    self.sent_loaded = Some(until);
                    Some(News::Loaded(until))
                } else {
                    None
                }
            }
            "pause" => data.as_bool().map(News::Paused),
            "paused-for-cache" => data.as_bool().map(News::Waiting),
            "eof-reached" if data.as_bool() == Some(true) => {
                let rest = (self.length * 0.05).max(25.0);
                let is_early = self.length > 60.0 && self.position < self.length - rest;
                Some(if is_early { News::Dropped } else { News::Ended })
            }
            "frame-drop-count" => {
                let count = data.as_i64()?;
                let (most, time) = BEHIND;
                match self.dropped {
                    _ if self.position < self.settled => None,
                    Some((since, before)) if self.position - since < time && count >= before => {
                        let is_behind = count - before >= most;
                        self.dropped.take_if(|_| is_behind).map(|_| News::Behind)
                    }
                    _ => {
                        self.dropped = Some((self.position, count));
                        None
                    }
                }
            }
            "container-fps" => data.as_f64().map(News::Rate),
            "track-list" => {
                let tracks: Vec<Track> = data.as_value().as_array()?.iter().filter_map(track).collect();
                if self.last_tracks.as_deref() == Some(tracks.as_slice()) {
                    return None;
                }
                self.last_tracks = Some(tracks.clone());
                Some(News::Tracks(tracks))
            }
            "chapter-list" => Some(News::Chapters(
                data.as_value()
                    .as_array()?
                    .iter()
                    .filter_map(|chapter| {
                        let name = chapter.get("title").and_then(|title| title.as_str()).and_then(name_of_chapter);
                        Some(Chapter { at: chapter.get("time")?.as_f64()?, name })
                    })
                    .collect(),
            )),
            _ => None,
        }
    }

    fn take_adaptive_back_buffer(&mut self, is_local: bool) -> Option<u64> {
        if is_local || self.back_buffer_tuned {
            return None;
        }
        let size = self.file_size?;
        if !self.length.is_finite() || self.length <= 0.0 {
            return None;
        }
        self.back_buffer_tuned = true;
        Some(adaptive_back_bytes(Some(size), self.length))
    }

    #[cfg(test)]
    fn hear(&mut self, message: &Value) -> Option<News> {
        let bytes = serde_json::to_vec(message).ok()?;
        let ipc: IpcMessage<'_> = serde_json::from_slice(&bytes).ok()?;
        self.hear_ipc(&ipc)
    }

    #[cfg(test)]
    fn property(&mut self, name: &str, data: &Value) -> Option<News> {
        let ipc = IpcData::deserialize(data).ok()?;
        self.property_ipc(name, &ipc)
    }
}

fn track(data: &Value) -> Option<Track> {
    let text = |key: &str| data.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
    let flag = |key: &str| data.get(key).and_then(Value::as_bool).unwrap_or(false);
    let kind = match text("type")? {
        "audio" => TrackKind::Sound,
        "sub" => TrackKind::Subtitles,
        _ => return None,
    };
    let language = text("lang").filter(|code| !matches!(*code, "und" | "mis" | "zxx")).map(str::to_owned);
    let id = data.get("id")?.as_i64()?;
    let title = text("title");
    let name = match (&language, title) {
        (Some(code), _) => languages::name_of(code),
        (None, Some(title)) => title.to_owned(),
        (None, None) => say!("Track {id}"; id = id),
    };
    let mut about: Vec<String> = Vec::new();
    // What it says about the sound is known better from the sound.
    let says_more = |title: &&str| {
        let title = title.to_lowercase();
        title != name.to_lowercase()
            && !["1.0", "2.0", "5.1", "7.1", "aac", "ac3", "dts", "dolby", "ddp", "truehd", "flac", "opus", "stereo"]
                .iter()
                .any(|format| title.contains(format))
    };
    match kind {
        TrackKind::Sound => {
            let codec = text("codec").map(|codec| match codec {
                "ac3" => "Dolby Digital".to_owned(),
                "eac3" => "Dolby Digital+".to_owned(),
                "truehd" => "Dolby TrueHD".to_owned(),
                "dts" => "DTS".to_owned(),
                other => other.to_uppercase(),
            });
            let channels = data.get("demux-channel-count").and_then(Value::as_i64).map(|count| match count {
                1 => t("Mono").to_owned(),
                2 => t("Stereo").to_owned(),
                6 => "5.1".to_owned(),
                8 => "7.1".to_owned(),
                other => say!("{other} channels"; other = other),
            });
            let sound: Vec<_> = [codec, channels].into_iter().flatten().collect();
            about.push(sound.join(" "));
            about.retain(|sound| !sound.is_empty());
            if let Some(title) = title.filter(|title| language.is_some() && says_more(title)) {
                about.insert(0, title.to_owned());
            }
        }
        TrackKind::Subtitles => {
            about.extend(title.filter(|title| language.is_some() && *title != name).map(str::to_owned));
            about.extend((flag("forced") && about.is_empty()).then(|| t("Only what is foreign").to_owned()));
        }
    }
    let about = (!about.is_empty()).then(|| about.join(" · "));
    // mpv counts what is on, and the second one is above the picture.
    let is_second = flag("selected") && data.get("main-selection").and_then(Value::as_i64) == Some(1);
    Some(Track {
        id,
        kind,
        language,
        name,
        about,
        is_on: flag("selected") && !is_second,
        is_second,
        channels: data.get("demux-channel-count").and_then(Value::as_i64),
        is_added: flag("external"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chapter_has_a_name_if_it_says_something() {
        let names =
            ["Chapter 7", "Chapter 07: The Heist", "00:12:41.500", "Opening", "Kapitel 3 – Zu Hause", " ", "12"];
        assert_eq!(
            names.map(name_of_chapter),
            [None, Some("The Heist"), None, Some("Opening"), Some("Zu Hause"), None, None]
                .map(|name| name.map(str::to_owned))
        );
    }

    #[test]
    fn chapters_tell_what_can_be_skipped() {
        let chapters = |all: &[(f64, &str)]| -> Vec<Chapter> {
            all.iter().map(|(at, name)| Chapter { at: *at, name: Some((*name).to_owned()) }).collect()
        };
        let episode = chapters(&[(0.0, "Recap"), (60.0, "OP"), (150.0, "Part A"), (1290.0, "End Credits")]);
        let found = Segments::of_chapters(&episode, 1420.0);
        let all = Segments { recap: Some((0.0, 60.0)), intro: Some((60.0, 150.0)), outro: Some((1290.0, 1420.0)) };
        assert_eq!(found, all);
        let film = chapters(&[(0.0, "Intro"), (700.0, "Opera"), (900.0, "Credits Where Due"), (6000.0, "Edinburgh")]);
        assert_eq!(Segments::of_chapters(&film, 7000.0), Segments::default(), "these are scenes");
        let other = Segments { intro: Some((5.0, 95.0)), outro: Some((1300.0, 1400.0)), ..Segments::default() };
        let own = Segments { intro: Some((60.0, 150.0)), ..Segments::default() };
        assert_eq!(own.or(other), Segments { outro: other.outro, ..own }, "the film knows itself best");
    }

    #[test]
    fn the_package_with_mpv_has_the_name_it_has_there() {
        for (system, package_there) in [
            ("ID=debian\nVERSION_CODENAME=trixie\n", "libmpv2"),
            ("NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\nUBUNTU_CODENAME=noble\n", "libmpv2"),
            ("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\nUBUNTU_CODENAME=jammy\n", "libmpv1"),
            ("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n", "libmpv2"),
            ("ID=fedora\nPLATFORM_ID=\"platform:f43\"\n", "mpv-libs"),
            ("ID=arch\n", "mpv"),
            ("", "mpv"),
        ] {
            assert_eq!(package(system), package_there, "{system}");
        }
    }

    use crate::folders::Folders;

    #[test]
    fn messages_become_news() {
        let mut listener = Listener::default();
        let mut hear = |text: &str| listener.hear(&serde_json::from_str(text).unwrap());
        let property =
            |name: &str, data: &str| format!(r#"{{"event":"property-change","id":1,"name":"{name}","data":{data}}}"#);
        assert_eq!(hear(r#"{"request_id":0,"error":"success"}"#), None);
        assert_eq!(hear(&property("duration", "6000.0")), Some(News::Length(6000.0)));
        assert_eq!(hear(&property("time-pos", "100.5")), Some(News::Position(100.5)));
        assert_eq!(hear(&property("eof-reached", "true")), Some(News::Dropped), "100 seconds into the film");
        assert_eq!(hear(&property("time-pos", "5990.0")), Some(News::Position(5990.0)));
        assert_eq!(hear(&property("eof-reached", "true")), Some(News::Ended));
        assert_eq!(hear(&property("eof-reached", "false")), None);
        assert_eq!(hear(r#"{"event":"end-file","reason":"stop"}"#), None);
        assert_eq!(
            hear(r#"{"event":"end-file","reason":"error","file_error":"loading failed"}"#),
            Some(News::Failed("loading failed".into()))
        );
    }

    #[test]
    fn a_film_that_falls_behind_is_told_once() {
        let mut listener = Listener::default();
        listener.hear(&json!({ "event": "playback-restart" }));
        let mut at = |time: f64, dropped: i64| {
            listener.property("time-pos", &json!(time));
            listener.property("frame-drop-count", &json!(dropped))
        };
        assert_eq!(at(1.0, 60), None, "it only begins");
        assert_eq!(at(3.0, 61), None);
        assert_eq!(at(10.0, 75), None, "a few now and then are nothing");
        assert_eq!(at(17.0, 90), None);
        assert_eq!(at(18.0, 100), None);
        assert_eq!(at(19.0, 111), Some(News::Behind));
        assert_eq!(at(19.1, 112), None);
    }

    #[test]
    fn tracks_have_names() {
        let list = json!([
            { "id": 1, "type": "video", "codec": "hevc" },
            { "id": 1, "type": "audio", "lang": "eng", "codec": "eac3", "demux-channel-count": 6, "selected": true },
            { "id": 2, "type": "audio", "lang": "eng", "codec": "aac", "title": "Commentary" },
            { "id": 3, "type": "audio", "lang": "eng", "codec": "aac", "title": "AAC 2.0" },
            { "id": 1, "type": "sub", "lang": "dut", "title": "SDH", "external": false },
            { "id": 2, "type": "sub", "forced": true, "lang": "ger" },
            { "id": 3, "type": "sub" },
        ]);
        let News::Tracks(tracks) = Listener::default().property("track-list", &list).unwrap() else { panic!() };
        let names: Vec<_> =
            tracks.iter().map(|track| (track.name.as_str(), track.about.as_deref(), track.is_on)).collect();
        assert_eq!(
            names,
            [
                ("English", Some("Dolby Digital+ 5.1"), true),
                ("English", Some("Commentary · AAC"), false),
                ("English", Some("AAC"), false),
                ("Dutch", Some("SDH"), false),
                ("German", Some("Only what is foreign"), false),
                ("Track 3", None, false),
            ]
        );
    }

    #[test]
    fn adaptive_back_buffer_scales_with_bitrate() {
        let hour = 3600.0;
        let bytes_for_mbps = |mbps: f64| ((mbps * 1_000_000.0 / 8.0) * hour) as u64;
        // 5 Mbps -> ~18.75 MB raw -> clamped up to 24 MiB
        assert_eq!(adaptive_back_bytes(Some(bytes_for_mbps(5.0)), hour), STREAM_BACK_MIN_BYTES);
        // 16 Mbps -> 60_000_000 B (~57.2 MiB)
        assert_eq!(adaptive_back_bytes(Some(bytes_for_mbps(16.0)), hour), 60_000_000);
        // 80 Mbps -> 300 MB raw -> clamped down to 256 MiB
        assert_eq!(adaptive_back_bytes(Some(bytes_for_mbps(80.0)), hour), STREAM_BACK_MAX_BYTES);
        // Invalid or unknown size/duration falls back to 64 MiB
        assert_eq!(adaptive_back_bytes(None, hour), STREAM_BACK_DEFAULT_BYTES);
        assert_eq!(adaptive_back_bytes(Some(0), hour), STREAM_BACK_DEFAULT_BYTES);
        assert_eq!(adaptive_back_bytes(Some(bytes_for_mbps(16.0)), 0.0), STREAM_BACK_DEFAULT_BYTES);
        assert_eq!(adaptive_back_bytes(Some(bytes_for_mbps(16.0)), -10.0), STREAM_BACK_DEFAULT_BYTES);
        assert_eq!(adaptive_back_bytes(Some(bytes_for_mbps(16.0)), f64::NAN), STREAM_BACK_DEFAULT_BYTES);

        // Fires once per loaded file for streams, never for local files, resets on start-file.
        let mut listener = Listener::default();
        assert_eq!(listener.take_adaptive_back_buffer(false), None);
        listener.property("file-size", &json!(bytes_for_mbps(16.0)));
        assert_eq!(listener.take_adaptive_back_buffer(false), None);
        listener.property("duration", &json!(hour));
        assert_eq!(listener.take_adaptive_back_buffer(true), None);
        assert_eq!(listener.take_adaptive_back_buffer(false), Some(60_000_000));
        assert_eq!(listener.take_adaptive_back_buffer(false), None);
        listener.hear(&json!({ "event": "start-file" }));
        listener.property("duration", &json!(hour));
        listener.property("file-size", &json!(bytes_for_mbps(80.0)));
        assert_eq!(listener.take_adaptive_back_buffer(false), Some(STREAM_BACK_MAX_BYTES));
    }

    #[test]
    fn subtitles_look_as_chosen() {
        let style =
            SubtitleStyle { size: 120, raise: 10, opacity: 50, background: 40, ..Settings::default().subtitle_style };
        let look: HashMap<_, _> = look(&style).into_iter().collect();
        assert_eq!((look["sub-scale"].as_str(), look["sub-pos"].as_str()), ("1.20", "90"));
        assert_eq!((look["sub-color"].as_str(), look["sub-back-color"].as_str()), ("#7FFFFFFF", "#66000000"));
        assert_eq!(look["sub-border-style"], "background-box");
        assert_eq!(color("red;--script=x", 100), "#FFFFFFFF");
    }

    /// Needs mpv. Plays a picture mpv makes itself, without a window and without sound.
    #[test]
    fn mpv_plays_skips_and_ends() {
        if program().is_none() {
            return eprintln!("skipped, there is no mpv here");
        }
        plays_skips_and_ends(None);
    }

    /// The same as a part of the app, with what it draws.
    #[cfg(any(not(windows), feature = "inside"))]
    #[test]
    fn mpv_inside_the_app_plays_skips_and_ends() {
        if !polarity_film::inside::Core::is_installed() {
            return eprintln!("skipped, there is no libmpv here");
        }
        plays_skips_and_ends(Some(INSIDE));
    }

    fn plays_skips_and_ends(window: Option<isize>) {
        let root = std::env::temp_dir().join(format!("polarity-player-{}-{}", std::process::id(), window.is_some()));
        let backend = Backend::open(Folders::under(root.clone()), polar_app::ArcSecretStore::unavailable()).unwrap();
        let (player, mut news) = Player::start(&backend, window, None, false).unwrap();
        player.set("mute", true);
        #[cfg(any(not(windows), feature = "inside"))]
        let picture = player.core().map(|core| polarity_film::inside::Picture::new(core, || {}).unwrap());
        #[cfg(any(not(windows), feature = "inside"))]
        picture.iter().for_each(|picture| picture.resize([320, 180]));
        let ready = Ready {
            film: Film::new("av://lavfi:testsrc=duration=90:rate=10".into(), Vec::new(), false),
            torrent: None,
        };
        player.play(&ready, Some(20.0));
        player.hurry();
        let mut until = |wanted: &dyn Fn(&News) -> bool| {
            let begun = Instant::now();
            loop {
                assert!(begun.elapsed() < Duration::from_secs(20), "mpv says nothing of the kind");
                let next = futures::executor::block_on(news.next()).expect("mpv goes on");
                assert!(!matches!(next, News::Gone | News::Failed(_)), "{next:?}");
                if wanted(&next) {
                    return;
                }
            }
        };
        until(&|news| *news == News::Shown);
        until(&|news| matches!(news, News::Position(at) if (20.0..22.0).contains(at)));
        player.seek(89.0, true);
        until(&|news| matches!(news, News::Position(at) if *at >= 89.0));
        until(&|news| *news == News::Ended);
        #[cfg(any(not(windows), feature = "inside"))]
        if let Some(picture) = picture {
            let is_seen = picture.take(|frame| frame.size == [320, 180] && frame.pixels.iter().any(|part| *part > 200));
            assert_eq!(is_seen, Some(true), "the film is drawn");
        }
        drop(player);
        drop(backend);
        std::fs::remove_dir_all(root).ok();
    }

    /// Plays a film with bars above and below, without sound, into a window as wide as its picture that
    /// nobody sees, and looks at what mpv has drawn there.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs mpv and POLARITY_FILM, 1920 x 1080 with 138 lines of bars"]
    fn bars_are_gone_from_the_window() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP};
        use windows::core::w;
        let film = std::env::var("POLARITY_FILM").unwrap();
        let root = std::env::temp_dir().join(format!("polarity-bars-{}", std::process::id()));
        let backend = Backend::open(Folders::under(root.clone()), polar_app::ArcSecretStore::unavailable()).unwrap();
        let window = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_POPUP, 0, 0, 1290, 540, None, None, None, None)
                .unwrap()
        };
        let (player, mut news) = Player::start(&backend, Some(window.0 as isize), None, false).unwrap();
        player.set("mute", true);
        player.play(&Ready { film: Film::new(film, Vec::new(), true), torrent: None }, None);
        let mut wait = |seconds: f64| {
            let begun = Instant::now();
            while begun.elapsed().as_secs_f64() < seconds {
                while news.try_recv().is_ok_and(|news| !matches!(news, News::Failed(_) | News::Gone)) {}
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        // How many columns at the left edge are black in the middle of the window.
        let black = |name: &str, wait: &mut dyn FnMut(f64)| {
            let file = root.join(format!("{name}.png"));
            player.order(json!(["screenshot-to-file", file.to_string_lossy(), "window"]));
            wait(1.0);
            let picture = image::open(&file).unwrap().to_rgb8();
            // In thousandths, because the window is larger on a scaled screen.
            let (width, height) = picture.dimensions();
            let black =
                (0..width).take_while(|x| picture.get_pixel(*x, height * 3 / 4).0.iter().all(|part| *part < 12));
            black.count() * 1000 / width as usize
        };
        wait(1.5);
        let before = black("before", &mut wait);
        player.cut_bars(true);
        wait(2.0);
        let cut = black("cut", &mut wait);
        player.cut_bars(false);
        wait(1.0);
        let after = black("after", &mut wait);
        println!("black on the left: {before}, {cut}, {after}");
        assert!(before > 100 && cut < 4 && after == before);
        drop(player);
        unsafe { DestroyWindow(window) }.unwrap();
        drop(backend);
        std::fs::remove_dir_all(root).ok();
    }
}
