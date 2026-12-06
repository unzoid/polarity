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

use self::parser::{country_cue, parse_decade, single_tone_cue};
use self::text::norm_title_v2;
use self::v2::IndexV2;

const FILE_V2: &str = "polar-search-v2.bin";

/// Default hosted index bundle on GitHub Releases (`smart-search-v2` data release).
/// Override with `POLAR_SMART_SEARCH_URL` or disable remote fetches with `POLAR_SMART_SEARCH_URL=off`.
pub const DEFAULT_URL: &str =
    "https://github.com/unzoid/polarity/releases/download/smart-search-v2/polar-search-v2.bin";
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

/// Loaded in-memory `PSRC v2` index.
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
            2 => Ok(Self(IndexV2::from_bytes(raw)?)),
            other => Err(format!("unsupported PSRC version {other}")),
        }
    }

    pub fn version(&self) -> u32 {
        2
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
    let words: Vec<&str> = norm_q.split_whitespace().filter(|w| w.len() > 1).collect();

    let live_has_strong_title = live_movies.iter().take(3).chain(live_series.iter().take(3)).any(|m| {
        let nt = norm_title_v2(&m.name);
        nt == norm_q || (!words.is_empty() && words.iter().all(|w| nt.contains(w)))
    });
    if live_has_strong_title {
        return false;
    }
    if live_movies.is_empty() && live_series.is_empty() {
        return true;
    }

    let low = raw.to_lowercase();
    words.len() >= 3
        || low.split_whitespace().any(|w| {
            single_tone_cue(w).is_some()
                || country_cue(w).is_some()
                || parse_decade(w).is_some()
                || matches!(w, "old" | "older" | "vintage" | "classic" | "best" | "without" | "not" | "like")
        })
        || low.contains("top rated")
        || low.contains("hidden gem")
}

// ---------------------------------------------------------------------------
// Async cached handle (`SmartSearch`), prefers `polar-search-v2.bin` with v1 fallback.
// ---------------------------------------------------------------------------

struct State {
    index: Option<Arc<SmartSearchIndex>>,
    loaded_path: Option<PathBuf>,
    loaded_from: Option<SystemTime>,
    failed_at: Option<SystemTime>,
}

fn resolve_remote_url(override_env: Option<&str>) -> Option<String> {
    match override_env.map(str::trim) {
        Some("") | None => Some(DEFAULT_URL.to_string()),
        Some(v) if matches!(v.to_ascii_lowercase().as_str(), "off" | "none" | "false" | "0") => None,
        Some(v) => Some(v.to_string()),
    }
}

/// Async handle to the cached local `polar-search-v2.bin` index.
#[derive(Clone)]
pub struct SmartSearch {
    cache_dir: PathBuf,
    http: reqwest::Client,
    remote_url: Option<String>,
    state: Arc<RwLock<State>>,
    download_lock: Arc<Mutex<()>>,
}

