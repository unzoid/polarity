//! Built-in BitTorrent session playing one add-on stream at a time over loopback.

use std::collections::{HashSet, VecDeque};
use std::ffi::OsStr;
use std::io::SeekFrom;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use librqbit::api::TorrentIdOrHash;
use librqbit::dht::{DhtPersistenceConfig, Id20};
use librqbit::storage::StorageFactoryExt;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ConnectionOptions, DhtSessionConfig, ListOnlyResponse,
    ListenerOptions, ManagedTorrent, PeerConnectionOptions, Session, SessionOptions, TorrentStatsState,
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::magnet;
use crate::serve::{CancelSignal, Files, OpenFuture, Opened as Served, Server};
use crate::storage::StreamStorageFactory;

const METADATA_TIMEOUT: Duration = Duration::from_secs(60);
const CLOSED: &str = "Playback closed before the torrent was ready.";
pub(crate) const UNSAFE_NAMES: &str = "This torrent's file names can't be saved safely. Choose another source.";
const VIDEO_EXTS: &[&str] = &["mkv", "mp4", "m4v", "webm", "avi", "mov", "ts", "m2ts", "wmv", "mpg", "mpeg"];
/// Maximum in-memory metadata entries cached across episode switches / retries.
const META_CACHE_CAP: usize = 16;
const MAX_CACHED_PEERS: usize = 64;
/// Upper bound on how long the background head/tail edge warm-up may hold a stream.
const EDGE_WARMUP_TIMEOUT: Duration = Duration::from_secs(15);
/// Byte-0 head window pre-fetched immediately on `Engine::open()` so piece 0 is fetched during IPC + player startup.
const HEAD_WARMUP_BYTES: u64 = 512 * 1024;
/// Header prefix inspected to detect MP4 faststart (`moov` before `mdat`) before any tail warmup.
const HEAD_SNIFF_BYTES: usize = 64 * 1024;

/// Per-peer chunk request pipeline depth (16 KiB/chunk): 48 desktop (768 KiB) / 32 Android (512 KiB)
/// doubles high-RTT single-peer throughput while staying well below librqbit's 128 default for fast seek drain.
const MAX_REQUEST_WINDOW: usize = if cfg!(target_os = "android") { 32 } else { 48 };
const PEER_LIMIT: usize = if cfg!(target_os = "android") { 48 } else { 96 };
/// BlockingSpawner semaphore permits: well above `serve::MAX_CONNECTIONS` (16) so active HTTP
/// `FileStream`s can never starve or deadlock peer disk writes.
const BLOCKING_PERMITS: usize = if cfg!(target_os = "android") { 20 } else { 32 };
const PEER_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const PEER_RW_TIMEOUT: Duration = Duration::from_secs(25);
const LIST_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const LIST_RW_TIMEOUT: Duration = Duration::from_secs(5);
const DHT_DUMP_INTERVAL: Duration = Duration::from_secs(15);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub cache_bytes: u64,
    pub download_bps: Option<NonZeroU32>,
    pub upload_bps: Option<NonZeroU32>,
    pub disable_upload: bool,
    pub keep_sharing: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self { cache_bytes: 0, download_bps: None, upload_bps: None, disable_upload: true, keep_sharing: false }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EpisodeHint {
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub absolute: Vec<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct Request {
    pub info_hash: String,
    pub file_idx: Option<usize>,
    pub sources: Vec<String>,
    pub filename: Option<String>,
    pub episode_hint: Option<EpisodeHint>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind")]
pub enum Step {
    Searching { trackers: usize, dht: bool },
    Metadata { files: usize, chosen: usize, ext: Option<String>, size: u64, ms: u64 },
    Peers { connected: u32, connecting: u32, down_bps: u64, have: u64, size: u64 },
}

pub type OnStep = Arc<dyn Fn(Step) + Send + Sync>;

#[derive(Debug, Clone, Serialize)]
pub struct Opened {
    pub url: String,
    pub size: u64,
}

#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct Options {
    pub dht: bool,
    pub listen: Option<SocketAddr>,
    pub initial_peers: Vec<SocketAddr>,
    pub metadata_timeout: Duration,
    pub disable_upload: bool,
    /// Optional path for persisting the DHT routing table across engine restarts.
    pub dht_state: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            dht: true,
            listen: None,
            initial_peers: Vec::new(),
            metadata_timeout: METADATA_TIMEOUT,
            disable_upload: true,
            dht_state: None,
        }
    }
}

struct Active {
    torrent: Arc<ManagedTorrent>,
    file: usize,
    /// Cumulative selected files and their total byte size on disk for accurate cache quota enforcement.
    selected_files: HashSet<usize>,
    total_bytes: u64,
    /// On-disk cache folder used by this torrent (`dir/<hash>` or unique `dir/<hash>-<seq>`).
    folder: PathBuf,
    /// Ends this stream's stats, warmup tasks, and active HTTP transfers.
    cancel: CancelSignal,
}

impl Active {
    fn signal_done(&self) {
        self.cancel.cancel();
    }
}

struct CachedMeta {
    info_hash: Id20,
    torrent_bytes: Bytes,
    files: Vec<(PathBuf, u64)>,
    seen_peers: Vec<SocketAddr>,
}

#[derive(Default)]
struct State {
    next: u64,
    playing: Option<(u64, Active)>,
    kept: VecDeque<Active>,
    /// Recently resolved torrent metadata for 0 ms retries and season-pack episode switches.
    meta_cache: VecDeque<CachedMeta>,
    /// Background cache-folder deletion tasks drained on `shutdown()`.
    pending_deletes: Vec<JoinHandle<()>>,
}

struct Registered {
    id: u64,
    torrent: Arc<ManagedTorrent>,
    file: usize,
    size: u64,
    cancel: CancelSignal,
    player_opened: Arc<AtomicBool>,
}

/// Single-slot registry for the currently playing stream (Polarity plays one at a time).
#[derive(Default)]
struct Registry(Mutex<Option<Registered>>);

impl Registry {
    fn set(
        &self,
        id: u64,
        torrent: Arc<ManagedTorrent>,
        file: usize,
        size: u64,
        cancel: CancelSignal,
        player_opened: Arc<AtomicBool>,
    ) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Registered { id, torrent, file, size, cancel, player_opened });
    }

    fn clear_if(&self, id: u64) {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_ref().is_some_and(|r| r.id == id) {
            *slot = None;
        }
    }
}

impl Files for Registry {
    fn open(&self, id: u64) -> OpenFuture {
        let found = lock(&self.0)
            .as_ref()
            .filter(|r| r.id == id)
            .map(|r| (r.torrent.clone(), r.file, r.cancel.clone(), r.player_opened.clone()));
        Box::pin(async move {
            let (torrent, file, cancel, player_opened) = found?;
            if cancel.is_cancelled() {
                return None;
            }
            let stream = torrent.stream(file).await.map_err(|e| tracing::warn!("stream failed to open: {e:#}")).ok()?;
            if cancel.is_cancelled() {
                return None;
            }
            player_opened.store(true, Ordering::Relaxed);
            Some(Served { len: stream.len(), body: Box::new(stream), cancel: Some(cancel) })
        })
    }

    fn len(&self, id: u64) -> Option<u64> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).as_ref().filter(|r| r.id == id).map(|r| r.size)
    }
}

pub struct Engine {
    session: Arc<Session>,
    server: Server,
    files: Arc<Registry>,
    state: Mutex<State>,
    /// Serializes session mutations (`open`, `close`, `shutdown`) while keeping slow metadata
    /// resolution outside the lock and cancellable via `generation` / `cancel_notify`.
    open_lock: tokio::sync::Mutex<()>,
    generation: AtomicU64,
    cancel_notify: Notify,
    trash_seq: AtomicU64,
    folder_seq: AtomicU64,
    dir: PathBuf,
    options: Options,
}

impl Engine {
    pub async fn start(dir: PathBuf) -> Result<Engine, String> {
        Self::start_with(dir, Options::default()).await
    }

    #[doc(hidden)]
    pub async fn start_with(dir: PathBuf, options: Options) -> Result<Engine, String> {
        empty_dir_async(dir.clone()).await.map_err(|e| format!("couldn't prepare the cache folder: {e}"))?;

        let dht_persistence_path = options.dht.then(|| resolve_dht_state_path(&dir, &options)).flatten();
        let make_session_opts = |persistence: Option<DhtPersistenceConfig>| SessionOptions {
            dht: options.dht.then_some(DhtSessionConfig { bootstrap_addrs: None, port: None, persistence }),
            disable_trackers: false,
            fastresume: false,
            persistence: None,
            listen: options.listen.map(|addr| ListenerOptions { listen_addr: addr, ..Default::default() }),
            connect: Some(ConnectionOptions {
                enable_tcp: true,
                proxy_url: None,
                peer_opts: Some(PeerConnectionOptions {
                    connect_timeout: Some(PEER_CONNECT_TIMEOUT),
                    read_write_timeout: Some(PEER_RW_TIMEOUT),
                    keep_alive_interval: None,
                    max_request_window: Some(MAX_REQUEST_WINDOW),
                }),
            }),
            default_storage_factory: Some(StreamStorageFactory::new(dir.clone()).boxed()),
            runtime_worker_threads: Some(BLOCKING_PERMITS),
            peer_limit: Some(PEER_LIMIT),
            disable_local_service_discovery: true,
            disable_upload: options.disable_upload,
            client_name_and_version: Some(format!("Polarity/{}", env!("CARGO_PKG_VERSION"))),
            ..Default::default()
        };

        let session = match dht_persistence_path {
            Some(path) => {
                let persistence =
                    Some(DhtPersistenceConfig { config_filename: Some(path), dump_interval: Some(DHT_DUMP_INTERVAL) });
                match Session::new_with_opts(dir.clone(), make_session_opts(persistence)).await {
                    Ok(s) => s,
                    Err(e) => {
                        tracing::warn!("persistent DHT unavailable, falling back to ephemeral DHT: {e:#}");
                        Session::new_with_opts(dir.clone(), make_session_opts(None))
                            .await
                            .map_err(|e| format!("couldn't start: {e:#}"))?
                    }
                }
            }
            None => Session::new_with_opts(dir.clone(), make_session_opts(None))
                .await
                .map_err(|e| format!("couldn't start: {e:#}"))?,
        };

        let files = Arc::new(Registry::default());
        let server = Server::start(files.clone()).await.map_err(|e| format!("couldn't serve the stream: {e}"))?;
        Ok(Engine {
            session,
            server,
            files,
            state: Mutex::default(),
            open_lock: tokio::sync::Mutex::new(()),
            generation: AtomicU64::new(0),
            cancel_notify: Notify::new(),
            trash_seq: AtomicU64::new(0),
            folder_seq: AtomicU64::new(0),
            dir,
            options,
        })
    }

