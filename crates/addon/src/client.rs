use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use reqwest::{header, StatusCode};
use serde::Deserialize;

use crate::cache::{
    parse_cache_control, parse_stremio_cache_hints, resolve_ttls, BytesCacheLookup, BytesCacheLookupTtl,
    CacheDirectives, CacheKey, ResponseCache, Singleflight,
};
use crate::fanout::{execute_hedged, is_transient_error, AddonHealth, HealthConfig};
use crate::net_guard::{
    is_allowed_subtitle_url, is_always_blocked_url, is_non_public_host_literal, public_redirect_policy,
    public_to_private_redirect_policy, NoMetadataIpResolver, PublicIpResolver,
};
use crate::types::*;

const MAX_HTTP_REDIRECTS: usize = 10;

/// Shared HTTP/2 + rustls client pool reused across add-ons, metadata indexers and enrichers
/// so cold start avoids duplicate TLS handshakes and saves file descriptors/RAM on low-RAM TVs.
/// Pins DNS via [`NoMetadataIpResolver`] and blocks metadata/link-local targets and
/// public-to-private redirects while preserving direct local/LAN add-on installs.
static SHARED_HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .http2_adaptive_window(true)
        .http2_keep_alive_interval(Duration::from_secs(25))
        .http2_keep_alive_timeout(Duration::from_secs(10))
        .http2_keep_alive_while_idle(true)
        .pool_idle_timeout(Duration::from_secs(300))
        .pool_max_idle_per_host(8)
        .dns_resolver(Arc::new(NoMetadataIpResolver::default()))
        .redirect(public_to_private_redirect_policy(MAX_HTTP_REDIRECTS))
        .user_agent(concat!("polarity/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("http client")
});

/// Strictly public HTTP/2 + rustls client pool that pins DNS to globally routable public IPs via
/// [`PublicIpResolver`] and blocks any redirect to non-public/local/metadata addresses.
static PUBLIC_HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .http2_adaptive_window(true)
        .http2_keep_alive_interval(Duration::from_secs(25))
        .http2_keep_alive_timeout(Duration::from_secs(10))
        .http2_keep_alive_while_idle(true)
        .pool_idle_timeout(Duration::from_secs(300))
        .pool_max_idle_per_host(8)
        .dns_resolver(Arc::new(PublicIpResolver::default()))
        .redirect(public_redirect_policy(MAX_HTTP_REDIRECTS, false))
        .user_agent(concat!("polarity/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("public http client")
});

/// Returns a cheap handle (`Arc`-backed) to Polarity's shared HTTP/2 connection pool.
pub fn shared_http_client() -> reqwest::Client {
    SHARED_HTTP.clone()
}

/// Returns a cheap handle (`Arc`-backed) to Polarity's strictly public-IP-pinned HTTP/2 pool.
pub fn public_http_client() -> reqwest::Client {
    PUBLIC_HTTP.clone()
}

type BodyValidator = fn(&[u8]) -> Result<(), String>;

#[derive(Debug, thiserror::Error)]
pub enum AddonError {
    /// Without the URL: an addon's URL can carry the user's token (critique M1).
    #[error("network: {0}")]
    Http(reqwest::Error),
    #[error("addon returned an unexpected payload: {0}")]
    Decode(String),
}

impl From<reqwest::Error> for AddonError {
    fn from(e: reqwest::Error) -> Self {
        Self::Http(e.without_url())
    }
}

/// Largest addon JSON answer read. A long series' meta (a thousand episodes
/// with descriptions and stills) is a few MB; anything far past that is not
/// an answer worth holding in memory (critique M13).
pub const JSON_MAX: usize = 16 << 20;
/// Largest file `fetch_bytes` reads (subtitles run to a few hundred KB).
pub const FILE_MAX: usize = 10 << 20;

const DEFAULT_CACHE_BYTES: usize = 24 << 20;
const DEFAULT_CACHE_ENTRIES: usize = 512;
const DEFAULT_PARSED_STREAM_ENTRIES: usize = 256;
const DEFAULT_REQUEST_BUDGET: Duration = Duration::from_secs(20);
const EMPTY_STREAM_MAX_FRESH: Duration = Duration::from_secs(5);
const PRECONNECT_COOLDOWN: Duration = Duration::from_secs(60);
const PRECONNECT_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
struct CachePolicy {
    default_fresh: Duration,
    default_stale: Duration,
    max_fresh: Duration,
    max_stale: Duration,
    is_json: bool,
    bypass_fresh: bool,
}

const POLICY_MANIFEST: CachePolicy = CachePolicy {
    default_fresh: Duration::from_secs(30 * 60),
    default_stale: Duration::from_secs(24 * 60 * 60),
    max_fresh: Duration::from_secs(24 * 60 * 60),
    max_stale: Duration::from_secs(24 * 60 * 60),
    is_json: true,
    bypass_fresh: false,
};
const POLICY_CATALOG: CachePolicy = CachePolicy {
    default_fresh: Duration::from_secs(5 * 60),
    default_stale: Duration::from_secs(30 * 60),
    max_fresh: Duration::from_secs(60 * 60),
    max_stale: Duration::from_secs(2 * 60 * 60),
    is_json: true,
    bypass_fresh: false,
};
const POLICY_META: CachePolicy = CachePolicy {
    default_fresh: Duration::from_secs(15 * 60),
    default_stale: Duration::from_secs(2 * 60 * 60),
    max_fresh: Duration::from_secs(2 * 60 * 60),
    max_stale: Duration::from_secs(12 * 60 * 60),
    is_json: true,
    bypass_fresh: false,
};
const POLICY_STREAMS: CachePolicy = CachePolicy {
    default_fresh: Duration::from_secs(3 * 60),
    default_stale: Duration::from_secs(20 * 60),
    max_fresh: Duration::from_secs(15 * 60),
    max_stale: Duration::from_secs(30 * 60),
    is_json: true,
    bypass_fresh: false,
};
const POLICY_SUBTITLES: CachePolicy = CachePolicy {
    default_fresh: Duration::from_secs(5 * 60),
    default_stale: Duration::from_secs(30 * 60),
    max_fresh: Duration::from_secs(60 * 60),
    max_stale: Duration::from_secs(2 * 60 * 60),
    is_json: true,
    bypass_fresh: false,
};
const POLICY_FILE: CachePolicy = CachePolicy {
    default_fresh: Duration::from_secs(30 * 60),
    default_stale: Duration::from_secs(2 * 60 * 60),
    max_fresh: Duration::from_secs(6 * 60 * 60),
    max_stale: Duration::from_secs(12 * 60 * 60),
    is_json: false,
    bypass_fresh: false,
};

enum RawFetch {
    NotModified { etag: Option<String>, cc: CacheDirectives },
    Body { bytes: Bytes, etag: Option<String>, cc: CacheDirectives },
}

// --- L1 parsed Arc<[Stream]> cache -----------------------------------------

enum ParsedLookup {
    Fresh(Arc<[Stream]>),
    Stale { streams: Arc<[Stream]>, etag: Option<String> },
    Expired { etag: Option<String> },
    Miss,
}

struct ParsedEntry {
    streams: Arc<[Stream]>,
    etag: Option<String>,
    fresh_until: Instant,
    stale_until: Instant,
    last_access: u64,
}

struct ParsedCacheState {
    entries: HashMap<CacheKey, ParsedEntry>,
    lru: BTreeMap<u64, CacheKey>,
    tick: u64,
}

struct ParsedStreamCache {
    max_entries: usize,
    state: Mutex<ParsedCacheState>,
}

