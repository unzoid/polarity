//! Videos of YouTube in the player. yt-dlp, which the user has or lets the app fetch, finds out where the picture and the sound of a
//! video are, and mpv plays the two as one film. No account and no cookies are used.

use crate::backend::Backend;
use crate::keep;
use crate::say;
use crate::timing::Film;
use crate::words::t;
use anyhow::{Context as _, ensure};
use polar_party::links::{youtube_id, youtube_link};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const YT_DLP: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
/// The file for this computer there.
const YT_DLP_FILE: &str = match (cfg!(windows), cfg!(target_os = "macos"), cfg!(target_arch = "aarch64")) {
    (true, ..) => "yt-dlp.exe",
    (_, true, _) => "yt-dlp_macos",
    (_, _, true) => "yt-dlp_linux_aarch64",
    _ => "yt-dlp_linux",
};
const DENO: &str = "https://github.com/denoland/deno/releases/latest/download";
const DENO_FILE: &str = match (cfg!(windows), cfg!(target_os = "macos"), cfg!(target_arch = "aarch64")) {
    (true, ..) => "deno-x86_64-pc-windows-msvc.zip",
    (_, true, true) => "deno-aarch64-apple-darwin.zip",
    (_, true, false) => "deno-x86_64-apple-darwin.zip",
    (_, _, true) => "deno-aarch64-unknown-linux-gnu.zip",
    _ => "deno-x86_64-unknown-linux-gnu.zip",
};
/// About as large as the two are, in MB.
const SIZES: [u64; 2] = [24, 45];
const LARGEST: u64 = 512 << 20;
const LONGEST_FETCH: Duration = Duration::from_secs(1800);
/// An own yt-dlp that fails is replaced if it is older. YouTube changes, and only a newer one knows how.
const OLD: Duration = Duration::from_secs(12 * 3600);

const LONGEST: Duration = Duration::from_secs(60);
/// What was found out about a pasted link counts for so long when it is opened.
pub(crate) const FRESH: Duration = Duration::from_secs(300);
/// YouTube keeps no video back for longer, in seconds.
const LONGEST_HOLD: f64 = 30.0;
/// The clocks of this computer and of YouTube differ.
const GRACE: Duration = Duration::from_secs(4);
const ASKS_AGAIN: Duration = Duration::from_millis(400);
/// What mpv asks for at once. YouTube slows down whoever asks for a whole video.
pub(crate) const PIECE: u64 = 10 * 1024 * 1024;
/// Without a limit in Settings.
const HIGHEST: u32 = 2160;
const LONGEST_TITLE: usize = 100;
/// YouTube puts one of its ids behind a language that has a name of its own.
const ID: usize = 11;

static AGREED: AtomicBool = AtomicBool::new(false);
/// Two that want the same wait for one.
static FETCHING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The video somebody looked at last, until it is opened.
static LAST: Mutex<Option<(String, Instant, Video)>> = Mutex::new(None);

#[derive(Clone)]
pub(crate) struct Video {
    pub title: String,
    pub film: Film,
}

#[derive(Deserialize)]
struct About {
    #[serde(default)]
    title: String,
    live_status: Option<String>,
    is_live: Option<bool>,
    #[serde(default)]
    requested_formats: Vec<Part>,
    url: Option<String>,
    available_at: Option<f64>,
    subtitles: Option<BTreeMap<String, Vec<Part>>>,
}

#[derive(Deserialize)]
struct Part {
    url: Option<String>,
    ext: Option<String>,
    name: Option<String>,
    /// YouTube keeps many videos back for some seconds. Until then it refuses them.
    available_at: Option<f64>,
}

impl About {
    /// How long its parts may still be refused.
    fn held_for(&self, now: f64) -> Duration {
        let times = self.requested_formats.iter().filter_map(|part| part.available_at).chain(self.available_at);
        let left = times.fold(0.0, |most: f64, at| most.max(at - now));
        Duration::from_secs_f64(left.min(LONGEST_HOLD)) + GRACE
    }
}

