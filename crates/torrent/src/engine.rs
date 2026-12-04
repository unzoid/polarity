//! The engine: one BitTorrent session for the app, playing one stream at a
//! time. The chosen file is fetched in the order it's read (the player's
//! position first) and handed to the player through [`crate::serve`].
//!
//! Everything is kept in one cache folder, emptied when the engine starts.
//! When playback ends the torrent is removed with its files, unless the user
//! chose to keep sharing it; kept ones are removed oldest first whenever a new
//! stream needs the room under the cache limit.

use std::collections::{HashSet, VecDeque};
use std::ffi::OsStr;
use std::io::SeekFrom;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use librqbit::api::TorrentIdOrHash;
use librqbit::dht::{DhtPersistenceConfig, Id20};
use librqbit::storage::StorageFactoryExt;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ConnectionOptions, DhtSessionConfig, ListOnlyResponse,
    ListenerOptions, ManagedTorrent, PeerConnectionOptions, Session, SessionOptions,
};
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::magnet;
use crate::serve::{Files, OpenFuture, Opened as Served, Server};
use crate::storage::StreamStorageFactory;

/// How long to wait for peers to send the torrent's file list.
const METADATA_TIMEOUT: Duration = Duration::from_secs(60);
/// An open overtaken by a close or another open.
const CLOSED: &str = "Playback closed before the torrent was ready.";
/// A torrent whose file names would leave the cache folder.
const UNSAFE_NAMES: &str = "This torrent's file names can't be saved safely. Choose another source.";
/// File types a player can open, for picking a file when the add-on names none.
const VIDEO_EXTS: &[&str] = &["mkv", "mp4", "m4v", "webm", "avi", "mov", "ts", "m2ts", "wmv", "mpg", "mpeg"];
/// Maximum in-memory metadata entries cached across episode switches / retries.
const META_CACHE_CAP: usize = 16;
/// Upper bound on how long the background container-footer warm-up may hold a stream.
const EDGE_WARMUP_TIMEOUT: Duration = Duration::from_secs(15);

/// Per-peer chunk request pipeline depth (16 KiB/chunk). Keeping this tight (24 desktop = 384 KiB,
/// 16 Android = 256 KiB vs librqbit's 128 = 2 MiB) cuts seek queue-drain latency 4x–8x while still
/// saturating high-bitrate streams across peers.
const MAX_REQUEST_WINDOW: usize = if cfg!(target_os = "android") { 16 } else { 24 };
const PEER_LIMIT: usize = if cfg!(target_os = "android") { 48 } else { 96 };
/// BlockingSpawner semaphore permits: well above `serve::MAX_CONNECTIONS` (16) so active HTTP
/// `FileStream`s can never starve or deadlock peer disk writes.
const BLOCKING_PERMITS: usize = if cfg!(target_os = "android") { 20 } else { 32 };
const PEER_CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const PEER_RW_TIMEOUT: Duration = Duration::from_secs(10);
const LIST_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const LIST_RW_TIMEOUT: Duration = Duration::from_secs(5);

/// The user's limits (Settings → Sources), sent with every stream.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Limits {
    /// Most bytes the cache may hold; 0 = no limit.
    pub cache_bytes: u64,
    /// Download speed cap in bytes per second; `None` = none.
    pub download_bps: Option<NonZeroU32>,
    /// Upload speed cap in bytes per second; `None` = no rate cap (unless `disable_upload` is true).
    /// Stays in force while a torrent is kept for sharing after its playback.
    pub upload_bps: Option<NonZeroU32>,
    /// Disable uploading pieces to peers (0 Mbit/s upload limit).
    pub disable_upload: bool,
    /// Keep sharing a torrent after its playback ends (until the app quits
    /// or the room is needed). Off: it stops and its files are deleted.
    pub keep_sharing: bool,
}

/// A torrent stream as an add-on describes it.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub info_hash: String,
    pub file_idx: Option<usize>,
    /// The stream's `sources` (`tracker:<url>`, `dht:<hash>`).
    pub sources: Vec<String>,
}