    pub fn owns(&self, url: &str) -> bool {
        self.server.owns(url)
    }

    pub fn upload_disabled(&self) -> bool {
        self.options.disable_upload
    }

    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Reserves and returns a fresh monotonic open generation, immediately cancelling any
    /// in-flight operation for earlier generations.
    ///
    /// Callers coordinating serialized open/close guards (such as `src-tauri`) can reserve a
    /// generation under their own lock and pass it to [`Engine::open_for_generation`] so a stale
    /// task cannot bump `generation` over a newer open and always knows its exact `eng_gen` for
    /// [`Engine::close_if_generation`].
    pub fn reserve_generation(&self) -> u64 {
        self.bump_generation()
    }

    #[doc(hidden)]
    pub fn listen_addr(&self) -> Option<SocketAddr> {
        self.session.listen_addr()
    }

    pub async fn open(&self, request: &Request, limits: Limits, on_step: OnStep) -> Result<Opened, String> {
        let hash = magnet::info_hash(&request.info_hash).ok_or("This source's torrent id isn't valid.")?;
        let _ = parse_id20(&hash).ok_or("This source's torrent id isn't valid.")?;
        if limits.disable_upload && !self.options.disable_upload {
            return Err("Upload is enabled on this engine; restart with uploading disabled.".into());
        }
        let generation = self.bump_generation();
        self.open_for_generation(generation, request, limits, on_step).await
    }

