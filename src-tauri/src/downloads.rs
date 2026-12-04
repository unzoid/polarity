//! Downloads: a movie or an episode saved to this device to watch offline.
//!
//! A download is the source's HTTP file copied to the user's Videos folder, under
//! `Polarity` (test report 1, item 29: not hidden in roaming app data, which
//! Windows may copy between PCs), named for what it is (`Show - S01E02 - Title.mkv`,
//! polar_library::filenames). Where there's no Videos folder, `<local app data>/downloads`.
//! The list is `downloads.json` in the local app data. Pausing stops the transfer
//! and keeps the partial file (`<file>.part` until it is complete); resuming
//! asks for the rest with a Range request, checked against `Content-Range`
//! (or starts over if the server can't do ranges). Only one transfer writes a
//! file at a time: a resume waits for the paused one to let go. A transfer cut
//! off by quitting the app comes back paused.
//!
//! The UI polls `downloads_list` while anything is moving, so there's no
//! event plumbing: progress is just the record's `received` count.
//!
//! The folder can be changed on this device (`folder.json` beside the list, never synced): on
//! desktop through the system's folder dialog, on Android to the app's own folder on an SD card.
//! Only new downloads go there; finished ones keep their paths. iOS has no choice.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use polar_addon::probe::{self, SniffedContainer};
use polar_addon::Stream;
use polar_library::filenames;
use polar_library::opened::{self, Opened};
use polar_library::saver::Saver;
use reqwest::{header, StatusCode, Url};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;

use crate::commands::{resolve, CmdError, Playable, Result};
use crate::locks::Locked;
use crate::store::now;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadState {
    Downloading,
    Paused,
    Done,
    Failed,
}

/// What the UI sends to start one: the title as its cards draw it, and the source.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRequest {
    pub meta_id: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub video_id: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    pub thumbnail: Option<String>,
    /// The source's label, e.g. "1080p · HEVC".
    pub quality: String,
    pub stream: Stream,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    /// The video id: one download per movie or episode.
    pub id: String,
    pub meta_id: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    pub thumbnail: Option<String>,
    pub quality: String,
    /// Where the bytes come from (kept for resuming).
    pub url: String,
    /// The file on disk.
    pub file: String,
    pub received: u64,
    pub total: Option<u64>,
    pub state: DownloadState,
    pub error: Option<String>,
    pub added_at: u64,
    /// Request headers the add-on asked for (`behaviorHints.proxyHeaders.request`).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub headers: HashMap<String, String>,
}

/// The headers an add-on says its link needs, from `behaviorHints.proxyHeaders.request`.
fn proxy_headers(stream: &Stream) -> HashMap<String, String> {
    stream
        .behavior_hints
        .as_ref()
        .and_then(|h| h.get("proxyHeaders"))
        .and_then(|p| p.get("request"))
        .and_then(|r| r.as_object())
        .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
        .unwrap_or_default()
}

/// Signal for stopping an active transfer immediately (even mid-request or mid-backoff).
struct StopSignal {
    stopped: AtomicBool,
    notify: Notify,
}

impl StopSignal {
    fn new() -> Self {
        Self { stopped: AtomicBool::new(false), notify: Notify::new() }
    }

    fn trigger(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.notify.notify_waiters();
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    async fn cancelled(&self) {
        if self.is_stopped() {
            return;
        }
        let notified = self.notify.notified();
        if self.is_stopped() {
            return;
        }
        notified.await;
    }
}

#[derive(Default)]
struct Inner {
    items: Vec<Download>,
    /// Running transfers, by id; triggering the signal stops one immediately.
    running: HashMap<String, Arc<StopSignal>>,
    /// Held by the transfer writing each file, for as long as it runs.
    writers: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
}

/// A source that sends nothing for this long has stalled.
const IDLE: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 10;
/// Maximum automatic retries for transient HTTP errors or mid-transfer network drops.
const MAX_RETRIES: usize = 3;
/// Receiving at least this many bytes resets the mid-transfer retry budget.
const PROGRESS_RESET_BYTES: u64 = 1024 * 1024;
/// Smaller than any real episode/film when advertised as `video/*` (catches ~100 KB status clips).
const PLACEHOLDER_MAX_BYTES: u64 = 2 * 1024 * 1024;

fn retry_delay(attempt: usize) -> Duration {
    if cfg!(test) {
        return Duration::from_millis(10);
    }
    match attempt {
        0 => Duration::from_millis(800),
        1 => Duration::from_secs(2),
        _ => Duration::from_secs(4),
    }
}

fn is_retryable_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::BAD_REQUEST
            | StatusCode::REQUEST_TIMEOUT
            | StatusCode::TOO_EARLY
            | StatusCode::TOO_MANY_REQUESTS
            | StatusCode::INTERNAL_SERVER_ERROR
            | StatusCode::BAD_GATEWAY
            | StatusCode::SERVICE_UNAVAILABLE
            | StatusCode::GATEWAY_TIMEOUT
    ) || status.is_server_error()
}

fn describe_http_error(e: &reqwest::Error) -> String {
    let kind = if e.is_timeout() {
        "timed out"
    } else if e.is_connect() {
        "couldn't connect"
    } else {
        "connection dropped"
    };
    let mut inner = None;
    let mut cause = std::error::Error::source(e);
    while let Some(c) = cause {
        inner = Some(c);
        cause = c.source();
    }
    match inner.map(|c| c.to_string()).filter(|d| !d.contains("://")) {
        Some(detail) => format!("{kind}: {detail}"),
        None => kind.to_owned(),
    }
}

fn is_manifest_type(content_type: &str) -> bool {
    let t = content_type.to_ascii_lowercase();
    t.contains("mpegurl") || t.contains("dash+xml")
}

fn is_error_page_type(content_type: &str) -> bool {
    let t = content_type.to_ascii_lowercase();
    !is_manifest_type(&t) && (t.starts_with("text/") || t.contains("json") || t.contains("xml"))
}

/// Where an unfinished download is written; renamed to `file` once complete.
fn part(file: &str) -> PathBuf {
    PathBuf::from(format!("{file}.part"))
}

/// Deletes a download's file, finished or not.
fn remove_files(file: &str) {
    let _ = std::fs::remove_file(file);
    let _ = std::fs::remove_file(part(file));
}

/// True when the folder a download's file is in is there.
fn folder_present(file: &str) -> bool {
    Path::new(file).parent().is_some_and(Path::is_dir)
}

/// The download folder chosen on this device: `folder.json` beside `downloads.json`, never synced.
mod folder {
    use std::path::{Path, PathBuf};

    #[derive(serde::Serialize, serde::Deserialize)]
    struct Chosen {
        dir: PathBuf,
    }

    const FILE: &str = "folder.json";

    pub fn read(state: &Path) -> Option<PathBuf> {
        let bytes = std::fs::read(state.join(FILE)).ok()?;
        serde_json::from_slice::<Chosen>(&bytes).ok().map(|c| c.dir).filter(|d| d.is_absolute())
    }

