//! Films the user keeps on this computer, through the downloads Polarity had already.
//!
//! Only links are fetched to the disk. A torrent plays, and is gone after that.

use crate::backend::Backend;
use crate::folders::Folders;
use crate::player::asked_headers;
use crate::sources::{FEATURES, Source};
use crate::title::Title;
use crate::torrents::{free_room, room};
use crate::words::t;
pub use polar_app::downloads::{DownloadItem as Download, DownloadState as State};
use polar_app::downloads::{DownloadsManager, StartDownloadRequest};
use polar_app::{AppEvent, EventSink};
use polar_library::moved;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;
use tokio::sync::Notify;

/// The add-on a film on this computer is said to come from.
// In every language.
pub const HERE: &str = "On this computer";
/// This much of the disk stays free.
const SPARE: u64 = 2 << 30;

/// Hears of all that happens in the core, and passes on what somebody waits for.
#[derive(Default)]
pub struct Ear {
    pub downloads: Arc<Notify>,
    /// Told of all that other devices of the user want to know.
    pub own: Arc<Notify>,
    pub is_behind: Arc<AtomicBool>,
    /// Told whenever something in the watch party is different.
    pub party: Arc<Notify>,
}

impl EventSink for Ear {
    fn emit(&self, event: AppEvent) {
        match event {
            AppEvent::DownloadsChanged => self.downloads.notify_one(),
            AppEvent::LibraryChanged
            | AppEvent::ProgressChanged { .. }
            | AppEvent::PlaylistsChanged
            | AppEvent::SettingsChanged
            | AppEvent::AddonsChanged => {
                self.is_behind.store(true, Ordering::Release);
                self.own.notify_one();
            }
            AppEvent::PartyChanged => self.party.notify_one(),
            _ => {}
        }
    }
}

/// What is fetched, a film or one episode.
pub struct Part<'a> {
    pub title: &'a Title,
    /// What the title is kept by.
    pub id: &'a str,
    pub video: &'a str,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<&'a str>,
    /// A picture of the episode.
    pub still: Option<&'a str>,
}

/// Gathers the list of the downloads in `folders.downloads`, wherever an earlier version had it.
pub(crate) fn gather(folders: &Folders) {
    for former in [folders.data.join("downloads"), folders.data.clone()] {
        for name in ["downloads.json", "folder.json"] {
            if let Err(error) = moved::take_over(&former.join(name), &folders.downloads.join(name)) {
                tracing::error!("the list of the downloads could not move: {error}");
            }
        }
    }
}

pub(crate) fn open(state: &Path, folder: PathBuf, ear: Arc<Ear>) -> Arc<DownloadsManager> {
    // Cache the free-space probe briefly so frequent chunk checks don't repeat disk syscalls.
    const FREE_CHECK_TTL_MS: u64 = 2_000;
    let start = Instant::now();
    let last_check_ms = AtomicU64::new(u64::MAX);
    let last_full = AtomicBool::new(false);
    let is_full = Arc::new(move |folder: &Path| {
        let now_ms = start.elapsed().as_millis() as u64;
        let prev_ms = last_check_ms.load(Ordering::Acquire);
        if prev_ms != u64::MAX && now_ms.saturating_sub(prev_ms) < FREE_CHECK_TTL_MS {
            return last_full.load(Ordering::Acquire);
        }
        let full = free_room(folder).is_some_and(|free| free < SPARE);
        last_full.store(full, Ordering::Release);
        last_check_ms.store(now_ms, Ordering::Release);
        full
    });
    DownloadsManager::open_with(state, folder, None, ear, Some(is_full))
}

/// The downloads that went on when the app was closed. The core takes all of them for paused.
pub(crate) fn interrupted(state: &Path) -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct Entry {
        id: String,
        state: State,
    }
    let known = std::fs::read(state.join("downloads.json")).ok();
    let known: Vec<Entry> = known.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    known.into_iter().filter(|download| download.state == State::Downloading).map(|download| download.id).collect()
}