    /// Opens `request` under a generation previously minted by [`Engine::reserve_generation`].
    /// If a newer generation has already superseded `generation`, returns `Err` without modifying
    /// engine state or evicting the newer torrent.
    pub async fn open_for_generation(
        &self,
        generation: u64,
        request: &Request,
        limits: Limits,
        on_step: OnStep,
    ) -> Result<Opened, String> {
        let hash = magnet::info_hash(&request.info_hash).ok_or("This source's torrent id isn't valid.")?;
        let id20 = parse_id20(&hash).ok_or("This source's torrent id isn't valid.")?;
        let stale = || self.generation.load(Ordering::SeqCst) != generation;
        if stale() {
            return Err(CLOSED.into());
        }
        if limits.disable_upload && !self.options.disable_upload {
            return Err("Upload is enabled on this engine; restart with uploading disabled.".into());
        }
        let keep_sharing = limits.keep_sharing && !limits.disable_upload && !self.options.disable_upload;
        let effective_limits = Limits { keep_sharing, ..limits };

        let trackers = magnet::trackers(&request.sources);
        let started = Instant::now();
        on_step(Step::Searching { trackers: trackers.len(), dht: self.options.dht });

        let mut open_guard = self.open_lock.lock().await;
        if stale() {
            return Err(CLOSED.into());
        }
        self.session.ratelimits.set_download_bps(effective_limits.download_bps);
        self.session.ratelimits.set_upload_bps(if self.options.disable_upload {
            None
        } else {
            effective_limits.upload_bps
        });

        // Reuse an already-playing torrent for the same info_hash (even when keep_sharing == false)
        // so season-pack episode switches keep all connected swarm peers alive.
        let mut candidate: Option<Active> = None;
        let playing = lock(&self.state).playing.take();
        if let Some((old_id, active)) = playing {
            active.signal_done();
            self.files.clear_if(old_id);
            self.refresh_meta_peers(&active.torrent);
            let same_hash = active.torrent.info_hash() == id20;
            let folder_ok = !keep_sharing || active.folder == self.dir.join(&hash);
            if same_hash && folder_ok {
                candidate = Some(active);
            } else if keep_sharing {
                lock(&self.state).kept.push_back(active);
            } else {
                self.remove_with_folder(active.torrent, active.folder, false).await;
            }
        }
        if candidate.is_none() {
            candidate = self.take_kept(id20);
        }
        if !keep_sharing {
            self.drain_kept().await;
        }

        // Attempt to reuse a live or kept torrent after verifying health and initialization.
        let mut resolved: Option<ResolvedOpen> = None;
        if let Some(mut reused) = candidate {
            match self.prepare_reused_torrent(&reused.torrent, generation).await {
                Ok(true) => {
                    let meta_info = {
                        let meta = reused.torrent.metadata.load();
                        meta.as_ref().map(|m| {
                            let files: Vec<(PathBuf, u64)> =
                                m.file_infos.iter().map(|fi| (fi.relative_filename.clone(), fi.len)).collect();
                            (m.torrent_bytes.clone(), files)
                        })
                    };
                    if let Some((torrent_bytes, files)) = meta_info {
                        self.store_meta_cache_preserving_peers(id20, torrent_bytes, files.clone());
                        let files_count = files.len();
                        let chosen = match resolve_file_idx(request, &files) {
                            Ok(idx) => idx,
                            Err(err) => {
                                self.dispose_unused_reused(reused, keep_sharing).await;
                                return Err(err);
                            }
                        };
                        let (chosen_size, chosen_ext) = (files[chosen].1, extension(&files[chosen].0));
                        on_step(Step::Metadata {
                            files: files_count,
                            chosen: chosen + 1,
                            ext: chosen_ext.clone(),
                            size: chosen_size,
                            ms: 0,
                        });
                        if effective_limits.cache_bytes > 0 && chosen_size > effective_limits.cache_bytes {
                            self.dispose_unused_reused(reused, keep_sharing).await;
                            return Err(cache_limit_error(chosen_size, effective_limits.cache_bytes));
                        }
                        let additional = if reused.selected_files.contains(&chosen) { 0 } else { chosen_size };
                        let new_total = reused.total_bytes.saturating_add(additional);
                        if effective_limits.cache_bytes > 0 && new_total > effective_limits.cache_bytes {
                            // Cumulative pack bytes would exceed cache_bytes: drop old pack files
                            // and re-add cleanly from meta_cache with only the new episode.
                            self.remove_with_folder(reused.torrent, reused.folder, true).await;
                        } else {
                            if additional > 0 {
                                self.make_room(new_total, effective_limits.cache_bytes).await;
                            }
                            if chosen != reused.file {
                                let selected = HashSet::from([chosen]);
                                match self.session.update_only_files(&reused.torrent, &selected).await {
                                    Ok(()) => {
                                        reused.selected_files.insert(chosen);
                                        reused.total_bytes = new_total;
                                        resolved = Some(ResolvedOpen {
                                            torrent: reused.torrent,
                                            file: chosen,
                                            size: chosen_size,
                                            ext: chosen_ext,
                                            files_count,
                                            selected_files: reused.selected_files,
                                            total_bytes: reused.total_bytes,
                                            folder: reused.folder,
                                        });
                                    }
                                    Err(e) => {
                                        tracing::warn!("update_only_files failed on reused torrent, re-adding: {e:#}");
                                        self.remove_with_folder(reused.torrent, reused.folder, true).await;
                                    }
                                }
                            } else {
                                resolved = Some(ResolvedOpen {
                                    torrent: reused.torrent,
                                    file: chosen,
                                    size: chosen_size,
                                    ext: chosen_ext,
                                    files_count,
                                    selected_files: reused.selected_files,
                                    total_bytes: reused.total_bytes,
                                    folder: reused.folder,
                                });
                            }
                        }
                    } else {
                        self.remove_with_folder(reused.torrent, reused.folder, true).await;
                    }
                }
                Ok(false) => {
                    // Torrent was in Error/broken state; remove and fall through to clean re-add.
                    self.remove_with_folder(reused.torrent, reused.folder, true).await;
                }
                Err(closed_err) => {
                    self.dispose_unused_reused(reused, keep_sharing).await;
                    return Err(closed_err);
                }
            }
        }

        let ResolvedOpen { torrent, file, size, ext, files_count, selected_files, total_bytes, folder } = match resolved
        {
            Some(r) => r,
            None => {
                if stale() {
                    return Err(CLOSED.into());
                }
                match self.lookup_meta_cache(id20) {
                    Some(cached) => {
                        let files_count = cached.files.len();
                        let file = resolve_file_idx(request, &cached.files)?;
                        let (size, ext) = (cached.files[file].1, extension(&cached.files[file].0));
                        on_step(Step::Metadata { files: files_count, chosen: file + 1, ext: ext.clone(), size, ms: 0 });
                        if effective_limits.cache_bytes > 0 && size > effective_limits.cache_bytes {
                            return Err(cache_limit_error(size, effective_limits.cache_bytes));
                        }
                        self.make_room(size, effective_limits.cache_bytes).await;
                        let (torrent, folder) = self
                            .add_from_bytes(
                                &hash,
                                cached.torrent_bytes,
                                file,
                                cached.seen_peers,
                                &trackers,
                                keep_sharing,
                                generation,
                            )
                            .await?;
                        ResolvedOpen {
                            torrent,
                            file,
                            size,
                            ext,
                            files_count,
                            selected_files: HashSet::from([file]),
                            total_bytes: size,
                            folder,
                        }
                    }
                    None => {
                        // Release `open_lock` during slow network metadata resolution so newer
                        // opens/closes can cancel immediately without blocking behind this call.
                        drop(open_guard);

                        // Single-pass cold open when `file_idx` is already known: keeps
                        // `resolved_magnet.peer_rx` (in-flight DHT + tracker stream) alive without
                        // dropping connected peers.
                        if let Some(known_idx) = request.file_idx {
                            match self.add_single_pass(&hash, known_idx, &trackers, effective_limits, generation).await
                            {
                                Ok((torrent, folder, was_added)) => {
                                    let ms = started.elapsed().as_millis() as u64;
                                    let files_and_bytes = {
                                        let meta = torrent.metadata.load();
                                        meta.as_ref().map(|m| {
                                            let files: Vec<(PathBuf, u64)> = m
                                                .file_infos
                                                .iter()
                                                .map(|fi| (fi.relative_filename.clone(), fi.len))
                                                .collect();
                                            (m.torrent_bytes.clone(), files)
                                        })
                                    };
                                    if let Some((ref tb, ref files)) = files_and_bytes {
                                        self.store_meta_cache_preserving_peers(id20, tb.clone(), files.clone());
                                    }

                                    open_guard = self.open_lock.lock().await;
                                    if stale() {
                                        if was_added && !self.is_managed_by_state(&torrent) {
                                            self.remove_with_folder(torrent, folder, false).await;
                                        }
                                        return Err(CLOSED.into());
                                    }
                                    let Some((_, files)) = files_and_bytes else {
                                        if was_added && !self.is_managed_by_state(&torrent) {
                                            self.remove_with_folder(torrent, folder, false).await;
                                        }
                                        return Err("The torrent couldn't be opened.".into());
                                    };
                                    let files_count = files.len();
                                    let file = match resolve_file_idx(request, &files) {
                                        Ok(file) => file,
                                        Err(e) => {
                                            if was_added && !self.is_managed_by_state(&torrent) {
                                                self.remove_with_folder(torrent, folder, false).await;
                                            }
                                            return Err(e);
                                        }
                                    };
                                    let (size, ext) = (files[file].1, extension(&files[file].0));
                                    on_step(Step::Metadata {
                                        files: files_count,
                                        chosen: file + 1,
                                        ext: ext.clone(),
                                        size,
                                        ms,
                                    });
                                    if effective_limits.cache_bytes > 0 && size > effective_limits.cache_bytes {
                                        if was_added && !self.is_managed_by_state(&torrent) {
                                            self.remove_with_folder(torrent, folder, true).await;
                                        }
                                        return Err(cache_limit_error(size, effective_limits.cache_bytes));
                                    }
                                    self.make_room(size, effective_limits.cache_bytes).await;

                                    // Verify the torrent is still live in the session (an overtaken
                                    // peer call may have deleted it if we got `AlreadyManaged`).
                                    let still_present = self.session.get(TorrentIdOrHash::Id(torrent.id())).is_some();
                                    let (torrent, folder) = if still_present {
                                        if !was_added {
                                            match self.prepare_reused_torrent(&torrent, generation).await? {
                                                true => {
                                                    let selected = HashSet::from([file]);
                                                    if self.session.update_only_files(&torrent, &selected).await.is_ok()
                                                    {
                                                        (torrent, folder)
                                                    } else {
                                                        self.remove_with_folder(torrent, folder, true).await;
                                                        let cached = self
                                                            .lookup_meta_cache(id20)
                                                            .ok_or("The torrent couldn't be opened.")?;
                                                        self.add_from_bytes(
                                                            &hash,
                                                            cached.torrent_bytes,
                                                            file,
                                                            cached.seen_peers,
                                                            &trackers,
                                                            keep_sharing,
                                                            generation,
                                                        )
                                                        .await?
                                                    }
                                                }
                                                false => {
                                                    self.remove_with_folder(torrent, folder, true).await;
                                                    let cached = self
                                                        .lookup_meta_cache(id20)
                                                        .ok_or("The torrent couldn't be opened.")?;
                                                    self.add_from_bytes(
                                                        &hash,
                                                        cached.torrent_bytes,
                                                        file,
                                                        cached.seen_peers,
                                                        &trackers,
                                                        keep_sharing,
                                                        generation,
                                                    )
                                                    .await?
                                                }
                                            }
                                        } else {
                                            (torrent, folder)
                                        }
                                    } else {
                                        let cached =
                                            self.lookup_meta_cache(id20).ok_or("The torrent couldn't be opened.")?;
                                        self.add_from_bytes(
                                            &hash,
                                            cached.torrent_bytes,
                                            file,
                                            cached.seen_peers,
                                            &trackers,
                                            keep_sharing,
                                            generation,
                                        )
                                        .await?
                                    };
                                    ResolvedOpen {
                                        torrent,
                                        file,
                                        size,
                                        ext,
                                        files_count,
                                        selected_files: HashSet::from([file]),
                                        total_bytes: size,
                                        folder,
                                    }
                                }
                                Err(SinglePassError::OutOfRange) => {
                                    // Rare: add-on supplied an invalid `file_idx` on cold open.
                                    // Fetch the file list to report the exact file count.
                                    let listed = self.list(&hash, &trackers, generation).await?;
                                    if stale() {
                                        return Err(CLOSED.into());
                                    }
                                    let files: Vec<(PathBuf, u64)> = listed
                                        .info
                                        .iter_file_details()
                                        .map(|f| (f.filename.to_pathbuf(), f.len))
                                        .collect();
                                    return Err(format!(
                                        "The add-on asked for file {} but this torrent has {}.",
                                        known_idx + 1,
                                        files.len()
                                    ));
                                }
                                Err(SinglePassError::Fatal(msg)) => return Err(msg),
                            }
                        } else {
                            // `file_idx` is None: fetch the file list first so `pick_file` can
                            // match `filename` / `episode_hint` before creating any torrent state.
                            let listed = self.list(&hash, &trackers, generation).await?;
                            if stale() {
                                return Err(CLOSED.into());
                            }
                            let files: Vec<(PathBuf, u64)> =
                                listed.info.iter_file_details().map(|f| (f.filename.to_pathbuf(), f.len)).collect();
                            if !files.iter().all(|(p, _)| stays_inside(p)) {
                                return Err(UNSAFE_NAMES.into());
                            }
                            let ms = started.elapsed().as_millis() as u64;
                            self.store_meta_cache(CachedMeta {
                                info_hash: id20,
                                torrent_bytes: listed.torrent_bytes.clone(),
                                files: files.clone(),
                                seen_peers: listed.seen_peers.clone(),
                            });

                            open_guard = self.open_lock.lock().await;
                            if stale() {
                                return Err(CLOSED.into());
                            }
                            let files_count = files.len();
                            let file = resolve_file_idx(request, &files)?;
                            let (size, ext) = (files[file].1, extension(&files[file].0));
                            on_step(Step::Metadata {
                                files: files_count,
                                chosen: file + 1,
                                ext: ext.clone(),
                                size,
                                ms,
                            });
                            if effective_limits.cache_bytes > 0 && size > effective_limits.cache_bytes {
                                return Err(cache_limit_error(size, effective_limits.cache_bytes));
                            }
                            self.make_room(size, effective_limits.cache_bytes).await;
                            let (torrent, folder) = self
                                .add_from_bytes(
                                    &hash,
                                    listed.torrent_bytes,
                                    file,
                                    listed.seen_peers,
                                    &trackers,
                                    keep_sharing,
                                    generation,
                                )
                                .await?;
                            ResolvedOpen {
                                torrent,
                                file,
                                size,
                                ext,
                                files_count,
                                selected_files: HashSet::from([file]),
                                total_bytes: size,
                                folder,
                            }
                        }
                    }
                }
            }
        };

        if stale() {
            if !self.is_managed_by_state(&torrent) {
                self.remove_with_folder(torrent, folder, false).await;
            }
            return Err(CLOSED.into());
        }

        let cancel = CancelSignal::new();
        let player_opened = Arc::new(AtomicBool::new(false));
        let id = {
            let mut state = lock(&self.state);
            state.next += 1;
            let id = state.next;
            state.playing = Some((
                id,
                Active { torrent: torrent.clone(), file, selected_files, total_bytes, folder, cancel: cancel.clone() },
            ));
            id
        };
        self.files.set(id, torrent.clone(), file, size, cancel.clone(), player_opened.clone());
        drop(open_guard);

        // Pre-warm byte 0 (piece 0) immediately so peers fetch playback head during IPC + player
        // startup; only conditionally warm container tail AFTER byte-0 header is verified.
        tokio::spawn(warm_stream_edges(torrent.clone(), file, size, ext.clone(), cancel.clone()));

        tokio::spawn(report(torrent, file, size, files_count > 1, cancel, player_opened, on_step));
        Ok(Opened { url: self.server.url(id, ext.as_deref()), size })
    }

