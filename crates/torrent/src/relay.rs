//! Unified token-gated HTTP/1.1 media relay (`MediaRelay`) for local files, offline downloads,
//! seekable streams (torrents / remuxed fMP4), HLS playlists, and header-authenticated remote
//! HTTP streams, with opt-in scoped LAN-Cast token grants.
//!
//! Security model:
//! - Loopback-only (`127.0.0.1:0`) by default with a random 128-bit hex path token.
//! - Sensitive upstream headers (`Authorization`, `Cookie`, `Referer`, etc.) are kept strictly
//!   server-side and never embedded in loopback or LAN URLs.
//! - LAN access is disabled until [`MediaRelay::lan_grant`] is explicitly called. Each LAN grant
//!   issues a fresh 128-bit single-media path token (`/lan/<token>/...`) with a finite TTL and
//!   explicit revocation; the LAN listener rejects loopback tokens and ungranted media IDs.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::future::Future;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use tokio::fs::File;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

use crate::hls::{HlsDescriptor, HLS_CONTENT_TYPE};
use crate::serve::{Body, CancelSignal, Files};

const MAX_HEAD: usize = 16 * 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
const KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(15);
const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const UPSTREAM_HEAD_TIMEOUT: Duration = Duration::from_secs(15);
const UPSTREAM_READ_TIMEOUT: Duration = Duration::from_secs(15);
const UPSTREAM_RETRY_BACKOFFS: [Duration; 2] = [Duration::from_millis(200), Duration::from_millis(600)];
const UPSTREAM_RESUME_BACKOFFS: [Duration; 3] =
    [Duration::from_millis(150), Duration::from_millis(400), Duration::from_millis(900)];
const UPSTREAM_RESUME_TOTAL_MAX: usize = 8;
const MAX_CONNECTIONS: usize = 32;
const COPY_BUF_SIZE: usize = 256 * 1024;
const MAX_POOLED_BUFS: usize = 4;
const MAX_REDIRECTS: usize = 5;

/// Media source served by [`MediaRelay`].
#[derive(Clone)]
pub enum RelaySource {
    /// Local file or offline download on disk, served with full HTTP/1.1 `Range` support.
    File { path: PathBuf, content_type: Option<String> },
    /// Remote HTTP/HTTPS stream whose sensitive request headers remain strictly server-side.
    Remote { url: String, headers: Vec<(String, String)>, content_type: Option<String> },
    /// In-memory payload (e.g. generated HLS `master.m3u8` / `media.m3u8` playlists).
    Memory { data: Bytes, content_type: String },
    /// Any custom seekable stream provider (e.g. torrent stream or remuxed fMP4).
    Seekable { files: Arc<dyn Files>, file_id: u64, content_type: String },
}

impl std::fmt::Debug for RelaySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RelaySource::File { path, content_type } => {
                f.debug_struct("File").field("path", path).field("content_type", content_type).finish()
            }
            RelaySource::Remote { url, headers, content_type } => f
                .debug_struct("Remote")
                .field("url", url)
                .field("header_count", &headers.len())
                .field("content_type", content_type)
                .finish(),
            RelaySource::Memory { data, content_type } => {
                f.debug_struct("Memory").field("len", &data.len()).field("content_type", content_type).finish()
            }
            RelaySource::Seekable { file_id, content_type, .. } => {
                f.debug_struct("Seekable").field("file_id", file_id).field("content_type", content_type).finish()
            }
        }
    }
}

/// Outbound request passed to a pluggable [`UpstreamClient`] (e.g. for HTTPS streams).
#[derive(Debug, Clone)]
pub struct UpstreamRequest {
    pub url: String,
    pub head: bool,
    pub range: Option<String>,
    pub headers: Vec<(String, String)>,
}

/// Streamed response returned by a pluggable [`UpstreamClient`].
pub struct UpstreamResponse {
    pub status: u16,
    pub reason: String,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub content_range: Option<String>,
    pub accept_ranges: Option<String>,
    pub body: Box<dyn AsyncRead + Send + Unpin>,
}

/// Optional pluggable HTTP/HTTPS upstream client (e.g. backed by `reqwest` in `polar-app`).
/// Plain `http://` URLs are handled natively over `tokio::net::TcpStream` even without one.
pub trait UpstreamClient: Send + Sync + 'static {
    fn send(&self, req: UpstreamRequest) -> Pin<Box<dyn Future<Output = io::Result<UpstreamResponse>> + Send>>;
}

/// Scoped, time-limited LAN access token for a single registered media source.
#[derive(Debug, Clone)]
pub struct LanGrant {
    pub token: String,
    pub media_id: u64,
    pub port: u16,
    pub path: String,
    pub expires_at: Instant,
}

impl LanGrant {
    /// Builds the `http://<host>:<port><path>` URL to hand to a LAN Cast receiver.
    pub fn url(&self, host: IpAddr) -> String {
        match host {
            IpAddr::V4(v4) => format!("http://{v4}:{}{}", self.port, self.path),
            IpAddr::V6(v6) => format!("http://[{v6}]:{}{}", self.port, self.path),
        }
    }

    /// Loopback URL pointing at the LAN listener (useful for local verification and tests).
    pub fn loopback_url(&self) -> String {
        self.url(IpAddr::V4(Ipv4Addr::LOCALHOST))
    }

    /// Returns `true` once the grant's TTL has elapsed.
    pub fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }
}

struct RegisteredEntry {
    source: RelaySource,
    filename: String,
    /// Relative sibling filenames routed under this entry's ID/LAN token (e.g. HLS `media.m3u8`).
    siblings: HashMap<String, u64>,
    cancel: CancelSignal,
}

struct StoredGrant {
    media_id: u64,
    expires_at: Instant,
    cancel: CancelSignal,
}

/// Composite cancellation handle raced across active transfers (relay shutdown, entry unregister,
/// sibling unregister, LAN grant revoke/expiry, and seekable stream cancellation).
#[derive(Clone, Default)]
struct TransferCancel {
    signals: [Option<CancelSignal>; 5],
    deadline: Option<Instant>,
}

impl TransferCancel {
    fn new() -> Self {
        Self::default()
    }

    fn with_signal(mut self, signal: CancelSignal) -> Self {
        for slot in &mut self.signals {
            if slot.is_none() {
                *slot = Some(signal);
                return self;
            }
        }
        self
    }

    fn with_deadline(mut self, deadline: Instant) -> Self {
        self.deadline = Some(match self.deadline {
            Some(cur) => cur.min(deadline),
            None => deadline,
        });
        self
    }

    fn is_cancelled(&self) -> bool {
        self.signals.iter().flatten().any(CancelSignal::is_cancelled)
            || self.deadline.is_some_and(|d| Instant::now() >= d)
    }

    async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        let deadline_fut = async {
            match self.deadline {
                Some(d) => tokio::time::sleep_until(tokio::time::Instant::from_std(d)).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            _ = deadline_fut => {}
            _ = wait_signal_slot(self.signals[0].as_ref()) => {}
            _ = wait_signal_slot(self.signals[1].as_ref()) => {}
            _ = wait_signal_slot(self.signals[2].as_ref()) => {}
            _ = wait_signal_slot(self.signals[3].as_ref()) => {}
            _ = wait_signal_slot(self.signals[4].as_ref()) => {}
        }
    }
}

async fn wait_signal_slot(slot: Option<&CancelSignal>) {
    match slot {
        Some(s) => s.cancelled().await,
        None => std::future::pending().await,
    }
}

#[derive(Default)]
struct BufPool(Mutex<Vec<Vec<u8>>>);

impl BufPool {
    fn take(self: &Arc<Self>) -> PooledBuf {
        let buf =
            self.0.lock().unwrap_or_else(PoisonError::into_inner).pop().unwrap_or_else(|| vec![0u8; COPY_BUF_SIZE]);
        PooledBuf { buf, pool: self.clone() }
    }
}

struct PooledBuf {
    buf: Vec<u8>,
    pool: Arc<BufPool>,
}

impl Drop for PooledBuf {
    fn drop(&mut self) {
        let buf = std::mem::take(&mut self.buf);
        if buf.len() == COPY_BUF_SIZE {
            let mut pool = self.pool.0.lock().unwrap_or_else(PoisonError::into_inner);
            if pool.len() < MAX_POOLED_BUFS {
                pool.push(buf);
            }
        }
    }
}

struct LanListener {
    addr: SocketAddr,
    task: JoinHandle<()>,
}

struct RelayInner {
    loopback_prefix: Arc<str>,
    entries: Mutex<HashMap<u64, RegisteredEntry>>,
    lan_grants: Mutex<HashMap<String, StoredGrant>>,
    lan_listener: tokio::sync::Mutex<Option<LanListener>>,
    lan_addr_cache: Mutex<Option<SocketAddr>>,
    lan_bind_ip: IpAddr,
    shutdown: AtomicBool,
    cancel: CancelSignal,
    next_id: AtomicU64,
    pool: Arc<BufPool>,
    upstream: Option<Arc<dyn UpstreamClient>>,
}

impl RelayInner {
    fn get_entry(&self, id: u64, filename: &str) -> Option<(RelaySource, CancelSignal, Option<CancelSignal>)> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = entries.get(&id)?;
        if let Some(&sibling_id) = entry.siblings.get(filename) {
            return entries.get(&sibling_id).map(|e| (e.source.clone(), entry.cancel.clone(), Some(e.cancel.clone())));
        }
        Some((entry.source.clone(), entry.cancel.clone(), None))
    }

    fn resolve_lan_token(&self, presented: &str) -> Option<(u64, CancelSignal, Instant)> {
        let now = Instant::now();
        let mut grants = self.lan_grants.lock().unwrap_or_else(PoisonError::into_inner);
        let mut matched_key: Option<String> = None;
        let mut matched_media: Option<(u64, CancelSignal, Instant)> = None;
        let mut expired = false;

        // Constant-time scan over active grants to avoid timing side channels.
        for (k, v) in grants.iter() {
            if eq_const_time(k.as_bytes(), presented.as_bytes()) {
                matched_key = Some(k.clone());
                if now < v.expires_at {
                    matched_media = Some((v.media_id, v.cancel.clone(), v.expires_at));
                } else {
                    expired = true;
                }
            }
        }
        if expired {
            if let Some(k) = matched_key {
                if let Some(old) = grants.remove(&k) {
                    old.cancel.cancel();
                }
            }
            return None;
        }
        matched_media
    }
}

/// Unified token-gated HTTP/1.1 media relay (`127.0.0.1` by default, opt-in scoped LAN grants).
pub struct MediaRelay {
    loopback_addr: SocketAddr,
    loopback_base_url: String,
    inner: Arc<RelayInner>,
    loopback_task: Mutex<Option<JoinHandle<()>>>,
}

impl MediaRelay {
    /// Starts a loopback-only (`127.0.0.1:0`) media relay.
    ///
    /// No LAN port is opened until [`MediaRelay::lan_grant`] is explicitly called.
    pub async fn start() -> io::Result<Self> {
        Self::start_internal(None, IpAddr::V4(Ipv4Addr::UNSPECIFIED)).await
    }

    /// Starts a loopback-only media relay with a pluggable [`UpstreamClient`] for HTTPS/HTTP2 streams.
    pub async fn start_with_upstream(upstream: Arc<dyn UpstreamClient>) -> io::Result<Self> {
        Self::start_internal(Some(upstream), IpAddr::V4(Ipv4Addr::UNSPECIFIED)).await
    }

    #[cfg(test)]
    async fn start_with_lan_bind(upstream: Option<Arc<dyn UpstreamClient>>, lan_bind_ip: IpAddr) -> io::Result<Self> {
        Self::start_internal(upstream, lan_bind_ip).await
    }

    async fn start_internal(upstream: Option<Arc<dyn UpstreamClient>>, lan_bind_ip: IpAddr) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let loopback_addr = listener.local_addr()?;
        let token = generate_token()?;
        let loopback_base_url = format!("http://{loopback_addr}/{token}/");
        let loopback_prefix = Arc::<str>::from(format!("/{token}/"));

        let inner = Arc::new(RelayInner {
            loopback_prefix,
            entries: Mutex::new(HashMap::new()),
            lan_grants: Mutex::new(HashMap::new()),
            lan_listener: tokio::sync::Mutex::new(None),
            lan_addr_cache: Mutex::new(None),
            lan_bind_ip,
            shutdown: AtomicBool::new(false),
            cancel: CancelSignal::new(),
            next_id: AtomicU64::new(1),
            pool: Arc::new(BufPool::default()),
            upstream,
        });

        let task = spawn_accept_loop(listener, inner.clone(), ListenerMode::Loopback);

        Ok(Self { loopback_addr, loopback_base_url, inner, loopback_task: Mutex::new(Some(task)) })
    }

    /// Loopback socket address (`127.0.0.1:<port>`).
    pub fn loopback_addr(&self) -> SocketAddr {
        self.loopback_addr
    }

    /// Bound LAN socket address once [`MediaRelay::lan_grant`] has been called, or `None` while loopback-only.
    pub fn lan_addr(&self) -> Option<SocketAddr> {
        *self.inner.lan_addr_cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Registers a media source and returns its unique relay ID.
    pub fn register(&self, source: RelaySource) -> u64 {
        self.register_with_name(source, None)
    }

    /// Registers a media source with an optional safe filename hint (e.g. `master.m3u8`, `video.mp4`).
    pub fn register_with_name(&self, source: RelaySource, filename: Option<&str>) -> u64 {
        let resolved_name = filename.and_then(sanitize_filename).unwrap_or_else(|| default_filename(&source));
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let mut entries = self.inner.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.insert(
            id,
            RegisteredEntry { source, filename: resolved_name, siblings: HashMap::new(), cancel: CancelSignal::new() },
        );
        id
    }

    /// Registers an [`HlsDescriptor`] (`master.m3u8` + `media.m3u8`) in memory and returns
    /// `(master_id, media_id)`.
    ///
    /// Relative requests for `media.m3u8` resolved against the `master.m3u8` URL are routed
    /// transparently to `media_id` on both loopback and LAN listeners.
    pub fn register_hls(&self, descriptor: &HlsDescriptor) -> (u64, u64) {
        let media_id = self.register_with_name(
            RelaySource::Memory {
                data: Bytes::from(descriptor.render_media()),
                content_type: HLS_CONTENT_TYPE.to_owned(),
            },
            Some("media.m3u8"),
        );
        let master_id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let mut siblings = HashMap::new();
        siblings.insert("media.m3u8".to_owned(), media_id);
        let mut entries = self.inner.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.insert(
            master_id,
            RegisteredEntry {
                source: RelaySource::Memory {
                    data: Bytes::from(descriptor.render_master()),
                    content_type: HLS_CONTENT_TYPE.to_owned(),
                },
                filename: "master.m3u8".to_owned(),
                siblings,
                cancel: CancelSignal::new(),
            },
        );
        (master_id, media_id)
    }

    /// Removes a registered media source, cancels active transfers for it, and revokes all active
    /// LAN grants pointing at it.
    pub fn unregister(&self, id: u64) -> bool {
        let removed = self.inner.entries.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
        if let Some(entry) = &removed {
            entry.cancel.cancel();
        }
        self.revoke_all_for(id);
        removed.is_some()
    }

    /// Returns the token-gated loopback URL for `id`, or `None` if `id` is not registered.
    pub fn loopback_url(&self, id: u64) -> Option<String> {
        let entries = self.inner.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = entries.get(&id)?;
        Some(format!("{}{id}/{}", self.loopback_base_url, entry.filename))
    }

    /// Returns `true` if `url` belongs to this relay's loopback endpoint.
    pub fn owns(&self, url: &str) -> bool {
        url.starts_with(&self.loopback_base_url)
    }

    /// Issues a scoped, random, single-media LAN token with finite `ttl`.
    ///
    /// Lazily binds the LAN listener on first invocation. The returned [`LanGrant`] can only
    /// access `id` until `ttl` elapses or [`MediaRelay::revoke`] is called.
    pub async fn lan_grant(&self, id: u64, ttl: Duration) -> io::Result<LanGrant> {
        if ttl.is_zero() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "LAN grant TTL must be positive"));
        }
        if self.inner.shutdown.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "relay shut down"));
        }
        let filename = {
            let entries = self.inner.entries.lock().unwrap_or_else(PoisonError::into_inner);
            entries
                .get(&id)
                .map(|e| e.filename.clone())
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "media id not registered"))?
        };

        let lan_addr = {
            let mut guard = self.inner.lan_listener.lock().await;
            if self.inner.shutdown.load(Ordering::SeqCst) {
                if let Some(lan) = guard.take() {
                    lan.task.abort();
                }
                *self.inner.lan_addr_cache.lock().unwrap_or_else(PoisonError::into_inner) = None;
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "relay shut down"));
            }
            let addr = if let Some(existing) = guard.as_ref() {
                existing.addr
            } else {
                let listener = TcpListener::bind((self.inner.lan_bind_ip, 0)).await?;
                if self.inner.shutdown.load(Ordering::SeqCst) {
                    drop(listener);
                    *self.inner.lan_addr_cache.lock().unwrap_or_else(PoisonError::into_inner) = None;
                    return Err(io::Error::new(io::ErrorKind::BrokenPipe, "relay shut down"));
                }
                let addr = listener.local_addr()?;
                let task = spawn_accept_loop(listener, self.inner.clone(), ListenerMode::Lan);
                *self.inner.lan_addr_cache.lock().unwrap_or_else(PoisonError::into_inner) = Some(addr);
                *guard = Some(LanListener { addr, task });
                addr
            };
            if self.inner.shutdown.load(Ordering::SeqCst) {
                if let Some(lan) = guard.take() {
                    lan.task.abort();
                }
                *self.inner.lan_addr_cache.lock().unwrap_or_else(PoisonError::into_inner) = None;
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "relay shut down"));
            }
            addr
        };

        if self.inner.shutdown.load(Ordering::SeqCst) {
            self.abort_lan_listener_async().await;
            self.shutdown();
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "relay shut down"));
        }

        let token = generate_token()?;
        let now = Instant::now();
        let expires_at = now + ttl;
        let grant_cancel = CancelSignal::new();
        {
            let mut grants = self.inner.lan_grants.lock().unwrap_or_else(PoisonError::into_inner);
            if self.inner.shutdown.load(Ordering::SeqCst) {
                drop(grants);
                self.abort_lan_listener_async().await;
                self.shutdown();
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "relay shut down"));
            }
            grants.retain(|_, g| {
                if g.expires_at <= now {
                    g.cancel.cancel();
                    false
                } else {
                    true
                }
            });
            grants.insert(token.clone(), StoredGrant { media_id: id, expires_at, cancel: grant_cancel });
        }

        let path = format!("/lan/{token}/{filename}");
        Ok(LanGrant { token, media_id: id, port: lan_addr.port(), path, expires_at })
    }

    async fn abort_lan_listener_async(&self) {
        let mut guard = self.inner.lan_listener.lock().await;
        if let Some(lan) = guard.take() {
            lan.task.abort();
        }
        *self.inner.lan_addr_cache.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Immediately revokes a single LAN grant token and cancels any active transfers using it.
    /// Returns `true` if the token existed.
    pub fn revoke(&self, token: &str) -> bool {
        let removed = self.inner.lan_grants.lock().unwrap_or_else(PoisonError::into_inner).remove(token);
        if let Some(grant) = &removed {
            grant.cancel.cancel();
        }
        removed.is_some()
    }

    /// Revokes all active LAN grants associated with `id` and cancels their active transfers.
    /// Returns how many were removed.
    pub fn revoke_all_for(&self, id: u64) -> usize {
        let mut grants = self.inner.lan_grants.lock().unwrap_or_else(PoisonError::into_inner);
        let before = grants.len();
        grants.retain(|_, g| {
            if g.media_id == id {
                g.cancel.cancel();
                false
            } else {
                true
            }
        });
        before - grants.len()
    }

    /// Returns the number of currently unexpired LAN grants.
    pub fn active_lan_grants(&self) -> usize {
        let now = Instant::now();
        let mut grants = self.inner.lan_grants.lock().unwrap_or_else(PoisonError::into_inner);
        grants.retain(|_, g| {
            if g.expires_at <= now {
                g.cancel.cancel();
                false
            } else {
                true
            }
        });
        grants.len()
    }

    /// Shuts down all listeners, cancels active transfers, revokes all LAN grants, and clears
    /// registered media entries.
    pub fn shutdown(&self) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        self.inner.cancel.cancel();
        if let Some(task) = self.loopback_task.lock().unwrap_or_else(PoisonError::into_inner).take() {
            task.abort();
        }
        if let Ok(mut guard) = self.inner.lan_listener.try_lock() {
            if let Some(lan) = guard.take() {
                lan.task.abort();
            }
        }
        *self.inner.lan_addr_cache.lock().unwrap_or_else(PoisonError::into_inner) = None;
        for (_, grant) in self.inner.lan_grants.lock().unwrap_or_else(PoisonError::into_inner).drain() {
            grant.cancel.cancel();
        }
        for (_, entry) in self.inner.entries.lock().unwrap_or_else(PoisonError::into_inner).drain() {
            entry.cancel.cancel();
        }
    }
}

