//! Tauri-free offline downloads manager (`downloads.json`) shared by native Apple apps.
//!
//! Ported from `src-tauri/src/downloads.rs` without Tauri dependencies:
//! - Writes to `<file>.part` and atomically renames on completion.
//! - Supports HTTP `Range` resume, manual redirect traversal (preserving playback headers),
//!   and container magic-byte sniffing (`polar_addon::probe`) to reject HLS/DASH/HTML error pages.
//! - Emits [`AppEvent::DownloadsChanged`] on state changes and throttled progress ticks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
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

#[derive(Debug, Clone)]
pub struct StartDownloadRequest {
    pub meta_id: String,
    pub ty: String,
    pub video_id: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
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
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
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

pub struct DownloadsManager {
    dir: PathBuf,
    state_path: PathBuf,
    inner: Mutex<Inner>,
    /// Serializes `downloads.json` disk writes so concurrent snapshots never overwrite newer state.
    /// Lock order: always acquire `write_lock` before `inner` (never `inner` before `write_lock`).
    write_lock: Mutex<()>,
    http: reqwest::Client,
    events: Arc<dyn EventSink>,
}

fn part_path(file: &str) -> PathBuf {
    PathBuf::from(format!("{file}.part"))
}

fn remove_files(file: &str) {
    let _ = std::fs::remove_file(file);
    let _ = std::fs::remove_file(part_path(file));
}

fn extension_for(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    for ext in ["mp4", "m4v", "webm", "avi", "mov", "ts"] {
        if path.ends_with(&format!(".{ext}")) {
            return ext;
        }
    }
    "mkv"
}

fn file_for(dir: &Path, req: &StartDownloadRequest, others: &[String]) -> PathBuf {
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

impl DownloadsManager {
    pub fn open(data_dir: &Path, downloads_dir: PathBuf, events: Arc<dyn EventSink>) -> Arc<Self> {
        let state_path = data_dir.join("downloads.json");
        let mut items: Vec<DownloadItem> = match opened::open(std::fs::read(&state_path)) {
            Opened::Data(list) => list,
            _ => Vec::new(),
        };
        for d in &mut items {
            if d.state == DownloadState::Downloading {
                d.state = DownloadState::Paused;
            }
        }
        items.retain(|d| d.state != DownloadState::Done || Path::new(&d.file).exists());

        let http = reqwest::Client::builder()
            .user_agent("mpv")
            .connect_timeout(Duration::from_secs(15))
            .http2_adaptive_window(true)
            .tcp_keepalive(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();

        Arc::new(Self {
            dir: downloads_dir,
            state_path,
            inner: Mutex::new(Inner { items, ..Inner::default() }),
            write_lock: Mutex::new(()),
            http,
            events,
        })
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
        let mut used = 0u64;
        let mut completed = 0u32;
        let mut active = 0u32;
        for d in &items {
            match d.state {
                DownloadState::Done => {
                    completed += 1;
                    used = used.saturating_add(std::fs::metadata(&d.file).map(|m| m.len()).unwrap_or(d.received));
                }
                DownloadState::Downloading => {
                    active += 1;
                    used = used
                        .saturating_add(std::fs::metadata(part_path(&d.file)).map(|m| m.len()).unwrap_or(d.received));
                }
                DownloadState::Paused | DownloadState::Failed => {
                    used = used
                        .saturating_add(std::fs::metadata(part_path(&d.file)).map(|m| m.len()).unwrap_or(d.received));
                }
            }
        }
        DownloadsStorageInfo {
            dir: self.dir.display().to_string(),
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
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| AppError::Storage(format!("Couldn't create downloads folder: {e}")))?;

        let others: Vec<String> = self.inner.locked().items.iter().map(|d| d.file.clone()).collect();
        let file = file_for(&self.dir, &req, &others);

        let item = DownloadItem {
            id: req.video_id.clone(),
            meta_id: req.meta_id,
            ty: req.ty,
            name: req.name,
            poster: req.poster,
            background: req.background,
            season: req.season,
            episode: req.episode,
            episode_title: req.episode_title,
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

        let old_file = {
            let mut inner = self.inner.locked();
            let old = inner.items.iter().find(|x| x.id == item.id).map(|x| x.file.clone());
            if let Some(old_path) = &old {
                inner.writers.remove(old_path);
            }
            inner.items.retain(|x| x.id != item.id);
            inner.items.push(item.clone());
            old
        };
        if let Some(old_path) = old_file {
            remove_files(&old_path);
        }
        self.persist_state();

        self.spawn_transfer(item.id.clone());
        self.events.emit(AppEvent::DownloadsChanged);
        Ok(item)
    }

    pub fn pause(&self, video_id: &str) {
        self.stop(video_id);
        self.update(
            video_id,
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
        let removed_file = {
            let mut inner = self.inner.locked();
            let file = inner.items.iter().find(|d| d.id == video_id).map(|d| d.file.clone());
            if let Some(f) = &file {
                inner.items.retain(|d| d.id != video_id);
                inner.writers.remove(f);
            }
            file
        };
        if let Some(f) = removed_file {
            self.persist_state();
            remove_files(&f);
            self.events.emit(AppEvent::DownloadsChanged);
            true
        } else {
            false
        }
    }

    fn persist_state(&self) {
        let _write = self.write_lock.locked();
        let bytes = {
            let inner = self.inner.locked();
            serde_json::to_vec(&inner.items).ok()
        };
        if let Some(bytes) = bytes {
            let _ = write_atomic(&self.state_path, &bytes);
        }
    }

    async fn persist_state_async(self: &Arc<Self>) {
        let me = self.clone();
        let _ = tokio::task::spawn_blocking(move || me.persist_state()).await;
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut DownloadItem), persist: bool) {
        {
            let mut inner = self.inner.locked();
            if let Some(d) = inner.items.iter_mut().find(|d| d.id == id) {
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
            let _writing = writer.lock().await;
            let outcome = if signal.is_stopped() { Ok(false) } else { me.transfer(&file, &signal).await };
            let should_remove = {
                let mut inner = me.inner.locked();
                let current = inner.running.get(&id).is_some_and(|s| Arc::ptr_eq(s, &signal));
                if current {
                    inner.running.remove(&id);
                }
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
            if should_remove {
                remove_files(&file);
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
            let mut req = self.http.get(url.clone());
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
                Ok(Err(e)) => return Err(format!("Couldn't reach the source ({e}).")),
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
                return Err("The source redirected to an unsupported link.".into());
            }
            hops += 1;
            if hops > MAX_REDIRECTS {
                return Err("The source redirected too many times.".into());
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

    async fn transfer(self: &Arc<Self>, file: &str, stop: &StopSignal) -> Result<bool, String> {
        let Some(d) = self.inner.locked().items.iter().find(|d| d.file == file).cloned() else {
            return Ok(false);
        };
        let path = part_path(file);
        if !path.exists() && Path::new(file).exists() {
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
            if status == StatusCode::RANGE_NOT_SATISFIABLE && have > 0 && known_total == Some(have) {
                tokio::fs::rename(&path, file).await.map_err(|e| format!("Couldn't finalize file: {e}"))?;
                return Ok(true);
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
                if status == StatusCode::FORBIDDEN || status == StatusCode::GONE {
                    return Err("The source link expired. Choose another source.".into());
                }
                if status == StatusCode::NOT_FOUND {
                    return Err("This file is no longer available at the source (404).".into());
                }
                if is_retryable_status(status)
                    && retries < MAX_RETRIES
                    && Self::wait_or_stop(retry_delay(retries), stop).await
                {
                    retries += 1;
                    continue;
                }
                return Err(format!("The source answered {status}."));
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
                    "Segmented streams (HLS/DASH) can't be saved as a single file. Choose a direct video source."
                        .into(),
                );
            }
            if is_error_page_type(&ctype) {
                return Err("The source returned a web page instead of a video file.".into());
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
            let total = range.and_then(|(_, t)| t).or_else(|| res.content_length().map(|n| n + start));
            if total.is_some() {
                known_total = total;
            }
            if !cfg!(test) && ctype.starts_with("video/") && total.is_some_and(|t| t < PLACEHOLDER_MAX_BYTES) {
                return Err("This source isn't ready yet (placeholder clip). Choose another source.".into());
            }

            self.update_file_async(
                file,
                |item| {
                    item.received = start;
                    item.total = total;
                },
                true,
            )
            .await;

            let raw_file = tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(resumed)
                .truncate(!resumed)
                .open(&path)
                .await
                .map_err(|e| format!("Couldn't write the file: {e}"))?;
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
                                match probe::sniff_container(&sniff_buf) {
                                    Some(SniffedContainer::Hls | SniffedContainer::Dash) => {
                                        drop(out);
                                        let _ = std::fs::remove_file(&path);
                                        return Err(
                                            "Segmented streams (HLS/DASH) can't be saved as a single file.".into()
                                        );
                                    }
                                    Some(SniffedContainer::ErrorPage(_)) => {
                                        drop(out);
                                        let _ = std::fs::remove_file(&path);
                                        return Err("The source returned a web page instead of a video file.".into());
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
                        }
                        if persist || last_emit.elapsed() >= Duration::from_millis(250) {
                            last_emit = Instant::now();
                            self.update_file_async(file, |item| item.received = received, persist).await;
                            self.events.emit(AppEvent::DownloadsChanged);
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        let _ = out.flush().await;
                        drop_error = Some(format!("Download interrupted ({e})."));
                        break;
                    }
                }
            }

            out.flush().await.map_err(|e| format!("Couldn't write the file: {e}"))?;
            drop(out);
            self.update_file_async(file, |item| item.received = received, true).await;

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

            tokio::fs::rename(&path, file).await.map_err(|e| format!("Couldn't finalize file: {e}"))?;
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::platform::NoopEventSink;

    use super::*;

    #[tokio::test]
    async fn downloads_file_to_disk_and_reports_storage() {
        let payload = vec![0x1Au8, 0x45, 0xDF, 0xA3, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9]; // Matroska EBML header
        let body_len = payload.len();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let bytes = payload.clone();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {body_len}\r\nConnection: close\r\n\r\n"
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&bytes).await;
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let dl_dir = dir.path().join("downloads");
        let mgr = DownloadsManager::open(dir.path(), dl_dir.clone(), Arc::new(NoopEventSink));
        let item = mgr
            .start(StartDownloadRequest {
                meta_id: "tt0000001".into(),
                ty: "movie".into(),
                video_id: "tt0000001".into(),
                name: "Big Buck Bunny".into(),
                poster: None,
                background: None,
                season: None,
                episode: None,
                episode_title: None,
                quality: "1080p".into(),
                url: format!("http://{addr}/film.mkv"),
                headers: HashMap::new(),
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
        assert_eq!(std::fs::read(&done.file).unwrap(), payload);
        let storage = mgr.storage_info();
        assert_eq!(storage.completed_count, 1);
        assert_eq!(storage.used_bytes, body_len as u64);

        assert!(mgr.delete(&item.id));
        assert!(!Path::new(&done.file).exists());
    }
}