    pub async fn close(&self, limits: Limits) {
        self.bump_generation();
        let _guard = self.open_lock.lock().await;
        self.close_locked(limits).await;
    }

    /// Closes the active stream ONLY if the engine's generation still equals `expected_gen`.
    /// Returns `true` if closed, or `false` if a newer `open()` already superseded `expected_gen`.
    pub async fn close_if_generation(&self, expected_gen: u64, limits: Limits) -> bool {
        if self.generation.load(Ordering::SeqCst) != expected_gen {
            return false;
        }
        let _guard = self.open_lock.lock().await;
        if self
            .generation
            .compare_exchange(expected_gen, expected_gen.wrapping_add(1), Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return false;
        }
        self.cancel_notify.notify_waiters();
        self.close_locked(limits).await;
        true
    }

    async fn close_locked(&self, limits: Limits) {
        let keep_sharing = limits.keep_sharing && !limits.disable_upload && !self.options.disable_upload;
        let playing = lock(&self.state).playing.take();
        if let Some((id, active)) = playing {
            active.signal_done();
            self.files.clear_if(id);
            self.refresh_meta_peers(&active.torrent);
            if keep_sharing {
                lock(&self.state).kept.push_back(active);
            } else {
                self.remove_with_folder(active.torrent, active.folder, false).await;
            }
        }
        if !keep_sharing {
            self.drain_kept().await;
        }
    }

    async fn drain_kept(&self) {
        let kept: VecDeque<Active> = std::mem::take(&mut lock(&self.state).kept);
        for active in kept {
            active.signal_done();
            self.remove_with_folder(active.torrent, active.folder, false).await;
        }
    }

    pub async fn shutdown(&self) {
        self.bump_generation();
        self.server.shutdown();
        let _guard = self.open_lock.lock().await;
        let (playing, kept, pending) = {
            let mut state = lock(&self.state);
            state.meta_cache.clear();
            (state.playing.take(), std::mem::take(&mut state.kept), std::mem::take(&mut state.pending_deletes))
        };
        if let Some((id, _)) = &playing {
            self.files.clear_if(*id);
        }
        for active in playing.map(|(_, a)| a).into_iter().chain(kept) {
            active.signal_done();
            self.remove_with_folder(active.torrent, active.folder, true).await;
        }
        for handle in pending {
            let _ = handle.await;
        }
        self.session.stop().await;
        let _ = empty_dir_async(self.dir.clone()).await;
    }

    fn bump_generation(&self) -> u64 {
        let next = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.cancel_notify.notify_waiters();
        next
    }

    async fn wait_stale(&self, generation: u64) {
        loop {
            let notified = self.cancel_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.generation.load(Ordering::SeqCst) != generation {
                return;
            }
            notified.await;
        }
    }

    fn is_managed_by_state(&self, torrent: &Arc<ManagedTorrent>) -> bool {
        let id = torrent.id();
        let state = lock(&self.state);
        state.playing.as_ref().is_some_and(|(_, a)| a.torrent.id() == id)
            || state.kept.iter().any(|a| a.torrent.id() == id)
    }

    async fn dispose_unused_reused(&self, active: Active, keep_sharing: bool) {
        if keep_sharing {
            self.restore_kept(active);
        } else {
            self.remove_with_folder(active.torrent, active.folder, false).await;
        }
    }

    /// Ensures a reused torrent is healthy and initialized before calling `update_only_files`.
    /// Returns `Ok(true)` if ready to use, `Ok(false)` if in `Error` state (caller should remove
    /// and re-add), or `Err(CLOSED)` if overtaken by a newer generation.
    async fn prepare_reused_torrent(&self, torrent: &Arc<ManagedTorrent>, generation: u64) -> Result<bool, String> {
        match torrent.stats().state {
            TorrentStatsState::Error => Ok(false),
            TorrentStatsState::Live => Ok(true),
            TorrentStatsState::Paused => match self.session.unpause(torrent).await {
                Ok(()) => Ok(true),
                Err(e) => {
                    tracing::warn!("failed to unpause reused torrent: {e:#}");
                    Ok(false)
                }
            },
            TorrentStatsState::Initializing { .. } => {
                let wait = tokio::select! {
                    biased;
                    _ = self.wait_stale(generation) => return Err(CLOSED.into()),
                    res = torrent.wait_until_initialized() => res,
                };
                match wait {
                    Ok(()) => Ok(!matches!(torrent.stats().state, TorrentStatsState::Error)),
                    Err(e) => {
                        tracing::warn!("reused torrent failed initialization: {e:#}");
                        Ok(false)
                    }
                }
            }
        }
    }

    fn alloc_folder(&self, hash: &str, keep_sharing: bool) -> (String, PathBuf) {
        let sub = if keep_sharing {
            hash.to_owned()
        } else {
            let seq = self.folder_seq.fetch_add(1, Ordering::Relaxed);
            format!("{hash}-{seq}")
        };
        let path = self.dir.join(&sub);
        (sub, path)
    }

    /// Ask peers for the torrent's file list (and who has it), cancelling immediately if overtaken.
    async fn list(&self, hash: &str, trackers: &[String], generation: u64) -> Result<ListOnlyResponse, String> {
        let options = AddTorrentOptions {
            list_only: true,
            initial_peers: (!self.options.initial_peers.is_empty()).then(|| self.options.initial_peers.clone()),
            peer_opts: Some(PeerConnectionOptions {
                connect_timeout: Some(LIST_CONNECT_TIMEOUT),
                read_write_timeout: Some(LIST_RW_TIMEOUT),
                keep_alive_interval: None,
                max_request_window: None,
            }),
            ..Default::default()
        };
        let timeout = self.options.metadata_timeout;
        let magnet_url = magnet::magnet(hash, trackers);
        let listed = tokio::select! {
            biased;
            _ = self.wait_stale(generation) => return Err(CLOSED.into()),
            res = tokio::time::timeout(
                timeout,
                self.session.add_torrent(AddTorrent::from_url(magnet_url), Some(options)),
            ) => res
                .map_err(|_| format!("No peers sent this torrent's file list within {} s.", timeout.as_secs()))?
                .map_err(|e| format!("The torrent couldn't be opened: {e:#}"))?,
        };
        match listed {
            AddTorrentResponse::ListOnly(l) => Ok(l),
            _ => Err("The torrent couldn't be opened.".into()),
        }
    }