/// What a source is, such as `2160p · HDR · HEVC`.
fn about(source: &Source) -> String {
    let mut out = String::new();
    if let Some(lines) = source.lines {
        use std::fmt::Write as _;
        let _ = write!(out, "{lines}p");
    }
    for &feature in &source.features {
        if !out.is_empty() {
            out.push_str(" · ");
        }
        out.push_str(feature);
    }
    out
}

fn source_of(download: &Download) -> Source {
    let mut lines = None;
    let mut mask = 0u32;
    for fact in download.quality.split(" · ") {
        if lines.is_none()
            && let Some(parsed) = fact.strip_suffix('p').and_then(|digits| digits.parse().ok())
        {
            lines = Some(parsed);
        }
        if let Some(idx) = FEATURES.iter().position(|&feature| feature == fact) {
            mask |= 1u32 << idx;
        }
    }
    let mut features = Vec::with_capacity(mask.count_ones() as usize);
    for (idx, feature) in FEATURES.into_iter().enumerate() {
        if mask & (1u32 << idx) != 0 {
            features.push(feature);
        }
    }
    let path = PathBuf::from(&download.file);
    Source {
        addon: t(HERE).to_owned(),
        lines,
        features,
        bytes: download.total,
        name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        file: Some(path),
        ..Source::default()
    }
}

/// How much of it is here, from 0 to 1.
pub fn fraction(download: &Download) -> f64 {
    match download.total {
        _ if download.state == State::Done => 1.0,
        Some(total) if total > 0 => (download.received as f64 / total as f64).min(1.0),
        _ => 0.0,
    }
}

impl Backend {
    /// Fetches a source to the disk, in the place of what was there of the same film or episode.
    pub fn download(&self, part: &Part, source: &Source) -> Result<(), String> {
        let url = source.stream.url.clone().filter(|_| !source.is_torrent() && source.is_playable());
        let url = url.ok_or(t("Only streams can be downloaded, not torrents."))?;
        let free = free_room(&self.core.downloads.dir());
        if free.zip(source.bytes).is_some_and(|(free, bytes)| bytes.saturating_add(SPARE) > free) {
            return Err(t("There is not enough room for it on the disk.").into());
        }
        let _inside = self.runtime.enter();
        let request = StartDownloadRequest {
            meta_id: part.id.to_owned(),
            ty: part.title.kind.name().to_owned(),
            video_id: part.video.to_owned(),
            name: part.title.name.clone(),
            poster: None,
            background: part.title.wide.first().cloned(),
            logo: part.title.logo.clone(),
            season: part.season,
            episode: part.episode,
            episode_title: part.episode_title.map(str::to_owned),
            thumbnail: part.still.map(str::to_owned),
            quality: about(source),
            url,
            headers: asked_headers(&source.stream),
        };
        self.core.download_start(request).map(|_| ()).map_err(|error| error.to_string())
    }

    /// How large the disk of the downloads is, and how much of it is free.
    pub fn disk(&self) -> Option<[u64; 2]> {
        room(&self.core.downloads.dir())
    }

    /// All that is or was fetched, the newest first.
    pub fn downloads(&self) -> Vec<Download> {
        self.core.downloads()
    }

    /// A film or an episode that is here whole.
    pub fn downloaded(&self, video: &str) -> Option<Source> {
        let done = self.core.download_for_video(video).filter(|download| download.state == State::Done)?;
        if !Path::new(&done.file).is_file() {
            return None;
        }
        Some(source_of(&done))
    }

    pub fn go_on_downloading(&self, video: &str) {
        let _inside = self.runtime.enter();
        self.core.download_resume(video);
    }

