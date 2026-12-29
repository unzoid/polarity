//! polar-index — our Cinemeta.
//!
//! Serves catalogs (popular / trending / top rated) and full metadata with
//! episodes, keyed by IMDb ids (`tt…`, episodes `tt…:season:episode`) so every
//! Stremio stream addon resolves against it unchanged.
//!
//! Data comes from TMDB when an API key is configured. Without one the app
//! can use a self-hosted Polarity index, defaulting to Cinemeta on fresh installs.
//! All paths normalise into the same [`polar_addon`] types and share one cache.
//! Episodes always carry IMDb's numbering: TMDB's are renumbered onto
//! Cinemeta's by air date ([`polar_addon::numbering`]), since stream addons and
//! stored progress go by IMDb's `tt…:season:episode`.

mod cache;
mod cinemeta;
pub mod curate;
pub mod delta;
mod episode_order;
mod hosted;
mod tmdb;

pub use episode_order::{EpisodeOrder, EpisodeOrderGroup, EpisodeOrderInfo};
mod person;
pub mod similar;
pub mod smart_search;
#[cfg(feature = "server")]
pub mod snapshot;

pub use person::{PersonHit, PersonPage, Role};
pub use smart_search::{
    cert_bucket_label, fold_latin_to_ascii, should_lead_with_smart, SmartHit, SmartIntent, SmartPivot, SmartRelaxation,
    SmartSearch, SmartSearchIndex, SmartSearchOutput, SmartSearchRequest, SmartSignal, CANONICAL_GENRES, TONE_AXES,
};
pub use tmdb::TmdbArt;

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;

use polar_addon::{CatalogExtra, IndexPage, Manifest, ManifestCatalog, ManifestResource, Meta, MetaPreview};

use cache::{CacheHit, SingleFlight, TtlCache};

/// Titles per page of a TMDB catalog (`skip` counts titles, not pages).
pub const PAGE_SIZE: u32 = 20;
/// Maximum catalog `skip` offset accepted across TMDB/Cinemeta/HTTP server to prevent deep-pagination DoS.
pub const MAX_SKIP: u32 = 1000;

/// Returns `true` iff `id` strictly matches `^tt[0-9]{1,16}$`.
pub fn is_valid_imdb_id(id: &str) -> bool {
    let Some(digits) = id.strip_prefix("tt") else { return false };
    (1..=16).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The catalogs every source must provide. Ids are stable; names are UI copy.
pub const CATALOGS: &[(&str, &str)] = &[
    ("trending", "Trending"),
    ("popular", "Popular"),
    ("top_rated", "Top Rated"),
    ("new", "New Releases"),
    ("gems", "Hidden Gems"),
    ("classics", "Classics"),
];

/// Page size of shelves the index ranks itself (from Cinemeta pools).
const CURATED_PAGE: usize = 30;
/// Genres mixed into one day's "Classics".
const CLASSIC_GENRES: usize = 3;
/// Short TTL for negative (`404 NotFound`) cache entries.
const NEGATIVE_TTL: Duration = Duration::from_secs(15 * 60);
/// Short TTL for series metadata when Cinemeta renumbering timed out/failed transiently so raw
/// TMDB Season 1 numbering never poisons the cache for hours.
const DEGRADED_META_TTL: Duration = Duration::from_secs(60);
/// Soft deadline on optional Cinemeta episode-renumbering / fallback in TMDB mode so Cinemeta
/// outages never stall TMDB series pages for the full 20s HTTP client timeout.
const CINEMETA_SOFT_TIMEOUT: Duration = Duration::from_millis(3_500);

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error("not found")]
    NotFound,
    #[error("unsupported id {0} (polar-index serves IMDb ids)")]
    UnsupportedId(String),
    #[error("upstream: {0}")]
    Upstream(String),
}

impl From<reqwest::Error> for IndexError {
    fn from(e: reqwest::Error) -> Self {
        // Without the URL: a TMDB v3 key travels in the query string.
        Self::Upstream(e.without_url().to_string())
    }
}