    /// Single-pass cold open when `file_idx` is known: resolves magnet metadata and starts
    /// downloading directly while keeping `resolved_magnet.peer_rx` alive.
    async fn add_single_pass(
        &self,
        hash: &str,
        file: usize,
        trackers: &[String],
        limits: Limits,
        generation: u64,
    ) -> Result<(Arc<ManagedTorrent>, PathBuf, bool), SinglePassError> {
        let (sub_folder, folder) = self.alloc_folder(hash, limits.keep_sharing);
        let storage_factory =
            StreamStorageFactory::for_folder(folder.clone()).with_cache_limit(file, limits.cache_bytes).boxed();
        let options = AddTorrentOptions {
            only_files: Some(vec![file]),
            overwrite: true,
            sub_folder: Some(sub_folder),
            storage_factory: Some(storage_factory),
            initial_peers: (!self.options.initial_peers.is_empty()).then(|| self.options.initial_peers.clone()),
            ..Default::default()
        };
        let timeout = self.options.metadata_timeout;
        let magnet_url = magnet::magnet(hash, trackers);
        let added = tokio::select! {
            biased;
            _ = self.wait_stale(generation) => return Err(SinglePassError::Fatal(CLOSED.into())),
            res = tokio::time::timeout(
                timeout,
                self.session.add_torrent(AddTorrent::from_url(magnet_url), Some(options)),
            ) => match res {
                Err(_) => return Err(SinglePassError::Fatal(format!(
                    "No peers sent this torrent's file list within {} s.",
                    timeout.as_secs()
                ))),
                Ok(Err(e)) => {
                    let msg = format!("{e:#}");
                    if msg.contains("is out of range") {
                        return Err(SinglePassError::OutOfRange);
                    }
                    if msg.contains(UNSAFE_NAMES) {
                        return Err(SinglePassError::Fatal(UNSAFE_NAMES.into()));
                    }
                    if msg.contains("larger than the torrent cache limit") {
                        return Err(SinglePassError::Fatal(e.to_string()));
                    }
                    return Err(SinglePassError::Fatal(format!("The torrent couldn't be opened: {msg}")));
                }
                Ok(Ok(resp)) => resp,
            },
        };
        match added {
            AddTorrentResponse::Added(_, t) => Ok((t, folder, true)),
            AddTorrentResponse::AlreadyManaged(_, t) => {
                let actual_folder = t.output_folder().to_path_buf();
                Ok((t, actual_folder, false))
            }
            AddTorrentResponse::ListOnly(_) => Err(SinglePassError::Fatal("The torrent couldn't be opened.".into())),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn add_from_bytes(
        &self,
        hash: &str,
        torrent_bytes: Bytes,
        file: usize,
        peers: Vec<SocketAddr>,
        trackers: &[String],
        keep_sharing: bool,
        generation: u64,
    ) -> Result<(Arc<ManagedTorrent>, PathBuf), String> {
        let (sub_folder, folder) = self.alloc_folder(hash, keep_sharing);
        let peers: Vec<SocketAddr> = self.options.initial_peers.iter().copied().chain(peers).collect();
        let storage_factory = StreamStorageFactory::for_folder(folder.clone()).boxed();
        let options = AddTorrentOptions {
            only_files: Some(vec![file]),
            overwrite: true,
            sub_folder: Some(sub_folder),
            storage_factory: Some(storage_factory),
            initial_peers: (!peers.is_empty()).then_some(peers),
            trackers: (!trackers.is_empty()).then(|| trackers.to_vec()),
            ..Default::default()
        };
        let added = self
            .session
            .add_torrent(AddTorrent::from_bytes(torrent_bytes.clone()), Some(options))
            .await
            .map_err(|e| format!("The torrent couldn't be opened: {e:#}"))?;
        match added {
            AddTorrentResponse::Added(_, t) => Ok((t, folder)),
            AddTorrentResponse::AlreadyManaged(_, t) => {
                let actual_folder = t.output_folder().to_path_buf();
                if self.prepare_reused_torrent(&t, generation).await? {
                    let selected = HashSet::from([file]);
                    if self.session.update_only_files(&t, &selected).await.is_ok() {
                        return Ok((t, actual_folder));
                    }
                }
                // Managed torrent was broken/erroring or rejected file switch: replace cleanly.
                self.remove_with_folder(t, actual_folder, true).await;
                let (retry_sub, retry_folder) = self.alloc_folder(hash, keep_sharing);
                let retry_opts = AddTorrentOptions {
                    only_files: Some(vec![file]),
                    overwrite: true,
                    sub_folder: Some(retry_sub),
                    storage_factory: Some(StreamStorageFactory::for_folder(retry_folder.clone()).boxed()),
                    initial_peers: (!self.options.initial_peers.is_empty()).then(|| self.options.initial_peers.clone()),
                    trackers: (!trackers.is_empty()).then(|| trackers.to_vec()),
                    ..Default::default()
                };
                match self
                    .session
                    .add_torrent(AddTorrent::from_bytes(torrent_bytes), Some(retry_opts))
                    .await
                    .map_err(|e| format!("The torrent couldn't be opened: {e:#}"))?
                {
                    AddTorrentResponse::Added(_, t) => Ok((t, retry_folder)),
                    _ => Err("The torrent couldn't be opened.".into()),
                }
            }
            AddTorrentResponse::ListOnly(_) => Err("The torrent couldn't be opened.".into()),
        }
    }

    /// A torrent kept for sharing, matched by `Id20` (reused even when switching episodes in a pack).
    fn take_kept(&self, id20: Id20) -> Option<Active> {
        let mut state = lock(&self.state);
        let at = state.kept.iter().position(|a| a.torrent.info_hash() == id20)?;
        state.kept.remove(at)
    }

    fn restore_kept(&self, active: Active) {
        lock(&self.state).kept.push_back(active);
    }

    fn lookup_meta_cache(&self, id20: Id20) -> Option<CachedMeta> {
        let state = lock(&self.state);
        state.meta_cache.iter().find(|c| c.info_hash == id20).map(|c| CachedMeta {
            info_hash: c.info_hash,
            torrent_bytes: c.torrent_bytes.clone(),
            files: c.files.clone(),
            seen_peers: c.seen_peers.clone(),
        })
    }

    fn store_meta_cache(&self, entry: CachedMeta) {
        let mut state = lock(&self.state);
        state.meta_cache.retain(|c| c.info_hash != entry.info_hash);
        if state.meta_cache.len() >= META_CACHE_CAP {
            state.meta_cache.pop_front();
        }
        state.meta_cache.push_back(entry);
    }

    fn store_meta_cache_preserving_peers(&self, id20: Id20, torrent_bytes: Bytes, files: Vec<(PathBuf, u64)>) {
        let mut state = lock(&self.state);
        let existing_peers =
            state.meta_cache.iter().find(|c| c.info_hash == id20).map(|c| c.seen_peers.clone()).unwrap_or_default();
        state.meta_cache.retain(|c| c.info_hash != id20);
        if state.meta_cache.len() >= META_CACHE_CAP {
            state.meta_cache.pop_front();
        }
        state.meta_cache.push_back(CachedMeta { info_hash: id20, torrent_bytes, files, seen_peers: existing_peers });
    }

    /// Harvests proven-live peers from an active torrent into `meta_cache` before close/removal so
    /// subsequent retries or switches connect immediately.
    fn refresh_meta_peers(&self, torrent: &ManagedTorrent) {
        let Some(live) = torrent.live() else { return };
        let snap = live.per_peer_stats_snapshot(Default::default());
        if snap.peers.is_empty() {
            return;
        }
        let live_peers: Vec<SocketAddr> = snap.peers.keys().filter_map(|k| k.parse::<SocketAddr>().ok()).collect();
        if live_peers.is_empty() {
            return;
        }
        let id20 = torrent.info_hash();
        let mut state = lock(&self.state);
        if let Some(entry) = state.meta_cache.iter_mut().find(|c| c.info_hash == id20) {
            for addr in live_peers {
                if !entry.seen_peers.contains(&addr) {
                    entry.seen_peers.push(addr);
                }
            }
            if entry.seen_peers.len() > MAX_CACHED_PEERS {
                let excess = entry.seen_peers.len() - MAX_CACHED_PEERS;
                entry.seen_peers.drain(..excess);
            }
        }
    }

    async fn make_room(&self, incoming: u64, cap: u64) {
        if cap == 0 {
            return;
        }
        loop {
            let oldest = {
                let mut state = lock(&self.state);
                if state.kept.iter().map(|a| a.total_bytes).sum::<u64>() + incoming <= cap {
                    return;
                }
                state.kept.pop_front()
            };
            let Some(active) = oldest else { return };
            self.remove_with_folder(active.torrent, active.folder, true).await;
        }
    }

    /// Detach `torrent` from the session and delete its cache folder off the Tokio async worker.
    ///
    /// Both `rename` and `remove_dir_all` run inside `spawn_blocking`. Unique non-kept folders
    /// (`dir/<hash>-<seq>`) never block `Engine::open()` unless `wait_disk == true`.
    async fn remove_with_folder(&self, torrent: Arc<ManagedTorrent>, folder: PathBuf, wait_disk: bool) {
        self.refresh_meta_peers(&torrent);
        let id = torrent.id();
        let hash = hex(&torrent.info_hash());
        // Detach without librqbit's synchronous per-file remove loop on the async worker.
        if let Err(e) = self.session.delete(TorrentIdOrHash::Id(id), false).await {
            tracing::warn!("couldn't remove a torrent: {e:#}");
        }
        drop(torrent);
        let is_shared_hash_dir = folder == self.dir.join(&hash);
        let seq = self.trash_seq.fetch_add(1, Ordering::Relaxed);
        let trash = self.dir.join(format!(".rm-{hash}-{seq}"));
        let handle = tokio::task::spawn_blocking(move || {
            let to_delete = match std::fs::rename(&folder, &trash) {
                Ok(()) => trash,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                Err(_) => folder,
            };
            for attempt in 0..4u8 {
                match std::fs::remove_dir_all(&to_delete) {
                    Ok(()) => return,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                    Err(_) if attempt < 3 => std::thread::sleep(Duration::from_millis(25 * u64::from(attempt + 1))),
                    Err(_) => return,
                }
            }
        });
        if wait_disk || is_shared_hash_dir {
            let _ = handle.await;
        } else {
            let mut state = lock(&self.state);
            state.pending_deletes.retain(|h| !h.is_finished());
            state.pending_deletes.push(handle);
        }
    }
}

struct ResolvedOpen {
    torrent: Arc<ManagedTorrent>,
    file: usize,
    size: u64,
    ext: Option<String>,
    files_count: usize,
    selected_files: HashSet<usize>,
    total_bytes: u64,
    folder: PathBuf,
}

enum SinglePassError {
    OutOfRange,
    Fatal(String),
}

fn cache_limit_error(size: u64, cap: u64) -> String {
    format!(
        "This file ({:.1} GB) is larger than the torrent cache limit ({:.1} GB) in Settings → Sources.",
        size as f64 / 1e9,
        cap as f64 / 1e9
    )
}

/// Tail window to pre-fetch ONLY AFTER byte 0 (piece 0) is verified, so container footers (`moov`
/// atoms in non-faststart MP4/MOV or `Cues` in MKV/WebM) are ready without starving piece 0.
fn container_tail_window(ext: Option<&str>, size: u64) -> Option<u64> {
    if size <= 4 * 1024 * 1024 {
        return None;
    }
    let want = match ext? {
        "mp4" | "m4v" | "mov" => 4 * 1024 * 1024,
        "mkv" | "webm" => 512 * 1024,
        _ => return None,
    };
    Some(want.min(size / 10))
}

/// Returns `true` if `head` is an ISO BMFF / QuickTime container where top-level `moov` appears
/// before `mdat` (faststart), meaning no EOF tail warmup is needed.
fn is_mp4_faststart(head: &[u8]) -> bool {
    let mut off = 0usize;
    while off + 8 <= head.len() {
        let raw_size = u32::from_be_bytes([head[off], head[off + 1], head[off + 2], head[off + 3]]);
        let box_type = &head[off + 4..off + 8];
        if box_type == b"moov" {
            return true;
        }
        if box_type == b"mdat" {
            return false;
        }
        let box_size: u64 = if raw_size == 1 {
            if off + 16 > head.len() {
                return false;
            }
            u64::from_be_bytes([
                head[off + 8],
                head[off + 9],
                head[off + 10],
                head[off + 11],
                head[off + 12],
                head[off + 13],
                head[off + 14],
                head[off + 15],
            ])
        } else if raw_size < 8 {
            return false;
        } else {
            u64::from(raw_size)
        };
        if box_size < 8 {
            return false;
        }
        let Ok(step) = usize::try_from(box_size) else { return false };
        let Some(next) = off.checked_add(step) else { return false };
        off = next;
    }
    false
}

async fn warm_stream_edges(
    torrent: Arc<ManagedTorrent>,
    file: usize,
    size: u64,
    ext: Option<String>,
    cancel: CancelSignal,
) {
    if size == 0 {
        return;
    }
    let fut = async {
        let Ok(mut stream) = torrent.stream(file).await else { return };
        let mut scratch = vec![0u8; 64 * 1024];

        // Phase 1: Immediately pre-warm byte 0 (piece 0) so peers fetch head pieces during IPC +
        // player startup before any tail read can compete for priority.
        let head_target = size.min(HEAD_WARMUP_BYTES);
        let sniff_cap = (size as usize).min(HEAD_SNIFF_BYTES);
        let mut sniff = Vec::with_capacity(sniff_cap.min(64 * 1024));
        let mut head_rem = head_target;
        while head_rem > 0 {
            if cancel.is_cancelled() {
                return;
            }
            let want = head_rem.min(scratch.len() as u64) as usize;
            match stream.read(&mut scratch[..want]).await {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    if sniff.len() < sniff_cap {
                        let keep = (sniff_cap - sniff.len()).min(n);
                        sniff.extend_from_slice(&scratch[..keep]);
                    }
                    head_rem -= n as u64;
                }
            }
        }

        // Phase 2: Only after byte-0 head is verified, conditionally warm container footer.
        let Some(tail_bytes) = container_tail_window(ext.as_deref(), size) else { return };
        if matches!(ext.as_deref(), Some("mp4" | "m4v" | "mov")) && is_mp4_faststart(&sniff) {
            return;
        }
        let start = size.saturating_sub(tail_bytes);
        if start < head_target {
            return;
        }
        if stream.seek(SeekFrom::Start(start)).await.is_err() {
            return;
        }
        let mut remaining = size.saturating_sub(start);
        while remaining > 0 {
            if cancel.is_cancelled() {
                return;
            }
            let want = remaining.min(scratch.len() as u64) as usize;
            match stream.read(&mut scratch[..want]).await {
                Ok(0) | Err(_) => return,
                Ok(n) => remaining -= n as u64,
            }
        }
    };
    tokio::select! {
        biased;
        _ = cancel.cancelled() => (),
        _ = tokio::time::timeout(EDGE_WARMUP_TIMEOUT, fut) => (),
    }
}

/// Periodic peer & progress updates until `cancel` or the file finishes downloading.
/// Uses atomic snapshots on single-file torrents, and throttles cadence once playback has started
/// so steady-state playback avoids repeated multi-file `torrent.stats()` vector clones.
async fn report(
    torrent: Arc<ManagedTorrent>,
    file: usize,
    size: u64,
    multi_file: bool,
    cancel: CancelSignal,
    player_opened: Arc<AtomicBool>,
    on_step: OnStep,
) {
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    let mut last: Option<(u32, u32, u64, u64)> = None;
    let mut last_total_downloaded: Option<u64> = None;
    let mut cached_file_have: u64 = 0;
    let mut ticks = 0u32;
    let mut steady_slow = false;
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return,
            _ = tick.tick() => {}
        }
        if cancel.is_cancelled() {
            return;
        }
        let (connected, connecting, down_bps, have) = if let Some(live) = torrent.live() {
            let snap = live.stats_snapshot();
            let p = &snap.peer_stats;
            let down_bps = live.down_speed_estimator().bps();
            let total_down = live.get_downloaded_bytes();
            let have = if !multi_file {
                total_down.min(size)
            } else {
                if last_total_downloaded != Some(total_down) {
                    last_total_downloaded = Some(total_down);
                    cached_file_have = torrent.stats().file_progress.get(file).copied().unwrap_or(0);
                }
                cached_file_have
            };
            (p.live, p.connecting, down_bps, have)
        } else {
            let stats = torrent.stats();
            let have = stats.file_progress.get(file).copied().unwrap_or(0);
            (0, 0, 0, have)
        };
        let current = (connected, connecting, down_bps, have);
        if last != Some(current) {
            last = Some(current);
            on_step(Step::Peers { connected, connecting, down_bps, have, size });
        }
        if size > 0 && have >= size {
            return;
        }
        ticks = ticks.saturating_add(1);
        if ticks == 4 {
            // Switch from fast 500 ms startup feedback to steady-state cadence.
            tick = tokio::time::interval(Duration::from_secs(1));
            tick.tick().await;
        } else if !steady_slow && ticks > 4 && player_opened.load(Ordering::Relaxed) && have > 0 {
            // Playback is already running and loading screen is gone: back off to 5 s cadence.
            steady_slow = true;
            tick = tokio::time::interval(Duration::from_secs(5));
            tick.tick().await;
        }
    }
}