/// Whether YouTube gives what mpv will ask for. It gets `wait` for that, as new addresses would be kept back anew.
async fn are_given(http: &reqwest::Client, urls: &[&str], wait: Duration) -> bool {
    let until = Instant::now() + wait;
    for url in urls {
        loop {
            let asked = http.get(*url).header("range", format!("bytes=0-{}", PIECE - 1));
            match asked.timeout(Duration::from_secs(15)).send().await {
                Ok(answer) if answer.status().is_client_error() => {
                    if Instant::now() >= until {
                        tracing::info!("YouTube refuses a part of a video: {}", answer.status());
                        return false;
                    }
                }
                Ok(_) => break,
                // mpv finds out itself, and goes on when the line is back.
                Err(error) => {
                    tracing::info!("no answer of YouTube: {}", error.without_url());
                    break;
                }
            }
            tokio::time::sleep(ASKS_AGAIN).await;
        }
    }
    true
}

/// Where a program is: with what this app fetched itself, beside this app, on the path, or where it is usually
/// installed.
fn program(own: &Path, name: &str) -> Option<PathBuf> {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe().ok().and_then(|app| Some(app.parent()?.to_owned()));
    let path = std::env::var_os("PATH").unwrap_or_default();
    // An app that was open before the install, or was not opened from a shell, has another path.
    let usual = [
        ("LOCALAPPDATA", "Microsoft/WinGet/Links"),
        ("USERPROFILE", "scoop/shims"),
        ("ProgramData", "chocolatey/bin"),
        ("HOME", ".local/bin"),
    ];
    let usual = usual.into_iter().filter_map(|(root, own)| Some(PathBuf::from(std::env::var_os(root)?).join(own)));
    let shared = ["/opt/homebrew/bin", "/usr/local/bin"].into_iter().filter(|_| cfg!(unix)).map(PathBuf::from);
    let folders = [own.to_owned()].into_iter().chain(beside).chain(std::env::split_paths(&path));
    folders.chain(usual).chain(shared).map(|folder| folder.join(&name)).find(|file| file.is_file())
}

/// Whether somebody pasted a link to a video there.
pub fn is_link(text: &str) -> bool {
    youtube_id(text.trim()).is_some()
}

/// The user wants the app to fetch what is missing once a video is opened.
pub fn agree() {
    AGREED.store(true, Ordering::Relaxed);
}

/// What the user is asked before that.
pub fn offer(size: u64) -> String {
    say!("Polarity needs yt-dlp, a separate free program, to play YouTube videos. It is about {} MB.", size)
}

fn missing() -> String {
    t("Install yt-dlp to play YouTube videos here, then try again.").into()
}

/// What a file has to be, out of a list of SHA-256 sums. Some lists are about one file only and do not name it.
fn sum(list: &str, name: &str) -> Option<String> {
    let of = |line: &str| {
        let is_sum = |word: &&str| word.len() == 64 && word.bytes().all(|digit| digit.is_ascii_hexdigit());
        line.split_whitespace().find(is_sum).map(str::to_lowercase)
    };
    let named = list.lines().find(|line| line.split_whitespace().next_back() == Some(name));
    match named {
        Some(line) => of(line),
        None => {
            let mut all = list.lines().filter_map(of);
            all.next().filter(|_| all.next().is_none())
        }
    }
}

/// The only file in a ZIP.
fn unpacked(zip: &[u8]) -> anyhow::Result<Vec<u8>> {
    let number = |at: usize| Some(usize::from(u16::from_le_bytes(zip.get(at..at + 2)?.try_into().ok()?)));
    ensure!(zip.starts_with(b"PK\x03\x04") && number(8) == Some(8), "this is another kind of file");
    let begins = 30 + number(26).context("it is cut off")? + number(28).context("it is cut off")?;
    let mut file = Vec::new();
    let packed = zip.get(begins..).context("it is cut off")?;
    flate2::read::DeflateDecoder::new(packed).take(LARGEST).read_to_end(&mut file)?;
    Ok(file)
}

/// Fetches a file, and keeps it only if it is the one its makers say it is.
async fn fetch(http: &reqwest::Client, url: &str, sums: &str, heard: &(dyn Fn(u64) + Sync)) -> anyhow::Result<Vec<u8>> {
    let list = http.get(sums).send().await?.error_for_status()?.text().await?;
    let name = url.rsplit('/').next().unwrap_or_default();
    let wanted = sum(&list, name).context("nobody says what it has to be")?;
    let mut answer = http.get(url).timeout(LONGEST_FETCH).send().await?.error_for_status()?;
    let mut file = Vec::new();
    while let Some(part) = answer.chunk().await? {
        file.extend_from_slice(&part);
        ensure!(file.len() as u64 <= LARGEST, "it is too large");
        heard(part.len() as u64);
    }
    let digest = ring::digest::digest(&ring::digest::SHA256, &file);
    let digest: String = digest.as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
    ensure!(digest == wanted, "it is not what its makers say");
    Ok(file)
}