/// A step of opening a stream, for the player's loading screen. Says nothing
/// about what the torrent is (no names, no hash).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind")]
pub enum Step {
    /// Asking the DHT (and this many trackers) for peers.
    Searching { trackers: usize, dht: bool },
    /// The file list arrived: file `chosen` (1-based) of `files`.
    Metadata { files: usize, chosen: usize, ext: Option<String>, size: u64, ms: u64 },
    /// Periodic stats while loading/downloading.
    Peers { connected: u32, connecting: u32, down_bps: u64, have: u64, size: u64 },
}

pub type OnStep = Arc<dyn Fn(Step) + Send + Sync>;

/// A stream ready to play.
#[derive(Debug, Clone, Serialize)]
pub struct Opened {
    pub url: String,
    pub size: u64,
}

/// Knobs tests turn; the app uses [`Options::default`].
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct Options {
    pub dht: bool,
    /// Accept incoming connections here. The app doesn't listen (no firewall
    /// prompt); it connects out to the peers it finds.
    pub listen: Option<SocketAddr>,
    pub initial_peers: Vec<SocketAddr>,
    pub metadata_timeout: Duration,
    /// Refuse uploading pieces to peers (used when the user sets upload limit to 0 Mbit/s).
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
            disable_upload: false,
            dht_state: None,
        }
    }
}

struct Active {
    torrent: Arc<ManagedTorrent>,
    file: usize,
    size: u64,
    ext: Option<String>,
    /// Ends this stream's stats and edge-warmup tasks.
    done: Arc<AtomicBool>,
    done_notify: Arc<Notify>,
}

