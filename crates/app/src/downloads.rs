//! Tauri-free offline downloads manager (`downloads.json`) shared by desktop, Android, and Apple apps.
//!
//! Writes to `<file>.part` and atomically renames on completion (with brief Windows antivirus retries).
//! Supports HTTP `Range` resume, manual redirect traversal preserving playback headers, container
//! magic-byte sniffing (`polar_addon::probe`) to reject HLS/DASH/HTML error pages, optional device-local
//! folder overrides (`folder.json`), and throttled [`AppEvent::DownloadsChanged`] notifications.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use polar_addon::probe::{self, SniffedContainer};
use polar_library::filenames;
use polar_library::opened::{self, Opened};
use polar_library::saver::write_atomic;
use reqwest::{header, StatusCode, Url};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;

use crate::core::AppError;
use crate::locks::Locked;
use crate::platform::{AppEvent, EventSink};
use crate::store::now;

const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 10;
const MAX_RETRIES: usize = 3;
const MAX_ERROR_BODY_BYTES: usize = 4096;
const PROGRESS_RESET_BYTES: u64 = 1024 * 1024;
const PLACEHOLDER_MAX_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadState {
    Downloading,
    Paused,
    Done,
    Failed,
}

#[derive(Debug, Clone, Default)]
pub struct StartDownloadRequest {
    pub meta_id: String,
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
    pub quality: String,
    pub url: String,
    pub headers: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: String,
    pub meta_id: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    #[serde(default)]
    pub logo: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    pub quality: String,
    pub url: String,
    pub file: String,
    pub received: u64,
    pub total: Option<u64>,
    pub state: DownloadState,
    pub error: Option<String>,
    pub added_at: u64,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub headers: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadsStorageInfo {
    pub dir: String,
    pub used_bytes: u64,
    pub completed_count: u32,
    pub active_count: u32,
}

pub type DiskFullCheck = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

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
        let notified = self.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if self.is_stopped() {
            return;
        }
        notified.await;
    }
}

#[derive(Default)]
struct Inner {
    items: Vec<DownloadItem>,
    running: HashMap<String, Arc<StopSignal>>,
    writers: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
}

const FOLDER_FILE: &str = "folder.json";

#[derive(Serialize, Deserialize)]
struct ChosenFolder {
    dir: PathBuf,
}

fn folder_read(state: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(state.join(FOLDER_FILE)).ok()?;
    serde_json::from_slice::<ChosenFolder>(&bytes).ok().map(|c| c.dir).filter(|d| d.is_absolute())
}

fn folder_write(state: &Path, dir: Option<&PathBuf>) -> Result<(), String> {
    let path = state.join(FOLDER_FILE);
    let save_err = |e: std::io::Error| format!("Couldn't save the choice: {e}");
    match dir {
        None => match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(save_err(e)),
            _ => Ok(()),
        },
        Some(dir) => {
            let json = serde_json::to_vec(&ChosenFolder { dir: dir.clone() }).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(state).map_err(save_err)?;
            write_atomic(&path, &json).map_err(save_err)
        }
    }
}