    /// Waits until something about the downloads is different.
    pub fn downloads_changed(&self) -> impl Future<Output = ()> + use<> {
        let changes = self.changes.clone();
        async move { changes.notified().await }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Folders;
    use polar_addon::Stream;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    /// Answers each request with a part of `film`, and stops in the middle of the first one.
    async fn serve(film: Arc<Vec<u8>>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = format!("http://{}/film.mkv", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let mut is_first = true;
            while let Ok((mut socket, _)) = listener.accept().await {
                let (film, waits) = (film.clone(), std::mem::take(&mut is_first));
                tokio::spawn(async move {
                    let mut buffer = vec![0; 4096];
                    let read = socket.read(&mut buffer).await.unwrap();
                    let asked = String::from_utf8_lossy(&buffer[..read]).to_lowercase();
                    let from = asked
                        .lines()
                        .find_map(|line| line.strip_prefix("range: bytes=")?.trim_end_matches('-').parse().ok());
                    let (from, all) = (from.unwrap_or(0_usize), film.len());
                    let head = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{all}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        all - 1,
                        all - from
                    );
                    socket.write_all(head.as_bytes()).await.unwrap();
                    if waits {
                        socket.write_all(&film[from..all / 2]).await.unwrap();
                        tokio::time::sleep(Duration::from_secs(20)).await;
                    }
                    socket.write_all(&film[from..]).await.ok();
                });
            }
        });
        link
    }

    #[test]
    fn a_download_goes_on_after_a_restart_and_plays_from_the_disk() {
        let root = std::env::temp_dir().join(format!("polarity-downloads-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        let open = || Backend::open(Folders::under(root.clone()), polar_app::ArcSecretStore::unavailable()).unwrap();
        // The beginning of a Matroska file, and enough after it.
        let film: Arc<Vec<u8>> =
            Arc::new([0x1a, 0x45, 0xdf, 0xa3].into_iter().chain((0..300_000_u32).map(|byte| byte as u8)).collect());
        let title = Title { name: "Test: Film".into(), ..Title::of_file("a.mkv".as_ref()) };
        let part = Part {
            title: &title,
            id: "tt1",
            video: "tt1",
            season: None,
            episode: None,
            episode_title: None,
            still: None,
        };
        let waits_until = |backend: &Backend, is_so: &dyn Fn(&Download) -> bool| {
            for _ in 0..200 {
                if backend.downloads().first().is_some_and(is_so) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            panic!("{:?}", backend.downloads());
        };

        // The server has to outlive both runs of the app.
        let server = tokio::runtime::Runtime::new().unwrap();
        let link = server.block_on(serve(film.clone()));
        let source = Source {
            stream: Stream { url: Some(link), ..Stream::default() },
            lines: Some(2160),
            features: vec!["HDR", "HEVC"],
            ..Source::default()
        };
        let backend = open();
        let torrent =
            Source { stream: Stream { info_hash: Some("0".repeat(40)), ..Stream::default() }, ..Source::default() };
        assert!(backend.download(&part, &torrent).is_err(), "torrents are not kept");
        backend.download(&part, &source).unwrap();
        let half = root.join("films").join("Test Film 2160p.mkv.part");
        for _ in 0..200 {
            if backend.downloads()[0].total.is_some() && half.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(backend.downloaded("tt1").is_none(), "half of a film is none");
        assert_eq!(backend.downloads()[0].state, State::Downloading);
        drop(backend);

        let backend = open();
        waits_until(&backend, &|download| download.state == State::Done);
        let own = backend.downloaded("tt1").expect("it is here");
        assert_eq!(std::fs::read(own.file.as_ref().unwrap()).unwrap(), *film);
        assert_eq!(
            (own.lines, own.features.as_slice(), own.bytes),
            (Some(2160), &["HDR", "HEVC"][..], Some(film.len() as u64))
        );
        assert!(own.is_safe());
        assert!(backend.core.download_delete("tt1"));
        assert!(backend.downloaded("tt1").is_none() && !own.file.unwrap().exists());
        drop(backend);
        std::fs::remove_dir_all(root).ok();
    }
}