impl Drop for MediaRelay {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Resolves the local interface IP address that routes toward `peer` (e.g. a Cast receiver's IP)
/// without transmitting any network packets.
pub fn local_ip_for(peer: SocketAddr) -> Option<IpAddr> {
    let bind_addr: SocketAddr = match peer {
        SocketAddr::V4(_) => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
        SocketAddr::V6(_) => SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED), 0),
    };
    let sock = UdpSocket::bind(bind_addr).ok()?;
    sock.connect(peer).ok()?;
    Some(sock.local_addr().ok()?.ip())
}

/// Maps a lowercase file extension (without leading dot) to an HTTP `Content-Type`.
pub fn mime_for_ext(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "mkv" => "video/x-matroska",
        "mp4" | "m4v" | "m4s" => "video/mp4",
        "m4a" => "audio/mp4",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "ts" | "m2ts" => "video/mp2t",
        "mov" => "video/quicktime",
        "m3u8" => HLS_CONTENT_TYPE,
        "mpd" => "application/dash+xml",
        "vtt" => "text/vtt; charset=utf-8",
        "srt" => "application/x-subrip",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        _ => "application/octet-stream",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListenerMode {
    Loopback,
    Lan,
}

fn spawn_accept_loop(listener: TcpListener, inner: Arc<RelayInner>, mode: ListenerMode) -> JoinHandle<()> {
    let open = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let _ = socket.set_nodelay(true);
            let Ok(permit) = open.clone().try_acquire_owned() else { continue };
            let inner = inner.clone();
            tokio::spawn(async move {
                if let Err(e) = serve_connection(socket, &inner, mode).await {
                    tracing::debug!("relay connection ended: {e}");
                }
                drop(permit);
            });
        }
    })
}

async fn serve_connection(mut socket: TcpStream, inner: &RelayInner, mode: ListenerMode) -> io::Result<()> {
    let mut head_buf = [0u8; MAX_HEAD];
    let mut filled = 0usize;
    let mut resp_buf = String::with_capacity(512);
    let mut first = true;

    loop {
        if inner.cancel.is_cancelled() {
            return Ok(());
        }
        let timeout = if first { HEAD_TIMEOUT } else { KEEP_ALIVE_TIMEOUT };
        let head_len = tokio::select! {
            biased;
            _ = inner.cancel.cancelled() => return Ok(()),
            res = tokio::time::timeout(timeout, read_head(&mut socket, &mut head_buf, &mut filled)) => match res {
                Ok(Ok(Some(n))) => n,
                Ok(Ok(None)) if !first => return Ok(()),
                Ok(Ok(None)) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "closed before request")),
                Ok(Err(e)) => return Err(e),
                Err(_) if !first => return Ok(()),
                Err(_) => return Err(io::Error::new(io::ErrorKind::TimedOut, "request timeout")),
            },
        };
        first = false;

        let parsed = match std::str::from_utf8(&head_buf[..head_len]) {
            Ok(s) => parse_request(s, mode, inner),
            Err(_) => {
                let lossy = String::from_utf8_lossy(&head_buf[..head_len]);
                parse_request(&lossy, mode, inner)
            }
        };

        let consumed = head_len + 4;
        if filled > consumed {
            head_buf.copy_within(consumed..filled, 0);
        }
        filled -= consumed;

        let req = match parsed {
            Ok(r) => r,
            Err(status) => {
                return reply_error(&mut socket, &mut resp_buf, status, None, mode == ListenerMode::Lan).await
            }
        };

        if req.method == Method::Options {
            reply_options(&mut socket, &mut resp_buf, req.keep_alive).await?;
            if !req.keep_alive {
                return Ok(());
            }
            continue;
        }

        let Some((source, entry_cancel, sibling_cancel)) = inner.get_entry(req.media_id, &req.filename) else {
            return reply_error(&mut socket, &mut resp_buf, 404, None, mode == ListenerMode::Lan).await;
        };

        let mut cancel = TransferCancel::new().with_signal(inner.cancel.clone()).with_signal(entry_cancel);
        if let Some(sc) = sibling_cancel {
            cancel = cancel.with_signal(sc);
        }
        if let Some((gc, exp)) = req.grant_cancel.clone() {
            cancel = cancel.with_signal(gc).with_deadline(exp);
        }
        if cancel.is_cancelled() {
            return Ok(());
        }

        let cors = mode == ListenerMode::Lan;
        let keep_alive = match source {
            RelaySource::File { path, content_type } => {
                serve_file(&mut socket, &mut resp_buf, &req, &path, content_type.as_deref(), &inner.pool, cors, &cancel)
                    .await?
            }
            RelaySource::Memory { data, content_type } => {
                serve_memory(&mut socket, &mut resp_buf, &req, &data, &content_type, cors, &cancel).await?
            }
            RelaySource::Seekable { files, file_id, content_type } => {
                serve_seekable(
                    &mut socket,
                    &mut resp_buf,
                    &req,
                    &*files,
                    file_id,
                    &content_type,
                    &inner.pool,
                    cors,
                    &cancel,
                )
                .await?
            }
            RelaySource::Remote { url, headers, content_type } => {
                serve_remote(
                    &mut socket,
                    &mut resp_buf,
                    &req,
                    &url,
                    &headers,
                    content_type.as_deref(),
                    inner.upstream.as_deref(),
                    &inner.pool,
                    cors,
                    &cancel,
                )
                .await?
            }
        };

        if !keep_alive || cancel.is_cancelled() {
            return Ok(());
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn serve_file(
    socket: &mut TcpStream,
    resp_buf: &mut String,
    req: &HttpRequest,
    path: &Path,
    content_type_override: Option<&str>,
    pool: &Arc<BufPool>,
    cors: bool,
    cancel: &TransferCancel,
) -> io::Result<bool> {
    let ct = content_type_override.map(str::to_owned).unwrap_or_else(|| mime_for_path(path).to_owned());

    if req.method == Method::Head {
        let Ok(meta) = tokio::fs::metadata(path).await else {
            reply_error(socket, resp_buf, 404, None, cors).await?;
            return Ok(false);
        };
        if !meta.is_file() {
            reply_error(socket, resp_buf, 404, None, cors).await?;
            return Ok(false);
        }
        let file_len = meta.len();
        let Some((start, end)) = span(req.range, file_len) else {
            reply_error(socket, resp_buf, 416, Some(file_len), cors).await?;
            return Ok(false);
        };
        reply_ok(socket, resp_buf, &ct, req.keep_alive, req.range.is_some(), file_len, start, end, cors).await?;
        return Ok(req.keep_alive);
    }

    let Ok(mut file) = File::open(path).await else {
        reply_error(socket, resp_buf, 404, None, cors).await?;
        return Ok(false);
    };
    let Ok(meta) = file.metadata().await else {
        reply_error(socket, resp_buf, 404, None, cors).await?;
        return Ok(false);
    };
    if !meta.is_file() {
        reply_error(socket, resp_buf, 404, None, cors).await?;
        return Ok(false);
    }
    let file_len = meta.len();
    let Some((start, end)) = span(req.range, file_len) else {
        reply_error(socket, resp_buf, 416, Some(file_len), cors).await?;
        return Ok(false);
    };
    let len = end - start;
    if len > 0 && start > 0 {
        file.seek(io::SeekFrom::Start(start)).await?;
    }
    if cancel.is_cancelled() {
        return Ok(false);
    }
    reply_ok(socket, resp_buf, &ct, req.keep_alive, req.range.is_some(), file_len, start, end, cors).await?;
    if len > 0 {
        let mut transfer = pool.take();
        let completed = copy_exact_stream(&mut file, socket, len, &mut transfer.buf, Some(cancel), None).await?;
        if !completed {
            return Ok(false);
        }
    }
    Ok(req.keep_alive)
}

async fn serve_memory(
    socket: &mut TcpStream,
    resp_buf: &mut String,
    req: &HttpRequest,
    data: &Bytes,
    content_type: &str,
    cors: bool,
    cancel: &TransferCancel,
) -> io::Result<bool> {
    let total = data.len() as u64;
    let Some((start, end)) = span(req.range, total) else {
        reply_error(socket, resp_buf, 416, Some(total), cors).await?;
        return Ok(false);
    };
    if cancel.is_cancelled() {
        return Ok(false);
    }
    reply_ok(socket, resp_buf, content_type, req.keep_alive, req.range.is_some(), total, start, end, cors).await?;
    if req.method != Method::Head && end > start {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Ok(false),
            res = socket.write_all(&data[start as usize..end as usize]) => res?,
        }
    }
    Ok(req.keep_alive)
}

#[allow(clippy::too_many_arguments)]
async fn serve_seekable(
    socket: &mut TcpStream,
    resp_buf: &mut String,
    req: &HttpRequest,
    files: &dyn Files,
    file_id: u64,
    content_type: &str,
    pool: &Arc<BufPool>,
    cors: bool,
    cancel: &TransferCancel,
) -> io::Result<bool> {
    if req.method == Method::Head {
        let file_len = match files.len(file_id) {
            Some(len) => len,
            None => match tokio::select! {
                biased;
                _ = cancel.cancelled() => return Ok(false),
                res = files.open(file_id) => res,
            } {
                Some(f) => f.len,
                None => {
                    reply_error(socket, resp_buf, 404, None, cors).await?;
                    return Ok(false);
                }
            },
        };
        let Some((start, end)) = span(req.range, file_len) else {
            reply_error(socket, resp_buf, 416, Some(file_len), cors).await?;
            return Ok(false);
        };
        reply_ok(socket, resp_buf, content_type, req.keep_alive, req.range.is_some(), file_len, start, end, cors)
            .await?;
        return Ok(req.keep_alive);
    }

    let Some(mut opened) = (tokio::select! {
        biased;
        _ = cancel.cancelled() => return Ok(false),
        res = files.open(file_id) => res,
    }) else {
        reply_error(socket, resp_buf, 404, None, cors).await?;
        return Ok(false);
    };
    let seek_cancel = match opened.cancel.clone() {
        Some(c) => cancel.clone().with_signal(c),
        None => cancel.clone(),
    };
    if seek_cancel.is_cancelled() {
        reply_error(socket, resp_buf, 404, None, cors).await?;
        return Ok(false);
    }
    let Some((start, end)) = span(req.range, opened.len) else {
        reply_error(socket, resp_buf, 416, Some(opened.len), cors).await?;
        return Ok(false);
    };
    let len = end - start;
    if len > 0 && start > 0 {
        tokio::select! {
            biased;
            _ = seek_cancel.cancelled() => return Ok(false),
            res = opened.body.seek(io::SeekFrom::Start(start)) => {
                let _ = res?;
            }
        }
    }
    reply_ok(socket, resp_buf, content_type, req.keep_alive, req.range.is_some(), opened.len, start, end, cors).await?;
    if len > 0 {
        let mut transfer = pool.take();
        let completed = copy_body(&mut *opened.body, socket, len, &mut transfer.buf, Some(&seek_cancel)).await?;
        drop(opened);
        if !completed {
            return Ok(false);
        }
    }
    Ok(req.keep_alive)
}

fn is_retryable_status(status: u16) -> bool {
    matches!(status, 429 | 500 | 502 | 503 | 504)
}

/// Parses `Content-Range: bytes <start>-<end>/<total_or_star>` into `(start, end)`.
fn parse_content_range_bounds(cr: &str) -> Option<(u64, u64)> {
    let trimmed = cr.trim();
    if !trimmed.as_bytes().get(..6)?.eq_ignore_ascii_case(b"bytes ") {
        return None;
    }
    let span_part = trimmed[6..].trim().split('/').next()?.trim();
    let (s, e) = span_part.split_once('-')?;
    let start: u64 = s.trim().parse().ok()?;
    let end: u64 = e.trim().parse().ok()?;
    (end >= start).then_some((start, end))
}

/// Returns `(base_offset, end_inclusive)` if mid-stream HTTP Range resume is safe for this response.
fn compute_resume_bounds(
    status: u16,
    content_length: Option<u64>,
    content_range: Option<&str>,
    accept_ranges: Option<&str>,
) -> Option<(u64, u64)> {
    let total = content_length.filter(|&n| n > 0)?;
    match status {
        206 => {
            let cr = content_range.filter(|s| !s.chars().any(char::is_control))?;
            let (start, end) = parse_content_range_bounds(cr)?;
            (end.checked_sub(start).and_then(|d| d.checked_add(1)) == Some(total)).then_some((start, end))
        }
        200 => accept_ranges
            .filter(|s| !s.chars().any(char::is_control))
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("bytes"))
            .then_some((0, total - 1)),
        _ => None,
    }
}