impl SmartSearch {
    pub fn with_client(cache_dir: PathBuf, http: reqwest::Client) -> Self {
        let env_url = std::env::var("POLAR_SMART_SEARCH_URL").ok();
        let remote_url = resolve_remote_url(env_url.as_deref());
        Self {
            cache_dir,
            http,
            remote_url,
            state: Arc::new(RwLock::new(State { index: None, loaded_path: None, loaded_from: None, failed_at: None })),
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
            state: Arc::new(RwLock::new(State {
                index: Some(Arc::new(index)),
                loaded_path: None,
                loaded_from: None,
                failed_at: None,
            })),
            download_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn path(&self) -> PathBuf {
        if let Ok(override_path) = std::env::var("POLAR_SMART_SEARCH_INDEX") {
            let p = PathBuf::from(override_path.trim());
            if !p.as_os_str().is_empty() {
                return p;
            }
        }
        self.cache_dir.join(FILE_V2)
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

    /// Loads the cached index into memory if present, downloads if missing, and refreshes when older than [`TTL`].
    pub async fn warm(&self) {
        let loaded = self.ensure_loaded(true).await;
        if loaded.is_some() {
            let stale =
                self.state.read().await.loaded_from.and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= TTL);
            if stale && self.path().starts_with(&self.cache_dir) {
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
        tokio::fs::metadata(self.path()).await.map_or(0, |m| m.len())
    }

    pub async fn clear(&self) {
        let p = self.path();
        if p.starts_with(&self.cache_dir) {
            let _ = tokio::fs::remove_file(&p).await;
        }
        let mut st = self.state.write().await;
        st.index = None;
        st.loaded_path = None;
        st.loaded_from = None;
        st.failed_at = None;
    }

    async fn ensure_loaded(&self, await_download: bool) -> Option<Arc<SmartSearchIndex>> {
        let path = self.path();
        let disk_mtime = tokio::fs::metadata(&path).await.ok().and_then(|m| m.modified().ok());

        {
            let st = self.state.read().await;
            if let Some(idx) = &st.index {
                let path_changed = st.loaded_path.as_ref() != Some(&path);
                let stale_on_disk = disk_mtime.is_some() && disk_mtime != st.loaded_from;
                if !path_changed && !stale_on_disk {
                    return Some(Arc::clone(idx));
                }
            } else if disk_mtime.is_none() {
                if let Some(failed) = st.failed_at {
                    if failed.elapsed().unwrap_or_default() < RETRY {
                        return None;
                    }
                }
            }
        }

        if let Some(mtime) = disk_mtime {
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

        if self.remote_url.is_none() {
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
        let url = self.remote_url.as_deref()?;
        let _guard = self.download_lock.lock().await;
        let path = self.cache_dir.join(FILE_V2);

        {
            let st = self.state.read().await;
            if let Some(failed) = st.failed_at {
                if failed.elapsed().unwrap_or_default() < RETRY {
                    return st.index.as_ref().map(Arc::clone);
                }
            }
        }

        match self.download_bundle(url, &path).await {
            Ok(idx) => {
                let arc = Arc::new(idx);
                tracing::info!(
                    "smart search index v{} downloaded ({} titles) to {}",
                    arc.version(),
                    arc.len(),
                    path.display()
                );
                let mtime = tokio::fs::metadata(&path).await.ok().and_then(|m| m.modified().ok());
                let mut st = self.state.write().await;
                st.index = Some(Arc::clone(&arc));
                st.loaded_path = Some(path);
                st.loaded_from = mtime;
                st.failed_at = None;
                Some(arc)
            }
            Err(e) => {
                tracing::warn!("smart search bundle download failed: {e}");
                let mut st = self.state.write().await;
                st.failed_at = Some(SystemTime::now());
                st.index.as_ref().map(Arc::clone)
            }
        }
    }

    async fn download_bundle(&self, url: &str, dest: &Path) -> Result<SmartSearchIndex, String> {
        let resp = self.http.get(url).send().await.map_err(|e| e.without_url().to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        let bytes = resp.bytes().await.map_err(|e| e.without_url().to_string())?;
        let parsed = tokio::task::spawn_blocking(move || SmartSearchIndex::from_bytes(&bytes).map(|i| (i, bytes)))
            .await
            .map_err(|e| format!("join: {e}"))??;
        let (index, raw_bytes) = parsed;
        if let Some(parent) = dest.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let tmp = dest.with_extension("bin.tmp");
        if tokio::fs::write(&tmp, &raw_bytes).await.is_ok() {
            let _ = tokio::fs::rename(&tmp, dest).await;
        }
        Ok(index)
    }
}

async fn load_index_blocking(path: PathBuf) -> Result<SmartSearchIndex, String> {
    tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("read: {e}"))?;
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

        SmartSearchIndex::from_bytes(&file).expect("valid synthetic PSRC v2")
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
        let exact = SmartIntent::ExactTitle {
            anchor_id: "tt0000001".into(),
            anchor_title: "Dream Vault".into(),
        };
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

        let fuzzy = SmartIntent::FuzzyTitle {
            anchor_id: "tt0000002".into(),
            corrected_title: "Looping Laughs".into(),
        };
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

        let pivot = SmartIntent::PivotLike {
            anchor_id: "tt0000003".into(),
            anchor_title: "Holiday Hearth".into(),
        };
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
}
