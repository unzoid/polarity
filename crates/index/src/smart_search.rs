//! Pure-Rust on-device Smart Search engine (`PSRC v2`).
//!
//! Runs identically across desktop, mobile, 32-bit Android TV, and Apple TV (`crates/ffi`)
//! with zero ONNX or C++ ML dependencies.
//!
//! See `scripts/smart-search/SPEC_V2.md` for the authoritative binary & IPC specification.

mod parser;
mod qenc;
mod simd;
mod text;
mod v2;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use polar_addon::{Meta, MetaPreview};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};

use self::parser::parse_query;
pub use self::text::fold_latin_to_ascii;
use self::text::{norm_title_v2, strip_leading_article};
use self::v2::IndexV2;

const FILE_V2: &str = "polar-search-v2.bin";
const FILE_V1: &str = "polar-search-v1.bin";

/// Default hosted index bundle on GitHub Releases (`smart-search-v2` data release).
/// Override with `POLAR_SMART_SEARCH_URL` or disable remote fetches with `POLAR_SMART_SEARCH_URL=off`.
pub const DEFAULT_URL: &str =
    "https://github.com/unzoid/polarity/releases/download/smart-search-v2/polar-search-v2.bin";
/// Fallback hosted v1 index bundle (`smart-search-v1` data release) used automatically when `smart-search-v2`
/// is unavailable (e.g. HTTP 404 before a v2 bundle is published).
pub const FALLBACK_V1_URL: &str =
    "https://github.com/unzoid/polarity/releases/download/smart-search-v1/polar-search-v1.bin";
/// How long a downloaded bundle is kept before checking for a newer one.
pub const TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const RETRY: Duration = Duration::from_secs(60 * 60);

/// Canonical genre list; bit `1 << i` matches `SPEC_V2.md §2.1`.
pub const CANONICAL_GENRES: [&str; 18] = [
    "Action",
    "Adventure",
    "Animation",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "History",
    "Horror",
    "Music",
    "Mystery",
    "Romance",
    "Sci-Fi",
    "Thriller",
    "War",
    "Western",
];

/// Exact 64-axis Tone & Trope vector order matching `SPEC_V2.md §2.4` (`0..31` match v1 verbatim).
pub const TONE_AXES: [&str; 64] = [
    "comforting",
    "cozy",
    "heartwarming",
    "funny",
    "dark",
    "bleak",
    "scary",
    "gory",
    "violent",
    "intense_action",
    "slow_burn",
    "fast_paced",
    "mind_bending",
    "psychological",
    "romantic",
    "family_friendly",
    "tearjerker",
    "satirical",
    "whodunit",
    "time_loop",
    "single_location",
    "heist",
    "revenge",
    "underdog",
    "political_intrigue",
    "cyberpunk_steampunk",
    "found_family",
    "coming_of_age",
    "christmas_holiday",
    "historical_war",
    "survival",
    "crowd_pleaser",
    // 32..63 (v2 extensions)
    "absurdist",
    "bittersweet",
    "cerebral",
    "eat_the_rich",
    "unreliable_narrator",
    "slice_of_life",
    "isekai",
    "shonen",
    "seinen",
    "dystopian",
    "visually_stunning",
    "bingeable",
    "happy_ending",
    "noir",
    "supernatural",
    "space_opera",
    "monsters_creatures",
    "true_story",
    "melancholic",
    "nostalgic",
    "campy",
    "gritty_realistic",
    "epic_fantasy",
    "mystery_puzzle",
    "enemies_to_lovers",
    "road_trip",
    "workplace_drama",
    "sports_competition",
    "crime_syndicate",
    "female_led",
    "arthouse_indie",
    "music_driven",
];

fn default_limit() -> usize {
    36
}

fn default_true() -> bool {
    true
}

/// Explicit `"Like X, but ..."` pivot launched from CardMenu / TitleView (`SPEC_V2.md §4.1`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SmartPivot {
    pub anchor_id: String,
    #[serde(default)]
    pub anchor_title: Option<String>,
    #[serde(default)]
    pub modifier: String,
}

/// Structured smart-search request (`SPEC_V2.md §4.1`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartSearchRequest {
    pub query: String,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub exclude_signals: Vec<String>,
    #[serde(default = "default_true")]
    pub allow_anime: bool,
    /// Optional parental certification ceiling (`1=G .. 5=NC-17`; `None` = no limit).
    #[serde(default)]
    pub cert_max: Option<u8>,
    /// When true and `cert_max` is `Some`, drop `cert_bucket == 0` (unknown).
    #[serde(default)]
    pub hide_unrated: bool,
    /// Optional explicit `"Like X, but ..."` pivot.
    #[serde(default)]
    pub pivot: Option<SmartPivot>,
    /// When true, bypasses semantic/concept disambiguation and treats `query` as a literal title lookup
    /// without requiring the frontend to inject wrapping double-quotes into `query`.
    #[serde(default)]
    pub force_literal: bool,
}

impl SmartSearchRequest {
    pub fn simple(query: impl Into<String>, limit: usize) -> Self {
        Self {
            query: query.into(),
            limit,
            exclude_signals: Vec::new(),
            allow_anime: true,
            cert_max: None,
            hide_unrated: false,
            pivot: None,
            force_literal: false,
        }
    }
}

/// Classified query intent (`SPEC_V2.md §4.1`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SmartIntent {
    ExactTitle { anchor_id: String, anchor_title: String },
    FuzzyTitle { anchor_id: String, corrected_title: String },
    Person { name: String },
    PivotLike { anchor_id: String, anchor_title: String },
    FilterBrowse,
    SemanticVibe,
}

impl SmartIntent {
    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::ExactTitle { .. } => "exactTitle",
            Self::FuzzyTitle { .. } => "fuzzyTitle",
            Self::Person { .. } => "person",
            Self::PivotLike { .. } => "pivotLike",
            Self::FilterBrowse => "filterBrowse",
            Self::SemanticVibe => "semanticVibe",
        }
    }
}

/// One human-readable, interactively removable intent signal (`SPEC_V2.md §4.1`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SmartSignal {
    pub id: String,
    /// `"tone" | "exclude" | "era" | "country" | "quality" | "media" | "runtime" | "genre" | "entity" | "pivot"`
    pub kind: String,
    pub label: String,
    pub removable: bool,
    pub hard_filter: bool,
}

/// Actionable constraint relaxation suggested when hard filters yield too few matches (`SPEC_V2.md §4.1`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SmartRelaxation {
    pub drop_signal_id: String,
    pub label: String,
    pub hit_count: u32,
}

/// One ranked hit returned by the local smart-search engine (`SPEC_V2.md §4.1`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartHit {
    pub id: String,
    pub tmdb_id: Option<u64>,
    pub anilist_id: Option<u32>,
    pub title: String,
    /// `"movie"`, `"series"`, or `"anime"`.
    pub media_type: String,
    pub is_movie: bool,
    pub year: u16,
    pub runtime: u16,
    pub country: String,
    pub genres: Vec<String>,
    pub acclaim: f32,
    pub notability: f32,
    pub cert_bucket: u8,
    pub score: f32,
    pub exact_title: bool,
    pub match_reasons: Vec<String>,
    pub why_tags: Vec<String>,
}

/// Full local smart-search response (`SPEC_V2.md §4.1`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartSearchOutput {
    pub query: String,
    pub intent: SmartIntent,
    pub confidence: f32,
    pub should_fetch_live_text: bool,
    /// Legacy string alias (`"exact" | "fuzzy" | "semantic"`).
    pub mode: String,
    pub corrected_title: Option<String>,
    pub signals: Vec<SmartSignal>,
    pub relaxations: Vec<SmartRelaxation>,
    pub disambiguation_query: Option<String>,
    pub disambiguation_label: Option<String>,
    pub hits: Vec<SmartHit>,
    pub neighbors: Vec<SmartHit>,
    pub elapsed_ms: f32,
}

impl SmartHit {
    /// Converts a local smart-search hit into a [`MetaPreview`] with Metahub fallback artwork,
    /// certification bucket label, year, and genres so Phase A renders immediately.
    pub fn to_meta_preview(&self) -> MetaPreview {
        let ty = if self.media_type == "movie" || (self.media_type == "anime" && self.is_movie) {
            "movie"
        } else {
            "series"
        };
        let certification = cert_bucket_label(self.cert_bucket).map(str::to_string);
        let poster = if self.id.starts_with("tt") {
            Some(format!("https://images.metahub.space/poster/medium/{}/img", self.id))
        } else {
            None
        };
        let background = if self.id.starts_with("tt") {
            Some(format!("https://images.metahub.space/background/large/{}/img", self.id))
        } else {
            None
        };
        MetaPreview {
            id: self.id.clone(),
            ty: ty.to_string(),
            name: self.title.clone(),
            poster,
            background,
            logo: None,
            logos: Vec::new(),
            description: None,
            release_info: (self.year > 0).then(|| self.year.to_string()),
            imdb_rating: None,
            genres: self.genres.clone(),
            certification,
        }
    }
}

pub fn cert_bucket_label(bucket: u8) -> Option<&'static str> {
    match bucket {
        1 => Some("G"),
        2 => Some("PG"),
        3 => Some("PG-13"),
        4 => Some("R"),
        5 => Some("NC-17"),
        _ => None,
    }
}

pub(crate) fn genres_from_mask(mask: u32) -> Vec<String> {
    CANONICAL_GENRES
        .iter()
        .enumerate()
        .filter(|(i, _)| (mask & (1u32 << i)) != 0)
        .map(|(_, g)| (*g).to_string())
        .collect()
}

/// Loaded in-memory `PSRC v1` or `PSRC v2` index.
pub struct SmartSearchIndex(IndexV2);

impl SmartSearchIndex {
    pub fn from_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < 8 {
            return Err("index too short".into());
        }
        if &raw[0..4] != b"PSRC" {
            return Err("invalid PSRC magic".into());
        }
        let version = u32::from_le_bytes(raw[4..8].try_into().unwrap());
        match version {
            1 => Ok(Self(IndexV2::from_v1_bytes(raw)?)),
            2 => Ok(Self(IndexV2::from_bytes(raw)?)),
            other => Err(format!("unsupported PSRC version {other}")),
        }
    }

    pub fn version(&self) -> u32 {
        self.0.version()
    }

    pub fn encoder_kind(&self) -> u16 {
        self.0.encoder_kind()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn search(&self, query: &str, top_k: usize) -> Vec<SmartHit> {
        self.search_request(&SmartSearchRequest::simple(query, top_k)).hits
    }

    pub fn search_detailed(&self, query: &str, top_k: usize) -> SmartSearchOutput {
        self.search_request(&SmartSearchRequest::simple(query, top_k))
    }

    pub fn search_request(&self, req: &SmartSearchRequest) -> SmartSearchOutput {
        self.0.search_request(req)
    }

    /// Encodes a query into the index's vector space (used by `polar-search-eval --dump-query-vecs`).
    pub fn encode_query_vec(&self, query: &str) -> Vec<f32> {
        self.0.encode_query_vec(query)
    }

    /// Returns non-zero calibrated tone probabilities for a title ID (used by `polar-search-eval`).
    pub fn hit_tones(&self, id: &str) -> HashMap<String, f32> {
        self.0.hit_tones(id)
    }

    pub fn tmdb_id_for_imdb(&self, ty: &str, imdb_id: &str) -> Option<u64> {
        self.0.tmdb_id_for_imdb(ty, imdb_id)
    }

    pub fn imdb_id_for_tmdb(&self, ty: &str, tmdb_id: u64) -> Option<String> {
        self.0.imdb_id_for_tmdb(ty, tmdb_id)
    }

    pub fn display_meta_for_imdb(&self, ty: &str, imdb_id: &str) -> Option<Meta> {
        self.0.display_meta_for_imdb(ty, imdb_id)
    }

    pub fn knn_previews(&self, ty: &str, imdb_id: &str, limit: usize) -> Vec<MetaPreview> {
        self.0.knn_previews(ty, imdb_id, limit)
    }
}

/// Decides whether a user's query looks like a descriptive/natural-language search
/// where semantic smart search should lead ahead of literal title search.
pub fn should_lead_with_smart(query: &str, live_movies: &[MetaPreview], live_series: &[MetaPreview]) -> bool {
    let raw = query.trim();
    if raw.is_empty() {
        return false;
    }
    let norm_q = norm_title_v2(raw);
    let q_stripped = strip_leading_article(&norm_q).unwrap_or(norm_q.as_str());
    let words: Vec<&str> = norm_q.split_whitespace().filter(|w| w.len() > 1).collect();

    let live_has_strong_title = live_movies.iter().take(10).chain(live_series.iter().take(10)).any(|m| {
        let nt = norm_title_v2(&m.name);
        let nt_stripped = strip_leading_article(&nt).unwrap_or(nt.as_str());
        nt == norm_q
            || nt_stripped == q_stripped
            || nt.starts_with(&norm_q)
            || (!words.is_empty() && words.iter().all(|w| nt.contains(w)))
    });
    if live_has_strong_title {
        return false;
    }
    if live_movies.is_empty() && live_series.is_empty() {
        return true;
    }

    let pq = parse_query(raw, &[]);
    if pq.pivot_anchor_phrase.is_some() || pq.is_filter_browse {
        return true;
    }
    let has_compositional = pq.year_range.is_some()
        || pq.max_runtime.is_some()
        || pq.min_runtime.is_some()
        || !pq.neg_axis_groups.is_empty()
        || !pq.negative_text.is_empty()
        || pq.want_top
        || pq.want_gem
        || pq.min_acclaim.is_some();
    if has_compositional {
        return true;
    }
    let descriptor_kinds = usize::from(!pq.boost_axes.is_empty())
        + usize::from(!pq.want_countries.is_empty())
        + usize::from(pq.want_gmask != 0)
        + usize::from(pq.media_filter.is_some())
        + usize::from(pq.want_old || pq.want_recent);
    if descriptor_kinds >= 2 {
        return true;
    }
    words.len() >= 5
}

// ---------------------------------------------------------------------------
// Async cached handle (`SmartSearch`), prefers `polar-search-v2.bin` with v1 fallback.
// ---------------------------------------------------------------------------

struct State {
    index: Option<Arc<SmartSearchIndex>>,
    loaded_path: Option<PathBuf>,
    loaded_from: Option<SystemTime>,
    failed_at: Option<SystemTime>,
    v2_failed_at: Option<SystemTime>,
}

fn resolve_remote_url(override_env: Option<&str>) -> Option<String> {
    match override_env.map(str::trim) {
        Some("") | None => Some(DEFAULT_URL.to_string()),
        Some(v) if matches!(v.to_ascii_lowercase().as_str(), "off" | "none" | "false" | "0") => None,
        Some(v) => Some(v.to_string()),
    }
}

fn resolve_fallback_v1_url(override_env: Option<&str>) -> Option<String> {
    match override_env.map(str::trim) {
        Some("") | None => Some(FALLBACK_V1_URL.to_string()),
        Some(_) => None,
    }
}