    /// `None`: the default again.
    pub fn write(state: &Path, dir: Option<&PathBuf>) -> Result<(), String> {
        let path = state.join(FILE);
        match dir {
            None => match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't save the choice: {e}")),
                _ => Ok(()),
            },
            Some(dir) => {
                let json = serde_json::to_vec(&Chosen { dir: dir.clone() }).map_err(|e| e.to_string())?;
                std::fs::create_dir_all(state).map_err(|e| format!("Couldn't save the choice: {e}"))?;
                polar_library::saver::write_atomic(&path, &json).map_err(|e| format!("Couldn't save the choice: {e}"))
            }
        }
    }

    /// Made if missing, then a small file written and deleted there.
    pub fn writable(dir: &Path) -> Result<(), String> {
        let refuse = |e: std::io::Error| format!("Downloads can't be saved in {}: {e}", dir.display());
        std::fs::create_dir_all(dir).map_err(refuse)?;
        let probe = dir.join(".polarity-write-check");
        std::fs::write(&probe, b"ok").map_err(refuse)?;
        let _ = std::fs::remove_file(&probe);
        Ok(())
    }
}

pub struct Downloads {
    /// Where new files go: the folder chosen on this device, or `default_dir`.
    dir: Mutex<PathBuf>,
    /// Where they go when no folder was chosen (Videos/Polarity, or the app's own folder).
    default_dir: PathBuf,
    /// Where `downloads.json` is.
    state: PathBuf,
    inner: Arc<Mutex<Inner>>,
    /// Writes `downloads.json` off the UI thread and Tokio workers.
    saver: Saver,
    /// Built lazily on the first download transfer so cold startup pays 0 ms for TLS/pool init.
    http: OnceLock<reqwest::Client>,
    /// Why `downloads.json` couldn't be read at start-up: while set, the list
    /// isn't saved over it (critique C1).
    problem: Option<String>,
}

/// True for a path on this machine (what a finished download plays from), not a URL.
pub fn is_local(url: &str) -> bool {
    !url.contains("://") && Path::new(url).is_absolute()
}

fn build_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        // Match `polar_addon::probe` so CDNs that allow mpv / reject unknown UAs serve downloads too.
        .user_agent("mpv")
        .connect_timeout(Duration::from_secs(15))
        .http2_adaptive_window(true)
        .tcp_keepalive(Duration::from_secs(30))
        // Followed by hand so add-on headers (User-Agent, Referer, Origin) carry cleanly across CDN hops.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_default()
}

impl Downloads {
    /// The list from `state` (taken over first from `legacy`, where earlier versions kept it with
    /// the files: copied, the old one renamed `downloads.json.moved`; the files stay where they
    /// are), new files into `dir`.
    #[cfg(test)]
    pub fn load(state: &Path, dir: PathBuf, legacy: Option<&Path>) -> Self {
        Self::load_inner(state, dir, legacy, true)
    }

    /// Startup path: loads `downloads.json` without running synchronous `Path::exists()` stats on
    /// every finished file on the main thread; `manage()` reconciles missing files in the background.
    fn load_deferred(state: &Path, dir: PathBuf, legacy: Option<&Path>) -> Self {
        Self::load_inner(state, dir, legacy, false)
    }

    fn load_inner(state: &Path, dir: PathBuf, legacy: Option<&Path>, reconcile_now: bool) -> Self {
        let path = state.join("downloads.json");
        if let Some(old) = legacy.map(|l| l.join("downloads.json")) {
            if let Err(e) = polar_library::moved::take_over(&old, &path) {
                tracing::warn!("couldn't move the downloads list: {e}");
            }
        }
        let (mut items, problem): (Vec<Download>, _) = match opened::open(std::fs::read(&path)) {
            Opened::Data(items) => (items, None),
            Opened::Fresh => (Vec::new(), None),
            // The files are still on disk; keep the record of them before starting over.
            Opened::Corrupt(e) => match std::fs::copy(&path, path.with_extension(format!("corrupt-{}.json", now()))) {
                Ok(_) => (Vec::new(), None),
                Err(copy) => (
                    Vec::new(),
                    Some(format!("{} is damaged ({e}) and couldn't be backed up ({copy})", path.display())),
                ),
            },
            Opened::Unreadable(e) => (Vec::new(), Some(format!("{} couldn't be read ({e})", path.display()))),
        };
        if let Some(problem) = &problem {
            tracing::error!("{problem}; not saving the downloads list over it");
        }
        for d in &mut items {
            // Cut off by the app quitting: comes back paused, ready to resume.
            if d.state == DownloadState::Downloading {
                d.state = DownloadState::Paused;
            }
        }
        if reconcile_now {
            // A finished file that's gone (deleted by hand) isn't a download any more. One whose whole
            // folder is missing is kept: an SD card or a drive that isn't there right now.
            items.retain(|d| d.state != DownloadState::Done || Path::new(&d.file).exists() || !folder_present(&d.file));
        }
        items.sort_by_key(|i| std::cmp::Reverse(i.added_at));
        let chosen = folder::read(state);
        let inner = Arc::new(Mutex::new(Inner { items, ..Inner::default() }));
        let saver_inner = inner.clone();
        let saver_path = path;
        let has_problem = problem.is_some();
        let saver = Saver::spawn(Duration::from_secs(1), move || {
            if has_problem {
                return Ok(());
            }
            let json = {
                let inner = saver_inner.locked();
                serde_json::to_vec(&inner.items).map_err(|e| e.to_string())?
            };
            polar_library::saver::write_atomic(&saver_path, &json).map_err(|e| {
                tracing::warn!("the downloads list wasn't saved: {e}");
                e.to_string()
            })
        });
        Self {
            dir: Mutex::new(chosen.unwrap_or_else(|| dir.clone())),
            default_dir: dir,
            state: state.to_owned(),
            inner,
            saver,
            http: OnceLock::new(),
            problem,
        }
    }

    fn http(&self) -> &reqwest::Client {
        self.http.get_or_init(build_http_client)
    }

    /// Reconciles finished download records against disk off the main thread.
    fn reconcile_missing_files(&self) {
        let candidates: Vec<String> = {
            let inner = self.inner.locked();
            inner.items.iter().filter(|d| d.state == DownloadState::Done).map(|d| d.file.clone()).collect()
        };
        if candidates.is_empty() {
            return;
        }
        let missing: Vec<String> =
            candidates.into_iter().filter(|file| !Path::new(file).exists() && folder_present(file)).collect();
        if missing.is_empty() {
            return;
        }
        let changed = {
            let mut inner = self.inner.locked();
            let before = inner.items.len();
            inner.items.retain(|d| d.state != DownloadState::Done || !missing.iter().any(|m| m == &d.file));
            inner.items.len() != before
        };
        if changed {
            self.mark_save(false);
        }
    }

    /// Flushes any pending `downloads.json` write synchronously (app exit).
    pub fn flush(&self) {
        self.saver.flush();
    }

    /// Set when `downloads.json` couldn't be read at start-up.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Where new downloads go now.
    pub fn dir(&self) -> PathBuf {
        self.dir.locked().clone()
    }