impl From<polar_addon::AddonError> for IndexError {
    fn from(e: polar_addon::AddonError) -> Self {
        Self::Upstream(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, IndexError>;

/// Per-feature toggles for TMDB metadata when a TMDB API key is configured.
/// Turning a module off falls back to Cinemeta/Metahub (or omits TMDB-only sections) for that module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TmdbModules {
    pub trailers: bool,
    pub artwork: bool,
    pub basic_info: bool,
    pub details: bool,
    pub credits: bool,
    pub productions: bool,
    pub networks: bool,
    pub episodes: bool,
    pub more_like_this: bool,
    pub collections: bool,
}

impl Default for TmdbModules {
    fn default() -> Self {
        Self {
            trailers: true,
            artwork: true,
            basic_info: true,
            details: true,
            credits: true,
            productions: true,
            networks: true,
            episodes: true,
            more_like_this: true,
            collections: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct IndexConfig {
    /// TMDB v3 API key or v4 read access token.
    pub tmdb_key: Option<String>,
    /// TMDB language, e.g. `en-US`.
    pub language: Option<String>,
    /// Per-feature TMDB module switches (all enabled by default).
    pub tmdb_modules: TmdbModules,
}

/// Read projection for [`Indexer::meta_with`] (Netflix #451): avoids per-season TMDB fan-out
/// and Cinemeta episode renumbering when the caller only needs display fields (name/poster/backdrop).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaMask {
    /// Name, poster, backdrop, rating, genres (used by `fillUntitled` library hydration).
    Display,
    /// Full title details, logos, cast and trailers, without per-season episode lists.
    Overview,
    /// Everything, including all seasons/episodes renumbered onto IMDb ids.
    Full,
}

enum Backend {
    Tmdb(Box<tmdb::Tmdb>),
    Hosted(hosted::Hosted),
    Cinemeta(cinemeta::Cinemeta),
}

pub(crate) struct IndexerInner {
    pub(crate) backend: Backend,
    modules: TmdbModules,
    /// `Arc`-backed catalog/recommend/search/collection cache (zero deep clone under RwLock).
    catalogs: TtlCache<String, Arc<Vec<MetaPreview>>>,
    catalog_sf: SingleFlight<String, Arc<Vec<MetaPreview>>>,
    /// Dedicated anime discover cache preserving `(items, has_next)` (fixes `has_next=true` bug).
    anime_catalogs: TtlCache<String, Arc<(Vec<MetaPreview>, bool)>>,
    anime_sf: SingleFlight<String, Arc<(Vec<MetaPreview>, bool)>>,
    /// Full `Meta` cache (`None` = short-lived negative 404 entry).
    metas: TtlCache<String, Option<Arc<Meta>>>,
    /// Lightweight `MetaMask::Display` / `Overview` cache so `fillUntitled` never pollutes full `metas`.
    display_metas: TtlCache<String, Option<Arc<Meta>>>,
    /// Cancellation-safe single-flight deduplication for `meta_with`.
    meta_sf: SingleFlight<String, Option<Arc<Meta>>>,
    /// Candidate pools (several upstream pages each), shared by curated shelves.
    pools: TtlCache<String, Arc<OnceCell<Vec<MetaPreview>>>>,
    /// IMDb's episode numbering for TMDB series.
    numbering: cinemeta::Cinemeta,
    /// Other episode orders (TMDB's episode groups), listed and mapped onto `metas`' episodes.
    pub(crate) orders: episode_order::Cache,
    /// People's pages by TMDB id (`None` = negative 404 cache).
    people: TtlCache<u64, Option<Arc<PersonPage>>>,
    people_sf: SingleFlight<u64, Option<Arc<PersonPage>>>,
    /// People search hits by normalized query.
    people_search: TtlCache<String, Arc<Vec<PersonHit>>>,
    people_search_sf: SingleFlight<String, Arc<Vec<PersonHit>>>,
    /// Optional on-device Smart Search index for O(1) local crosswalks, display hydration & kNN fallback.
    smart_search: Option<SmartSearch>,
}

pub struct Indexer {
    pub(crate) inner: Arc<IndexerInner>,
}

impl Indexer {
    pub fn new(config: IndexConfig) -> Self {
        Self::with_client(config, polar_addon::shared_http_client())
    }

    pub fn with_client(config: IndexConfig, http: reqwest::Client) -> Self {
        Self::with_catalog(config, http, None)
    }

    /// Only app processes opt into a hosted index. A server must never proxy itself.
    pub fn for_app(config: IndexConfig, http: reqwest::Client) -> Self {
        Self::with_catalog(config, http, std::env::var("POLAR_CATALOG_URL").ok())
    }

    pub fn with_catalog(config: IndexConfig, http: reqwest::Client, url: Option<String>) -> Self {
        let backend = match (config.tmdb_key.filter(|k| !k.trim().is_empty()), url.filter(|u| !u.trim().is_empty())) {
            (Some(key), _) => Backend::Tmdb(Box::new(tmdb::Tmdb::with_client(key, config.language, http.clone()))),
            (_, Some(url)) => Backend::Hosted(hosted::Hosted::new(&url, http.clone())),
            _ => Backend::Cinemeta(cinemeta::Cinemeta::with_client(http.clone())),
        };
        Self {
            inner: Arc::new(IndexerInner {
                backend,
                modules: config.tmdb_modules,
                catalogs: TtlCache::new(Duration::from_secs(60 * 60), 256),
                catalog_sf: SingleFlight::new(),
                anime_catalogs: TtlCache::new(Duration::from_secs(60 * 60), 128),
                anime_sf: SingleFlight::new(),
                metas: TtlCache::new(Duration::from_secs(6 * 60 * 60), 1024),
                display_metas: TtlCache::new(Duration::from_secs(12 * 60 * 60), 2048),
                meta_sf: SingleFlight::new(),
                pools: TtlCache::new(Duration::from_secs(3 * 60 * 60), 64),
                numbering: cinemeta::Cinemeta::with_client(http),
                orders: episode_order::Cache::new(),
                people: TtlCache::new(Duration::from_secs(6 * 60 * 60), 256),
                people_sf: SingleFlight::new(),
                people_search: TtlCache::new(Duration::from_secs(60 * 60), 128),
                people_search_sf: SingleFlight::new(),
                smart_search: None,
            }),
        }
    }

    /// Attaches the local on-device [`SmartSearch`] index so ID crosswalks (`imdb <-> tmdb`),
    /// `MetaMask::Display` hydration (`fillUntitled`), and offline recommendations short-circuit
    /// locally before touching TMDB/Cinemeta.
    pub fn with_smart_search(mut self, smart_search: SmartSearch) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            if let Backend::Tmdb(t) = &mut inner.backend {
                t.set_smart_search(smart_search.clone());
            }
            inner.smart_search = Some(smart_search);
        }
        self
    }

    /// Human name of the active data source, shown in settings.
    pub fn source(&self) -> &'static str {
        match self.inner.backend {
            Backend::Tmdb(_) => "TMDB",
            Backend::Hosted(_) => "Polarity Index",
            Backend::Cinemeta(_) => "Cinemeta (fallback)",
        }
    }

    /// Partition persisted desktop lists by catalog without writing the operator's URL to disk.
    pub fn hosted_cache_key(&self) -> Option<String> {
        match &self.inner.backend {
            Backend::Hosted(index) => Some(index.cache_key()),
            _ => None,
        }
    }

    /// Whether a TMDB API key is configured.
    pub fn has_tmdb(&self) -> bool {
        matches!(self.inner.backend, Backend::Tmdb(_))
    }

    /// Evergreen Japanese animation catalogs from TMDB `/discover` (cached 1h per shelf/page,
    /// with single-flight coalescing, SWR background refresh, and accurate `has_next`).
    pub async fn anime_discover(
        &self,
        shelf: &str,
        genre: Option<&str>,
        page: u32,
    ) -> Result<(Vec<MetaPreview>, bool)> {
        if !matches!(self.inner.backend, Backend::Tmdb(_)) {
            return Err(IndexError::NotFound);
        }
        let key = format!("anime/{shelf}/{}/{page}", genre.unwrap_or(""));
        match self.inner.anime_catalogs.get_with_freshness(&key) {
            CacheHit::Fresh(hit) => return Ok((*hit).clone()),
            CacheHit::Stale(hit) => {
                if !self.inner.anime_sf.is_inflight(&key) {
                    let inner = Arc::clone(&self.inner);
                    let k = key.clone();
                    let shelf = shelf.to_owned();
                    let genre = genre.map(str::to_owned);
                    tokio::spawn(async move {
                        let _ = fetch_anime_discover(&inner, k, &shelf, genre.as_deref(), page).await;
                    });
                }
                return Ok((*hit).clone());
            }
            CacheHit::Miss => {}
        }
        match fetch_anime_discover(&self.inner, key.clone(), shelf, genre, page).await {
            Ok(arc) => Ok((*arc).clone()),
            Err(IndexError::Upstream(msg)) => match self.inner.anime_catalogs.get_stale(&key) {
                Some(stale) => Ok((*stale).clone()),
                None => Err(IndexError::Upstream(msg)),
            },
            Err(e) => Err(e),
        }
    }

    /// Cached TMDB 16:9 fanart, logos, IMDb id and certification for an anime title.
    pub async fn anime_art(&self, ty: &str, tmdb_id: Option<u64>, imdb_id: Option<&str>) -> Option<TmdbArt> {
        if !self.inner.modules.artwork {
            return None;
        }
        let imdb_id = imdb_id.filter(|id| is_valid_imdb_id(id));
        if tmdb_id.is_none() && imdb_id.is_none() {
            return None;
        }
        let Backend::Tmdb(t) = &self.inner.backend else { return None };
        t.art_for(ty, tmdb_id, imdb_id).await
    }

    /// `genre` narrows a catalog to one genre ("Action", "Sci-Fi", …).
    pub async fn catalog(&self, ty: &str, id: &str, skip: u32, genre: Option<&str>) -> Result<Vec<MetaPreview>> {
        self.catalog_within(ty, id, skip, genre, None).await
    }

    /// Also return the runtimes supplied by a hosted catalog, without fetching each title.
    pub async fn catalog_page(&self, ty: &str, id: &str, skip: u32, genre: Option<&str>) -> Result<IndexPage> {
        if let Backend::Hosted(index) = &self.inner.backend {
            check_type(ty)?;
            if skip > MAX_SKIP {
                return Ok(IndexPage::default());
            }
            return index.page(ty, id, skip, genre).await;
        }
        Ok(IndexPage { metas: self.catalog(ty, id, skip, genre).await?, ..Default::default() })
    }

    /// [`Indexer::catalog`] with an age limit's certification bound (`(country, highest)`), which TMDB's
    /// film `/discover` lists apply ([`tmdb::Tmdb::catalog_within`]); Cinemeta has no ratings and ignores it.
    pub async fn catalog_within(
        &self,
        ty: &str,
        id: &str,
        skip: u32,
        genre: Option<&str>,
        bound: Option<(&str, &str)>,
    ) -> Result<Vec<MetaPreview>> {
        check_type(ty)?;
        if skip > MAX_SKIP {
            return Ok(Vec::new());
        }
        let genre = genre.map(str::trim).filter(|g| !g.is_empty());
        if let Backend::Tmdb(t) = &self.inner.backend {
            // Its own cache: one growing list per catalog, sliced by `skip`.
            return t.catalog_within(ty, id, skip, genre, bound).await;
        }
        if let Backend::Hosted(index) = &self.inner.backend {
            return Ok(index.page(ty, id, skip, genre).await?.metas);
        }
        let key = format!("{ty}/{id}/{}/{skip}", genre.unwrap_or(""));
        match self.inner.catalogs.get_with_freshness(&key) {
            CacheHit::Fresh(hit) => return Ok((*hit).clone()),
            CacheHit::Stale(hit) => {
                if !self.inner.catalog_sf.is_inflight(&key) {
                    let inner = Arc::clone(&self.inner);
                    let k = key.clone();
                    let ty = ty.to_owned();
                    let id = id.to_owned();
                    let genre = genre.map(str::to_owned);
                    tokio::spawn(async move {
                        let _ = fetch_cinemeta_catalog(&inner, k, &ty, &id, skip, genre.as_deref()).await;
                    });
                }
                return Ok((*hit).clone());
            }
            CacheHit::Miss => {}
        }
        match fetch_cinemeta_catalog(&self.inner, key.clone(), ty, id, skip, genre).await {
            Ok(arc) => Ok((*arc).clone()),
            Err(IndexError::Upstream(msg)) => match self.inner.catalogs.get_stale(&key) {
                Some(stale) => Ok((*stale).clone()),
                None => Err(IndexError::Upstream(msg)),
            },
            Err(e) => Err(e),
        }
    }

    /// A recommendation with the shared credit, genre or year when the host supplies one.
    pub async fn recommendation_page(&self, ty: &str, id: &str) -> Result<IndexPage> {
        if let Backend::Hosted(index) = &self.inner.backend {
            check_type(ty)?;
            if !is_valid_imdb_id(id) {
                return Err(IndexError::UnsupportedId(id.into()));
            }
            return index.catalog(ty, "connections", &[("seed", id)]).await;
        }
        Ok(IndexPage { metas: self.recommend(ty, id).await?, ..Default::default() })
    }

    /// Titles like `id`, for "Because you watched …" shelves. Coalesced via single-flight with SWR + LKG.
    pub async fn recommend(&self, ty: &str, id: &str) -> Result<Vec<MetaPreview>> {
        check_type(ty)?;
        if !is_valid_imdb_id(id) {
            return Err(IndexError::UnsupportedId(id.into()));
        }
        let key = format!("{ty}/recommend/{id}");
        match self.inner.catalogs.get_with_freshness(&key) {
            CacheHit::Fresh(hit) => return Ok((*hit).clone()),
            CacheHit::Stale(hit) => {
                if !self.inner.catalog_sf.is_inflight(&key) {
                    let inner = Arc::clone(&self.inner);
                    let k = key.clone();
                    let ty = ty.to_owned();
                    let id = id.to_owned();
                    tokio::spawn(async move {
                        let _ = fetch_recommend(&inner, k, &ty, &id).await;
                    });
                }
                return Ok((*hit).clone());
            }
            CacheHit::Miss => {}
        }
        match fetch_recommend(&self.inner, key.clone(), ty, id).await {
            Ok(arc) => Ok((*arc).clone()),
            Err(IndexError::Upstream(msg)) => match self.inner.catalogs.get_stale(&key) {
                Some(stale) => Ok((*stale).clone()),
                None => Err(IndexError::Upstream(msg)),
            },
            Err(e) => Err(e),
        }
    }

    pub async fn search(&self, ty: &str, query: &str) -> Result<Vec<MetaPreview>> {
        self.search_in(ty, query, None).await
    }

    /// A search narrowed to titles released in `year` where the backend can
    /// (TMDB); Cinemeta's search has no year, so it answers the plain search.
    pub async fn search_in(&self, ty: &str, query: &str, year: Option<u16>) -> Result<Vec<MetaPreview>> {
        check_type(ty)?;
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let year = year.filter(|_| matches!(self.inner.backend, Backend::Tmdb(_)));
        let key = match year {
            Some(y) => format!("{ty}/search/{y}/{}", query.to_lowercase()),
            None => format!("{ty}/search/{}", query.to_lowercase()),
        };
        if let Some(hit) = self.inner.catalogs.get(&key) {
            return Ok((*hit).clone());
        }
        let res = self
            .inner
            .catalog_sf
            .run(key.clone(), || async {
                if let Some(hit) = self.inner.catalogs.get(&key) {
                    return Ok(hit);
                }
                let metas = match &self.inner.backend {
                    Backend::Tmdb(t) => t.search(ty, query, year).await?,
                    Backend::Hosted(index) => index.catalog(ty, "search", &[("search", query)]).await?.metas,
                    Backend::Cinemeta(c) => c.search(ty, query).await?,
                };
                // Short TTL for empty search responses so a transient empty upstream answer never
                // poisons a valid title query (e.g. "south park") for an entire hour.
                let ttl = if metas.is_empty() { Duration::from_secs(60) } else { Duration::from_secs(60 * 60) };
                let kept = self
                    .inner
                    .catalogs
                    .insert_if_valid(key.clone(), Arc::new(metas), ttl, |old, new| catalog_valid(old, new));
                Ok(kept)
            })
            .await;
        match res {
            Ok(arc) => Ok((*arc).clone()),
            Err(IndexError::Upstream(msg)) => match self.inner.catalogs.get_stale(&key) {
                Some(stale) => Ok((*stale).clone()),
                None => Err(IndexError::Upstream(msg)),
            },
            Err(e) => Err(e),
        }
    }

    pub async fn search_people(&self, query: &str) -> Result<Vec<PersonHit>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let Backend::Tmdb(t) = &self.inner.backend else { return Ok(Vec::new()) };
        let key = query.to_lowercase();
        if let Some(hit) = self.inner.people_search.get(&key) {
            return Ok((*hit).clone());
        }
        let res = self
            .inner
            .people_search_sf
            .run(key.clone(), || async {
                if let Some(hit) = self.inner.people_search.get(&key) {
                    return Ok(hit);
                }
                let found = Arc::new(t.search_people(query).await?);
                self.inner.people_search.insert(key.clone(), found.clone());
                Ok(found)
            })
            .await;
        match res {
            Ok(arc) => Ok((*arc).clone()),
            Err(IndexError::Upstream(msg)) => match self.inner.people_search.get_stale(&key) {
                Some(stale) => Ok((*stale).clone()),
                None => Err(IndexError::Upstream(msg)),
            },
            Err(e) => Err(e),
        }
    }