/// Async handle to the cached local `polar-search-v2.bin` (with `polar-search-v1.bin` fallback) index.
#[derive(Clone)]
pub struct SmartSearch {
    cache_dir: PathBuf,
    http: reqwest::Client,
    remote_url: Option<String>,
    fallback_v1_url: Option<String>,
    state: Arc<RwLock<State>>,
    download_lock: Arc<Mutex<()>>,
}

impl SmartSearch {
    pub fn with_client(cache_dir: PathBuf, http: reqwest::Client) -> Self {
        let env_url = std::env::var("POLAR_SMART_SEARCH_URL").ok();
        let remote_url = resolve_remote_url(env_url.as_deref());
        let fallback_v1_url = resolve_fallback_v1_url(env_url.as_deref());
        Self::with_urls(cache_dir, http, remote_url, fallback_v1_url)
    }

    fn with_urls(
        cache_dir: PathBuf,
        http: reqwest::Client,
        remote_url: Option<String>,
        fallback_v1_url: Option<String>,
    ) -> Self {
        Self {
            cache_dir,
            http,
            remote_url,
            fallback_v1_url,
            state: Arc::new(RwLock::new(State {
                index: None,
                loaded_path: None,
                loaded_from: None,
                failed_at: None,
                v2_failed_at: None,
            })),
            download_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Builds an in-memory `SmartSearch` pre-seeded with an already-parsed index (zero disk/network I/O).
    #[cfg(test)]
    pub(crate) fn from_loaded(index: SmartSearchIndex) -> Self {
        Self {
            cache_dir: PathBuf::new(),
            http: polar_addon::shared_http_client(),
            remote_url: None,
            fallback_v1_url: None,
            state: Arc::new(RwLock::new(State {
                index: Some(Arc::new(index)),
                loaded_path: None,
                loaded_from: None,
                failed_at: None,
                v2_failed_at: None,
            })),
            download_lock: Arc::new(Mutex::new(())),
        }
    }

    fn override_path(&self) -> Option<PathBuf> {
        let override_path = std::env::var("POLAR_SMART_SEARCH_INDEX").ok()?;
        let p = PathBuf::from(override_path.trim());
        (!p.as_os_str().is_empty()).then_some(p)
    }

    pub fn path(&self) -> PathBuf {
        self.override_path().unwrap_or_else(|| self.cache_dir.join(FILE_V2))
    }

    fn v1_path(&self) -> PathBuf {
        self.cache_dir.join(FILE_V1)
    }

    fn local_candidate_paths(&self) -> Vec<PathBuf> {
        if let Some(p) = self.override_path() {
            vec![p]
        } else {
            vec![self.cache_dir.join(FILE_V2), self.v1_path()]
        }
    }

    /// Non-blocking snapshot of the already-loaded local index (never triggers a network fetch).
    pub fn loaded_snapshot(&self) -> Option<Arc<SmartSearchIndex>> {
        self.state.try_read().ok().and_then(|st| st.index.clone())
    }

    pub async fn tmdb_id_for_imdb(&self, ty: &str, imdb_id: &str) -> Option<u64> {
        let idx = self.state.read().await.index.clone()?;
        idx.tmdb_id_for_imdb(ty, imdb_id)
    }

    pub async fn imdb_id_for_tmdb(&self, ty: &str, tmdb_id: u64) -> Option<String> {
        let idx = self.state.read().await.index.clone()?;
        idx.imdb_id_for_tmdb(ty, tmdb_id)
    }

    pub async fn display_meta_for_imdb(&self, ty: &str, imdb_id: &str) -> Option<Meta> {
        let idx = self.state.read().await.index.clone()?;
        idx.display_meta_for_imdb(ty, imdb_id)
    }

    pub async fn knn_previews(&self, ty: &str, imdb_id: &str, limit: usize) -> Vec<MetaPreview> {
        let Some(idx) = self.state.read().await.index.clone() else {
            return Vec::new();
        };
        idx.knn_previews(ty, imdb_id, limit)
    }

    /// Loads the cached index into memory if present (preferring v2 with v1 fallback),
    /// downloads if missing, refreshes when older than [`TTL`], and attempts a v2 upgrade
    /// when currently serving a cached v1 bundle.
    pub async fn warm(&self) {
        let loaded = self.ensure_loaded(true).await;
        if self.override_path().is_some() {
            return;
        }
        if let Some(idx) = loaded {
            let stale =
                self.state.read().await.loaded_from.and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= TTL);
            if stale || (idx.version() < 2 && self.remote_url.is_some()) {
                self.refresh_from_remote().await;
            }
        }
    }

    pub async fn search(&self, query: &str, top_k: usize) -> Vec<SmartHit> {
        let Some(idx) = self.ensure_loaded(false).await else {
            return Vec::new();
        };
        idx.search(query, top_k)
    }

    pub async fn search_detailed(&self, query: &str, top_k: usize) -> SmartSearchOutput {
        self.search_request(&SmartSearchRequest::simple(query, top_k)).await
    }

    pub async fn search_request(&self, req: &SmartSearchRequest) -> SmartSearchOutput {
        let Some(idx) = self.ensure_loaded(false).await else {
            return SmartSearchOutput {
                query: req.query.clone(),
                intent: SmartIntent::SemanticVibe,
                confidence: 0.0,
                should_fetch_live_text: true,
                mode: "semantic".into(),
                corrected_title: None,
                signals: Vec::new(),
                relaxations: Vec::new(),
                disambiguation_query: None,
                disambiguation_label: None,
                hits: Vec::new(),
                neighbors: Vec::new(),
                elapsed_ms: 0.0,
            };
        };
        idx.search_request(req)
    }

    pub async fn count(&self) -> usize {
        self.state.read().await.index.as_ref().map_or(0, |i| i.len())
    }

    pub async fn size(&self) -> u64 {
        for path in self.local_candidate_paths() {
            if let Ok(meta) = tokio::fs::metadata(&path).await {
                return meta.len();
            }
        }
        0
    }

    pub async fn clear(&self) {
        for path in self.local_candidate_paths() {
            if path.starts_with(&self.cache_dir) {
                let _ = tokio::fs::remove_file(&path).await;
            }
        }
        let mut st = self.state.write().await;
        st.index = None;
        st.loaded_path = None;
        st.loaded_from = None;
        st.failed_at = None;
        st.v2_failed_at = None;
    }

    async fn ensure_loaded(&self, await_download: bool) -> Option<Arc<SmartSearchIndex>> {
        let candidates = self.local_candidate_paths();
        let mut existing: Vec<(PathBuf, SystemTime)> = Vec::with_capacity(candidates.len());
        for cand in candidates {
            if let Some(mtime) = tokio::fs::metadata(&cand).await.ok().and_then(|m| m.modified().ok()) {
                existing.push((cand, mtime));
            }
        }
        let preferred_disk = existing.first();

        {
            let st = self.state.read().await;
            if let Some(idx) = &st.index {
                match preferred_disk {
                    Some((disk_path, disk_mtime)) => {
                        let same_path = st.loaded_path.as_ref() == Some(disk_path);
                        let same_mtime = st.loaded_from == Some(*disk_mtime);
                        if same_path && same_mtime {
                            return Some(Arc::clone(idx));
                        }
                    }
                    None => {
                        // In-memory pre-seeded index (e.g. unit tests) with no backing file on disk
                        if st.loaded_path.is_none() {
                            return Some(Arc::clone(idx));
                        }
                    }
                }
            } else if preferred_disk.is_none() {
                if let Some(failed) = st.failed_at {
                    if failed.elapsed().unwrap_or_default() < RETRY {
                        return None;
                    }
                }
            }
        }

        for (path, mtime) in existing {
            match load_index_blocking(path.clone()).await {
                Ok(idx) => {
                    let arc = Arc::new(idx);
                    tracing::info!(
                        "smart search index v{} loaded ({} titles) from {}",
                        arc.version(),
                        arc.len(),
                        path.display()
                    );
                    let mut st = self.state.write().await;
                    st.index = Some(Arc::clone(&arc));
                    st.loaded_path = Some(path);
                    st.loaded_from = Some(mtime);
                    st.failed_at = None;
                    return Some(arc);
                }
                Err(e) => {
                    tracing::warn!("failed to parse smart search index {}: {e}", path.display());
                }
            }
        }

        if self.remote_url.is_none() && self.fallback_v1_url.is_none() {
            let mut st = self.state.write().await;
            st.failed_at = Some(SystemTime::now());
            return None;
        }

        if await_download {
            self.refresh_from_remote().await
        } else {
            if self.download_lock.try_lock().is_ok() {
                let me = self.clone();
                tokio::spawn(async move {
                    let _ = me.refresh_from_remote().await;
                });
            }
            None
        }
    }

    async fn refresh_from_remote(&self) -> Option<Arc<SmartSearchIndex>> {
        if self.remote_url.is_none() && self.fallback_v1_url.is_none() {
            return self.state.read().await.index.as_ref().map(Arc::clone);
        }
        let _guard = self.download_lock.lock().await;
        let path_v2 = self.cache_dir.join(FILE_V2);
        let path_v1 = self.v1_path();

        let (existing_idx, existing_stale, all_cooling, v2_cooling) = {
            let st = self.state.read().await;
            let stale = st.loaded_from.and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= TTL);
            let all_cool = st.failed_at.is_some_and(|f| f.elapsed().unwrap_or_default() < RETRY);
            let v2_cool = st.v2_failed_at.is_some_and(|f| f.elapsed().unwrap_or_default() < RETRY);
            (st.index.as_ref().map(Arc::clone), stale, all_cool, v2_cool)
        };

        if existing_idx.is_none() && all_cooling {
            return None;
        }
        // Short-circuit if a preceding waiter already loaded a fresh v2 bundle (or no v2 remote exists).
        if let Some(existing) = existing_idx.as_ref() {
            if !existing_stale && (existing.version() >= 2 || self.remote_url.is_none()) {
                return Some(Arc::clone(existing));
            }
        }

        // 1. Try primary remote URL (v2 bundle by default) unless recently failed.
        if let Some(url) = self.remote_url.as_deref() {
            if !v2_cooling || existing_idx.is_none() {
                match self.download_bundle(url, &path_v2).await {
                    Ok(idx) => {
                        let arc = Arc::new(idx);
                        tracing::info!(
                            "smart search index v{} downloaded ({} titles) to {}",
                            arc.version(),
                            arc.len(),
                            path_v2.display()
                        );
                        let mtime = tokio::fs::metadata(&path_v2).await.ok().and_then(|m| m.modified().ok());
                        let mut st = self.state.write().await;
                        st.index = Some(Arc::clone(&arc));
                        st.loaded_path = mtime.map(|_| path_v2);
                        st.loaded_from = mtime;
                        st.failed_at = None;
                        st.v2_failed_at = None;
                        return Some(arc);
                    }
                    Err(e) => {
                        let mut st = self.state.write().await;
                        st.v2_failed_at = Some(SystemTime::now());
                        if let Some(existing) = existing_idx.as_ref() {
                            if !existing_stale {
                                tracing::info!(
                                    "smart search v2 bundle unavailable ({e}); continuing with local v{} index",
                                    existing.version()
                                );
                                return Some(Arc::clone(existing));
                            }
                        }
                        tracing::warn!("smart search bundle download failed: {e}");
                    }
                }
            } else if let Some(existing) = existing_idx.as_ref() {
                if !existing_stale {
                    return Some(Arc::clone(existing));
                }
            }
        }

        // 2. Fallback to v1 release bundle when no local index is loaded or cached v1 is stale.
        if let Some(v1_url) = self.fallback_v1_url.as_deref() {
            if existing_idx.is_none() || existing_stale {
                match self.download_bundle(v1_url, &path_v1).await {
                    Ok(idx) => {
                        let arc = Arc::new(idx);
                        tracing::info!(
                            "smart search fallback index v{} downloaded ({} titles) to {}",
                            arc.version(),
                            arc.len(),
                            path_v1.display()
                        );
                        let mtime = tokio::fs::metadata(&path_v1).await.ok().and_then(|m| m.modified().ok());
                        let mut st = self.state.write().await;
                        st.index = Some(Arc::clone(&arc));
                        st.loaded_path = mtime.map(|_| path_v1);
                        st.loaded_from = mtime;
                        st.failed_at = None;
                        return Some(arc);
                    }
                    Err(e) => {
                        tracing::warn!("smart search v1 fallback download failed: {e}");
                    }
                }
            }
        }

        let mut st = self.state.write().await;
        if st.index.is_none() {
            st.failed_at = Some(SystemTime::now());
        }
        st.index.as_ref().map(Arc::clone)
    }

    async fn download_bundle(&self, url: &str, dest: &Path) -> Result<SmartSearchIndex, String> {
        const MAX_BUNDLE_BYTES: usize = 64 << 20;
        let mut resp = self.http.get(url).send().await.map_err(|e| e.without_url().to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        if resp.content_length().is_some_and(|n| n > MAX_BUNDLE_BYTES as u64) {
            return Err(format!("bundle exceeds {} MiB limit", MAX_BUNDLE_BYTES >> 20));
        }
        let init_cap = resp.content_length().map_or(64 << 10, |n| (n as usize).min(4 << 20)).min(MAX_BUNDLE_BYTES);
        let mut bytes = Vec::with_capacity(init_cap);
        while let Some(chunk) = resp.chunk().await.map_err(|e| e.without_url().to_string())? {
            if bytes.len().saturating_add(chunk.len()) > MAX_BUNDLE_BYTES {
                return Err(format!("bundle exceeds {} MiB limit", MAX_BUNDLE_BYTES >> 20));
            }
            bytes.extend_from_slice(&chunk);
        }
        let parsed = tokio::task::spawn_blocking(move || SmartSearchIndex::from_bytes(&bytes).map(|i| (i, bytes)))
            .await
            .map_err(|e| format!("join: {e}"))??;
        let (index, raw_bytes) = parsed;
        if let Some(parent) = dest.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let tmp = dest.with_extension(format!("bin.tmp.{}", std::process::id()));
        if tokio::fs::write(&tmp, &raw_bytes).await.is_err() || tokio::fs::rename(&tmp, dest).await.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
        }
        Ok(index)
    }
}