impl Active {
    fn signal_done(&self) {
        self.done.store(true, Ordering::SeqCst);
        self.done_notify.notify_waiters();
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
    /// What the player has open, by link id.
    playing: Option<(u64, Active)>,
    /// Kept for sharing after playback, oldest first.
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
}

/// Single-slot registry for the currently playing stream (Polarity plays one at a time).
#[derive(Default)]
struct Registry(Mutex<Option<Registered>>);

impl Registry {
    fn set(&self, id: u64, torrent: Arc<ManagedTorrent>, file: usize, size: u64) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Registered { id, torrent, file, size });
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
        let found = {
            let slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            slot.as_ref().filter(|r| r.id == id).map(|r| (r.torrent.clone(), r.file))
        };
        Box::pin(async move {
            let (torrent, file) = found?;
            let stream = torrent.stream(file).await.map_err(|e| tracing::warn!("stream failed to open: {e:#}")).ok()?;
            Some(Served { len: stream.len(), body: Box::new(stream) })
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
    /// Bumped by every open and close: an open still waiting for peers when
    /// the player closes (or another open starts) sees it and cancels immediately.
    generation: AtomicU64,
    cancel_notify: Notify,
    trash_seq: AtomicU64,
    dir: PathBuf,
    options: Options,
}

impl Engine {
    /// Start the engine with its cache in `dir` (emptied first: nothing is
    /// kept from an earlier run).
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
                    Some(DhtPersistenceConfig { config_filename: Some(path), dump_interval: Some(Duration::from_secs(60)) });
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
            generation: AtomicU64::new(0),
            cancel_notify: Notify::new(),
            trash_seq: AtomicU64::new(0),
            dir,
            options,
        })
    }

    /// Whether `url` is a link this engine handed out.
    pub fn owns(&self, url: &str) -> bool {
        self.server.owns(url)
    }

    /// Whether this engine session was started with uploading disabled (0 Mbit/s).
    pub fn upload_disabled(&self) -> bool {
        self.options.disable_upload
    }

    #[doc(hidden)]
    pub fn listen_addr(&self) -> Option<SocketAddr> {
        self.session.listen_addr()
    }

    /// Open `request` for playback, replacing whatever was playing. Reports
    /// its steps to `on_step` (and periodically while downloading, until closed).
    pub async fn open(&self, request: &Request, limits: Limits, on_step: OnStep) -> Result<Opened, String> {
        let hash = magnet::info_hash(&request.info_hash).ok_or("This source's torrent id isn't valid.")?;
        let id20 = parse_id20(&hash).ok_or("This source's torrent id isn't valid.")?;
        self.close(limits).await;
        let generation = self.bump_generation();
        let stale = || self.generation.load(Ordering::SeqCst) != generation;
        self.session.ratelimits.set_download_bps(limits.download_bps);
        self.session.ratelimits.set_upload_bps(limits.upload_bps);

        let trackers = magnet::trackers(&request.sources);
        let started = Instant::now();
        on_step(Step::Searching { trackers: trackers.len(), dht: self.options.dht });

        let (torrent, file, size, ext, files_count) = match self.take_kept(id20) {
            Some(kept) => {
                let (files_count, chosen, chosen_size, chosen_ext) = {
                    let meta = kept.torrent.metadata.load();
                    if let Some(m) = meta.as_ref() {
                        let count = m.file_infos.len();
                        let chosen = match request.file_idx {
                            Some(i) if i < count => i,
                            Some(i) => {
                                self.restore_kept(kept);
                                return Err(format!("The add-on asked for file {} but this torrent has {}.", i + 1, count));
                            }
                            None => pick_file(m.file_infos.iter().map(|fi| (fi.relative_filename.as_path(), fi.len))),
                        };
                        let fi = &m.file_infos[chosen];
                        (count, chosen, fi.len, extension(&fi.relative_filename))
                    } else {
                        (1, kept.file, kept.size, kept.ext.clone())
                    }
                };
                on_step(Step::Metadata {
                    files: files_count,
                    chosen: chosen + 1,
                    ext: chosen_ext.clone(),
                    size: chosen_size,
                    ms: 0,
                });
                if chosen != kept.file {
                    if limits.cache_bytes > 0 && chosen_size > limits.cache_bytes {
                        self.restore_kept(kept);
                        return Err(format!(
                            "This file ({}) is larger than the torrent cache limit ({}) in Settings → Sources.",
                            gb(chosen_size),
                            gb(limits.cache_bytes)
                        ));
                    }
                    self.make_room(chosen_size, limits.cache_bytes).await;
                    let selected = HashSet::from([chosen]);
                    if let Err(e) = self.session.update_only_files(&kept.torrent, &selected).await {
                        tracing::warn!("couldn't switch selected file on kept torrent: {e:#}");
                    }
                }
                (kept.torrent, chosen, chosen_size, chosen_ext, files_count)
            }
            None => {
                let (torrent_bytes, files, seen_peers, metadata_ms) = match self.lookup_meta_cache(id20) {
                    Some(cached) => (cached.torrent_bytes, cached.files, cached.seen_peers, 0),
                    None => {
                        // The file list first, so only the chosen file is ever fetched.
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
                        (listed.torrent_bytes, files, listed.seen_peers, ms)
                    }
                };

                let files_count = files.len();
                let file = match request.file_idx {
                    Some(i) if i < files_count => i,
                    Some(i) => {
                        return Err(format!(
                            "The add-on asked for file {} but this torrent has {}.",
                            i + 1,
                            files_count
                        ));
                    }
                    None => pick_file(files.iter().map(|(p, len)| (p.as_path(), *len))),
                };
                let (size, ext) = (files[file].1, extension(&files[file].0));
                on_step(Step::Metadata {
                    files: files_count,
                    chosen: file + 1,
                    ext: ext.clone(),
                    size,
                    ms: metadata_ms,
                });
                if limits.cache_bytes > 0 && size > limits.cache_bytes {
                    return Err(format!(
                        "This file ({}) is larger than the torrent cache limit ({}) in Settings → Sources.",
                        gb(size),
                        gb(limits.cache_bytes)
                    ));
                }
                self.make_room(size, limits.cache_bytes).await;
                let torrent = self.add(&hash, torrent_bytes, file, seen_peers, &trackers).await?;
                (torrent, file, size, ext, files_count)
            }
        };

        if stale() {
            self.remove(torrent, false).await;
            return Err(CLOSED.into());
        }
        let done = Arc::new(AtomicBool::new(false));
        let done_notify = Arc::new(Notify::new());
        let id = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.next += 1;
            let id = state.next;
            state.playing = Some((
                id,
                Active {
                    torrent: torrent.clone(),
                    file,
                    size,
                    ext: ext.clone(),
                    done: done.clone(),
                    done_notify: done_notify.clone(),
                },
            ));
            id
        };
        self.files.set(id, torrent.clone(), file, size);

        // Pre-fetch container footer (`moov` atom / MKV `Cues`) in parallel with byte-0 header reads.
        if let Some(tail_bytes) = container_tail_window(ext.as_deref(), size) {
            tokio::spawn(warm_container_tail(
                torrent.clone(),
                file,
                size,
                tail_bytes,
                done.clone(),
                done_notify.clone(),
            ));
        }

        tokio::spawn(report(torrent, file, size, files_count > 1, done, done_notify, on_step));
        Ok(Opened { url: self.server.url(id, ext.as_deref()), size })
    }

    /// End playback: the torrent stops and its files go, unless
    /// `limits.keep_sharing`. Nothing happens when nothing plays.
    pub async fn close(&self, limits: Limits) {
        self.bump_generation();
        let Some((id, active)) = self.state.lock().unwrap_or_else(PoisonError::into_inner).playing.take() else {
            return;
        };
        active.signal_done();
        self.files.clear_if(id);
        if limits.keep_sharing {
            self.state.lock().unwrap_or_else(PoisonError::into_inner).kept.push_back(active);
        } else {
            self.remove(active.torrent, false).await;
        }
    }

    /// Stop everything and empty the cache (app exit).
    pub async fn shutdown(&self) {
        self.bump_generation();
        let (playing, kept, pending) = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.meta_cache.clear();
            (
                state.playing.take(),
                std::mem::take(&mut state.kept),
                std::mem::take(&mut state.pending_deletes),
            )
        };
        if let Some((id, _)) = &playing {
            self.files.clear_if(*id);
        }
        for active in playing.map(|(_, a)| a).into_iter().chain(kept) {
            active.signal_done();
            self.remove(active.torrent, true).await;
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

    /// Start fetching `file` of the listed torrent, from the peers that sent the list (and any others found).
    async fn add(
        &self,
        hash: &str,
        torrent: Bytes,
        file: usize,
        peers: Vec<SocketAddr>,
        trackers: &[String],
    ) -> Result<Arc<ManagedTorrent>, String> {
        let peers: Vec<SocketAddr> = self.options.initial_peers.iter().copied().chain(peers).collect();
        let options = AddTorrentOptions {
            only_files: Some(vec![file]),
            overwrite: true,
            sub_folder: Some(hash.to_owned()),
            initial_peers: (!peers.is_empty()).then_some(peers),
            trackers: (!trackers.is_empty()).then(|| trackers.to_vec()),
            ..Default::default()
        };
        let added = self
            .session
            .add_torrent(AddTorrent::from_bytes(torrent), Some(options))
            .await
            .map_err(|e| format!("The torrent couldn't be opened: {e:#}"))?;
        match added {
            AddTorrentResponse::Added(_, t) => Ok(t),
            AddTorrentResponse::AlreadyManaged(_, t) => {
                let _ = self.session.update_only_files(&t, &HashSet::from([file])).await;
                Ok(t)
            }
            AddTorrentResponse::ListOnly(_) => Err("The torrent couldn't be opened.".into()),
        }
    }

    /// A torrent kept for sharing, matched by `Id20` (reused even when switching episodes in a pack).
    fn take_kept(&self, id20: Id20) -> Option<Active> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let at = state.kept.iter().position(|a| a.torrent.info_hash() == id20)?;
        state.kept.remove(at)
    }

    fn restore_kept(&self, active: Active) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).kept.push_back(active);
    }

    fn lookup_meta_cache(&self, id20: Id20) -> Option<CachedMeta> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.meta_cache.iter().find(|c| c.info_hash == id20).map(|c| CachedMeta {
            info_hash: c.info_hash,
            torrent_bytes: c.torrent_bytes.clone(),
            files: c.files.clone(),
            seen_peers: c.seen_peers.clone(),
        })
    }

    fn store_meta_cache(&self, entry: CachedMeta) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.meta_cache.retain(|c| c.info_hash != entry.info_hash);
        if state.meta_cache.len() >= META_CACHE_CAP {
            state.meta_cache.pop_front();
        }
        state.meta_cache.push_back(entry);
    }

    /// Drop kept torrents, oldest first, until `incoming` more bytes fit under `cap`.
    async fn make_room(&self, incoming: u64, cap: u64) {
        if cap == 0 {
            return;
        }
        loop {
            let oldest = {
                let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                let used: u64 = state.kept.iter().map(|a| a.size).sum();
                if used + incoming <= cap {
                    return;
                }
                state.kept.pop_front()
            };
            match oldest {
                Some(active) => self.remove(active.torrent, true).await,
                None => return,
            }
        }
    }

    /// Detach `torrent` from the session and delete its cache folder off the async worker.
    ///
    /// Drops `torrent` after `session.delete()` so Windows file handles release before renaming
    /// `dir/<hash>` to a unique `.rm-*` sibling. If rename fails (e.g. transient AV lock), deletes
    /// synchronously on `spawn_blocking` rather than asynchronously on the live `dir/<hash>` path.
    async fn remove(&self, torrent: Arc<ManagedTorrent>, wait_disk: bool) {
        let id = torrent.id();
        let hash = hex(&torrent.info_hash());
        // Detach without librqbit's synchronous per-file remove loop on the async worker.
        if let Err(e) = self.session.delete(TorrentIdOrHash::Id(id), false).await {
            tracing::warn!("couldn't remove a torrent: {e:#}");
        }
        drop(torrent);
        let target = self.dir.join(&hash);
        let seq = self.trash_seq.fetch_add(1, Ordering::Relaxed);
        let trash = self.dir.join(format!(".rm-{hash}-{seq}"));
        let (to_delete, must_wait) = match std::fs::rename(&target, &trash) {
            Ok(()) => (trash, wait_disk),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            // Never detach an async delete on the live `dir/<hash>` path (could race a re-open).
            Err(_) => (target, true),
        };
        let handle = tokio::task::spawn_blocking(move || {
            let _ = std::fs::remove_dir_all(to_delete);
        });
        if must_wait {
            let _ = handle.await;
        } else {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.pending_deletes.retain(|h| !h.is_finished());
            state.pending_deletes.push(handle);
        }
    }
}