    /// Films in a TMDB collection / franchise (`/collection/{id}`); empty without a TMDB key.
    pub async fn collection(&self, id: u64) -> Result<Vec<MetaPreview>> {
        if !self.inner.modules.collections {
            return Ok(Vec::new());
        }
        let Backend::Tmdb(t) = &self.inner.backend else { return Ok(Vec::new()) };
        let key = format!("collection/{id}");
        match self.inner.catalogs.get_with_freshness(&key) {
            CacheHit::Fresh(hit) => return Ok((*hit).clone()),
            CacheHit::Stale(hit) => {
                if !self.inner.catalog_sf.is_inflight(&key) {
                    let inner = Arc::clone(&self.inner);
                    let k = key.clone();
                    tokio::spawn(async move {
                        if let Backend::Tmdb(t) = &inner.backend {
                            let _ = inner
                                .catalog_sf
                                .run(k.clone(), || async {
                                    let items = Arc::new(t.collection(id).await?);
                                    inner.catalogs.insert(k.clone(), items.clone());
                                    Ok::<Arc<Vec<MetaPreview>>, IndexError>(items)
                                })
                                .await;
                        }
                    });
                }
                return Ok((*hit).clone());
            }
            CacheHit::Miss => {}
        }
        let res = self
            .inner
            .catalog_sf
            .run(key.clone(), || async {
                if let Some(hit) = self.inner.catalogs.get(&key) {
                    return Ok(hit);
                }
                let items = Arc::new(t.collection(id).await?);
                self.inner.catalogs.insert(key.clone(), items.clone());
                Ok(items)
            })
            .await;
        match res {
            Ok(arc) => Ok((*arc).clone()),
            Err(IndexError::Upstream(msg)) => match self.inner.catalogs.get_stale(&key) {
                Some(stale) => Ok((*stale).clone()),
                None => Err(IndexError::Upstream(msg)),
            },
            Err(e) => Err(e),
        }
    }