fn resolve_dht_state_path(dir: &Path, options: &Options) -> Option<PathBuf> {
    if let Some(path) = &options.dht_state {
        return Some(path.clone());
    }
    if dir.file_name() == Some(OsStr::new("torrent-cache")) {
        return dir.parent().map(|p| p.join("torrent-dht.json"));
    }
    None
}

fn resolve_file_idx(request: &Request, files: &[(PathBuf, u64)]) -> Result<usize, String> {
    let count = files.len();
    if count == 0 {
        return Err("This torrent contains no files.".into());
    }
    match request.file_idx {
        Some(i) if i < count => Ok(i),
        Some(i) => Err(format!("The add-on asked for file {} but this torrent has {}.", i + 1, count)),
        None => {
            let borrowed: Vec<(&Path, u64)> = files.iter().map(|(p, len)| (p.as_path(), *len)).collect();
            pick_file(&borrowed, request.filename.as_deref(), request.episode_hint.as_ref())
                .ok_or_else(|| "This torrent contains no files.".into())
        }
    }
}

/// Picks the best file index when `file_idx` is omitted:
/// 1. Case-insensitive path or basename match against `filename` (e.g. `behaviorHints.filename`).
/// 2. Episode match against `episode_hint` (`SxxEyy`, `NxEE`, `- NN`, `E###`, folder season + ep),
///    excluding sample/extras/NCOP/NCED/OVA/PV files when clean matches exist.
/// 3. Largest non-sample video file, falling back to largest video, then largest file overall.
fn pick_file(files: &[(&Path, u64)], filename: Option<&str>, hint: Option<&EpisodeHint>) -> Option<usize> {
    if files.is_empty() {
        return None;
    }

    // Tier 1: Explicit filename match (exact normalized relative path, then basename).
    if let Some(raw_want) = filename.map(str::trim).filter(|s| !s.is_empty()) {
        let want_norm = raw_want.replace('\\', "/").to_ascii_lowercase();
        let want_base = want_norm.rsplit('/').next().unwrap_or(&want_norm);

        let exact = files
            .iter()
            .enumerate()
            .filter(|(_, (p, _))| p.to_string_lossy().replace('\\', "/").to_ascii_lowercase() == want_norm)
            .max_by_key(|(_, (p, len))| (!is_junk_video(p), *len))
            .map(|(i, _)| i);
        if exact.is_some() {
            return exact;
        }

        let by_base = files
            .iter()
            .enumerate()
            .filter(|(_, (p, _))| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase() == want_base)
            })
            .max_by_key(|(_, (p, len))| (!is_junk_video(p), *len))
            .map(|(i, _)| i);
        if by_base.is_some() {
            return by_base;
        }
    }

    // Tier 2: Episode hint match on video files.
    if let Some(hint) = hint.filter(|h| h.episode.is_some() || !h.absolute.is_empty()) {
        let matched = files
            .iter()
            .enumerate()
            .filter(|(_, (p, _))| is_video_file(p))
            .filter_map(|(i, (p, len))| {
                let score = match_episode_hint(p, hint)?;
                Some((i, !is_junk_video(p), score, *len))
            })
            .max_by_key(|&(_, clean, score, len)| (clean, score, len))
            .map(|(i, _, _, _)| i);
        if matched.is_some() {
            return matched;
        }
    }

    // Tier 3: Largest non-sample video -> largest video -> largest file overall.
    let largest_clean_video = files
        .iter()
        .enumerate()
        .filter(|(_, (p, _))| is_video_file(p) && !is_junk_video(p))
        .max_by_key(|(_, (_, len))| *len)
        .map(|(i, _)| i);
    if largest_clean_video.is_some() {
        return largest_clean_video;
    }

    let largest_video = files
        .iter()
        .enumerate()
        .filter(|(_, (p, _))| is_video_file(p))
        .max_by_key(|(_, (_, len))| *len)
        .map(|(i, _)| i);
    largest_video.or_else(|| files.iter().enumerate().max_by_key(|(_, (_, len))| *len).map(|(i, _)| i))
}

fn is_video_file(path: &Path) -> bool {
    extension(path).is_some_and(|e| VIDEO_EXTS.contains(&e.as_str()))
}