    /// New downloads go to `dir` from now on (`None`: back to the default). The files already
    /// downloaded stay where they are; their records keep their paths. A folder that can't be
    /// written is refused. The choice is this device's, kept beside `downloads.json`.
    pub fn set_folder(&self, dir: Option<PathBuf>) -> std::result::Result<PathBuf, String> {
        let dir = dir.unwrap_or_else(|| self.default_dir.clone());
        if !dir.is_absolute() {
            return Err("Choose a folder on this device.".into());
        }
        if dir != self.default_dir {
            folder::writable(&dir)?;
        }
        folder::write(&self.state, (dir != self.default_dir).then_some(&dir))?;
        *self.dir.locked() = dir.clone();
        Ok(dir)
    }

    /// True when `path` is a finished download's file, so the player may open it.
    pub fn owns(&self, path: &str) -> bool {
        is_local(path) && self.inner.locked().items.iter().any(|d| d.state == DownloadState::Done && d.file == path)
    }

    #[cfg(test)]
    fn save(&self, items: &[Download]) {
        if self.problem.is_some() {
            return;
        }
        if let Ok(json) = serde_json::to_vec(items) {
            if let Err(e) = polar_library::saver::write_atomic(&self.state.join("downloads.json"), &json) {
                tracing::warn!("the downloads list wasn't saved: {e}");
            }
        }
    }