    pub async fn meta(&self, ty: &str, id: &str) -> Result<Meta> {
        self.meta_with(ty, id, MetaMask::Full).await
    }

    /// Synchronous zero-network RAM cache lookup for previously loaded metadata.
    pub fn cached_meta(&self, ty: &str, id: &str) -> Option<Arc<Meta>> {
        let key = format!("{ty}/{id}");
        if let Some(Some(m)) = self.inner.metas.get_stale(&key) {
            return Some(m);
        }
        if let Some(Some(m)) = self.inner.display_metas.get_stale(&format!("o/{key}")) {
            return Some(m);
        }
        None
    }

    /// Fetch title metadata projected to `mask` ([`MetaMask::Display`] skips Cinemeta episode
    /// renumbering and per-season TMDB fan-out). Always serves from the full cache when warm,
    /// coalesces concurrent misses, supports SWR + LKG fallback, and negatively caches 404s.
    pub async fn meta_with(&self, ty: &str, id: &str, mask: MetaMask) -> Result<Meta> {
        check_type(ty)?;
        if !is_valid_imdb_id(id) {
            return Err(IndexError::UnsupportedId(id.into()));
        }
        let key = format!("{ty}/{id}");
        match self.inner.metas.get_with_freshness(&key) {
            CacheHit::Fresh(hit) => return hit.map(|m| (*m).clone()).ok_or(IndexError::NotFound),
            CacheHit::Stale(Some(hit)) if mask == MetaMask::Full => {
                let sf_key = format!("f/{key}");
                if !self.inner.meta_sf.is_inflight(&sf_key) {
                    let inner = Arc::clone(&self.inner);
                    let ty_s = ty.to_owned();
                    let id_s = id.to_owned();
                    tokio::spawn(async move {
                        let _ = fetch_meta_full(&inner, &ty_s, &id_s, key).await;
                    });
                }
                return Ok((*hit).clone());
            }
            _ => {}
        }
        if mask != MetaMask::Full {
            // Display can also be satisfied by a warm Overview entry.
            let overview_key = format!("o/{key}");
            if let Some(hit) = self.inner.display_metas.get(&overview_key) {
                return hit.map(|m| (*m).clone()).ok_or(IndexError::NotFound);
            }
            let proj_key = if mask == MetaMask::Display { format!("d/{key}") } else { overview_key };
            match self.inner.display_metas.get_with_freshness(&proj_key) {
                CacheHit::Fresh(hit) => return hit.map(|m| (*m).clone()).ok_or(IndexError::NotFound),
                CacheHit::Stale(Some(hit)) => {
                    if !self.inner.meta_sf.is_inflight(&proj_key) {
                        let inner = Arc::clone(&self.inner);
                        let ty_s = ty.to_owned();
                        let id_s = id.to_owned();
                        tokio::spawn(async move {
                            let _ = fetch_meta_proj(&inner, &ty_s, &id_s, key, proj_key, mask).await;
                        });
                    }
                    return Ok((*hit).clone());
                }
                _ => {}
            }
            // Zero-network local Display hydration from the already-loaded 40k Smart Search pack
            // (eliminates `fillUntitled` 1,000+ HTTP call storms on fresh sign-in).
            if mask == MetaMask::Display && !matches!(self.inner.backend, Backend::Hosted(_)) {
                if let Some(ss) = &self.inner.smart_search {
                    if let Some(local) = ss.display_meta_for_imdb(ty, id).await {
                        let arc = Arc::new(local.clone());
                        self.inner.display_metas.insert_with_ttl(
                            proj_key,
                            Some(arc),
                            Duration::from_secs(12 * 60 * 60),
                        );
                        return Ok(local);
                    }
                }
            }
            return match fetch_meta_proj(&self.inner, ty, id, key, proj_key.clone(), mask).await {
                Ok(Some(m)) => Ok((*m).clone()),
                Ok(None) => Err(IndexError::NotFound),
                Err(IndexError::Upstream(msg)) => self
                    .inner
                    .display_metas
                    .get_stale(&proj_key)
                    .flatten()
                    .map(|m| (*m).clone())
                    .ok_or(IndexError::Upstream(msg)),
                Err(e) => Err(e),
            };
        }
        match fetch_meta_full(&self.inner, ty, id, key.clone()).await {
            Ok(Some(m)) => Ok((*m).clone()),
            Ok(None) => Err(IndexError::NotFound),
            Err(IndexError::Upstream(msg)) => {
                self.inner.metas.get_stale(&key).flatten().map(|m| (*m).clone()).ok_or(IndexError::Upstream(msg))
            }
            Err(e) => Err(e),
        }
    }