fn is_junk_video(path: &Path) -> bool {
    const JUNK_DIRS: &[&str] = &[
        "sample",
        "samples",
        "extras",
        "extra",
        "bonus",
        "featurettes",
        "specials",
        "trailers",
        "trailer",
        "ncop",
        "nced",
        "pv",
        "cm",
        "menus",
        "menu",
    ];
    if let Some(parent) = path.parent() {
        for comp in parent.components() {
            let s = comp.as_os_str().to_string_lossy().to_ascii_lowercase();
            if s.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| JUNK_DIRS.contains(&tok)) {
                return true;
            }
        }
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    for tok in stem.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()) {
        if matches!(tok, "sample" | "trailer" | "extras" | "ncop" | "nced" | "ova" | "oad" | "pv") {
            return true;
        }
        for prefix in ["ncop", "nced", "ova", "oad", "pv"] {
            if let Some(rest) = tok.strip_prefix(prefix) {
                if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                    return true;
                }
            }
        }
    }
    false
}

/// Scores how well `path` matches `hint`. Returns `Some(priority)` (higher is better) or `None`.
fn match_episode_hint(path: &Path, hint: &EpisodeHint) -> Option<u8> {
    let stem = path.file_stem().and_then(|s| s.to_str())?;
    let folder_season = path.parent().and_then(extract_folder_season);

    // 1. Explicit SxxEyy (supports multi-episode like S01E05-E06 / S01E05E06) and NxEE.
    let se_matches = extract_season_episodes(stem);
    if !se_matches.is_empty() {
        for &(s, e) in &se_matches {
            if hint.season == Some(s) && hint.episode == Some(e) {
                return Some(4);
            }
            if hint.season.is_none() && hint.episode == Some(e) {
                return Some(3);
            }
            if hint.absolute.contains(&e)
                && (hint.season.is_none() || hint.season == Some(s) || (s == 1 && hint.season.is_some_and(|ws| ws > 1)))
            {
                return Some(2);
            }
        }
        // Explicit season/episode tags exist on this file and none matched our target.
        return None;
    }

    // 2. Standalone episode markers: `E324`, `Ep05`, `Episode 12`, ` - 05 `, or leading `05 - `.
    let ep_nums = extract_standalone_episodes(stem);
    if ep_nums.is_empty() {
        return None;
    }

    // Check absolute episode numbers first (works regardless of folder season).
    if !hint.absolute.is_empty() {
        for &ep in &ep_nums {
            if hint.absolute.contains(&ep) {
                return Some(3);
            }
        }
    }

    if let Some(want_ep) = hint.episode {
        if ep_nums.contains(&want_ep) {
            return match (hint.season, folder_season) {
                (Some(ws), Some(fs)) if ws == fs => Some(4),
                (Some(_), Some(_)) => None, // Explicitly inside a different Season folder.
                (Some(_), None) => Some(2),
                (None, _) => Some(3),
            };
        }
    }
    None
}

fn extract_folder_season(parent: &Path) -> Option<u32> {
    for comp in parent.components().rev() {
        let s = comp.as_os_str().to_string_lossy();
        let bytes = s.as_bytes();
        let lower = s.to_ascii_lowercase();
        if let Some(pos) = lower.find("season") {
            let rest = &bytes[pos + 6..];
            if let Some((num, _)) = parse_leading_digits(skip_seps(rest), 1, 2) {
                return Some(num);
            }
        }
        // Standalone `S02` / `S2` token.
        for tok in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
            if let Some(rest) = tok.strip_prefix('s') {
                if (1..=2).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_digit()) {
                    if let Ok(num) = rest.parse::<u32>() {
                        return Some(num);
                    }
                }
            }
        }
    }
    None
}

