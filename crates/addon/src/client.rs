use std::fmt::Write as _;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use reqwest::{header, StatusCode};
use serde::Deserialize;

use crate::cache::{
    parse_cache_control, parse_stremio_cache_hints, resolve_ttls, CacheDirectives, CacheKey, CacheLookup,
    ResponseCache, Singleflight,
};
use crate::fanout::{execute_hedged, is_transient_error, AddonHealth, HealthConfig};
use crate::types::*;

/// Shared HTTP/2 + rustls client pool reused across add-ons, metadata indexers and enrichers
/// so cold start avoids duplicate TLS handshakes and saves file descriptors/RAM on low-RAM TVs.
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
        .pool_idle_timeout(Duration::from_secs(90))
        .pool_max_idle_per_host(8)
        .user_agent(concat!("polarity/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("http client")
});

/// Returns a cheap handle (`Arc`-backed) to Polarity's shared HTTP/2 connection pool.
pub fn shared_http_client() -> reqwest::Client {
    SHARED_HTTP.clone()
}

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
const DEFAULT_REQUEST_BUDGET: Duration = Duration::from_secs(20);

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
    default_fresh: Duration::from_secs(75),
    default_stale: Duration::from_secs(5 * 60),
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
    Body { bytes: Arc<[u8]>, etag: Option<String>, cc: CacheDirectives },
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