impl ParsedStreamCache {
    fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            state: Mutex::new(ParsedCacheState { entries: HashMap::new(), lru: BTreeMap::new(), tick: 0 }),
        }
    }

    fn lookup(&self, key: CacheKey) -> ParsedLookup {
        if self.max_entries == 0 {
            return ParsedLookup::Miss;
        }
        let now = Instant::now();
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let expired_drop = match st.entries.get(&key) {
            None => return ParsedLookup::Miss,
            Some(e) if now >= e.stale_until => e.etag.is_none(),
            Some(_) => false,
        };
        if expired_drop {
            if let Some(old) = st.entries.remove(&key) {
                st.lru.remove(&old.last_access);
            }
            return ParsedLookup::Miss;
        }
        st.tick = st.tick.wrapping_add(1);
        let tick = st.tick;
        let old_access = {
            let e = st.entries.get_mut(&key).unwrap();
            let prev = e.last_access;
            e.last_access = tick;
            prev
        };
        st.lru.remove(&old_access);
        st.lru.insert(tick, key);
        let e = &st.entries[&key];
        if now < e.fresh_until {
            ParsedLookup::Fresh(Arc::clone(&e.streams))
        } else if now < e.stale_until {
            ParsedLookup::Stale { streams: Arc::clone(&e.streams), etag: e.etag.clone() }
        } else {
            ParsedLookup::Expired { etag: e.etag.clone() }
        }
    }

    fn put(&self, key: CacheKey, streams: Arc<[Stream]>, etag: Option<String>, fresh: Duration, stale: Duration) {
        if self.max_entries == 0 {
            return;
        }
        let now = Instant::now();
        let Some(fresh_until) = now.checked_add(fresh) else { return };
        let Some(stale_until) = fresh_until.checked_add(stale) else { return };
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.tick = st.tick.wrapping_add(1);
        let tick = st.tick;
        if let Some(old) = st.entries.remove(&key) {
            st.lru.remove(&old.last_access);
        }
        while st.entries.len() >= self.max_entries {
            let Some((_, victim)) = st.lru.pop_first() else { break };
            st.entries.remove(&victim);
        }
        st.lru.insert(tick, key);
        st.entries.insert(key, ParsedEntry { streams, etag, fresh_until, stale_until, last_access: tick });
    }

    fn peek_is_empty(&self, key: CacheKey) -> Option<bool> {
        let st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.entries.get(&key).map(|e| e.streams.is_empty())
    }

    fn take_and_remove(&self, key: CacheKey) -> Option<Arc<[Stream]>> {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.entries.remove(&key).map(|old| {
            st.lru.remove(&old.last_access);
            old.streams
        })
    }

    fn revalidate_not_modified(
        &self,
        key: CacheKey,
        new_etag: Option<String>,
        fresh: Duration,
        stale: Duration,
    ) -> Option<Arc<[Stream]>> {
        if self.max_entries == 0 {
            return None;
        }
        let now = Instant::now();
        let fresh_until = now.checked_add(fresh)?;
        let stale_until = fresh_until.checked_add(stale)?;
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !st.entries.contains_key(&key) {
            return None;
        }
        st.tick = st.tick.wrapping_add(1);
        let tick = st.tick;
        let old_access = {
            let e = st.entries.get_mut(&key)?;
            let prev = e.last_access;
            e.fresh_until = fresh_until;
            e.stale_until = stale_until;
            e.last_access = tick;
            if let Some(et) = new_etag {
                e.etag = Some(et);
            }
            prev
        };
        st.lru.remove(&old_access);
        st.lru.insert(tick, key);
        Some(Arc::clone(&st.entries[&key].streams))
    }

    fn remove(&self, key: CacheKey) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = st.entries.remove(&key) {
            st.lru.remove(&old.last_access);
        }
    }

    fn clear(&self) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.entries.clear();
        st.lru.clear();
    }
}

struct HalfOpenGuard {
    health: Arc<AddonHealth>,
    origin: String,
    armed: bool,
}