fn extract_season_episodes(stem: &str) -> Vec<(u32, u32)> {
    let b = stem.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let prev_alnum = i > 0 && b[i - 1].is_ascii_alphanumeric();
        // Pattern A: SxxEyy (optional separator, optional chained -Ezz / Ezz).
        if !prev_alnum && b[i].eq_ignore_ascii_case(&b's') {
            if let Some((season, s_end)) = parse_leading_digits(&b[i + 1..], 1, 2) {
                let mut pos = i + 1 + s_end;
                if pos < b.len() && matches!(b[pos], b'.' | b'_' | b'-' | b' ') {
                    pos += 1;
                }
                if pos < b.len() && b[pos].eq_ignore_ascii_case(&b'e') {
                    if let Some((ep, e_len)) = parse_leading_digits(&b[pos + 1..], 1, 4) {
                        let mut end = pos + 1 + e_len;
                        if end == b.len()
                            || !b[end].is_ascii_alphanumeric()
                            || is_version_suffix(&b[end..])
                            || b[end].eq_ignore_ascii_case(&b'e')
                        {
                            out.push((season, ep));
                            // Support chained multi-episode e.g. S01E05E06 or S01E05-E06.
                            while end < b.len() {
                                let mut next = end;
                                if b[next] == b'-' {
                                    next += 1;
                                }
                                if next < b.len() && b[next].eq_ignore_ascii_case(&b'e') {
                                    if let Some((ep2, e2_len)) = parse_leading_digits(&b[next + 1..], 1, 4) {
                                        out.push((season, ep2));
                                        end = next + 1 + e2_len;
                                        continue;
                                    }
                                }
                                break;
                            }
                            i = end;
                            continue;
                        }
                    }
                }
            }
        }
        // Pattern B: NxEE (e.g. 2x05, season 1..=99 to avoid resolutions like 1920x1080).
        if !prev_alnum && b[i].is_ascii_digit() {
            if let Some((season, s_len)) = parse_leading_digits(&b[i..], 1, 2) {
                let x_pos = i + s_len;
                if season > 0 && x_pos < b.len() && b[x_pos].eq_ignore_ascii_case(&b'x') {
                    if let Some((ep, e_len)) = parse_leading_digits(&b[x_pos + 1..], 1, 3) {
                        let end = x_pos + 1 + e_len;
                        if end == b.len() || !b[end].is_ascii_alphanumeric() {
                            out.push((season, ep));
                            i = end;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn extract_standalone_episodes(stem: &str) -> Vec<u32> {
    let b = stem.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;

    // Leading episode number like `05 - Title` or `05. Title` or bare `05`.
    if let Some((ep, len)) = parse_leading_digits(b, 1, 4) {
        let rest = &b[len..];
        if (rest.is_empty()
            || rest.starts_with(b" - ")
            || rest.starts_with(b" ")
            || rest.starts_with(b".")
            || rest.starts_with(b"_")
            || is_version_suffix(rest))
            && !is_resolution_or_year(ep, rest)
        {
            out.push(ep);
        }
    }

    while i < b.len() {
        let prev_alnum = i > 0 && b[i - 1].is_ascii_alphanumeric();
        // Pattern C: `Episode 05`, `Ep.05`, `Ep05`, `E324`.
        if !prev_alnum && b[i].eq_ignore_ascii_case(&b'e') {
            let tail = &b[i..];
            let prefix_len = if tail.len() >= 7 && tail[..7].eq_ignore_ascii_case(b"episode") {
                Some(7)
            } else if tail.len() >= 2 && tail[..2].eq_ignore_ascii_case(b"ep") {
                Some(2)
            } else {
                Some(1)
            };
            if let Some(plen) = prefix_len {
                let mut pos = i + plen;
                if pos < b.len() && matches!(b[pos], b'.' | b'_' | b'-' | b' ') {
                    pos += 1;
                }
                if let Some((ep, elen)) = parse_leading_digits(&b[pos..], 1, 4) {
                    let end = pos + elen;
                    if (end == b.len() || !b[end].is_ascii_alphanumeric() || is_version_suffix(&b[end..]))
                        && !is_resolution_or_year(ep, &b[end..])
                    {
                        out.push(ep);
                        i = end;
                        continue;
                    }
                }
            }
        }
        // Pattern D: Dash-delimited anime/release episode ` - 05 `, ` - 324v2 `, ` - 012 [1080p]`.
        if i + 3 < b.len() && &b[i..i + 3] == b" - " {
            if let Some((ep, elen)) = parse_leading_digits(&b[i + 3..], 1, 4) {
                let end = i + 3 + elen;
                if (end == b.len() || !b[end].is_ascii_alphanumeric() || is_version_suffix(&b[end..]))
                    && !is_resolution_or_year(ep, &b[end..])
                {
                    out.push(ep);
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn parse_leading_digits(bytes: &[u8], min_len: usize, max_len: usize) -> Option<(u32, usize)> {
    let mut len = 0;
    while len < bytes.len() && bytes[len].is_ascii_digit() {
        len += 1;
    }
    if len < min_len || len > max_len {
        return None;
    }
    let s = std::str::from_utf8(&bytes[..len]).ok()?;
    Some((s.parse().ok()?, len))
}

fn skip_seps(mut bytes: &[u8]) -> &[u8] {
    while let Some(&first) = bytes.first() {
        if matches!(first, b' ' | b'.' | b'_' | b'-') {
            bytes = &bytes[1..];
        } else {
            break;
        }
    }
    bytes
}

fn is_version_suffix(rest: &[u8]) -> bool {
    rest.len() >= 2
        && rest[0].eq_ignore_ascii_case(&b'v')
        && rest[1].is_ascii_digit()
        && (rest.len() == 2 || !rest[2].is_ascii_alphanumeric())
}

fn is_resolution_or_year(num: u32, after: &[u8]) -> bool {
    if after.first().is_some_and(|b| b.eq_ignore_ascii_case(&b'p') || b.eq_ignore_ascii_case(&b'i'))
        && matches!(num, 480 | 576 | 720 | 1080 | 2160)
    {
        return true;
    }
    (1950..=2099).contains(&num)
}

pub(crate) fn stays_inside(path: &Path) -> bool {
    use std::path::Component;
    let mut parts = path.components().peekable();
    parts.peek().is_some()
        && parts.all(|c| matches!(c, Component::Normal(n) if !(cfg!(windows) && windows_device(&n.to_string_lossy()))))
}

fn windows_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

fn extension(path: &Path) -> Option<String> {
    path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase)
}

fn hex(id: &Id20) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(40);
    for b in id.0 {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

fn parse_id20(hex_str: &str) -> Option<Id20> {
    let bytes = hex_str.as_bytes();
    if bytes.len() != 40 {
        return None;
    }
    let nibble = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let mut raw = [0u8; 20];
    for (i, slot) in raw.iter_mut().enumerate() {
        *slot = (nibble(bytes[i * 2])? << 4) | nibble(bytes[i * 2 + 1])?;
    }
    Some(Id20::new(raw))
}

fn empty_dir(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::fs::create_dir_all(dir)
}

async fn empty_dir_async(dir: PathBuf) -> std::io::Result<()> {
    tokio::task::spawn_blocking(move || empty_dir(&dir)).await.map_err(|e| std::io::Error::other(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_reach_the_app_in_camel_case() {
        let json =
            serde_json::to_value(Step::Peers { connected: 0, connecting: 2, down_bps: 0, have: 0, size: 619_000_000 })
                .unwrap();
        assert_eq!(
            (&json["kind"], &json["downBps"], json.get("down_bps").is_none()),
            (&serde_json::json!("peers"), &serde_json::json!(0), true)
        );
    }

    #[test]
    fn picks_the_largest_video() {
        let files = [
            (Path::new("a/sample.mkv"), 10),
            (Path::new("a/extras.txt"), 900),
            (Path::new("a/main.mp4"), 500),
            (Path::new("a/other.MKV"), 400),
        ];
        assert_eq!(pick_file(&files, None, None), Some(2));
        let none = [(Path::new("notes.txt"), 5), (Path::new("big.bin"), 50)];
        assert_eq!(pick_file(&none, None, None), Some(1));
        assert_eq!(pick_file(&[], None, None), None);
    }

    #[test]
    fn pick_file_matches_filename_episode_hints_and_filters_junk() {
        // 1. Season pack: filename hint wins over largest file.
        let pack = [
            (Path::new("Silver Harbor/Season 2/Silver.Harbor.S02E01.1080p.mkv"), 900),
            (Path::new("Silver Harbor/Season 2/Silver.Harbor.S02E05.1080p.mkv"), 500),
            (Path::new("Silver Harbor/Season 1/Silver.Harbor.S01E05.1080p.mkv"), 950),
            (Path::new("Silver Harbor/Sample/Silver.Harbor.S02E05.sample.mkv"), 600),
        ];
        assert_eq!(pick_file(&pack, Some("silver.harbor.s02e05.1080p.mkv"), None), Some(1));

        // 2. Episode hint S02E05 skips S01E05 and sample directory.
        let s2e5 = EpisodeHint { season: Some(2), episode: Some(5), absolute: vec![] };
        assert_eq!(pick_file(&pack, None, Some(&s2e5)), Some(1));

        // 3. NxEE and folder-season + leading-number patterns.
        let alt_pack = [
            (Path::new("Season 1/05 - Pilot.mkv"), 800),
            (Path::new("Season 2/05 - Silver Harbor.mkv"), 400),
            (Path::new("Titan.Vanguard.2x06.720p.mkv"), 450),
        ];
        assert_eq!(pick_file(&alt_pack, None, Some(&s2e5)), Some(1));
        let s2e6 = EpisodeHint { season: Some(2), episode: Some(6), absolute: vec![] };
        assert_eq!(pick_file(&alt_pack, None, Some(&s2e6)), Some(2));

        // 4. Anime absolute numbering (`- 324`, `E324`) and junk filtering (NCOP/NCED/OVA/PV).
        let anime_pack = [
            (Path::new("[GrpA] Titan Vanguard - NCOP01 [1080p].mkv"), 900),
            (Path::new("[GrpA] Titan Vanguard - 323 [1080p].mkv"), 850),
            (Path::new("[GrpA] Titan Vanguard - 324 [1080p].mkv"), 500),
            (Path::new("[GrpA] Titan Vanguard - OVA01 [1080p].mkv"), 950),
            (Path::new("Extras/Titan.Vanguard.PV1.mkv"), 700),
        ];
        let abs324 = EpisodeHint { season: Some(4), episode: Some(12), absolute: vec![324] };
        assert_eq!(pick_file(&anime_pack, None, Some(&abs324)), Some(2));

        let e_prefixed = [(Path::new("Titan.Vanguard.E323.mkv"), 900), (Path::new("Titan.Vanguard.E324.mkv"), 400)];
        assert_eq!(pick_file(&e_prefixed, None, Some(&abs324)), Some(1));

        // 4b. Season-1 absolute-numbered anime packs (`S01E26` for S02E01 abs=26).
        let s1_abs_pack =
            [(Path::new("Titan.Vanguard.S01E25.1080p.mkv"), 900), (Path::new("Titan.Vanguard.S01E26.1080p.mkv"), 400)];
        let s2e1_abs26 = EpisodeHint { season: Some(2), episode: Some(1), absolute: vec![26] };
        assert_eq!(pick_file(&s1_abs_pack, None, Some(&s2e1_abs26)), Some(1));

        // 5. Fallback skips larger sample/junk video when a clean video exists.
        let movie_pack = [(Path::new("Sample/feature.sample.mkv"), 900), (Path::new("feature.mkv"), 600)];
        assert_eq!(pick_file(&movie_pack, None, None), Some(1));

        // 6. Empty file list returns clean Err via resolve_file_idx instead of panicking.
        let req = Request::default();
        assert!(resolve_file_idx(&req, &[]).is_err());
    }

    #[test]
    fn mp4_faststart_sniffer_detects_moov_before_mdat() {
        let box_bytes = |size: u32, tag: &[u8; 4]| {
            let mut b = Vec::with_capacity(size as usize);
            b.extend_from_slice(&size.to_be_bytes());
            b.extend_from_slice(tag);
            b.resize(size as usize, 0);
            b
        };

        // ftyp (16) + moov (24) + mdat (32) -> faststart!
        let mut fast = Vec::new();
        fast.extend_from_slice(&box_bytes(16, b"ftyp"));
        fast.extend_from_slice(&box_bytes(24, b"moov"));
        fast.extend_from_slice(&box_bytes(32, b"mdat"));
        assert!(is_mp4_faststart(&fast));

        // ftyp (16) + skip (8) + mdat (32) + moov (24) -> NOT faststart!
        let mut slow = Vec::new();
        slow.extend_from_slice(&box_bytes(16, b"ftyp"));
        slow.extend_from_slice(&box_bytes(8, b"skip"));
        slow.extend_from_slice(&box_bytes(32, b"mdat"));
        slow.extend_from_slice(&box_bytes(24, b"moov"));
        assert!(!is_mp4_faststart(&slow));

        // 64-bit extended size (size == 1) on ftyp followed by moov.
        let mut ext64 = Vec::new();
        ext64.extend_from_slice(&1u32.to_be_bytes());
        ext64.extend_from_slice(b"ftyp");
        ext64.extend_from_slice(&24u64.to_be_bytes());
        ext64.resize(24, 0);
        ext64.extend_from_slice(&box_bytes(16, b"moov"));
        assert!(is_mp4_faststart(&ext64));

        // Non-MP4 (MKV EBML header) -> false.
        assert!(!is_mp4_faststart(&[0x1A, 0x45, 0xDF, 0xA3, 0x01, 0x00, 0x00, 0x00]));
    }

    #[test]
    fn hex_roundtrip_matches_id20() {
        let h = "0123456789abcdef0123456789abcdef01234567";
        let id = parse_id20(h).unwrap();
        assert_eq!(hex(&id), h);
        assert!(parse_id20("short").is_none());
    }

    #[test]
    fn container_tail_window_sizes_by_ext() {
        assert_eq!(container_tail_window(Some("mp4"), 100 * 1024 * 1024), Some(4 * 1024 * 1024));
        assert_eq!(container_tail_window(Some("mkv"), 100 * 1024 * 1024), Some(512 * 1024));
        assert_eq!(container_tail_window(Some("mp4"), 10 * 1024 * 1024), Some(1024 * 1024));
        assert_eq!(container_tail_window(Some("mp4"), 2 * 1024 * 1024), None);
        assert_eq!(container_tail_window(Some("txt"), 100 * 1024 * 1024), None);
    }

    #[test]
    fn file_names_stay_in_the_cache_folder() {
        for (p, want) in [
            ("Show/Season 1/episode.mkv", true),
            ("film.mkv", true),
            ("", false),
            ("a/../../b.mkv", false),
            ("/etc/x", false),
        ] {
            assert_eq!(stays_inside(Path::new(p)), want, "{p}");
        }
        #[cfg(windows)]
        for p in ["C:evil.exe", "D:", "Show/nul.mkv", "COM1 .txt"] {
            assert!(!stays_inside(Path::new(p)), "{p}");
        }
        for (name, want) in [
            ("nul.mkv", true),
            ("COM1 .txt", true),
            ("conout$", true),
            ("console.mkv", false),
            ("COM.mkv", false),
            ("film.mkv", false),
        ] {
            assert_eq!(windows_device(name), want, "{name}");
        }
    }

    #[test]
    fn options_and_limits_default_to_upload_disabled() {
        assert!(Options::default().disable_upload);
        let d = Limits::default();
        assert!(d.disable_upload);
        assert!(!d.keep_sharing);
    }
}