    pub async fn person(&self, tmdb_id: u64) -> Result<PersonPage> {
        let Backend::Tmdb(_) = &self.inner.backend else { return Err(IndexError::NotFound) };
        match self.inner.people.get_with_freshness(&tmdb_id) {
            CacheHit::Fresh(hit) => return hit.map(|p| (*p).clone()).ok_or(IndexError::NotFound),
            CacheHit::Stale(Some(hit)) => {
                if !self.inner.people_sf.is_inflight(&tmdb_id) {
                    let inner = Arc::clone(&self.inner);
                    tokio::spawn(async move {
                        let _ = fetch_person(&inner, tmdb_id).await;
                    });
                }
                return Ok((*hit).clone());
            }
            _ => {}
        }
        match fetch_person(&self.inner, tmdb_id).await {
            Ok(Some(p)) => Ok((*p).clone()),
            Ok(None) => Err(IndexError::NotFound),
            Err(IndexError::Upstream(msg)) => {
                self.inner.people.get_stale(&tmdb_id).flatten().map(|p| (*p).clone()).ok_or(IndexError::Upstream(msg))
            }
            Err(e) => Err(e),
        }
    }

    /// The IMDb id of a TMDB title, for links that carry TMDB's id (#208). Checks the local
    /// 40k Smart Search crosswalk first (0 network calls; works even without a TMDB key),
    /// then falls back to TMDB when configured.
    pub async fn imdb_for_tmdb(&self, ty: &str, tmdb_id: u64) -> Result<Option<String>> {
        check_type(ty)?;
        if let Some(ss) = &self.inner.smart_search {
            if let Some(id) = ss.imdb_id_for_tmdb(ty, tmdb_id).await {
                return Ok(Some(id));
            }
        }
        match &self.inner.backend {
            Backend::Tmdb(t) => match t.imdb_of(ty, tmdb_id).await {
                Err(IndexError::NotFound) => Ok(None),
                found => found,
            },
            Backend::Hosted(_) | Backend::Cinemeta(_) => Ok(None),
        }
    }

    /// The addon manifest, so the index can also be mounted as a Stremio addon.
    pub fn manifest() -> Manifest {
        let extra = &["search", "skip", "genre"]
            .map(|name| CatalogExtra { name: name.into(), options: None, is_required: false })
            .to_vec();
        let catalogs = ["movie", "series"]
            .into_iter()
            .flat_map(|ty| {
                CATALOGS.iter().map(move |(id, name)| ManifestCatalog {
                    ty: ty.into(),
                    id: (*id).into(),
                    name: Some((*name).into()),
                    extra: extra.clone(),
                })
            })
            .collect();
        Manifest {
            id: "app.getpolar.index".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            name: "Polarity Index".into(),
            description: Some("Movie and series catalogs with full episode metadata.".into()),
            logo: None,
            resources: vec![ManifestResource::Name("catalog".into()), ManifestResource::Name("meta".into())],
            types: vec!["movie".into(), "series".into()],
            catalogs,
            id_prefixes: Some(vec!["tt".into()]),
            behavior_hints: None,
        }
    }
}

async fn pooled(
    inner: &IndexerInner,
    key: String,
    fetch: impl std::future::Future<Output = Result<Vec<MetaPreview>>>,
) -> Result<Vec<MetaPreview>> {
    // A failed fetch leaves the cell empty, so the next ask tries again.
    let cell = inner.pools.get_or_insert_with(key, || Arc::new(OnceCell::new()));
    cell.get_or_try_init(|| fetch).await.cloned()
}

async fn fetch_anime_discover(
    inner: &IndexerInner,
    key: String,
    shelf: &str,
    genre: Option<&str>,
    page: u32,
) -> Result<Arc<(Vec<MetaPreview>, bool)>> {
    let Backend::Tmdb(t) = &inner.backend else { return Err(IndexError::NotFound) };
    inner
        .anime_sf
        .run(key.clone(), || async {
            let (items, has_next) = t.anime_discover(shelf, genre, page).await?;
            let kept = inner.anime_catalogs.insert_if_valid(
                key.clone(),
                Arc::new((items, has_next)),
                Duration::from_secs(60 * 60),
                |old, new| catalog_valid(&old.0, &new.0),
            );
            Ok(kept)
        })
        .await
}