/// Sleeps for `dur` unless cancelled or the downstream peer closes first. Returns `true` to
/// continue, `false` if cancelled or client closed.
async fn sleep_or_peer_closed(socket: &TcpStream, dur: Duration, cancel: &TransferCancel) -> bool {
    if cancel.is_cancelled() {
        return false;
    }
    let mut peek = [0u8; 1];
    tokio::select! {
        biased;
        _ = cancel.cancelled() => false,
        _ = wait_peer_closed(socket, &mut peek) => false,
        _ = tokio::time::sleep(dur) => true,
    }
}

async fn send_upstream_client_with_retries(
    socket: &TcpStream,
    client: &dyn UpstreamClient,
    url: &str,
    head: bool,
    range: Option<String>,
    headers: &[(String, String)],
    cancel: &TransferCancel,
) -> io::Result<Option<UpstreamResponse>> {
    for backoff in UPSTREAM_RETRY_BACKOFFS.iter().copied().map(Some).chain(std::iter::once(None)) {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        let up_req = UpstreamRequest { url: url.to_owned(), head, range: range.clone(), headers: headers.to_vec() };
        let res = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Ok(None),
            res = tokio::time::timeout(UPSTREAM_HEAD_TIMEOUT, client.send(up_req)) => res,
        };
        match res {
            Ok(Ok(resp)) if !is_retryable_status(resp.status) || backoff.is_none() => {
                return Ok(Some(resp));
            }
            Ok(Ok(_)) | Ok(Err(_)) | Err(_) => {
                let Some(wait) = backoff else {
                    return Err(io::Error::other("upstream request failed"));
                };
                if !sleep_or_peer_closed(socket, wait, cancel).await {
                    return Ok(None);
                }
            }
        }
    }
    Err(io::Error::other("upstream request failed"))
}

#[allow(clippy::too_many_arguments)]
async fn serve_via_upstream_client(
    socket: &mut TcpStream,
    resp_buf: &mut String,
    req: &HttpRequest,
    url: &str,
    headers: Vec<(String, String)>,
    content_type_override: Option<&str>,
    upstream_client: Option<&dyn UpstreamClient>,
    pool: &Arc<BufPool>,
    cors: bool,
    cancel: &TransferCancel,
) -> io::Result<bool> {
    let Some(client) = upstream_client else {
        reply_error(socket, resp_buf, 502, None, cors).await?;
        return Ok(false);
    };
    let mut resp = match send_upstream_client_with_retries(
        socket,
        client,
        url,
        req.method == Method::Head,
        req.raw_range.clone(),
        &headers,
        cancel,
    )
    .await
    {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(false),
        Err(_) => {
            reply_error(socket, resp_buf, 502, None, cors).await?;
            return Ok(false);
        }
    };
    if !(100..=599).contains(&resp.status) {
        reply_error(socket, resp_buf, 502, None, cors).await?;
        return Ok(false);
    }
    let ct =
        content_type_override.map(str::to_owned).or(resp.content_type).unwrap_or_else(|| mime_for_url(url).to_owned());
    let can_keep_alive = req.keep_alive && (req.method == Method::Head || resp.content_length.is_some());
    let resume_bounds = compute_resume_bounds(
        resp.status,
        resp.content_length,
        resp.content_range.as_deref(),
        resp.accept_ranges.as_deref(),
    );
    write_proxied_head(
        socket,
        resp_buf,
        resp.status,
        &resp.reason,
        &ct,
        resp.content_length,
        resp.content_range.as_deref(),
        resp.accept_ranges.as_deref(),
        can_keep_alive,
        cors,
    )
    .await?;
    if req.method != Method::Head {
        let mut transfer = pool.take();
        match resp.content_length {
            Some(total) => {
                let mut sent = 0u64;
                let mut consecutive_resumes = 0usize;
                let mut total_resumes = 0usize;
                let mut current_body = resp.body;
                loop {
                    let remaining = total.saturating_sub(sent);
                    if remaining == 0 {
                        return Ok(can_keep_alive);
                    }
                    match copy_exact_with_progress(
                        &mut current_body,
                        socket,
                        remaining,
                        &mut transfer.buf,
                        Some(cancel),
                        Some(UPSTREAM_READ_TIMEOUT),
                    )
                    .await
                    {
                        CopyOutcome::Completed => return Ok(can_keep_alive),
                        CopyOutcome::ClientClosed => return Ok(false),
                        CopyOutcome::DownstreamError(e) => return Err(e),
                        CopyOutcome::UpstreamError { written, err } => {
                            sent += written;
                            if sent >= total {
                                return Ok(can_keep_alive);
                            }
                            if written > 0 {
                                consecutive_resumes = 0;
                            }
                            let Some((base_offset, end_inclusive)) = resume_bounds else {
                                return Err(err);
                            };
                            if consecutive_resumes >= UPSTREAM_RESUME_BACKOFFS.len()
                                || total_resumes >= UPSTREAM_RESUME_TOTAL_MAX
                            {
                                return Err(err);
                            }
                            let wait = UPSTREAM_RESUME_BACKOFFS[consecutive_resumes];
                            consecutive_resumes += 1;
                            total_resumes += 1;
                            if !sleep_or_peer_closed(socket, wait, cancel).await {
                                return Ok(false);
                            }
                            let next_start = base_offset + sent;
                            let range_hdr = format!("bytes={next_start}-{end_inclusive}");
                            let resumed = match send_upstream_client_with_retries(
                                socket,
                                client,
                                url,
                                false,
                                Some(range_hdr),
                                &headers,
                                cancel,
                            )
                            .await
                            {
                                Ok(Some(r)) => r,
                                Ok(None) => return Ok(false),
                                Err(_) => return Err(err),
                            };
                            if resumed.status != 206
                                || resumed
                                    .content_range
                                    .as_deref()
                                    .and_then(parse_content_range_bounds)
                                    .is_none_or(|(s, _)| s != next_start)
                            {
                                return Err(err);
                            }
                            current_body = resumed.body;
                        }
                    }
                }
            }
            None => {
                copy_to_eof(&mut resp.body, socket, &mut transfer.buf, Some(cancel), Some(UPSTREAM_READ_TIMEOUT))
                    .await?;
                return Ok(false);
            }
        }
    }
    Ok(can_keep_alive)
}

struct HttpConnected {
    stream: TcpStream,
    head: UpstreamResponseHead,
    leftover: Vec<u8>,
    resolved_url: ParsedHttpUrl,
    resolved_headers: Vec<(String, String)>,
    allow_loopback: bool,
}

enum HttpOpenOutcome {
    Connected(Box<HttpConnected>),
    RedirectHttps { url: String, headers: Vec<(String, String)> },
    ClientClosed,
}

async fn dial_http_once(
    target: &ParsedHttpUrl,
    headers: &[(String, String)],
    method_str: &str,
    raw_range: Option<&str>,
    allow_loopback: bool,
    cancel: &TransferCancel,
) -> io::Result<(TcpStream, SocketAddr, UpstreamResponseHead, Vec<u8>)> {
    if cancel.is_cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "transfer cancelled"));
    }
    let addrs = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(io::Error::new(io::ErrorKind::Interrupted, "transfer cancelled")),
        res = resolve_and_validate_http_target(target, allow_loopback) => res?,
    };

    let mut last_err = None;
    let mut connected: Option<(TcpStream, SocketAddr)> = None;
    for addr in addrs {
        if cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "transfer cancelled"));
        }
        let attempt = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(io::Error::new(io::ErrorKind::Interrupted, "transfer cancelled")),
            res = tokio::time::timeout(UPSTREAM_CONNECT_TIMEOUT, TcpStream::connect(addr)) => res,
        };
        match attempt {
            Ok(Ok(stream)) => {
                connected = Some((stream, addr));
                break;
            }
            Ok(Err(e)) => last_err = Some(e),
            Err(_) => last_err = Some(io::Error::new(io::ErrorKind::TimedOut, "upstream connect timed out")),
        }
    }
    let (mut upstream, connected_addr) =
        connected.ok_or_else(|| last_err.unwrap_or_else(|| io::Error::other("upstream connect failed")))?;
    let _ = upstream.set_nodelay(true);

    let mut out = String::with_capacity(512);
    let _ = write!(
        out,
        "{method_str} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
        target.path_and_query,
        target.host_header(),
    );
    if let Some(range) = raw_range {
        if !range.chars().any(char::is_control) {
            let _ = write!(out, "Range: {range}\r\n");
        }
    }
    for (k, v) in headers {
        let _ = write!(out, "{k}: {v}\r\n");
    }
    out.push_str("\r\n");

    tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(io::Error::new(io::ErrorKind::Interrupted, "transfer cancelled")),
        res = upstream.write_all(out.as_bytes()) => res?,
    }

    let mut up_buf = [0u8; MAX_HEAD];
    let mut up_filled = 0usize;
    let up_head_len = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(io::Error::new(io::ErrorKind::Interrupted, "transfer cancelled")),
        res = tokio::time::timeout(UPSTREAM_HEAD_TIMEOUT, read_head(&mut upstream, &mut up_buf, &mut up_filled)) => res
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "upstream head timed out"))??
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "upstream closed before headers"))?,
    };

    let up_head = parse_upstream_response_head(&up_buf[..up_head_len])
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid upstream HTTP response"))?;
    let leftover = up_buf[up_head_len + 4..up_filled].to_vec();
    Ok((upstream, connected_addr, up_head, leftover))
}

async fn open_http_with_retries(
    socket: &TcpStream,
    start_url: ParsedHttpUrl,
    start_headers: Vec<(String, String)>,
    method_str: &str,
    raw_range: Option<&str>,
    mut allow_loopback: bool,
    cancel: &TransferCancel,
) -> io::Result<HttpOpenOutcome> {
    let mut current_url = start_url;
    let mut current_headers = start_headers;

    for _hop in 0..=MAX_REDIRECTS {
        if cancel.is_cancelled() {
            return Ok(HttpOpenOutcome::ClientClosed);
        }
        let mut connected = None;
        for backoff in UPSTREAM_RETRY_BACKOFFS.iter().copied().map(Some).chain(std::iter::once(None)) {
            match dial_http_once(&current_url, &current_headers, method_str, raw_range, allow_loopback, cancel).await {
                Ok((stream, addr, head, leftover)) if !is_retryable_status(head.status) || backoff.is_none() => {
                    connected = Some((stream, addr, head, leftover));
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted && cancel.is_cancelled() => {
                    return Ok(HttpOpenOutcome::ClientClosed);
                }
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                    return Err(e);
                }
                Ok(_) | Err(_) => {
                    let Some(wait) = backoff else {
                        return Err(io::Error::other("upstream connect/head failed"));
                    };
                    if !sleep_or_peer_closed(socket, wait, cancel).await {
                        return Ok(HttpOpenOutcome::ClientClosed);
                    }
                }
            }
        }
        let Some((upstream, connected_addr, up_head, leftover)) = connected else {
            return Err(io::Error::other("upstream connect/head failed"));
        };
        if !connected_addr.ip().is_loopback() {
            allow_loopback = false;
        }

        if matches!(up_head.status, 301 | 302 | 303 | 307 | 308) {
            if let Some(loc) = up_head.location.as_deref() {
                if let Some(next_url) = resolve_redirect(&current_url, loc) {
                    if !current_url.same_origin(&next_url) {
                        strip_sensitive_headers(&mut current_headers);
                    }
                    if next_url.is_https {
                        validate_https_redirect_target(&next_url).await?;
                        return Ok(HttpOpenOutcome::RedirectHttps {
                            url: next_url.to_url_string(),
                            headers: current_headers,
                        });
                    }
                    if allow_loopback && !is_explicit_loopback_host(&next_url.host) {
                        allow_loopback = false;
                    }
                    current_url = next_url;
                    continue;
                }
            }
        }

        return Ok(HttpOpenOutcome::Connected(Box::new(HttpConnected {
            stream: upstream,
            head: up_head,
            leftover,
            resolved_url: current_url,
            resolved_headers: current_headers,
            allow_loopback,
        })));
    }

    Err(io::Error::other("too many upstream redirects"))
}

#[allow(clippy::too_many_arguments)]
async fn serve_remote(
    socket: &mut TcpStream,
    resp_buf: &mut String,
    req: &HttpRequest,
    url: &str,
    headers: &[(String, String)],
    content_type_override: Option<&str>,
    upstream_client: Option<&dyn UpstreamClient>,
    pool: &Arc<BufPool>,
    cors: bool,
    cancel: &TransferCancel,
) -> io::Result<bool> {
    let parsed = match parse_http_url(url) {
        Some(p) => p,
        None => {
            reply_error(socket, resp_buf, 502, None, cors).await?;
            return Ok(false);
        }
    };

    if parsed.is_https {
        if validate_https_redirect_target(&parsed).await.is_err() {
            reply_error(socket, resp_buf, 502, None, cors).await?;
            return Ok(false);
        }
        return serve_via_upstream_client(
            socket,
            resp_buf,
            req,
            &parsed.to_url_string(),
            sanitize_upstream_headers(headers),
            content_type_override,
            upstream_client,
            pool,
            cors,
            cancel,
        )
        .await;
    }

    let allow_loopback = is_explicit_loopback_host(&parsed.host);
    let method_str = if req.method == Method::Head { "HEAD" } else { "GET" };
    let outcome = match open_http_with_retries(
        socket,
        parsed,
        sanitize_upstream_headers(headers),
        method_str,
        req.raw_range.as_deref(),
        allow_loopback,
        cancel,
    )
    .await
    {
        Ok(o) => o,
        Err(_) => {
            reply_error(socket, resp_buf, 502, None, cors).await?;
            return Ok(false);
        }
    };

    let (mut upstream, up_head, mut leftover, resolved_url, resolved_headers, resume_allow_loopback) = match outcome {
        HttpOpenOutcome::ClientClosed => return Ok(false),
        HttpOpenOutcome::RedirectHttps { url: next_url, headers: next_headers } => {
            return serve_via_upstream_client(
                socket,
                resp_buf,
                req,
                &next_url,
                next_headers,
                content_type_override,
                upstream_client,
                pool,
                cors,
                cancel,
            )
            .await;
        }
        HttpOpenOutcome::Connected(conn) => {
            (conn.stream, conn.head, conn.leftover, conn.resolved_url, conn.resolved_headers, conn.allow_loopback)
        }
    };

    let ct = content_type_override
        .map(str::to_owned)
        .or(up_head.content_type)
        .unwrap_or_else(|| mime_for_url(url).to_owned());

    let has_known_len = up_head.content_length.is_some() && !up_head.chunked;
    let can_keep_alive = req.keep_alive && (req.method == Method::Head || has_known_len);
    let resume_bounds = if up_head.chunked {
        None
    } else {
        compute_resume_bounds(
            up_head.status,
            up_head.content_length,
            up_head.content_range.as_deref(),
            up_head.accept_ranges.as_deref(),
        )
    };

    write_proxied_head(
        socket,
        resp_buf,
        up_head.status,
        &up_head.reason,
        &ct,
        if up_head.chunked { None } else { up_head.content_length },
        up_head.content_range.as_deref(),
        up_head.accept_ranges.as_deref(),
        can_keep_alive,
        cors,
    )
    .await?;

    if req.method == Method::Head || up_head.status == 204 || up_head.status == 304 {
        return Ok(can_keep_alive);
    }

    let mut transfer = pool.take();
    if up_head.chunked {
        stream_chunked_upstream(
            &leftover,
            &mut upstream,
            socket,
            &mut transfer.buf,
            Some(cancel),
            Some(UPSTREAM_READ_TIMEOUT),
        )
        .await?;
        Ok(false)
    } else if let Some(total) = up_head.content_length {
        let mut sent = 0u64;
        let mut consecutive_resumes = 0usize;
        let mut total_resumes = 0usize;
        loop {
            if cancel.is_cancelled() {
                return Ok(false);
            }
            let remaining = total.saturating_sub(sent);
            if remaining == 0 {
                return Ok(can_keep_alive);
            }
            let init_n = (leftover.len() as u64).min(remaining) as usize;
            if init_n > 0 {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Ok(false),
                    res = socket.write_all(&leftover[..init_n]) => res?,
                }
                sent += init_n as u64;
                consecutive_resumes = 0;
            }
            leftover.clear();
            let remaining = total.saturating_sub(sent);
            if remaining == 0 {
                return Ok(can_keep_alive);
            }
            match copy_exact_with_progress(
                &mut upstream,
                socket,
                remaining,
                &mut transfer.buf,
                Some(cancel),
                Some(UPSTREAM_READ_TIMEOUT),
            )
            .await
            {
                CopyOutcome::Completed => return Ok(can_keep_alive),
                CopyOutcome::ClientClosed => return Ok(false),
                CopyOutcome::DownstreamError(e) => return Err(e),
                CopyOutcome::UpstreamError { written, err } => {
                    sent += written;
                    if sent >= total {
                        return Ok(can_keep_alive);
                    }
                    if written > 0 {
                        consecutive_resumes = 0;
                    }
                    let Some((base_offset, end_inclusive)) = resume_bounds else {
                        return Err(err);
                    };
                    if consecutive_resumes >= UPSTREAM_RESUME_BACKOFFS.len()
                        || total_resumes >= UPSTREAM_RESUME_TOTAL_MAX
                    {
                        return Err(err);
                    }
                    let wait = UPSTREAM_RESUME_BACKOFFS[consecutive_resumes];
                    consecutive_resumes += 1;
                    total_resumes += 1;
                    if !sleep_or_peer_closed(socket, wait, cancel).await {
                        return Ok(false);
                    }
                    let next_start = base_offset + sent;
                    let range_hdr = format!("bytes={next_start}-{end_inclusive}");
                    let resumed = match open_http_with_retries(
                        socket,
                        resolved_url.clone(),
                        resolved_headers.clone(),
                        "GET",
                        Some(&range_hdr),
                        resume_allow_loopback,
                        cancel,
                    )
                    .await
                    {
                        Ok(HttpOpenOutcome::Connected(conn)) => {
                            if conn.head.status != 206
                                || conn.head.chunked
                                || conn
                                    .head
                                    .content_range
                                    .as_deref()
                                    .and_then(parse_content_range_bounds)
                                    .is_none_or(|(s, _)| s != next_start)
                            {
                                return Err(err);
                            }
                            (conn.stream, conn.leftover)
                        }
                        Ok(HttpOpenOutcome::ClientClosed) => return Ok(false),
                        Ok(HttpOpenOutcome::RedirectHttps { .. }) | Err(_) => return Err(err),
                    };
                    upstream = resumed.0;
                    leftover = resumed.1;
                }
            }
        }
    } else {
        if !leftover.is_empty() {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Ok(false),
                res = socket.write_all(&leftover) => res?,
            }
        }
        copy_to_eof(&mut upstream, socket, &mut transfer.buf, Some(cancel), Some(UPSTREAM_READ_TIMEOUT)).await?;
        Ok(false)
    }
}