    fn mark_save(&self, now: bool) {
        if self.problem.is_some() {
            return;
        }
        if now {
            self.saver.mark_now();
        } else {
            self.saver.mark();
        }
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut Download), persist: bool) {
        let found = {
            let mut inner = self.inner.locked();
            if let Some(d) = inner.items.iter_mut().find(|d| d.id == id) {
                f(d);
                true
            } else {
                false
            }
        };
        if found && persist {
            self.mark_save(true);
        }
    }

    /// A running transfer updates its own record by file, never a newer one for the same video.
    fn update_file(&self, file: &str, f: impl FnOnce(&mut Download), persist: bool) {
        let found = {
            let mut inner = self.inner.locked();
            if let Some(d) = inner.items.iter_mut().find(|d| d.file == file) {
                f(d);
                true
            } else {
                false
            }
        };
        if found && persist {
            self.mark_save(false);
        }
    }

    fn get(&self, id: &str) -> Option<Download> {
        self.inner.locked().items.iter().find(|d| d.id == id).cloned()
    }

    fn stop(&self, id: &str) {
        if let Some(signal) = self.inner.locked().running.remove(id) {
            signal.trigger();
        }
    }

    /// Start (or continue) the transfer for `id` in the background.
    fn spawn(self: &Arc<Self>, id: String) {
        let signal = Arc::new(StopSignal::new());
        let (file, writer) = {
            let mut inner = self.inner.locked();
            if inner.running.contains_key(&id) {
                return;
            }
            let Some(d) = inner.items.iter_mut().find(|d| d.id == id) else { return };
            d.state = DownloadState::Downloading;
            d.error = None;
            let file = d.file.clone();
            inner.running.insert(id.clone(), signal.clone());
            let writer = inner.writers.entry(file.clone()).or_default().clone();
            (file, writer)
        };
        self.mark_save(true);
        let me = self.clone();
        tauri::async_runtime::spawn(async move {
            // A paused transfer may still be inside a chunk; it lets go immediately on cancel,
            // and only then does this one append.
            let _writing = writer.lock().await;
            let outcome = if signal.is_stopped() { Ok(false) } else { me.transfer(&file, &signal).await };
            let remove_file = {
                let mut inner = me.inner.locked();
                // Only the transfer still registered may clear itself or set the
                // state: a paused or restarted one has no say any more.
                let current = inner.running.get(&id).is_some_and(|f| Arc::ptr_eq(f, &signal));
                if current {
                    inner.running.remove(&id);
                }
                // Removed or replaced while running: the file was still open then, so delete it now.
                if !inner.items.iter().any(|d| d.file == file) {
                    inner.writers.remove(&file);
                    true
                } else {
                    if let Some(d) = inner.items.iter_mut().find(|d| d.file == file).filter(|_| current) {
                        match outcome {
                            Ok(true) => {
                                d.state = DownloadState::Done;
                                d.total = Some(d.received);
                            }
                            // Stopped on purpose: pause already set the state (or it was removed).
                            Ok(false) => {}
                            Err(e) => {
                                d.state = DownloadState::Failed;
                                d.error = Some(e);
                            }
                        }
                    }
                    false
                }
            };
            if remove_file {
                let _ = tokio::task::spawn_blocking(move || remove_files(&file)).await;
            } else {
                me.mark_save(true);
            }
        });
    }

    /// Follow HTTP/HTTPS redirects by hand (carrying playback headers across CDN hops, like `probe.rs`).
    async fn send_with_redirects(
        &self,
        start_url: &str,
        headers: &[(String, String)],
        range: Option<u64>,
        stop: &StopSignal,
    ) -> std::result::Result<Option<reqwest::Response>, String> {
        let mut url = Url::parse(start_url).map_err(|_| "The source link isn't valid.".to_string())?;
        let mut hops = 0usize;
        loop {
            if stop.is_stopped() {
                return Ok(None);
            }
            let mut req = self.http().get(url.clone());
            if let Some(from) = range {
                req = req.header(header::RANGE, format!("bytes={from}-"));
            }
            for (k, v) in headers {
                req = req.header(k.as_str(), v.as_str());
            }
            let sent = tokio::select! {
                biased;
                _ = stop.cancelled() => return Ok(None),
                res = tokio::time::timeout(IDLE, req.send()) => res,
            };
            let res = match sent {
                Ok(Ok(r)) => r,
                Ok(Err(e)) => return Err(format!("Couldn't reach the source ({}).", describe_http_error(&e))),
                Err(_) => return Err("The source didn't answer in time.".into()),
            };
            let status = res.status();
            let next = status
                .is_redirection()
                .then(|| res.headers().get(header::LOCATION)?.to_str().ok().and_then(|l| url.join(l).ok()))
                .flatten();
            let Some(next) = next else {
                return Ok(Some(res));
            };
            if !matches!(next.scheme(), "http" | "https") {
                return Err("The source redirected to an unsupported link. Choose another source.".into());
            }
            hops += 1;
            if hops > MAX_REDIRECTS {
                return Err("The source redirected too many times. Choose another source.".into());
            }
            url = next;
        }
    }

    /// Sleep for `delay` unless `stop` is triggered first; returns `false` if stopped.
    async fn wait_or_stop(delay: Duration, stop: &StopSignal) -> bool {
        tokio::select! {
            biased;
            _ = stop.cancelled() => false,
            _ = tokio::time::sleep(delay) => !stop.is_stopped(),
        }
    }

    /// Copy the file down, automatically retrying transient CDN errors and mid-transfer network drops
    /// with Range resume. Ok(true) when finished, Ok(false) when stopped.
    async fn transfer(&self, file: &str, stop: &StopSignal) -> std::result::Result<bool, String> {
        let Some(d) = self.inner.locked().items.iter().find(|d| d.file == file).cloned() else {
            return Ok(false);
        };
        let path = part(file);
        if !cfg!(test) {
            if let Some(parent) = path.parent().map(Path::to_path_buf) {
                let full = tokio::task::spawn_blocking(move || crate::disk::is_disk_full(&parent))
                    .await
                    .unwrap_or(false);
                if full {
                    return Err("Low disk space (over 95% full). Free up space to continue downloading.".into());
                }
            }
        }
        // Finished just as it was paused, or paused by an older build that
        // wrote straight into `file`: carry on from there.
        let part_exists = tokio::fs::try_exists(&path).await.unwrap_or(false);
        let file_exists = if part_exists { false } else { tokio::fs::try_exists(file).await.unwrap_or(false) };
        if !part_exists && file_exists {
            tokio::fs::rename(file, &path).await.map_err(|e| format!("Couldn't write the file: {e}"))?;
        }

        let headers = polar_player::headers::playback_headers(&d.headers);
        let mut retries = 0usize;
        let mut skip_range_at_zero = false;
        let mut known_total = d.total;

        loop {
            if stop.is_stopped() {
                return Ok(false);
            }
            let have = tokio::fs::metadata(&path).await.map(|m| m.len()).unwrap_or(0);
            let ask_range = if have == 0 && skip_range_at_zero { None } else { Some(have) };

            let res = match self.send_with_redirects(&d.url, &headers, ask_range, stop).await {
                Ok(Some(r)) => r,
                Ok(None) => return Ok(false),
                Err(e) => {
                    if retries < MAX_RETRIES && Self::wait_or_stop(retry_delay(retries), stop).await {
                        retries += 1;
                        continue;
                    }
                    return Err(e);
                }
            };

            let status = res.status();
            // Everything was already here (it finished as it was paused).
            if status == StatusCode::RANGE_NOT_SATISFIABLE && have > 0 && known_total == Some(have) {
                return finish(&path, file).await;
            }
            // Some hosts reject `Range: bytes=0-` with 400/416/501 even though a plain GET succeeds.
            if have == 0
                && !skip_range_at_zero
                && matches!(
                    status,
                    StatusCode::BAD_REQUEST | StatusCode::RANGE_NOT_SATISFIABLE | StatusCode::NOT_IMPLEMENTED
                )
            {
                skip_range_at_zero = true;
                continue;
            }
            if !status.is_success() {
                if status == StatusCode::FORBIDDEN || status == StatusCode::GONE {
                    return Err("The source link expired. Choose another source.".into());
                }
                if status == StatusCode::UNAUTHORIZED {
                    return Err(
                        "The source rejected authorization (401). Check your add-on settings or choose another source."
                            .into(),
                    );
                }
                if status == StatusCode::NOT_FOUND {
                    return Err("This file is no longer available at the source (404). Choose another source.".into());
                }
                let body = res.text().await.unwrap_or_default();
                let said: String = body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(140).collect();
                if is_retryable_status(status)
                    && retries < MAX_RETRIES
                    && Self::wait_or_stop(retry_delay(retries), stop).await
                {
                    retries += 1;
                    continue;
                }
                if status == StatusCode::TOO_MANY_REQUESTS {
                    return Err("The source is rate-limiting downloads (429). Wait a moment and try again.".into());
                }
                return Err(if said.is_empty() {
                    format!("The source answered {status}.")
                } else {
                    format!("The source answered {status}: {said}")
                });
            }

            let ctype = res
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .and_then(|t| t.split(';').next())
                .map(|t| t.trim().to_ascii_lowercase())
                .unwrap_or_default();
            if is_manifest_type(&ctype) {
                return Err(
                    "This source is a segmented stream (HLS/DASH) and can't be saved as a single file. Choose a direct video source."
                        .into(),
                );
            }
            if is_error_page_type(&ctype) {
                return Err("The source returned a web page instead of a video file. Choose another source.".into());
            }

            // 206: the part asked for, which must start where the file ends.
            // 200: the whole file again (no range support).
            let range = res.headers().get(header::CONTENT_RANGE).and_then(|v| v.to_str().ok());
            let range = range.and_then(probe::content_range);
            let start = match (status, range) {
                (StatusCode::PARTIAL_CONTENT, Some((start, _))) if start == have || start == 0 => start,
                (StatusCode::PARTIAL_CONTENT, _) => {
                    return Err("The source sent the wrong part of the file. Start the download again.".into())
                }
                _ => 0,
            };
            let resumed = start > 0;
            let total = range.and_then(|(_, total)| total).or_else(|| res.content_length().map(|n| n + start));
            if total.is_some() {
                known_total = total;
            }
            // Catch ~100 KB "not ready / downloading" placeholder video clips from add-ons before saving garbage.
            if ctype.starts_with("video/") && total.is_some_and(|t| t < PLACEHOLDER_MAX_BYTES) {
                return Err("This source isn't ready yet (it sent a placeholder clip). Choose another source.".into());
            }

            self.update_file(
                file,
                |d| {
                    d.received = start;
                    d.total = total;
                },
                true,
            );

            let raw_file = tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(resumed)
                .truncate(!resumed)
                .open(&path)
                .await
                .map_err(|e| format!("Couldn't write the file: {e}"))?;
            // 256 KB buffer avoids a Tokio blocking-pool hop + write syscall per small HTTP chunk.
            let mut out = tokio::io::BufWriter::with_capacity(256 * 1024, raw_file);

            let mut res = res;
            let mut received = start;
            let mut bytes_this_attempt = 0u64;
            let mut sniff_buf: Vec<u8> = if start == 0 { Vec::with_capacity(256) } else { Vec::new() };
            let mut sniffed_ok = start > 0;
            let mut last_save = Instant::now();
            let mut last_progress = Instant::now();
            let mut drop_error: Option<String> = None;

            loop {
                if stop.is_stopped() {
                    let _ = out.flush().await;
                    return Ok(false);
                }
                let next_chunk = tokio::select! {
                    biased;
                    _ = stop.cancelled() => {
                        let _ = out.flush().await;
                        return Ok(false);
                    }
                    chunk = tokio::time::timeout(IDLE, res.chunk()) => chunk,
                };
                let Ok(chunk) = next_chunk else {
                    let _ = out.flush().await;
                    drop_error = Some("The source stopped sending.".into());
                    break;
                };
                match chunk {
                    // Paused while this chunk was on its way: it belongs to no one now.
                    Ok(Some(_)) if stop.is_stopped() => {
                        let _ = out.flush().await;
                        return Ok(false);
                    }
                    Ok(Some(bytes)) => {
                        // Sniff magic bytes at the start of the file to catch HLS manifests or HTML/JSON error pages
                        // sent under a misleading `application/octet-stream` or `video/*` header.
                        if !sniffed_ok {
                            let take = (256 - sniff_buf.len()).min(bytes.len());
                            sniff_buf.extend_from_slice(&bytes[..take]);
                            if sniff_buf.len() >= 64 || total.is_some_and(|t| (sniff_buf.len() as u64) >= t) {
                                sniffed_ok = true;
                                match probe::sniff_container(&sniff_buf) {
                                    Some(SniffedContainer::Hls | SniffedContainer::Dash) => {
                                        drop(out);
                                        let _ = tokio::fs::remove_file(&path).await;
                                        return Err(
                                            "This source is a segmented stream (HLS/DASH) and can't be saved as a single file. Choose a direct video source."
                                                .into(),
                                        );
                                    }
                                    Some(SniffedContainer::ErrorPage(_)) => {
                                        drop(out);
                                        let _ = tokio::fs::remove_file(&path).await;
                                        return Err(
                                            "The source returned a web page instead of a video file. Choose another source."
                                                .into(),
                                        );
                                    }
                                    _ => {}
                                }
                            }
                        }
                        out.write_all(&bytes).await.map_err(|e| format!("Couldn't write the file: {e}"))?;
                        received += bytes.len() as u64;
                        bytes_this_attempt += bytes.len() as u64;
                        if bytes_this_attempt >= PROGRESS_RESET_BYTES {
                            retries = 0;
                        }
                        let persist = last_save.elapsed() > Duration::from_secs(5);
                        if persist {
                            last_save = Instant::now();
                            let disk_full = if !cfg!(test) {
                                if let Some(parent) = path.parent().map(Path::to_path_buf) {
                                    tokio::task::spawn_blocking(move || crate::disk::is_disk_full(&parent))
                                        .await
                                        .unwrap_or(false)
                                } else {
                                    false
                                }
                            } else {
                                false
                            };
                            if disk_full {
                                let _ = out.flush().await;
                                self.update_file(file, |d| d.received = received, true);
                                return Err(
                                    "Low disk space (over 95% full). Free up space to continue downloading.".into()
                                );
                            }
                        }
                        // Throttle in-memory progress updates to ~6 Hz instead of locking/scanning on every HTTP chunk.
                        if persist || last_progress.elapsed() >= Duration::from_millis(150) {
                            last_progress = Instant::now();
                            self.update_file(file, |d| d.received = received, persist);
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        let _ = out.flush().await;
                        drop_error = Some(format!("The download was interrupted ({}).", describe_http_error(&e)));
                        break;
                    }
                }
            }

            out.flush().await.map_err(|e| format!("Couldn't write the file: {e}"))?;
            drop(out);
            self.update_file(file, |d| d.received = received, true);

            if let Some(err) = drop_error {
                if retries < MAX_RETRIES && Self::wait_or_stop(retry_delay(retries), stop).await {
                    retries += 1;
                    continue;
                }
                return Err(err);
            }
            if total.is_some_and(|t| received < t) {
                if retries < MAX_RETRIES && Self::wait_or_stop(retry_delay(retries), stop).await {
                    retries += 1;
                    continue;
                }
                return Err("The download ended early.".into());
            }
            return finish(&path, file).await;
        }
    }
}