async fn fetch_cinemeta_catalog(
    inner: &IndexerInner,
    key: String,
    ty: &str,
    id: &str,
    skip: u32,
    genre: Option<&str>,
) -> Result<Arc<Vec<MetaPreview>>> {
    let Backend::Cinemeta(c) = &inner.backend else { return Err(IndexError::NotFound) };
    inner
        .catalog_sf
        .run(key.clone(), || async {
            let metas = match id {
                "trending" => c.top(ty, skip, genre).await?,
                "classics" => {
                    let day = curate::today();
                    let genres = match genre {
                        Some(g) => vec![g],
                        None => curate::classic_genres(ty, day, CLASSIC_GENRES),
                    };
                    let lists = futures::future::join_all(
                        genres.iter().map(|g| pooled(inner, format!("{ty}/{g}"), c.pool(ty, Some(g)))),
                    )
                    .await;
                    let lists: Vec<Vec<MetaPreview>> = lists.into_iter().filter_map(|l| l.ok()).collect();
                    paged(curate::classics(&lists, day), skip)
                }
                id if curate::is_curated(id) => {
                    let pool = pooled(inner, format!("{ty}/{}", genre.unwrap_or("")), c.pool(ty, genre)).await?;
                    paged(curate::curate(id, &pool, curate::today()), skip)
                }
                _ => return Err(IndexError::NotFound),
            };
            let kept = inner.catalogs.insert_if_valid(
                key.clone(),
                Arc::new(metas),
                Duration::from_secs(60 * 60),
                |old, new| catalog_valid(old, new),
            );
            Ok(kept)
        })
        .await
}

async fn fetch_recommend(inner: &IndexerInner, key: String, ty: &str, id: &str) -> Result<Arc<Vec<MetaPreview>>> {
    inner
        .catalog_sf
        .run(key.clone(), || async {
            let local_knn = match &inner.smart_search {
                Some(ss) if !matches!(inner.backend, Backend::Hosted(_)) => ss.knn_previews(ty, id, CURATED_PAGE).await,
                _ => Vec::new(),
            };
            let metas = match &inner.backend {
                Backend::Hosted(index) => index.catalog(ty, "connections", &[("seed", id)]).await?.metas,
                Backend::Tmdb(t) if inner.modules.more_like_this => match t.recommendations(ty, id).await {
                    Ok(v) if !v.is_empty() => v,
                    Ok(_) if !local_knn.is_empty() => local_knn,
                    Err(_) if !local_knn.is_empty() => local_knn,
                    other => other?,
                },
                Backend::Tmdb(_) => {
                    if local_knn.len() >= 6 {
                        local_knn
                    } else {
                        cinemeta_recommend(inner, &inner.numbering, ty, id).await?
                    }
                }
                Backend::Cinemeta(c) => {
                    if local_knn.len() >= 6 {
                        local_knn
                    } else {
                        match cinemeta_recommend(inner, c, ty, id).await {
                            Ok(v) if !v.is_empty() => v,
                            Err(_) if !local_knn.is_empty() => local_knn,
                            other => other?,
                        }
                    }
                }
            };
            let kept = inner.catalogs.insert_if_valid(
                key.clone(),
                Arc::new(metas),
                Duration::from_secs(60 * 60),
                |old, new| catalog_valid(old, new),
            );
            Ok(kept)
        })
        .await
}

async fn cinemeta_recommend(
    inner: &IndexerInner,
    c: &cinemeta::Cinemeta,
    ty: &str,
    id: &str,
) -> Result<Vec<MetaPreview>> {
    // Only needs `.preview` (name + genres), NOT full per-season episode lists!
    let key = format!("{ty}/{id}");
    let seed = if let Some(Some(m)) = inner.metas.get(&key) {
        m.preview.clone()
    } else {
        let proj_key = format!("d/{key}");
        let m = fetch_meta_proj(inner, ty, id, key, proj_key, MetaMask::Display).await?.ok_or(IndexError::NotFound)?;
        m.preview.clone()
    };
    let genres: Vec<Option<String>> = seed.genres.iter().take(2).cloned().map(Some).chain([None]).collect();
    let pools = futures::future::join_all(genres.iter().map(|g| {
        let g = g.as_deref();
        pooled(inner, format!("{ty}/{}", g.unwrap_or("")), c.pool(ty, g))
    }));
    // Its sequels and spin-offs, which the popularity pools may not reach.
    let root = similar::name_root(&seed.name);
    let (pools, named) = futures::join!(pools, c.search(ty, &root));
    let mut lists: Vec<Vec<MetaPreview>> = pools.into_iter().filter_map(|l| l.ok()).collect();
    lists.extend(named.ok().map(|n| n.into_iter().filter(|m| similar::same_root(&root, &m.name)).collect()));
    Ok(curate::similar(&seed, &lists, curate::today()).into_iter().take(CURATED_PAGE).collect())
}

async fn fetch_meta_proj(
    inner: &IndexerInner,
    ty: &str,
    id: &str,
    full_key: String,
    proj_key: String,
    mask: MetaMask,
) -> Result<Option<Arc<Meta>>> {
    inner
        .meta_sf
        .run(proj_key.clone(), || async {
            let fetched = match &inner.backend {
                Backend::Tmdb(t) => t.meta_projection(ty, id, mask == MetaMask::Overview).await,
                Backend::Hosted(index) => index.meta(ty, id).await,
                Backend::Cinemeta(c) => c.meta(ty, id).await,
            };
            match fetched {
                Ok(meta) => {
                    let ttl = meta_ttl(&meta, curate::today());
                    let arc = Arc::new(meta);
                    // Add-on indexes return full Meta (with episodes): populate `metas` too so
                    // opening the title right after `fillUntitled` hits cache with 0 network calls!
                    if !matches!(inner.backend, Backend::Tmdb(_)) {
                        let kept = inner.metas.insert_if_valid(full_key, Some(arc.clone()), ttl, |old, new| {
                            match (old, new) {
                                (Some(o), Some(n)) => meta_valid(o, n),
                                _ => true,
                            }
                        });
                        inner.display_metas.insert_with_ttl(proj_key, kept.clone(), ttl);
                        return Ok(kept);
                    }
                    let kept =
                        inner.display_metas.insert_if_valid(proj_key, Some(arc), ttl, |old, new| match (old, new) {
                            (Some(o), Some(n)) => meta_valid(o, n),
                            _ => true,
                        });
                    Ok(kept)
                }
                Err(IndexError::NotFound) => {
                    inner.display_metas.insert_with_ttl(proj_key, None, NEGATIVE_TTL);
                    Ok(None)
                }
                Err(e) => Err(e),
            }
        })
        .await
}