async fn load_index_blocking(path: PathBuf) -> Result<SmartSearchIndex, String> {
    const MAX_BUNDLE_BYTES: usize = 64 << 20;
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let file = std::fs::File::open(&path).map_err(|e| format!("read: {e}"))?;
        if file.metadata().ok().is_some_and(|m| m.len() > MAX_BUNDLE_BYTES as u64) {
            return Err(format!("bundle exceeds {} MiB limit", MAX_BUNDLE_BYTES >> 20));
        }
        let mut bytes = Vec::new();
        file.take((MAX_BUNDLE_BYTES as u64) + 1).read_to_end(&mut bytes).map_err(|e| format!("read: {e}"))?;
        if bytes.len() > MAX_BUNDLE_BYTES {
            return Err(format!("bundle exceeds {} MiB limit", MAX_BUNDLE_BYTES >> 20));
        }
        SmartSearchIndex::from_bytes(&bytes)
    })
    .await
    .map_err(|e| format!("join: {e}"))?
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::smart_search::simd::{dot_f32, dot_i8_packed_i4_128, fwht_128, l2_normalize, quantize_i8_128};
    use crate::smart_search::text::{bm25_tokenize_v2, fold_latin_to_ascii, norm_title_v2, stem_v2};
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn z(data: &[u8]) -> Vec<u8> {
        let mut e = ZlibEncoder::new(Vec::new(), Compression::fast());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    fn write_uvarint(mut v: u32, out: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
    }

    fn pack_fwht_i4(raw_vec: &[f32; 128]) -> ([u8; 64], f32) {
        let mut v = *raw_vec;
        l2_normalize(&mut v);
        fwht_128(&mut v);
        let rms = (v.iter().map(|x| x * x).sum::<f32>() / 128.0).sqrt();
        let mx = v.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        let clip = mx.min(3.2 * rms);
        let scale = if clip < 1e-9 { 1.0 } else { clip / 7.0 };
        let mut q = [0i8; 128];
        let mut xhat_sq = 0.0f32;
        for k in 0..128 {
            let qi = (v[k] / scale).round().clamp(-7.0, 7.0) as i8;
            q[k] = qi;
            let xh = f32::from(qi) * scale;
            xhat_sq += xh * xh;
        }
        let n_hat = xhat_sq.sqrt();
        let eff_scale = if n_hat > 1e-12 { scale / n_hat } else { 0.0 };
        let mut packed = [0u8; 64];
        for j in 0..64 {
            let hi = (q[2 * j] + 8) as u8;
            let lo = (q[2 * j + 1] + 8) as u8;
            packed[j] = (hi << 4) | lo;
        }
        (packed, eff_scale)
    }

    /// Builds a complete synthetic `PSRC v2` binary (`encoder_kind == 1` or `2`) using synthetic titles.
    pub(crate) fn build_synthetic_v2(encoder_kind: u16) -> SmartSearchIndex {
        SmartSearchIndex::from_bytes(&build_synthetic_v2_bytes(encoder_kind)).expect("valid synthetic PSRC v2")
    }

    pub(crate) fn build_synthetic_v2_bytes(encoder_kind: u16) -> Vec<u8> {
        let n_docs = 6usize;
        let why_tags = ["Dream heist", "Cozy holiday", "Time loop", "Studio A24"];

        let mut meta_raw = Vec::new();
        meta_raw.extend_from_slice(&(why_tags.len() as u16).to_le_bytes());
        for t in why_tags {
            meta_raw.push(t.len() as u8);
            meta_raw.extend_from_slice(t.as_bytes());
        }

        type TestDoc<'a> = (&'a str, &'a str, &'a str, u32, u16, u16, [u8; 2], u8, u8, u8, u8, [u16; 3]);
        let docs: [TestDoc<'_>; 6] = [
            // 0: Inception-like sci-fi dream heist (movie, PG-13=3)
            (
                "tt0000001",
                "Dream Vault",
                "Le Coffre",
                (1 << 14) | (1 << 0),
                2010,
                148,
                *b"US",
                0,
                (3 << 2) | 1,
                240,
                245,
                [0, 0xFFFF, 0xFFFF],
            ),
            // 1: Funnier dream/time-loop comedy (movie, PG-13=3)
            (
                "tt0000002",
                "Looping Laughs",
                "",
                (1 << 14) | (1 << 3),
                2022,
                102,
                *b"US",
                0,
                (3 << 2) | 1,
                230,
                210,
                [2, 0xFFFF, 0xFFFF],
            ),
            // 2: Cozy holiday movie (G=1)
            (
                "tt0000003",
                "Holiday Hearth",
                "",
                (1 << 3) | (1 << 7),
                1990,
                98,
                *b"US",
                0,
                (1 << 2) | 1,
                215,
                225,
                [1, 0xFFFF, 0xFFFF],
            ),
            // 3: Scary holiday slasher (R=4)
            (
                "tt0000004",
                "Midnight Holiday Slasher",
                "",
                1 << 10,
                2024,
                95,
                *b"US",
                0,
                (4 << 2) | 1,
                150,
                175,
                [0xFFFF; 3],
            ),
            // 4: Anime film (media_type=2, IS_MOVIE=1, PG=2)
            (
                "tt0000005",
                "Amélie Spirit Bath",
                "Spirited Romaji",
                (1 << 2) | (1 << 8),
                2001,
                125,
                *b"JP",
                2,
                (2 << 2) | 1,
                248,
                240,
                [0xFFFF; 3],
            ),
            // 5: Spider-Man hyphenated title collision test + Korean revenge (R=4)
            (
                "tt0000006",
                "Spider-Man: Seoul",
                "Oldboy Alt",
                (1 << 15) | (1 << 4),
                2003,
                120,
                *b"KR",
                0,
                (4 << 2) | 1,
                235,
                220,
                [3, 0xFFFF, 0xFFFF],
            ),
        ];

        let mut pool = Vec::new();
        let mut records = Vec::new();
        for (idx, d) in docs.iter().enumerate() {
            let id_off = pool.len() as u32;
            pool.extend_from_slice(d.0.as_bytes());
            let title_off = pool.len() as u32;
            pool.extend_from_slice(d.1.as_bytes());
            let alt_off = pool.len() as u32;
            pool.extend_from_slice(d.2.as_bytes());

            records.extend_from_slice(&id_off.to_le_bytes());
            records.extend_from_slice(&(d.0.len() as u16).to_le_bytes());
            records.extend_from_slice(&title_off.to_le_bytes());
            records.extend_from_slice(&(d.1.len() as u16).to_le_bytes());
            records.extend_from_slice(&alt_off.to_le_bytes());
            records.extend_from_slice(&(d.2.len() as u16).to_le_bytes());
            records.extend_from_slice(&((100 + idx) as u32).to_le_bytes()); // tmdb
            records.extend_from_slice(&0u32.to_le_bytes()); // anilist
            records.extend_from_slice(&d.3.to_le_bytes()); // gmask
            records.extend_from_slice(&d.4.to_le_bytes()); // year
            records.extend_from_slice(&d.5.to_le_bytes()); // runtime
            records.extend_from_slice(&d.6); // country
            records.push(d.7); // media_type
            records.push(d.8); // meta_flags
            records.push(d.9); // acclaim
            records.push(d.10); // notability
            for wt in d.11 {
                records.extend_from_slice(&wt.to_le_bytes());
            }
            records.extend_from_slice(&[0u8; 2]);
        }
        meta_raw.extend_from_slice(&(pool.len() as u32).to_le_bytes());
        meta_raw.extend_from_slice(&pool);
        meta_raw.extend_from_slice(&records);
        let meta_z = z(&meta_raw);

        // VECS: 3 views × 128d FWHT-int4
        let mut base_vecs = [[0.0f32; 128]; 6];
        base_vecs[0][0] = 1.0; // Dream Vault
        base_vecs[1][0] = 0.7;
        base_vecs[1][1] = 0.7; // Looping Laughs (dream + funny)
        base_vecs[2][2] = 1.0; // Holiday Hearth
        base_vecs[3][2] = 0.8;
        base_vecs[3][3] = 0.6; // Holiday Slasher
        base_vecs[4][4] = 1.0; // Anime film
        base_vecs[5][5] = 1.0; // Korean thriller

        let mut vecs_raw = Vec::new();
        for _view in 0..3 {
            let mut packed_all = Vec::new();
            let mut scales_all = Vec::new();
            for bv in &base_vecs {
                let (p, sc) = pack_fwht_i4(bv);
                packed_all.extend_from_slice(&p);
                scales_all.push(sc);
            }
            vecs_raw.extend_from_slice(&packed_all);
            for sc in scales_all {
                vecs_raw.extend_from_slice(&sc.to_le_bytes());
            }
        }

        // TONE: 6 × 32 bytes (64 4-bit axes)
        let mut tone_raw = vec![0u8; n_docs * 32];
        let set_tone = |buf: &mut [u8], doc: usize, axis_name: &str, nib: u8| {
            let ax = TONE_AXES.iter().position(|&a| a == axis_name).unwrap();
            let byte_idx = doc * 32 + (ax >> 1);
            if (ax & 1) == 0 {
                buf[byte_idx] |= (nib & 0x0F) << 4;
            } else {
                buf[byte_idx] |= nib & 0x0F;
            }
        };
        set_tone(&mut tone_raw, 0, "mind_bending", 15);
        set_tone(&mut tone_raw, 1, "funny", 15);
        set_tone(&mut tone_raw, 1, "time_loop", 15);
        set_tone(&mut tone_raw, 2, "comforting", 15);
        set_tone(&mut tone_raw, 2, "cozy", 15);
        set_tone(&mut tone_raw, 2, "christmas_holiday", 15);
        set_tone(&mut tone_raw, 3, "scary", 15);
        set_tone(&mut tone_raw, 3, "gory", 15);
        set_tone(&mut tone_raw, 3, "christmas_holiday", 15);
        set_tone(&mut tone_raw, 5, "revenge", 15);
        set_tone(&mut tone_raw, 5, "slow_burn", 14);
        let tone_z = z(&tone_raw);

        // BM25F CSR
        let mut bm25_raw = Vec::new();
        for avg in [3.0f32, 2.0, 10.0] {
            bm25_raw.extend_from_slice(&avg.to_le_bytes());
        }
        for _ in 0..n_docs {
            for l in [3u16, 2, 10] {
                bm25_raw.extend_from_slice(&l.to_le_bytes());
            }
        }
        // 1 phrase: "time loop" -> "time_loop"
        bm25_raw.extend_from_slice(&1u32.to_le_bytes());
        bm25_raw.push(9);
        bm25_raw.extend_from_slice(b"time loop");
        bm25_raw.push(9);
        bm25_raw.extend_from_slice(b"time_loop");

        let terms: [(&str, &[(u32, u8)]); 5] = [
            ("christmas", &[(2, 0xA4), (3, 0xA4)]),
            ("dream", &[(0, 0xA8), (1, 0x84)]),
            ("funny", &[(1, 0x88)]),
            ("revenge", &[(5, 0x88)]),
            ("time_loop", &[(1, 0x8C)]),
        ];
        bm25_raw.extend_from_slice(&(terms.len() as u32).to_le_bytes());
        let mut tpool = Vec::new();
        let mut toffs = vec![0u32];
        for (t, _) in terms {
            tpool.extend_from_slice(t.as_bytes());
            toffs.push(tpool.len() as u32);
        }
        bm25_raw.extend_from_slice(&(tpool.len() as u32).to_le_bytes());
        bm25_raw.extend_from_slice(&tpool);
        for o in toffs {
            bm25_raw.extend_from_slice(&o.to_le_bytes());
        }
        for _ in terms {
            bm25_raw.extend_from_slice(&1.5f32.to_le_bytes());
        }
        let mut pstream = Vec::new();
        let mut poffs = vec![0u32];
        for (_, postings) in terms {
            let mut prev = 0u32;
            for &(doc_id, payload) in postings {
                write_uvarint(doc_id - prev, &mut pstream);
                prev = doc_id;
                pstream.push(payload);
            }
            poffs.push(pstream.len() as u32);
        }
        for o in poffs {
            bm25_raw.extend_from_slice(&o.to_le_bytes());
        }
        bm25_raw.extend_from_slice(&pstream);
        let bm25_z = z(&bm25_raw);

        // ENTS CSR: "a24" -> doc 5, "christopher nolan" -> doc 0
        let mut ents_raw = Vec::new();
        let ent_list: [(&str, u8, &[u32]); 2] = [("a24", 2, &[5]), ("christopher nolan", 1, &[0])];
        ents_raw.extend_from_slice(&(ent_list.len() as u32).to_le_bytes());
        let mut epool = Vec::new();
        let mut eoffs = vec![0u32];
        for (name, _, _) in ent_list {
            epool.extend_from_slice(name.as_bytes());
            eoffs.push(epool.len() as u32);
        }
        ents_raw.extend_from_slice(&(epool.len() as u32).to_le_bytes());
        ents_raw.extend_from_slice(&epool);
        for o in eoffs {
            ents_raw.extend_from_slice(&o.to_le_bytes());
        }
        for (_, kind, _) in ent_list {
            ents_raw.push(kind);
        }
        let mut dstream = Vec::new();
        let mut doffs = vec![0u32];
        for (_, _, docs_ref) in ent_list {
            let mut prev = 0u32;
            for &di in docs_ref {
                write_uvarint(di - prev, &mut dstream);
                prev = di;
            }
            doffs.push(dstream.len() as u32);
        }
        for o in doffs {
            ents_raw.extend_from_slice(&o.to_le_bytes());
        }
        ents_raw.extend_from_slice(&dstream);
        let ents_z = z(&ents_raw);

        // GRPH: doc 0 -> neighbor doc 1 (sim=0.90)
        let mut grph_raw = Vec::new();
        grph_raw.push(2u8); // u16 ids
        grph_raw.push(20u8);
        let row_offs = [0u32, 1, 1, 1, 1, 1, 1];
        for o in row_offs {
            grph_raw.extend_from_slice(&o.to_le_bytes());
        }
        grph_raw.extend_from_slice(&1u16.to_le_bytes());
        grph_raw.push(115u8); // sim ~0.90, not same franchise
        let grph_z = z(&grph_raw);

        // QENC
        let vocab = ["[UNK]", "[CLS]", "[SEP]", "dream", "funnier", "funny", "christmas", "scary", "revenge", "anime"];
        let mut qenc_raw = Vec::new();
        qenc_raw.extend_from_slice(&encoder_kind.to_le_bytes());
        qenc_raw.extend_from_slice(&128u16.to_le_bytes());
        qenc_raw.extend_from_slice(&(vocab.len() as u32).to_le_bytes());
        qenc_raw.extend_from_slice(&[0u8; 8]);
        qenc_raw.extend_from_slice(&0u32.to_le_bytes()); // unk
        qenc_raw.extend_from_slice(&1u32.to_le_bytes()); // cls
        qenc_raw.extend_from_slice(&2u32.to_le_bytes()); // sep
        let mut vpool = Vec::new();
        let mut voffs = vec![0u32];
        for w in vocab {
            vpool.extend_from_slice(w.as_bytes());
            voffs.push(vpool.len() as u32);
        }
        qenc_raw.extend_from_slice(&(vpool.len() as u32).to_le_bytes());
        qenc_raw.extend_from_slice(&vpool);
        for o in voffs {
            qenc_raw.extend_from_slice(&o.to_le_bytes());
        }

        if encoder_kind == 1 {
            // Tier 2A
            qenc_raw.extend_from_slice(&0u32.to_le_bytes()); // n_phrases
            qenc_raw.extend_from_slice(&0u32.to_le_bytes()); // pool_len
            qenc_raw.extend_from_slice(&0u32.to_le_bytes()); // offsets[0]
            qenc_raw.push(8u8); // emb_bits=8
            qenc_raw.extend_from_slice(&[0u8; 3]);
            for _ in 0..vocab.len() {
                qenc_raw.extend_from_slice(&1.0f32.to_le_bytes());
            }
            let mut weights = vec![0i8; vocab.len() * 128];
            weights[3 * 128] = 127; // dream -> dim 0
            weights[4 * 128 + 1] = 127; // funnier -> dim 1
            weights[5 * 128 + 1] = 127; // funny -> dim 1
            weights[6 * 128 + 2] = 127; // christmas -> dim 2
            weights[7 * 128 + 3] = 127; // scary -> dim 3
            weights[9 * 128 + 4] = 127; // anime -> dim 4
            weights[8 * 128 + 5] = 127; // revenge -> dim 5
            qenc_raw.extend(weights.iter().map(|&w| w as u8));
            for _ in 0..vocab.len() {
                qenc_raw.extend_from_slice(&(1.0f32 / 127.0).to_le_bytes());
            }
        } else {
            // Tier 2B (tiny L=1, H=16, FFN=32, Heads=2, MaxSeq=16, OutDim=128 synthetic transformer)
            let n_layers = 1u16;
            let h = 16usize;
            let ffn = 32usize;
            let n_heads = 2u16;
            let max_seq = 16usize;
            qenc_raw.extend_from_slice(&n_layers.to_le_bytes());
            qenc_raw.extend_from_slice(&(h as u16).to_le_bytes());
            qenc_raw.extend_from_slice(&(ffn as u16).to_le_bytes());
            qenc_raw.extend_from_slice(&n_heads.to_le_bytes());
            qenc_raw.extend_from_slice(&(max_seq as u16).to_le_bytes());
            qenc_raw.push(8u8); // emb_bits
            qenc_raw.push(1u8); // use_cls_sep
            qenc_raw.extend_from_slice(&1e-5_f32.to_le_bytes());

            let mut tok_emb = vec![0i8; vocab.len() * h];
            for (tid, _) in vocab.iter().enumerate() {
                tok_emb[tid * h + (tid % h)] = 100;
            }
            qenc_raw.extend(tok_emb.iter().map(|&v| v as u8));
            for _ in 0..vocab.len() {
                qenc_raw.extend_from_slice(&0.01f32.to_le_bytes());
            }
            // pos_emb
            for _ in 0..(max_seq * h) {
                qenc_raw.extend_from_slice(&0.0f32.to_le_bytes());
            }
            // emb_ln_w / b
            for _ in 0..h {
                qenc_raw.extend_from_slice(&1.0f32.to_le_bytes());
            }
            for _ in 0..h {
                qenc_raw.extend_from_slice(&0.0f32.to_le_bytes());
            }
            // Layer 0 (zero weights -> pure residual path, tests full transformer execution)
            let write_linear = |buf: &mut Vec<u8>, out_d: usize, in_d: usize| {
                buf.extend(std::iter::repeat_n(0u8, out_d * in_d));
                for _ in 0..out_d {
                    buf.extend_from_slice(&0.01f32.to_le_bytes());
                }
                for _ in 0..out_d {
                    buf.extend_from_slice(&0.0f32.to_le_bytes());
                }
            };
            for _ in 0..h {
                qenc_raw.extend_from_slice(&1.0f32.to_le_bytes());
            }
            for _ in 0..h {
                qenc_raw.extend_from_slice(&0.0f32.to_le_bytes());
            }
            write_linear(&mut qenc_raw, h, h); // wq
            write_linear(&mut qenc_raw, h, h); // wk
            write_linear(&mut qenc_raw, h, h); // wv
            write_linear(&mut qenc_raw, h, h); // wo
            for _ in 0..h {
                qenc_raw.extend_from_slice(&1.0f32.to_le_bytes());
            }
            for _ in 0..h {
                qenc_raw.extend_from_slice(&0.0f32.to_le_bytes());
            }
            write_linear(&mut qenc_raw, ffn, h); // w1
            write_linear(&mut qenc_raw, h, ffn); // w2
                                                 // final_ln
            for _ in 0..h {
                qenc_raw.extend_from_slice(&1.0f32.to_le_bytes());
            }
            for _ in 0..h {
                qenc_raw.extend_from_slice(&0.0f32.to_le_bytes());
            }
            // proj_w [128, h] + proj_b [128]
            for r in 0..128 {
                for c in 0..h {
                    let val = if r == c { 1.0f32 } else { 0.0f32 };
                    qenc_raw.extend_from_slice(&val.to_le_bytes());
                }
            }
            for _ in 0..128 {
                qenc_raw.extend_from_slice(&0.0f32.to_le_bytes());
            }
        }
        let qenc_z = z(&qenc_raw);

        // Assemble PSRC v2 file
        let sec_entries: [(&[u8; 4], u32, &[u8], usize); 7] = [
            (b"META", 1, &meta_z, meta_raw.len()),
            (b"VECS", 0, &vecs_raw, vecs_raw.len()),
            (b"TONE", 1, &tone_z, tone_raw.len()),
            (b"BM25", 1, &bm25_z, bm25_raw.len()),
            (b"ENTS", 1, &ents_z, ents_raw.len()),
            (b"GRPH", 1, &grph_z, grph_raw.len()),
            (b"QENC", 1, &qenc_z, qenc_raw.len()),
        ];
        let dir_offset = 48u32;
        let mut file = Vec::new();
        file.extend_from_slice(b"PSRC");
        file.extend_from_slice(&2u32.to_le_bytes()); // version
        file.extend_from_slice(&0x0Fu32.to_le_bytes()); // all flags incl FWHT
        file.extend_from_slice(&(n_docs as u32).to_le_bytes());
        file.extend_from_slice(&128u16.to_le_bytes());
        file.extend_from_slice(&3u16.to_le_bytes());
        file.extend_from_slice(&64u16.to_le_bytes());
        file.extend_from_slice(&encoder_kind.to_le_bytes());
        file.extend_from_slice(&(sec_entries.len() as u32).to_le_bytes());
        file.extend_from_slice(&dir_offset.to_le_bytes());
        file.extend_from_slice(&1_700_000_000u64.to_le_bytes());
        file.extend_from_slice(&[0u8; 8]);

        let mut cur_off = (48 + sec_entries.len() * 32) as u64;
        for (tag, codec, data, raw_len) in &sec_entries {
            file.extend_from_slice(*tag);
            file.extend_from_slice(&codec.to_le_bytes());
            file.extend_from_slice(&cur_off.to_le_bytes());
            file.extend_from_slice(&(data.len() as u64).to_le_bytes());
            file.extend_from_slice(&(*raw_len as u64).to_le_bytes());
            cur_off += data.len() as u64;
        }
        for (_, _, data, _) in &sec_entries {
            file.extend_from_slice(data);
        }

        file
    }

    #[test]
    fn fwht_128_preserves_inner_product_and_simd_matches_scalar() {
        let mut a = [0.0f32; 128];
        let mut b = [0.0f32; 128];
        for i in 0..128 {
            a[i] = ((i as f32) * 0.13).sin();
            b[i] = ((i as f32) * 0.27).cos();
        }
        l2_normalize(&mut a);
        l2_normalize(&mut b);
        let orig_dot = dot_f32(&a, &b);

        let mut fa = a;
        let mut fb = b;
        fwht_128(&mut fa);
        fwht_128(&mut fb);
        let fwht_dot = dot_f32(&fa, &fb);
        assert!((orig_dot - fwht_dot).abs() < 1e-5, "FWHT must preserve inner product: {orig_dot} vs {fwht_dot}");

        let (packed, eff_scale) = pack_fwht_i4(&b);
        let (q_i8, q_scale) = quantize_i8_128(&fa);
        let approx = (dot_i8_packed_i4_128(&q_i8, &packed) as f32) * (q_scale * eff_scale);
        assert!((orig_dot - approx).abs() < 0.03, "FWHT int4 cosine close to exact: {orig_dot} vs {approx}");
    }

    #[test]
    fn v2_text_normalization_diacritics_and_safe_stemmer() {
        assert_eq!(fold_latin_to_ascii("Amélie"), "amelie");
        assert_eq!(norm_title_v2("Léon: The Professional"), "leon the professional");
        assert_eq!(norm_title_v2("Spider-Man"), "spider man");
        assert_eq!(stem_v2("series"), "series");
        assert_eq!(stem_v2("movies"), "movie");
        assert_eq!(stem_v2("breaking"), "breaking");
        assert_eq!(stem_v2("cooking"), "cook");
        let lex = HashMap::from([("eat the rich".into(), "eat_the_rich".into())]);
        let toks = bm25_tokenize_v2("Schindler's 90's eat the rich series", &lex);
        assert!(toks.contains(&"schindler".to_string()));
        assert!(toks.contains(&"90s".to_string()));
        assert!(toks.contains(&"eat_the_rich".to_string()));
        assert!(toks.contains(&"series".to_string()));
    }

    #[test]
    fn v2_tier2a_pivot_negation_entities_and_filters_work() {
        let idx = build_synthetic_v2(1);
        assert_eq!(idx.version(), 2);
        assert_eq!(idx.encoder_kind(), 1);

        // 1. Relational pivot: "like Dream Vault but funnier" -> Looping Laughs #1 (excluding anchor!)
        let pivot = idx.search_detailed("like Dream Vault but funnier", 5);
        assert!(matches!(pivot.intent, SmartIntent::PivotLike { .. }));
        assert_eq!(pivot.hits[0].id, "tt0000002");
        assert!(pivot.hits.iter().all(|h| h.id != "tt0000001"));

        // 2. Scope-aware negation: "christmas movie not too scary" -> Holiday Hearth #1, NOT Slasher!
        let neg = idx.search_detailed("christmas movie not too scary", 5);
        assert_eq!(neg.hits[0].id, "tt0000003");
        assert!(neg.signals.iter().any(|s| s.id == "exclude:scary"));

        // 3. Entity CSR: "a24 slow burn revenge" -> Spider-Man: Seoul #1
        let ent = idx.search_detailed("a24 slow burn revenge", 5);
        assert_eq!(ent.hits[0].id, "tt0000006");
        assert!(ent.signals.iter().any(|s| s.kind == "entity"));

        // 4. Diacritic-folded alt/primary title & hyphen splitting
        let amelie = idx.search_detailed("Amelie Spirit Bath", 3);
        assert!(matches!(amelie.intent, SmartIntent::ExactTitle { .. }));
        assert_eq!(amelie.hits[0].id, "tt0000005");

        let spidey = idx.search_detailed("spider man seoul", 3);
        assert_eq!(spidey.hits[0].id, "tt0000006");

        // 5. Parental cert_max + anime movie compound filter
        let mut req = SmartSearchRequest::simple("anime movie", 5);
        req.cert_max = Some(2); // PG max
        let kid = idx.search_request(&req);
        assert_eq!(kid.hits.len(), 1);
        assert_eq!(kid.hits[0].id, "tt0000005");

        // 6. Zero-result relaxation suggestions
        let relax_req = SmartSearchRequest::simple("anime movie 1990s", 5);
        let relaxed = idx.search_request(&relax_req);
        assert!(relaxed.hits.is_empty());
        assert!(!relaxed.relaxations.is_empty());

        // 7. Quoted literal disambiguation bypasses ambiguity heuristics (#32-1)
        let quoted = idx.search_detailed("\"Dream Vault\"", 5);
        assert!(matches!(quoted.intent, SmartIntent::ExactTitle { .. }));
        assert!(quoted.should_fetch_live_text);
        assert_eq!(quoted.hits[0].id, "tt0000001");

        // 8. Pivot preserves leading media filter & bare pivot keeps empty modifier (#32-2)
        let anime_pivot = idx.search_detailed("anime like Dream Vault", 5);
        assert!(matches!(anime_pivot.intent, SmartIntent::PivotLike { .. }));
        assert!(anime_pivot.signals.iter().any(|s| s.id == "media:anime"));
        assert!(anime_pivot.hits.iter().all(|h| h.media_type == "anime"));

        let bare_pivot = idx.search_detailed("like Dream Vault", 5);
        assert!(matches!(bare_pivot.intent, SmartIntent::PivotLike { .. }));
        assert_eq!(bare_pivot.hits[0].id, "tt0000002");

        // 9. Unresolved pivot anchor (studio entity) retains anchor tokens for Entity CSR (#32-3)
        let studio_pivot = idx.search_detailed("like a24 but revenge", 5);
        assert!(matches!(studio_pivot.intent, SmartIntent::SemanticVibe));
        assert!(studio_pivot.signals.iter().any(|s| s.id == "entity:a24"));
        assert_eq!(studio_pivot.hits[0].id, "tt0000006");

        // 10. Multi-word & coordinated ("or") negation clause scope (#54-1)
        let coord_neg = idx.search_detailed("comedy movie not crude or gory", 5);
        assert!(coord_neg.signals.iter().any(|s| s.id == "exclude:gory"));
        assert!(!coord_neg.signals.iter().any(|s| s.id == "tone:gory"));
        assert_ne!(coord_neg.hits[0].id, "tt0000004"); // Holiday Slasher (gory=15) pushed down

        let ott_neg = idx.search_detailed("spy thriller without over the top action", 5);
        assert!(ott_neg.signals.iter().any(|s| s.id == "exclude:action"));
        assert!(!ott_neg.signals.iter().any(|s| s.id == "genre:action"));

        let int_neg = idx.search_detailed("detective movie without intense action", 5);
        assert!(int_neg.signals.iter().any(|s| s.id == "exclude:action"));
        assert!(!int_neg.signals.iter().any(|s| s.id == "genre:action"));
    }

    #[test]
    fn v2_tier2b_transformer_loads_and_encodes() {
        let idx = build_synthetic_v2(2);
        assert_eq!(idx.version(), 2);
        assert_eq!(idx.encoder_kind(), 2);
        let qv = idx.encode_query_vec("dream funnier");
        assert_eq!(qv.len(), 128);
        let norm: f32 = qv.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4, "FWHT(L2-normed) query vec must stay unit norm: {norm}");
        let out = idx.search_detailed("dream funnier", 3);
        assert!(!out.hits.is_empty());
    }

    #[test]
    fn resolve_remote_url_defaults_overrides_and_disables() {
        assert_eq!(resolve_remote_url(None).as_deref(), Some(DEFAULT_URL));
        assert_eq!(resolve_remote_url(Some("   ")).as_deref(), Some(DEFAULT_URL));
        assert_eq!(
            resolve_remote_url(Some("https://cdn.example.com/polar-search-v2.bin")).as_deref(),
            Some("https://cdn.example.com/polar-search-v2.bin")
        );
        for off in ["off", "OFF", "none", "false", "0"] {
            assert_eq!(resolve_remote_url(Some(off)), None);
        }
    }

    #[test]
    fn v2_local_crosswalk_display_meta_and_knn_work() {
        let idx = build_synthetic_v2(1);
        assert_eq!(idx.tmdb_id_for_imdb("movie", "tt0000001"), Some(100));
        assert_eq!(idx.tmdb_id_for_imdb("series", "tt0000001"), None);
        assert_eq!(idx.imdb_id_for_tmdb("movie", 100).as_deref(), Some("tt0000001"));
        assert_eq!(idx.imdb_id_for_tmdb("series", 100), None);

        let meta = idx.display_meta_for_imdb("movie", "tt0000001").expect("display meta");
        assert_eq!(meta.preview.name, "Dream Vault");
        assert_eq!(meta.preview.release_info.as_deref(), Some("2010"));
        assert_eq!(meta.details.tmdb_id, Some(100));
        assert!(meta.preview.poster.as_deref().unwrap().contains("tt0000001"));

        let knn = idx.knn_previews("movie", "tt0000001", 10);
        assert_eq!(knn.len(), 1);
        assert_eq!(knn[0].id, "tt0000002");
    }

    #[test]
    fn smart_intent_serializes_camel_case_fields() {
        let exact = SmartIntent::ExactTitle { anchor_id: "tt0000001".into(), anchor_title: "Dream Vault".into() };
        let exact_json = serde_json::to_value(&exact).unwrap();
        assert_eq!(
            exact_json,
            serde_json::json!({
                "kind": "exactTitle",
                "anchorId": "tt0000001",
                "anchorTitle": "Dream Vault",
            })
        );
        assert_eq!(serde_json::from_value::<SmartIntent>(exact_json).unwrap(), exact);

        let fuzzy = SmartIntent::FuzzyTitle { anchor_id: "tt0000002".into(), corrected_title: "Looping Laughs".into() };
        let fuzzy_json = serde_json::to_value(&fuzzy).unwrap();
        assert_eq!(
            fuzzy_json,
            serde_json::json!({
                "kind": "fuzzyTitle",
                "anchorId": "tt0000002",
                "correctedTitle": "Looping Laughs",
            })
        );
        assert_eq!(serde_json::from_value::<SmartIntent>(fuzzy_json).unwrap(), fuzzy);

        let pivot = SmartIntent::PivotLike { anchor_id: "tt0000003".into(), anchor_title: "Holiday Hearth".into() };
        let pivot_json = serde_json::to_value(&pivot).unwrap();
        assert_eq!(
            pivot_json,
            serde_json::json!({
                "kind": "pivotLike",
                "anchorId": "tt0000003",
                "anchorTitle": "Holiday Hearth",
            })
        );
        assert_eq!(serde_json::from_value::<SmartIntent>(pivot_json).unwrap(), pivot);
    }

    /// Builds a ~38-doc realistic high-DF PSRC v2 fixture covering tricky exact titles, multi-part
    /// franchises, missing animated TV series (`South Park` movie-only + franchise entity),
    /// Python-normalized apostrophe entities, and competing high-similarity `"Similar vibe"` graph edges.
    fn build_intent_routing_v2() -> SmartSearchIndex {
        type DocSpec<'a> = (&'a str, &'a str, &'a str, u32, u16, u8, u8, u8, [u8; 2], usize);
        // (id, title, alt, gmask, year, media_type, notability_u8, acclaim_u8, country, vec_dim)
        let docs: Vec<DocSpec<'_>> = vec![
            // 0..5: Dune franchise + near-title distractor + 1984 distractor
            ("tt1160419", "Dune", "", (1 << 14) | (1 << 1), 2021, 0, 214, 210, *b"US", 0),
            ("tt0087182", "Dune", "", (1 << 14) | (1 << 1), 1984, 0, 204, 185, *b"US", 0),
            ("tt15239678", "Dune: Part Two", "", (1 << 14) | (1 << 1), 2024, 0, 208, 205, *b"US", 0),
            ("tt10466872", "Dune: Prophecy", "", (1 << 14) | (1 << 6), 2024, 1, 172, 160, *b"US", 0),
            ("tt0142032", "Frank Herbert's Dune", "", (1 << 14) | (1 << 1), 2000, 1, 158, 175, *b"US", 0),
            ("tt0058625", "The Woman in the Dunes", "", 1 << 6, 1964, 0, 168, 180, *b"JP", 1),
            // 6..7: Unrelated high-sim sci-fi neighbors for Dune
            ("tt1856101", "Blade Runner 2049", "", 1 << 14, 2017, 0, 220, 215, *b"US", 0),
            ("tt2543164", "Arrival", "", 1 << 14, 2016, 0, 218, 215, *b"US", 0),
            // 8: South Park movie ONLY (TV series tt0121955 intentionally omitted to simulate PC index gap!)
            ("tt0158983", "South Park: Bigger, Longer & Uncut", "", (1 << 2) | (1 << 3), 1999, 0, 189, 165, *b"US", 2),
            // 9..28: Tricky exact/colliding titles
            ("tt5753856", "Dark", "", (1 << 14) | (1 << 12), 2017, 1, 194, 180, *b"DE", 3),
            ("tt1798709", "Her", "", (1 << 14) | (1 << 13), 2013, 0, 215, 210, *b"US", 4),
            ("tt1049413", "Up", "", (1 << 2) | (1 << 1), 2009, 0, 224, 220, *b"US", 5),
            ("tt0780504", "Drive", "", (1 << 4) | (1 << 6), 2011, 0, 212, 200, *b"US", 6),
            ("tt0475784", "Westworld", "", (1 << 14) | (1 << 17), 2016, 1, 200, 175, *b"US", 7),
            ("tt0070909", "Westworld", "", (1 << 14) | (1 << 17), 1973, 0, 179, 165, *b"US", 7),
            ("tt0364569", "Oldboy", "", (1 << 15) | (1 << 4), 2003, 0, 206, 205, *b"KR", 8),
            ("tt1321511", "Oldboy", "", (1 << 15) | (1 << 4), 2013, 0, 160, 145, *b"US", 8),
            ("tt2085059", "Black Mirror", "", (1 << 14) | (1 << 15), 2011, 1, 207, 225, *b"GB", 9),
            ("tt9495224", "Black Mirror: Bandersnatch", "", (1 << 14) | (1 << 15), 2018, 0, 166, 175, *b"GB", 9),
            ("tt2356777", "True Detective", "", (1 << 4) | (1 << 12), 2014, 1, 194, 205, *b"US", 10),
            ("tt1826940", "New Girl", "", 1 << 3, 2011, 1, 189, 180, *b"US", 11),
            ("tt6751668", "Parasite", "", (1 << 15) | (1 << 6), 2019, 0, 219, 250, *b"KR", 8),
            ("tt2096673", "Inside Out", "", (1 << 2) | (1 << 7), 2015, 0, 221, 220, *b"US", 5),
            ("tt22022452", "Inside Out 2", "", (1 << 2) | (1 << 7), 2024, 0, 198, 190, *b"US", 5),
            ("tt0903747", "Breaking Bad", "", (1 << 4) | (1 << 6), 2008, 1, 230, 255, *b"US", 12),
            ("tt0175142", "Scary Movie", "", 1 << 3, 2000, 0, 189, 155, *b"US", 2),
            ("tt8847712", "The French Dispatch", "", (1 << 3) | (1 << 6), 2021, 0, 176, 165, *b"US", 13),
            ("tt0120338", "Titanic", "", (1 << 6) | (1 << 13), 1997, 0, 235, 220, *b"US", 14),
            ("tt11280740", "Severance", "", (1 << 14) | (1 << 15), 2022, 1, 195, 220, *b"US", 9),
            ("tt1375666", "Inception", "", (1 << 14) | (1 << 0), 2010, 0, 238, 235, *b"US", 15),
            ("tt0816692", "Interstellar", "", (1 << 14) | (1 << 1), 2014, 0, 236, 235, *b"US", 15),
            ("tt1877830", "The Batman", "", (1 << 0) | (1 << 4), 2022, 0, 218, 205, *b"US", 16),
            ("tt0133093", "The Matrix", "", (1 << 14) | (1 << 0), 1999, 0, 236, 235, *b"US", 17),
            ("tt0108052", "Schindler's List", "", (1 << 6) | (1 << 9), 1993, 0, 230, 245, *b"US", 18),
            // 34..43: Semantic targets, ambiguous concept title, year-titled films, Alien, Toy Story 2, tie-break pair
            ("tt0087803", "Nineteen Eighty-Four", "1984", (1 << 14) | (1 << 6), 1984, 0, 196, 190, *b"GB", 19),
            ("tt0097576", "Cozy Orbit", "", (1 << 14) | (1 << 3), 1994, 0, 185, 195, *b"US", 20),
            ("tt0252503", "Heist", "", (1 << 4) | (1 << 15), 2001, 0, 140, 155, *b"US", 21),
            ("tt0325980", "Pirates of the Caribbean", "", (1 << 1) | (1 << 0), 2003, 0, 230, 205, *b"US", 22),
            ("tt0078748", "Alien", "", (1 << 14) | (1 << 10), 1979, 0, 224, 225, *b"US", 23),
            ("tt8579674", "1917", "", (1 << 16) | (1 << 6), 2019, 0, 215, 210, *b"GB", 24),
            ("tt0062622", "2001: A Space Odyssey", "", 1 << 14, 1968, 0, 235, 240, *b"GB", 25),
            ("tt0120363", "Toy Story 2", "", (1 << 2) | (1 << 7), 1999, 0, 222, 215, *b"US", 26),
            // Primary exact ("Fable", not=200) vs article-stripped variant ("The Fable", not=212):
            // 200/255 + 0.08 = 0.864 > 212/255 = 0.831 -> primary "Fable" must stay #1 AND match intent.anchor_id!
            ("tt9000001", "Fable", "", 1 << 6, 2020, 0, 200, 180, *b"US", 27),
            ("tt9000002", "The Fable", "", 1 << 0, 2019, 0, 212, 185, *b"JP", 27),
        ];
        let n_docs = docs.len();

        // META
        let mut meta_raw = Vec::new();
        meta_raw.extend_from_slice(&0u16.to_le_bytes()); // 0 why_tags
        let mut pool = Vec::new();
        let mut records = Vec::new();
        for (idx, d) in docs.iter().enumerate() {
            let id_off = pool.len() as u32;
            pool.extend_from_slice(d.0.as_bytes());
            let title_off = pool.len() as u32;
            pool.extend_from_slice(d.1.as_bytes());
            let alt_off = pool.len() as u32;
            pool.extend_from_slice(d.2.as_bytes());
            // Give Oldboy (2003, idx=15) cert_bucket=4 (R) and Oldboy (2013, idx=16) cert_bucket=2 (PG)
            // to test filtered-anchor fallback under `cert_max = Some(2)`.
            let cert: u8 = match idx {
                15 => 4,
                16 => 2,
                _ => 3,
            };
            let meta_flags: u8 = if d.5 == 0 { 0x01 } else { 0x02 } | (cert << 2);
            records.extend_from_slice(&id_off.to_le_bytes());
            records.extend_from_slice(&(d.0.len() as u16).to_le_bytes());
            records.extend_from_slice(&title_off.to_le_bytes());
            records.extend_from_slice(&(d.1.len() as u16).to_le_bytes());
            records.extend_from_slice(&alt_off.to_le_bytes());
            records.extend_from_slice(&(d.2.len() as u16).to_le_bytes());
            records.extend_from_slice(&((1000 + idx) as u32).to_le_bytes());
            records.extend_from_slice(&0u32.to_le_bytes());
            records.extend_from_slice(&d.3.to_le_bytes());
            records.extend_from_slice(&d.4.to_le_bytes());
            records.extend_from_slice(&120u16.to_le_bytes());
            records.extend_from_slice(&d.8);
            records.push(d.5);
            records.push(meta_flags);
            records.push(d.7);
            records.push(d.6);
            for wt in [0xFFFFu16; 3] {
                records.extend_from_slice(&wt.to_le_bytes());
            }
            records.extend_from_slice(&[0u8; 2]);
        }
        meta_raw.extend_from_slice(&(pool.len() as u32).to_le_bytes());
        meta_raw.extend_from_slice(&pool);
        meta_raw.extend_from_slice(&records);
        let meta_z = z(&meta_raw);

        // VECS
        let mut base_vecs = vec![[0.0f32; 128]; n_docs];
        for (i, d) in docs.iter().enumerate() {
            base_vecs[i][d.9] = 1.0;
        }
        let mut vecs_raw = Vec::new();
        for _view in 0..3 {
            let mut packed_all = Vec::new();
            let mut scales_all = Vec::new();
            for bv in &base_vecs {
                let (p, sc) = pack_fwht_i4(bv);
                packed_all.extend_from_slice(&p);
                scales_all.push(sc);
            }
            vecs_raw.extend_from_slice(&packed_all);
            for sc in scales_all {
                vecs_raw.extend_from_slice(&sc.to_le_bytes());
            }
        }

        // TONE
        let mut tone_raw = vec![0u8; n_docs * 32];
        let set_tone = |buf: &mut [u8], doc: usize, axis_name: &str, nib: u8| {
            let ax = TONE_AXES.iter().position(|&a| a == axis_name).unwrap();
            let byte_idx = doc * 32 + (ax >> 1);
            if (ax & 1) == 0 {
                buf[byte_idx] |= (nib & 0x0F) << 4;
            } else {
                buf[byte_idx] |= nib & 0x0F;
            }
        };
        set_tone(&mut tone_raw, 15, "revenge", 15); // Oldboy
        set_tone(&mut tone_raw, 21, "satirical", 14); // Parasite
        set_tone(&mut tone_raw, 35, "cozy", 15); // Cozy Orbit
        set_tone(&mut tone_raw, 35, "comforting", 15);
        set_tone(&mut tone_raw, 29, "mind_bending", 15); // Inception
        set_tone(&mut tone_raw, 36, "heist", 15); // Heist
        let tone_z = z(&tone_raw);

        // BM25F with intentionally HIGH DF (>= 18 docs!) on title words so old `is_common_concept`
        // would have hijacked every single one of them.
        let mut bm25_raw = Vec::new();
        for avg in [3.0f32, 2.0, 12.0] {
            bm25_raw.extend_from_slice(&avg.to_le_bytes());
        }
        for _ in 0..n_docs {
            for l in [3u16, 2, 12] {
                bm25_raw.extend_from_slice(&l.to_le_bytes());
            }
        }
        // Phrase lexicon containing both a true concept ("time travel") AND an actual title ("squid game")
        bm25_raw.extend_from_slice(&2u32.to_le_bytes());
        for (ph, tok) in [("squid game", "squid_game"), ("time travel", "time_travel")] {
            bm25_raw.push(ph.len() as u8);
            bm25_raw.extend_from_slice(ph.as_bytes());
            bm25_raw.push(tok.len() as u8);
            bm25_raw.extend_from_slice(tok.as_bytes());
        }

        let many_docs: Vec<(u32, u8)> = (0..20u32).map(|d| (d, 0x84)).collect();
        let mut term_postings: Vec<(&str, Vec<(u32, u8)>)> = vec![
            ("1984", vec![(1, 0x84), (34, 0xA8)]),
            ("bad", many_docs.clone()),
            ("batman", many_docs.clone()),
            ("black", many_docs.clone()),
            ("breaking", many_docs.clone()),
            ("cook", many_docs.clone()),
            ("cozy", vec![(35, 0x8C)]),
            ("dark", many_docs.clone()),
            ("detective", many_docs.clone()),
            ("dream", vec![(29, 0x8C)]),
            ("drive", many_docs.clone()),
            ("dune", many_docs.clone()),
            ("french", many_docs.clone()),
            ("girl", many_docs.clone()),
            ("heist", many_docs.clone()),
            ("inception", many_docs.clone()),
            ("inside", many_docs.clone()),
            ("interstellar", many_docs.clone()),
            ("matrix", many_docs.clone()),
            ("mirror", many_docs.clone()),
            ("movie", many_docs.clone()),
            ("new", many_docs.clone()),
            ("nolan", vec![(29, 0x4C), (30, 0x4C)]),
            ("oldboy", many_docs.clone()),
            ("out", many_docs.clone()),
            ("parasite", many_docs.clone()),
            ("park", many_docs.clone()),
            ("pirate", many_docs.clone()),
            ("revenge", vec![(15, 0x8C), (16, 0x88)]),
            ("scary", many_docs.clone()),
            ("severance", many_docs.clone()),
            ("south", many_docs.clone()),
            ("titanic", many_docs.clone()),
            ("true", many_docs.clone()),
            ("westworld", many_docs.clone()),
        ];
        term_postings.sort_by(|a, b| a.0.cmp(b.0));

        bm25_raw.extend_from_slice(&(term_postings.len() as u32).to_le_bytes());
        let mut tpool = Vec::new();
        let mut toffs = vec![0u32];
        for (t, _) in &term_postings {
            tpool.extend_from_slice(t.as_bytes());
            toffs.push(tpool.len() as u32);
        }
        bm25_raw.extend_from_slice(&(tpool.len() as u32).to_le_bytes());
        bm25_raw.extend_from_slice(&tpool);
        for o in toffs {
            bm25_raw.extend_from_slice(&o.to_le_bytes());
        }
        for _ in &term_postings {
            bm25_raw.extend_from_slice(&1.5f32.to_le_bytes());
        }
        let mut pstream = Vec::new();
        let mut poffs = vec![0u32];
        for (_, postings) in &term_postings {
            let mut prev = 0u32;
            for &(doc_id, payload) in postings {
                write_uvarint(doc_id - prev, &mut pstream);
                prev = doc_id;
                pstream.push(payload);
            }
            poffs.push(pstream.len() as u32);
        }
        for o in poffs {
            bm25_raw.extend_from_slice(&o.to_le_bytes());
        }
        bm25_raw.extend_from_slice(&pstream);
        let bm25_z = z(&bm25_raw);

        // ENTS: franchise entities ("dune", "south park"), director ("christopher nolan"),
        // Python-normalized apostrophe award ("palme d or")
        let ent_list: [(&str, u8, &[u32]); 4] = [
            ("christopher nolan", 1, &[29, 30]),
            ("dune", 3, &[0, 1, 2, 3, 4]),
            ("palme d or", 4, &[21]),
            ("south park", 3, &[8]),
        ];
        let mut ents_raw = Vec::new();
        ents_raw.extend_from_slice(&(ent_list.len() as u32).to_le_bytes());
        let mut epool = Vec::new();
        let mut eoffs = vec![0u32];
        for (name, _, _) in ent_list {
            epool.extend_from_slice(name.as_bytes());
            eoffs.push(epool.len() as u32);
        }
        ents_raw.extend_from_slice(&(epool.len() as u32).to_le_bytes());
        ents_raw.extend_from_slice(&epool);
        for o in eoffs {
            ents_raw.extend_from_slice(&o.to_le_bytes());
        }
        for (_, kind, _) in ent_list {
            ents_raw.push(kind);
        }
        let mut dstream = Vec::new();
        let mut doffs = vec![0u32];
        for (_, _, docs_ref) in ent_list {
            let mut prev = 0u32;
            for &di in docs_ref {
                write_uvarint(di - prev, &mut dstream);
                prev = di;
            }
            doffs.push(dstream.len() as u32);
        }
        for o in doffs {
            ents_raw.extend_from_slice(&o.to_le_bytes());
        }
        ents_raw.extend_from_slice(&dstream);
        let ents_z = z(&ents_raw);

        // GRPH: for doc 0 (Dune 2021), deliberately place non-franchise "Similar vibe" neighbors
        // (Blade Runner 2049, Arrival) BEFORE same-franchise Dune: Part Two with higher raw sim
        // to prove Tier 2 franchise/prefix sorting beats raw GRPH edge order!
        let mut grph_raw = Vec::new();
        grph_raw.push(2u8);
        grph_raw.push(20u8);
        let mut row_offs = vec![0u32; n_docs + 1];
        let dune_edges: [(u16, u8); 4] = [
            (6, 122),        // Blade Runner 2049, similar vibe (high raw sim)
            (7, 118),        // Arrival, similar vibe
            (2, 0x80 | 110), // Dune: Part Two, same_franchise
            (3, 0x80 | 100), // Dune: Prophecy, same_franchise
        ];
        for slot in row_offs.iter_mut().skip(1) {
            *slot = dune_edges.len() as u32;
        }
        for o in row_offs {
            grph_raw.extend_from_slice(&o.to_le_bytes());
        }
        for (nid, _) in dune_edges {
            grph_raw.extend_from_slice(&nid.to_le_bytes());
        }
        for (_, meta_b) in dune_edges {
            grph_raw.push(meta_b);
        }
        let grph_z = z(&grph_raw);

        // QENC (Tier 2A)
        let vocab = [
            "[UNK]", "[CLS]", "[SEP]", "cozy", "sci", "fi", "revenge", "korean", "dreams", "nolan", "heist", "pirates",
        ];
        let mut qenc_raw = Vec::new();
        qenc_raw.extend_from_slice(&1u16.to_le_bytes());
        qenc_raw.extend_from_slice(&128u16.to_le_bytes());
        qenc_raw.extend_from_slice(&(vocab.len() as u32).to_le_bytes());
        qenc_raw.extend_from_slice(&[0u8; 8]);
        qenc_raw.extend_from_slice(&0u32.to_le_bytes());
        qenc_raw.extend_from_slice(&1u32.to_le_bytes());
        qenc_raw.extend_from_slice(&2u32.to_le_bytes());
        let mut vpool = Vec::new();
        let mut voffs = vec![0u32];
        for w in vocab {
            vpool.extend_from_slice(w.as_bytes());
            voffs.push(vpool.len() as u32);
        }
        qenc_raw.extend_from_slice(&(vpool.len() as u32).to_le_bytes());
        qenc_raw.extend_from_slice(&vpool);
        for o in voffs {
            qenc_raw.extend_from_slice(&o.to_le_bytes());
        }
        qenc_raw.extend_from_slice(&0u32.to_le_bytes());
        qenc_raw.extend_from_slice(&0u32.to_le_bytes());
        qenc_raw.extend_from_slice(&0u32.to_le_bytes());
        qenc_raw.push(8u8);
        qenc_raw.extend_from_slice(&[0u8; 3]);
        for _ in 0..vocab.len() {
            qenc_raw.extend_from_slice(&1.0f32.to_le_bytes());
        }
        let mut weights = vec![0i8; vocab.len() * 128];
        weights[3 * 128 + 20] = 127; // cozy -> Cozy Orbit
        weights[6 * 128 + 8] = 127; // revenge -> Oldboy/Parasite
        weights[7 * 128 + 8] = 127; // korean -> Oldboy/Parasite
        weights[8 * 128 + 15] = 127; // dreams -> Inception
        weights[9 * 128 + 15] = 127; // nolan -> Inception/Interstellar
        weights[10 * 128 + 21] = 127; // heist -> Heist
        weights[11 * 128 + 22] = 127; // pirates -> Pirates
        qenc_raw.extend(weights.iter().map(|&w| w as u8));
        for _ in 0..vocab.len() {
            qenc_raw.extend_from_slice(&(1.0f32 / 127.0).to_le_bytes());
        }
        let qenc_z = z(&qenc_raw);

        let sec_entries: [(&[u8; 4], u32, &[u8], usize); 7] = [
            (b"META", 1, &meta_z, meta_raw.len()),
            (b"VECS", 0, &vecs_raw, vecs_raw.len()),
            (b"TONE", 1, &tone_z, tone_raw.len()),
            (b"BM25", 1, &bm25_z, bm25_raw.len()),
            (b"ENTS", 1, &ents_z, ents_raw.len()),
            (b"GRPH", 1, &grph_z, grph_raw.len()),
            (b"QENC", 1, &qenc_z, qenc_raw.len()),
        ];
        let mut file = Vec::new();
        file.extend_from_slice(b"PSRC");
        file.extend_from_slice(&2u32.to_le_bytes());
        file.extend_from_slice(&0x0Fu32.to_le_bytes());
        file.extend_from_slice(&(n_docs as u32).to_le_bytes());
        file.extend_from_slice(&128u16.to_le_bytes());
        file.extend_from_slice(&3u16.to_le_bytes());
        file.extend_from_slice(&64u16.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&(sec_entries.len() as u32).to_le_bytes());
        file.extend_from_slice(&48u32.to_le_bytes());
        file.extend_from_slice(&1_700_000_000u64.to_le_bytes());
        file.extend_from_slice(&[0u8; 8]);
        let mut cur_off = (48 + sec_entries.len() * 32) as u64;
        for (tag, codec, data, raw_len) in &sec_entries {
            file.extend_from_slice(*tag);
            file.extend_from_slice(&codec.to_le_bytes());
            file.extend_from_slice(&cur_off.to_le_bytes());
            file.extend_from_slice(&(data.len() as u64).to_le_bytes());
            file.extend_from_slice(&(*raw_len as u64).to_le_bytes());
            cur_off += data.len() as u64;
        }
        for (_, _, data, _) in &sec_entries {
            file.extend_from_slice(data);
        }
        SmartSearchIndex::from_bytes(&file).expect("valid intent-routing synthetic PSRC v2")
    }

    #[test]
    fn tricky_exact_titles_and_franchises_never_hijack_to_semantic() {
        let idx = build_intent_routing_v2();

        // 1. All tricky high-DF titles (including article-omitted & possessive variants) route to ExactTitle!
        let exact_cases = [
            ("dune", "tt1160419"),
            ("south park", "tt0158983"),
            ("dark", "tt5753856"),
            ("her", "tt1798709"),
            ("up", "tt1049413"),
            ("drive", "tt0780504"),
            ("westworld", "tt0475784"),
            ("oldboy", "tt0364569"),
            ("black mirror", "tt2085059"),
            ("true detective", "tt2356777"),
            ("new girl", "tt1826940"),
            ("parasite", "tt6751668"),
            ("inside out", "tt2096673"),
            ("breaking bad", "tt0903747"),
            ("scary movie", "tt0175142"),
            ("the french dispatch", "tt8847712"),
            ("french dispatch", "tt8847712"),
            ("titanic", "tt0120338"),
            ("severance", "tt11280740"),
            ("inception", "tt1375666"),
            ("interstellar", "tt0816692"),
            ("batman", "tt1877830"),
            ("matrix", "tt0133093"),
            ("schindler list", "tt0108052"),
            ("alien", "tt0078748"),
            ("1984", "tt0087803"),
            ("1917", "tt8579674"),
            ("2001 a space odyssey", "tt0062622"),
            ("toy story part 2", "tt0120363"),
            ("fable", "tt9000001"),
        ];
        for (q, expected_id) in exact_cases {
            let out = idx.search_detailed(q, 12);
            assert!(
                matches!(out.intent, SmartIntent::ExactTitle { .. }),
                "expected ExactTitle for {q:?}, got {:?}",
                out.intent
            );
            assert!(out.should_fetch_live_text, "expected should_fetch_live_text=true for {q:?}");
            assert!(out.signals.is_empty(), "expected no false filter signals for {q:?}, got {:?}", out.signals);
            assert_eq!(out.hits[0].id, expected_id, "wrong #1 hit for {q:?}");
            if let SmartIntent::ExactTitle { anchor_id, .. } = &out.intent {
                assert_eq!(anchor_id, expected_id, "intent.anchor_id must agree with hits[0] for {q:?}");
            }
        }

        // 1b. Non-exact full-span franchise match ("south park" when only the 1999 movie is indexed locally)
        // must NOT tag the movie as `exact_title = true` / `"Exact title"` so live TV series wins merge!
        let sp = idx.search_detailed("south park", 10);
        assert_eq!(sp.hits[0].id, "tt0158983");
        assert!(!sp.hits[0].exact_title, "non-exact franchise movie must have exact_title=false");
        assert_eq!(sp.hits[0].match_reasons, vec!["Same franchise"]);

        // 1c. Filtered-out primary anchor under `cert_max` must use passing exact hit as `intent.anchor_id`
        let mut cert_req = SmartSearchRequest::simple("oldboy", 10);
        cert_req.cert_max = Some(2);
        let oldboy_pg = idx.search_request(&cert_req);
        assert_eq!(oldboy_pg.hits[0].id, "tt1321511");
        assert_eq!(
            oldboy_pg.intent,
            SmartIntent::ExactTitle { anchor_id: "tt1321511".into(), anchor_title: "Oldboy".into() }
        );

        // 2. "dune" puts ALL Dune exact + franchise parts ahead of unrelated "Similar vibe" neighbors!
        let dune = idx.search_detailed("dune", 12);
        let top5_ids: Vec<&str> = dune.hits.iter().take(5).map(|h| h.id.as_str()).collect();
        assert_eq!(
            top5_ids,
            vec!["tt1160419", "tt0087182", "tt15239678", "tt10466872", "tt0142032"],
            "Dune exact + franchise parts must lead before unrelated neighbors: {top5_ids:?}"
        );
        // Unrelated similar-vibe neighbors stay in `neighbors` cleanly
        assert!(dune.neighbors.iter().any(|n| n.id == "tt1856101"));
        assert!(dune.neighbors.iter().any(|n| n.id == "tt2543164"));

        // 3. Hybrid `<title> <year>` (including cue-word titles!) & numeral/part canonicalized queries
        let hybrid_year_cases = [
            ("dune 1984", "tt0087182", "era:1984"),
            ("dark 2017", "tt5753856", "era:2017"),
            ("batman 2022", "tt1877830", "era:2022"),
            ("scary movie 2000", "tt0175142", "era:2000"),
            ("the french dispatch 2021", "tt8847712", "era:2021"),
            ("true detective 2014", "tt2356777", "era:2014"),
            ("alien 1979", "tt0078748", "era:1979"),
        ];
        for (q, expected_id, expected_sig) in hybrid_year_cases {
            let out = idx.search_detailed(q, 10);
            assert!(matches!(out.intent, SmartIntent::ExactTitle { .. }), "{q:?} -> {:?}", out.intent);
            assert!(out.should_fetch_live_text, "{q:?} must keep live search enabled");
            assert_eq!(out.hits[0].id, expected_id, "{q:?} returned wrong #1 hit");
            let sig_ids: Vec<&str> = out.signals.iter().map(|s| s.id.as_str()).collect();
            assert_eq!(sig_ids, vec![expected_sig], "{q:?} should carry only clean year signal, got {sig_ids:?}");
        }

        // Single-tone+media, plural browse, and genre+year queries stay semantic/filterBrowse (NOT ExactTitle!)
        for sem_q in ["dark movie", "dark movie 2017", "dark movies", "horror 2022", "korean movies"] {
            let out = idx.search_detailed(sem_q, 10);
            assert!(
                !matches!(out.intent, SmartIntent::ExactTitle { .. }),
                "{sem_q:?} must stay semantic/filter, got {:?}",
                out.intent
            );
        }

        for q in ["dune part 2", "dune pt ii", "dune 2"] {
            let out = idx.search_detailed(q, 10);
            assert!(matches!(out.intent, SmartIntent::ExactTitle { .. }), "{q:?} -> {:?}", out.intent);
            assert!(out.should_fetch_live_text);
            assert_eq!(out.hits[0].id, "tt15239678", "{q:?} must resolve Dune: Part Two");
        }

        let sp_movie = idx.search_detailed("south park movie", 10);
        assert!(matches!(sp_movie.intent, SmartIntent::ExactTitle { .. }));
        assert!(sp_movie.should_fetch_live_text);
        assert_eq!(sp_movie.hits[0].id, "tt0158983");

        let sp_movie_year = idx.search_detailed("south park movie 1999", 10);
        assert!(matches!(sp_movie_year.intent, SmartIntent::ExactTitle { .. }));
        assert!(sp_movie_year.should_fetch_live_text);
        assert_eq!(sp_movie_year.hits[0].id, "tt0158983");
        let sp_sigs: Vec<&str> = sp_movie_year.signals.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(sp_sigs, vec!["era:1999", "media:movie"]);

        let nolan = idx.search_detailed("nolan movies", 10);
        assert!(matches!(nolan.intent, SmartIntent::SemanticVibe));
        assert!(nolan.signals.iter().any(|s| s.id == "media:movie"));
        assert!(nolan.hits.iter().take(2).all(|h| h.id == "tt1375666" || h.id == "tt0816692"));

        // 4. Genuine semantic / vibe / pivot / concept queries STAY semantic!
        let cozy_90s = idx.search_detailed("cozy 90s sci-fi", 10);
        assert!(matches!(cozy_90s.intent, SmartIntent::SemanticVibe));
        assert!(!cozy_90s.should_fetch_live_text);
        assert_eq!(cozy_90s.hits[0].id, "tt0097576");

        let like_dune = idx.search_detailed("movies like dune", 10);
        assert!(matches!(like_dune.intent, SmartIntent::PivotLike { .. }));
        assert!(!like_dune.should_fetch_live_text);
        assert!(like_dune.hits.iter().all(|h| h.id != "tt1160419"));

        let kr_revenge = idx.search_detailed("korean revenge thriller", 10);
        assert!(matches!(kr_revenge.intent, SmartIntent::SemanticVibe));
        assert!(!kr_revenge.should_fetch_live_text);
        assert_eq!(kr_revenge.hits[0].id, "tt0364569");

        let dreams = idx.search_detailed("movie about dreams inside dreams", 10);
        assert!(matches!(dreams.intent, SmartIntent::SemanticVibe));
        assert!(!dreams.should_fetch_live_text);
        assert_eq!(dreams.hits[0].id, "tt1375666");

        for concept in ["pirates", "cooking", "heists", "time travel", "courtroom drama", "feel good", "scary movies"] {
            let out = idx.search_detailed(concept, 10);
            assert!(
                !matches!(out.intent, SmartIntent::ExactTitle { .. } | SmartIntent::FuzzyTitle { .. }),
                "concept query {concept:?} was wrongly title-hijacked: {:?}",
                out.intent
            );
            assert!(!out.should_fetch_live_text, "pure concept {concept:?} should stay local semantic");
        }

        // 5. Missing unindexed titles NEVER suppress live search!
        for unindexed in ["family guy", "adventure time", "rick and morty", "south park post covid"] {
            let out = idx.search_detailed(unindexed, 10);
            assert!(
                out.should_fetch_live_text,
                "unindexed title {unindexed:?} must NEVER suppress live search (intent={:?}, conf={})",
                out.intent, out.confidence
            );
        }

        // 6. Disambiguation + `force_literal: true` works cleanly without injected double quotes
        let heist_sem = idx.search_detailed("heist", 10);
        assert!(matches!(heist_sem.intent, SmartIntent::SemanticVibe));
        assert_eq!(heist_sem.disambiguation_query.as_deref(), Some("Heist"));
        let mut lit_req = SmartSearchRequest::simple("heist", 10);
        lit_req.force_literal = true;
        let heist_lit = idx.search_request(&lit_req);
        assert!(matches!(heist_lit.intent, SmartIntent::ExactTitle { .. }));
        assert!(heist_lit.should_fetch_live_text);
        assert_eq!(heist_lit.hits[0].id, "tt0252503");

        // 7. Apostrophe-normalized ENTS match ("palme d'or" -> "palme d or" -> Parasite)
        let palme = idx.search_detailed("palme d'or korean thriller", 10);
        assert!(
            palme.signals.iter().any(|s| s.kind == "entity"),
            "expected ENTS hit for palme d'or: {:?}",
            palme.signals
        );
        assert_eq!(palme.hits[0].id, "tt6751668");

        // 8. UTF-8 multi-byte safety in `contains_whole_phrase` (never panics mid-codepoint)
        assert!(!crate::smart_search::text::contains_whole_phrase("café dune", "é"));
        assert!(crate::smart_search::text::contains_whole_phrase("café dune", "café"));
        assert!(!crate::smart_search::text::contains_whole_phrase("日本語テスト", "本"));
    }

    fn build_synthetic_v1_bytes() -> Vec<u8> {
        let zlib_compress = |bytes: &[u8]| -> Vec<u8> {
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
            enc.write_all(bytes).unwrap();
            enc.finish().unwrap()
        };
        let dim = 8usize;
        let n_tones = 32usize;
        let gbit = |name: &str| CANONICAL_GENRES.iter().position(|&g| g == name).map_or(0u32, |i| 1u32 << i);
        let ax = |name: &str| TONE_AXES.iter().position(|&a| a == name).unwrap();

        let docs = [
            serde_json::json!({
                "id": "tt0364569", "tmdb": 670, "anilist": null, "title": "Oldboy", "type": "movie",
                "year": 2003, "runtime": 120, "country": "KR", "gmask": gbit("Thriller") | gbit("Drama"),
                "acclaim": 0.92, "notability": 0.85
            }),
            serde_json::json!({
                "id": "tt1588170", "tmdb": 49797, "anilist": null, "title": "I Saw the Devil", "type": "movie",
                "year": 2010, "runtime": 144, "country": "KR", "gmask": gbit("Thriller") | gbit("Crime"),
                "acclaim": 0.86, "notability": 0.72
            }),
            serde_json::json!({
                "id": "tt1160419", "tmdb": 438631, "anilist": null, "title": "Dune", "type": "movie",
                "year": 2021, "runtime": 155, "country": "US", "gmask": gbit("Sci-Fi") | gbit("Adventure"),
                "acclaim": 0.88, "notability": 0.90
            }),
            serde_json::json!({
                "id": "tt15239678", "tmdb": 693134, "anilist": null, "title": "Dune: Part Two", "type": "movie",
                "year": 2024, "runtime": 166, "country": "US", "gmask": gbit("Sci-Fi") | gbit("Adventure"),
                "acclaim": 0.91, "notability": 0.87
            }),
            serde_json::json!({
                "id": "tt1375666", "tmdb": 27205, "anilist": null, "title": "Inception", "type": "movie",
                "year": 2010, "runtime": 148, "country": "US", "gmask": gbit("Sci-Fi") | gbit("Thriller"),
                "acclaim": 0.93, "notability": 0.94
            }),
            serde_json::json!({
                "id": "tt3659388", "tmdb": 286217, "anilist": null, "title": "The Martian", "type": "movie",
                "year": 2015, "runtime": 141, "country": "US", "gmask": gbit("Sci-Fi") | gbit("Adventure"),
                "acclaim": 0.86, "notability": 0.88
            }),
        ];
        let n = docs.len();
        let meta_blob = zlib_compress(&serde_json::to_vec(&docs).unwrap());

        let doc_raw_vecs: [[f32; 8]; 6] = [
            [0.9, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],   // Oldboy (korean revenge thriller)
            [0.85, 0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], // I Saw the Devil
            [0.0, 0.0, 0.9, 0.2, 0.0, 0.0, 0.0, 0.0],   // Dune
            [0.0, 0.0, 0.88, 0.22, 0.0, 0.0, 0.0, 0.0], // Dune: Part Two
            [0.0, 0.0, 0.0, 0.0, 0.95, 0.1, 0.0, 0.0],  // Inception (dreams)
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.95, 0.1],  // The Martian (mars)
        ];
        let mut vec_blob = Vec::new();
        let mut scales = Vec::new();
        for mut v in doc_raw_vecs {
            l2_normalize(&mut v);
            let mx = v.iter().map(|x| x.abs()).fold(0.0f32, f32::max).max(1e-6);
            let scale = mx / 7.0;
            scales.push(scale);
            for pair in v.as_chunks::<2>().0 {
                let hi = ((pair[0] / scale).round().clamp(-8.0, 7.0) as i32 + 8) as u8;
                let lo = ((pair[1] / scale).round().clamp(-8.0, 7.0) as i32 + 8) as u8;
                vec_blob.push((hi << 4) | (lo & 0x0F));
            }
        }
        for s in scales {
            vec_blob.extend_from_slice(&s.to_le_bytes());
        }

        let mut tone_blob = vec![0u8; n * n_tones];
        // Oldboy & I Saw the Devil: slow_burn + revenge + dark
        for di in [0usize, 1usize] {
            tone_blob[di * n_tones + ax("slow_burn")] = 240;
            tone_blob[di * n_tones + ax("revenge")] = 250;
            tone_blob[di * n_tones + ax("dark")] = 230;
        }
        tone_blob[4 * n_tones + ax("mind_bending")] = 250;
        tone_blob[5 * n_tones + ax("survival")] = 240;

        let bm25_json = serde_json::json!({
            "avgdl": 6.0,
            "doc_lens": [6, 6, 5, 5, 6, 6],
            "postings": {
                "korean": [0, 2, 1, 2],
                "revenge": [0, 3, 1, 2],
                "slow": [0, 2, 1, 1],
                "burn": [0, 2, 1, 1],
                "thriller": [0, 2, 1, 2, 4, 1],
                "dune": [2, 3, 3, 3],
                "dream": [4, 3],
                "mar": [5, 3],
                "mars": [5, 3],
                "stuck": [5, 2],
                "astronaut": [5, 2]
            }
        });
        let bm25_blob = zlib_compress(&serde_json::to_vec(&bm25_json).unwrap());

        let vocab_toks = [
            ("[UNK]", [0.0f32; 8]),
            ("slow", [0.8, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            ("burn", [0.8, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            ("korean", [0.9, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            ("revenge", [0.9, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            ("thriller", [0.85, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            ("dune", [0.0, 0.0, 0.9, 0.2, 0.0, 0.0, 0.0, 0.0]),
            ("dreams", [0.0, 0.0, 0.0, 0.0, 0.95, 0.1, 0.0, 0.0]),
            ("mars", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.95, 0.1]),
            ("stuck", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.9, 0.1]),
        ];
        let mut vocab_map = serde_json::Map::new();
        for (i, (tok, _)) in vocab_toks.iter().enumerate() {
            vocab_map.insert((*tok).to_string(), serde_json::json!(i));
        }
        let tok_json = serde_json::json!({
            "model": {
                "vocab": vocab_map,
                "unk_token": "[UNK]",
                "continuing_subword_prefix": "##"
            }
        })
        .to_string();
        let mut vraw = Vec::new();
        vraw.extend_from_slice(&(tok_json.len() as u32).to_le_bytes());
        vraw.extend_from_slice(tok_json.as_bytes());
        vraw.extend_from_slice(&(vocab_toks.len() as u32).to_le_bytes());
        let mut q_scales = Vec::new();
        for (_, v) in &vocab_toks {
            let mx = v.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
            let sc = if mx > 0.0 { mx / 127.0 } else { 0.0 };
            q_scales.push(sc);
            for &val in v {
                let q = if sc > 0.0 { (val / sc).round().clamp(-127.0, 127.0) as i8 } else { 0 };
                vraw.push(q as u8);
            }
        }
        for s in q_scales {
            vraw.extend_from_slice(&s.to_le_bytes());
        }
        let vocab_blob = zlib_compress(&vraw);

        let mut out = Vec::new();
        out.extend_from_slice(b"PSRC");
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&(n as u32).to_le_bytes());
        out.extend_from_slice(&(dim as u16).to_le_bytes());
        out.extend_from_slice(&(n_tones as u16).to_le_bytes());
        for blob in [&meta_blob, &vec_blob, &tone_blob, &bm25_blob, &vocab_blob] {
            out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        }
        for blob in [&meta_blob, &vec_blob, &tone_blob, &bm25_blob, &vocab_blob] {
            out.extend_from_slice(blob);
        }
        out
    }

    #[test]
    fn v1_index_loads_and_routes_semantic_exact_pivot_and_knn_queries() {
        let bytes = build_synthetic_v1_bytes();
        let idx = SmartSearchIndex::from_bytes(&bytes).expect("parse PSRC v1");
        assert_eq!(idx.version(), 1);
        assert_eq!(idx.encoder_kind(), 0);
        assert_eq!(idx.len(), 6);

        // 1. Semantic vibe query ("slow burn korean revenge thriller")
        let kr = idx.search_detailed("slow burn korean revenge thriller", 10);
        assert_eq!(kr.intent, SmartIntent::SemanticVibe);
        assert!(kr.confidence >= 0.80, "expected high confidence, got {}", kr.confidence);
        assert!(!kr.should_fetch_live_text);
        assert_eq!(kr.hits[0].id, "tt0364569");
        assert_eq!(kr.hits[1].id, "tt1588170");
        let sig_ids: Vec<&str> = kr.signals.iter().map(|s| s.id.as_str()).collect();
        assert!(sig_ids.contains(&"tone:slow_burn"));
        assert!(sig_ids.contains(&"country:KR"));
        assert!(sig_ids.contains(&"tone:revenge"));
        assert!(sig_ids.contains(&"genre:thriller"));

        // 2. Short media+plot & 4-word NL plot queries stay unmistakably semantic
        let dreams = idx.search_detailed("movies about dreams", 10);
        assert_eq!(dreams.intent, SmartIntent::SemanticVibe);
        assert!(dreams.confidence >= 0.80);
        assert!(!dreams.should_fetch_live_text);
        assert_eq!(dreams.hits[0].id, "tt1375666");

        let mars = idx.search_detailed("guy stuck on mars", 10);
        assert_eq!(mars.intent, SmartIntent::SemanticVibe);
        assert!(mars.confidence >= 0.80);
        assert!(!mars.should_fetch_live_text);
        assert_eq!(mars.hits[0].id, "tt3659388");

        // 3. Exact title & franchise tiering ("dune")
        let dune = idx.search_detailed("dune", 10);
        assert!(matches!(dune.intent, SmartIntent::ExactTitle { ref anchor_id, .. } if anchor_id == "tt1160419"));
        assert!(dune.should_fetch_live_text);
        assert_eq!(dune.hits[0].id, "tt1160419");
        assert_eq!(dune.hits[1].id, "tt15239678");

        // 4. Pivot ("movies like dune")
        let pivot = idx.search_detailed("movies like dune", 10);
        assert!(matches!(pivot.intent, SmartIntent::PivotLike { ref anchor_id, .. } if anchor_id == "tt1160419"));
        assert!(!pivot.should_fetch_live_text);
        assert!(pivot.hits.iter().all(|h| h.id != "tt1160419"));

        // 5. Gibberish gets low confidence and never suppresses live search
        let gib = idx.search_detailed("asdfghjkl", 10);
        assert!(gib.confidence < 0.48, "gibberish confidence should be low, got {}", gib.confidence);
        assert!(gib.should_fetch_live_text);

        // 6. Local crosswalks, display meta, and cosine-fallback knn_previews work on v1
        assert_eq!(idx.tmdb_id_for_imdb("movie", "tt0364569"), Some(670));
        assert_eq!(idx.imdb_id_for_tmdb("movie", 670).as_deref(), Some("tt0364569"));
        let disp = idx.display_meta_for_imdb("movie", "tt0364569").expect("v1 display meta");
        assert_eq!(disp.preview.name, "Oldboy");
        let knn = idx.knn_previews("movie", "tt0364569", 3);
        assert_eq!(knn[0].id, "tt1588170");
    }

    #[tokio::test]
    async fn smart_search_falls_back_to_local_and_remote_v1_when_v2_missing_or_404() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let v1_bytes = Arc::new(build_synthetic_v1_bytes());
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind local mock server");
        let addr = listener.local_addr().unwrap();

        let body_for_srv = Arc::clone(&v1_bytes);
        let srv = tokio::spawn(async move {
            for _ in 0..8 {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let body = Arc::clone(&body_for_srv);
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = std::str::from_utf8(&buf[..n]).unwrap_or("");
                    if req.starts_with("GET /v1.bin ") {
                        let hdr =
                            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&body).await;
                    } else {
                        let _ = sock
                            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                });
            }
        });

        let base = std::env::temp_dir().join(format!("polar-ss-v1-fallback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);

        // Case 1: Cached local polar-search-v1.bin loads immediately even when v2 remote returns 404
        let dir_local = base.join("local");
        std::fs::create_dir_all(&dir_local).unwrap();
        std::fs::write(dir_local.join(FILE_V1), v1_bytes.as_ref()).unwrap();
        let ss_local = SmartSearch::with_urls(
            dir_local.clone(),
            polar_addon::shared_http_client(),
            Some(format!("http://{addr}/v2.bin")),
            Some(format!("http://{addr}/v1.bin")),
        );
        ss_local.warm().await;
        assert_eq!(ss_local.count().await, 6);
        assert_eq!(ss_local.size().await, v1_bytes.len() as u64);
        let out_local =
            ss_local.search_request(&SmartSearchRequest::simple("slow burn korean revenge thriller", 6)).await;
        assert_eq!(out_local.intent, SmartIntent::SemanticVibe);
        assert_eq!(out_local.hits[0].id, "tt0364569");

        // Case 2: Fresh empty cache tries v2 (404) and downloads fallback v1 automatically
        let dir_fresh = base.join("fresh");
        let ss_fresh = SmartSearch::with_urls(
            dir_fresh.clone(),
            polar_addon::shared_http_client(),
            Some(format!("http://{addr}/v2.bin")),
            Some(format!("http://{addr}/v1.bin")),
        );
        ss_fresh.warm().await;
        assert_eq!(ss_fresh.count().await, 6);
        assert!(dir_fresh.join(FILE_V1).exists());
        let out_fresh =
            ss_fresh.search_request(&SmartSearchRequest::simple("slow burn korean revenge thriller", 6)).await;
        assert_eq!(out_fresh.intent, SmartIntent::SemanticVibe);
        assert_eq!(out_fresh.hits[0].id, "tt0364569");

        // Case 3: `clear()` removes cached v1 bundle and resets state
        ss_fresh.clear().await;
        assert_eq!(ss_fresh.count().await, 0);
        assert_eq!(ss_fresh.size().await, 0);
        assert!(!dir_fresh.join(FILE_V1).exists());

        srv.abort();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn unloaded_index_keeps_live_text_enabled_and_should_lead_respects_live_titles() {
        // Unloaded local index (offline / fresh install): must return confidence=0, should_fetch_live_text=true
        let tmp = std::env::temp_dir().join(format!("polar-ss-empty-{}", std::process::id()));
        let mut ss = SmartSearch::with_client(tmp, polar_addon::shared_http_client());
        ss.remote_url = None;
        ss.fallback_v1_url = None;
        let out = ss.search_request(&SmartSearchRequest::simple("south park", 20)).await;
        assert_eq!(out.confidence, 0.0);
        assert!(out.should_fetch_live_text);
        assert!(out.hits.is_empty());

        // `should_lead_with_smart` never demotes exact/prefix live hits even past slot 3
        let mk = |id: &str, name: &str| MetaPreview {
            id: id.into(),
            ty: "movie".into(),
            name: name.into(),
            ..Default::default()
        };
        let live_movies = vec![
            mk("tt1", "Unrelated One"),
            mk("tt2", "Unrelated Two"),
            mk("tt3", "Unrelated Three"),
            mk("tt4", "The French Dispatch"),
        ];
        assert!(!should_lead_with_smart("the french dispatch", &live_movies, &[]));
        assert!(!should_lead_with_smart("french dispatch", &live_movies, &[]));
        assert!(should_lead_with_smart("cozy 90s sci-fi", &live_movies, &[]));
        assert!(should_lead_with_smart("korean revenge thriller", &live_movies, &[]));
    }

    #[test]
    fn core5_profile_constraints_never_dropped_on_pivot_fallback_or_blocked_anchor() {
        let idx = build_synthetic_v2(1);
        // Synthetic v2 contains movies/series/anime; find an anime doc and check both:
        // 1. Direct title search for a blocked title with allow_anime=false or cert_max=1 must NOT leak it into `intent`!
        let mut req_blocked = SmartSearchRequest::simple("Spiral Castle", 10);
        req_blocked.allow_anime = false;
        let out_blocked = idx.search_request(&req_blocked);
        assert!(
            out_blocked.hits.iter().all(|h| h.media_type != "anime"),
            "must not return anime when allow_anime=false"
        );
        assert!(
            !matches!(&out_blocked.intent, SmartIntent::ExactTitle { anchor_title, .. } if anchor_title == "Spiral Castle"),
            "blocked anchor must not leak into intent: {:?}",
            out_blocked.intent
        );

        // 2. Pivot with impossible query filter (year 1901) triggers `cand.is_empty()` fallback;
        // fallback MUST still enforce `allow_anime = false` and `cert_max = Some(1), hide_unrated = true`!
        let mut req_pivot = SmartSearchRequest::simple("", 10);
        req_pivot.allow_anime = false;
        req_pivot.cert_max = Some(1);
        req_pivot.hide_unrated = true;
        req_pivot.pivot = Some(SmartPivot {
            anchor_id: "tt0000001".into(),
            anchor_title: Some("Dream Vault".into()),
            modifier: "from 1901".into(),
        });
        let out_pivot = idx.search_request(&req_pivot);
        for hit in &out_pivot.hits {
            assert_ne!(hit.media_type, "anime", "pivot fallback leaked anime: {hit:?}");
            assert!(
                hit.cert_bucket > 0 && hit.cert_bucket <= 1,
                "pivot fallback leaked restricted/unrated cert_bucket={}: {hit:?}",
                hit.cert_bucket
            );
        }
    }

    #[test]
    fn core8_core9_malformed_psrc_and_qenc_headers_fail_safely() {
        // 1. Huge vocab ID in WordPiece JSON must return Err, not OOM.
        let bad_tok = r#"{"model":{"vocab":{"hello":4294967290}}}"#;
        assert!(crate::smart_search::text::WordPiece::from_json_str(bad_tok).is_err());

        // 2. Degenerate QENC headers: vocab_size == 0
        let mut q0 = Vec::new();
        q0.extend_from_slice(&1u16.to_le_bytes()); // kind=1
        q0.extend_from_slice(&128u16.to_le_bytes()); // out_dim=128
        q0.extend_from_slice(&0u32.to_le_bytes()); // vocab_size=0 (invalid)
        q0.extend_from_slice(&[0u8; 8]);
        assert!(crate::smart_search::qenc::QueryEncoder::from_bytes(&q0).is_err());

        // 3. Tier2B with use_cls_sep=true and max_seq=1 (invalid) or emb_bits=4 with odd hidden (invalid).
        for (hidden, n_heads, max_seq, emb_bits, use_cls_sep) in [
            (4u16, 2u16, 1u16, 8u8, 1u8), // use_cls_sep && max_seq < 2
            (3u16, 1u16, 8u16, 4u8, 0u8), // emb_bits == 4 && odd hidden
        ] {
            let mut qb = Vec::new();
            qb.extend_from_slice(&2u16.to_le_bytes()); // kind=2
            qb.extend_from_slice(&128u16.to_le_bytes()); // out_dim=128
            qb.extend_from_slice(&1u32.to_le_bytes()); // vocab_size=1
            qb.extend_from_slice(&[0u8; 8]); // reserved
            qb.extend_from_slice(&0u32.to_le_bytes()); // unk
            qb.extend_from_slice(&0u32.to_le_bytes()); // cls
            qb.extend_from_slice(&0u32.to_le_bytes()); // sep
            qb.extend_from_slice(&1u32.to_le_bytes()); // pool_len=1
            qb.push(b'a');
            qb.extend_from_slice(&0u32.to_le_bytes());
            qb.extend_from_slice(&1u32.to_le_bytes());
            qb.extend_from_slice(&0u16.to_le_bytes()); // n_layers
            qb.extend_from_slice(&hidden.to_le_bytes());
            qb.extend_from_slice(&4u16.to_le_bytes()); // ffn_dim
            qb.extend_from_slice(&n_heads.to_le_bytes());
            qb.extend_from_slice(&max_seq.to_le_bytes());
            qb.push(emb_bits);
            qb.push(use_cls_sep);
            qb.extend_from_slice(&1e-5f32.to_le_bytes());
            assert!(crate::smart_search::qenc::QueryEncoder::from_bytes(&qb).is_err());
        }

        // 4. PSRC v2 directory entry with offset + stored_len wrapping u64::MAX must return Err, not panic.
        let mut p = Vec::new();
        p.extend_from_slice(b"PSRC");
        p.extend_from_slice(&2u32.to_le_bytes()); // version
        p.extend_from_slice(&0u32.to_le_bytes()); // flags
        p.extend_from_slice(&0u32.to_le_bytes()); // n_docs
        p.extend_from_slice(&128u16.to_le_bytes()); // view_dim
        p.extend_from_slice(&1u16.to_le_bytes()); // n_views
        p.extend_from_slice(&64u16.to_le_bytes()); // n_tones
        p.extend_from_slice(&1u16.to_le_bytes()); // encoder_kind
        p.extend_from_slice(&1u32.to_le_bytes()); // n_sections
        p.extend_from_slice(&48u32.to_le_bytes()); // dir_offset
        p.extend_from_slice(&0u64.to_le_bytes()); // build_unix_secs
        p.extend_from_slice(&[0u8; 8]); // reserved
        p.extend_from_slice(b"META");
        p.extend_from_slice(&0u32.to_le_bytes());
        p.extend_from_slice(&(u64::MAX - 8).to_le_bytes());
        p.extend_from_slice(&16u64.to_le_bytes());
        p.extend_from_slice(&16u64.to_le_bytes());
        assert!(SmartSearchIndex::from_bytes(&p).is_err());
    }

    #[test]
    fn core30_simd_matvec_i8_handles_minus_128_and_enforces_runtime_bounds() {
        use crate::smart_search::simd::matvec_i8_i8;
        let in_dim = 64;
        let out_dim = 5; // tests both 4-row AVX2 loop and tail row!
        let x: Vec<i8> = (0..in_dim).map(|i| if i % 2 == 0 { -128 } else { -17 }).collect();
        let w: Vec<i8> = (0..out_dim * in_dim).map(|i| if i % 3 == 0 { -128 } else { 127 }).collect();
        let w_scale = vec![1.0f32; out_dim];
        let bias = vec![0.5f32; out_dim];
        let mut out = vec![0.0f32; out_dim];
        matvec_i8_i8(&x, 1.0, &w, &w_scale, &bias, out_dim, in_dim, &mut out);
        for r in 0..out_dim {
            let expected: i32 = (0..in_dim).map(|c| i32::from(x[c]) * i32::from(w[r * in_dim + c])).sum();
            assert_eq!(out[r], expected as f32 + 0.5, "row {r} mismatch");
        }
        let panicked = std::panic::catch_unwind(|| {
            let mut short_out = vec![0.0f32; 1];
            matvec_i8_i8(&x[..16], 1.0, &w, &w_scale, &bias, out_dim, in_dim, &mut short_out);
        });
        assert!(panicked.is_err(), "short slices must panic via runtime assert!");
    }

    #[tokio::test]
    async fn core31_concurrent_warm_downloads_once_and_unwritable_disk_reuses_memory_index() {
        let v2_bytes = Arc::new(build_synthetic_v2_bytes(1));
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let v2_srv = Arc::clone(&v2_bytes);
        let hits_srv = Arc::clone(&hits);
        let srv = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let body = Arc::clone(&v2_srv);
                let hits_c = Arc::clone(&hits_srv);
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let _ = sock.read(&mut buf).await;
                    hits_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(30)).await;
                    let hdr = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                });
            }
        });

        let base = std::env::temp_dir().join(format!("polar-ss-core31-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        // 1. Concurrent warm() callers serialize on download_lock and second waiter short-circuits on fresh v2!
        let dir1 = base.join("ok");
        let ss1 = SmartSearch::with_urls(
            dir1.clone(),
            polar_addon::shared_http_client(),
            Some(format!("http://{addr}/v2.bin")),
            None,
        );
        tokio::join!(ss1.warm(), ss1.warm());
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1, "second waiter must short-circuit on fresh v2");

        // 2. When cache_dir is actually a regular file (so disk write fails and mtime is None),
        // loaded_path must stay None so subsequent queries reuse the in-memory index without re-downloading!
        let blocked_dir = base.join("not-a-dir");
        std::fs::write(&blocked_dir, b"blocker").unwrap();
        let ss2 = SmartSearch::with_urls(
            blocked_dir,
            polar_addon::shared_http_client(),
            Some(format!("http://{addr}/v2.bin")),
            None,
        );
        let before = hits.load(std::sync::atomic::Ordering::SeqCst);
        ss2.warm().await;
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), before + 1);
        let out = ss2.search_request(&SmartSearchRequest::simple("Dream Vault", 5)).await;
        assert!(!out.hits.is_empty(), "in-memory index must serve queries even after disk write failure");
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            before + 1,
            "must NOT re-download on subsequent queries when disk write failed"
        );

        srv.abort();
        let _ = std::fs::remove_dir_all(&base);
    }
}