/// The whole file is in `part`: give it its final name (retrying briefly for transient antivirus locks on Windows).
async fn finish(part: &Path, file: &str) -> std::result::Result<bool, String> {
    let waits = [Duration::from_millis(120), Duration::from_millis(300), Duration::from_millis(600)];
    let mut last_err = None;
    for (attempt, wait) in std::iter::once(Duration::ZERO).chain(waits).enumerate() {
        if attempt > 0 {
            tokio::time::sleep(wait).await;
        }
        match tokio::fs::rename(part, file).await {
            Ok(()) => return Ok(true),
            Err(e) => last_err = Some(e),
        }
    }
    Err(format!("Couldn't write the file: {}", last_err.unwrap()))
}

/// A file extension for what the source serves; mpv sniffs the real format anyway.
fn extension(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    for ext in ["mp4", "m4v", "webm", "avi", "mov", "ts"] {
        if path.ends_with(&format!(".{ext}")) {
            return ext;
        }
    }
    "mkv"
}

/// The file for a new download: named for what it is, with a number when that name is in use (a
/// file there or its `.part`, or another download's), so a restart never writes into a file an
/// older transfer still holds.
fn file_for(dir: &Path, req: &DownloadRequest, url: &str, others: &[String]) -> PathBuf {
    let stem = filenames::download_stem(&req.name, req.season, req.episode, req.episode_title.as_deref(), &req.quality);
    let name = filenames::free_name(&stem, extension(url), |f| {
        let p = dir.join(f);
        let s = p.to_string_lossy();
        p.exists() || part(&s).exists() || others.iter().any(|o| *o == s)
    });
    dir.join(name)
}

type Shared<'a> = State<'a, Arc<Downloads>>;

#[tauri::command(async)]
pub fn downloads_list(downloads: Shared<'_>) -> Vec<Download> {
    // Maintained in `Reverse(added_at)` order on load and insert, so polls avoid re-sorting.
    downloads.inner.locked().items.clone()
}

#[tauri::command]
pub async fn download_start(downloads: Shared<'_>, req: DownloadRequest) -> Result<Download> {
    let url = match resolve(req.stream.clone()) {
        Playable::Url { url } if !is_local(&url) => url,
        Playable::Url { .. } => return Err(CmdError::Unsupported("This is already on your device.".into())),
        Playable::External { .. } => {
            return Err(CmdError::Unsupported("This source plays in a browser and can't be downloaded.".into()))
        }
        Playable::Torrent {} => {
            return Err(CmdError::Unsupported("Torrent sources play in the player but can't be downloaded yet.".into()))
        }
        Playable::Unsupported { reason } => return Err(CmdError::Unsupported(reason)),
    };
    // Starting again replaces whatever was there (a failed or expired one).
    downloads.stop(&req.video_id);
    let added_at = now();
    let others: Vec<String> = downloads.inner.locked().items.iter().map(|d| d.file.clone()).collect();
    let dir = downloads.dir();
    let req_for_name = req.clone();
    let url_for_name = url.clone();
    let file = tokio::task::spawn_blocking(move || {
        let file = file_for(&dir, &req_for_name, &url_for_name, &others);
        std::fs::create_dir_all(&dir)
            .map_err(|e| CmdError::Save(format!("Couldn't create the downloads folder: {e}")))?;
        Ok::<PathBuf, CmdError>(file)
    })
    .await
    .map_err(|e| CmdError::Other(e.to_string()))??;
    let d = Download {
        id: req.video_id.clone(),
        meta_id: req.meta_id,
        ty: req.ty,
        name: req.name,
        poster: req.poster,
        background: req.background,
        logo: req.logo,
        season: req.season,
        episode: req.episode,
        episode_title: req.episode_title,
        thumbnail: req.thumbnail,
        quality: req.quality,
        url,
        file: file.to_string_lossy().into_owned(),
        received: 0,
        total: None,
        state: DownloadState::Downloading,
        error: None,
        added_at,
        headers: proxy_headers(&req.stream),
    };
    let old_file = {
        let mut inner = downloads.inner.locked();
        // The old file goes now if nothing holds it; a running transfer deletes it when it stops.
        let old = inner.items.iter().find(|x| x.id == d.id).map(|x| x.file.clone());
        if let Some(ref old_path) = old {
            inner.writers.remove(old_path);
        }
        inner.items.retain(|x| x.id != d.id);
        let pos = inner.items.partition_point(|x| x.added_at > d.added_at);
        inner.items.insert(pos, d.clone());
        old
    };
    if let Some(old_path) = old_file {
        let _ = tokio::task::spawn_blocking(move || remove_files(&old_path)).await;
    }
    downloads.mark_save(true);
    downloads.inner().spawn(d.id.clone());
    Ok(d)
}