fn put(file: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    keep::write(file, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn is_safe(url: &str) -> bool {
    url.starts_with("https://")
}

/// mpv reads as many bytes as it is told, so nothing in a value can end it.
fn quoted(value: &str) -> String {
    format!("%{}%{value}", value.len())
}

fn language(code: &str) -> &str {
    match code.len().checked_sub(ID + 1).filter(|at| *at > 0).and_then(|at| code.split_at_checked(at)) {
        Some((language, id)) if id.starts_with('-') => language,
        _ => code,
    }
}

/// The parts of a video as one address for mpv. Subtitles are only fetched once somebody chooses them.
fn whole(about: &About) -> Option<String> {
    let parts: Vec<&str> = match about.requested_formats.as_slice() {
        [] => vec![about.url.as_deref()?],
        parts => parts.iter().map(|part| part.url.as_deref()).collect::<Option<_>>()?,
    };
    if !parts.iter().all(|url| is_safe(url)) {
        return None;
    }
    let mut all: Vec<String> =
        parts.into_iter().map(|url| format!("!new_stream;!no_clip;!no_chapters;{}", quoted(url))).collect();
    for (code, forms) in about.subtitles.iter().flatten() {
        let Some(form) = forms.iter().find(|form| form.ext.as_deref() == Some("vtt")) else { continue };
        let Some(url) = form.url.as_deref().filter(|url| is_safe(url)) else { continue };
        let name = form.name.as_deref().unwrap_or(code);
        all.push(format!(
            "!new_stream;!no_clip;!no_chapters;!delay_open,media_type=sub,codec=webvtt;\
             !track_meta,title={},lang={};{}",
            quoted(name),
            quoted(language(code)),
            quoted(url)
        ));
    }
    Some(format!("edl://{}", all.join(";")))
}

/// Why there is no video.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Miss {
    /// YouTube does not give what yt-dlp found.
    Refused,
    /// yt-dlp fails, maybe as it is too old.
    Broken,
    /// Nothing helps against this.
    Told(String),
}

impl Miss {
    fn words(self) -> String {
        match self {
            Self::Told(words) => words,
            Self::Refused | Self::Broken => t("YouTube could not be opened. An update of yt-dlp may help.").into(),
        }
    }
}

/// What it means that yt-dlp says this.
fn trouble(said: &str) -> Miss {
    let said = said.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|words| said.contains(words));
    let words = if has(&["sign in", "log in", "members-only", "join this channel"]) {
        t("YouTube asks for an account for this video, so it can't be played here.")
    } else if has(&["live event will begin", "premieres in"]) {
        t("Live videos of YouTube can't be played here.")
    } else if has(&["unavailable", "not available", "private video", "removed", "terminated"]) {
        t("YouTube does not have this video, or not in your country.")
    } else {
        return Miss::Broken;
    };
    Miss::Told(words.into())
}

fn read(said: &[u8]) -> Result<(About, String), Miss> {
    let about: About = serde_json::from_slice(said).map_err(|error| {
        tracing::warn!("yt-dlp says something else: {error}");
        Miss::Broken
    })?;
    if about.is_live == Some(true) || matches!(about.live_status.as_deref(), Some("is_live" | "is_upcoming")) {
        return Err(Miss::Told(t("Live videos of YouTube can't be played here.").into()));
    }
    let url = whole(&about).ok_or(Miss::Broken)?;
    Ok((about, url))
}

impl Backend {
    /// Where the app keeps what it fetches for this. It is of this computer, and of no use on another.
    fn tools(&self) -> PathBuf {
        self.folders.downloads.with_file_name("tools")
    }

    /// Whether videos of YouTube can be played.
    pub fn plays_youtube(&self) -> bool {
        program(&self.tools(), "yt-dlp").is_some()
    }

    fn has_scripts(&self) -> bool {
        ["deno", "node"].iter().any(|name| program(&self.tools(), name).is_some())
    }

    /// About how much there is to fetch before that, in MB.
    pub fn youtube_needs(&self) -> u64 {
        let [own, deno] = SIZES;
        own + if self.has_scripts() { 0 } else { deno }
    }