fn folder_writable(dir: &Path) -> Result<(), String> {
    let refuse = |e: std::io::Error| format!("Downloads can't be saved in {}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(refuse)?;
    let probe = dir.join(".polarity-write-check");
    std::fs::write(&probe, b"ok").map_err(refuse)?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

pub struct DownloadsManager {
    dir: Mutex<PathBuf>,
    default_dir: PathBuf,
    state_dir: PathBuf,
    state_path: PathBuf,
    inner: Mutex<Inner>,
    /// Serializes `downloads.json` disk writes so concurrent snapshots never overwrite newer state.
    /// Lock order: always acquire `write_lock` before `inner` (never `inner` before `write_lock`).
    write_lock: Mutex<()>,
    http: OnceLock<reqwest::Client>,
    events: Arc<dyn EventSink>,
    problem: Option<String>,
    is_disk_full: Option<DiskFullCheck>,
}

/// True for a path on this machine (what a finished download plays from), not a URL.
pub fn is_local(url: &str) -> bool {
    !url.contains("://") && Path::new(url).is_absolute()
}

pub fn part_path(file: &str) -> PathBuf {
    PathBuf::from(format!("{file}.part"))
}

fn remove_files(file: &str) {
    let _ = std::fs::remove_file(file);
    let _ = std::fs::remove_file(part_path(file));
}

fn folder_present(file: &str) -> bool {
    Path::new(file).parent().is_some_and(Path::is_dir)
}

fn extension_for(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    ["mp4", "m4v", "webm", "avi", "mov", "ts"]
        .into_iter()
        .find(|ext| path.ends_with(&format!(".{ext}")))
        .unwrap_or("mkv")
}

pub fn file_for(dir: &Path, req: &StartDownloadRequest, others: &[String]) -> PathBuf {
    let stem = filenames::download_stem(&req.name, req.season, req.episode, req.episode_title.as_deref(), &req.quality);
    let name = filenames::free_name(&stem, extension_for(&req.url), |f| {
        let p = dir.join(f);
        let s = p.to_string_lossy();
        p.exists() || part_path(&s).exists() || others.iter().any(|o| *o == s)
    });
    dir.join(name)
}

fn is_manifest_type(content_type: &str) -> bool {
    let t = content_type.to_ascii_lowercase();
    t.contains("mpegurl") || t.contains("dash+xml")
}

fn is_error_page_type(content_type: &str) -> bool {
    let t = content_type.to_ascii_lowercase();
    !is_manifest_type(&t) && (t.starts_with("text/") || t.contains("json") || t.contains("xml"))
}

fn is_retryable_status(status: StatusCode) -> bool {
    status.is_server_error()
        || matches!(
            status,
            StatusCode::BAD_REQUEST
                | StatusCode::REQUEST_TIMEOUT
                | StatusCode::TOO_EARLY
                | StatusCode::TOO_MANY_REQUESTS
        )
}

fn retry_delay(attempt: usize) -> Duration {
    if cfg!(test) {
        Duration::from_millis(10)
    } else {
        [Duration::from_millis(800), Duration::from_secs(2), Duration::from_secs(4)][attempt.min(2)]
    }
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

const ERR_DISK_FULL: &str = "Low disk space (over 95% full). Free up space to continue downloading.";
const ERR_HLS: &str =
    "This source is a segmented stream (HLS/DASH) and can't be saved as a single file. Choose a direct video source.";
const ERR_WEB_PAGE: &str = "The source returned a web page instead of a video file. Choose another source.";

fn sniff_reject_reason(buf: &[u8]) -> Option<&'static str> {
    match probe::sniff_container(buf) {
        Some(SniffedContainer::Hls | SniffedContainer::Dash) => Some(ERR_HLS),
        Some(SniffedContainer::ErrorPage(_)) => Some(ERR_WEB_PAGE),
        _ => None,
    }
}

async fn read_error_snippet(mut res: reqwest::Response, stop: &StopSignal) -> Option<String> {
    let mut buf = Vec::with_capacity(512);
    let deadline = tokio::time::Instant::now() + IDLE_TIMEOUT;
    while buf.len() < MAX_ERROR_BODY_BYTES {
        if stop.is_stopped() {
            return None;
        }
        let next = tokio::select! {
            biased;
            _ = stop.cancelled() => return None,
            chunk = tokio::time::timeout_at(deadline, res.chunk()) => chunk,
        };
        match next {
            Ok(Ok(Some(bytes))) => {
                let take = (MAX_ERROR_BODY_BYTES - buf.len()).min(bytes.len());
                buf.extend_from_slice(&bytes[..take]);
                if buf.len() >= MAX_ERROR_BODY_BYTES {
                    break;
                }
            }
            _ => break,
        }
    }
    let body = String::from_utf8_lossy(&buf);
    Some(body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(140).collect())
}

struct WriterEntryGuard {
    mgr: Arc<DownloadsManager>,
    file: String,
    writer: Arc<tokio::sync::Mutex<()>>,
}

impl Drop for WriterEntryGuard {
    fn drop(&mut self) {
        let should_clean_files = {
            let mut inner = self.mgr.inner.locked();
            let is_last_holder = inner
                .writers
                .get(&self.file)
                .is_some_and(|w| Arc::ptr_eq(w, &self.writer) && Arc::strong_count(w) == 2);
            if !is_last_holder {
                return;
            }
            let in_use_by_item = inner.items.iter().any(|d| d.file == self.file);
            if !in_use_by_item {
                true
            } else {
                inner.writers.remove(&self.file);
                false
            }
        };
        if should_clean_files {
            remove_files(&self.file);
            let mut inner = self.mgr.inner.locked();
            if inner.writers.get(&self.file).is_some_and(|w| Arc::ptr_eq(w, &self.writer) && Arc::strong_count(w) == 2)
            {
                inner.writers.remove(&self.file);
            }
        }
    }
}

fn write_err(e: impl std::fmt::Display) -> String {
    format!("Couldn't write the file: {e}")
}

async fn should_retry(retries: &mut usize, stop: &StopSignal) -> bool {
    if *retries < MAX_RETRIES && DownloadsManager::wait_or_stop(retry_delay(*retries), stop).await {
        *retries += 1;
        true
    } else {
        false
    }
}

async fn finish(part: &Path, file: &str) -> Result<bool, String> {
    let waits = [Duration::ZERO, Duration::from_millis(120), Duration::from_millis(300), Duration::from_millis(600)];
    let mut last_err = None;
    for wait in waits {
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        match tokio::fs::rename(part, file).await {
            Ok(()) => return Ok(true),
            Err(e) => last_err = Some(e),
        }
    }
    Err(write_err(last_err.unwrap()))
}

impl DownloadsManager {
    pub fn open(data_dir: &Path, downloads_dir: PathBuf, events: Arc<dyn EventSink>) -> Arc<Self> {
        Self::open_with(data_dir, downloads_dir, None, events, None)
    }

    pub fn open_with(
        state_dir: &Path,
        default_dir: PathBuf,
        legacy_dir: Option<&Path>,
        events: Arc<dyn EventSink>,
        is_disk_full: Option<DiskFullCheck>,
    ) -> Arc<Self> {
        Self::open_inner(state_dir, default_dir, legacy_dir, events, is_disk_full, true)
    }

    pub fn open_deferred(
        state_dir: &Path,
        default_dir: PathBuf,
        legacy_dir: Option<&Path>,
        events: Arc<dyn EventSink>,
        is_disk_full: Option<DiskFullCheck>,
    ) -> Arc<Self> {
        Self::open_inner(state_dir, default_dir, legacy_dir, events, is_disk_full, false)
    }

    fn open_inner(
        state_dir: &Path,
        default_dir: PathBuf,
        legacy_dir: Option<&Path>,
        events: Arc<dyn EventSink>,
        is_disk_full: Option<DiskFullCheck>,
        reconcile_now: bool,
    ) -> Arc<Self> {
        let state_path = state_dir.join("downloads.json");
        if let Some(old) = legacy_dir.map(|l| l.join("downloads.json")) {
            if let Err(e) = polar_library::moved::take_over(&old, &state_path) {
                tracing::warn!("couldn't move the downloads list: {e}");
            }
        }
        let (mut items, problem): (Vec<DownloadItem>, _) = match opened::open(std::fs::read(&state_path)) {
            Opened::Data(items) => (items, None),
            Opened::Fresh => (Vec::new(), None),
            Opened::Corrupt(e) => {
                match std::fs::copy(&state_path, state_path.with_extension(format!("corrupt-{}.json", now()))) {
                    Ok(_) => (Vec::new(), None),
                    Err(copy) => (
                        Vec::new(),
                        Some(format!("{} is damaged ({e}) and couldn't be backed up ({copy})", state_path.display())),
                    ),
                }
            }
            Opened::Unreadable(e) => (Vec::new(), Some(format!("{} couldn't be read ({e})", state_path.display()))),
        };
        if let Some(problem) = &problem {
            tracing::error!("{problem}; not saving the downloads list over it");
        }
        for d in &mut items {
            if d.state == DownloadState::Downloading {
                d.state = DownloadState::Paused;
            }
        }
        if reconcile_now {
            items.retain(|d| d.state != DownloadState::Done || Path::new(&d.file).exists() || !folder_present(&d.file));
        }

        let chosen = folder_read(state_dir);
        if let Some(ref dir) = chosen {
            if !dir.is_dir() {
                tracing::warn!("configured downloads folder is currently unavailable; keeping saved path");
            }
        }

        Arc::new(Self {
            dir: Mutex::new(chosen.unwrap_or_else(|| default_dir.clone())),
            default_dir,
            state_dir: state_dir.to_owned(),
            state_path,
            inner: Mutex::new(Inner { items, ..Inner::default() }),
            write_lock: Mutex::new(()),
            http: OnceLock::new(),
            events,
            problem,
            is_disk_full,
        })
    }

    fn http(&self) -> &reqwest::Client {
        self.http.get_or_init(|| {
            reqwest::Client::builder()
                .user_agent("mpv")
                .connect_timeout(Duration::from_secs(15))
                .http2_adaptive_window(true)
                .tcp_keepalive(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap_or_default()
        })
    }

    /// Reconciles finished download records against disk off the main thread.
    pub fn reconcile_missing_files(&self) {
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
            self.persist_state();
        }
    }

    /// Ensures any in-flight `downloads.json` write has completed (called on app exit).
    pub fn flush(&self) {
        self.persist_state();
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn dir(&self) -> PathBuf {
        self.dir.locked().clone()
    }

    pub fn is_custom_dir(&self) -> bool {
        *self.dir.locked() != self.default_dir
    }

    pub fn set_folder(&self, dir: Option<PathBuf>) -> Result<PathBuf, String> {
        let dir = dir.unwrap_or_else(|| self.default_dir.clone());
        if !dir.is_absolute() {
            return Err("Choose a folder on this device.".into());
        }
        if dir != self.default_dir {
            folder_writable(&dir)?;
        }
        folder_write(&self.state_dir, (dir != self.default_dir).then_some(&dir))?;
        *self.dir.locked() = dir.clone();
        Ok(dir)
    }

    pub fn owns(&self, path: &str) -> bool {
        is_local(path) && self.inner.locked().items.iter().any(|d| d.state == DownloadState::Done && d.file == path)
    }

    pub fn list(&self) -> Vec<DownloadItem> {
        let mut items = self.inner.locked().items.clone();
        items.sort_by_key(|d| std::cmp::Reverse(d.added_at));
        items
    }

    pub fn get(&self, video_id: &str) -> Option<DownloadItem> {
        self.inner.locked().items.iter().find(|d| d.id == video_id).cloned()
    }

    pub fn storage_info(&self) -> DownloadsStorageInfo {
        let items = self.inner.locked().items.clone();
        let (mut used, mut completed, mut active) = (0u64, 0u32, 0u32);
        for d in &items {
            let path = if d.state == DownloadState::Done { PathBuf::from(&d.file) } else { part_path(&d.file) };
            used = used.saturating_add(std::fs::metadata(&path).map(|m| m.len()).unwrap_or(d.received));
            match d.state {
                DownloadState::Done => completed += 1,
                DownloadState::Downloading => active += 1,
                DownloadState::Paused | DownloadState::Failed => {}
            }
        }
        DownloadsStorageInfo {
            dir: self.dir().display().to_string(),
            used_bytes: used,
            completed_count: completed,
            active_count: active,
        }
    }

    pub fn start(self: &Arc<Self>, req: StartDownloadRequest) -> Result<DownloadItem, AppError> {
        if !polar_player::allow::is_web_url(&req.url) {
            return Err(AppError::Unsupported("Only direct HTTP/HTTPS video sources can be downloaded.".into()));
        }
        self.stop(&req.video_id);
        let dir = self.dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| AppError::Storage(format!("Couldn't create the downloads folder: {e}")))?;

        let (item, old_file_to_remove) = {
            let mut inner = self.inner.locked();
            let others: Vec<String> =
                inner.items.iter().map(|d| d.file.clone()).chain(inner.writers.keys().cloned()).collect();
            let file = file_for(&dir, &req, &others);

            let item = DownloadItem {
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
                url: req.url,
                file: file.to_string_lossy().into_owned(),
                received: 0,
                total: None,
                state: DownloadState::Downloading,
                error: None,
                added_at: now(),
                headers: req.headers,
            };

            let old = inner.items.iter().find(|x| x.id == item.id).map(|x| x.file.clone());
            inner.items.retain(|x| x.id != item.id);
            inner.items.push(item.clone());
            // Keep any active `writers` entry alive until its exiting task drops `_writing` and
            // cleans up the old path; only remove files immediately when no writer holds the path.
            let old_unowned = old.filter(|old_path| !inner.writers.contains_key(old_path));
            (item, old_unowned)
        };
        if let Some(old_path) = old_file_to_remove {
            remove_files(&old_path);
        }
        self.persist_state();

        self.spawn_transfer(item.id.clone());
        self.events.emit(AppEvent::DownloadsChanged);
        Ok(item)
    }

    pub fn pause(&self, video_id: &str) {
        self.stop(video_id);
        self.update_matching(
            |d| d.id == video_id,
            |d| {
                if d.state == DownloadState::Downloading {
                    d.state = DownloadState::Paused;
                }
            },
            true,
        );
        self.events.emit(AppEvent::DownloadsChanged);
    }

    pub fn resume(self: &Arc<Self>, video_id: &str) {
        if self.get(video_id).is_some_and(|d| d.state != DownloadState::Done) {
            self.spawn_transfer(video_id.to_owned());
            self.events.emit(AppEvent::DownloadsChanged);
        }
    }

    pub fn delete(&self, video_id: &str) -> bool {
        self.stop(video_id);
        let (removed, file_to_remove_now) = {
            let mut inner = self.inner.locked();
            let file = inner.items.iter().find(|d| d.id == video_id).map(|d| d.file.clone());
            if let Some(f) = file {
                inner.items.retain(|d| d.id != video_id);
                // Keep `writers` entry alive while an active task still holds `_writing`; the
                // exiting task removes the files and prunes `writers` once `_writing` drops.
                let unowned = (!inner.writers.contains_key(&f)).then_some(f);
                (true, unowned)
            } else {
                (false, None)
            }
        };
        if removed {
            self.persist_state();
            if let Some(f) = file_to_remove_now {
                remove_files(&f);
            }
            self.events.emit(AppEvent::DownloadsChanged);
            true
        } else {
            false
        }
    }

    fn write_json(&self, bytes: &[u8]) {
        if let Err(e) = write_atomic(&self.state_path, bytes) {
            tracing::warn!("the downloads list wasn't saved: {e}");
        }
    }

    #[cfg(test)]
    fn save(&self, items: &[DownloadItem]) {
        if self.problem.is_none() {
            if let Ok(bytes) = serde_json::to_vec(items) {
                self.write_json(&bytes);
            }
        }
    }

    fn persist_state(&self) {
        if self.problem.is_some() {
            return;
        }
        let _write = self.write_lock.locked();
        let bytes = {
            let inner = self.inner.locked();
            serde_json::to_vec(&inner.items).ok()
        };
        if let Some(bytes) = bytes {
            self.write_json(&bytes);
        }
    }

    async fn persist_state_async(self: &Arc<Self>) {
        let me = self.clone();
        let _ = tokio::task::spawn_blocking(move || me.persist_state()).await;
    }

    fn update_matching(&self, pred: impl Fn(&DownloadItem) -> bool, f: impl FnOnce(&mut DownloadItem), persist: bool) {
        {
            let mut inner = self.inner.locked();
            if let Some(d) = inner.items.iter_mut().find(|d| pred(d)) {
                f(d);
            }
        }
        if persist {
            self.persist_state();
        }
    }

    async fn update_file_async(self: &Arc<Self>, file: &str, f: impl FnOnce(&mut DownloadItem), persist: bool) {
        {
            let mut inner = self.inner.locked();
            if let Some(d) = inner.items.iter_mut().find(|d| d.file == file) {
                f(d);
            }
        }
        if persist {
            self.persist_state_async().await;
        }
    }

    fn stop(&self, id: &str) {
        if let Some(signal) = self.inner.locked().running.remove(id) {
            signal.trigger();
        }
    }

    fn spawn_transfer(self: &Arc<Self>, id: String) {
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
        self.persist_state();
        let me = self.clone();
        tokio::spawn(async move {
            // Declared before `_writing` so `_writing` always unlocks BEFORE `WriterEntryGuard::drop`
            // inspects `strong_count` and removes the `writers` entry.
            let entry_guard = WriterEntryGuard { mgr: me.clone(), file: file.clone(), writer };
            let should_remove = {
                let _writing = entry_guard.writer.lock().await;
                let outcome = if signal.is_stopped() { Ok(false) } else { me.transfer(&file, &signal).await };
                let removed = {
                    let mut inner = me.inner.locked();
                    let current = inner.running.get(&id).is_some_and(|s| Arc::ptr_eq(s, &signal));
                    if current {
                        inner.running.remove(&id);
                    }
                    if !inner.items.iter().any(|d| d.file == file) {
                        true
                    } else {
                        if let Some(d) = inner.items.iter_mut().find(|d| d.file == file).filter(|_| current) {
                            match outcome {
                                Ok(true) => {
                                    d.state = DownloadState::Done;
                                    d.total = Some(d.received);
                                }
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
                if removed {
                    remove_files(&file);
                }
                removed
            };
            drop(entry_guard);
            if should_remove {
                return;
            }
            me.persist_state_async().await;
            me.events.emit(AppEvent::DownloadsChanged);
        });
    }

    async fn send_with_redirects(
        &self,
        start_url: &str,
        headers: &[(String, String)],
        range: Option<u64>,
        stop: &StopSignal,
    ) -> Result<Option<reqwest::Response>, String> {
        let mut url = Url::parse(start_url).map_err(|_| "The source link isn't valid.".to_owned())?;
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
                res = tokio::time::timeout(IDLE_TIMEOUT, req.send()) => res,
            };
            let res = match sent {
                Ok(Ok(r)) => r,
                Ok(Err(e)) => return Err(format!("Couldn't reach the source ({}).", describe_http_error(&e))),
                Err(_) => return Err("The source didn't answer in time.".into()),
            };
            let next = res
                .status()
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

    async fn wait_or_stop(delay: Duration, stop: &StopSignal) -> bool {
        tokio::select! {
            biased;
            _ = stop.cancelled() => false,
            _ = tokio::time::sleep(delay) => !stop.is_stopped(),
        }
    }

    async fn check_disk_full(&self, path: &Path) -> bool {
        if cfg!(test) {
            return false;
        }
        let (Some(check), Some(parent)) = (self.is_disk_full.clone(), path.parent().map(Path::to_path_buf)) else {
            return false;
        };
        tokio::task::spawn_blocking(move || check(&parent)).await.unwrap_or(false)
    }

    async fn transfer(self: &Arc<Self>, file: &str, stop: &StopSignal) -> Result<bool, String> {
        let Some(d) = self.inner.locked().items.iter().find(|d| d.file == file).cloned() else {
            return Ok(false);
        };
        let path = part_path(file);
        if self.check_disk_full(&path).await {
            return Err(ERR_DISK_FULL.into());
        }
        if !path.exists() && Path::new(file).exists() {
            tokio::fs::rename(file, &path).await.map_err(write_err)?;
        }

        let headers = polar_player::headers::playback_headers(&d.headers);
        let (mut retries, mut skip_range_at_zero, mut known_total) = (0usize, false, d.total);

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
                    if should_retry(&mut retries, stop).await {
                        continue;
                    }
                    return Err(e);
                }
            };

            let status = res.status();
            if status == StatusCode::RANGE_NOT_SATISFIABLE && have > 0 && known_total == Some(have) {
                self.update_file_async(file, |item| (item.received, item.total) = (have, Some(have)), true).await;
                return finish(&path, file).await;
            }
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
                if let Some(msg) = match status {
                    StatusCode::FORBIDDEN | StatusCode::GONE => Some("The source link expired. Choose another source."),
                    StatusCode::UNAUTHORIZED => Some(
                        "The source rejected authorization (401). Check your add-on settings or choose another source.",
                    ),
                    StatusCode::NOT_FOUND => {
                        Some("This file is no longer available at the source (404). Choose another source.")
                    }
                    _ => None,
                } {
                    return Err(msg.into());
                }
                let Some(said) = read_error_snippet(res, stop).await else {
                    return Ok(false);
                };
                if is_retryable_status(status) && should_retry(&mut retries, stop).await {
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
                return Err(ERR_HLS.into());
            }
            if is_error_page_type(&ctype) {
                return Err(ERR_WEB_PAGE.into());
            }

            let range =
                res.headers().get(header::CONTENT_RANGE).and_then(|v| v.to_str().ok()).and_then(probe::content_range);
            let start = match (status, range) {
                (StatusCode::PARTIAL_CONTENT, Some((s, _))) if s == have || s == 0 => s,
                (StatusCode::PARTIAL_CONTENT, _) => {
                    return Err("The source sent the wrong part of the file. Start the download again.".into())
                }
                _ => 0,
            };
            let resumed = start > 0;
            let total = range.and_then(|(_, t)| t).or_else(|| res.content_length().and_then(|n| n.checked_add(start)));
            if total.is_some() {
                known_total = total;
            }
            if !cfg!(test) && ctype.starts_with("video/") && total.is_some_and(|t| t < PLACEHOLDER_MAX_BYTES) {
                return Err("This source isn't ready yet (it sent a placeholder clip). Choose another source.".into());
            }

            self.update_file_async(file, |item| (item.received, item.total) = (start, total), true).await;

            let raw_file = tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(resumed)
                .truncate(!resumed)
                .open(&path)
                .await
                .map_err(write_err)?;
            let mut out = tokio::io::BufWriter::with_capacity(256 * 1024, raw_file);

            let mut res = res;
            let mut received = start;
            let mut bytes_this_attempt = 0u64;
            let mut sniff_buf: Vec<u8> = if start == 0 { Vec::with_capacity(256) } else { Vec::new() };
            let mut sniffed_ok = start > 0;
            let mut last_save = Instant::now();
            let mut last_emit = Instant::now();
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
                    chunk = tokio::time::timeout(IDLE_TIMEOUT, res.chunk()) => chunk,
                };
                let Ok(chunk) = next_chunk else {
                    let _ = out.flush().await;
                    drop_error = Some("The source stopped sending.".into());
                    break;
                };
                match chunk {
                    Ok(Some(_)) if stop.is_stopped() => {
                        let _ = out.flush().await;
                        return Ok(false);
                    }
                    Ok(Some(bytes)) => {
                        if !sniffed_ok {
                            let take = (256 - sniff_buf.len()).min(bytes.len());
                            sniff_buf.extend_from_slice(&bytes[..take]);
                            if sniff_buf.len() >= 64 || total.is_some_and(|t| (sniff_buf.len() as u64) >= t) {
                                sniffed_ok = true;
                                if let Some(msg) = sniff_reject_reason(&sniff_buf) {
                                    drop(out);
                                    let _ = std::fs::remove_file(&path);
                                    return Err(msg.into());
                                }
                            }
                        }
                        out.write_all(&bytes).await.map_err(write_err)?;
                        received = received.saturating_add(bytes.len() as u64);
                        bytes_this_attempt = bytes_this_attempt.saturating_add(bytes.len() as u64);
                        if bytes_this_attempt >= PROGRESS_RESET_BYTES {
                            retries = 0;
                        }
                        let persist = last_save.elapsed() > Duration::from_secs(5);
                        if persist {
                            last_save = Instant::now();
                            if self.check_disk_full(&path).await {
                                let _ = out.flush().await;
                                self.update_file_async(file, |item| item.received = received, true).await;
                                return Err(ERR_DISK_FULL.into());
                            }
                        }
                        if persist || last_emit.elapsed() >= Duration::from_millis(200) {
                            last_emit = Instant::now();
                            self.update_file_async(file, |item| item.received = received, persist).await;
                            self.events.emit(AppEvent::DownloadsChanged);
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

            out.flush().await.map_err(write_err)?;
            drop(out);
            self.update_file_async(file, |item| item.received = received, true).await;

            if drop_error.is_none() && !sniffed_ok && !sniff_buf.is_empty() {
                if let Some(msg) = sniff_reject_reason(&sniff_buf) {
                    let _ = std::fs::remove_file(&path);
                    return Err(msg.into());
                }
            }

            if let Some(err) =
                drop_error.or_else(|| total.is_some_and(|t| received < t).then(|| "The download ended early.".into()))
            {
                if should_retry(&mut retries, stop).await {
                    continue;
                }
                return Err(err);
            }
            return finish(&path, file).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::platform::NoopEventSink;

    use super::*;

    const FILE: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

    #[derive(Clone, Copy)]
    enum Answer {
        Ranges,
        Whole,
        WrongPart,
        PastEnd,
        Status(u16),
        DropOnceThenResume,
        RefuseRangeZero,
        RetryThenRanges,
        HlsManifest,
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
                let range_ok = || {
                    (
                        format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{len}", len - 1),
                        &FILE[from..],
                        None,
                    )
                };
                let (head, body, advertised_len): (String, &[u8], Option<usize>) = match answer {
                    Answer::Ranges => range_ok(),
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
                    Answer::DropOnceThenResume => range_ok(),
                    Answer::RefuseRangeZero if has_range => ("400 Bad Request".into(), b"no range", None),
                    Answer::RefuseRangeZero => ("200 OK".into(), FILE, None),
                    Answer::RetryThenRanges if hit == 0 => ("503 Busy".into(), b"warming", None),
                    Answer::RetryThenRanges => range_ok(),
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

    fn record(
        id: &str,
        url: String,
        file: String,
        have: u64,
        total: Option<u64>,
        state: DownloadState,
    ) -> DownloadItem {
        DownloadItem {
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
            url,
            file,
            received: have,
            total,
            state,
            error: None,
            added_at: 0,
            headers: HashMap::new(),
        }
    }

    async fn run(
        answer: Answer,
        have: usize,
        total: Option<u64>,
    ) -> (Result<bool, String>, Arc<DownloadsManager>, String, tempfile::TempDir) {
        let url = format!("{}/film.mp4", serve(answer).await);
        let dir = tempfile::tempdir().unwrap();
        let dl_dir = dir.path().join("downloads");
        std::fs::create_dir_all(&dl_dir).unwrap();
        let mgr = DownloadsManager::open(&dl_dir, dl_dir.clone(), Arc::new(NoopEventSink));
        let file = dl_dir.join("tt1-1.mp4").to_string_lossy().into_owned();
        if have > 0 {
            std::fs::write(part_path(&file), &FILE[..have]).unwrap();
        }
        mgr.inner.locked().items.push(record("tt1", url, file.clone(), have as u64, total, DownloadState::Paused));
        let outcome = mgr.transfer(&file, &StopSignal::new()).await;
        (outcome, mgr, file, dir)
    }

    #[tokio::test]
    async fn downloads_file_to_disk_and_reports_storage() {
        let base = serve(Answer::Whole).await;
        let dir = tempfile::tempdir().unwrap();
        let mgr = DownloadsManager::open(dir.path(), dir.path().join("downloads"), Arc::new(NoopEventSink));
        let item = mgr
            .start(StartDownloadRequest {
                meta_id: "tt0000001".into(),
                ty: "movie".into(),
                video_id: "tt0000001".into(),
                name: "Big Buck Bunny".into(),
                quality: "1080p".into(),
                url: format!("{base}/film.mkv"),
                ..StartDownloadRequest::default()
            })
            .unwrap();
        for _ in 0..50 {
            if mgr.get(&item.id).is_some_and(|d| d.state == DownloadState::Done) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let done = mgr.get(&item.id).unwrap();
        assert_eq!(done.state, DownloadState::Done);
        assert_eq!(std::fs::read(&done.file).unwrap(), FILE);
        let storage = mgr.storage_info();
        assert_eq!((storage.completed_count, storage.used_bytes), (1, FILE.len() as u64));
        assert!(mgr.delete(&item.id));
        assert!(!Path::new(&done.file).exists());
    }

    #[tokio::test]
    async fn resume_whole_wrong_part_and_past_end() {
        let (o, mgr, file, _d) = run(Answer::Ranges, 10, None).await;
        assert_eq!(o, Ok(true));
        assert_eq!(std::fs::read(&file).unwrap(), FILE);
        assert!(!part_path(&file).exists());
        let d = mgr.get("tt1").unwrap();
        assert_eq!((d.received, d.total), (FILE.len() as u64, Some(FILE.len() as u64)));

        let (o, _, file, _d) = run(Answer::Whole, 10, None).await;
        assert_eq!(o, Ok(true));
        assert_eq!(std::fs::read(&file).unwrap(), FILE);

        let (o, _, file, _d) = run(Answer::WrongPart, 10, None).await;
        assert!(o.unwrap_err().contains("wrong part"));
        assert_eq!(std::fs::read(part_path(&file)).unwrap(), &FILE[..10]);

        let (o, _, file, _d) = run(Answer::PastEnd, FILE.len(), Some(FILE.len() as u64)).await;
        assert_eq!(o, Ok(true));
        assert_eq!(std::fs::read(&file).unwrap(), FILE);
    }

    #[tokio::test]
    async fn retries_errors_and_sniffing() {
        let (o, _, _, _d) = run(Answer::Status(403), 0, None).await;
        assert!(o.unwrap_err().contains("expired"));
        let (o, _, _, _d) = run(Answer::Status(503), 0, None).await;
        let msg = o.unwrap_err();
        assert!(msg.contains("503") && msg.contains("link gone"), "{msg}");

        for ans in [Answer::DropOnceThenResume, Answer::RetryThenRanges, Answer::RefuseRangeZero] {
            let (o, _, file, _d) = run(ans, 0, None).await;
            assert_eq!(o, Ok(true));
            assert_eq!(std::fs::read(&file).unwrap(), FILE);
        }
        for (ans, expected) in [(Answer::HlsManifest, "HLS/DASH"), (Answer::HtmlErrorPage, "web page")] {
            let (o, _, file, _d) = run(ans, 0, None).await;
            assert!(o.unwrap_err().contains(expected));
            assert!(!Path::new(&file).exists() && !part_path(&file).exists());
        }
    }

    #[test]
    fn custom_folder_refusal_and_missing_drive() {
        let root = tempfile::tempdir().unwrap();
        let (state, default, chosen) =
            (root.path().join("state"), root.path().join("Videos"), root.path().join("Elsewhere"));
        std::fs::create_dir_all(&default).unwrap();
        let mgr = DownloadsManager::open(&state, default.clone(), Arc::new(NoopEventSink));
        let old_file = default.join("tt0000000-1-1.mkv").to_string_lossy().into_owned();
        let old = record(
            "tt0000000:1:1",
            "https://media.example.com/film.mkv".into(),
            old_file.clone(),
            3,
            Some(3),
            DownloadState::Done,
        );
        std::fs::write(&old_file, b"abc").unwrap();
        {
            let mut inner = mgr.inner.locked();
            inner.items.push(old.clone());
            mgr.save(&inner.items);
        }

        assert_eq!(mgr.set_folder(Some(chosen.clone())), Ok(chosen.clone()));
        assert_eq!(mgr.dir(), chosen);
        assert!(chosen.is_dir() && std::fs::read_dir(&chosen).unwrap().next().is_none());
        assert!(mgr.owns(&old_file));
        assert!(mgr.is_custom_dir());

        let again = DownloadsManager::open(&state, default.clone(), Arc::new(NoopEventSink));
        assert_eq!(again.dir(), chosen);
        assert_eq!(again.get(&old.id).map(|d| d.file), Some(old_file));
        assert_eq!(again.set_folder(None), Ok(default.clone()));
        assert!(!state.join("folder.json").exists());
        assert!(!again.is_custom_dir());

        let blocker = root.path().join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        assert!(again.set_folder(Some(blocker.join("inside"))).is_err());
        assert!(again.set_folder(Some(PathBuf::from("relative/folder"))).is_err());

        let deleted_file = default.join("gone.mkv").to_string_lossy().into_owned();
        let away_file = root.path().join("card-not-inserted/away.mkv").to_string_lossy().into_owned();
        {
            let mut inner = again.inner.locked();
            inner.items.extend([
                record(
                    "tt0:1:1",
                    "https://media.example.com/a.mkv".into(),
                    deleted_file,
                    3,
                    Some(3),
                    DownloadState::Done,
                ),
                record("tt0:1:2", "https://media.example.com/b.mkv".into(), away_file, 3, Some(3), DownloadState::Done),
            ]);
            again.save(&inner.items);
        }
        let reloaded = DownloadsManager::open(&state, default, Arc::new(NoopEventSink));
        assert!(reloaded.get("tt0:1:1").is_none());
        assert!(reloaded.get("tt0:1:2").is_some());
    }

    #[tokio::test]
    async fn error_body_is_bounded_and_cancellable_and_416_and_short_chunked_sniff_work() {
        // 1. CORE-13: A stalled 503 error body MUST cancel promptly when stop is triggered.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stalled_url = format!("http://{}/stalled.mkv", listener.local_addr().unwrap());
        let sent_head = Arc::new(Notify::new());
        let sent_head_srv = sent_head.clone();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut req = [0u8; 1024];
                let _ = sock.read(&mut req).await;
                let _ = sock
                    .write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 1000000000\r\nConnection: close\r\n\r\npart")
                    .await;
                sent_head_srv.notify_waiters();
                // Hold socket open indefinitely without finishing the 1 GB error body.
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let dl_dir = dir.path().join("downloads");
        std::fs::create_dir_all(&dl_dir).unwrap();
        let mgr = DownloadsManager::open(&dl_dir, dl_dir.clone(), Arc::new(NoopEventSink));
        let file = dl_dir.join("stalled.mkv").to_string_lossy().into_owned();
        mgr.inner.locked().items.push(record("s1", stalled_url, file.clone(), 0, None, DownloadState::Downloading));
        let stop = Arc::new(StopSignal::new());
        let stop_bg = stop.clone();
        let mgr_bg = mgr.clone();
        let file_bg = file.clone();
        let task = tokio::spawn(async move { mgr_bg.transfer(&file_bg, &stop_bg).await });
        sent_head.notified().await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        stop.trigger();
        let outcome = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("stalled error body must abort promptly on stop")
            .unwrap();
        assert_eq!(outcome, Ok(false));

        // 2. CORE-23 (416): stale `item.received` MUST be updated to `have` before finish() so
        //    `d.total = Some(d.received)` never clobbers total with a stale count.
        let url_416 = format!("{}/film.mp4", serve(Answer::PastEnd).await);
        let file_416 = dl_dir.join("past-end.mp4").to_string_lossy().into_owned();
        std::fs::write(part_path(&file_416), FILE).unwrap();
        mgr.inner.locked().items.push(record(
            "s416",
            url_416,
            file_416.clone(),
            5, // stale persisted received < actual on-disk FILE.len()
            Some(FILE.len() as u64),
            DownloadState::Paused,
        ));
        assert_eq!(mgr.transfer(&file_416, &StopSignal::new()).await, Ok(true));
        let done_416 = mgr.get("s416").unwrap();
        assert_eq!(done_416.received, FILE.len() as u64);
        assert_eq!(done_416.total, Some(FILE.len() as u64));

        // 3. CORE-23 (short <64B chunked response): HTML and HLS bodies < 64 bytes with no
        //    Content-Length MUST still be sniffed post-loop and rejected.
        for (tag, payload, expect_err) in [
            ("hls", b"#EXTM3U\n#EXT-X-VERSION:3\n".as_slice(), "HLS/DASH"),
            ("html", b"<html><body>Denied</body></html>".as_slice(), "web page"),
        ] {
            let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let u = format!("http://{}/short.mkv", l.local_addr().unwrap());
            let body_bytes = payload.to_vec();
            tokio::spawn(async move {
                if let Ok((mut sock, _)) = l.accept().await {
                    let mut req = [0u8; 1024];
                    let _ = sock.read(&mut req).await;
                    let chunk_hex = format!("{:x}\r\n", body_bytes.len());
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                        )
                        .await;
                    let _ = sock.write_all(chunk_hex.as_bytes()).await;
                    let _ = sock.write_all(&body_bytes).await;
                    let _ = sock.write_all(b"\r\n0\r\n\r\n").await;
                    let _ = sock.shutdown().await;
                }
            });
            let f = dl_dir.join(format!("chunked-{tag}.mkv")).to_string_lossy().into_owned();
            mgr.inner.locked().items.push(record("sc", u, f.clone(), 0, None, DownloadState::Downloading));
            let err = mgr.transfer(&f, &StopSignal::new()).await.unwrap_err();
            assert!(err.contains(expect_err), "expected {expect_err}, got: {err}");
            assert!(!Path::new(&f).exists() && !part_path(&f).exists());
            mgr.inner.locked().items.retain(|i| i.id != "sc");
        }
    }

    #[tokio::test]
    async fn delete_and_immediate_start_does_not_reuse_active_writer_path() {
        // CORE-14: While Task 1 holds `_writing`, delete() + immediate start() must exclude Task 1's
        // path via `writers` so Task 2 writes to a distinct path and Task 1 never corrupts/deletes it.
        let l1 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let slow_url = format!("http://{}/slow.mkv", l1.local_addr().unwrap());
        let first_connected = Arc::new(Notify::new());
        let first_connected_srv = first_connected.clone();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = l1.accept().await {
                let mut req = [0u8; 1024];
                let _ = sock.read(&mut req).await;
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100000\r\nConnection: close\r\n\r\npartialdata")
                    .await;
                first_connected_srv.notify_waiters();
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });
        let fast_url = format!("{}/fast.mkv", serve(Answer::Whole).await);

        let dir = tempfile::tempdir().unwrap();
        let mgr = DownloadsManager::open(dir.path(), dir.path().join("downloads"), Arc::new(NoopEventSink));
        let req1 = StartDownloadRequest {
            meta_id: "tt0000777".into(),
            ty: "movie".into(),
            video_id: "tt0000777".into(),
            name: "Race Film".into(),
            quality: "1080p".into(),
            url: slow_url,
            ..StartDownloadRequest::default()
        };
        let item1 = mgr.start(req1.clone()).unwrap();
        first_connected.notified().await;
        tokio::time::sleep(Duration::from_millis(20)).await;

        // Delete item1 while Task 1 still owns `_writing`, then immediately start item2 with the same title.
        assert!(mgr.delete(&item1.id));
        let item2 = mgr.start(StartDownloadRequest { url: fast_url, ..req1 }).unwrap();
        assert_ne!(item1.file, item2.file, "start() must not reuse path held by active writer");

        for _ in 0..50 {
            if mgr.get(&item2.id).is_some_and(|d| d.state == DownloadState::Done) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let done2 = mgr.get(&item2.id).unwrap();
        assert_eq!(done2.state, DownloadState::Done);
        assert_eq!(std::fs::read(&done2.file).unwrap(), FILE);
        assert!(!Path::new(&item1.file).exists() && !part_path(&item1.file).exists());
    }
}