#[tauri::command]
pub async fn download_pause(downloads: Shared<'_>, id: String) -> Result<()> {
    downloads.stop(&id);
    downloads.update(
        &id,
        |d| {
            if d.state == DownloadState::Downloading {
                d.state = DownloadState::Paused;
            }
        },
        true,
    );
    Ok(())
}

#[tauri::command]
pub async fn download_resume(downloads: Shared<'_>, id: String) -> Result<()> {
    if downloads.get(&id).is_some_and(|d| d.state != DownloadState::Done) {
        downloads.inner().spawn(id);
    }
    Ok(())
}

/// Show a download's file in Explorer / Finder. By id, so the webview can't point it anywhere else.
#[tauri::command]
pub async fn download_reveal(downloads: Shared<'_>, id: String) -> Result<()> {
    let file = downloads.get(&id).map(|d| d.file).ok_or_else(|| CmdError::NotFound("No such download.".into()))?;
    tokio::task::spawn_blocking(move || {
        // Unfinished, it is still the `.part` file.
        let shown = [PathBuf::from(&file), part(&file)].into_iter().find(|p| p.exists());
        let shown = shown.ok_or_else(|| CmdError::NotFound("The file isn't there any more.".into()))?;
        tauri_plugin_opener::reveal_item_in_dir(&shown).map_err(|e| CmdError::Other(e.to_string()))
    })
    .await
    .map_err(|e| CmdError::Other(e.to_string()))?
}

/// Where new downloads go, and how much room is left there (`None` when the OS won't say).
#[derive(Debug, Serialize)]
pub struct Storage {
    dir: String,
    free: Option<u64>,
    /// A folder chosen on this device, not the default.
    custom: bool,
}

#[tauri::command]
pub async fn downloads_storage(downloads: Shared<'_>) -> Result<Storage> {
    let downloads = downloads.inner().clone();
    Ok(tokio::task::spawn_blocking(move || storage(&downloads)).await.unwrap_or_else(|_| Storage {
        dir: String::new(),
        free: None,
        custom: false,
    }))
}

fn storage(downloads: &Downloads) -> Storage {
    let dir = downloads.dir();
    Storage {
        dir: dir.display().to_string(),
        free: crate::disk::free_bytes(&dir),
        custom: dir != downloads.default_dir,
    }
}

/// A storage volume of the app's own on Android (an SD card): a folder downloads may go to
/// without any storage permission.
#[derive(Debug, Clone, Serialize)]
pub struct Volume {
    path: String,
    label: String,
}

/// Android: the app's own folder on each removable volume (`/storage/<volume>/Android/data/<app>/files`,
/// made by `getExternalFilesDirs` in MainActivity.kt). Elsewhere none.
#[tauri::command]
pub async fn downloads_volumes(app: AppHandle) -> Vec<Volume> {
    tokio::task::spawn_blocking(move || volumes(&app)).await.unwrap_or_default()
}

#[cfg(target_os = "android")]
fn volumes(app: &AppHandle) -> Vec<Volume> {
    let id = app.config().identifier.clone();
    let Ok(entries) = std::fs::read_dir("/storage") else { return Vec::new() };
    let mut found: Vec<Volume> = entries
        .flatten()
        .filter(|e| !matches!(e.file_name().to_str(), Some("emulated" | "self")))
        .map(|e| e.path().join("Android").join("data").join(&id).join("files"))
        .filter(|p| p.is_dir())
        .map(|p| Volume { path: p.display().to_string(), label: "SD card".into() })
        .collect();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    if found.len() > 1 {
        for (i, v) in found.iter_mut().enumerate() {
            v.label = format!("SD card {}", i + 1);
        }
    }
    found
}

#[cfg(not(target_os = "android"))]
fn volumes(_: &AppHandle) -> Vec<Volume> {
    Vec::new()
}

/// Back to the default folder (`dir` none), or, on Android, one of `downloads_volumes`. A folder
/// anywhere else is chosen in the system's folder dialog (`downloads_pick_folder`), never named by
/// the page.
#[tauri::command]
pub async fn downloads_set_folder(app: AppHandle, downloads: Shared<'_>, dir: Option<String>) -> Result<Storage> {
    if cfg!(target_os = "ios") {
        return Err(CmdError::Unsupported("Downloads stay in the app's own folder on this device.".into()));
    }
    let downloads = downloads.inner().clone();
    tokio::task::spawn_blocking(move || {
        if let Some(dir) = &dir {
            if !volumes(&app).iter().any(|v| v.path == *dir) {
                return Err(CmdError::Unsupported("Choose a folder from the list.".into()));
            }
        }
        downloads.set_folder(dir.map(PathBuf::from)).map_err(CmdError::Save)?;
        Ok(storage(&downloads))
    })
    .await
    .map_err(|e| CmdError::Other(e.to_string()))?
}

/// Desktop: the system's folder dialog; the folder picked becomes where new downloads go. `None`
/// when it was cancelled.
#[tauri::command]
pub async fn downloads_pick_folder(app: AppHandle, downloads: Shared<'_>) -> Result<Option<Storage>> {
    #[cfg(desktop)]
    {
        use tauri_plugin_dialog::DialogExt;
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog().file().set_title("Download folder").set_directory(downloads.dir()).pick_folder(move |picked| {
            let _ = tx.send(picked);
        });
        let Some(picked) = rx.await.ok().flatten().and_then(|p| p.into_path().ok()) else { return Ok(None) };
        let downloads = downloads.inner().clone();
        let st = tokio::task::spawn_blocking(move || {
            downloads.set_folder(Some(picked)).map_err(CmdError::Save)?;
            Ok::<Storage, CmdError>(storage(&downloads))
        })
        .await
        .map_err(|e| CmdError::Other(e.to_string()))??;
        Ok(Some(st))
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, downloads);
        Err(CmdError::Unsupported("Choosing a folder isn't available on this device.".into()))
    }
}

/// Cancel and delete: the record and the file.
#[tauri::command]
pub async fn download_remove(downloads: Shared<'_>, id: String) -> Result<()> {
    downloads.stop(&id);
    let file = {
        let mut inner = downloads.inner.locked();
        let file = inner.items.iter().find(|d| d.id == id).map(|d| d.file.clone());
        if let Some(ref f) = file {
            inner.writers.remove(f);
        }
        inner.items.retain(|d| d.id != id);
        file
    };
    downloads.mark_save(true);
    if let Some(file) = file {
        let _ = tokio::task::spawn_blocking(move || remove_files(&file)).await;
    }
    Ok(())
}