enum CopyOutcome {
    Completed,
    ClientClosed,
    UpstreamError { written: u64, err: io::Error },
    DownstreamError(io::Error),
}

async fn copy_body(
    body: &mut dyn Body,
    socket: &mut TcpStream,
    remaining: u64,
    buf: &mut [u8],
    cancel: Option<&TransferCancel>,
) -> io::Result<bool> {
    copy_exact_stream(body, socket, remaining, buf, cancel, None).await
}

async fn copy_exact_stream<R: AsyncRead + Unpin + ?Sized>(
    src: &mut R,
    socket: &mut TcpStream,
    remaining: u64,
    buf: &mut [u8],
    cancel: Option<&TransferCancel>,
    read_timeout: Option<Duration>,
) -> io::Result<bool> {
    match copy_exact_with_progress(src, socket, remaining, buf, cancel, read_timeout).await {
        CopyOutcome::Completed => Ok(true),
        CopyOutcome::ClientClosed => Ok(false),
        CopyOutcome::UpstreamError { err, .. } | CopyOutcome::DownstreamError(err) => Err(err),
    }
}

async fn read_with_timeout<R: AsyncRead + Unpin + ?Sized>(
    src: &mut R,
    buf: &mut [u8],
    read_timeout: Option<Duration>,
) -> io::Result<usize> {
    match read_timeout {
        Some(dur) => tokio::time::timeout(dur, src.read(buf))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "upstream read timed out"))?,
        None => src.read(buf).await,
    }
}

async fn wait_transfer_cancel(cancel: Option<&TransferCancel>) {
    match cancel {
        Some(c) => c.cancelled().await,
        None => std::future::pending().await,
    }
}

async fn copy_exact_with_progress<R: AsyncRead + Unpin + ?Sized>(
    src: &mut R,
    socket: &mut TcpStream,
    mut remaining: u64,
    buf: &mut [u8],
    cancel: Option<&TransferCancel>,
    read_timeout: Option<Duration>,
) -> CopyOutcome {
    let mut peek_byte = [0u8; 1];
    let mut written = 0u64;
    while remaining > 0 {
        if cancel.is_some_and(TransferCancel::is_cancelled) {
            return CopyOutcome::ClientClosed;
        }
        let want = remaining.min(buf.len() as u64) as usize;
        let n = tokio::select! {
            biased;
            _ = wait_transfer_cancel(cancel) => return CopyOutcome::ClientClosed,
            res = read_with_timeout(src, &mut buf[..want], read_timeout) => match res {
                Ok(n) => n,
                Err(err) => return CopyOutcome::UpstreamError { written, err },
            },
            closed = wait_peer_closed(socket, &mut peek_byte) => {
                return match closed {
                    Ok(()) => CopyOutcome::ClientClosed,
                    Err(e) => CopyOutcome::DownstreamError(e),
                };
            }
        };
        if n == 0 {
            return CopyOutcome::UpstreamError {
                written,
                err: io::Error::new(io::ErrorKind::UnexpectedEof, "stream ended early"),
            };
        }
        tokio::select! {
            biased;
            _ = wait_transfer_cancel(cancel) => return CopyOutcome::ClientClosed,
            res = socket.write_all(&buf[..n]) => {
                if let Err(e) = res {
                    return CopyOutcome::DownstreamError(e);
                }
            }
        }
        written += n as u64;
        remaining -= n as u64;
    }
    CopyOutcome::Completed
}

async fn copy_to_eof<R: AsyncRead + Unpin + ?Sized>(
    src: &mut R,
    socket: &mut TcpStream,
    buf: &mut [u8],
    cancel: Option<&TransferCancel>,
    read_timeout: Option<Duration>,
) -> io::Result<()> {
    let mut peek_byte = [0u8; 1];
    loop {
        if cancel.is_some_and(TransferCancel::is_cancelled) {
            return Ok(());
        }
        let n = tokio::select! {
            biased;
            _ = wait_transfer_cancel(cancel) => return Ok(()),
            res = read_with_timeout(src, buf, read_timeout) => res?,
            closed = wait_peer_closed(socket, &mut peek_byte) => {
                return match closed {
                    Ok(()) => Ok(()),
                    Err(e) => Err(e),
                };
            }
        };
        if n == 0 {
            return Ok(());
        }
        tokio::select! {
            biased;
            _ = wait_transfer_cancel(cancel) => return Ok(()),
            res = socket.write_all(&buf[..n]) => res?,
        }
    }
}

async fn stream_chunked_upstream(
    leftover: &[u8],
    upstream: &mut TcpStream,
    downstream: &mut TcpStream,
    buf: &mut [u8],
    cancel: Option<&TransferCancel>,
    read_timeout: Option<Duration>,
) -> io::Result<()> {
    let mut reader = BufReader::with_capacity(8 * 1024, io::Cursor::new(leftover.to_vec()).chain(upstream));
    let mut line = Vec::with_capacity(64);
    loop {
        if cancel.is_some_and(TransferCancel::is_cancelled) {
            return Ok(());
        }
        line.clear();
        tokio::select! {
            biased;
            _ = wait_transfer_cancel(cancel) => return Ok(()),
            res = async {
                match read_timeout {
                    Some(dur) => tokio::time::timeout(dur, read_crlf_line(&mut reader, &mut line))
                        .await
                        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "upstream chunk header timed out"))?,
                    None => read_crlf_line(&mut reader, &mut line).await,
                }
            } => res?,
        }
        let line_str =
            std::str::from_utf8(&line).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad chunk"))?;
        let size_hex = line_str.split(';').next().unwrap_or("").trim();
        let chunk_len =
            u64::from_str_radix(size_hex, 16).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "chunk size"))?;
        if chunk_len == 0 {
            return Ok(());
        }
        if !copy_exact_stream(&mut reader, downstream, chunk_len, buf, cancel, read_timeout).await? {
            return Ok(());
        }
        let mut crlf = [0u8; 2];
        tokio::select! {
            biased;
            _ = wait_transfer_cancel(cancel) => return Ok(()),
            res = async {
                match read_timeout {
                    Some(dur) => tokio::time::timeout(dur, reader.read_exact(&mut crlf))
                        .await
                        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "upstream chunk trailer timed out"))?,
                    None => reader.read_exact(&mut crlf).await,
                }
            } => {
                let _ = res?;
            }
        }
        if &crlf != b"\r\n" {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "missing chunk CRLF"));
        }
    }
}

async fn read_crlf_line<R: AsyncBufRead + Unpin>(reader: &mut R, out: &mut Vec<u8>) -> io::Result<()> {
    loop {
        let avail = reader.fill_buf().await?;
        if avail.is_empty() {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof in chunk header"));
        }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if out.len() + take > 1024 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "chunk header too long"));
            }
            out.extend_from_slice(&avail[..take]);
            reader.consume(take);
            if !out.ends_with(b"\r\n") {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "missing chunk CRLF"));
            }
            out.truncate(out.len() - 2);
            return Ok(());
        }
        let take = avail.len();
        if out.len() + take >= 1024 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "chunk header too long"));
        }
        out.extend_from_slice(avail);
        reader.consume(take);
    }
}

async fn wait_peer_closed(socket: &TcpStream, peek_byte: &mut [u8; 1]) -> io::Result<()> {
    match socket.peek(peek_byte).await {
        Ok(0) => Ok(()),
        Ok(_) => std::future::pending().await,
        Err(e) => Err(e),
    }
}

async fn read_head(socket: &mut TcpStream, buf: &mut [u8; MAX_HEAD], filled: &mut usize) -> io::Result<Option<usize>> {
    let mut scan_from = 0usize;
    loop {
        if *filled >= 4 {
            if let Some(rel) = buf[scan_from..*filled].windows(4).position(|w| w == b"\r\n\r\n") {
                return Ok(Some(scan_from + rel));
            }
            scan_from = filled.saturating_sub(3);
        }
        if *filled == MAX_HEAD {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "HTTP head too large"));
        }
        let n = socket.read(&mut buf[*filled..]).await?;
        if n == 0 {
            return if *filled == 0 {
                Ok(None)
            } else {
                Err(io::Error::new(io::ErrorKind::UnexpectedEof, "closed before request ended"))
            };
        }
        *filled += n;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    Get,
    Head,
    Options,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ByteRangeSpec {
    From(u64, Option<u64>),
    Last(u64),
}

struct HttpRequest {
    media_id: u64,
    filename: String,
    method: Method,
    keep_alive: bool,
    range: Option<ByteRangeSpec>,
    raw_range: Option<String>,
    grant_cancel: Option<(CancelSignal, Instant)>,
}

fn parse_request(head: &str, mode: ListenerMode, inner: &RelayInner) -> Result<HttpRequest, u16> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let method = match first.next().unwrap_or_default() {
        "GET" => Method::Get,
        "HEAD" => Method::Head,
        "OPTIONS" if mode == ListenerMode::Lan => Method::Options,
        _ => return Err(405),
    };
    let raw_target = first.next().unwrap_or_default();
    let version = first.next().unwrap_or("HTTP/1.1");
    let target = raw_target.split('?').next().unwrap_or(raw_target);

    let (media_id, filename, grant_cancel) = match mode {
        ListenerMode::Loopback => {
            let rest = strip_const_time(target, &inner.loopback_prefix).ok_or(404u16)?;
            let (id_str, name) = rest.split_once('/').ok_or(404u16)?;
            (id_str.parse::<u64>().map_err(|_| 404u16)?, name.to_owned(), None)
        }
        ListenerMode::Lan => {
            let rest = target.strip_prefix("/lan/").ok_or(403u16)?;
            let (tok, name) = rest.split_once('/').ok_or(403u16)?;
            let (id, cancel, expires_at) = inner.resolve_lan_token(tok).ok_or(403u16)?;
            (id, name.to_owned(), Some((cancel, expires_at)))
        }
    };

    let mut range = None;
    let mut raw_range = None;
    let mut keep_alive = version.eq_ignore_ascii_case("HTTP/1.1");
    for (name, value) in lines.filter_map(|l| l.split_once(':')) {
        let name = name.trim();
        let value = value.trim();
        if name.eq_ignore_ascii_case("range") {
            range = Some(parse_range(value).ok_or(416u16)?);
            raw_range = Some(value.to_owned());
        } else if name.eq_ignore_ascii_case("connection") {
            if value.split(',').any(|t| t.trim().eq_ignore_ascii_case("close")) {
                keep_alive = false;
            } else if value.split(',').any(|t| t.trim().eq_ignore_ascii_case("keep-alive")) {
                keep_alive = true;
            }
        }
    }

    Ok(HttpRequest { media_id, filename, method, keep_alive, range, raw_range, grant_cancel })
}

fn parse_range(value: &str) -> Option<ByteRangeSpec> {
    let spec = value.strip_prefix("bytes=")?;
    let (a, b) = (!spec.contains(',')).then(|| spec.split_once('-'))??;
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() {
        return b.parse().ok().map(ByteRangeSpec::Last);
    }
    Some(ByteRangeSpec::From(a.parse().ok()?, (!b.is_empty()).then(|| b.parse()).transpose().ok()?))
}

fn span(range: Option<ByteRangeSpec>, len: u64) -> Option<(u64, u64)> {
    match range {
        None => Some((0, len)),
        Some(ByteRangeSpec::From(start, end)) => {
            let end = end.map_or(len, |e| e.saturating_add(1).min(len));
            (start < len && start < end).then_some((start, end))
        }
        Some(ByteRangeSpec::Last(n)) => (n > 0 && len > 0).then(|| (len.saturating_sub(n), len)),
    }
}

fn default_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "OK",
    }
}

fn clean_header_value(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    (!trimmed.is_empty() && !trimmed.chars().any(char::is_control)).then_some(trimmed)
}

#[allow(clippy::too_many_arguments)]
async fn reply_ok(
    socket: &mut TcpStream,
    buf: &mut String,
    content_type: &str,
    keep_alive: bool,
    partial: bool,
    total_len: u64,
    start: u64,
    end: u64,
    cors: bool,
) -> io::Result<()> {
    buf.clear();
    let conn = if keep_alive { "keep-alive" } else { "close" };
    let ct = clean_header_value(content_type).unwrap_or("application/octet-stream");
    let len = end - start;
    if partial {
        let _ = write!(
            buf,
            "HTTP/1.1 206 Partial Content\r\nConnection: {conn}\r\nContent-Type: {ct}\r\nContent-Length: {len}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{}/{total_len}\r\nCache-Control: no-store\r\n",
            end.saturating_sub(1),
        );
    } else {
        let _ = write!(
            buf,
            "HTTP/1.1 200 OK\r\nConnection: {conn}\r\nContent-Type: {ct}\r\nContent-Length: {len}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\n",
        );
    }
    if cors {
        buf.push_str(
            "Access-Control-Allow-Origin: *\r\nAccess-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\n",
        );
    }
    buf.push_str("\r\n");
    socket.write_all(buf.as_bytes()).await
}

#[allow(clippy::too_many_arguments)]
async fn write_proxied_head(
    socket: &mut TcpStream,
    buf: &mut String,
    status: u16,
    reason: &str,
    content_type: &str,
    content_length: Option<u64>,
    content_range: Option<&str>,
    accept_ranges: Option<&str>,
    keep_alive: bool,
    cors: bool,
) -> io::Result<()> {
    if !(100..=599).contains(&status) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid upstream HTTP status"));
    }
    buf.clear();
    let conn = if keep_alive { "keep-alive" } else { "close" };
    let clean_reason = clean_header_value(reason).unwrap_or_else(|| default_reason(status));
    let clean_ct = clean_header_value(content_type).unwrap_or("application/octet-stream");
    let _ = write!(
        buf,
        "HTTP/1.1 {status} {clean_reason}\r\nConnection: {conn}\r\nContent-Type: {clean_ct}\r\nCache-Control: no-store\r\n"
    );
    if let Some(len) = content_length {
        let _ = write!(buf, "Content-Length: {len}\r\n");
    }
    if let Some(cr) = content_range.and_then(clean_header_value) {
        let _ = write!(buf, "Content-Range: {cr}\r\n");
    }
    if let Some(ar) = accept_ranges.and_then(clean_header_value) {
        let _ = write!(buf, "Accept-Ranges: {ar}\r\n");
    }
    if cors {
        buf.push_str(
            "Access-Control-Allow-Origin: *\r\nAccess-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\n",
        );
    }
    buf.push_str("\r\n");
    socket.write_all(buf.as_bytes()).await
}

async fn reply_options(socket: &mut TcpStream, buf: &mut String, keep_alive: bool) -> io::Result<()> {
    buf.clear();
    let conn = if keep_alive { "keep-alive" } else { "close" };
    let _ = write!(
        buf,
        "HTTP/1.1 204 No Content\r\nConnection: {conn}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, HEAD, OPTIONS\r\nAccess-Control-Allow-Headers: Range\r\nAccess-Control-Max-Age: 600\r\nContent-Length: 0\r\n\r\n"
    );
    socket.write_all(buf.as_bytes()).await
}