impl HalfOpenGuard {
    fn new(health: Arc<AddonHealth>, origin: String, armed: bool) -> Self {
        Self { health, origin, armed }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for HalfOpenGuard {
    fn drop(&mut self) {
        if self.armed {
            self.health.release_half_open_probe(&self.origin);
        }
    }
}

/// Talks to any Stremio-protocol addon over HTTP with L1 parsed-stream + L2 RAM/disk SWR/ETag
/// caching, singleflight coalescing, resource-partitioned per-origin circuit breaking, adaptive
/// timeouts, stale-connection retry, and rate-limited hedging.
#[derive(Clone)]
pub struct AddonClient {
    http: reqwest::Client,
    public_http: reqwest::Client,
    cache: Arc<ResponseCache>,
    parsed_streams: Arc<ParsedStreamCache>,
    singleflight: Arc<Singleflight<Bytes>>,
    stream_singleflight: Arc<Singleflight<Arc<[Stream]>>>,
    health: Arc<AddonHealth>,
    last_contacted: Arc<Mutex<HashMap<String, Instant>>>,
}

impl Default for AddonClient {
    fn default() -> Self {
        Self::new()
    }
}

impl AddonClient {
    pub fn new() -> Self {
        Self::with_client(shared_http_client())
    }

    pub fn with_client(http: reqwest::Client) -> Self {
        Self::with_health_config(http, HealthConfig::default())
    }

    pub fn with_health_config(http: reqwest::Client, health_cfg: HealthConfig) -> Self {
        Self {
            http,
            public_http: public_http_client(),
            cache: Arc::new(ResponseCache::new(DEFAULT_CACHE_BYTES, DEFAULT_CACHE_ENTRIES)),
            parsed_streams: Arc::new(ParsedStreamCache::new(DEFAULT_PARSED_STREAM_ENTRIES)),
            singleflight: Arc::new(Singleflight::new()),
            stream_singleflight: Arc::new(Singleflight::new()),
            health: Arc::new(AddonHealth::new(health_cfg)),
            last_contacted: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn without_cache(http: reqwest::Client) -> Self {
        Self {
            http,
            public_http: public_http_client(),
            cache: Arc::new(ResponseCache::new(0, 1)),
            parsed_streams: Arc::new(ParsedStreamCache::new(0)),
            singleflight: Arc::new(Singleflight::new()),
            stream_singleflight: Arc::new(Singleflight::new()),
            health: Arc::new(AddonHealth::default()),
            last_contacted: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Enables salted-hash disk SWR caching under `dir` (usable both as a `&self` setter and
    /// builder-style chain).
    pub fn with_disk_cache(&self, dir: PathBuf) -> Self {
        self.cache.set_disk_cache(dir);
        self.clone()
    }

    /// Enables salted-hash disk SWR caching under `dir`.
    pub fn set_disk_cache(&self, dir: PathBuf) {
        self.cache.set_disk_cache(dir);
    }

    /// Clears L1 parsed cache, L2 RAM + disk response cache, connection pre-warm timestamps, and
    /// resets all addon health circuits.
    pub fn clear_cache(&self) {
        self.parsed_streams.clear();
        self.cache.clear();
        self.health.clear();
        self.last_contacted.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    pub fn health(&self) -> &AddonHealth {
        &self.health
    }

    /// Returns `(circuit_allows_now, ewma_ms)` for the stream resource class of `manifest_url`.
    pub fn stream_health_priority(&self, manifest_url: &str) -> (bool, f64) {
        self.health.stream_priority(manifest_url)
    }

    /// Whether the stream circuit for `manifest_url` is currently open (failing fast).
    pub fn is_stream_circuit_open(&self, manifest_url: &str) -> bool {
        self.health.is_stream_circuit_open(manifest_url)
    }

    /// Pre-warms DNS + TCP + TLS 1.3 + HTTP/2 sockets for enabled addon origins via lightweight
    /// concurrent `HEAD` requests (3 s timeout, skipped if contacted within 60 s or circuit open;
    /// never penalizes health on 404/405/network failure).
    pub async fn preconnect_addons(&self, manifest_urls: &[String]) {
        let now = Instant::now();
        let mut seen = HashSet::new();
        let mut origins: Vec<String> = Vec::new();
        {
            let mut contacted = self.last_contacted.lock().unwrap_or_else(PoisonError::into_inner);
            for url in manifest_urls {
                if self.is_stream_circuit_open(url) {
                    continue;
                }
                let Some(origin) = bare_origin(url) else { continue };
                if !seen.insert(origin.clone()) {
                    continue;
                }
                if contacted.get(&origin).is_some_and(|t| now.saturating_duration_since(*t) < PRECONNECT_COOLDOWN) {
                    continue;
                }
                // Stamp cooldown before firing HEAD so concurrent callers and dead/unreachable
                // origins cannot bypass the 60 s throttle.
                contacted.insert(origin.clone(), now);
                origins.push(origin);
            }
        }
        if origins.is_empty() {
            return;
        }
        let futs = origins.into_iter().map(|origin| {
            let client = self.clone();
            async move {
                let target = format!("{origin}/");
                if let Ok(parsed) = reqwest::Url::parse(&target) {
                    if !is_always_blocked_url(&parsed) {
                        let http = if is_non_public_host_literal(&parsed) { &client.http } else { &client.public_http };
                        let _ = http.head(parsed).timeout(PRECONNECT_TIMEOUT).send().await;
                    }
                }
            }
        });
        futures::future::join_all(futs).await;
    }

    /// `https://x/manifest.json` → `https://x`; `https://x/manifest.json?cfg=1` → `https://x`.
    pub fn base_url(manifest_url: &str) -> &str {
        let without_q = manifest_url.split(['?', '#']).next().unwrap_or(manifest_url);
        without_q.trim_end_matches('/').trim_end_matches("/manifest.json")
    }

    pub async fn manifest(&self, manifest_url: &str) -> Result<Manifest, AddonError> {
        self.get_json(manifest_url, POLICY_MANIFEST, DEFAULT_REQUEST_BUDGET).await
    }

    /// Fetches a manifest bypassing any fresh cache entry (for install/reconfigure), updating cache.
    pub async fn manifest_fresh(&self, manifest_url: &str) -> Result<Manifest, AddonError> {
        let policy = CachePolicy { bypass_fresh: true, ..POLICY_MANIFEST };
        self.get_json(manifest_url, policy, DEFAULT_REQUEST_BUDGET).await
    }

    pub async fn catalog(
        &self,
        base: &str,
        ty: &str,
        id: &str,
        extra: &[(&str, &str)],
    ) -> Result<Vec<MetaPreview>, AddonError> {
        let url = resource_url(base, "catalog", ty, id, extra);
        let raw: RawCatalog = self.get_json(&url, POLICY_CATALOG, DEFAULT_REQUEST_BUDGET).await?;
        let mut out = Vec::with_capacity(raw.metas.len());
        for item in raw.metas {
            if let Some(preview) = item.into_preview() {
                out.push(preview);
            }
        }
        Ok(out)
    }

    pub async fn meta(&self, base: &str, ty: &str, id: &str) -> Result<Meta, AddonError> {
        let url = resource_url(base, "meta", ty, id, &[]);
        let raw: RawMetaResponse = self.get_json(&url, POLICY_META, DEFAULT_REQUEST_BUDGET).await?;
        raw.meta.into_meta().ok_or_else(|| AddonError::Decode(format!("meta {id} has no name")))
    }

    /// Keep connection reasons and runtimes beside the standard add-on previews.
    pub async fn index_page(
        &self,
        base: &str,
        ty: &str,
        id: &str,
        extra: &[(&str, &str)],
    ) -> Result<IndexPage, AddonError> {
        let url = resource_url(base, "catalog", ty, id, extra);
        self.get_json(&url, POLICY_CATALOG, DEFAULT_REQUEST_BUDGET).await
    }

    /// A Polarity index speaks the native shape, including certifications, crew and episode details.
    pub async fn index_meta(&self, base: &str, ty: &str, id: &str) -> Result<Meta, AddonError> {
        #[derive(Deserialize)]
        struct Envelope {
            meta: Meta,
        }
        let url = resource_url(base, "meta", ty, id, &[]);
        let Envelope { meta } = self.get_json(&url, POLICY_META, DEFAULT_REQUEST_BUDGET).await?;
        if meta.preview.id != id || meta.preview.ty != ty || meta.preview.name.trim().is_empty() {
            return Err(AddonError::Decode("index returned a different title".into()));
        }
        Ok(meta)
    }

    pub async fn streams(&self, base: &str, ty: &str, id: &str) -> Result<Vec<Stream>, AddonError> {
        self.streams_with_budget(base, ty, id, DEFAULT_REQUEST_BUDGET).await
    }

    pub async fn streams_with_budget(
        &self,
        base: &str,
        ty: &str,
        id: &str,
        budget: Duration,
    ) -> Result<Vec<Stream>, AddonError> {
        let arc = self.streams_with_options(base, ty, id, budget, false).await?;
        Ok(arc.to_vec())
    }

    /// Instant synchronous L1 (parsed RAM) + L2 (RAM/disk) fresh or SWR stream lookup.
    /// Spawns background SWR revalidation when serving a stale entry.
    pub fn try_cached_streams(&self, manifest_url: &str, ty: &str, id: &str) -> Option<Arc<[Stream]>> {
        let url = resource_url(manifest_url, "stream", ty, id, &[]);
        let key = CacheKey::for_url(&url);
        match self.lookup_cached_streams(key) {
            CachedStreamHit::Fresh(streams) => Some(streams),
            CachedStreamHit::Stale { streams, etag } => {
                self.spawn_stream_revalidate(url, key, DEFAULT_REQUEST_BUDGET, Arc::clone(&streams), etag);
                Some(streams)
            }
            CachedStreamHit::Expired { .. } | CachedStreamHit::Miss => None,
        }
    }

    /// Fetches streams as a shared `Arc<[Stream]>` with optional cache bypass (for manual refresh).
    pub async fn streams_with_options(
        &self,
        manifest_url: &str,
        ty: &str,
        id: &str,
        budget: Duration,
        bypass_cache: bool,
    ) -> Result<Arc<[Stream]>, AddonError> {
        let url = resource_url(manifest_url, "stream", ty, id, &[]);
        let key = CacheKey::for_url(&url);
        let (stale_streams, cached_etag) = if bypass_cache {
            (None, None)
        } else {
            match self.lookup_cached_streams(key) {
                CachedStreamHit::Fresh(streams) => return Ok(streams),
                CachedStreamHit::Stale { streams, etag } => {
                    self.spawn_stream_revalidate(url, key, budget, Arc::clone(&streams), etag);
                    return Ok(streams);
                }
                CachedStreamHit::Expired { etag } => (None, etag),
                CachedStreamHit::Miss => (None, None),
            }
        };
        self.revalidate_streams(&url, key, budget, bypass_cache, stale_streams, cached_etag).await
    }

    /// `file` is what's known of the video playing (`videoSize`, `filename` from the stream's
    /// hints): subtitle add-ons match files by them.
    pub async fn subtitles(
        &self,
        base: &str,
        ty: &str,
        id: &str,
        file: &VideoFile,
    ) -> Result<Vec<Subtitle>, AddonError> {
        self.subtitles_with_budget(base, ty, id, file, DEFAULT_REQUEST_BUDGET).await
    }

    pub async fn subtitles_with_budget(
        &self,
        base: &str,
        ty: &str,
        id: &str,
        file: &VideoFile,
        budget: Duration,
    ) -> Result<Vec<Subtitle>, AddonError> {
        let size = file.size.map(|n| n.to_string());
        let extra: Vec<_> = [("videoSize", size.as_deref()), ("filename", file.name.as_deref())]
            .into_iter()
            .filter_map(|(k, v)| Some((k, v?)))
            .collect();
        let url = resource_url(base, "subtitles", ty, id, &extra);
        let raw: SubtitlesResponse = self.get_json(&url, POLICY_SUBTITLES, budget).await?;
        Ok(raw.subtitles.into_iter().filter(|s| is_allowed_subtitle_url(&s.url, Some(base))).collect())
    }

    /// Raw bytes of a file (subtitles), with caching, singleflight, SSRF/DNS-pinning guards, and
    /// the client's timeouts.
    pub async fn fetch_bytes(&self, url: &str) -> Result<Vec<u8>, AddonError> {
        let parsed = reqwest::Url::parse(url.trim()).map_err(|_| AddonError::Decode("invalid url".into()))?;
        if !matches!(parsed.scheme(), "http" | "https")
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || is_always_blocked_url(&parsed)
        {
            return Err(AddonError::Decode("blocked file url".into()));
        }
        let bytes = self.fetch_cached_bytes(parsed.as_str(), FILE_MAX, POLICY_FILE, DEFAULT_REQUEST_BUDGET).await?;
        Ok(bytes.to_vec())
    }

    /// Raw bytes of a strictly public file (blocks loopback, LAN, local domains, metadata, and
    /// public-to-private redirects/DNS rebinding).
    pub async fn fetch_public_bytes(&self, url: &str) -> Result<Vec<u8>, AddonError> {
        let parsed = reqwest::Url::parse(url.trim()).map_err(|_| AddonError::Decode("invalid url".into()))?;
        if !matches!(parsed.scheme(), "http" | "https")
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || is_non_public_host_literal(&parsed)
        {
            return Err(AddonError::Decode("blocked non-public file url".into()));
        }
        let bytes = self.fetch_cached_bytes(parsed.as_str(), FILE_MAX, POLICY_FILE, DEFAULT_REQUEST_BUDGET).await?;
        Ok(bytes.to_vec())
    }

    fn lookup_cached_streams(&self, key: CacheKey) -> CachedStreamHit {
        match self.parsed_streams.lookup(key) {
            ParsedLookup::Fresh(streams) => return CachedStreamHit::Fresh(streams),
            ParsedLookup::Stale { streams, etag } => return CachedStreamHit::Stale { streams, etag },
            ParsedLookup::Expired { etag } => return CachedStreamHit::Expired { etag },
            ParsedLookup::Miss => {}
        }
        match self.cache.lookup_bytes_with_ttls(key) {
            BytesCacheLookupTtl::Fresh { bytes, etag, fresh_rem, stale_rem } => {
                if let Ok(raw) = serde_json::from_slice::<StreamsResponse>(&bytes) {
                    let arc: Arc<[Stream]> = Arc::from(raw.streams);
                    self.parsed_streams.put(key, Arc::clone(&arc), etag, fresh_rem, stale_rem);
                    CachedStreamHit::Fresh(arc)
                } else {
                    self.cache.remove(key);
                    CachedStreamHit::Miss
                }
            }
            BytesCacheLookupTtl::Stale { bytes, etag, stale_rem } => {
                if let Ok(raw) = serde_json::from_slice::<StreamsResponse>(&bytes) {
                    let arc: Arc<[Stream]> = Arc::from(raw.streams);
                    self.parsed_streams.put(key, Arc::clone(&arc), etag.clone(), Duration::ZERO, stale_rem);
                    CachedStreamHit::Stale { streams: arc, etag }
                } else {
                    self.cache.remove(key);
                    CachedStreamHit::Miss
                }
            }
            BytesCacheLookupTtl::Expired { etag } => CachedStreamHit::Expired { etag },
            BytesCacheLookupTtl::Miss => CachedStreamHit::Miss,
        }
    }

    fn spawn_stream_revalidate(
        &self,
        url: String,
        key: CacheKey,
        budget: Duration,
        stale_streams: Arc<[Stream]>,
        etag: Option<String>,
    ) {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let client = self.clone();
            handle.spawn(async move {
                let _ = client.revalidate_streams(&url, key, budget, false, Some(stale_streams), etag).await;
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn revalidate_streams(
        &self,
        url: &str,
        key: CacheKey,
        budget: Duration,
        bypass_cache: bool,
        stale_streams: Option<Arc<[Stream]>>,
        cached_etag: Option<String>,
    ) -> Result<Arc<[Stream]>, AddonError> {
        let flight_key = if bypass_cache { key.for_bypass() } else { key };
        let res = self
            .stream_singleflight
            .run(
                flight_key,
                || {
                    let cached_etag = cached_etag.clone();
                    async move {
                        if !bypass_cache {
                            if let ParsedLookup::Fresh(streams) = self.parsed_streams.lookup(key) {
                                return Ok(streams);
                            }
                        }
                        let health_key = AddonHealth::stream_key(url);
                        let req_budget = if bypass_cache {
                            self.health.before_request_forced(&health_key, budget)
                        } else {
                            let Some(b) = self.health.before_request(&health_key, budget) else {
                                return Err(AddonError::Decode("addon temporarily unavailable (circuit open)".into()));
                            };
                            b
                        };
                        let mut probe_guard = HalfOpenGuard::new(
                            Arc::clone(&self.health),
                            health_key.clone(),
                            req_budget.half_open_probe,
                        );

                        let started = Instant::now();
                        let res = execute_hedged(
                            req_budget.timeout,
                            req_budget.hedge_after,
                            || self.health.try_acquire_hedge_token(&health_key),
                            || self.raw_get(url, JSON_MAX, cached_etag.as_deref(), req_budget.timeout),
                            || AddonError::Decode("addon request timed out".into()),
                        )
                        .await;
                        probe_guard.disarm();

                        match res {
                            Ok(RawFetch::NotModified { etag, cc }) => {
                                self.health.record_success(&health_key, started.elapsed());
                                let Some((fresh, stale)) = resolve_ttls(
                                    POLICY_STREAMS.default_fresh,
                                    POLICY_STREAMS.default_stale,
                                    POLICY_STREAMS.max_fresh,
                                    POLICY_STREAMS.max_stale,
                                    cc,
                                    CacheDirectives::default(),
                                ) else {
                                    // `Cache-Control: no-store` (or max-age=0, swr=0): serve cached once and evict.
                                    let parsed = self.parsed_streams.take_and_remove(key);
                                    let raw_bytes = self.cache.take_and_remove_bytes(key);
                                    if let Some(streams) = parsed {
                                        return Ok(streams);
                                    }
                                    if let Some(bytes) = raw_bytes {
                                        if let Ok(raw) = serde_json::from_slice::<StreamsResponse>(&bytes) {
                                            return Ok(Arc::from(raw.streams));
                                        }
                                    }
                                    return Err(AddonError::Decode("304 Not Modified without cached body".into()));
                                };

                                if let Some(is_empty) = self.parsed_streams.peek_is_empty(key) {
                                    let (f, s) = effective_stream_ttls(is_empty, fresh, stale);
                                    if f.is_zero() && s.is_zero() {
                                        let streams = self.parsed_streams.take_and_remove(key);
                                        self.cache.remove(key);
                                        if let Some(streams) = streams {
                                            return Ok(streams);
                                        }
                                    } else {
                                        let _ = self.cache.revalidate_not_modified_bytes_with_persist(
                                            key,
                                            etag.clone(),
                                            f,
                                            s,
                                            false,
                                        );
                                        if let Some(streams) =
                                            self.parsed_streams.revalidate_not_modified(key, etag.clone(), f, s)
                                        {
                                            return Ok(streams);
                                        }
                                    }
                                }
                                if let Some(bytes) = self.cache.take_and_remove_bytes(key) {
                                    if let Ok(raw) = serde_json::from_slice::<StreamsResponse>(&bytes) {
                                        let arc: Arc<[Stream]> = Arc::from(raw.streams);
                                        let (f, s) = effective_stream_ttls(arc.is_empty(), fresh, stale);
                                        if !f.is_zero() || !s.is_zero() {
                                            self.parsed_streams.put(key, Arc::clone(&arc), etag.clone(), f, s);
                                            self.cache.put_bytes_with_persist(key, bytes, etag, f, s, false);
                                        }
                                        return Ok(arc);
                                    }
                                }
                                // Cached body was evicted while conditional request was in flight:
                                // retry once unconditionally without If-None-Match.
                                match self.raw_get(url, JSON_MAX, None, req_budget.timeout).await {
                                    Ok(RawFetch::Body { bytes, etag, cc }) => {
                                        self.decode_and_store_streams(key, bytes, etag, cc)
                                    }
                                    Ok(RawFetch::NotModified { .. }) => {
                                        Err(AddonError::Decode("304 Not Modified without cached body".into()))
                                    }
                                    Err(e) => Err(e),
                                }
                            }
                            Ok(RawFetch::Body { bytes, etag, cc }) => {
                                match self.decode_and_store_streams(key, bytes, etag, cc) {
                                    Ok(streams) => {
                                        self.health.record_success(&health_key, started.elapsed());
                                        Ok(streams)
                                    }
                                    Err(e) => {
                                        self.health.record_failure(&health_key, false);
                                        Err(e)
                                    }
                                }
                            }
                            Err(e) => {
                                self.health.record_failure(&health_key, is_transient_error(&e));
                                Err(e)
                            }
                        }
                    }
                },
                AddonError::Decode,
            )
            .await;
        match res {
            Ok(streams) => Ok(streams),
            Err(e) => {
                if let Some(stale) = stale_streams {
                    Ok(stale)
                } else {
                    Err(e)
                }
            }
        }
    }

    fn decode_and_store_streams(
        &self,
        key: CacheKey,
        bytes: Bytes,
        etag: Option<String>,
        cc: CacheDirectives,
    ) -> Result<Arc<[Stream]>, AddonError> {
        let raw: StreamsResponse = serde_json::from_slice(&bytes).map_err(|e| AddonError::Decode(e.to_string()))?;
        let json_hints = CacheDirectives {
            no_store: false,
            private: false,
            max_age: raw.cache_max_age.map(Duration::from_secs),
            stale_while_revalidate: raw.stale_revalidate.map(Duration::from_secs),
        };
        let streams: Arc<[Stream]> = Arc::from(raw.streams);
        let is_empty = streams.is_empty();
        if let Some((fresh, stale)) = resolve_ttls(
            POLICY_STREAMS.default_fresh,
            POLICY_STREAMS.default_stale,
            POLICY_STREAMS.max_fresh,
            POLICY_STREAMS.max_stale,
            cc,
            json_hints,
        ) {
            let (fresh, stale) = effective_stream_ttls(is_empty, fresh, stale);
            if fresh.is_zero() && stale.is_zero() {
                self.parsed_streams.remove(key);
                self.cache.remove(key);
            } else {
                self.parsed_streams.put(key, Arc::clone(&streams), etag.clone(), fresh, stale);
                // Keep stream payloads strictly in RAM (never persist raw playback URLs,
                // tokens, LAN addresses, or proxyHeaders in plaintext on disk).
                self.cache.put_bytes_with_persist(key, bytes, etag, fresh, stale, false);
            }
        } else {
            self.parsed_streams.remove(key);
            self.cache.remove(key);
        }
        Ok(streams)
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        policy: CachePolicy,
        budget: Duration,
    ) -> Result<T, AddonError> {
        fn validate_json<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<(), String> {
            serde_json::from_slice::<T>(bytes).map(|_| ()).map_err(|e| e.to_string())
        }
        let bytes = self.fetch_cached_bytes_validated(url, JSON_MAX, policy, budget, Some(validate_json::<T>)).await?;
        serde_json::from_slice(&bytes).map_err(|e| AddonError::Decode(e.to_string()))
    }

    async fn fetch_cached_bytes(
        &self,
        url: &str,
        max_bytes: usize,
        policy: CachePolicy,
        budget: Duration,
    ) -> Result<Bytes, AddonError> {
        self.fetch_cached_bytes_validated(url, max_bytes, policy, budget, None).await
    }

    async fn fetch_cached_bytes_validated(
        &self,
        url: &str,
        max_bytes: usize,
        policy: CachePolicy,
        budget: Duration,
        validate: Option<BodyValidator>,
    ) -> Result<Bytes, AddonError> {
        let key = CacheKey::for_url(url);
        let (stale_bytes, cached_etag) = if policy.bypass_fresh {
            (None, None)
        } else {
            match self.cache.lookup_bytes(key) {
                BytesCacheLookup::Fresh(bytes) => return Ok(bytes),
                BytesCacheLookup::Stale { bytes, etag } => {
                    // True Stale-While-Revalidate: serve immediately (< 1 ms) and refresh asynchronously,
                    // deduplicated via `singleflight`.
                    if let Ok(handle) = tokio::runtime::Handle::try_current() {
                        let client = self.clone();
                        let url_owned = url.to_owned();
                        let stale_for_bg = bytes.clone();
                        handle.spawn(async move {
                            let _ = client
                                .revalidate_cached(
                                    &url_owned,
                                    key,
                                    max_bytes,
                                    policy,
                                    budget,
                                    Some(stale_for_bg),
                                    etag,
                                    validate,
                                )
                                .await;
                        });
                    }
                    return Ok(bytes);
                }
                BytesCacheLookup::Expired { etag } => (None, etag),
                BytesCacheLookup::Miss => (None, None),
            }
        };

        self.revalidate_cached(url, key, max_bytes, policy, budget, stale_bytes, cached_etag, validate).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn revalidate_cached(
        &self,
        url: &str,
        key: CacheKey,
        max_bytes: usize,
        policy: CachePolicy,
        budget: Duration,
        stale_bytes: Option<Bytes>,
        cached_etag: Option<String>,
        validate: Option<BodyValidator>,
    ) -> Result<Bytes, AddonError> {
        let flight_key = if policy.bypass_fresh { key.for_bypass() } else { key };
        let res = self
            .singleflight
            .run(
                flight_key,
                || {
                    let cached_etag = cached_etag.clone();
                    async move {
                        if !policy.bypass_fresh {
                            if let BytesCacheLookup::Fresh(bytes) = self.cache.lookup_bytes(key) {
                                return Ok(bytes);
                            }
                        }
                        let health_key = AddonHealth::other_key(url);
                        let req_budget = if policy.bypass_fresh {
                            self.health.before_request_forced(&health_key, budget)
                        } else {
                            let Some(b) = self.health.before_request(&health_key, budget) else {
                                return Err(AddonError::Decode("addon temporarily unavailable (circuit open)".into()));
                            };
                            b
                        };
                        let mut probe_guard = HalfOpenGuard::new(
                            Arc::clone(&self.health),
                            health_key.clone(),
                            req_budget.half_open_probe,
                        );

                        let started = Instant::now();
                        let res = execute_hedged(
                            req_budget.timeout,
                            req_budget.hedge_after,
                            || self.health.try_acquire_hedge_token(&health_key),
                            || self.raw_get(url, max_bytes, cached_etag.as_deref(), req_budget.timeout),
                            || AddonError::Decode("addon request timed out".into()),
                        )
                        .await;
                        probe_guard.disarm();

                        match res {
                            Ok(RawFetch::NotModified { etag, cc }) => {
                                self.health.record_success(&health_key, started.elapsed());
                                let Some((fresh, stale)) = resolve_ttls(
                                    policy.default_fresh,
                                    policy.default_stale,
                                    policy.max_fresh,
                                    policy.max_stale,
                                    cc,
                                    CacheDirectives::default(),
                                ) else {
                                    if let Some(bytes) = self.cache.take_and_remove_bytes(key) {
                                        return Ok(bytes);
                                    }
                                    return Err(AddonError::Decode("304 Not Modified without cached body".into()));
                                };
                                let persist_disk = !cc.private;
                                if let Some(bytes) = self.cache.revalidate_not_modified_bytes_with_persist(
                                    key,
                                    etag,
                                    fresh,
                                    stale,
                                    persist_disk,
                                ) {
                                    return Ok(bytes);
                                }
                                // Cached body was evicted while conditional request was in flight:
                                // retry once unconditionally without If-None-Match.
                                match self.raw_get(url, max_bytes, None, req_budget.timeout).await {
                                    Ok(RawFetch::Body { bytes, etag, cc }) => {
                                        if let Some(validate_fn) = validate {
                                            if let Err(err) = validate_fn(&bytes) {
                                                self.health.record_failure(&health_key, false);
                                                return Err(AddonError::Decode(err));
                                            }
                                        }
                                        self.store_body(key, &bytes, etag, cc, policy);
                                        Ok(bytes)
                                    }
                                    Ok(RawFetch::NotModified { .. }) => {
                                        Err(AddonError::Decode("304 Not Modified without cached body".into()))
                                    }
                                    Err(e) => Err(e),
                                }
                            }
                            Ok(RawFetch::Body { bytes, etag, cc }) => {
                                if let Some(validate_fn) = validate {
                                    if let Err(err) = validate_fn(&bytes) {
                                        self.health.record_failure(&health_key, false);
                                        return Err(AddonError::Decode(err));
                                    }
                                }
                                self.health.record_success(&health_key, started.elapsed());
                                self.store_body(key, &bytes, etag, cc, policy);
                                Ok(bytes)
                            }
                            Err(e) => {
                                self.health.record_failure(&health_key, is_transient_error(&e));
                                Err(e)
                            }
                        }
                    }
                },
                AddonError::Decode,
            )
            .await;
        match res {
            Ok(bytes) => Ok(bytes),
            Err(e) => {
                if let Some(stale) = stale_bytes {
                    Ok(stale)
                } else {
                    Err(e)
                }
            }
        }
    }

    fn store_body(&self, key: CacheKey, bytes: &Bytes, etag: Option<String>, cc: CacheDirectives, policy: CachePolicy) {
        let json_hints = if policy.is_json { parse_stremio_cache_hints(bytes) } else { CacheDirectives::default() };
        if let Some((fresh, stale)) =
            resolve_ttls(policy.default_fresh, policy.default_stale, policy.max_fresh, policy.max_stale, cc, json_hints)
        {
            self.cache.put_bytes_with_persist(key, bytes.clone(), etag, fresh, stale, !cc.private);
        } else {
            self.cache.remove(key);
        }
    }

    fn note_origin_contacted(&self, url: &str) {
        if let Some(origin) = bare_origin(url) {
            self.last_contacted.lock().unwrap_or_else(PoisonError::into_inner).insert(origin, Instant::now());
        }
    }

    async fn raw_get(
        &self,
        url: &str,
        max_bytes: usize,
        if_none_match: Option<&str>,
        timeout: Duration,
    ) -> Result<RawFetch, AddonError> {
        let parsed = reqwest::Url::parse(url).map_err(|_| AddonError::Decode("invalid addon url".into()))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(AddonError::Decode("unsupported addon url scheme".into()));
        }
        if is_always_blocked_url(&parsed) {
            return Err(AddonError::Decode("blocked metadata or link-local address".into()));
        }
        let http = if is_non_public_host_literal(&parsed) { &self.http } else { &self.public_http };
        let started = Instant::now();
        let mut attempt = 0u8;
        let res = loop {
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return Err(AddonError::Decode("addon request timed out".into()));
            }
            let mut req = http.get(parsed.clone()).timeout(remaining);
            if let Some(etag) = if_none_match {
                req = req.header(header::IF_NONE_MATCH, etag);
            }
            match req.send().await {
                Ok(res) => break res,
                Err(e) if attempt == 0 && is_stale_connection_error(&e) => {
                    attempt += 1;
                    continue;
                }
                Err(e) => return Err(AddonError::from(e)),
            }
        };
        self.note_origin_contacted(url);
        let status = res.status();
        let cc = parse_cache_control(res.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()));
        let etag = res.headers().get(header::ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned);
        if status == StatusCode::NOT_MODIFIED {
            return Ok(RawFetch::NotModified { etag, cc });
        }
        let res = res.error_for_status()?;
        let body = read_capped_bytes(res, max_bytes).await?;
        Ok(RawFetch::Body { bytes: body, etag, cc })
    }
}

enum CachedStreamHit {
    Fresh(Arc<[Stream]>),
    Stale { streams: Arc<[Stream]>, etag: Option<String> },
    Expired { etag: Option<String> },
    Miss,
}

fn effective_stream_ttls(is_empty: bool, fresh: Duration, stale: Duration) -> (Duration, Duration) {
    if is_empty {
        (fresh.min(EMPTY_STREAM_MAX_FRESH), Duration::ZERO)
    } else {
        (fresh, stale)
    }
}

fn bare_origin(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = parsed.host_str()?;
    Some(match parsed.port() {
        Some(p) => format!("{scheme}://{host}:{p}"),
        None => format!("{scheme}://{host}"),
    })
}

/// Detects stale pooled keep-alive / HTTP/2 GOAWAY / reset errors before response headers arrive
/// on idempotent GETs so we can perform one immediate clean retry without tripping health.
fn is_stale_connection_error(err: &reqwest::Error) -> bool {
    if err.is_timeout() || err.is_connect() || err.is_redirect() || err.status().is_some() {
        return false;
    }
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = cur {
        if let Some(io) = e.downcast_ref::<std::io::Error>() {
            if matches!(
                io.kind(),
                std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
                    | std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::UnexpectedEof
            ) {
                return true;
            }
        }
        let msg = e.to_string().to_ascii_lowercase();
        if msg.contains("incomplete message")
            || msg.contains("connection closed before message completed")
            || msg.contains("connection reset")
            || msg.contains("broken pipe")
            || msg.contains("goaway")
            || msg.contains("channel closed")
            || msg.contains("http2 error")
            || msg.contains("unexpected eof")
        {
            return true;
        }
        cur = e.source();
    }
    false
}

/// Zero-double-copy body reader returning [`Bytes`], refused once it passes `max` bytes.
pub async fn read_capped_bytes(mut res: reqwest::Response, max: usize) -> Result<Bytes, AddonError> {
    let too_big = || AddonError::Decode(format!("answer larger than {} MB", max >> 20));
    const INITIAL_DEFAULT: usize = 16 << 10;
    const PREALLOC_CAP: usize = 256 << 10;
    let cap = match res.content_length() {
        Some(n) if n > max as u64 => return Err(too_big()),
        Some(n) => (n as usize).min(PREALLOC_CAP).min(max),
        None => INITIAL_DEFAULT.min(max),
    };
    let Some(first) = res.chunk().await? else {
        return Ok(Bytes::new());
    };
    if first.len() > max {
        return Err(too_big());
    }
    let Some(second) = res.chunk().await? else {
        // Single-chunk response: zero copies!
        return Ok(first);
    };
    if first.len() + second.len() > max {
        return Err(too_big());
    }
    let mut body = BytesMut::with_capacity(cap.max(first.len() + second.len()));
    body.extend_from_slice(&first);
    body.extend_from_slice(&second);
    while let Some(chunk) = res.chunk().await? {
        if body.len() + chunk.len() > max {
            return Err(too_big());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body.freeze())
}

/// The body, refused once it passes `max` bytes (whatever `Content-Length` says).
pub async fn read_capped(res: reqwest::Response, max: usize) -> Result<Vec<u8>, AddonError> {
    Ok(read_capped_bytes(res, max).await?.to_vec())
}

/// Normalizes a user-entered addon URL, inserting `/manifest.json` before any `?query`/`#fragment`
/// when missing (e.g. `https://addon.example.invalid?cfg=1` → `https://addon.example.invalid/manifest.json?cfg=1`).
pub fn normalize_manifest_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let (before_frag, frag) = match trimmed.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (trimmed, None),
    };
    let (path_part, query) = match before_frag.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (before_frag, None),
    };
    let path = path_part.trim_end_matches('/');
    let mut out = String::with_capacity(trimmed.len() + 14);
    out.push_str(path);
    if !path.ends_with("/manifest.json") {
        out.push_str("/manifest.json");
    }
    if let Some(q) = query {
        out.push('?');
        out.push_str(q);
    }
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

pub fn resource_url(base: &str, resource: &str, ty: &str, id: &str, extra: &[(&str, &str)]) -> String {
    let no_frag = base.split('#').next().unwrap_or(base);
    let (path_part, query) = match no_frag.split_once('?') {
        Some((p, q)) => (p, (!q.is_empty()).then_some(q)),
        None => (no_frag, None),
    };
    let clean_base = path_part.trim_end_matches('/').trim_end_matches("/manifest.json");
    // Both come from add-ons and the UI: encoded, so neither can add path segments or a query (L13).
    // So are extras' names, which a manifest declares (#206).
    let ty = urlencoding::encode(ty);
    let id = urlencoding::encode(id);
    let q_extra = query.map_or(0, |q| q.len() + 1);
    let mut out = String::with_capacity(
        clean_base.len() + resource.len() + ty.len() + id.len() + 12 + extra.len() * 16 + q_extra,
    );
    let _ = write!(out, "{clean_base}/{resource}/{ty}/{id}");
    if !extra.is_empty() {
        out.push('/');
        for (idx, (k, v)) in extra.iter().enumerate() {
            if idx > 0 {
                out.push('&');
            }
            out.push_str(&urlencoding::encode(k));
            out.push('=');
            out.push_str(&urlencoding::encode(v));
        }
    }
    out.push_str(".json");
    if let Some(q) = query {
        out.push('?');
        out.push_str(q);
    }
    out
}

// --- Lenient wire shapes -------------------------------------------------
//
// Real addons disagree on field names (`name` vs `title`, `number` vs `episode`,
// `firstAired` vs `released`) and often send *both*, which serde aliases reject.
// Parse everything as optional, then normalise once.

/// Lenient scalar wire value: accepts JSON string or number (int/float), ignores null/other,
/// without allocating a full `serde_json::Value` tree.
#[derive(Default)]
pub struct ScalarString(Option<String>);

impl ScalarString {
    fn into_string(self) -> Option<String> {
        self.0.filter(|s| !s.is_empty())
    }
}

impl<'de> Deserialize<'de> for ScalarString {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = ScalarString;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a string, number, or null")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(ScalarString((!v.is_empty()).then(|| v.to_owned())))
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(ScalarString((!v.is_empty()).then_some(v)))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(ScalarString(Some(v.to_string())))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(ScalarString(Some(v.to_string())))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(ScalarString(Some(v.to_string())))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(ScalarString(None))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(ScalarString(None))
            }
            fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
                ScalarString::deserialize(d)
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(ScalarString(None))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(ScalarString(None))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?.is_some() {}
                Ok(ScalarString(None))
            }
        }
        deserializer.deserialize_any(V)
    }
}

/// Typed representation for `country` (either comma-separated string or array of strings).
#[derive(Deserialize)]
#[serde(untagged)]
enum StringOrVec {
    One(String),
    Many(Vec<Option<String>>),
    Other(serde::de::IgnoredAny),
}

fn de_null_string<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

fn de_lenient_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    struct V<T>(std::marker::PhantomData<T>);
    impl<'de, T: serde::de::DeserializeOwned> serde::de::Visitor<'de> for V<T> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an array or null")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(1024));
            while let Some(raw) = seq.next_element::<serde_json::Value>()? {
                if let Ok(item) = serde_json::from_value::<T>(raw) {
                    out.push(item);
                }
            }
            Ok(out)
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }
        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }
        fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            de_lenient_vec(d)
        }
    }
    deserializer.deserialize_any(V(std::marker::PhantomData))
}