/// Tail window to pre-fetch in parallel with byte-0 playback so container footers (`moov` atoms
/// in MP4/MOV or `Cues` in MKV/WebM) are already verified in RAM before the demuxer jumps to EOF.
fn container_tail_window(ext: Option<&str>, size: u64) -> Option<u64> {
    if size <= 4 * 1024 * 1024 {
        return None;
    }
    let want = match ext? {
        "mp4" | "m4v" | "mov" => 4 * 1024 * 1024,
        "mkv" | "webm" => 2 * 1024 * 1024,
        _ => return None,
    };
    Some(want.min(size / 10))
}

async fn warm_container_tail(
    torrent: Arc<ManagedTorrent>,
    file: usize,
    size: u64,
    tail_bytes: u64,
    done: Arc<AtomicBool>,
    done_notify: Arc<Notify>,
) {
    let start = size.saturating_sub(tail_bytes);
    let fut = async {
        let Ok(mut stream) = torrent.stream(file).await else { return };
        if stream.seek(SeekFrom::Start(start)).await.is_err() {
            return;
        }
        let mut scratch = vec![0u8; 64 * 1024];
        let mut remaining = size.saturating_sub(start);
        while remaining > 0 {
            if done.load(Ordering::Relaxed) {
                return;
            }
            let want = remaining.min(scratch.len() as u64) as usize;
            match stream.read(&mut scratch[..want]).await {
                Ok(0) | Err(_) => return,
                Ok(n) => remaining -= n as u64,
            }
        }
    };
    let cancelled = wait_done(&done, &done_notify);
    tokio::select! {
        biased;
        _ = cancelled => (),
        _ = tokio::time::timeout(EDGE_WARMUP_TIMEOUT, fut) => (),
    }
}