    /// Fetches what is missing to play videos of YouTube, and says how many bytes came.
    pub async fn fetch_for_youtube(&self, heard: impl Fn(u64) + Sync) -> Result<(), String> {
        let _one = FETCHING.lock().await;
        // Without it most videos still play.
        let deno = async {
            if self.has_scripts() {
                return;
            }
            let (url, tools) = (format!("{DENO}/{DENO_FILE}"), self.tools());
            let work = async {
                let zip = fetch(&self.http, &url, &format!("{url}.sha256sum"), &heard).await?;
                let file = tools.join(format!("deno{}", std::env::consts::EXE_SUFFIX));
                tokio::task::spawn_blocking(move || put(&file, &unpacked(&zip)?)).await?
            };
            if let Err(error) = work.await {
                tracing::warn!("no Deno for yt-dlp: {error:#}");
            }
        };
        let own = async { if self.plays_youtube() { Ok(()) } else { self.fetch_yt_dlp(&heard).await } };
        let (own, ()) = futures::future::join(own, deno).await;
        own.map_err(|error| {
            tracing::warn!("no yt-dlp: {error:#}");
            t("yt-dlp could not be downloaded. Check the connection, then try again.").into()
        })
    }

    async fn fetch_yt_dlp(&self, heard: &(dyn Fn(u64) + Sync)) -> anyhow::Result<()> {
        let bytes =
            fetch(&self.http, &format!("{YT_DLP}/{YT_DLP_FILE}"), &format!("{YT_DLP}/SHA2-256SUMS"), heard).await?;
        let file = self.own_yt_dlp();
        tokio::task::spawn_blocking(move || put(&file, &bytes)).await?
    }

    fn own_yt_dlp(&self) -> PathBuf {
        self.tools().join(format!("yt-dlp{}", std::env::consts::EXE_SUFFIX))
    }