fn de_opt_lenient_vec<'de, D, T>(deserializer: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    Ok(Some(de_lenient_vec(deserializer)?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawAppExtras {
    #[serde(default, deserialize_with = "de_lenient_vec")]
    cast: Vec<RawCastPerson>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawCastPerson {
    name: Option<String>,
    character: Option<String>,
    photo: Option<String>,
}

/// Slim catalog item: deserializes only `MetaPreview` fields and skips `videos`, `cast`,
/// `director`, `trailers`, `appExtras`, `country`, etc. via serde's zero-alloc `IgnoredAny`.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct CatalogRawMeta {
    #[serde(default, deserialize_with = "de_null_string")]
    id: String,
    #[serde(rename = "type", default, deserialize_with = "de_null_string")]
    ty: String,
    name: Option<String>,
    poster: Option<String>,
    background: Option<String>,
    logo: Option<String>,
    description: Option<String>,
    release_info: ScalarString,
    year: ScalarString,
    imdb_rating: ScalarString,
    certification: ScalarString,
    genres: Option<Vec<Option<String>>>,
    genre: Option<Vec<Option<String>>>,
}

impl CatalogRawMeta {
    fn into_preview(self) -> Option<MetaPreview> {
        let name = self.name.filter(|n| !n.is_empty())?;
        Some(MetaPreview {
            id: self.id,
            ty: self.ty,
            name,
            poster: self.poster,
            background: self.background,
            logo: self.logo,
            logos: Vec::new(),
            description: self.description,
            release_info: self.release_info.into_string().or_else(|| self.year.into_string()),
            imdb_rating: self.imdb_rating.into_string(),
            genres: first_non_empty_strings(self.genres, self.genre),
            certification: self.certification.into_string(),
        })
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawCatalog {
    #[serde(default, deserialize_with = "de_lenient_vec")]
    metas: Vec<CatalogRawMeta>,
}

#[derive(Deserialize)]
struct RawMetaResponse {
    meta: RawMeta,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RawMeta {
    #[serde(default, deserialize_with = "de_null_string")]
    pub id: String,
    #[serde(rename = "type", default, deserialize_with = "de_null_string")]
    pub ty: String,
    pub name: Option<String>,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub description: Option<String>,
    pub release_info: ScalarString,
    pub year: ScalarString,
    pub imdb_rating: ScalarString,
    pub genres: Option<Vec<Option<String>>>,
    pub genre: Option<Vec<Option<String>>>,
    pub runtime: Option<String>,
    pub cast: Option<Vec<Option<String>>>,
    pub director: Option<Vec<Option<String>>>,
    #[serde(default, deserialize_with = "de_opt_lenient_vec")]
    pub trailers: Option<Vec<RawTrailer>>,
    #[serde(default, deserialize_with = "de_opt_lenient_vec")]
    pub videos: Option<Vec<RawVideo>>,
    pub writer: Option<Vec<Option<String>>>,
    /// A string ("United States, Canada") or a list, depending on the addon.
    country: Option<StringOrVec>,
    pub awards: Option<String>,
    pub released: Option<String>,
    pub status: Option<String>,
    /// Cinemeta: `{ cast: [{ name, character, photo }] }`.
    app_extras: Option<RawAppExtras>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RawTrailer {
    pub source: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RawVideo {
    pub id: Option<String>,
    pub name: Option<String>,
    pub title: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub number: Option<u32>,
    pub released: Option<String>,
    pub first_aired: Option<String>,
    pub thumbnail: Option<String>,
    pub overview: Option<String>,
    pub description: Option<String>,
    pub rating: ScalarString,
}

/// Some addons send `null` inside string arrays; tolerate it.
fn strings(v: Option<Vec<Option<String>>>) -> Vec<String> {
    let Some(v) = v else { return Vec::new() };
    let mut out = Vec::with_capacity(v.len());
    for item in v.into_iter().flatten() {
        out.push(item);
    }
    out
}

fn first_non_empty_strings(a: Option<Vec<Option<String>>>, b: Option<Vec<Option<String>>>) -> Vec<String> {
    let primary = strings(a);
    if !primary.is_empty() {
        primary
    } else {
        strings(b)
    }
}

fn trimmed_non_empty(s: Option<String>) -> Option<String> {
    let s = s?;
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else if trimmed.len() == s.len() {
        Some(s)
    } else {
        Some(trimmed.to_owned())
    }
}

impl RawMeta {
    pub fn into_preview(self) -> Option<MetaPreview> {
        let name = self.name.filter(|n| !n.is_empty())?;
        Some(MetaPreview {
            id: self.id,
            ty: self.ty,
            name,
            poster: self.poster,
            background: self.background,
            logo: self.logo,
            description: self.description,
            release_info: self.release_info.into_string().or_else(|| self.year.into_string()),
            imdb_rating: self.imdb_rating.into_string(),
            genres: first_non_empty_strings(self.genres, self.genre),
            ..Default::default()
        })
    }

    pub fn into_meta(mut self) -> Option<Meta> {
        let runtime = self.runtime.take();
        let cast = strings(self.cast.take());
        let director = strings(self.director.take());
        let trailer_yt_id = self.trailers.take().and_then(|t| t.into_iter().find_map(|t| trimmed_non_empty(t.source)));
        let raw_videos = self.videos.take().unwrap_or_default();
        let people = self
            .app_extras
            .take()
            .map(|extras| {
                extras
                    .cast
                    .into_iter()
                    .filter_map(|p| {
                        Some(Person {
                            name: trimmed_non_empty(p.name)?,
                            character: trimmed_non_empty(p.character),
                            photo: trimmed_non_empty(p.photo),
                            tmdb_id: None,
                        })
                    })
                    .take(24)
                    .collect()
            })
            .unwrap_or_default();
        let countries = match self.country.take() {
            Some(StringOrVec::One(s)) => s.split(',').map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()).collect(),
            Some(StringOrVec::Many(a)) => a.into_iter().flatten().collect(),
            _ => Vec::new(),
        };
        let details = MetaDetails {
            status: self.status.take().filter(|s| !s.is_empty()),
            released: self.released.take().and_then(|d| {
                if d.len() == 10 {
                    Some(d)
                } else {
                    d.get(..10).map(str::to_owned)
                }
            }),
            countries,
            writers: strings(self.writer.take()),
            // Cinemeta says "N/A" for none.
            awards: self.awards.take().filter(|a| !a.is_empty() && a != "N/A"),
            ..Default::default()
        };
        let preview = self.into_preview()?;
        let mut videos = Vec::with_capacity(raw_videos.len());
        for v in raw_videos {
            if let Some(norm) = v.normalise(&preview.id) {
                videos.push(norm);
            }
        }
        if !videos.windows(2).all(|w| (w[0].season, w[0].episode) <= (w[1].season, w[1].episode)) {
            videos.sort_by_key(|v| (v.season, v.episode));
        }
        Some(Meta { preview, runtime, cast, director, trailer_yt_id, videos, people, details, ..Default::default() })
    }
}

impl RawVideo {
    fn normalise(self, meta_id: &str) -> Option<Video> {
        let episode = self.episode.or(self.number)?;
        let season = self.season.unwrap_or(1);
        let valid_title = |opt: Option<String>| opt.filter(|t| !t.trim().is_empty() && !is_placeholder_name(t));
        Some(Video {
            id: trimmed_non_empty(self.id).unwrap_or_else(|| format!("{meta_id}:{season}:{episode}")),
            // IMDb names an episode it knows nothing about yet "Episode #1.9": that says no more than "Episode 9" (#360).
            title: valid_title(self.name)
                .or_else(|| valid_title(self.title))
                .unwrap_or_else(|| format!("Episode {episode}")),
            season,
            episode,
            released: trimmed_non_empty(self.released).or_else(|| trimmed_non_empty(self.first_aired)),
            thumbnail: trimmed_non_empty(self.thumbnail),
            overview: self
                .overview
                .filter(|o| !o.trim().is_empty())
                .or_else(|| self.description.filter(|o| !o.trim().is_empty())),
            // Cinemeta sends "0" for unrated episodes; that's absence, not a score.
            rating: self.rating.into_string().filter(|r| {
                if r == "0" || r == "0.0" {
                    return false;
                }
                r.parse::<f64>().map_or(true, |n| n > 0.0)
            }),
        })
    }
}

/// IMDb's name for an episode with no title yet: "Episode #" with its season and number, "Episode #1.9".
fn is_placeholder_name(name: &str) -> bool {
    let Some(rest) = name.trim().strip_prefix("Episode #") else { return false };
    let mut parts = rest.split('.');
    let number = |p: Option<&str>| p.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    number(parts.next()) && number(parts.next()) && parts.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block;

    #[test]
    fn placeholder_names_become_the_episode_number() {
        let norm = |name: &str| {
            RawVideo { season: Some(1), episode: Some(9), name: Some(name.into()), ..Default::default() }
                .normalise("tt0000000")
                .unwrap()
                .title
        };
        assert_eq!(norm("Episode #1.9"), "Episode 9");
        assert_eq!(norm(" Episode #12.103 "), "Episode 9");
        for kept in ["Episode #1", "Episode #1.9: The Return", "The Episode #1.9", "Episode 9", "Pilot"] {
            assert_eq!(norm(kept), kept);
        }
        // Missing season defaults to 1 when episode/number is present (e.g. Kitsu-style meta payloads).
        let seasonless = RawVideo { season: None, number: Some(4), name: Some("Fourth".into()), ..Default::default() }
            .normalise("kitsu:12")
            .unwrap();
        assert_eq!((seasonless.season, seasonless.episode, seasonless.id.as_str()), (1, 4, "kitsu:12:1:4"));
    }

    fn serve_once(body: Vec<u8>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut sock, _) = listener.accept().unwrap();
            let _ = sock.read(&mut [0u8; 4096]);
            let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n");
            for part in body.chunks(64 << 10) {
                let _ = sock.write_all(format!("{:x}\r\n", part.len()).as_bytes());
                let _ = sock.write_all(part);
                let _ = sock.write_all(b"\r\n");
            }
            let _ = sock.write_all(b"0\r\n\r\n");
        });
        base
    }

    #[test]
    fn bodies_past_the_cap_are_refused_and_errors_redact_urls() {
        let client = AddonClient::new();
        let big = serve_once(vec![b'a'; FILE_MAX + 1]);
        assert!(block(client.fetch_bytes(&format!("{big}/sub.srt")))
            .unwrap_err()
            .to_string()
            .contains("larger than 10 MB"));
        let small = serve_once(b"1\n00:00:01,000 --> 00:00:02,000\nhi\n".to_vec());
        assert_eq!(block(client.fetch_bytes(&format!("{small}/sub.srt"))).unwrap().len(), 35);
        // Port 0 fails TCP connect immediately across OSes without Windows' ~2 s Winsock SYN retry.
        let err = block(client.fetch_bytes("http://127.0.0.1:0/secret-token/sub.srt")).unwrap_err();
        assert!(!err.to_string().contains("secret-token"), "{err}");
    }

    #[test]
    fn builds_urls_and_tolerates_duplicate_field_names() {
        for (base, res, ty, id, extra, expected) in [
            (
                "https://a.io/manifest.json",
                "stream",
                "series",
                "tt1:1:2",
                &[][..],
                "https://a.io/stream/series/tt1%3A1%3A2.json",
            ),
            (
                "https://a.io",
                "catalog",
                "movie",
                "top",
                &[("search", "sandglass 2")],
                "https://a.io/catalog/movie/top/search=sandglass%202.json",
            ),
            (
                "https://a.io",
                "catalog",
                "movie",
                "top",
                &[("a/b&c", "1")],
                "https://a.io/catalog/movie/top/a%2Fb%26c=1.json",
            ),
            ("https://a.io", "meta", "../x?y", "tt1", &[], "https://a.io/meta/..%2Fx%3Fy/tt1.json"),
        ] {
            assert_eq!(resource_url(base, res, ty, id, extra), expected);
        }
        let json = r#"{"meta":{"id":"tt1","type":"series","name":"X","videos":[
            {"name":"Pilot","title":"Pilot","season":1,"number":1,"episode":1,
             "firstAired":"2008","released":"2008","overview":"o","description":"o"}]}}"#;
        let meta = serde_json::from_str::<RawMetaResponse>(json).unwrap().meta.into_meta().unwrap();
        assert_eq!((meta.videos[0].id.as_str(), meta.videos[0].title.as_str()), ("tt1:1:1", "Pilot"));
    }

    #[test]
    fn query_string_manifest_urls_and_empty_stream_ttl_guard() {
        assert_eq!(
            AddonClient::base_url("https://addon.example.invalid/manifest.json?cfg=1"),
            "https://addon.example.invalid"
        );
        assert_eq!(
            resource_url("https://addon.example.invalid/manifest.json?cfg=1", "stream", "series", "tt123", &[]),
            "https://addon.example.invalid/stream/series/tt123.json?cfg=1"
        );
        assert_eq!(
            resource_url("https://addon.example.invalid/sub/manifest.json?a=1&b=2#frag", "stream", "movie", "tt1", &[]),
            "https://addon.example.invalid/sub/stream/movie/tt1.json?a=1&b=2"
        );
        assert_eq!(
            normalize_manifest_url("https://addon.example.invalid?cfg=1"),
            "https://addon.example.invalid/manifest.json?cfg=1"
        );
        assert_eq!(
            normalize_manifest_url("https://addon.example.invalid/manifest.json?cfg=1"),
            "https://addon.example.invalid/manifest.json?cfg=1"
        );
        assert_eq!(
            normalize_manifest_url("https://addon.example.invalid/cfg/?tok=1#sec"),
            "https://addon.example.invalid/cfg/manifest.json?tok=1#sec"
        );
        assert_eq!(
            normalize_manifest_url("https://addon.example.invalid/"),
            "https://addon.example.invalid/manifest.json"
        );

        // Empty streams cap fresh TTL to 5s with zero SWR; non-empty keeps full TTLs.
        assert_eq!(
            effective_stream_ttls(true, Duration::from_secs(600), Duration::from_secs(1800)),
            (Duration::from_secs(5), Duration::ZERO)
        );
        assert_eq!(
            effective_stream_ttls(true, Duration::from_secs(2), Duration::from_secs(60)),
            (Duration::from_secs(2), Duration::ZERO)
        );
        assert_eq!(
            effective_stream_ttls(false, Duration::from_secs(180), Duration::from_secs(1200)),
            (Duration::from_secs(180), Duration::from_secs(1200))
        );
    }

    #[test]
    fn null_tolerant_raw_catalog_app_extras_and_fallback_filtering() {
        let null_cat: RawCatalog = serde_json::from_str(r#"{"metas":null}"#).unwrap();
        assert!(null_cat.metas.is_empty());

        let mixed_cat: RawCatalog = serde_json::from_str(
            r#"{"metas":[null,"bad",{"id":"tt1","type":"movie","name":"Film","genres":[],"genre":["Drama"]}]}"#,
        )
        .unwrap();
        assert_eq!(mixed_cat.metas.len(), 1);
        let preview = mixed_cat.metas.into_iter().next().unwrap().into_preview().unwrap();
        assert_eq!(preview.genres, vec!["Drama".to_string()]);

        let meta_json = r#"{
            "meta": {
                "id": "tt1",
                "type": "series",
                "name": "Show",
                "genres": [],
                "genre": ["Sci-Fi"],
                "appExtras": {"cast": [null, "bad", {"name": "Alice", "character": "Lead"}]},
                "videos": [
                    null,
                    {
                        "id": "   ",
                        "season": 1,
                        "episode": 9,
                        "name": "Episode #1.9",
                        "title": "Real Title",
                        "released": "",
                        "firstAired": "2024-01-01",
                        "overview": "  ",
                        "description": "Real overview"
                    }
                ]
            }
        }"#;
        let meta = serde_json::from_str::<RawMetaResponse>(meta_json).unwrap().meta.into_meta().unwrap();
        assert_eq!(meta.preview.genres, vec!["Sci-Fi".to_string()]);
        assert_eq!(meta.people.len(), 1);
        assert_eq!(meta.people[0].name, "Alice");
        assert_eq!(meta.videos.len(), 1);
        assert_eq!(meta.videos[0].id, "tt1:1:9");
        assert_eq!(meta.videos[0].title, "Real Title");
        assert_eq!(meta.videos[0].released.as_deref(), Some("2024-01-01"));
        assert_eq!(meta.videos[0].overview.as_deref(), Some("Real overview"));
    }

    #[test]
    fn get_json_never_caches_unparseable_200_and_manifest_fresh_surfaces_errors() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let step = Arc::new(AtomicUsize::new(0));
        let step_srv = Arc::clone(&step);
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            while let Ok((mut sock, _)) = listener.accept() {
                let _ = sock.read(&mut [0u8; 4096]);
                let n = step_srv.fetch_add(1, Ordering::SeqCst);
                let reply = match n {
                    0 => {
                        let body = "<html>maintenance</html>";
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    }
                    1 => {
                        let body = r#"{"id":"a","version":"1","name":"Addon"}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    }
                    _ => "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_owned(),
                };
                let _ = sock.write_all(reply.as_bytes());
            }
        });

        let client = AddonClient::new();
        let url = format!("{base}/manifest.json");
        // First request returns HTML with 200 OK -> decode error, must NOT be cached.
        assert!(block(client.manifest(&url)).is_err());
        // Second request hits the server again and succeeds with valid manifest JSON.
        let m = block(client.manifest(&url)).unwrap();
        assert_eq!(m.name, "Addon");
        assert_eq!(step.load(Ordering::SeqCst), 2);
        // manifest_fresh must NOT fall back to the cached manifest when upstream returns 500.
        assert!(block(client.manifest_fresh(&url)).is_err());
        assert_eq!(step.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn addon_client_blocks_metadata_targets_and_redirects_and_isolates_bypass_fresh_flights() {
        let client = AddonClient::new();
        for blocked in [
            "http://169.254.169.254/latest/meta-data/",
            "http://100.100.100.200/latest/meta-data/",
            "http://[fd00:ec2::254]/latest/meta-data/",
            "http://0.0.0.0:8080/manifest.json",
            "http://metadata.google.internal/computeMetadata/v1/",
            "file:///etc/hosts",
        ] {
            assert!(block(client.manifest(blocked)).is_err(), "manifest must reject {blocked}");
            assert!(block(client.fetch_bytes(blocked)).is_err(), "fetch_bytes must reject {blocked}");
        }
        assert!(block(client.fetch_public_bytes("http://127.0.0.1:8080/sub.srt")).is_err());

        // Local server redirecting to cloud metadata must be rejected by SHARED_HTTP redirect policy.
        let redir_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let redir_base = format!("http://{}", redir_listener.local_addr().unwrap());
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            if let Ok((mut sock, _)) = redir_listener.accept() {
                let _ = sock.read(&mut [0u8; 4096]);
                let _ = sock.write_all(
                    b"HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        assert!(block(client.fetch_bytes(&format!("{redir_base}/sub.srt"))).is_err());

        // CORE-28: racing manifest_fresh (bypass_fresh=true) alongside an in-flight SWR revalidation
        // (with stale_bytes = Some(old)) that fails with 500 must NOT silently return the stale manifest!
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let hits_srv = Arc::clone(&hits);
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                loop {
                    let Ok((mut sock, _)) = listener.accept().await else { return };
                    let hits_srv = Arc::clone(&hits_srv);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        let _ = sock.read(&mut buf).await;
                        let n = hits_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if n == 0 {
                            let body = r#"{"id":"a","version":"1","name":"StaleManifest"}"#;
                            let reply = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nCache-Control: max-age=0, stale-while-revalidate=60\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = sock.write_all(reply.as_bytes()).await;
                        } else {
                            tokio::time::sleep(Duration::from_millis(60)).await;
                            let _ = sock
                                .write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                .await;
                        }
                    });
                }
            });

            let c = AddonClient::new();
            let url = format!("{base}/manifest.json");
            // Seed cache with immediately stale entry (max-age=0, swr=60).
            let m0 = c.manifest(&url).await.unwrap();
            assert_eq!(m0.name, "StaleManifest");
            // Trigger background SWR revalidation (stale_bytes = Some(old)) that will fail with 500 after 60ms.
            let m_swr = c.manifest(&url).await.unwrap();
            assert_eq!(m_swr.name, "StaleManifest");
            // Immediately race manifest_fresh while background SWR is still in flight.
            tokio::time::sleep(Duration::from_millis(10)).await;
            let fresh_res = c.manifest_fresh(&url).await;
            assert!(fresh_res.is_err(), "manifest_fresh must fail instead of returning stale SWR bytes");
        });
    }
}