/// Called once at startup so the managed state exists before any command runs. `app_data` is
/// where earlier versions kept the list and files (the roaming folder on Windows).
pub fn manage(app: &AppHandle, app_data: &Path) -> tauri::Result<()> {
    let state = app.path().app_local_data_dir()?.join("downloads");
    #[cfg(not(target_os = "ios"))]
    let dir = app.path().video_dir().map(|v| v.join("Polarity")).unwrap_or_else(|_| state.clone());
    #[cfg(target_os = "ios")]
    let dir = ios_dir(&state);
    let downloads = Arc::new(Downloads::load_deferred(&state, dir, Some(&app_data.join("downloads"))));
    let bg = downloads.clone();
    tauri::async_runtime::spawn_blocking(move || bg.reconcile_missing_files());
    app.manage(downloads);
    Ok(())
}

/// iOS has no Movies folder for apps: downloads stay in the app's own folder, out of iCloud
/// and computer backups (they can be downloaded again; backing them up would fill the
/// user's iCloud storage).
#[cfg(target_os = "ios")]
fn ios_dir(state: &Path) -> PathBuf {
    extern "C" {
        // src/ios/files.m
        fn polar_exclude_from_backup(path: *const std::ffi::c_char) -> std::ffi::c_int;
    }
    let _ = std::fs::create_dir_all(state);
    match std::ffi::CString::new(state.to_string_lossy().as_bytes()) {
        Ok(path) if unsafe { polar_exclude_from_backup(path.as_ptr()) } == 1 => {}
        _ => tracing::warn!("downloads may be backed up: couldn't exclude their folder"),
    }
    state.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;

    const FILE: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

    /// How the test server answers a `Range: bytes=N-` request.
    #[derive(Clone, Copy)]
    enum Answer {
        /// 206 from N, as asked.
        Ranges,
        /// 200 with the whole file: no range support.
        Whole,
        /// 206, but from a place nobody asked for.
        WrongPart,
        /// 416: N is past the end.
        PastEnd,
        Status(u16),
        /// Drops the connection mid-file on hit 1, serves the rest on hit 2.
        DropOnceThenResume,
        /// Refuses `Range: bytes=0-` with 400, answers 200 to plain GET.
        RefuseRangeZero,
        /// Answers 503 on hit 1, 206 on hit 2.
        RetryThenRanges,
        /// Returns an HLS playlist under a misleading 200 OK.
        HlsManifest,
        /// Returns an HTML error page under 200 OK.
        HtmlErrorPage,
    }

    async fn serve(answer: Answer) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let hit = hits.fetch_add(1, Ordering::Relaxed);
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                let has_range = request.lines().any(|l| l.starts_with("range: bytes="));
                let from: usize = request
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes="))
                    .and_then(|r| r.trim_end_matches('-').parse().ok())
                    .unwrap_or(0);
                let len = FILE.len();
                let (head, body, advertised_len): (String, &[u8], Option<usize>) = match answer {
                    Answer::Ranges => (
                        format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{len}", len - 1),
                        &FILE[from..],
                        None,
                    ),
                    Answer::Whole => ("200 OK".into(), FILE, None),
                    Answer::WrongPart => {
                        (format!("206 Partial Content\r\nContent-Range: bytes 3-{}/{len}", len - 1), &FILE[3..], None)
                    }
                    Answer::PastEnd => {
                        (format!("416 Range Not Satisfiable\r\nContent-Range: bytes */{len}"), b"", None)
                    }
                    Answer::Status(code) => (format!("{code} X"), b"link gone", None),
                    Answer::DropOnceThenResume if hit == 0 => (
                        format!("206 Partial Content\r\nContent-Range: bytes 0-{}/{len}", len - 1),
                        &FILE[..12],
                        Some(len),
                    ),
                    Answer::DropOnceThenResume => (
                        format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{len}", len - 1),
                        &FILE[from..],
                        None,
                    ),
                    Answer::RefuseRangeZero if has_range => ("400 Bad Request".into(), b"no range", None),
                    Answer::RefuseRangeZero => ("200 OK".into(), FILE, None),
                    Answer::RetryThenRanges if hit == 0 => ("503 Busy".into(), b"warming", None),
                    Answer::RetryThenRanges => (
                        format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{len}", len - 1),
                        &FILE[from..],
                        None,
                    ),
                    Answer::HlsManifest => (
                        "200 OK\r\nContent-Type: application/octet-stream".into(),
                        b"#EXTM3U\n#EXT-X-VERSION:3\n#EXTINF:6.0,\nseg0.ts\n",
                        None,
                    ),
                    Answer::HtmlErrorPage => (
                        "200 OK\r\nContent-Type: application/octet-stream".into(),
                        b"<!doctype html><html><body>Access denied</body></html>",
                        None,
                    ),
                };
                let content_len = advertised_len.unwrap_or(body.len());
                let response = format!("HTTP/1.1 {head}\r\nContent-Length: {content_len}\r\nConnection: close\r\n\r\n");
                let _ = sock.write_all(response.as_bytes()).await;
                let _ = sock.write_all(body).await;
                let _ = sock.shutdown().await;
            }
        });
        base
    }

    /// A download record whose `.part` already holds `have` bytes.
    fn setup(name: &str, url: String, have: usize, total: Option<u64>) -> (Downloads, String) {
        let dir = std::env::temp_dir().join(format!("polar-downloads-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("downloads")).unwrap();
        let downloads = Downloads::load(&dir.join("downloads"), dir.join("downloads"), None);
        let file = dir.join("downloads").join("tt1-1.mp4").to_string_lossy().into_owned();
        if have > 0 {
            std::fs::write(part(&file), &FILE[..have]).unwrap();
        }
        let d = Download {
            id: "tt1".into(),
            meta_id: "tt1".into(),
            ty: "movie".into(),
            name: "Sintel".into(),
            poster: None,
            background: None,
            logo: None,
            season: None,
            episode: None,
            episode_title: None,
            thumbnail: None,
            quality: "1080p".into(),
            url,
            file: file.clone(),
            received: have as u64,
            total,
            state: DownloadState::Paused,
            error: None,
            added_at: 0,
            headers: HashMap::new(),
        };
        downloads.inner.locked().items.push(d);
        (downloads, file)
    }

    async fn run(
        name: &str,
        answer: Answer,
        have: usize,
        total: Option<u64>,
    ) -> (std::result::Result<bool, String>, Downloads, String) {
        let url = format!("{}/film.mp4", serve(answer).await);
        let (downloads, file) = setup(name, url, have, total);
        let outcome = downloads.transfer(&file, &StopSignal::new()).await;
        (outcome, downloads, file)
    }

    #[tokio::test]
    async fn a_resume_appends_the_rest_and_gives_the_file_its_name() {
        let (outcome, downloads, file) = run("resume", Answer::Ranges, 10, None).await;
        assert_eq!(outcome, Ok(true));
        assert_eq!(std::fs::read(&file).unwrap(), FILE);
        assert!(!part(&file).exists());
        let d = downloads.get("tt1").unwrap();
        assert_eq!((d.received, d.total), (FILE.len() as u64, Some(FILE.len() as u64)));
    }

    #[tokio::test]
    async fn a_server_without_ranges_starts_the_file_over() {
        let (outcome, _, file) = run("whole", Answer::Whole, 10, None).await;
        assert_eq!(outcome, Ok(true));
        assert_eq!(std::fs::read(&file).unwrap(), FILE);
    }

    #[tokio::test]
    async fn the_wrong_part_is_refused_and_the_partial_file_kept() {
        let (outcome, _, file) = run("wrong", Answer::WrongPart, 10, None).await;
        assert!(outcome.unwrap_err().contains("wrong part"));
        assert_eq!(std::fs::read(part(&file)).unwrap(), &FILE[..10]);
    }

    #[tokio::test]
    async fn everything_already_here_just_finishes() {
        let (outcome, _, file) = run("past", Answer::PastEnd, FILE.len(), Some(FILE.len() as u64)).await;
        assert_eq!(outcome, Ok(true));
        assert_eq!(std::fs::read(&file).unwrap(), FILE);
    }

    /// A finished download of `id` with its file in `dir`.
    fn finished(id: &str, dir: &Path) -> Download {
        let file = dir.join(format!("{}.mkv", id.replace(':', "-"))).to_string_lossy().into_owned();
        Download { state: DownloadState::Done, ..record(id, file) }
    }

    fn record(id: &str, file: String) -> Download {
        Download {
            id: id.into(),
            meta_id: "tt0000000".into(),
            ty: "series".into(),
            name: "The Lantern Keepers".into(),
            poster: None,
            background: None,
            logo: None,
            season: Some(1),
            episode: Some(1),
            episode_title: None,
            thumbnail: None,
            quality: "1080p".into(),
            url: "https://media.example.com/film.mkv".into(),
            file,
            received: 3,
            total: Some(3),
            state: DownloadState::Paused,
            error: None,
            added_at: 0,
            headers: HashMap::new(),
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("polar-downloads-folder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_new_folder_takes_new_downloads_and_the_old_files_stay_put() {
        let root = scratch("move");
        let (state, default, chosen) = (root.join("state"), root.join("Videos"), root.join("Elsewhere"));
        std::fs::create_dir_all(&default).unwrap();
        let downloads = Downloads::load(&state, default.clone(), None);
        let old = finished("tt0000000:1:1", &default);
        std::fs::write(&old.file, b"abc").unwrap();
        {
            let mut inner = downloads.inner.locked();
            inner.items.push(old.clone());
            downloads.save(&inner.items);
        }

        assert_eq!(downloads.set_folder(Some(chosen.clone())), Ok(chosen.clone()));
        assert_eq!(downloads.dir(), chosen);
        assert!(
            chosen.is_dir() && std::fs::read_dir(&chosen).unwrap().next().is_none(),
            "the check leaves nothing behind"
        );
        let req: DownloadRequest = serde_json::from_value(serde_json::json!({
            "metaId": "tt0000000", "type": "series", "videoId": "tt0000000:1:2", "name": "The Lantern Keepers",
            "season": 1, "episode": 2, "quality": "1080p", "stream": { "url": "https://media.example.com/film.mkv" }
        }))
        .unwrap();
        assert!(file_for(&downloads.dir(), &req, "https://media.example.com/film.mkv", &[]).starts_with(&chosen));
        // The one already downloaded keeps its path and still plays.
        assert!(downloads.owns(&old.file));
        assert!(storage(&downloads).custom);

        // Kept on this device: the next start uses it, with the old record intact.
        let again = Downloads::load(&state, default.clone(), None);
        assert_eq!(again.dir(), chosen);
        assert_eq!(again.get(&old.id).map(|d| d.file), Some(old.file.clone()));

        // And back to the default.
        assert_eq!(again.set_folder(None), Ok(default.clone()));
        assert!(!state.join("folder.json").exists());
        assert!(!storage(&again).custom);
        assert_eq!(Downloads::load(&state, default.clone(), None).dir(), default);
    }

    #[test]
    fn a_folder_that_cant_be_written_is_refused() {
        let root = scratch("refuse");
        let default = root.join("Videos");
        let downloads = Downloads::load(&root.join("state"), default.clone(), None);
        // A file where the folder would be: nothing can be made inside it.
        let blocker = root.join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        assert!(downloads.set_folder(Some(blocker.join("inside"))).is_err());
        assert!(downloads.set_folder(Some(PathBuf::from("relative/folder"))).is_err());
        assert_eq!(downloads.dir(), default);
        assert!(!root.join("state").join("folder.json").exists());
    }

    #[test]
    fn a_download_on_a_missing_drive_is_kept_and_a_deleted_one_dropped() {
        let root = scratch("missing");
        let state = root.join("state");
        let here = root.join("Videos");
        std::fs::create_dir_all(&here).unwrap();
        let downloads = Downloads::load(&state, here.clone(), None);
        let deleted = finished("tt0000000:1:1", &here);
        let away = finished("tt0000000:1:2", &root.join("card-not-inserted"));
        {
            let mut inner = downloads.inner.locked();
            inner.items.extend([deleted.clone(), away.clone()]);
            downloads.save(&inner.items);
        }
        let again = Downloads::load(&state, here, None);
        assert!(again.get(&deleted.id).is_none());
        assert!(again.get(&away.id).is_some());
    }

    #[tokio::test]
    async fn an_expired_link_says_so_and_other_errors_quote_the_server() {
        let (outcome, _, _) = run("expired", Answer::Status(403), 0, None).await;
        assert!(outcome.unwrap_err().contains("expired"));
        let (outcome, _, _) = run("busy", Answer::Status(503), 0, None).await;
        let message = outcome.unwrap_err();
        assert!(message.contains("503") && message.contains("link gone"), "{message}");
    }

    #[tokio::test]
    async fn mid_transfer_drop_auto_resumes_and_completes() {
        let (outcome, _, file) = run("drop-resume", Answer::DropOnceThenResume, 0, None).await;
        assert_eq!(outcome, Ok(true));
        assert_eq!(std::fs::read(&file).unwrap(), FILE);
    }

    #[tokio::test]
    async fn transient_503_and_range_zero_refusal_recover_automatically() {
        let (outcome, _, file) = run("retry-503", Answer::RetryThenRanges, 0, None).await;
        assert_eq!(outcome, Ok(true));
        assert_eq!(std::fs::read(&file).unwrap(), FILE);

        let (outcome, _, file) = run("no-range-0", Answer::RefuseRangeZero, 0, None).await;
        assert_eq!(outcome, Ok(true));
        assert_eq!(std::fs::read(&file).unwrap(), FILE);
    }

    #[tokio::test]
    async fn hls_manifests_and_html_pages_are_rejected_with_clear_errors() {
        let (outcome, _, file) = run("hls", Answer::HlsManifest, 0, None).await;
        assert!(outcome.unwrap_err().contains("HLS/DASH"));
        assert!(!Path::new(&file).exists() && !part(&file).exists());

        let (outcome, _, file) = run("html", Answer::HtmlErrorPage, 0, None).await;
        assert!(outcome.unwrap_err().contains("web page"));
        assert!(!Path::new(&file).exists() && !part(&file).exists());
    }
}