async fn fetch_meta_full(inner: &IndexerInner, ty: &str, id: &str, key: String) -> Result<Option<Arc<Meta>>> {
    inner
        .meta_sf
        .run(format!("f/{key}"), || async {
            let fetched: Result<(Meta, bool)> = match &inner.backend {
                Backend::Tmdb(t) => {
                    let need_fallback = ty == "series"
                        || !inner.modules.artwork
                        || !inner.modules.basic_info
                        || !inner.modules.credits
                        || !inner.modules.details;
                    let fetch_tmdb_eps = ty == "series" && inner.modules.episodes;
                    let (meta, imdb) = if need_fallback {
                        // Cap optional Cinemeta renumbering/fallback with a soft 3.5s deadline so
                        // Cinemeta slowness never blocks TMDB series pages for the full 20s HTTP timeout.
                        let cinemeta_fut = tokio::time::timeout(CINEMETA_SOFT_TIMEOUT, inner.numbering.meta(ty, id));
                        let (m, c) = futures::join!(t.meta_with_episodes(ty, id, fetch_tmdb_eps), cinemeta_fut);
                        (m?, c.ok().and_then(Result::ok))
                    } else {
                        (t.meta_with_episodes(ty, id, fetch_tmdb_eps).await?, None)
                    };
                    let degraded = ty == "series" && imdb.is_none();
                    Ok((apply_tmdb_modules(meta, imdb, &inner.modules), degraded))
                }
                Backend::Hosted(index) => index.meta(ty, id).await.map(|m| (m, false)),
                Backend::Cinemeta(c) => c.meta(ty, id).await.map(|m| (m, false)),
            };
            match fetched {
                Ok((meta, degraded)) => {
                    let ttl = effective_meta_ttl(&meta, curate::today(), degraded);
                    let kept =
                        inner.metas.insert_if_valid(key, Some(Arc::new(meta)), ttl, |old, new| match (old, new) {
                            (Some(o), Some(n)) => meta_valid(o, n),
                            _ => true,
                        });
                    Ok(kept)
                }
                Err(IndexError::NotFound) => {
                    inner.metas.insert_with_ttl(key, None, NEGATIVE_TTL);
                    Ok(None)
                }
                Err(e) => Err(e),
            }
        })
        .await
}

async fn fetch_person(inner: &IndexerInner, tmdb_id: u64) -> Result<Option<Arc<PersonPage>>> {
    let Backend::Tmdb(t) = &inner.backend else { return Err(IndexError::NotFound) };
    inner
        .people_sf
        .run(tmdb_id, || async {
            match t.person(tmdb_id).await {
                Ok(page) => {
                    let arc = Arc::new(page);
                    inner.people.insert(tmdb_id, Some(arc.clone()));
                    Ok(Some(arc))
                }
                Err(IndexError::NotFound) => {
                    inner.people.insert_with_ttl(tmdb_id, None, NEGATIVE_TTL);
                    Ok(None)
                }
                Err(e) => Err(e),
            }
        })
        .await
}

fn paged(list: Vec<MetaPreview>, skip: u32) -> Vec<MetaPreview> {
    list.into_iter().skip(skip as usize).take(CURATED_PAGE).collect()
}

/// Applies per-feature [`TmdbModules`] toggles onto a TMDB `Meta`, gracefully falling back to
/// Cinemeta fields when a module is switched off and renumbering TMDB episodes onto IMDb ids.
fn apply_tmdb_modules(mut meta: Meta, fallback: Option<Meta>, m: &TmdbModules) -> Meta {
    let (is_series, fb) = (meta.preview.ty == "series", fallback.as_ref());
    if is_series {
        if let Some(imdb) = fb {
            meta.videos = if m.episodes {
                polar_addon::numbering::renumber(meta.videos, &imdb.videos)
            } else {
                imdb.videos.clone()
            };
        }
    }
    if !m.trailers {
        (meta.trailer_yt_id, meta.trailer_source) = (None, None);
        meta.extras.clear();
    }
    if !m.artwork {
        let p = &mut meta.preview;
        if let Some(c) = fb {
            (p.poster, p.background, p.logo, p.logos) = (
                c.preview.poster.clone(),
                c.preview.background.clone(),
                c.preview.logo.clone(),
                c.preview.logos.clone(),
            );
        } else if is_valid_imdb_id(&p.id) {
            let id = &p.id;
            p.poster = Some(format!("https://images.metahub.space/poster/medium/{id}/img"));
            p.background = Some(format!("https://images.metahub.space/background/medium/{id}/img"));
            p.logo = Some(format!("https://images.metahub.space/logo/medium/{id}/img"));
            p.logos = p.logo.clone().into_iter().collect();
        } else {
            p.poster = None;
            p.background = None;
            p.logo = None;
            p.logos.clear();
        }
    }
    if !m.basic_info {
        let p = &mut meta.preview;
        (p.description, p.genres, p.imdb_rating) = fb.map_or_else(Default::default, |c| {
            (c.preview.description.clone(), c.preview.genres.clone(), c.preview.imdb_rating.clone())
        });
    }
    if !m.details {
        meta.runtime = fb.and_then(|c| c.runtime.clone());
        meta.preview.certification = fb.and_then(|c| c.preview.certification.clone());
        meta.details = polar_addon::MetaDetails {
            original_language: meta.details.original_language,
            original_title: meta.details.original_title,
            other_titles: meta.details.other_titles,
            studios: meta.details.studios,
            writers: meta.details.writers,
            awards: meta.details.awards,
            votes: meta.details.votes,
            tmdb_id: meta.details.tmdb_id,
            collection: meta.details.collection,
            ..Default::default()
        };
    }
    if !m.credits {
        meta.people.clear();
        meta.crew.clear();
        meta.details.writers.clear();
        (meta.cast, meta.director) = fb.map_or_else(Default::default, |c| (c.cast.clone(), c.director.clone()));
    }
    if (is_series && !m.networks) || (!is_series && !m.productions) {
        meta.details.studios.clear();
    }
    if !m.collections {
        meta.details.collection = None;
    }
    meta
}

fn check_type(ty: &str) -> Result<()> {
    matches!(ty, "movie" | "series").then_some(()).ok_or(IndexError::NotFound)
}

fn catalog_valid(old: &[MetaPreview], new: &[MetaPreview]) -> bool {
    old.is_empty() || (!new.is_empty() && !(old.len() >= 10 && new.len() * 5 < old.len()))
}

fn meta_valid(old: &Meta, new: &Meta) -> bool {
    !(old.preview.ty == "series" && !old.videos.is_empty() && new.videos.is_empty())
}