/// Talks to any Stremio-protocol addon over HTTP with SWR/ETag caching, singleflight coalescing,
/// per-origin circuit breaking, adaptive timeouts, and rate-limited hedging.
#[derive(Clone)]
pub struct AddonClient {
    http: reqwest::Client,
    cache: Arc<ResponseCache>,
    singleflight: Arc<Singleflight<Arc<[u8]>>>,
    health: Arc<AddonHealth>,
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
            cache: Arc::new(ResponseCache::new(DEFAULT_CACHE_BYTES, DEFAULT_CACHE_ENTRIES)),
            singleflight: Arc::new(Singleflight::new()),
            health: Arc::new(AddonHealth::new(health_cfg)),
        }
    }

    pub fn without_cache(http: reqwest::Client) -> Self {
        Self {
            http,
            cache: Arc::new(ResponseCache::new(0, 1)),
            singleflight: Arc::new(Singleflight::new()),
            health: Arc::new(AddonHealth::default()),
        }
    }

    pub fn clear_cache(&self) {
        self.cache.clear();
    }

    pub fn health(&self) -> &AddonHealth {
        &self.health
    }

    /// `https://x/manifest.json` → `https://x`
    pub fn base_url(manifest_url: &str) -> &str {
        manifest_url.trim_end_matches('/').trim_end_matches("/manifest.json")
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
        let url = resource_url(base, "stream", ty, id, &[]);
        let raw: StreamsResponse = self.get_json(&url, POLICY_STREAMS, budget).await?;
        Ok(raw.streams)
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
        Ok(raw.subtitles)
    }

    /// Raw bytes of a file (subtitles), with caching, singleflight and the client's timeouts.
    pub async fn fetch_bytes(&self, url: &str) -> Result<Vec<u8>, AddonError> {
        let bytes = self.fetch_cached_bytes(url, FILE_MAX, POLICY_FILE, DEFAULT_REQUEST_BUDGET).await?;
        Ok(bytes.to_vec())
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        policy: CachePolicy,
        budget: Duration,
    ) -> Result<T, AddonError> {
        let bytes = self.fetch_cached_bytes(url, JSON_MAX, policy, budget).await?;
        serde_json::from_slice(&bytes).map_err(|e| AddonError::Decode(e.to_string()))
    }

    async fn fetch_cached_bytes(
        &self,
        url: &str,
        max_bytes: usize,
        policy: CachePolicy,
        budget: Duration,
    ) -> Result<Arc<[u8]>, AddonError> {
        let key = CacheKey::for_url(url);
        let (stale_bytes, cached_etag) = match self.cache.lookup(key) {
            CacheLookup::Fresh(bytes) if !policy.bypass_fresh => return Ok(bytes),
            CacheLookup::Fresh(bytes) => (Some(bytes), None),
            CacheLookup::Stale { bytes, etag } if !policy.bypass_fresh => {
                // True Stale-While-Revalidate: serve immediately (< 1 ms) and refresh asynchronously,
                // deduplicated via `singleflight`.
                if let Ok(handle) = tokio::runtime::Handle::try_current() {
                    let client = self.clone();
                    let url_owned = url.to_owned();
                    let stale_for_bg = Arc::clone(&bytes);
                    handle.spawn(async move {
                        let _ = client
                            .revalidate_cached(&url_owned, key, max_bytes, policy, budget, Some(stale_for_bg), etag)
                            .await;
                    });
                }
                return Ok(bytes);
            }
            CacheLookup::Stale { bytes, etag } => (Some(bytes), etag),
            CacheLookup::Expired { etag } => (None, etag),
            CacheLookup::Miss => (None, None),
        };

        self.revalidate_cached(url, key, max_bytes, policy, budget, stale_bytes, cached_etag).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn revalidate_cached(
        &self,
        url: &str,
        key: CacheKey,
        max_bytes: usize,
        policy: CachePolicy,
        budget: Duration,
        stale_bytes: Option<Arc<[u8]>>,
        cached_etag: Option<String>,
    ) -> Result<Arc<[u8]>, AddonError> {
        self.singleflight
            .run(
                key,
                || {
                    let stale_bytes = stale_bytes.clone();
                    let cached_etag = cached_etag.clone();
                    async move {
                        if !policy.bypass_fresh {
                            if let CacheLookup::Fresh(bytes) = self.cache.lookup(key) {
                                return Ok(bytes);
                            }
                        }
                        let origin = AddonHealth::origin_key(url);
                        let Some(req_budget) = self.health.before_request(&origin, budget) else {
                            if let Some(stale) = stale_bytes {
                                return Ok(stale);
                            }
                            return Err(AddonError::Decode("addon temporarily unavailable (circuit open)".into()));
                        };
                        let mut probe_guard =
                            HalfOpenGuard::new(Arc::clone(&self.health), origin.clone(), req_budget.half_open_probe);

                        let started = Instant::now();
                        let res = execute_hedged(
                            req_budget.timeout,
                            req_budget.hedge_after,
                            || self.health.try_acquire_hedge_token(&origin),
                            || self.raw_get(url, max_bytes, cached_etag.as_deref(), req_budget.timeout),
                            || AddonError::Decode("addon request timed out".into()),
                        )
                        .await;
                        probe_guard.disarm();

                        match res {
                            Ok(RawFetch::NotModified { etag, cc }) => {
                                self.health.record_success(&origin, started.elapsed());
                                let (fresh, stale) = resolve_ttls(
                                    policy.default_fresh,
                                    policy.default_stale,
                                    policy.max_fresh,
                                    policy.max_stale,
                                    cc,
                                    CacheDirectives::default(),
                                )
                                .unwrap_or((policy.default_fresh, policy.default_stale));
                                if let Some(bytes) = self.cache.revalidate_not_modified(key, etag, fresh, stale) {
                                    return Ok(bytes);
                                }
                                if let Some(stale) = stale_bytes {
                                    return Ok(stale);
                                }
                                // Cached body was evicted while conditional request was in flight:
                                // retry once unconditionally without If-None-Match.
                                match self.raw_get(url, max_bytes, None, req_budget.timeout).await {
                                    Ok(RawFetch::Body { bytes, etag, cc }) => {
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
                                self.health.record_success(&origin, started.elapsed());
                                self.store_body(key, &bytes, etag, cc, policy);
                                Ok(bytes)
                            }
                            Err(e) => {
                                self.health.record_failure(&origin, is_transient_error(&e));
                                if let Some(stale) = stale_bytes {
                                    return Ok(stale);
                                }
                                Err(e)
                            }
                        }
                    }
                },
                AddonError::Decode,
            )
            .await
    }

    fn store_body(
        &self,
        key: CacheKey,
        bytes: &Arc<[u8]>,
        etag: Option<String>,
        cc: CacheDirectives,
        policy: CachePolicy,
    ) {
        let json_hints = if policy.is_json { parse_stremio_cache_hints(bytes) } else { CacheDirectives::default() };
        if let Some((fresh, stale)) =
            resolve_ttls(policy.default_fresh, policy.default_stale, policy.max_fresh, policy.max_stale, cc, json_hints)
        {
            self.cache.put(key, Arc::clone(bytes), etag, fresh, stale);
        } else {
            self.cache.remove(key);
        }
    }

    async fn raw_get(
        &self,
        url: &str,
        max_bytes: usize,
        if_none_match: Option<&str>,
        timeout: Duration,
    ) -> Result<RawFetch, AddonError> {
        let mut req = self.http.get(url).timeout(timeout);
        if let Some(etag) = if_none_match {
            req = req.header(header::IF_NONE_MATCH, etag);
        }
        let res = req.send().await?;
        let status = res.status();
        let cc = parse_cache_control(res.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()));
        let etag = res.headers().get(header::ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned);
        if status == StatusCode::NOT_MODIFIED {
            return Ok(RawFetch::NotModified { etag, cc });
        }
        let res = res.error_for_status()?;
        let body = read_capped(res, max_bytes).await?;
        Ok(RawFetch::Body { bytes: Arc::from(body), etag, cc })
    }
}

/// The body, refused once it passes `max` bytes (whatever `Content-Length` says).
pub async fn read_capped(mut res: reqwest::Response, max: usize) -> Result<Vec<u8>, AddonError> {
    let too_big = || AddonError::Decode(format!("answer larger than {} MB", max >> 20));
    // Compressed (gzip/br) responses strip Content-Length, so start with 16 KB instead of 0 to
    // avoid repeated reallocations while capping upfront pre-allocation at 256 KB.
    const INITIAL_DEFAULT: usize = 16 << 10;
    const PREALLOC_CAP: usize = 256 << 10;
    let cap = match res.content_length() {
        Some(n) if n > max as u64 => return Err(too_big()),
        Some(n) => (n as usize).min(PREALLOC_CAP).min(max),
        None => INITIAL_DEFAULT.min(max),
    };
    let mut body = Vec::with_capacity(cap);
    while let Some(chunk) = res.chunk().await? {
        if body.len() + chunk.len() > max {
            return Err(too_big());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub fn resource_url(base: &str, resource: &str, ty: &str, id: &str, extra: &[(&str, &str)]) -> String {
    let base = AddonClient::base_url(base);
    // Both come from add-ons and the UI: encoded, so neither can add path segments or a query (L13).
    // So are extras' names, which a manifest declares (#206).
    let ty = urlencoding::encode(ty);
    let id = urlencoding::encode(id);
    let mut out = String::with_capacity(base.len() + resource.len() + ty.len() + id.len() + 12 + extra.len() * 16);
    let _ = write!(out, "{base}/{resource}/{ty}/{id}");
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

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawAppExtras {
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
    id: String,
    #[serde(rename = "type")]
    ty: String,
    name: Option<String>,
    poster: Option<String>,
    background: Option<String>,
    logo: Option<String>,
    description: Option<String>,
    release_info: ScalarString,
    year: ScalarString,
    imdb_rating: ScalarString,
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
            genres: strings(self.genres.or(self.genre)),
            certification: None,
        })
    }
}

#[derive(Deserialize)]
struct RawCatalog {
    #[serde(default)]
    metas: Vec<CatalogRawMeta>,
}

#[derive(Deserialize)]
struct RawMetaResponse {
    meta: RawMeta,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RawMeta {
    pub id: String,
    #[serde(rename = "type")]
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
    pub trailers: Option<Vec<RawTrailer>>,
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
            genres: strings(self.genres.or(self.genre)),
            ..Default::default()
        })
    }

    pub fn into_meta(mut self) -> Option<Meta> {
        let runtime = self.runtime.take();
        let cast = strings(self.cast.take());
        let director = strings(self.director.take());
        let trailer_yt_id = self.trailers.take().and_then(|t| t.into_iter().find_map(|t| t.source));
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
        Some(Video {
            id: self.id.unwrap_or_else(|| format!("{meta_id}:{season}:{episode}")),
            // IMDb names an episode it knows nothing about yet "Episode #1.9": that says no more than "Episode 9" (#360).
            title: self
                .name
                .or(self.title)
                .filter(|t| !t.is_empty() && !is_placeholder_name(t))
                .unwrap_or_else(|| format!("Episode {episode}")),
            season,
            episode,
            released: self.released.or(self.first_aired),
            thumbnail: self.thumbnail,
            overview: self.overview.or(self.description).filter(|o| !o.is_empty()),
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
        let err = block(client.fetch_bytes("http://127.0.0.1:9/secret-token/sub.srt")).unwrap_err();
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
}