async fn reply_error(
    socket: &mut TcpStream,
    buf: &mut String,
    status: u16,
    range_total: Option<u64>,
    cors: bool,
) -> io::Result<()> {
    buf.clear();
    let reason = match status {
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        502 => "Bad Gateway",
        _ => "Error",
    };
    let _ = write!(buf, "HTTP/1.1 {status} {reason}\r\nConnection: close\r\n");
    if let Some(total) = range_total {
        let _ = write!(buf, "Content-Range: bytes */{total}\r\n");
    }
    if cors {
        buf.push_str("Access-Control-Allow-Origin: *\r\n");
    }
    buf.push_str("Content-Length: 0\r\n\r\n");
    socket.write_all(buf.as_bytes()).await
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedHttpUrl {
    is_https: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

impl ParsedHttpUrl {
    fn host_header(&self) -> String {
        let default_port = if self.is_https { 443 } else { 80 };
        let bracketed = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == default_port {
            bracketed
        } else {
            format!("{bracketed}:{}", self.port)
        }
    }

    fn same_origin(&self, other: &Self) -> bool {
        self.is_https == other.is_https && self.port == other.port && self.host.eq_ignore_ascii_case(&other.host)
    }

    fn to_url_string(&self) -> String {
        let scheme = if self.is_https { "https" } else { "http" };
        format!("{scheme}://{}{}", self.host_header(), self.path_and_query)
    }
}

fn parse_http_url(raw: &str) -> Option<ParsedHttpUrl> {
    let raw = raw.trim();
    if raw.is_empty() || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let raw = raw.split('#').next().unwrap_or(raw);
    let (scheme, rest) = raw.split_once("://")?;
    let is_https = if scheme.eq_ignore_ascii_case("http") {
        false
    } else if scheme.eq_ignore_ascii_case("https") {
        true
    } else {
        return None;
    };
    let (authority, path_and_query) = match rest.find(['/', '?']) {
        Some(idx) => {
            let tail = &rest[idx..];
            let pq = if tail.starts_with('/') { tail.to_owned() } else { format!("/{tail}") };
            (&rest[..idx], pq)
        }
        None => (rest, "/".to_owned()),
    };
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let default_port = if is_https { 443 } else { 80 };
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let host = &after_open[..close];
        let rem = &after_open[close + 1..];
        let port = if rem.is_empty() { default_port } else { rem.strip_prefix(':')?.parse::<u16>().ok()? };
        (host.to_owned(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        (h.to_owned(), p.parse::<u16>().ok()?)
    } else {
        (authority.to_owned(), default_port)
    };
    if host.is_empty() {
        return None;
    }
    Some(ParsedHttpUrl { is_https, host, port, path_and_query })
}

fn resolve_redirect(base: &ParsedHttpUrl, location: &str) -> Option<ParsedHttpUrl> {
    let loc = location.trim();
    if loc.is_empty() || loc.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let loc = loc.split('#').next().unwrap_or(loc);
    if loc.is_empty() {
        return None;
    }
    if loc.as_bytes().get(..7).is_some_and(|p| p.eq_ignore_ascii_case(b"http://"))
        || loc.as_bytes().get(..8).is_some_and(|p| p.eq_ignore_ascii_case(b"https://"))
    {
        return parse_http_url(loc);
    }
    if let Some(after_slashes) = loc.strip_prefix("//") {
        let scheme = if base.is_https { "https" } else { "http" };
        return parse_http_url(&format!("{scheme}://{after_slashes}"));
    }
    if let Some(colon) = loc.find(':') {
        let scheme = &loc[..colon];
        if !scheme.is_empty()
            && !scheme.contains(['/', '?'])
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            return None;
        }
    }
    let path_and_query = if loc.starts_with('/') {
        loc.to_owned()
    } else if loc.starts_with('?') {
        let base_path = base.path_and_query.split('?').next().unwrap_or("/");
        format!("{base_path}{loc}")
    } else {
        let base_path = base.path_and_query.split('?').next().unwrap_or("/");
        let dir = match base_path.rfind('/') {
            Some(i) => &base_path[..=i],
            None => "/",
        };
        format!("{dir}{loc}")
    };
    Some(ParsedHttpUrl { is_https: base.is_https, host: base.host.clone(), port: base.port, path_and_query })
}

fn ends_with_ascii_ci(s: &str, suffix: &str) -> bool {
    let sb = s.as_bytes();
    let suf = suffix.as_bytes();
    sb.len() >= suf.len() && sb[sb.len() - suf.len()..].eq_ignore_ascii_case(suf)
}

fn is_explicit_loopback_host(host: &str) -> bool {
    host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn is_non_public_hostname(host: &str) -> bool {
    let h = host.trim_end_matches('.');
    h.eq_ignore_ascii_case("localhost")
        || ends_with_ascii_ci(h, ".localhost")
        || ends_with_ascii_ci(h, ".local")
        || ends_with_ascii_ci(h, ".lan")
        || ends_with_ascii_ci(h, ".home")
        || ends_with_ascii_ci(h, ".internal")
        || h.eq_ignore_ascii_case("metadata.google.internal")
        || h.eq_ignore_ascii_case("metadata.goog")
        || h.eq_ignore_ascii_case("metadata")
        || h.eq_ignore_ascii_case("instance-data")
}

fn is_non_public_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || o[0] == 0
        || v4.is_broadcast()
        || v4.is_multicast()
        || (o[0] == 100 && (o[1] & 0xc0) == 64)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 192 && o[1] == 0 && o[2] == 2)
        || (o[0] == 198 && (o[1] & 0xfe) == 18)
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        || (o[0] == 203 && o[1] == 0 && o[2] == 113)
        || o[0] >= 240
}

fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_non_public_v4(v4),
        IpAddr::V6(v6) => {
            let segs = v6.segments();
            if segs[..5] == [0, 0, 0, 0, 0] && (segs[5] == 0xffff || (segs[5] == 0 && (segs[6] != 0 || segs[7] > 1))) {
                let v4 = Ipv4Addr::new((segs[6] >> 8) as u8, segs[6] as u8, (segs[7] >> 8) as u8, segs[7] as u8);
                return is_non_public_v4(v4);
            }
            if segs[..4] == [0, 0, 0, 0] && segs[4] == 0xffff && segs[5] == 0 {
                let v4 = Ipv4Addr::new((segs[6] >> 8) as u8, segs[6] as u8, (segs[7] >> 8) as u8, segs[7] as u8);
                return is_non_public_v4(v4);
            }
            if segs[0] == 0x0064 && segs[1] == 0xff9b {
                if segs[2..6] == [0, 0, 0, 0] {
                    let v4 = Ipv4Addr::new((segs[6] >> 8) as u8, segs[6] as u8, (segs[7] >> 8) as u8, segs[7] as u8);
                    return is_non_public_v4(v4);
                }
                if segs[2] == 1 {
                    return true;
                }
            }
            if segs[0] == 0x2002 {
                let v4 = Ipv4Addr::new((segs[1] >> 8) as u8, segs[1] as u8, (segs[2] >> 8) as u8, segs[2] as u8);
                return is_non_public_v4(v4);
            }
            if segs[0] == 0x2001 && segs[1] == 0x0000 {
                return true;
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (segs[0] & 0xfe00) == 0xfc00
                || (segs[0] & 0xffc0) == 0xfe80
                || (segs[0] & 0xffc0) == 0xfec0
                || (segs[0] == 0x2001 && segs[1] == 0x0db8)
        }
    }
}

fn validate_resolved_addrs(addrs: &[SocketAddr], allow_loopback: bool) -> io::Result<()> {
    if addrs.is_empty() {
        return Err(io::Error::new(io::ErrorKind::AddrNotAvailable, "upstream host resolved to no addresses"));
    }
    for sa in addrs {
        let ip = sa.ip();
        if is_non_public_ip(ip) && !(allow_loopback && ip.is_loopback()) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "blocked non-public upstream address"));
        }
    }
    Ok(())
}

async fn resolve_and_validate_http_target(target: &ParsedHttpUrl, allow_loopback: bool) -> io::Result<Vec<SocketAddr>> {
    if is_non_public_hostname(&target.host) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "blocked non-public upstream hostname"));
    }
    let addrs: Vec<SocketAddr> =
        tokio::time::timeout(UPSTREAM_CONNECT_TIMEOUT, tokio::net::lookup_host((target.host.as_str(), target.port)))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "upstream DNS lookup timed out"))??
            .collect();
    validate_resolved_addrs(&addrs, allow_loopback)?;
    Ok(addrs)
}

async fn validate_https_redirect_target(target: &ParsedHttpUrl) -> io::Result<()> {
    if is_non_public_hostname(&target.host) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "blocked non-public upstream hostname"));
    }
    if let Ok(ip) = target.host.parse::<IpAddr>() {
        if is_non_public_ip(ip) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "blocked non-public upstream IP"));
        }
        return Ok(());
    }
    if let Ok(Ok(addrs)) =
        tokio::time::timeout(Duration::from_secs(2), tokio::net::lookup_host((target.host.as_str(), target.port))).await
    {
        for sa in addrs {
            if is_non_public_ip(sa.ip()) {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "blocked non-public upstream address"));
            }
        }
    }
    Ok(())
}

struct UpstreamResponseHead {
    status: u16,
    reason: String,
    content_type: Option<String>,
    content_length: Option<u64>,
    content_range: Option<String>,
    accept_ranges: Option<String>,
    location: Option<String>,
    chunked: bool,
}

fn parse_upstream_response_head(raw: &[u8]) -> Option<UpstreamResponseHead> {
    let text = String::from_utf8_lossy(raw);
    let mut lines = text.split("\r\n");
    let status_line = lines.next()?;
    if status_line.chars().any(char::is_control) {
        return None;
    }
    let mut parts = status_line.splitn(3, ' ');
    let proto = parts.next()?;
    if !proto.starts_with("HTTP/1.") {
        return None;
    }
    let status = parts.next()?.parse::<u16>().ok()?;
    if !(100..=599).contains(&status) {
        return None;
    }
    let raw_reason = parts.next().unwrap_or("").trim();
    let reason = if raw_reason.is_empty() { default_reason(status).to_owned() } else { raw_reason.to_owned() };

    let mut content_type = None;
    let mut content_length = None;
    let mut content_range = None;
    let mut accept_ranges = None;
    let mut location = None;
    let mut chunked = false;

    for line in lines {
        if line.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0)) {
            return None;
        }
        let Some((name, val)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        let val = val.trim();
        if name.chars().any(char::is_control) || val.chars().any(char::is_control) {
            continue;
        }
        if name.eq_ignore_ascii_case("content-type") {
            content_type = Some(val.to_owned());
        } else if name.eq_ignore_ascii_case("content-length") {
            content_length = val.parse::<u64>().ok();
        } else if name.eq_ignore_ascii_case("content-range") {
            content_range = Some(val.to_owned());
        } else if name.eq_ignore_ascii_case("accept-ranges") {
            accept_ranges = Some(val.to_owned());
        } else if name.eq_ignore_ascii_case("location") {
            location = Some(val.to_owned());
        } else if name.eq_ignore_ascii_case("transfer-encoding")
            && val.split(',').any(|t| t.trim().eq_ignore_ascii_case("chunked"))
        {
            chunked = true;
        }
    }

    Some(UpstreamResponseHead {
        status,
        reason,
        content_type,
        content_length,
        content_range,
        accept_ranges,
        location,
        chunked,
    })
}

fn sanitize_upstream_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    const HOP_BY_HOP: &[&str] = &[
        "host",
        "connection",
        "content-length",
        "transfer-encoding",
        "keep-alive",
        "proxy-connection",
        "te",
        "trailer",
        "upgrade",
        "range",
    ];
    headers
        .iter()
        .filter_map(|(k, v)| {
            let k = k.trim();
            let v = v.trim();
            if k.is_empty()
                || k.chars().any(|c| c.is_control() || c.is_whitespace() || c == ':')
                || v.chars().any(char::is_control)
                || HOP_BY_HOP.iter().any(|h| k.eq_ignore_ascii_case(h))
            {
                return None;
            }
            Some((k.to_owned(), v.to_owned()))
        })
        .collect()
}

fn strip_sensitive_headers(headers: &mut Vec<(String, String)>) {
    headers.retain(|(k, _)| {
        !k.eq_ignore_ascii_case("authorization")
            && !k.eq_ignore_ascii_case("cookie")
            && !k.eq_ignore_ascii_case("proxy-authorization")
    });
}

fn generate_token() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(32);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    Ok(out)
}

fn eq_const_time(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn strip_const_time<'a>(target: &'a str, prefix: &str) -> Option<&'a str> {
    let head = target.as_bytes().get(..prefix.len())?;
    eq_const_time(head, prefix.as_bytes()).then(|| &target[prefix.len()..])
}

fn sanitize_filename(name: &str) -> Option<String> {
    let cleaned: String =
        name.trim().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')).take(64).collect();
    if cleaned.is_empty() || cleaned.contains("..") || cleaned.starts_with('.') {
        return None;
    }
    Some(cleaned)
}

fn default_filename(source: &RelaySource) -> String {
    match source {
        RelaySource::File { path, .. } => {
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                if let Some(clean) = sanitize_filename(&format!("media.{}", ext.to_ascii_lowercase())) {
                    return clean;
                }
            }
            "media".to_owned()
        }
        RelaySource::Remote { url, .. } => {
            let p = url.split(['?', '#']).next().unwrap_or("");
            if let Some((_, ext)) = p.rsplit_once('.') {
                if ext.len() <= 5 && ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return format!("media.{}", ext.to_ascii_lowercase());
                }
            }
            "media".to_owned()
        }
        RelaySource::Memory { content_type, .. } | RelaySource::Seekable { content_type, .. } => {
            if content_type.contains("mpegurl") {
                "playlist.m3u8".to_owned()
            } else if content_type.contains("mp4") {
                "media.mp4".to_owned()
            } else if content_type.contains("matroska") {
                "media.mkv".to_owned()
            } else {
                "media".to_owned()
            }
        }
    }
}

fn mime_for_path(path: &Path) -> &'static str {
    path.extension().and_then(|e| e.to_str()).map(mime_for_ext).unwrap_or("application/octet-stream")
}