fn parse_day(date: &str) -> Option<u64> {
    let mut p = date.get(..10)?.split('-').map(|s| s.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y - i64::from(m <= 2);
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    u64::try_from(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468).ok()
}

fn effective_meta_ttl(meta: &Meta, today_day: u64, degraded: bool) -> Duration {
    if degraded {
        DEGRADED_META_TTL
    } else {
        meta_ttl(meta, today_day)
    }
}

fn meta_ttl(meta: &Meta, today_day: u64) -> Duration {
    const LIVE: Duration = Duration::from_secs(45 * 60);
    const DEFAULT: Duration = Duration::from_secs(6 * 60 * 60);
    const SETTLED: Duration = Duration::from_secs(24 * 60 * 60);
    if meta.preview.ty == "series" {
        if meta
            .videos
            .iter()
            .any(|v| v.released.as_deref().and_then(parse_day).is_some_and(|d| d.abs_diff(today_day) <= 2))
        {
            return LIVE;
        }
        let ended = meta
            .details
            .status
            .as_deref()
            .is_some_and(|s| ["ended", "canceled", "cancelled"].iter().any(|k| s.eq_ignore_ascii_case(k)));
        return if ended { SETTLED } else { DEFAULT };
    }
    if meta.details.released.as_deref().and_then(parse_day).is_some_and(|d| today_day.saturating_sub(d) > 180) {
        SETTLED
    } else {
        DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polar_addon::{MetaDetails, Video};

    fn preview(ty: &str) -> MetaPreview {
        MetaPreview { id: "tt0000001".into(), ty: ty.into(), name: "Test Title".into(), ..Default::default() }
    }
    fn test_meta(ty: &str, details: MetaDetails, videos: Vec<Video>) -> Meta {
        Meta { preview: preview(ty), details, videos, ..Default::default() }
    }
    fn ep(id: &str, season: u32, episode: u32, released: Option<&str>) -> Video {
        Video {
            id: id.into(),
            title: format!("Episode {episode}"),
            season,
            episode,
            released: released.map(str::to_owned),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn tmdb_ids_need_a_tmdb_key() {
        let ix = Indexer::new(IndexConfig::default());
        assert_eq!(ix.imdb_for_tmdb("movie", 603).await.unwrap(), None);
        assert!(ix.imdb_for_tmdb("anime", 603).await.is_err());
    }

    #[tokio::test]
    async fn local_smart_search_crosswalk_and_display_meta_skip_network() {
        let ss = SmartSearch::from_loaded(smart_search::tests::build_synthetic_v2(1));
        let ix = Indexer::new(IndexConfig::default()).with_smart_search(ss);
        // Resolves TMDB -> IMDb locally even without a TMDB API key!
        assert_eq!(ix.imdb_for_tmdb("movie", 100).await.unwrap().as_deref(), Some("tt0000001"));
        assert_eq!(ix.imdb_for_tmdb("series", 100).await.unwrap(), None);
        // Resolves MetaMask::Display (`fillUntitled`) locally with 0 HTTP calls!
        let meta = ix.meta_with("movie", "tt0000001", MetaMask::Display).await.unwrap();
        assert_eq!(meta.preview.name, "Dream Vault");
        assert_eq!(meta.details.tmdb_id, Some(100));
    }

    #[test]
    fn meta_ttl_and_data_canary_guards() {
        let today = parse_day("2026-11-22").unwrap();
        let d_status = |s: &str| MetaDetails { status: Some(s.into()), ..Default::default() };
        let d_rel = |r: &str| MetaDetails { released: Some(r.into()), ..Default::default() };
        for (meta, secs) in [
            (test_meta("series", d_status("Ended"), vec![]), 24 * 3600),
            (test_meta("series", MetaDetails::default(), vec![ep("tt1:1:5", 1, 5, Some("2026-11-23"))]), 45 * 60),
            (test_meta("movie", d_rel("2024-01-10"), vec![]), 24 * 3600),
            (test_meta("movie", d_rel("2026-10-15"), vec![]), 6 * 3600),
        ] {
            assert_eq!(meta_ttl(&meta, today), Duration::from_secs(secs));
        }
        // Degraded series fetch (Cinemeta soft-timeout/failure) uses a short 60s TTL instead of hours.
        let ended_series = test_meta("series", d_status("Ended"), vec![]);
        assert_eq!(effective_meta_ttl(&ended_series, today, true), Duration::from_secs(60));
        assert_eq!(effective_meta_ttl(&ended_series, today, false), Duration::from_secs(24 * 3600));

        let prev_show = test_meta("series", MetaDetails::default(), vec![ep("tt1:1:1", 1, 1, None)]);
        let empty_show = test_meta("series", MetaDetails::default(), vec![]);
        assert!(!meta_valid(&prev_show, &empty_show) && meta_valid(&empty_show, &prev_show));
        let pop: Vec<MetaPreview> = (0..12).map(|_| preview("movie")).collect();
        assert!(
            !catalog_valid(&pop, &[]) && !catalog_valid(&pop, &[preview("movie")]) && catalog_valid(&pop, &pop[..5])
        );
    }

    #[tokio::test]
    async fn rejects_invalid_imdb_ids_and_caps_skip() {
        assert!(is_valid_imdb_id("tt1"));
        assert!(is_valid_imdb_id("tt0121955"));
        assert!(is_valid_imdb_id("tt1234567890123456"));
        for bad in [
            "",
            "tt",
            "tt12345678901234567",
            "tt/../account",
            "tt1/../../user?extra=1",
            "tt123abc",
            "tt123?api_key=x",
            "nm0000001",
            "TT1234567",
        ] {
            assert!(!is_valid_imdb_id(bad), "must reject {bad}");
        }

        let ix = Indexer::new(IndexConfig::default());
        for bad in ["tt/../account", "tt1?foo=bar", "tt", "ttabc"] {
            assert!(matches!(ix.meta("movie", bad).await, Err(IndexError::UnsupportedId(_))));
            assert!(matches!(ix.recommend("movie", bad).await, Err(IndexError::UnsupportedId(_))));
            assert!(matches!(ix.episode_orders(bad).await, Err(IndexError::UnsupportedId(_))));
            assert!(matches!(ix.episode_order(bad, "g1").await, Err(IndexError::UnsupportedId(_))));
            assert!(ix.anime_art("series", None, Some(bad)).await.is_none());
        }

        // CORE-32: skip past MAX_SKIP or near u32::MAX returns empty without overflowing or fetching.
        assert!(ix.catalog("movie", "popular", MAX_SKIP + 1, None).await.unwrap().is_empty());
        assert!(ix.catalog("movie", "popular", u32::MAX, None).await.unwrap().is_empty());
    }

    /// Prints the keyless (Cinemeta) row for each seed, for tuning by eye:
    /// `POLAR_RECS_SEEDS=series:tt…,movie:tt… cargo test -p polar-index live_cinemeta_rows -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "needs POLAR_RECS_SEEDS and the network"]
    async fn live_cinemeta_rows() {
        let Ok(seeds) = std::env::var("POLAR_RECS_SEEDS") else { return };
        let index = Indexer::new(IndexConfig::default());
        for seed in seeds.split(',') {
            let (ty, id) = seed.split_once(':').unwrap_or(("series", seed));
            let row = index.recommend(ty, id).await.unwrap();
            let names: Vec<&str> = row.iter().take(20).map(|m| m.name.as_str()).collect();
            println!("\n== {id} ({ty}) {}", names.join(" | "));
        }
    }
}