async fn wait_done(done: &AtomicBool, notify: &Notify) {
    loop {
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if done.load(Ordering::SeqCst) {
            return;
        }
        notified.await;
    }
}

/// Periodic peer & progress updates until `done` or the file finishes downloading.
/// Uses atomic snapshots from `TorrentStateLive` on single-file torrents, and refreshes
/// per-file progress on multi-file torrents only when total downloaded bytes change.
async fn report(
    torrent: Arc<ManagedTorrent>,
    file: usize,
    size: u64,
    multi_file: bool,
    done: Arc<AtomicBool>,
    done_notify: Arc<Notify>,
    on_step: OnStep,
) {
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    let mut last: Option<(u32, u32, u64, u64)> = None;
    let mut last_total_downloaded: Option<u64> = None;
    let mut cached_file_have: u64 = 0;
    let mut ticks = 0u32;
    loop {
        tokio::select! {
            biased;
            _ = wait_done(&done, &done_notify) => return,
            _ = tick.tick() => {}
        }
        if done.load(Ordering::SeqCst) {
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
            // Switch from fast 500 ms startup feedback to 1 s steady-state cadence.
            tick = tokio::time::interval(Duration::from_secs(1));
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

/// The file to play when the add-on names none: the largest video, else the largest file.
fn pick_file<'a>(files: impl Iterator<Item = (&'a Path, u64)>) -> usize {
    let files: Vec<_> = files.collect();
    let largest = |video: bool| {
        files
            .iter()
            .enumerate()
            .filter(|(_, (p, _))| !video || extension(p).is_some_and(|e| VIDEO_EXTS.contains(&e.as_str())))
            .max_by_key(|(_, (_, len))| *len)
            .map(|(i, _)| i)
    };
    largest(true).or_else(|| largest(false)).unwrap_or(0)
}

/// Whether a file of the torrent, at `path` under its folder, is written inside that folder: plain names only
/// (no drive such as `C:name` on Windows, no root, no `..`), and on Windows none it reads as a device.
fn stays_inside(path: &Path) -> bool {
    use std::path::Component;
    path.components().count() > 0
        && path.components().all(|c| match c {
            Component::Normal(name) => !(cfg!(windows) && windows_device(&name.to_string_lossy())),
            _ => false,
        })
}

/// Names Windows opens as a device whatever follows the first dot ("nul.mkv", "COM1 .txt").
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

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

fn empty_dir(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::fs::create_dir_all(dir)
}

async fn empty_dir_async(dir: PathBuf) -> std::io::Result<()> {
    tokio::task::spawn_blocking(move || empty_dir(&dir))
        .await
        .map_err(|e| std::io::Error::other(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_reach_the_app_in_camel_case() {
        let step = Step::Peers { connected: 0, connecting: 2, down_bps: 0, have: 0, size: 619_000_000 };
        let json = serde_json::to_value(step).unwrap();
        assert_eq!(json["kind"], "peers");
        assert_eq!(json["downBps"], 0);
        assert!(json.get("down_bps").is_none());
    }

    #[test]
    fn picks_the_largest_video() {
        let files = [("a/sample.mkv", 10), ("a/extras.txt", 900), ("a/main.mp4", 500), ("a/other.MKV", 400)];
        assert_eq!(pick_file(files.iter().map(|(p, l)| (Path::new(*p), *l))), 2);
        let none = [("notes.txt", 5), ("big.bin", 50)];
        assert_eq!(pick_file(none.iter().map(|(p, l)| (Path::new(*p), *l))), 1);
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
        assert_eq!(container_tail_window(Some("mkv"), 100 * 1024 * 1024), Some(2 * 1024 * 1024));
        assert_eq!(container_tail_window(Some("mp4"), 10 * 1024 * 1024), Some(1024 * 1024));
        assert_eq!(container_tail_window(Some("mp4"), 2 * 1024 * 1024), None);
        assert_eq!(container_tail_window(Some("txt"), 100 * 1024 * 1024), None);
    }

    #[test]
    fn file_names_stay_in_the_cache_folder() {
        assert!(stays_inside(Path::new("Show/Season 1/episode.mkv")));
        assert!(stays_inside(Path::new("film.mkv")));
        assert!(!stays_inside(Path::new("")));
        assert!(!stays_inside(Path::new("a/../../b.mkv")));
        assert!(!stays_inside(Path::new("/etc/x")));
        #[cfg(windows)]
        {
            assert!(!stays_inside(Path::new("C:evil.exe")));
            assert!(!stays_inside(Path::new("D:")));
            assert!(!stays_inside(Path::new("Show/nul.mkv")));
            assert!(!stays_inside(Path::new("COM1 .txt")));
        }
        assert!(windows_device("nul.mkv") && windows_device("COM1 .txt") && windows_device("conout$"));
        assert!(!windows_device("console.mkv") && !windows_device("COM.mkv") && !windows_device("film.mkv"));
    }
}