fn mime_for_url(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or("");
    path.rsplit_once('.').map(|(_, ext)| mime_for_ext(ext)).unwrap_or("application/octet-stream")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hls::{codecs, ByteRange, InitMap, MasterPlaylist, MediaPlaylist, MediaSegment, VariantStream};
    use std::sync::atomic::AtomicUsize;

    async fn http_exchange(addr: SocketAddr, raw_req: &str) -> (String, Vec<u8>) {
        let mut sock = TcpStream::connect(addr).await.unwrap();
        sock.write_all(raw_req.as_bytes()).await.unwrap();
        let mut all = Vec::new();
        sock.read_to_end(&mut all).await.unwrap();
        let split = all.windows(4).position(|w| w == b"\r\n\r\n").expect("missing HTTP header terminator");
        (String::from_utf8_lossy(&all[..split]).into_owned(), all[split + 4..].to_vec())
    }

    fn path_from_url(url: &str) -> &str {
        let after_scheme = url.strip_prefix("http://").expect("http url");
        let slash = after_scheme.find('/').expect("path");
        &after_scheme[slash..]
    }

    #[tokio::test]
    async fn serves_local_file_with_ranges_head_and_keep_alive() {
        let dir = std::env::temp_dir().join(format!("polar-relay-test-{}", generate_token().unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("sample.mp4");
        let payload: Vec<u8> = (0..4096u32).map(|i| ((i * 31 + 7) % 251) as u8).collect();
        std::fs::write(&file_path, &payload).unwrap();

        let relay = MediaRelay::start().await.unwrap();
        let id = relay.register(RelaySource::File { path: file_path.clone(), content_type: None });
        let url = relay.loopback_url(id).unwrap();
        assert!(relay.owns(&url));
        assert!(url.ends_with("/media.mp4"));
        let path = path_from_url(&url);

        // Single keep-alive TCP connection: HEAD -> Range 206 -> Suffix Range 206 -> Full GET (close).
        let mut sock = TcpStream::connect(relay.loopback_addr()).await.unwrap();
        sock.write_all(format!("HEAD {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes()).await.unwrap();
        let mut hdr_buf = vec![0u8; 1024];
        let n = sock.read(&mut hdr_buf).await.unwrap();
        let head1 = std::str::from_utf8(&hdr_buf[..n]).unwrap();
        assert!(head1.starts_with("HTTP/1.1 200 OK"), "{head1}");
        assert!(head1.contains("Content-Type: video/mp4"), "{head1}");
        assert!(head1.contains("Content-Length: 4096"), "{head1}");
        assert!(head1.contains("Accept-Ranges: bytes"), "{head1}");
        assert!(head1.contains("Connection: keep-alive"), "{head1}");

        // Second request on same keep-alive socket: middle byte range.
        sock.write_all(format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=100-299\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut resp2 = Vec::new();
        let mut tmp = [0u8; 1024];
        loop {
            let k = sock.read(&mut tmp).await.unwrap();
            resp2.extend_from_slice(&tmp[..k]);
            if let Some(pos) = resp2.windows(4).position(|w| w == b"\r\n\r\n") {
                if resp2.len() >= pos + 4 + 200 {
                    break;
                }
            }
        }
        let split2 = resp2.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head2 = std::str::from_utf8(&resp2[..split2]).unwrap();
        assert!(head2.starts_with("HTTP/1.1 206 Partial Content"), "{head2}");
        assert!(head2.contains("Content-Range: bytes 100-299/4096"), "{head2}");
        assert_eq!(&resp2[split2 + 4..], &payload[100..300]);

        // Third request on same socket: suffix range with Connection: close.
        sock.write_all(
            format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=-64\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
        let mut resp3 = Vec::new();
        sock.read_to_end(&mut resp3).await.unwrap();
        let split3 = resp3.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head3 = std::str::from_utf8(&resp3[..split3]).unwrap();
        assert!(head3.starts_with("HTTP/1.1 206 Partial Content"), "{head3}");
        assert!(head3.contains("Content-Range: bytes 4032-4095/4096"), "{head3}");
        assert_eq!(&resp3[split3 + 4..], &payload[4032..]);

        // Out-of-bounds range -> 416.
        let (head416, _) = http_exchange(
            relay.loopback_addr(),
            &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=9000-\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(head416.starts_with("HTTP/1.1 416 Range Not Satisfiable"), "{head416}");
        assert!(head416.contains("Content-Range: bytes */4096"), "{head416}");

        // Wrong loopback token -> 404.
        let (head404, _) = http_exchange(
            relay.loopback_addr(),
            &format!("GET /badtoken/{id}/media.mp4 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(head404.starts_with("HTTP/1.1 404 Not Found"), "{head404}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn proxies_header_authenticated_remote_stream_without_leaking_headers_in_url() {
        let upstream_data: Vec<u8> = (0..2048u32).map(|i| (i % 251) as u8).collect();
        let expected_auth = "Bearer secret-upstream-token-42";
        let expected_cookie = "sid=opaque-cookie-99";
        let hits = Arc::new(AtomicUsize::new(0));

        // Spin up a real localhost upstream HTTP server requiring Authorization + Cookie headers.
        let up_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let up_addr = up_listener.local_addr().unwrap();
        let up_data_clone = upstream_data.clone();
        let hits_clone = hits.clone();
        let up_task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = up_listener.accept().await else { break };
                let data = up_data_clone.clone();
                let hits = hits_clone.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    hits.fetch_add(1, Ordering::SeqCst);
                    let is_head = req.starts_with("HEAD ");
                    let has_auth = req.contains(&format!("Authorization: {expected_auth}"));
                    let has_cookie = req.contains(&format!("Cookie: {expected_cookie}"));
                    if !has_auth || !has_cookie {
                        let _ = sock.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n").await;
                        return;
                    }
                    let range_val =
                        req.lines().find_map(|l| l.strip_prefix("Range: ").or_else(|| l.strip_prefix("range: ")));
                    if let Some(r) = range_val {
                        let (s, e) = match parse_range(r.trim()).and_then(|spec| span(Some(spec), data.len() as u64)) {
                            Some(x) => x,
                            None => {
                                let _ = sock
                                    .write_all(b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\n\r\n")
                                    .await;
                                return;
                            }
                        };
                        let len = e - s;
                        let head = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nContent-Length: {len}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {s}-{}/{}\r\n\r\n",
                            e - 1,
                            data.len()
                        );
                        let _ = sock.write_all(head.as_bytes()).await;
                        if !is_head {
                            let _ = sock.write_all(&data[s as usize..e as usize]).await;
                        }
                    } else {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n\r\n",
                            data.len()
                        );
                        let _ = sock.write_all(head.as_bytes()).await;
                        if !is_head {
                            let _ = sock.write_all(&data).await;
                        }
                    }
                });
            }
        });

        let relay = MediaRelay::start().await.unwrap();
        let id = relay.register(RelaySource::Remote {
            url: format!("http://{up_addr}/protected/movie.mkv"),
            headers: vec![
                ("Authorization".into(), expected_auth.into()),
                ("Cookie".into(), expected_cookie.into()),
                ("Host".into(), "evil.invalid".into()),      // must be stripped
                ("X-Bad\r\nInjected".into(), "nope".into()), // must be stripped
            ],
            content_type: None,
        });
        let relay_url = relay.loopback_url(id).unwrap();
        assert!(!relay_url.contains(expected_auth), "sensitive auth must never appear in relay URL");
        assert!(!relay_url.contains(expected_cookie), "sensitive cookie must never appear in relay URL");

        let path = path_from_url(&relay_url);

        // Range GET through relay -> upstream receives Authorization & Cookie and returns 206.
        let (head, body) = http_exchange(
            relay.loopback_addr(),
            &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=256-511\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 206 Partial Content"), "{head}");
        assert!(head.contains("Content-Type: video/x-matroska"), "{head}");
        assert!(head.contains("Content-Range: bytes 256-511/2048"), "{head}");
        assert_eq!(body, &upstream_data[256..512]);

        // HEAD through relay -> 200 OK with full Content-Length and empty body.
        let (head_only, empty_body) = http_exchange(
            relay.loopback_addr(),
            &format!("HEAD {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(head_only.starts_with("HTTP/1.1 200 OK"), "{head_only}");
        assert!(head_only.contains("Content-Length: 2048"), "{head_only}");
        assert!(empty_body.is_empty());
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        up_task.abort();
    }

    #[tokio::test]
    async fn lan_grant_is_opt_in_scoped_revocable_and_ttl_expiring() {
        let relay = MediaRelay::start_with_lan_bind(None, IpAddr::V4(Ipv4Addr::LOCALHOST)).await.unwrap();
        assert!(relay.lan_addr().is_none(), "LAN listener must stay closed until lan_grant() is called");

        let id1 = relay.register(RelaySource::Memory {
            data: Bytes::from_static(b"media-one-payload"),
            content_type: "video/mp4".into(),
        });
        let id2 = relay.register(RelaySource::Memory {
            data: Bytes::from_static(b"media-two-secret"),
            content_type: "video/mp4".into(),
        });

        let grant1 = relay.lan_grant(id1, Duration::from_secs(30)).await.unwrap();
        let lan_addr = relay.lan_addr().expect("LAN listener should now be bound");
        assert_eq!(grant1.port, lan_addr.port());
        assert_eq!(relay.active_lan_grants(), 1);

        // Valid LAN token serves ONLY media 1, with CORS headers for Chromecast receiver.
        let (head, body) =
            http_exchange(lan_addr, &format!("GET {} HTTP/1.1\r\nHost: lan\r\nConnection: close\r\n\r\n", grant1.path))
                .await;
        assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
        assert!(head.contains("Access-Control-Allow-Origin: *"), "{head}");
        assert_eq!(body, b"media-one-payload");

        // OPTIONS preflight succeeds on valid LAN grant.
        let (opt_head, _) = http_exchange(
            lan_addr,
            &format!("OPTIONS {} HTTP/1.1\r\nHost: lan\r\nConnection: close\r\n\r\n", grant1.path),
        )
        .await;
        assert!(opt_head.starts_with("HTTP/1.1 204 No Content"), "{opt_head}");

        // Loopback token path is rejected on the LAN listener!
        let loopback_path = path_from_url(&relay.loopback_url(id2).unwrap()).to_owned();
        let (rejected_head, _) =
            http_exchange(lan_addr, &format!("GET {loopback_path} HTTP/1.1\r\nHost: lan\r\nConnection: close\r\n\r\n"))
                .await;
        assert!(rejected_head.starts_with("HTTP/1.1 403 Forbidden"), "{rejected_head}");

        // Explicit revocation immediately blocks further LAN access.
        assert!(relay.revoke(&grant1.token));
        assert!(!relay.revoke(&grant1.token));
        let (revoked_head, _) =
            http_exchange(lan_addr, &format!("GET {} HTTP/1.1\r\nHost: lan\r\nConnection: close\r\n\r\n", grant1.path))
                .await;
        assert!(revoked_head.starts_with("HTTP/1.1 403 Forbidden"), "{revoked_head}");

        // Short TTL grant expires automatically.
        let short_grant = relay.lan_grant(id2, Duration::from_millis(40)).await.unwrap();
        let (ok_head, ok_body) = http_exchange(
            lan_addr,
            &format!("GET {} HTTP/1.1\r\nHost: lan\r\nConnection: close\r\n\r\n", short_grant.path),
        )
        .await;
        assert!(ok_head.starts_with("HTTP/1.1 200 OK"), "{ok_head}");
        assert_eq!(ok_body, b"media-two-secret");

        tokio::time::sleep(Duration::from_millis(70)).await;
        assert!(short_grant.is_expired());
        let (exp_head, _) = http_exchange(
            lan_addr,
            &format!("GET {} HTTP/1.1\r\nHost: lan\r\nConnection: close\r\n\r\n", short_grant.path),
        )
        .await;
        assert!(exp_head.starts_with("HTTP/1.1 403 Forbidden"), "{exp_head}");
        assert_eq!(relay.active_lan_grants(), 0);
    }

    #[tokio::test]
    async fn serves_hls_playlists_and_fmp4_byteranges_over_loopback() {
        let relay = MediaRelay::start().await.unwrap();
        let fmp4_bytes: Vec<u8> = (0..1024u32).map(|i| (i % 251) as u8).collect();
        let stream_id = relay.register_with_name(
            RelaySource::Memory { data: Bytes::from(fmp4_bytes.clone()), content_type: "video/mp4".into() },
            Some("stream.mp4"),
        );
        let stream_url = relay.loopback_url(stream_id).unwrap();

        let media = MediaPlaylist::vod(
            InitMap::new(&stream_url, Some(ByteRange::new(0, 128))),
            vec![MediaSegment::new(&stream_url, 4.0, Some(ByteRange::new(128, 896)))],
        );
        let master = MasterPlaylist::new(vec![VariantStream::dolby_vision_p8_1(
            "media.m3u8",
            20_000_000,
            (3840, 2160),
            23.976,
            Some(codecs::EAC3),
        )]);
        let desc = HlsDescriptor::new(master, media);
        let (master_id, media_id) = relay.register_hls(&desc);

        let master_path = path_from_url(&relay.loopback_url(master_id).unwrap()).to_owned();
        let (m_head, m_body) = http_exchange(
            relay.loopback_addr(),
            &format!("GET {master_path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(m_head.starts_with("HTTP/1.1 200 OK"), "{m_head}");
        assert!(m_head.contains("Content-Type: application/vnd.apple.mpegurl"), "{m_head}");
        let m_text = String::from_utf8(m_body).unwrap();
        assert!(m_text.contains("#EXT-X-VERSION:7"));
        assert!(m_text.contains("VIDEO-RANGE=PQ"));

        let media_path = path_from_url(&relay.loopback_url(media_id).unwrap()).to_owned();
        let (_, p_body) = http_exchange(
            relay.loopback_addr(),
            &format!("GET {media_path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        )
        .await;
        let p_text = String::from_utf8(p_body).unwrap();
        assert!(p_text.contains("BYTERANGE=\"128@0\""));
        assert!(p_text.contains("#EXT-X-BYTERANGE:896@128"));

        // Fetch init segment byte range directly from stream URL.
        let stream_path = path_from_url(&stream_url);
        let (init_head, init_body) = http_exchange(
            relay.loopback_addr(),
            &format!(
                "GET {stream_path} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=0-127\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(init_head.starts_with("HTTP/1.1 206 Partial Content"), "{init_head}");
        assert_eq!(init_body, &fmp4_bytes[..128]);
    }

    #[test]
    fn parses_http_urls_and_strips_auth_on_cross_origin_redirects() {
        let a = parse_http_url("http://media.example.com:8080/video.mp4?k=1").unwrap();
        assert_eq!(
            (a.is_https, a.host.as_str(), a.port, a.path_and_query.as_str()),
            (false, "media.example.com", 8080, "/video.mp4?k=1")
        );
        assert_eq!(a.host_header(), "media.example.com:8080");

        let v6 = parse_http_url("http://[::1]:9000/stream").unwrap();
        assert_eq!((v6.host.as_str(), v6.port), ("::1", 9000));
        assert_eq!(v6.host_header(), "[::1]:9000");

        assert!(parse_http_url("file:///etc/passwd").is_none());
        assert!(parse_http_url("http://user:pass@example.com/a").is_none());

        let same = resolve_redirect(&a, "/other.mp4").unwrap();
        assert!(a.same_origin(&same));
        let cross = resolve_redirect(&a, "http://cdn.other.example/other.mp4").unwrap();
        assert!(!a.same_origin(&cross));

        let mut hdrs = vec![
            ("Authorization".into(), "Bearer tok".into()),
            ("Cookie".into(), "s=1".into()),
            ("User-Agent".into(), "Polarity".into()),
        ];
        strip_sensitive_headers(&mut hdrs);
        assert_eq!(hdrs, vec![("User-Agent".into(), "Polarity".into())]);
    }

    #[tokio::test]
    async fn proxies_chunked_upstream_and_handles_redirects_and_pluggable_https() {
        // 1. Chunked upstream server.
        let chunk_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let chunk_addr = chunk_listener.local_addr().unwrap();
        let chunk_task = tokio::spawn(async move {
            let Ok((mut sock, _)) = chunk_listener.accept().await else { return };
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
            let _ = sock.write_all(resp.as_bytes()).await;
        });

        // 2. Redirecting upstream (server A -> server B on different port = cross-origin, must strip Authorization!).
        let target_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let target_addr = target_listener.local_addr().unwrap();
        let target_saw_auth = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let target_saw_auth_clone = target_saw_auth.clone();
        let target_task = tokio::spawn(async move {
            let Ok((mut sock, _)) = target_listener.accept().await else { return };
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.to_ascii_lowercase().contains("authorization:") {
                target_saw_auth_clone.store(true, Ordering::SeqCst);
            }
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 10\r\n\r\nredirected")
                .await;
        });

        let redir_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let redir_addr = redir_listener.local_addr().unwrap();
        let redir_task = tokio::spawn(async move {
            let Ok((mut sock, _)) = redir_listener.accept().await else { return };
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let resp =
                format!("HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/final.mp4\r\nContent-Length: 0\r\n\r\n");
            let _ = sock.write_all(resp.as_bytes()).await;
        });

        // 3. Pluggable UpstreamClient for `https://`.
        struct MockHttpsClient;
        impl UpstreamClient for MockHttpsClient {
            fn send(&self, req: UpstreamRequest) -> Pin<Box<dyn Future<Output = io::Result<UpstreamResponse>> + Send>> {
                Box::pin(async move {
                    assert!(req.url.starts_with("https://"));
                    assert!(req.headers.iter().any(|(k, v)| k == "Authorization" && v == "Bearer https-tok"));
                    let data = b"https-range-body".to_vec();
                    Ok(UpstreamResponse {
                        status: 206,
                        reason: "Partial Content".into(),
                        content_type: Some("video/mp4".into()),
                        content_length: Some(data.len() as u64),
                        content_range: Some("bytes 0-15/16".into()),
                        accept_ranges: Some("bytes".into()),
                        body: Box::new(io::Cursor::new(data)),
                    })
                })
            }
        }

        let relay = MediaRelay::start_with_upstream(Arc::new(MockHttpsClient)).await.unwrap();
        let chunk_id = relay.register(RelaySource::Remote {
            url: format!("http://{chunk_addr}/live.ts"),
            headers: vec![],
            content_type: None,
        });
        let (c_head, c_body) = http_exchange(
            relay.loopback_addr(),
            &format!(
                "GET {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                path_from_url(&relay.loopback_url(chunk_id).unwrap())
            ),
        )
        .await;
        assert!(c_head.starts_with("HTTP/1.1 200 OK"), "{c_head}");
        assert_eq!(c_body, b"hello world");

        let redir_id = relay.register(RelaySource::Remote {
            url: format!("http://{redir_addr}/start.mp4"),
            headers: vec![("Authorization".into(), "Bearer only-for-origin-a".into())],
            content_type: None,
        });
        let (r_head, r_body) = http_exchange(
            relay.loopback_addr(),
            &format!(
                "GET {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                path_from_url(&relay.loopback_url(redir_id).unwrap())
            ),
        )
        .await;
        assert!(r_head.starts_with("HTTP/1.1 200 OK"), "{r_head}");
        assert_eq!(r_body, b"redirected");
        assert!(!target_saw_auth.load(Ordering::SeqCst), "Authorization must be stripped on cross-origin redirect");

        let https_id = relay.register(RelaySource::Remote {
            url: "https://cdn.example.com/private.mp4".into(),
            headers: vec![("Authorization".into(), "Bearer https-tok".into())],
            content_type: None,
        });
        let (h_head, h_body) = http_exchange(
            relay.loopback_addr(),
            &format!(
                "GET {} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=0-15\r\nConnection: close\r\n\r\n",
                path_from_url(&relay.loopback_url(https_id).unwrap())
            ),
        )
        .await;
        assert!(h_head.starts_with("HTTP/1.1 206 Partial Content"), "{h_head}");
        assert_eq!(h_body, b"https-range-body");

        // Without an UpstreamClient, https:// cleanly returns 502 Bad Gateway.
        let plain_relay = MediaRelay::start().await.unwrap();
        let no_tls_id = plain_relay.register(RelaySource::Remote {
            url: "https://cdn.example.com/private.mp4".into(),
            headers: vec![],
            content_type: None,
        });
        let (err_head, _) = http_exchange(
            plain_relay.loopback_addr(),
            &format!(
                "GET {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                path_from_url(&plain_relay.loopback_url(no_tls_id).unwrap())
            ),
        )
        .await;
        assert!(err_head.starts_with("HTTP/1.1 502 Bad Gateway"), "{err_head}");

        chunk_task.abort();
        target_task.abort();
        redir_task.abort();
    }

    #[tokio::test]
    async fn seekable_source_and_unregister_revokes_lan_grants() {
        struct MemFiles(Vec<u8>);
        impl Files for MemFiles {
            fn open(&self, id: u64) -> crate::serve::OpenFuture {
                let data = self.0.clone();
                Box::pin(async move {
                    (id == 9).then(|| crate::serve::Opened {
                        len: data.len() as u64,
                        body: Box::new(io::Cursor::new(data)),
                        cancel: None,
                    })
                })
            }
            fn len(&self, id: u64) -> Option<u64> {
                (id == 9).then_some(self.0.len() as u64)
            }
        }

        let data: Vec<u8> = (0..512u32).map(|i| (i % 251) as u8).collect();
        let relay = MediaRelay::start_with_lan_bind(None, IpAddr::V4(Ipv4Addr::LOCALHOST)).await.unwrap();
        let id = relay.register(RelaySource::Seekable {
            files: Arc::new(MemFiles(data.clone())),
            file_id: 9,
            content_type: "video/x-matroska".into(),
        });

        let grant = relay.lan_grant(id, Duration::from_secs(30)).await.unwrap();
        let lan_addr = relay.lan_addr().unwrap();

        let (head, body) = http_exchange(
            lan_addr,
            &format!("GET {} HTTP/1.1\r\nHost: lan\r\nRange: bytes=64-127\r\nConnection: close\r\n\r\n", grant.path),
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 206 Partial Content"), "{head}");
        assert!(head.contains("Content-Range: bytes 64-127/512"), "{head}");
        assert_eq!(body, &data[64..128]);

        // Unregistering immediately revokes all LAN grants for `id`.
        assert!(relay.unregister(id));
        assert_eq!(relay.active_lan_grants(), 0);
        let (after_head, _) =
            http_exchange(lan_addr, &format!("GET {} HTTP/1.1\r\nHost: lan\r\nConnection: close\r\n\r\n", grant.path))
                .await;
        assert!(after_head.starts_with("HTTP/1.1 403 Forbidden"), "{after_head}");
    }

    #[tokio::test]
    async fn http_to_https_redirect_hands_off_to_upstream_client_and_strips_auth() {
        let redir_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let redir_addr = redir_listener.local_addr().unwrap();
        let redir_task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = redir_listener.accept().await else { break };
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = sock.read(&mut buf).await;
                    let resp = "HTTP/1.1 302 Found\r\nLocation: https://cdn.example.invalid/final.mp4\r\nContent-Length: 0\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        struct CaptureHttpsClient {
            seen_url: Arc<Mutex<Option<String>>>,
            seen_headers: Arc<Mutex<Vec<(String, String)>>>,
        }
        impl UpstreamClient for CaptureHttpsClient {
            fn send(&self, req: UpstreamRequest) -> Pin<Box<dyn Future<Output = io::Result<UpstreamResponse>> + Send>> {
                *self.seen_url.lock().unwrap() = Some(req.url);
                *self.seen_headers.lock().unwrap() = req.headers;
                Box::pin(async move {
                    let body = b"https-redirect-ok".to_vec();
                    Ok(UpstreamResponse {
                        status: 200,
                        reason: "OK".into(),
                        content_type: Some("video/mp4".into()),
                        content_length: Some(body.len() as u64),
                        content_range: None,
                        accept_ranges: Some("bytes".into()),
                        body: Box::new(io::Cursor::new(body)),
                    })
                })
            }
        }

        let seen_url = Arc::new(Mutex::new(None));
        let seen_headers = Arc::new(Mutex::new(Vec::new()));
        let relay = MediaRelay::start_with_upstream(Arc::new(CaptureHttpsClient {
            seen_url: seen_url.clone(),
            seen_headers: seen_headers.clone(),
        }))
        .await
        .unwrap();

        let id = relay.register(RelaySource::Remote {
            url: format!("http://{redir_addr}/start.mp4"),
            headers: vec![
                ("Authorization".into(), "Bearer secret-origin-a".into()),
                ("Cookie".into(), "sid=abc".into()),
                ("User-Agent".into(), "Polarity".into()),
            ],
            content_type: None,
        });
        let (head, body) = http_exchange(
            relay.loopback_addr(),
            &format!(
                "GET {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                path_from_url(&relay.loopback_url(id).unwrap())
            ),
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
        assert_eq!(body, b"https-redirect-ok");
        assert_eq!(seen_url.lock().unwrap().as_deref(), Some("https://cdn.example.invalid/final.mp4"));
        {
            let hdrs = seen_headers.lock().unwrap();
            assert!(!hdrs.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")));
            assert!(!hdrs.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie")));
            assert!(hdrs.iter().any(|(k, v)| k == "User-Agent" && v == "Polarity"));
        }

        // Without an UpstreamClient, HTTP -> HTTPS redirect cleanly returns 502 (never a broken 302).
        let plain_relay = MediaRelay::start().await.unwrap();
        let pid = plain_relay.register(RelaySource::Remote {
            url: format!("http://{redir_addr}/start.mp4"),
            headers: vec![],
            content_type: None,
        });
        let (err_head, _) = http_exchange(
            plain_relay.loopback_addr(),
            &format!(
                "GET {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                path_from_url(&plain_relay.loopback_url(pid).unwrap())
            ),
        )
        .await;
        assert!(err_head.starts_with("HTTP/1.1 502 Bad Gateway"), "{err_head}");

        redir_task.abort();
    }

    #[tokio::test]
    async fn register_hls_routes_relative_media_playlist_and_shutdown_blocks_lan_grant() {
        let relay = MediaRelay::start_with_lan_bind(None, IpAddr::V4(Ipv4Addr::LOCALHOST)).await.unwrap();
        let media = MediaPlaylist::vod(
            InitMap::new("http://127.0.0.1:9999/init.mp4", Some(ByteRange::new(0, 64))),
            vec![MediaSegment::new("http://127.0.0.1:9999/seg.mp4", 4.0, Some(ByteRange::new(64, 128)))],
        );
        let master = MasterPlaylist::new(vec![VariantStream::dolby_vision_p8_1(
            "media.m3u8",
            20_000_000,
            (3840, 2160),
            23.976,
            Some(codecs::EAC3),
        )]);
        let desc = HlsDescriptor::new(master, media);
        let (master_id, _media_id) = relay.register_hls(&desc);

        // Resolving relative "media.m3u8" against master_url hits `/<token>/<master_id>/media.m3u8`.
        let master_url = relay.loopback_url(master_id).unwrap();
        let relative_media_path = path_from_url(&master_url).replace("master.m3u8", "media.m3u8");
        let (head, body) = http_exchange(
            relay.loopback_addr(),
            &format!("GET {relative_media_path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
        let text = String::from_utf8(body).unwrap();
        assert!(text.contains("#EXT-X-BYTERANGE:128@64"), "expected media playlist, got:\n{text}");
        assert!(!text.contains("#EXT-X-STREAM-INF"), "must not recursively return master playlist");

        // Relative "media.m3u8" also works via a LAN grant for master_id.
        let grant = relay.lan_grant(master_id, Duration::from_secs(30)).await.unwrap();
        let lan_media_path = grant.path.replace("master.m3u8", "media.m3u8");
        let (l_head, l_body) = http_exchange(
            relay.lan_addr().unwrap(),
            &format!("GET {lan_media_path} HTTP/1.1\r\nHost: lan\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(l_head.starts_with("HTTP/1.1 200 OK"), "{l_head}");
        assert!(String::from_utf8(l_body).unwrap().contains("#EXT-X-BYTERANGE:128@64"));

        // After shutdown(), lan_grant() must fail and leave no LAN listener or grants.
        let relay2 = MediaRelay::start_with_lan_bind(None, IpAddr::V4(Ipv4Addr::LOCALHOST)).await.unwrap();
        let id =
            relay2.register(RelaySource::Memory { data: Bytes::from_static(b"ok"), content_type: "video/mp4".into() });
        relay2.shutdown();
        assert!(relay2.lan_grant(id, Duration::from_secs(30)).await.is_err());
        assert!(relay2.lan_addr().is_none());
        assert_eq!(relay2.active_lan_grants(), 0);
    }

    #[tokio::test]
    async fn seekable_cancel_signal_aborts_parked_relay_transfer() {
        use std::task::{Context, Poll};
        struct PendingBody(Arc<AtomicBool>);
        impl Drop for PendingBody {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        impl AsyncRead for PendingBody {
            fn poll_read(
                self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
                _buf: &mut tokio::io::ReadBuf<'_>,
            ) -> Poll<io::Result<()>> {
                Poll::Pending
            }
        }
        impl tokio::io::AsyncSeek for PendingBody {
            fn start_seek(self: Pin<&mut Self>, _pos: io::SeekFrom) -> io::Result<()> {
                Ok(())
            }
            fn poll_complete(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<u64>> {
                Poll::Ready(Ok(0))
            }
        }
        struct StalledFiles {
            dropped: Arc<AtomicBool>,
            cancel: CancelSignal,
        }
        impl Files for StalledFiles {
            fn open(&self, id: u64) -> crate::serve::OpenFuture {
                let dropped = self.dropped.clone();
                let cancel = self.cancel.clone();
                Box::pin(async move {
                    (id == 1).then(|| crate::serve::Opened {
                        len: 4096,
                        body: Box::new(PendingBody(dropped)),
                        cancel: Some(cancel),
                    })
                })
            }
        }

        let dropped = Arc::new(AtomicBool::new(false));
        let cancel = CancelSignal::new();
        let relay = MediaRelay::start().await.unwrap();
        let id = relay.register(RelaySource::Seekable {
            files: Arc::new(StalledFiles { dropped: dropped.clone(), cancel: cancel.clone() }),
            file_id: 1,
            content_type: "video/x-matroska".into(),
        });
        let path = path_from_url(&relay.loopback_url(id).unwrap()).to_owned();

        let mut sock = TcpStream::connect(relay.loopback_addr()).await.unwrap();
        sock.write_all(format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes()).await.unwrap();
        let mut hdr = [0u8; 256];
        let n = sock.read(&mut hdr).await.unwrap();
        assert!(std::str::from_utf8(&hdr[..n]).unwrap().starts_with("HTTP/1.1 200"));
        assert!(!dropped.load(Ordering::SeqCst));

        cancel.cancel();
        let mut eof = [0u8; 32];
        let res = tokio::time::timeout(Duration::from_millis(500), sock.read(&mut eof)).await;
        assert!(matches!(res, Ok(Ok(0))), "expected EOF on relay cancel, got {res:?}");
        assert!(dropped.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn remote_retries_transient_503_resumes_mid_stream_drop_and_preserves_accept_ranges() {
        let payload: Vec<u8> = (0..(128 * 1024)).map(|i| (i % 251) as u8).collect();

        // 1. Upstream drops after 32 KiB on first GET, then serves Range resume cleanly; first attempt returns 503.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let data_srv = payload.clone();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else { return };
                let hits_srv = hits_srv.clone();
                let data_srv = data_srv.clone();
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 2048];
                    let n = s.read(&mut req_buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let call = hits_srv.fetch_add(1, Ordering::SeqCst);
                    if call == 0 {
                        let _ = s
                            .write_all(
                                b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                        return;
                    }
                    if let Some(range_line) = req.lines().find(|l| l.to_ascii_lowercase().starts_with("range:")) {
                        let spec = range_line.split_once(':').unwrap().1.trim();
                        let (s_str, e_str) = spec.strip_prefix("bytes=").unwrap().split_once('-').unwrap();
                        let start: usize = s_str.parse().unwrap();
                        let end: usize = e_str.parse().unwrap();
                        let slice = &data_srv[start..=end];
                        let head = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            slice.len(),
                            data_srv.len()
                        );
                        let _ = s.write_all(head.as_bytes()).await;
                        let _ = s.write_all(slice).await;
                    } else {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            data_srv.len()
                        );
                        let _ = s.write_all(head.as_bytes()).await;
                        // Drop TCP mid-body after 32 KiB!
                        let _ = s.write_all(&data_srv[..32 * 1024]).await;
                    }
                });
            }
        });

        let relay = MediaRelay::start().await.unwrap();
        let id = relay.register(RelaySource::Remote {
            url: format!("http://{addr}/movie.mp4"),
            headers: vec![],
            content_type: None,
        });
        let (head, body) = http_exchange(
            relay.loopback_addr(),
            &format!(
                "GET {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                path_from_url(&relay.loopback_url(id).unwrap())
            ),
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
        assert_eq!(body.len(), payload.len(), "relay must seamlessly range-resume dropped upstream");
        assert_eq!(body, payload);
        assert_eq!(hits.load(Ordering::SeqCst), 3, "expected 503 retry + dropped 200 + 206 resume");

        // 2. Upstream without Accept-Ranges header must NOT have Accept-Ranges: bytes fabricated.
        let no_range_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let no_range_addr = no_range_listener.local_addr().unwrap();
        let no_range_srv = tokio::spawn(async move {
            let Ok((mut s, _)) = no_range_listener.accept().await else { return };
            let mut req_buf = [0u8; 1024];
            let _ = s.read(&mut req_buf).await;
            let _ = s
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 4\r\nConnection: close\r\n\r\ntest",
                )
                .await;
        });
        let nr_id = relay.register(RelaySource::Remote {
            url: format!("http://{no_range_addr}/noranges.mp4"),
            headers: vec![],
            content_type: None,
        });
        let (nr_head, nr_body) = http_exchange(
            relay.loopback_addr(),
            &format!(
                "GET {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                path_from_url(&relay.loopback_url(nr_id).unwrap())
            ),
        )
        .await;
        assert!(nr_head.starts_with("HTTP/1.1 200 OK"), "{nr_head}");
        assert!(
            !nr_head.to_ascii_lowercase().contains("accept-ranges"),
            "must not fabricate Accept-Ranges:\n{nr_head}"
        );
        assert_eq!(nr_body, b"test");

        srv.abort();
        no_range_srv.abort();
    }

    #[test]
    fn parses_fragments_case_insensitive_redirects_non_ascii_content_range_and_ssrf_ips() {
        // MEDIA-2: `#fragment` stripped in parse_http_url and resolve_redirect; case-insensitive schemes.
        let with_frag = parse_http_url("http://media.example.com:8080/video.mp4?k=1#t=42").unwrap();
        assert_eq!(with_frag.path_and_query, "/video.mp4?k=1");
        let port_frag = parse_http_url("http://media.example.com:8080#section").unwrap();
        assert_eq!(
            (port_frag.host.as_str(), port_frag.port, port_frag.path_and_query.as_str()),
            ("media.example.com", 8080, "/")
        );
        let upper_redir = resolve_redirect(&with_frag, "HTTPS://CDN.EXAMPLE.COM/new.mp4?x=1#frag").unwrap();
        assert!(upper_redir.is_https);
        assert_eq!(upper_redir.host, "CDN.EXAMPLE.COM");
        assert_eq!(upper_redir.path_and_query, "/new.mp4?x=1");
        let rel_frag = resolve_redirect(&with_frag, "/next.mp4#frag").unwrap();
        assert_eq!(rel_frag.path_and_query, "/next.mp4");
        assert!(resolve_redirect(&with_frag, "file:///etc/passwd").is_none());
        assert!(resolve_redirect(&with_frag, "ftp://example.com/a").is_none());

        // MEDIA-2: IP & hostname SSRF classification.
        for blocked in [
            "127.0.0.1",
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.100.100.200",
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "fe80::1",
            "fc00::1",
            "fd00:ec2::254",
            "64:ff9b::127.0.0.1",
            "2002:7f00:0001::1",
            "2001::1",
        ] {
            let ip: IpAddr = blocked.parse().unwrap();
            assert!(is_non_public_ip(ip), "{blocked} must be non-public");
            assert!(
                validate_resolved_addrs(&[SocketAddr::new(ip, 80)], false).is_err(),
                "{blocked} must fail public validation"
            );
        }
        for allowed in ["93.184.216.34", "2606:2800:220:1:248:1893:25c8:1946"] {
            let ip: IpAddr = allowed.parse().unwrap();
            assert!(!is_non_public_ip(ip), "{allowed} must be public");
            assert!(validate_resolved_addrs(&[SocketAddr::new(ip, 80)], false).is_ok());
        }
        for bad_host in [
            "localhost",
            "LOCALHOST.",
            "sub.localhost",
            "nas.local",
            "box.lan",
            "metadata.google.internal",
            "metadata.goog",
        ] {
            assert!(is_non_public_hostname(bad_host), "{bad_host} must be rejected");
        }

        // MEDIA-3: Non-ASCII / U+FFFD at byte index 6 must not panic.
        assert_eq!(parse_content_range_bounds("aaaaa\u{FFFD}"), None);
        assert_eq!(parse_content_range_bounds("aaaaaé"), None);
        assert_eq!(parse_content_range_bounds("BYTES 10-20/100"), Some((10, 20)));

        // MEDIA-4: Status bounds and CR/LF control-char rejection.
        assert!(parse_upstream_response_head(b"HTTP/1.1 99 TooLow\r\nContent-Length: 0").is_none());
        assert!(parse_upstream_response_head(b"HTTP/1.1 600 TooHigh\r\nContent-Length: 0").is_none());
        assert!(parse_upstream_response_head(b"HTTP/1.1 200 OK\nX-Injected: evil\r\nContent-Length: 5").is_none());
        assert!(parse_upstream_response_head(b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\nX-Evil: 1").is_none());
        let ok = parse_upstream_response_head(b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4").unwrap();
        assert_eq!((ok.status, ok.reason.as_str()), (200, "OK"));
    }

    #[tokio::test]
    async fn blocks_ssrf_redirects_handles_non_ascii_content_range_and_sanitizes_proxied_headers() {
        // 1. Non-local source (allow_loopback = false) redirecting to 127.0.0.1 must fail with
        //    PermissionDenied and never connect to the internal loopback target.
        let secret_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let secret_addr = secret_listener.local_addr().unwrap();
        let secret_hits = Arc::new(AtomicUsize::new(0));
        let secret_hits_srv = secret_hits.clone();
        let secret_task = tokio::spawn(async move {
            while let Ok((mut s, _)) = secret_listener.accept().await {
                secret_hits_srv.fetch_add(1, Ordering::SeqCst);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nSECRET").await;
            }
        });
        let dummy_client = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let dummy_addr = dummy_client.local_addr().unwrap();
        let (peer_sock, _) = tokio::join!(TcpStream::connect(dummy_addr), dummy_client.accept());
        let peer_sock = peer_sock.unwrap();
        let err = open_http_with_retries(
            &peer_sock,
            parse_http_url(&format!("http://{secret_addr}/secret")).unwrap(),
            vec![],
            "GET",
            None,
            false,
            &TransferCancel::new(),
        )
        .await
        .err()
        .expect("public source must not connect to loopback");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(secret_hits.load(Ordering::SeqCst), 0);

        // 2. Upstream redirecting to IMDS (169.254.169.254) or private LAN or HTTPS loopback returns 502.
        let redir_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let redir_addr = redir_listener.local_addr().unwrap();
        let redir_task = tokio::spawn(async move {
            let targets = [
                "http://169.254.169.254/latest/meta-data/",
                "HTTP://192.168.1.1/admin",
                "HTTPS://127.0.0.1:443/secret",
            ];
            for loc in targets {
                let Ok((mut s, _)) = redir_listener.accept().await else { break };
                let mut b = [0u8; 1024];
                let _ = s.read(&mut b).await;
                let resp = format!("HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\n\r\n");
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });

        let relay = MediaRelay::start().await.unwrap();
        let redir_id = relay.register(RelaySource::Remote {
            url: format!("http://{redir_addr}/start.mp4"),
            headers: vec![],
            content_type: None,
        });
        let redir_path = path_from_url(&relay.loopback_url(redir_id).unwrap()).to_owned();
        for _ in 0..3 {
            let (head, _) = http_exchange(
                relay.loopback_addr(),
                &format!("GET {redir_path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
            )
            .await;
            assert!(head.starts_with("HTTP/1.1 502 Bad Gateway"), "{head}");
        }

        // 3. MEDIA-3 & MEDIA-4 over raw TCP upstream:
        //    Hit 0: 206 with non-ASCII Content-Range `aaaaa\xFF` -> must NOT panic, proxies cleanly.
        //    Hit 1: 200 with bare `\n` response splitting in status reason -> must return 502.
        let weird_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let weird_addr = weird_listener.local_addr().unwrap();
        let weird_task = tokio::spawn(async move {
            for hit in 0..2 {
                let Ok((mut s, _)) = weird_listener.accept().await else { break };
                let mut b = [0u8; 1024];
                let _ = s.read(&mut b).await;
                if hit == 0 {
                    let _ = s
                        .write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 4\r\nContent-Range: aaaaa\xFF\r\n\r\ntest")
                        .await;
                } else {
                    let _ = s.write_all(b"HTTP/1.1 200 OK\nX-Injected: evil\r\nContent-Length: 5\r\n\r\nhello").await;
                }
            }
        });
        let weird_id = relay.register(RelaySource::Remote {
            url: format!("http://{weird_addr}/weird.mp4"),
            headers: vec![],
            content_type: None,
        });
        let weird_path = path_from_url(&relay.loopback_url(weird_id).unwrap()).to_owned();
        let (h0, b0) = http_exchange(
            relay.loopback_addr(),
            &format!("GET {weird_path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(h0.starts_with("HTTP/1.1 206 Partial Content"), "{h0}");
        assert_eq!(b0, b"test");

        let (h1, _) = http_exchange(
            relay.loopback_addr(),
            &format!("GET {weird_path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(h1.starts_with("HTTP/1.1 502 Bad Gateway"), "{h1}");

        // 4. MEDIA-4 via pluggable UpstreamClient: out-of-range status returns 502; CRLF in fields is sanitized.
        struct DirtyClient(AtomicUsize);
        impl UpstreamClient for DirtyClient {
            fn send(
                &self,
                _req: UpstreamRequest,
            ) -> Pin<Box<dyn Future<Output = io::Result<UpstreamResponse>> + Send>> {
                let n = self.0.fetch_add(1, Ordering::SeqCst);
                Box::pin(async move {
                    if n == 0 {
                        Ok(UpstreamResponse {
                            status: 999,
                            reason: "Bogus".into(),
                            content_type: Some("video/mp4".into()),
                            content_length: Some(0),
                            content_range: None,
                            accept_ranges: None,
                            body: Box::new(io::Cursor::new(Vec::new())),
                        })
                    } else {
                        Ok(UpstreamResponse {
                            status: 200,
                            reason: "OK\r\nX-Injected: 1".into(),
                            content_type: Some("video/mp4\r\nX-Injected: 2".into()),
                            content_length: Some(2),
                            content_range: Some("bytes 0-1/2\r\nX-Injected: 3".into()),
                            accept_ranges: Some("bytes\r\nX-Injected: 4".into()),
                            body: Box::new(io::Cursor::new(b"ok".to_vec())),
                        })
                    }
                })
            }
        }
        let dirty_relay = MediaRelay::start_with_upstream(Arc::new(DirtyClient(AtomicUsize::new(0)))).await.unwrap();
        let did = dirty_relay.register(RelaySource::Remote {
            url: "https://cdn.example.invalid/clean.mp4".into(),
            headers: vec![],
            content_type: None,
        });
        let dpath = path_from_url(&dirty_relay.loopback_url(did).unwrap()).to_owned();
        let (dh0, _) = http_exchange(
            dirty_relay.loopback_addr(),
            &format!("GET {dpath} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(dh0.starts_with("HTTP/1.1 502 Bad Gateway"), "{dh0}");

        let (dh1, db1) = http_exchange(
            dirty_relay.loopback_addr(),
            &format!("GET {dpath} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(dh1.starts_with("HTTP/1.1 200 OK\r\n"), "{dh1}");
        assert!(!dh1.contains("X-Injected"), "injected headers must not appear:\n{dh1}");
        assert!(dh1.contains("Content-Type: application/octet-stream"), "{dh1}");
        assert_eq!(db1, b"ok");

        secret_task.abort();
        redir_task.abort();
        weird_task.abort();
    }

    #[tokio::test]
    async fn revoke_unregister_and_shutdown_cancel_active_transfers_and_lan_grant_shutdown_race_cleans_up() {
        // 1. Stalled remote upstream (both fixed-length and chunked) cancels immediately on revoke() / unregister().
        let stall_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let stall_addr = stall_listener.local_addr().unwrap();
        let stall_task = tokio::spawn(async move {
            let mut hit = 0usize;
            while let Ok((mut s, _)) = stall_listener.accept().await {
                let cur = hit;
                hit += 1;
                tokio::spawn(async move {
                    let mut b = [0u8; 1024];
                    let _ = s.read(&mut b).await;
                    if cur == 0 {
                        let _ = s
                            .write_all(
                                b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 1048576\r\n\r\npart",
                            )
                            .await;
                    } else {
                        let _ = s
                            .write_all(
                                b"HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nTransfer-Encoding: chunked\r\n\r\n4\r\npart\r\n",
                            )
                            .await;
                    }
                    tokio::time::sleep(Duration::from_secs(30)).await;
                });
            }
        });

        let relay = MediaRelay::start_with_lan_bind(None, IpAddr::V4(Ipv4Addr::LOCALHOST)).await.unwrap();
        let id = relay.register(RelaySource::Remote {
            url: format!("http://{stall_addr}/stream.mp4"),
            headers: vec![],
            content_type: None,
        });
        let grant = relay.lan_grant(id, Duration::from_secs(30)).await.unwrap();
        let lan_addr = relay.lan_addr().unwrap();

        // Start active LAN transfer, read response headers + initial chunk, then revoke().
        let mut sock = TcpStream::connect(lan_addr).await.unwrap();
        sock.write_all(format!("GET {} HTTP/1.1\r\nHost: lan\r\n\r\n", grant.path).as_bytes()).await.unwrap();
        let mut init = vec![0u8; 512];
        let n = tokio::time::timeout(Duration::from_secs(2), sock.read(&mut init)).await.unwrap().unwrap();
        assert!(String::from_utf8_lossy(&init[..n]).starts_with("HTTP/1.1 200 OK"));

        assert!(relay.revoke(&grant.token));
        let mut rest = Vec::new();
        let res = tokio::time::timeout(Duration::from_millis(500), sock.read_to_end(&mut rest)).await;
        assert!(res.is_ok(), "active remote transfer must abort promptly on revoke()");

        // Start active chunked transfer over loopback, then unregister(id).
        let lb_path = path_from_url(&relay.loopback_url(id).unwrap()).to_owned();
        let mut sock2 = TcpStream::connect(relay.loopback_addr()).await.unwrap();
        sock2.write_all(format!("GET {lb_path} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes()).await.unwrap();
        let n2 = tokio::time::timeout(Duration::from_secs(2), sock2.read(&mut init)).await.unwrap().unwrap();
        assert!(String::from_utf8_lossy(&init[..n2]).starts_with("HTTP/1.1 200 OK"));

        assert!(relay.unregister(id));
        rest.clear();
        let res2 = tokio::time::timeout(Duration::from_millis(500), sock2.read_to_end(&mut rest)).await;
        assert!(res2.is_ok(), "active chunked transfer must abort promptly on unregister()");

        // 2. Pluggable UpstreamClient stalled body cancels promptly on shutdown().
        struct PendingClient;
        struct PendingRead;
        impl AsyncRead for PendingRead {
            fn poll_read(
                self: Pin<&mut Self>,
                _cx: &mut std::task::Context<'_>,
                _buf: &mut tokio::io::ReadBuf<'_>,
            ) -> std::task::Poll<io::Result<()>> {
                std::task::Poll::Pending
            }
        }
        impl UpstreamClient for PendingClient {
            fn send(
                &self,
                _req: UpstreamRequest,
            ) -> Pin<Box<dyn Future<Output = io::Result<UpstreamResponse>> + Send>> {
                Box::pin(async {
                    Ok(UpstreamResponse {
                        status: 200,
                        reason: "OK".into(),
                        content_type: Some("video/mp4".into()),
                        content_length: None,
                        content_range: None,
                        accept_ranges: None,
                        body: Box::new(PendingRead),
                    })
                })
            }
        }
        let up_relay = MediaRelay::start_with_upstream(Arc::new(PendingClient)).await.unwrap();
        let up_id = up_relay.register(RelaySource::Remote {
            url: "https://cdn.example.invalid/live.mp4".into(),
            headers: vec![],
            content_type: None,
        });
        let up_path = path_from_url(&up_relay.loopback_url(up_id).unwrap()).to_owned();
        let mut sock3 = TcpStream::connect(up_relay.loopback_addr()).await.unwrap();
        sock3.write_all(format!("GET {up_path} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes()).await.unwrap();
        let n3 = tokio::time::timeout(Duration::from_secs(2), sock3.read(&mut init)).await.unwrap().unwrap();
        assert!(String::from_utf8_lossy(&init[..n3]).starts_with("HTTP/1.1 200 OK"));

        up_relay.shutdown();
        rest.clear();
        let res3 = tokio::time::timeout(Duration::from_millis(500), sock3.read_to_end(&mut rest)).await;
        assert!(res3.is_ok(), "active UpstreamClient transfer must abort promptly on shutdown()");

        // 3. MEDIA-7 lan_grant() + shutdown() race: if shutdown() runs while lan_listener mutex
        //    is contended (causing try_lock() to fail), the subsequent/contending lan_grant() must
        //    abort & take the existing LanListener and clear lan_addr_cache.
        let race_relay =
            Arc::new(MediaRelay::start_with_lan_bind(None, IpAddr::V4(Ipv4Addr::LOCALHOST)).await.unwrap());
        let rid = race_relay
            .register(RelaySource::Memory { data: Bytes::from_static(b"ok"), content_type: "video/mp4".into() });
        let _first = race_relay.lan_grant(rid, Duration::from_secs(30)).await.unwrap();
        assert!(race_relay.lan_addr().is_some());

        // Hold `lan_listener` lock so `shutdown()`'s `try_lock()` misses aborting the listener.
        let held = race_relay.inner.lan_listener.lock().await;
        assert!(held.is_some());
        let r2 = race_relay.clone();
        let waiter = tokio::spawn(async move { r2.lan_grant(rid, Duration::from_secs(30)).await });
        tokio::task::yield_now().await;
        race_relay.shutdown();
        drop(held);

        let err = waiter.await.unwrap().unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
        assert!(race_relay.lan_addr().is_none(), "lan_addr_cache must be cleared");
        assert!(
            race_relay.inner.lan_listener.lock().await.is_none(),
            "existing LanListener must be taken and aborted on shutdown race"
        );

        // 4. Active `serve_file` LAN transfer cancels mid-stream on `revoke()` before delivering full file.
        let file_dir = std::env::temp_dir().join(format!("polar-relay-cancel-file-{}", generate_token().unwrap()));
        std::fs::create_dir_all(&file_dir).unwrap();
        let big_path = file_dir.join("big.mp4");
        let big_len: u64 = 32 * 1024 * 1024;
        {
            let f = std::fs::File::create(&big_path).unwrap();
            f.set_len(big_len).unwrap();
        }
        let file_relay = MediaRelay::start_with_lan_bind(None, IpAddr::V4(Ipv4Addr::LOCALHOST)).await.unwrap();
        let fid = file_relay.register(RelaySource::File { path: big_path.clone(), content_type: None });
        let fgrant = file_relay.lan_grant(fid, Duration::from_secs(30)).await.unwrap();
        let flan = file_relay.lan_addr().unwrap();
        let mut fsock = TcpStream::connect(flan).await.unwrap();
        fsock.write_all(format!("GET {} HTTP/1.1\r\nHost: lan\r\n\r\n", fgrant.path).as_bytes()).await.unwrap();
        let mut fhdr = [0u8; 256];
        let fn0 = tokio::time::timeout(Duration::from_secs(2), fsock.read(&mut fhdr)).await.unwrap().unwrap();
        assert!(String::from_utf8_lossy(&fhdr[..fn0]).starts_with("HTTP/1.1 200 OK"));
        // Pause briefly so server blocks on socket backpressure, then revoke the LAN grant.
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(file_relay.revoke(&fgrant.token));
        let mut frest = Vec::new();
        tokio::time::timeout(Duration::from_secs(2), fsock.read_to_end(&mut frest))
            .await
            .expect("revoked serve_file transfer must hit EOF promptly")
            .unwrap();
        assert!(
            ((fn0 + frest.len()) as u64) < big_len,
            "revoked serve_file transfer must terminate before sending full 32 MiB file (got {} bytes)",
            fn0 + frest.len()
        );
        file_relay.shutdown();
        let _ = std::fs::remove_dir_all(&file_dir);

        stall_task.abort();
    }
}