    /// Whether the app has a yt-dlp of its own that a newer one may do better than.
    fn has_old_yt_dlp(&self) -> bool {
        let changed = self.own_yt_dlp().metadata().and_then(|about| about.modified());
        changed.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > OLD))
    }

    async fn ask_youtube(&self, id: &str) -> Result<Video, Miss> {
        let program = program(&self.tools(), "yt-dlp").ok_or_else(|| Miss::Told(missing()))?;
        let highest = match self.core.settings().max_resolution {
            0 => HIGHEST,
            own => own,
        };
        let mut order = tokio::process::Command::new(&program);
        order.args(["--ignore-config", "--no-playlist", "--no-warnings", "--dump-single-json"]);
        order.args(["--socket-timeout", "15"]);
        // Besides Deno. Without either of the two, YouTube refuses some videos now and then.
        order.args(["--js-runtimes", "node"]);
        order.args(["--format", "bv*[protocol=https]+ba[protocol=https]/b/bv*+ba"]);
        // Most graphics cards decode VP9.
        order.args(["--format-sort", &format!("res:{highest},fps,vcodec:vp9")]);
        order.arg("--").arg(youtube_link(id));
        order.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        // What it needs is often installed beside it.
        let path = std::env::var_os("PATH").unwrap_or_default();
        let beside = program.parent().map(Path::to_owned);
        let folders = std::env::split_paths(&path).chain(beside).chain([self.tools()]);
        if let Ok(path) = std::env::join_paths(folders) {
            order.env("PATH", path);
        }
        #[cfg(windows)]
        order.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
        let answer = match tokio::time::timeout(LONGEST, order.output()).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(error)) => {
                tracing::warn!("yt-dlp did not start: {error}");
                return Err(Miss::Broken);
            }
            Err(_) => {
                tracing::warn!("yt-dlp took too long");
                return Err(Miss::Broken);
            }
        };
        if !answer.status.success() {
            let said = String::from_utf8_lossy(&answer.stderr);
            let line = said.lines().rfind(|line| line.starts_with("ERROR")).unwrap_or_default();
            tracing::info!("no video of YouTube: {line}");
            return Err(trouble(line));
        }
        let (about, url) = read(&answer.stdout)?;
        let parts = about.requested_formats.iter().filter_map(|part| part.url.as_deref()).chain(about.url.as_deref());
        let parts: Vec<_> = parts.collect();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        if !are_given(&self.http, &parts, about.held_for(now)).await {
            return Err(Miss::Refused);
        }
        // The party's sheet divides a label at this sign.
        let title = about.title.replace(" · ", " - ").trim().chars().take(LONGEST_TITLE).collect();
        Ok(Video { title, film: Film::in_pieces(url) })
    }

    /// Finds a video, and once more if YouTube refuses what it just gave. If that is no use, an own yt-dlp that is old
    /// makes room for a new one.
    async fn find_on_youtube(&self, id: &str) -> Result<Video, String> {
        let mut found = self.ask_youtube(id).await;
        if found.as_ref().is_err_and(|miss| *miss == Miss::Refused) {
            found = self.ask_youtube(id).await;
        }
        if matches!(found, Err(Miss::Refused | Miss::Broken)) && self.has_old_yt_dlp() {
            let _one = FETCHING.lock().await;
            match self.fetch_yt_dlp(&|_| {}).await {
                Ok(()) => found = self.ask_youtube(id).await,
                Err(error) => tracing::warn!("no newer yt-dlp: {error:#}"),
            }
        }
        found.map_err(Miss::words)
    }

    /// Finds out what a pasted link leads to, and keeps that for when it is opened.
    pub(crate) async fn look_at_youtube(&self, id: &str) -> Result<String, String> {
        let video = self.find_on_youtube(id).await?;
        let title = video.title.clone();
        *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some((id.to_owned(), Instant::now(), video));
        Ok(title)
    }

    /// The film of a video. What was found before counts once, so that whoever tries again gets new addresses.
    pub(crate) async fn film_of_youtube(&self, id: &str, heard: impl Fn(u64) + Sync) -> Result<Film, String> {
        if !self.plays_youtube() && AGREED.load(Ordering::Relaxed) {
            self.fetch_for_youtube(heard).await?;
        }
        let last = LAST.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some((_, _, video)) = last.filter(|(known, at, _)| known == id && at.elapsed() < FRESH) {
            return Ok(video.film);
        }
        Ok(self.find_on_youtube(id).await?.film)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(more: &str) -> Vec<u8> {
        format!(
            r#"{{"title":"A film","live_status":"not_live","is_live":false,
            "requested_formats":[{{"url":"https://v.example/a;b,c"}},{{"url":"https://a.example/é"}}]{more}}}"#
        )
        .into_bytes()
    }

    #[test]
    fn picture_and_sound_are_one_film() {
        let (about, url) = read(&told("")).unwrap();
        assert_eq!(about.title, "A film");
        assert_eq!(
            url,
            "edl://!new_stream;!no_clip;!no_chapters;%23%https://v.example/a;b,c;\
             !new_stream;!no_clip;!no_chapters;%20%https://a.example/é"
        );
        let one = read(br#"{"title":"","url":"https://v.example/a"}"#).unwrap().1;
        assert_eq!(one, "edl://!new_stream;!no_clip;!no_chapters;%19%https://v.example/a");
    }

    #[test]
    fn subtitles_come_along_with_their_language() {
        let subtitles = r#","subtitles":{"nl-3qLcwtbWM-Y":[{"ext":"srt","url":"https://s.example/1"},
            {"ext":"vtt","url":"https://s.example/2","name":"Dutch, own"}],"xx":[{"ext":"vtt","url":"file:///a"}]}"#;
        let url = read(&told(subtitles)).unwrap().1;
        assert!(url.ends_with("codec=webvtt;!track_meta,title=%10%Dutch, own,lang=%2%nl;%19%https://s.example/2"));
        assert_eq!(
            ["en", "zh-Hans", "es-419", "no-ur-dpJjj1U0", "zh-Hant-abcdefghijk"].map(language),
            ["en", "zh-Hans", "es-419", "no", "zh-Hant"]
        );
    }

    #[test]
    fn only_finished_videos_of_the_web_are_played() {
        assert!(read(br#"{"title":"","is_live":true,"url":"https://v.example/a"}"#).is_err());
        assert!(read(br#"{"title":"","url":"file:///C:/a.mkv"}"#).is_err());
        assert!(read(br#"{"title":""}"#).is_err() && read(b"null").is_err());
        let all = ["Sign in to confirm your age", "Private video", "Premieres in 2 hours", "HTTP Error 500"];
        let all: std::collections::BTreeSet<_> = all.map(trouble).into();
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn a_video_that_is_kept_back_is_waited_for() {
        let held = |at: &str| {
            let said = format!(r#"{{"requested_formats":[{{"url":"https://v.example","available_at":{at}}}]}}"#);
            serde_json::from_str::<About>(&said).unwrap().held_for(1000.0) - GRACE
        };
        assert_eq!(["1005", "990", "null", "9999"].map(|at| held(at).as_secs()), [5, 0, 0, 30]);

        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/a", listener.local_addr().unwrap());
            // The first two are refused, and after the next one all are again.
            let server = tokio::spawn(async move {
                for asked in 0..100 {
                    let (mut line, _) = listener.accept().await.unwrap();
                    assert!(line.read(&mut [0; 2048]).await.unwrap() > 0);
                    let state = if asked == 2 { "206 Partial Content" } else { "403 Forbidden" };
                    let answer = format!("HTTP/1.1 {state}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
                    line.write_all(answer.as_bytes()).await.unwrap();
                }
            });
            let http = crate::http::builder().build().unwrap();
            assert!(are_given(&http, &[&url], Duration::from_secs(10)).await);
            assert!(!are_given(&http, &[&url], Duration::ZERO).await);
            server.abort();
        });
    }

    #[test]
    fn a_file_has_to_be_the_one_its_makers_mean() {
        let [one, other] = ["ab".repeat(32), "CD".repeat(32)];
        let list = format!("{one}  yt-dlp\n{other}  yt-dlp.exe\n");
        assert_eq!(sum(&list, "yt-dlp"), Some(one.clone()));
        assert_eq!(sum(&list, "yt-dlp.exe"), Some(other.to_lowercase()));
        assert_eq!(sum(&list, "yt-dlp_macos"), None);
        // As Deno writes it on Windows.
        assert_eq!(sum(&format!("\r\nAlgorithm : SHA256\r\nHash : {other}\r\n"), "a.zip"), Some(other.to_lowercase()));
        assert_eq!(sum("Not Found", "a.zip"), None);
    }

    #[test]
    fn the_file_in_a_zip_comes_out() {
        use std::io::Write as _;
        let mut packed = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        packed.write_all(b"a program").unwrap();
        let mut zip = b"PK\x03\x04\x14\0\0\0\x08\0".to_vec();
        zip.resize(26, 0);
        zip.extend([4, 0, 2, 0]);
        zip.extend(b"deno__");
        zip.extend(packed.finish().unwrap());
        zip.extend(b"PK\x01\x02 the list of all files");
        assert_eq!(unpacked(&zip).unwrap(), b"a program");
        assert!(unpacked(b"<html>").is_err() && unpacked(&zip[..20]).is_err());
    }

    /// `YOUTUBE=<id> cargo test --features inside plays_from_youtube -- --ignored --nocapture`, with mpv.
    /// What else it needs is fetched if this computer does not have it.
    #[test]
    #[ignore = "needs mpv and the internet"]
    fn plays_from_youtube() {
        use crate::player::{News, Player, Ready};
        use futures::StreamExt as _;
        let id = std::env::var("YOUTUBE").unwrap();
        let folder = std::env::temp_dir().join(format!("polarity-youtube-{}", std::process::id()));
        let backend =
            Backend::open(crate::folders::Folders::under(folder.clone()), polar_app::ArcSecretStore::unavailable())
                .unwrap();
        backend.runtime.block_on(async {
            if !backend.plays_youtube() {
                let (begun, got) = (Instant::now(), std::sync::atomic::AtomicU64::new(0));
                println!("about {} MB are missing", backend.youtube_needs());
                backend.fetch_for_youtube(|more| _ = got.fetch_add(more, Ordering::Relaxed)).await.unwrap();
                println!("{} bytes fetched in {:?}", got.into_inner(), begun.elapsed());
            }
            let begun = Instant::now();
            let title = backend.look_at_youtube(&id).await.unwrap();
            println!("{title}: found after {:?}", begun.elapsed());
            let film = backend.film_of_youtube(&id, |_| {}).await.unwrap();
            let (player, mut news) = Player::start(&backend, None, None, false).unwrap();
            let begun = Instant::now();
            player.play(&Ready::from(film), Some(60.0));
            let plays = async {
                while let Some(news) = news.next().await {
                    if let News::Position(at) = news
                        && at > 60.5
                    {
                        return at;
                    }
                }
                panic!("mpv ended");
            };
            let at = tokio::time::timeout(Duration::from_secs(20), plays).await.unwrap();
            println!("at {at} after {:?}", begun.elapsed());
        });
        std::fs::remove_dir_all(folder).ok();
    }
}
