//! The IPC surface the UI talks to. Every command is async and never blocks
//! the UI thread; shared orchestration lives in [`polar_app`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::Duration;

use futures::stream::{FuturesUnordered, StreamExt};
use futures::FutureExt;
use polar_addon::{Asked, Manifest, Meta, MetaPreview, RankedStream, Stream, StreamAccumulator, WantedEpisode};
use polar_app::anime as app_anime;
use polar_app::core::{fetch_subtitles, filter_ratings, SearchResults, SubtitleOption};
use polar_index::Indexer;
use polar_library::AnimeLink;
use serde::Serialize;
use tauri::State;

use crate::downloads::Downloads;
use crate::local_files::LocalFiles;
use crate::locks::Locked;
use crate::store::{now, InstalledAddon, LibraryItem, Progress, Settings};
use crate::ttl_cache::SingleflightCache;
use crate::AppState;

/// How a command fails. It crosses IPC as `{ code, message }` (src/lib/errors.ts).
#[derive(Debug, thiserror::Error)]
pub enum CmdError {
    #[error(transparent)]
    Index(#[from] polar_index::IndexError),
    #[error(transparent)]
    Addon(#[from] polar_addon::AddonError),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Upstream(String),
    #[error("{0}")]
    Save(String),
    #[error("{0}")]
    Source(String),
    #[error("{0}")]
    Player(String),
    #[error("{0}")]
    Other(String),
}

impl From<polar_app::core::AppError> for CmdError {
    fn from(e: polar_app::core::AppError) -> Self {
        match e {
            polar_app::core::AppError::NotFound => Self::NotFound(e.to_string()),
            polar_app::core::AppError::Unsupported(m) => Self::Unsupported(m),
            polar_app::core::AppError::Storage(m) => Self::Save(m),
            polar_app::core::AppError::Source(m) => Self::Source(m),
            polar_app::core::AppError::Network(m) => Self::Upstream(m),
            polar_app::core::AppError::Invalid(m) => Self::Other(m),
        }
    }
}

impl CmdError {
    pub fn code(&self) -> &'static str {
        use polar_addon::AddonError;
        use polar_index::IndexError;
        match self {
            CmdError::Index(IndexError::NotFound) | CmdError::NotFound(_) => "not_found",
            CmdError::Index(IndexError::UnsupportedId(_)) | CmdError::Unsupported(_) => "unsupported",
            CmdError::Index(IndexError::Upstream(_)) | CmdError::Upstream(_) => "upstream",
            CmdError::Addon(AddonError::Http(_)) => "network",
            CmdError::Addon(AddonError::Decode(_)) => "bad_answer",
            CmdError::Save(_) => "save_failed",
            CmdError::Source(_) => "source",
            CmdError::Player(_) => "player",
            CmdError::Other(_) => "other",
        }
    }
}

impl Serialize for CmdError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut e = s.serialize_struct("CmdError", 2)?;
        e.serialize_field("code", self.code())?;
        e.serialize_field("message", &self.to_string())?;
        e.end()
    }
}

pub type Result<T> = std::result::Result<T, CmdError>;

const ADDON_TIMEOUT: Duration = Duration::from_secs(10);
/// After at least one playable, unfiltered, matching-episode stream arrives, wait at least this
/// long for slower tail addons before finishing (matches `polar_app::core::STREAM_TAIL_CAP`).
const STREAM_TAIL_CAP: Duration = Duration::from_millis(3_500);
/// Minimum total elapsed time from request start before the soft stream tail cap can fire, so an
/// instant 0 ms cache hit never cuts off slower uncached addons (matches `polar_app::core::STREAM_TAIL_FLOOR`).
const STREAM_TAIL_FLOOR: Duration = Duration::from_millis(5_000);
/// Coalesces rapid bursts of addon responses after the first playable partial emit so the UI
/// isn't flooded with 20-40 full-list re-sorts and JSON IPC serializations.
const PARTIAL_DEBOUNCE: Duration = Duration::from_millis(60);
/// Upper bound on concurrent in-flight stream addon fetches.
const STREAM_MAX_CONCURRENCY: usize = 12;

/// Cached `(video_id, season, episode)` lists for series metas already fetched via `meta()`,
/// used to compute fallback absolute episode numbers when the caller omits `absolute`.
const SERIES_EPISODE_CACHE_MAX: usize = 64;
type SeriesEpisodeList = Vec<(String, u32, u32)>;
static SERIES_EPISODE_CACHE: OnceLock<StdMutex<HashMap<String, SeriesEpisodeList>>> = OnceLock::new();

fn normalize_regular_episodes(videos: &[polar_addon::Video]) -> Vec<(String, u32, u32)> {
    let mut eps: Vec<(String, u32, u32)> =
        videos.iter().filter(|v| v.season > 0 && v.episode > 0).map(|v| (v.id.clone(), v.season, v.episode)).collect();
    eps.sort_by_key(|(_, s, e)| (*s, *e));
    eps.dedup_by_key(|(_, s, e)| (*s, *e));
    eps
}

fn record_meta_videos(ty: &str, id: &str, meta: &Meta) {
    if ty != "series" || meta.videos.is_empty() {
        return;
    }
    let eps = normalize_regular_episodes(&meta.videos);
    if eps.is_empty() {
        return;
    }
    let mut cache = SERIES_EPISODE_CACHE.get_or_init(|| StdMutex::new(HashMap::new())).locked();
    if cache.len() >= SERIES_EPISODE_CACHE_MAX && !cache.contains_key(id) {
        if let Some(evict) = cache.keys().next().cloned() {
            cache.remove(&evict);
        }
    }
    if meta.preview.id != id && !meta.preview.id.is_empty() {
        cache.insert(meta.preview.id.clone(), eps.clone());
    }
    cache.insert(id.to_owned(), eps);
}

fn series_base_id(video_id: &str) -> Option<&str> {
    if video_id.starts_with("kitsu:") {
        let mut colons = video_id.match_indices(':');
        let _first = colons.next()?;
        let (second, _) = colons.next()?;
        if colons.next().is_none() && video_id[second + 1..].parse::<u32>().is_ok() {
            return Some(&video_id[..second]);
        }
        return None;
    }
    let (rest, ep) = video_id.rsplit_once(':')?;
    ep.parse::<u32>().ok()?;
    let (base, season) = rest.rsplit_once(':')?;
    season.parse::<u32>().ok()?;
    (!base.is_empty()).then_some(base)
}

fn parse_season_ep(video_id: &str) -> Option<(u32, u32)> {
    if video_id.starts_with("kitsu:") {
        return None;
    }
    let (rest, ep) = video_id.rsplit_once(':')?;
    let (_, season) = rest.rsplit_once(':')?;
    Some((season.parse().ok()?, ep.parse().ok()?))
}

fn absolute_from_episode_list(episodes: &[(String, u32, u32)], video_id: &str) -> Option<u32> {
    if episodes.first().is_none_or(|(_, s, _)| *s != 1) {
        return None;
    }
    if let Some(pos) = episodes.iter().position(|(id, _, _)| id == video_id) {
        return Some((pos + 1) as u32);
    }
    let (s, e) = parse_season_ep(video_id)?;
    episodes.iter().position(|(_, vs, ve)| *vs == s && *ve == e).map(|pos| (pos + 1) as u32)
}

fn fallback_absolute_from_videos(videos: &[polar_addon::Video], video_id: &str) -> Option<u32> {
    let eps = normalize_regular_episodes(videos);
    absolute_from_episode_list(&eps, video_id)
}

fn cached_fallback_absolute(state: &AppState, ty: &str, video_id: &str) -> Option<u32> {
    if ty != "series" {
        return None;
    }
    let base_id = series_base_id(video_id)?;
    if let Some(eps) = SERIES_EPISODE_CACHE.get().and_then(|c| c.locked().get(base_id).cloned()) {
        if let Some(abs) = absolute_from_episode_list(&eps, video_id) {
            return Some(abs);
        }
    }
    if base_id.starts_with("tt") {
        if let Some(meta) = state.indexer().cached_meta(ty, base_id) {
            record_meta_videos(ty, base_id, &meta);
            return fallback_absolute_from_videos(&meta.videos, video_id);
        }
    }
    None
}

// --- Discovery -----------------------------------------------------------

#[tauri::command]
pub async fn catalog(
    state: State<'_, AppState>,
    ty: String,
    id: String,
    skip: Option<u32>,
    genre: Option<String>,
    cert_country: Option<String>,
    cert_max: Option<String>,
) -> Result<Vec<MetaPreview>> {
    let bound = cert_country.as_deref().zip(cert_max.as_deref());
    Ok(state.indexer().catalog_within(&ty, &id, skip.unwrap_or(0), genre.as_deref(), bound).await?)
}

#[tauri::command]
pub async fn addon_catalog(
    state: State<'_, AppState>,
    addon: String,
    ty: String,
    id: String,
    extra: Vec<(String, String)>,
) -> Result<Vec<MetaPreview>> {
    let addon = active(&state)
        .into_iter()
        .find(|a| a.manifest.id == addon)
        .ok_or_else(|| CmdError::NotFound("that add-on isn't installed".into()))?;
    let declared = addon.manifest.catalogs.iter().find(|c| c.ty == ty && c.id == id);
    if !declared.is_some_and(|c| c.accepts(&extra)) || extra.iter().any(|(_, v)| v.len() > 200) {
        return Err(CmdError::Unsupported("the add-on doesn't offer that list".into()));
    }
    let args: Vec<(&str, &str)> = extra.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    match tokio::time::timeout(ADDON_TIMEOUT, state.addons.catalog(&addon.manifest_url, &ty, &id, &args)).await {
        Ok(page) => Ok(page?),
        Err(_) => Err(CmdError::Upstream(format!("{} took too long to answer", addon.manifest.name))),
    }
}

#[tauri::command]
pub async fn recommend(state: State<'_, AppState>, ty: String, id: String) -> Result<Vec<MetaPreview>> {
    Ok(state.indexer().recommend(&ty, &id).await?)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartSearchItem {
    pub preview: MetaPreview,
    pub media_type: String,
    pub score: f32,
    pub exact_title: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartSearchResponse {
    pub hits: Vec<SmartSearchItem>,
    pub mode: String,
    pub corrected_title: Option<String>,
    pub signals: Vec<polar_index::SmartSignal>,
    pub elapsed_ms: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartSearchItemV2 {
    pub preview: MetaPreview,
    pub hit: polar_index::SmartHit,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartSearchResponseV2 {
    pub query: String,
    pub intent: polar_index::SmartIntent,
    pub confidence: f32,
    pub should_fetch_live_text: bool,
    pub mode: String,
    pub corrected_title: Option<String>,
    pub signals: Vec<polar_index::SmartSignal>,
    pub relaxations: Vec<polar_index::SmartRelaxation>,
    pub disambiguation_query: Option<String>,
    pub disambiguation_label: Option<String>,
    pub hits: Vec<SmartSearchItemV2>,
    pub neighbors: Vec<SmartSearchItemV2>,
    pub elapsed_ms: f32,
}

/// Smart Search v2 (`SPEC_V2.md §4.2`): Rust-authoritative intent, removable signals, relaxations,
/// match reasons, parental certification filtering, and preserved exact-title neighbors.
#[tauri::command]
pub async fn smart_search_v2(
    state: State<'_, AppState>,
    req: polar_index::SmartSearchRequest,
) -> Result<SmartSearchResponseV2> {
    let out = state.core().smart_search_v2(&req).await;
    let wrap = |h: polar_index::SmartHit| SmartSearchItemV2 { preview: h.to_meta_preview(), hit: h };
    Ok(SmartSearchResponseV2 {
        query: out.query,
        intent: out.intent,
        confidence: out.confidence,
        should_fetch_live_text: out.should_fetch_live_text,
        mode: out.mode,
        corrected_title: out.corrected_title,
        signals: out.signals,
        relaxations: out.relaxations,
        disambiguation_query: out.disambiguation_query,
        disambiguation_label: out.disambiguation_label,
        hits: out.hits.into_iter().map(wrap).collect(),
        neighbors: out.neighbors.into_iter().map(wrap).collect(),
        elapsed_ms: out.elapsed_ms,
    })
}

/// Legacy compatibility command delegating to Smart Search v2.
#[tauri::command]
pub async fn smart_search(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<SmartSearchResponse> {
    let req = polar_index::SmartSearchRequest::simple(query, limit.unwrap_or(36).clamp(1, 60));
    let out = state.smart_search.search_request(&req).await;
    let hits = out
        .hits
        .into_iter()
        .map(|h| {
            let preview = h.to_meta_preview();
            SmartSearchItem { preview, media_type: h.media_type, score: h.score, exact_title: h.exact_title }
        })
        .collect();
    Ok(SmartSearchResponse {
        hits,
        mode: out.mode,
        corrected_title: out.corrected_title,
        signals: out.signals,
        elapsed_ms: out.elapsed_ms,
    })
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HydrateRequestItem {
    pub id: String,
    pub media_type: String,
    #[serde(default)]
    pub tmdb_id: Option<u64>,
    #[serde(default)]
    pub anilist_id: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HydratedMeta {
    pub id: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub imdb_rating: Option<String>,
    pub certification: Option<String>,
    pub runtime: Option<u16>,
    pub description: Option<String>,
}

fn parse_runtime_mins(raw: Option<&str>) -> Option<u16> {
    let s = raw?;
    let digits: String = s.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u16>().ok().filter(|&n| n > 0)
}

/// Lightweight in-place metadata/artwork hydration for up to 24 visible Phase A smart-search hits.
/// Uses cached TMDB/Cinemeta `MetaMask::Display` projections in bounded parallel (zero reordering).
#[tauri::command]
pub async fn hydrate_smart_hits(
    state: State<'_, AppState>,
    items: Vec<HydrateRequestItem>,
) -> Result<Vec<HydratedMeta>> {
    use futures::stream::{self, StreamExt};

    let ix = state.indexer();
    let lists = &state.anime_lists;
    let capped: Vec<HydrateRequestItem> = items.into_iter().take(24).collect();

    let hydrated: Vec<HydratedMeta> = stream::iter(capped)
        .map(|item| {
            let ix = ix.clone();
            async move {
                let ty = if item.media_type == "movie" { "movie" } else { "series" };
                let resolved_imdb = if item.id.starts_with("tt") {
                    Some(item.id.clone())
                } else if let Some(al_id) =
                    item.anilist_id.or_else(|| item.id.strip_prefix("anilist:").and_then(|s| s.parse::<u32>().ok()))
                {
                    lists
                        .find(&polar_anime::AnimeKey::Anilist(al_id))
                        .await
                        .and_then(|m| m.imdb_id.filter(|s| s.starts_with("tt")))
                } else {
                    None
                };

                if let Some(imdb) = resolved_imdb.as_deref() {
                    if let Ok(meta) = ix.meta_with(ty, imdb, polar_index::MetaMask::Display).await {
                        return Some(HydratedMeta {
                            id: item.id,
                            poster: meta.preview.poster,
                            background: meta.preview.background,
                            logo: meta.preview.logo.or_else(|| meta.preview.logos.into_iter().next()),
                            imdb_rating: meta.preview.imdb_rating,
                            certification: meta.preview.certification,
                            runtime: parse_runtime_mins(meta.runtime.as_deref()),
                            description: meta.preview.description,
                        });
                    }
                }

                if ix.has_tmdb() && (item.tmdb_id.is_some() || resolved_imdb.is_some()) {
                    if let Some(art) = ix.anime_art(ty, item.tmdb_id, resolved_imdb.as_deref()).await {
                        return Some(HydratedMeta {
                            id: item.id,
                            poster: art.poster,
                            background: art.background,
                            logo: art.logo.or_else(|| art.logos.into_iter().next()),
                            imdb_rating: None,
                            certification: art.certification,
                            runtime: None,
                            description: None,
                        });
                    }
                }
                None
            }
        })
        .buffer_unordered(8)
        .filter_map(|x| async move { x })
        .collect()
        .await;

    Ok(hydrated)
}

#[tauri::command]
pub async fn search(state: State<'_, AppState>, query: String) -> Result<SearchResults> {
    let ix: Arc<Indexer> = state.indexer();
    let (movies, series, people) =
        tokio::join!(ix.search("movie", &query), ix.search("series", &query), ix.search_people(&query),);
    // Partial results beat a dead search, but if one bucket failed while the other came back
    // empty, propagate the error so React Query retries instead of caching an empty result.
    let (movies, series) = match (movies, series) {
        (Ok(m), Ok(s)) => (m, s),
        (Ok(m), Err(e)) if !m.is_empty() => {
            tracing::warn!("series search failed, returning movies only: {e}");
            (m, Vec::new())
        }
        (Err(e), Ok(s)) if !s.is_empty() => {
            tracing::warn!("movie search failed, returning series only: {e}");
            (Vec::new(), s)
        }
        (Ok(_), Err(e)) | (Err(e), Ok(_)) | (Err(e), Err(_)) => return Err(e.into()),
    };
    let people = people.unwrap_or_else(|e| {
        tracing::warn!("people search failed: {e}");
        Vec::new()
    });
    Ok(SearchResults { movies, series, people })
}

#[tauri::command]
pub async fn collection(state: State<'_, AppState>, id: u64) -> Result<Vec<MetaPreview>> {
    Ok(state.indexer().collection(id).await?)
}

#[tauri::command]
pub async fn search_movies(state: State<'_, AppState>, query: String, year: Option<u16>) -> Result<Vec<MetaPreview>> {
    Ok(state.indexer().search_in("movie", &query, year).await?)
}

/// Fire-and-forget TCP/TLS/HTTP2 pre-warm for enabled stream addon origins (internally throttled
/// per origin to once every 60 s in `AddonClient::preconnect_addons`).
fn spawn_preconnect_stream_addons(state: &State<'_, AppState>) {
    let core = Arc::clone(state.core());
    tokio::spawn(async move {
        core.preconnect_stream_addons().await;
    });
}

#[tauri::command]
pub async fn meta(state: State<'_, AppState>, ty: String, id: String) -> Result<Meta> {
    spawn_preconnect_stream_addons(&state);
    let indexer = state.indexer();
    let result = if id.starts_with("tt") {
        indexer.meta(&ty, &id).await?
    } else if let Some(res) =
        app_anime::resolve_anime_meta(&indexer, &state.anime_lists, &state.anime_catalog, &ty, &id).await
    {
        res?
    } else {
        let addon = active(&state)
            .into_iter()
            .find(|a| a.manifest.serves("meta", &ty, &id))
            .ok_or_else(|| CmdError::Unsupported(format!("no addon provides metadata for {id}")))?;
        state.addons.meta(&addon.manifest_url, &ty, &id).await?
    };
    record_meta_videos(&ty, &id, &result);
    Ok(result)
}

#[tauri::command]
pub async fn meta_display(state: State<'_, AppState>, ty: String, id: String) -> Result<Meta> {
    if id.starts_with("tt") {
        spawn_preconnect_stream_addons(&state);
        return Ok(state.indexer().meta_with(&ty, &id, polar_index::MetaMask::Display).await?);
    }
    meta(state, ty, id).await
}

#[tauri::command]
pub async fn imdb_for_tmdb(state: State<'_, AppState>, ty: String, id: u64) -> Result<Option<String>> {
    Ok(state.indexer().imdb_for_tmdb(&ty, id).await?)
}

#[tauri::command]
pub async fn episode_orders(state: State<'_, AppState>, id: String) -> Result<Vec<polar_index::EpisodeOrderInfo>> {
    Ok(state.indexer().episode_orders(&id).await?)
}

#[tauri::command]
pub async fn episode_order(state: State<'_, AppState>, id: String, order: String) -> Result<polar_index::EpisodeOrder> {
    Ok(state.indexer().episode_order(&id, &order).await?)
}

#[tauri::command]
pub async fn person(state: State<'_, AppState>, id: u64) -> Result<polar_index::PersonPage> {
    Ok(state.indexer().person(id).await?)
}

// --- Streams -------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamsResult {
    streams: Vec<Arc<RankedStream>>,
    /// Addons that failed or timed out, so the UI can say so instead of
    /// silently showing fewer results.
    failed: Vec<String>,
    /// Sources left out by the filters in Settings → Sources.
    hidden: usize,
    /// The addons asked (whatever they answered), for the player's start log: "none asked" and "asked,
    /// nothing found" are different failures.
    asked: Vec<String>,
    /// The ids they were asked for: the episode's, then its other ids.
    ids: Vec<String>,
    /// The add-ons still to answer: only in a partial answer; none in the whole one.
    waiting: Vec<String>,
}

/// Non-blocking in-RAM anime `alt_ids` enrichment when the caller didn't supply `alt_ids` yet
/// (e.g. `ShowTitleSurface` firing `streams` before `animeInfo` finishes populating `playContext`).
fn local_anime_alt_ids(lists: &polar_anime::AnimeLists, ty: &str, video_id: &str) -> Vec<String> {
    if !video_id.starts_with("tt") {
        return Vec::new();
    }
    if ty == "series" {
        let Some((season, ep)) = parse_season_ep(video_id) else { return Vec::new() };
        let Some(base) = series_base_id(video_id) else { return Vec::new() };
        let Some(mapped) = lists.with_lookup(|idx| idx?.find_for_episode(base, season, ep)).now_or_never().flatten()
        else {
            return Vec::new();
        };
        let Some(kid) = mapped.kitsu_id else { return Vec::new() };
        let prefer_tvdb = mapped.season.and_then(|s| s.tvdb) == Some(season);
        let offset = mapped
            .episode_offset
            .and_then(|o| if prefer_tvdb { o.tvdb.or(o.tmdb) } else { o.tmdb.or(o.tvdb) })
            .unwrap_or(0);
        let kitsu_ep = if ep > offset { ep - offset } else { ep };
        return vec![format!("kitsu:{kid}:{kitsu_ep}")];
    }
    if ty == "movie" && !video_id.contains(':') {
        let Some(mapped) = lists.with_lookup(|idx| idx?.find_imdb(video_id)).now_or_never().flatten() else {
            return Vec::new();
        };
        if let Some(kid) = mapped.kitsu_id {
            return vec![format!("kitsu:{kid}")];
        }
    }
    Vec::new()
}

/// Optional Tauri IPC [`Channel`](tauri::ipc::Channel) command argument: accepts a frontend
/// `Channel`, `null`, or an omitted parameter without failing command deserialization.
pub struct OptionalChannel<TSend>(pub Option<tauri::ipc::Channel<TSend>>);

impl<'de, R: tauri::Runtime, TSend> tauri::ipc::CommandArg<'de, R> for OptionalChannel<TSend> {
    fn from_command(command: tauri::ipc::CommandItem<'de, R>) -> std::result::Result<Self, tauri::ipc::InvokeError> {
        let name = command.name;
        let arg = command.key;
        let webview = command.message.webview();
        let value: Option<String> =
            serde::Deserialize::deserialize(command).map_err(|e| tauri::Error::InvalidArgs(name, arg, e))?;
        match value {
            None => Ok(Self(None)),
            Some(raw) => raw
                .parse::<tauri::ipc::JavaScriptChannelId>()
                .map(|id| Self(Some(id.channel_on(webview))))
                .map_err(|_| tauri::ipc::InvokeError::from(format!("invalid channel value `{raw}`"))),
        }
    }
}

/// Query every installed stream addon concurrently (with cache-hit fast lane, open-circuit skip,
/// health-prioritized scheduling, bounded concurrency, and a soft tail cap that detaches slower
/// addons instead of cancelling them), then rank and dedupe. Partial snapshots go to `partial`
/// immediately on cache hits or the first playable arrival and debounced for subsequent bursts;
/// what's returned is the whole answer.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn streams(
    state: State<'_, AppState>,
    ty: String,
    video_id: String,
    alt_ids: Option<Vec<String>>,
    absolute: Option<Vec<u32>>,
    season_names: Option<Vec<String>>,
    partial: OptionalChannel<StreamsResult>,
    bypass_cache: Option<bool>,
) -> Result<StreamsResult> {
    let partial = partial.0;
    let mut abs = absolute.unwrap_or_default();
    if abs.is_empty() {
        if let Some(fallback) = cached_fallback_absolute(&state, &ty, &video_id) {
            abs.push(fallback);
        }
    }
    let extra_ids = match alt_ids {
        Some(v) if !v.is_empty() => v,
        _ => local_anime_alt_ids(&state.anime_lists, &ty, &video_id),
    };
    let mut ids = vec![video_id];
    ids.extend(extra_ids);
    let names = season_names.unwrap_or_default();
    let wanted = WantedEpisode::from_ids(ids.iter().map(String::as_str), &abs)
        .map(|w| w.with_names(names.iter().map(String::as_str)));

    // Lightweight job descriptors extracted under a single lock (no full `Manifest` clones).
    let (jobs, filter) = {
        let store = state.store.locked();
        let jobs: Vec<StreamJob> = store
            .data
            .addons
            .iter()
            .filter(|a| !a.disabled && !a.manifest_url.trim().is_empty())
            .flat_map(|a| {
                ids.iter()
                    .filter(|id| a.manifest.serves("stream", &ty, id))
                    .map(|id| StreamJob {
                        manifest_url: a.manifest_url.clone(),
                        addon_name: a.manifest.name.clone(),
                        req_id: id.clone(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let filter = store.data.settings.stream_filter(&ty);
        (jobs, filter)
    };

    let bypass_cache = bypass_cache.unwrap_or(false);
    let client = state.addons.clone();
    let ty_arc: Arc<str> = Arc::from(ty.as_str());
    let result = run_streams_fanout(
        &jobs,
        ids,
        filter,
        wanted,
        FanoutOptions {
            max_concurrency: STREAM_MAX_CONCURRENCY,
            tail_cap: STREAM_TAIL_CAP,
            tail_floor: STREAM_TAIL_FLOOR,
            partial_debounce: PARTIAL_DEBOUNCE,
            bypass_cache,
        },
        |job| client.try_cached_streams(&job.manifest_url, &ty_arc, &job.req_id),
        |job| client.is_stream_circuit_open(&job.manifest_url),
        |job| client.stream_health_priority(&job.manifest_url),
        |job| {
            let client = client.clone();
            let manifest_url = job.manifest_url.clone();
            let addon_name = job.addon_name.clone();
            let req_id = job.req_id.clone();
            let ty = Arc::clone(&ty_arc);
            async move {
                // Pass `ADDON_TIMEOUT` directly into `streams_with_options` so `AddonClient`'s own
                // hedged timeout triggers first and records timeout failures into its circuit breaker.
                let res = client.streams_with_options(&manifest_url, &ty, &req_id, ADDON_TIMEOUT, bypass_cache).await;
                if let Err(ref e) = res {
                    tracing::warn!(addon = %addon_name, "stream fetch failed: {e}");
                }
                res.ok()
            }
        },
        |snap| {
            // The page may have moved on or caller omitted the channel: nothing to do.
            if let Some(ch) = partial.as_ref() {
                let _ = ch.send(snap);
            }
        },
    )
    .await;
    Ok(result)
}

#[derive(Clone, Copy)]
struct FanoutOptions {
    max_concurrency: usize,
    tail_cap: Duration,
    tail_floor: Duration,
    partial_debounce: Duration,
    bypass_cache: bool,
}

fn apply_slot_answer(
    at: usize,
    answer: Option<Arc<[Stream]>>,
    jobs: &[StreamJob],
    statuses: &mut [SlotState],
    acc: &mut StreamAccumulator,
) -> bool {
    let job = &jobs[at];
    match answer {
        Some(streams) => {
            statuses[at] = SlotState::Answered;
            if streams.is_empty() {
                false
            } else {
                acc.set_slot_asked(
                    at,
                    streams.iter().cloned().map(|stream| Asked {
                        addon: job.addon_name.clone(),
                        request: Some(job.req_id.clone()),
                        stream,
                    }),
                );
                true
            }
        }
        None => {
            statuses[at] = SlotState::Failed;
            false
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_streams_fanout<TC, CO, PR, F, Fut>(
    jobs: &[StreamJob],
    ids: Vec<String>,
    filter: polar_addon::StreamFilter,
    wanted: Option<WantedEpisode>,
    opts: FanoutOptions,
    try_cache: TC,
    is_circuit_open: CO,
    health_priority: PR,
    fetch_job: F,
    mut on_partial: impl FnMut(StreamsResult),
) -> StreamsResult
where
    TC: Fn(&StreamJob) -> Option<Arc<[Stream]>>,
    CO: Fn(&StreamJob) -> bool,
    PR: Fn(&StreamJob) -> (bool, f64),
    F: Fn(&StreamJob) -> Fut,
    Fut: std::future::Future<Output = Option<Arc<[Stream]>>> + Send + 'static,
{
    let asked = unique_addon_names(jobs);
    if jobs.is_empty() {
        return StreamsResult { streams: Vec::new(), failed: Vec::new(), hidden: 0, asked, ids, waiting: Vec::new() };
    }

    let started = tokio::time::Instant::now();
    // Each job's answer in the add-ons' order, whatever order they come in: ties in the ranking keep that order.
    // `StreamAccumulator` parses each slot once and produces `Arc`-shared partial snapshots with zero deep clones.
    let mut statuses: Vec<SlotState> = vec![SlotState::Pending; jobs.len()];
    let mut acc = StreamAccumulator::new(jobs.len(), filter, wanted);
    let mut ranked_cache: (Vec<Arc<RankedStream>>, usize) = (Vec::new(), 0);
    let mut tail_deadline: Option<tokio::time::Instant> = None;
    let mut flush_at: Option<tokio::time::Instant> = None;
    let mut first_playable_sent = false;
    let mut dirty_streams = false;
    let mut dirty_partial = false;

    // Fast lane: serve instant L1/L2 cache hits and skip open circuits BEFORE semaphore slots.
    let mut net_slots: Vec<usize> = Vec::with_capacity(jobs.len());
    let mut had_cache_hit = false;
    for (at, job) in jobs.iter().enumerate() {
        if !opts.bypass_cache {
            if let Some(cached) = try_cache(job) {
                if apply_slot_answer(at, Some(cached), jobs, &mut statuses, &mut acc) {
                    dirty_streams = true;
                }
                had_cache_hit = true;
                continue;
            }
            if is_circuit_open(job) {
                statuses[at] = SlotState::Failed;
                continue;
            }
        }
        net_slots.push(at);
    }

    if acc.has_playable_match() {
        let now = tokio::time::Instant::now();
        tail_deadline = Some((now + opts.tail_cap).max(started + opts.tail_floor));
    }
    if had_cache_hit && !net_slots.is_empty() {
        if dirty_streams {
            ranked_cache = acc.snapshot_arcs();
            dirty_streams = false;
        }
        if acc.has_playable_match() {
            first_playable_sent = true;
        }
        let (failed, waiting) = status_lists(jobs, &statuses);
        on_partial(StreamsResult {
            streams: ranked_cache.0.clone(),
            failed,
            hidden: ranked_cache.1,
            asked: asked.clone(),
            ids: ids.clone(),
            waiting,
        });
    }

    if !net_slots.is_empty() {
        // Prioritize primary ID first, then healthy (circuit-allowing) addons, then lowest EWMA ms,
        // preserving original `slot` indices for tie-breaks and ranking order.
        let primary_id = ids.first().map(String::as_str);
        net_slots.sort_by(|&a, &b| {
            let ja = &jobs[a];
            let jb = &jobs[b];
            let pa = primary_id.is_some_and(|p| ja.req_id == p);
            let pb = primary_id.is_some_and(|p| jb.req_id == p);
            let (ca, ea) = health_priority(ja);
            let (cb, eb) = health_priority(jb);
            pb.cmp(&pa).then(cb.cmp(&ca)).then(ea.total_cmp(&eb)).then(a.cmp(&b))
        });

        let sem = Arc::new(tokio::sync::Semaphore::new(opts.max_concurrency.max(1)));
        // Spawn each fetch onto Tokio so dropping remaining JoinHandles on soft tail expiration
        // DETACHES slow addons instead of cancelling them, letting them warm caches & health and
        // keep HTTP/2 sockets alive. Top-priority slots claim initial permits synchronously in order.
        let mut pending: FuturesUnordered<_> = net_slots
            .into_iter()
            .map(|at| {
                let sem = Arc::clone(&sem);
                let permit = sem.clone().try_acquire_owned().ok();
                let fut = fetch_job(&jobs[at]);
                tokio::spawn(async move {
                    let _permit = match permit {
                        Some(p) => Some(p),
                        None => sem.acquire_owned().await.ok(),
                    };
                    (at, fut.await)
                })
            })
            .collect();

        type FetchItem = (usize, Option<Arc<[Stream]>>);
        enum Event {
            Done(Option<std::result::Result<FetchItem, tokio::task::JoinError>>),
            Flush,
            TailExpired,
        }

        loop {
            if pending.is_empty() {
                break;
            }
            let event = match (tail_deadline, flush_at) {
                (Some(tail), Some(flush)) => {
                    tokio::select! {
                        biased;
                        item = pending.next() => Event::Done(item),
                        () = tokio::time::sleep_until(flush) => Event::Flush,
                        () = tokio::time::sleep_until(tail) => Event::TailExpired,
                    }
                }
                (Some(tail), None) => {
                    tokio::select! {
                        biased;
                        item = pending.next() => Event::Done(item),
                        () = tokio::time::sleep_until(tail) => Event::TailExpired,
                    }
                }
                (None, Some(flush)) => {
                    tokio::select! {
                        biased;
                        item = pending.next() => Event::Done(item),
                        () = tokio::time::sleep_until(flush) => Event::Flush,
                    }
                }
                (None, None) => Event::Done(pending.next().await),
            };
            match event {
                Event::Done(None) => break,
                Event::Done(Some(joined)) => {
                    match joined {
                        Ok((at, answer)) => {
                            if apply_slot_answer(at, answer, jobs, &mut statuses, &mut acc) {
                                dirty_streams = true;
                            }
                        }
                        Err(e) => {
                            tracing::warn!("stream fetch task failed: {e}");
                        }
                    }
                    // Batch-drain all immediately-ready completions in this tick before snapshotting.
                    while let Some(Some(more)) = pending.next().now_or_never() {
                        match more {
                            Ok((at, answer)) => {
                                if apply_slot_answer(at, answer, jobs, &mut statuses, &mut acc) {
                                    dirty_streams = true;
                                }
                            }
                            Err(e) => {
                                tracing::warn!("stream fetch task failed: {e}");
                            }
                        }
                    }
                    dirty_partial = true;
                    let has_playable = acc.has_playable_match();
                    if has_playable && tail_deadline.is_none() {
                        let now = tokio::time::Instant::now();
                        tail_deadline = Some((now + opts.tail_cap).max(started + opts.tail_floor));
                    }
                    if !pending.is_empty() {
                        if has_playable && !first_playable_sent {
                            first_playable_sent = true;
                            if dirty_streams {
                                ranked_cache = acc.snapshot_arcs();
                                dirty_streams = false;
                            }
                            dirty_partial = false;
                            flush_at = None;
                            let (failed, waiting) = status_lists(jobs, &statuses);
                            on_partial(StreamsResult {
                                streams: ranked_cache.0.clone(),
                                failed,
                                hidden: ranked_cache.1,
                                asked: asked.clone(),
                                ids: ids.clone(),
                                waiting,
                            });
                        } else if flush_at.is_none() {
                            flush_at = Some(tokio::time::Instant::now() + opts.partial_debounce);
                        }
                    }
                }
                Event::Flush => {
                    flush_at = None;
                    if dirty_partial && !pending.is_empty() {
                        if dirty_streams {
                            ranked_cache = acc.snapshot_arcs();
                            dirty_streams = false;
                        }
                        dirty_partial = false;
                        let (failed, waiting) = status_lists(jobs, &statuses);
                        on_partial(StreamsResult {
                            streams: ranked_cache.0.clone(),
                            failed,
                            hidden: ranked_cache.1,
                            asked: asked.clone(),
                            ids: ids.clone(),
                            waiting,
                        });
                    }
                }
                Event::TailExpired => break,
            }
        }
    }

    // Mark any unfinished tail jobs as timed-out so callers never see stale `waiting` entries.
    for st in &mut statuses {
        if *st == SlotState::Pending {
            *st = SlotState::Failed;
        }
    }
    if dirty_streams {
        ranked_cache = acc.snapshot_arcs();
    }
    let (failed, waiting) = status_lists(jobs, &statuses);
    StreamsResult { streams: ranked_cache.0, failed, hidden: ranked_cache.1, asked, ids, waiting }
}

struct StreamJob {
    manifest_url: String,
    addon_name: String,
    req_id: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotState {
    Pending,
    Answered,
    Failed,
}

fn unique_addon_names(jobs: &[StreamJob]) -> Vec<String> {
    let mut seen: Vec<&str> = Vec::with_capacity(jobs.len());
    let mut names: Vec<String> = Vec::with_capacity(jobs.len());
    for j in jobs {
        let url = j.manifest_url.as_str();
        if !seen.contains(&url) {
            seen.push(url);
            names.push(j.addon_name.clone());
        }
    }
    names
}

/// Who failed and who is still out, in one pass over `jobs` and `statuses`.
/// Uses a stack-backed linear scan (zero temporary heap allocations for up to 16 distinct addons).
fn status_lists(jobs: &[StreamJob], statuses: &[SlotState]) -> (Vec<String>, Vec<String>) {
    // Add-ons go by their manifest URL here: two may share a name (L22).
    const ANSWERED: u8 = 1 << 0;
    const PENDING: u8 = 1 << 1;
    const FAILED: u8 = 1 << 2;
    const STACK_CAP: usize = 16;

    let mut stack: [(&str, &str, u8); STACK_CAP] = [("", "", 0); STACK_CAP];
    let mut stack_len = 0usize;
    let mut overflow: Vec<(&str, &str, u8)> = Vec::new();

    for (j, &st) in jobs.iter().zip(statuses) {
        let url = j.manifest_url.as_str();
        let bit = match st {
            SlotState::Answered => ANSWERED,
            SlotState::Pending => PENDING,
            SlotState::Failed => FAILED,
        };
        if let Some(entry) = stack[..stack_len].iter_mut().find(|(u, _, _)| *u == url) {
            entry.2 |= bit;
        } else if let Some(entry) = overflow.iter_mut().find(|(u, _, _)| *u == url) {
            entry.2 |= bit;
        } else if stack_len < STACK_CAP {
            stack[stack_len] = (url, j.addon_name.as_str(), bit);
            stack_len += 1;
        } else {
            overflow.push((url, j.addon_name.as_str(), bit));
        }
    }

    let mut failed = Vec::new();
    let mut waiting = Vec::new();
    for &(_, name, bits) in stack[..stack_len].iter().chain(overflow.iter()) {
        if (bits & ANSWERED) != 0 {
            continue;
        }
        if (bits & PENDING) != 0 {
            waiting.push(name.to_owned());
        } else if (bits & FAILED) != 0 {
            failed.push(name.to_owned());
        }
    }
    (failed, waiting)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Playable {
    Url { url: String },
    Torrent {},
    External { url: String },
    Unsupported { reason: String },
}

/// True when `url` looks like a local filesystem, rooted, drive-prefixed, UNC, or `file:` path
/// (including leading/trailing spaces).
pub fn is_local_or_unc(url: &str) -> bool {
    let trimmed = url.trim();
    let bytes = trimmed.as_bytes();
    let has_windows_drive = bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':');
    let is_file_scheme = bytes.get(..5).is_some_and(|p| p.eq_ignore_ascii_case(b"file:"));
    crate::downloads::is_local(url)
        || crate::downloads::is_local(trimmed)
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || has_windows_drive
        || is_file_scheme
}

/// Turn a stream into something playable: a link, a torrent, or a YouTube video opened outside.
#[tauri::command]
pub async fn resolve_stream(
    downloads: State<'_, Arc<Downloads>>,
    local_files: State<'_, Arc<LocalFiles>>,
    stream: Stream,
) -> Result<Playable> {
    if let Some(url) = stream.url.as_deref().filter(|u| !u.trim().is_empty()) {
        if is_local_or_unc(url) {
            if !(downloads.owns(url) || local_files.owns(url)) {
                return Ok(Playable::Unsupported { reason: "This file isn't available to Polarity.".into() });
            }
            return tokio::task::spawn_blocking(move || resolve_with(stream, |_| true))
                .await
                .map_err(|e| CmdError::Other(e.to_string()));
        }
    }
    Ok(resolve(stream))
}

pub fn resolve(stream: Stream) -> Playable {
    resolve_with(stream, |_| false)
}

pub fn resolve_with(stream: Stream, owns_local: impl FnOnce(&str) -> bool) -> Playable {
    if let Some(url) = stream.url.filter(|u| !u.trim().is_empty()) {
        if is_local_or_unc(&url) {
            if !owns_local(&url) {
                return Playable::Unsupported { reason: "This file isn't available to Polarity.".into() };
            }
            if !std::path::Path::new(&url).exists() {
                return Playable::Unsupported { reason: "This download is no longer on this device.".into() };
            }
        }
        return Playable::Url { url };
    }
    if stream.info_hash.as_deref().is_some_and(|h| !h.trim().is_empty()) {
        return Playable::Torrent {};
    }
    if let Some(yt) = stream.yt_id.filter(|y| !y.trim().is_empty()) {
        if !is_youtube_id(&yt) {
            return Playable::Unsupported { reason: "This stream's YouTube id isn't valid.".into() };
        }
        return Playable::External { url: format!("https://www.youtube.com/watch?v={yt}") };
    }
    if let Some(url) = stream.external_url.filter(|u| !u.trim().is_empty()) {
        return Playable::External { url };
    }
    Playable::Unsupported { reason: "This stream has no playable source.".into() }
}

// --- Addons --------------------------------------------------------------

/// The add-ons that are on, in the user's order: the ones asked for sources, subtitles, titles and lists.
fn active(state: &State<'_, AppState>) -> Vec<InstalledAddon> {
    state.store.locked().data.addons.iter().filter(|a| !a.disabled).cloned().collect()
}

#[tauri::command(async)]
pub fn addons_list(state: State<'_, AppState>) -> Vec<InstalledAddon> {
    state.core().addons()
}

#[tauri::command]
pub fn addons_bundled() -> Vec<String> {
    crate::BUNDLED_ADDONS.iter().map(|u| u.to_string()).collect()
}

/// Validates an add-on preview URL (e.g. from `stremio://` deep links): strictly public `https`,
/// no credentials or fragments, and path ending in `/manifest.json`.
fn validate_addon_preview_url(url: &str) -> Result<reqwest::Url> {
    let trimmed = url.trim();
    if trimmed.contains('#') {
        return Err(CmdError::Unsupported("Not an add-on's address".into()));
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| CmdError::Unsupported("Not an add-on's address".into()))?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
        || !parsed.path().ends_with("/manifest.json")
        || polar_addon::net_guard::is_non_public_host_literal(&parsed)
    {
        return Err(CmdError::Unsupported("Not an add-on's address".into()));
    }
    Ok(parsed)
}

/// Validates a manual add-on install URL (preserving direct local/LAN installs while requiring
/// `http(s)`, no credentials, `/manifest.json` path, and blocking metadata/link-local addresses).
fn validate_addon_install_url(url: &str) -> Result<reqwest::Url> {
    let manifest_url = polar_addon::normalize_manifest_url(url);
    let parsed = reqwest::Url::parse(manifest_url.trim())
        .map_err(|_| CmdError::Unsupported("Not an add-on's address".into()))?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || !parsed.path().ends_with("/manifest.json")
        || polar_addon::net_guard::is_always_blocked_url(&parsed)
    {
        return Err(CmdError::Unsupported("Not an add-on's address".into()));
    }
    Ok(parsed)
}

#[tauri::command]
pub async fn addon_preview(state: State<'_, AppState>, url: String) -> Result<Manifest> {
    let parsed = validate_addon_preview_url(&url)?;
    // `parsed` is lexically public, so `AddonClient::manifest` routes through `PUBLIC_HTTP`
    // (enforcing `PublicIpResolver` DNS pinning and `public_redirect_policy`).
    Ok(state.addons.manifest(parsed.as_str()).await?)
}

#[tauri::command]
pub async fn addon_install(state: State<'_, AppState>, url: String) -> Result<InstalledAddon> {
    let parsed = validate_addon_install_url(&url)?;
    let manifest_url = parsed.to_string();
    // `AddonClient::manifest_fresh` enforces `PublicIpResolver` + public redirects on public hosts,
    // and `NoMetadataIpResolver` + no-metadata/public-to-private redirects on direct local/LAN hosts.
    let mut manifest = state.addons.manifest_fresh(&manifest_url).await?;
    manifest.behavior_hints.get_or_insert_with(Default::default);
    let mut addon = InstalledAddon { manifest_url, manifest, disabled: false };
    state.persist_now(|d| match d.addons.iter_mut().find(|a| a.manifest.id == addon.manifest.id) {
        Some(slot) => {
            addon.disabled = slot.disabled;
            *slot = addon.clone();
        }
        None => d.addons.push(addon.clone()),
    })?;
    state.addons.clear_cache();
    Ok(addon)
}

#[tauri::command(async)]
pub fn addon_set_enabled(state: State<'_, AppState>, id: String, enabled: bool) -> Result<()> {
    let changed = state.persist_now_if(|d| {
        if let Some(a) = d.addons.iter_mut().find(|a| a.manifest.id == id) {
            let next = !enabled;
            if a.disabled != next {
                a.disabled = next;
                return true;
            }
        }
        false
    })?;
    if changed {
        state.addons.clear_cache();
    }
    Ok(())
}

#[tauri::command(async)]
pub fn addon_reorder(state: State<'_, AppState>, ids: Vec<String>) -> Result<()> {
    state.persist_now(|d| {
        d.addons.sort_by_key(|a| ids.iter().position(|id| *id == a.manifest.id).unwrap_or(usize::MAX));
    })?;
    state.addons.clear_cache();
    Ok(())
}

#[tauri::command(async)]
pub fn addon_remove(state: State<'_, AppState>, id: String) -> Result<()> {
    let removed = state.persist_now_if(|d| {
        let before = d.addons.len();
        d.addons.retain(|a| a.manifest.id != id);
        d.addons.len() != before
    })?;
    if removed {
        state.addons.clear_cache();
    }
    Ok(())
}

// --- Library & progress --------------------------------------------------

#[tauri::command(async)]
pub fn library_list(state: State<'_, AppState>) -> Vec<LibraryItem> {
    state.core().library()
}

#[tauri::command(async)]
pub fn library_toggle(state: State<'_, AppState>, item: MetaPreview) -> Result<bool> {
    let item =
        LibraryItem { id: item.id, ty: item.ty, name: item.name, poster: item.poster, added_at: 0, updated_at: 0 };
    Ok(state.core().toggle_library(item)?)
}

#[tauri::command(async)]
pub fn progress_for(state: State<'_, AppState>, meta_id: String) -> Vec<Progress> {
    state.core().progress_for(&meta_id)
}

#[tauri::command(async)]
pub fn progress_save(state: State<'_, AppState>, progress: Progress) -> Result<()> {
    Ok(state.core().progress_save(progress)?)
}

#[tauri::command(async)]
pub fn progress_save_many(state: State<'_, AppState>, progress: Vec<Progress>) -> Result<()> {
    state.persist(|d| d.space_mut().progress_save(progress, now()))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub library: usize,
    pub progress: usize,
}

#[tauri::command(async)]
pub fn library_import(
    state: State<'_, AppState>,
    library: Vec<LibraryItem>,
    progress: Vec<Progress>,
    space: Option<String>,
) -> Result<Imported> {
    let mut added = (0, 0);
    state.persist_now_if(|d| {
        let target = match space.as_deref() {
            Some(crate::store::LOCAL_SPACE) => Some(d.spaces.entry(crate::store::LOCAL_SPACE.into()).or_default()),
            Some(id) => d.spaces.get_mut(id),
            None => Some(d.space_mut()),
        };
        let Some(s) = target else { return false };
        added = s.import_exported(library, progress, now());
        true
    })?;
    Ok(Imported { library: added.0, progress: added.1 })
}

#[tauri::command(async)]
pub fn continue_watching(state: State<'_, AppState>) -> Vec<Progress> {
    state.core().continue_watching()
}

#[tauri::command(async)]
pub fn watch_history(state: State<'_, AppState>) -> Vec<Progress> {
    state.core().watch_history()
}

#[tauri::command]
pub async fn link_anime(state: State<'_, AppState>, mut link: AnimeLink) -> Result<bool> {
    if !link.is_valid() {
        return Err(CmdError::Unsupported(format!("not a title id Polarity keys by: {}", link.canonical)));
    }
    let already_same = {
        let store = state.store.locked();
        store.data.space().is_some_and(|s| s.links.get(&link.anilist).is_some_and(|old| old.same_target(&link)))
    };
    if already_same {
        return Ok(false);
    }
    let listed = state.anime_lists.find(&polar_anime::AnimeKey::Anilist(link.anilist)).await.and_then(|m| m.imdb_id);
    let skip = {
        let store = state.store.locked();
        store.data.space().is_some_and(|s| {
            s.links.get(&link.anilist).is_some_and(|old| old.same_target(&link))
                || !s.needs_link(&link, listed.as_deref())
        })
    };
    if skip {
        return Ok(false);
    }
    link.updated_at = now();
    state.persist_if(|d| d.space_mut().link_anime(link))
}

#[tauri::command]
pub async fn unlink_anime(state: State<'_, AppState>, anilist: u32) -> Result<bool> {
    state.persist_if(|d| d.space_mut().unlink_anime(anilist, now()))
}

#[tauri::command(async)]
pub fn anime_links(state: State<'_, AppState>) -> Vec<AnimeLink> {
    state
        .store
        .locked()
        .data
        .space()
        .map(|s| s.links.values().filter(|l| !l.removed).cloned().collect())
        .unwrap_or_default()
}

// --- Settings ------------------------------------------------------------

#[tauri::command(async)]
pub fn store_problem(state: State<'_, AppState>, downloads: State<'_, Arc<Downloads>>) -> Option<String> {
    state.core().storage_problem().or_else(|| downloads.problem().map(str::to_owned))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    #[serde(flatten)]
    settings: Settings,
    metadata_source: &'static str,
}

#[tauri::command(async)]
pub fn settings_get(state: State<'_, AppState>) -> SettingsView {
    SettingsView { settings: state.core().settings(), metadata_source: state.indexer().source() }
}

fn stream_filter_settings_changed(prev: &Settings, next: &Settings) -> bool {
    prev.max_resolution != next.max_resolution
        || prev.max_movie_size_gb.to_bits() != next.max_movie_size_gb.to_bits()
        || prev.max_episode_size_gb.to_bits() != next.max_episode_size_gb.to_bits()
        || prev.hide_cam != next.hide_cam
        || prev.exclude_keywords != next.exclude_keywords
}

#[tauri::command(async)]
pub fn settings_set(state: State<'_, AppState>, mut settings: Settings) -> Result<SettingsView> {
    settings.bound_custom_themes();
    let prev = state.core().settings();
    let clear_streams = stream_filter_settings_changed(&prev, &settings);
    state.core().update_settings(settings.clone())?;
    if clear_streams {
        state.addons.clear_cache();
    }
    Ok(SettingsView { settings, metadata_source: state.indexer().source() })
}

#[tauri::command]
pub fn settings_defaults() -> Settings {
    Settings::default()
}

#[tauri::command(async)]
pub fn settings_reset(state: State<'_, AppState>) -> Result<SettingsView> {
    let current = state.core().settings();
    settings_set(
        state,
        Settings {
            tmdb_key: current.tmdb_key,
            seekr_key: current.seekr_key,
            mdblist_key: current.mdblist_key,
            omdb_key: current.omdb_key,
            language: current.language,
            ..Settings::default()
        },
    )
}

// --- Subtitles & Pictures ------------------------------------------------

const SUBTITLE_VTT_CACHE_MAX: usize = 32;
const SUBTITLE_VTT_TTL: Duration = Duration::from_secs(15 * 60);

fn subtitle_vtt_cache() -> &'static SingleflightCache<String, String> {
    static CACHE: OnceLock<SingleflightCache<String, String>> = OnceLock::new();
    CACHE.get_or_init(|| SingleflightCache::new(SUBTITLE_VTT_CACHE_MAX))
}

fn validate_subtitle_url(url: &str) -> Result<reqwest::Url> {
    let parsed = reqwest::Url::parse(url.trim()).map_err(|_| CmdError::Unsupported("invalid subtitle url".into()))?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || polar_addon::net_guard::is_non_public_host_literal(&parsed)
    {
        return Err(CmdError::Unsupported("blocked subtitle url".into()));
    }
    Ok(parsed)
}

fn is_rejected_subtitle_content_type(ct: &str) -> bool {
    let lower = ct.trim().to_ascii_lowercase();
    let mime = lower.split(';').next().unwrap_or("").trim();
    mime == "text/html"
        || mime == "application/xhtml+xml"
        || mime == "application/json"
        || mime.ends_with("+json")
        || mime == "application/javascript"
        || mime == "text/javascript"
        || mime == "application/pdf"
        || mime == "application/zip"
        || mime == "application/gzip"
        || mime.starts_with("image/")
        || mime.starts_with("video/")
        || mime.starts_with("audio/")
}

fn is_cue_timestamp(raw: &str) -> bool {
    let mut parts = raw.split(':');
    let Some(first) = parts.next() else { return false };
    let Some(second) = parts.next() else { return false };
    let (sec_frac, has_hours) = match (parts.next(), parts.next()) {
        (None, _) => (second, false),
        (Some(third), None) => (third, true),
        (Some(_), Some(_)) => return false,
    };
    if has_hours {
        if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        if second.len() != 2 || !second.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
    } else if first.len() != 2 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Some((sec, frac)) = sec_frac.split_once('.').or_else(|| sec_frac.split_once(',')) else {
        return false;
    };
    sec.len() == 2
        && sec.bytes().all(|b| b.is_ascii_digit())
        && (1..=3).contains(&frac.len())
        && frac.bytes().all(|b| b.is_ascii_digit())
}

fn is_cue_timing_line(line: &str) -> bool {
    let Some((left, right)) = line.split_once("-->") else {
        return false;
    };
    let start = left.trim();
    let end = right.trim().split_ascii_whitespace().next().unwrap_or("");
    is_cue_timestamp(start) && is_cue_timestamp(end)
}

fn decode_subtitle_preview(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    match bytes {
        [0xFF, 0xFE, rest @ ..] => {
            let iter = rest.as_chunks::<2>().0.iter().map(|&p| u16::from_le_bytes(p));
            let mut out = String::with_capacity(rest.len() / 2);
            for ch in char::decode_utf16(iter) {
                out.push(ch.unwrap_or(char::REPLACEMENT_CHARACTER));
            }
            Some(out)
        }
        [0xFE, 0xFF, rest @ ..] => {
            let iter = rest.as_chunks::<2>().0.iter().map(|&p| u16::from_be_bytes(p));
            let mut out = String::with_capacity(rest.len() / 2);
            for ch in char::decode_utf16(iter) {
                out.push(ch.unwrap_or(char::REPLACEMENT_CHARACTER));
            }
            Some(out)
        }
        _ => {
            // Non-UTF-16 binary payloads (NUL bytes or common archive/media/doc headers) are not subtitles.
            if bytes.contains(&0)
                || bytes.starts_with(b"\x1f\x8b")
                || bytes.starts_with(b"PK\x03\x04")
                || bytes.starts_with(b"%PDF")
                || bytes.starts_with(b"\x89PNG")
                || bytes.starts_with(b"\xff\xd8\xff")
                || bytes.starts_with(b"GIF8")
            {
                return None;
            }
            match std::str::from_utf8(bytes) {
                Ok(s) => Some(s.to_owned()),
                Err(_) => Some(bytes.iter().map(|&b| b as char).collect()),
            }
        }
    }
}

/// Validates that `bytes` represent a WebVTT or SRT subtitle payload (rejecting HTML, JSON,
/// binary files, and arbitrary text) before converting to WebVTT and caching.
fn validate_and_convert_subtitle(bytes: &[u8]) -> Result<String> {
    let decoded = decode_subtitle_preview(bytes)
        .ok_or_else(|| CmdError::Unsupported("response is not a valid subtitle file".into()))?;
    let stripped = decoded.trim_start_matches('\u{feff}').trim_start();
    if stripped.is_empty() {
        return Err(CmdError::Unsupported("subtitle file is empty".into()));
    }
    if let Some(after) = stripped.strip_prefix("WEBVTT") {
        let valid_header = after.is_empty() || matches!(after.as_bytes()[0], b' ' | b'\t' | b'\r' | b'\n');
        if valid_header {
            return Ok(polar_addon::subs::to_vtt(bytes));
        }
    }
    if stripped.starts_with('<') || stripped.starts_with('{') || stripped.starts_with('[') {
        return Err(CmdError::Unsupported("response is not a valid subtitle file".into()));
    }
    if !stripped.lines().any(is_cue_timing_line) {
        return Err(CmdError::Unsupported("response is not a valid subtitle file".into()));
    }
    Ok(polar_addon::subs::to_vtt(bytes))
}

async fn fetch_subtitle_vtt_with(client: &reqwest::Client, url: reqwest::Url) -> Result<String> {
    let mut res = client
        .get(url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| CmdError::Addon(polar_addon::AddonError::from(e)))?
        .error_for_status()
        .map_err(|e| CmdError::Addon(polar_addon::AddonError::from(e)))?;
    if let Some(ct) = res.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()) {
        if is_rejected_subtitle_content_type(ct) {
            return Err(CmdError::Unsupported("response is not a valid subtitle file".into()));
        }
    }
    if res.content_length().is_some_and(|len| len > polar_addon::client::FILE_MAX as u64) {
        return Err(CmdError::Unsupported("subtitle file is too large".into()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| CmdError::Addon(polar_addon::AddonError::from(e)))? {
        if bytes.len().saturating_add(chunk.len()) > polar_addon::client::FILE_MAX {
            return Err(CmdError::Unsupported("subtitle file is too large".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    validate_and_convert_subtitle(&bytes)
}

fn picture_log_host(url: &str) -> String {
    reqwest::Url::parse(url.trim())
        .map(|u| polar_addon::net_guard::host_label(&u))
        .unwrap_or_else(|_| "unknown host".into())
}

#[tauri::command]
pub async fn subtitles(
    state: State<'_, AppState>,
    ty: String,
    video_id: String,
    video_size: Option<u64>,
    filename: Option<String>,
) -> Result<Vec<SubtitleOption>> {
    let file = polar_addon::VideoFile {
        size: video_size.filter(|n| *n > 0),
        name: filename.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()),
    };
    Ok(fetch_subtitles(&state.addons, &active(&state), &state.subtitle_urls, &ty, &video_id, &file, true).await)
}

#[tauri::command]
pub async fn subtitle_vtt(state: State<'_, AppState>, url: String) -> Result<String> {
    if !state.subtitle_urls.was_offered(&url) {
        return Err(CmdError::Unsupported("not a subtitle an addon offered".into()));
    }
    let parsed = validate_subtitle_url(&url)?;
    let key = parsed.to_string();
    subtitle_vtt_cache()
        .get_or_try_fetch(key, move || async move {
            let client = polar_addon::public_http_client();
            let vtt = fetch_subtitle_vtt_with(&client, parsed).await?;
            Ok((vtt, SUBTITLE_VTT_TTL))
        })
        .await
}

#[tauri::command]
pub async fn picture_bytes(state: State<'_, AppState>, url: String) -> Result<tauri::ipc::Response> {
    match state.pictures().fetch(&url).await {
        Ok(bytes) => Ok(tauri::ipc::Response::new(bytes)),
        Err(reason) => {
            let host = picture_log_host(&url);
            tracing::warn!(target: "polar", "logo: no picture from {host} to measure: {reason}");
            Err(CmdError::Upstream(reason))
        }
    }
}

// --- Seekr, IntroDB, MAL, Ratings, Letterboxd, Trailers ------------------

#[tauri::command]
pub async fn seek_previews(
    state: State<'_, AppState>,
    video_id: String,
    duration_ms: u64,
) -> Result<Option<crate::seekr::PreviewTrack>> {
    let key = {
        let store = state.store.locked();
        let s = &store.data.settings;
        s.seekr_key.clone().filter(|k| s.seek_previews && !k.trim().is_empty())
    };
    let Some(key) = key else { return Ok(None) };
    state.seekr.track(key.trim(), &video_id, duration_ms).await.map_err(CmdError::Upstream)
}

#[tauri::command]
pub async fn seekr_validate(state: State<'_, AppState>, key: String) -> Result<Option<String>> {
    state.seekr.validate(key.trim()).await.map_err(CmdError::Upstream)
}

#[tauri::command]
pub async fn skip_segments(state: State<'_, AppState>, video_id: String) -> Result<crate::introdb::Segments> {
    state.introdb.segments(&video_id).await.map_err(CmdError::Upstream)
}

#[tauri::command]
pub async fn mal_api(
    state: State<'_, AppState>,
    method: String,
    path: String,
    query: Vec<(String, String)>,
    form: Vec<(String, String)>,
    token: String,
) -> Result<crate::mal::Answer> {
    state.mal.api(&method, &path, &query, &form, &token).await.map_err(CmdError::Upstream)
}

#[tauri::command]
pub async fn mal_token(state: State<'_, AppState>, form: Vec<(String, String)>) -> Result<crate::mal::Answer> {
    state.mal.token(&form).await.map_err(CmdError::Upstream)
}

#[tauri::command]
pub async fn ratings(state: State<'_, AppState>, ty: String, id: String) -> Result<crate::ratings::Ratings> {
    let (mdblist, omdb, providers) = {
        let store = state.store.locked();
        let s = &store.data.settings;
        let key = |k: &Option<String>| {
            k.as_deref().map(str::trim).filter(|k| s.ratings_enabled && !k.is_empty()).map(str::to_owned)
        };
        (key(&s.mdblist_key), key(&s.omdb_key), s.ratings_providers.clone())
    };
    let any_provider = providers.imdb
        || providers.tmdb
        || providers.rotten_tomatoes
        || providers.audience
        || providers.metacritic
        || providers.trakt
        || providers.letterboxd
        || providers.mal;
    if !any_provider {
        return Ok(crate::ratings::Ratings::default());
    }
    let mut r = state.ratings.get(&id, &ty, mdblist.as_deref(), omdb.as_deref()).await;
    filter_ratings(&mut r, &providers);
    Ok(r)
}

#[tauri::command]
pub async fn episode_ratings(imdb_id: String) -> Vec<crate::episode_ratings::EpisodeRating> {
    crate::episode_ratings::get(&imdb_id).await
}

#[tauri::command]
pub async fn letterboxd_list(url: String) -> Result<crate::letterboxd::LetterboxdList> {
    crate::letterboxd::read_list(&url).await
}

#[tauri::command]
pub async fn trailer(imdb_id: String) -> Option<crate::trailers::Trailer> {
    crate::trailers::imdb_trailer(&imdb_id).await
}

#[tauri::command]
pub async fn youtube_embed_origin() -> Result<String> {
    crate::yt_embed::origin().await.map_err(CmdError::Other)
}

// --- Anime ---------------------------------------------------------------

#[tauri::command]
pub async fn anime_episode_flags(
    state: State<'_, AppState>,
    mal_id: u32,
    slugs: Vec<String>,
) -> Result<polar_anime::EpisodeFlags> {
    Ok(state.fillers.get(mal_id, &slugs).await)
}

#[tauri::command]
pub async fn anime_ids(
    state: State<'_, AppState>,
    key: String,
    value: String,
) -> Result<Option<polar_anime::AnimeMapping>> {
    use polar_anime::AnimeKey;
    let num = || value.parse::<u32>().ok();
    let key = match key.as_str() {
        "anilist_id" => num().map(AnimeKey::Anilist),
        "mal_id" => num().map(AnimeKey::Mal),
        "kitsu_id" => num().map(AnimeKey::Kitsu),
        "imdb_id" => Some(AnimeKey::Imdb(value.clone())),
        _ => None,
    };
    let Some(key) = key else { return Ok(None) };
    Ok(state.anime_lists.find(&key).await)
}

/// Instant local-only check whether an IMDb, TMDB, Kitsu, AniList, or MAL id (optionally
/// episode-suffixed) corresponds to an anime in the local index. Never blocks on network I/O.
#[tauri::command]
pub async fn is_anime(state: State<'_, AppState>, id: String) -> Result<bool> {
    Ok(check_is_anime_local(&state.anime_lists, &id).await)
}

async fn check_is_anime_local(lists: &polar_anime::AnimeLists, id: &str) -> bool {
    let raw = id.trim();
    if raw.is_empty() {
        return false;
    }
    if let Some((prefix, rest)) = raw.split_once(':') {
        let first_seg = rest.split(':').next().unwrap_or("");
        if matches!(prefix, "kitsu" | "anilist" | "mal") && first_seg.parse::<u32>().is_ok() {
            return true;
        }
    }
    if raw.starts_with("tt") {
        let base = raw.split(':').next().unwrap_or(raw);
        if base.len() <= 2 || !base[2..].bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        return lists.with_local_lookup(|idx| idx.is_some_and(|i| i.is_anime_imdb(base))).await;
    }
    if let Some(rest) = raw.strip_prefix("tmdb:") {
        let (ty_hint, num_str) = if let Some(r) = rest.strip_prefix("movie:") {
            (Some("movie"), r.split(':').next().unwrap_or(""))
        } else if let Some(r) = rest.strip_prefix("series:").or_else(|| rest.strip_prefix("tv:")) {
            (Some("series"), r.split(':').next().unwrap_or(""))
        } else {
            (None, rest.split(':').next().unwrap_or(""))
        };
        let Ok(tmdb_id) = num_str.parse::<u32>() else {
            return false;
        };
        return lists
            .with_local_lookup(|idx| {
                idx.is_some_and(|i| match ty_hint {
                    Some(ty) => i.is_anime_tmdb(ty, tmdb_id),
                    None => i.is_anime_tmdb("series", tmdb_id) || i.is_anime_tmdb("movie", tmdb_id),
                })
            })
            .await;
    }
    false
}

#[derive(Serialize)]
pub struct CacheInfo {
    path: String,
    bytes: u64,
}

#[tauri::command]
pub async fn anime_cache(state: State<'_, AppState>) -> Result<CacheInfo> {
    let path = state.fillers.path().parent().map(|d| d.display().to_string()).unwrap_or_default();
    let (a, b, c, d) = tokio::join!(
        state.fillers.size(),
        state.anime_lists.size(),
        state.anime_catalog.size(),
        state.smart_search.size(),
    );
    Ok(CacheInfo { path, bytes: a + b + c + d })
}

#[tauri::command]
pub async fn anime_cache_clear(state: State<'_, AppState>) -> Result<()> {
    tokio::join!(
        state.fillers.clear(),
        state.anime_lists.clear(),
        state.anime_catalog.clear(),
        state.smart_search.clear(),
    );
    Ok(())
}

#[tauri::command]
pub async fn anime_home(state: State<'_, AppState>) -> Result<polar_anime::AnimeHome> {
    let use_tmdb = state.store.locked().data.settings.tmdb_anime_catalogs;
    Ok(app_anime::anime_home(&state.indexer(), &state.anime_lists, &state.anime_catalog, true, use_tmdb).await?)
}

#[tauri::command]
pub async fn anime_shelf(
    state: State<'_, AppState>,
    shelf: String,
    genre: Option<String>,
    page: Option<u32>,
) -> Result<polar_anime::AnimeBrowsePage> {
    let indexer = state.indexer();
    let use_tmdb = indexer.has_tmdb() && state.store.locked().data.settings.tmdb_anime_catalogs;
    Ok(app_anime::resolve_evergreen_shelf(
        &indexer,
        &state.anime_lists,
        &state.anime_catalog,
        use_tmdb,
        &shelf,
        genre.as_deref(),
        page.unwrap_or(1),
    )
    .await?)
}

#[tauri::command]
pub async fn anime_schedule(state: State<'_, AppState>, day: Option<String>) -> Result<Vec<polar_anime::AnimeItem>> {
    Ok(app_anime::anime_schedule(&state.indexer(), &state.anime_lists, &state.anime_catalog, day.as_deref()).await?)
}

/// Filterable/searchable anime browse grid (clean live catalog; smart search runs separately via `smart_search_v2`).
#[tauri::command]
pub async fn anime_browse(
    state: State<'_, AppState>,
    query: polar_anime::AnimeBrowseQuery,
) -> Result<polar_anime::AnimeBrowsePage> {
    Ok(app_anime::anime_browse(&state.indexer(), &state.anime_lists, &state.anime_catalog, &query, None).await?)
}

#[tauri::command]
pub async fn anime_show_info(state: State<'_, AppState>, id: String) -> Result<polar_anime::AnimeShowInfo> {
    Ok(app_anime::anime_show_info(&state.anime_lists, &id, true).await)
}

#[tauri::command]
pub async fn anime_characters(state: State<'_, AppState>, mal_id: u32) -> Result<Vec<polar_anime::AnimeCharacter>> {
    state.anime_catalog.characters(mal_id).await.map_err(CmdError::Upstream)
}

#[tauri::command]
pub async fn anime_details(
    state: State<'_, AppState>,
    anilist_id: Option<u32>,
    mal_id: Option<u32>,
) -> Result<polar_anime::AnimeRichDetails> {
    state.anime_catalog.details(anilist_id, mal_id).await.map_err(CmdError::Upstream)
}

// --- Shell ---------------------------------------------------------------

/// Opens a web page (e.g. a title on IMDb) in the default browser. Only
/// https links, so the webview can't use this to launch anything else.
#[tauri::command]
pub async fn open_external(app: tauri::AppHandle, url: String) -> Result<()> {
    use tauri_plugin_opener::OpenerExt;
    if !url.starts_with("https://") {
        return Err(CmdError::Unsupported("only https links can be opened".into()));
    }
    tokio::task::spawn_blocking(move || app.opener().open_url(url, None::<&str>))
        .await
        .map_err(|e| CmdError::Other(e.to_string()))?
        .map_err(|e| CmdError::Other(e.to_string()))
}

#[tauri::command]
pub fn window_can_pin() -> bool {
    #[cfg(target_os = "linux")]
    {
        let wayland = std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland"))
            || std::env::var_os("WAYLAND_DISPLAY").is_some();
        let x11 = std::env::var("GDK_BACKEND").is_ok_and(|b| b.starts_with("x11"));
        !wayland || x11
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

#[cfg(test)]
#[path = "contract.rs"]
mod contract;

fn is_youtube_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_video_ids_pass() {
        assert!(is_youtube_id("dQw4w9WgXcQ"));
        assert!(is_youtube_id("a-b_c-d_e-f"));
        assert!(!is_youtube_id("dQw4w9WgXc"));
        assert!(!is_youtube_id("dQw4w9WgXcQ&list=x"));
        assert!(!is_youtube_id("dQw4w9WgX/Q"));
    }

    fn addon(name: &str) -> InstalledAddon {
        let manifest = Manifest {
            id: name.into(),
            version: "1".into(),
            name: name.into(),
            description: None,
            logo: None,
            resources: vec![],
            types: vec![],
            catalogs: vec![],
            id_prefixes: None,
            behavior_hints: None,
        };
        InstalledAddon { manifest_url: format!("https://{name}.example.com/manifest.json"), manifest, disabled: false }
    }

    fn source(title: &str) -> Stream {
        Stream {
            url: Some(format!("https://media.example.com/{title}.mkv")),
            title: Some(title.into()),
            ..Default::default()
        }
    }

    fn summary(jobs: &[(InstalledAddon, String)], slots: &[Option<Option<Vec<Stream>>>]) -> StreamsResult {
        let stream_jobs: Vec<StreamJob> = jobs
            .iter()
            .map(|(a, id)| StreamJob {
                manifest_url: a.manifest_url.clone(),
                addon_name: a.manifest.name.clone(),
                req_id: id.clone(),
            })
            .collect();
        let mut acc = StreamAccumulator::new(stream_jobs.len(), Settings::default().stream_filter("movie"), None);
        let mut statuses = vec![SlotState::Pending; stream_jobs.len()];
        for (at, (j, slot)) in stream_jobs.iter().zip(slots).enumerate() {
            match slot {
                Some(Some(streams)) => {
                    statuses[at] = SlotState::Answered;
                    acc.set_slot_asked(
                        at,
                        streams.iter().cloned().map(|stream| Asked {
                            addon: j.addon_name.clone(),
                            request: Some(j.req_id.clone()),
                            stream,
                        }),
                    );
                }
                Some(None) => statuses[at] = SlotState::Failed,
                None => statuses[at] = SlotState::Pending,
            }
        }
        let (streams, hidden) = acc.snapshot_arcs();
        let (failed, waiting) = status_lists(&stream_jobs, &statuses);
        StreamsResult {
            streams,
            failed,
            hidden,
            asked: unique_addon_names(&stream_jobs),
            ids: vec!["tt0000000".into()],
            waiting,
        }
    }

    #[test]
    fn a_partial_answer_names_who_is_still_out() {
        let jobs = vec![(addon("first"), "tt0000000".into()), (addon("second"), "tt0000000".into())];
        let so_far = summary(&jobs, &[None, Some(Some(vec![source("film 1080p")]))]);
        assert_eq!(so_far.streams.len(), 1);
        assert_eq!(so_far.waiting, vec!["first".to_string()]);
        assert!(so_far.failed.is_empty());
        assert_eq!(so_far.asked, vec!["first".to_string(), "second".to_string()]);

        let whole = summary(&jobs, &[Some(None), Some(Some(vec![source("film 1080p")]))]);
        assert!(whole.waiting.is_empty());
        assert_eq!(whole.failed, vec!["first".to_string()]);
    }

    #[test]
    fn equally_good_sources_keep_the_add_on_order_whoever_answers_first() {
        let jobs = vec![(addon("first"), "tt0000000".into()), (addon("second"), "tt0000000".into())];
        let whole =
            summary(&jobs, &[Some(Some(vec![source("film a 1080p")])), Some(Some(vec![source("film b 1080p")]))]);
        let addons: Vec<_> = whole.streams.iter().map(|s| s.addon.clone()).collect();
        assert_eq!(addons, vec!["first".to_string(), "second".to_string()]);
    }

    #[test]
    fn an_add_on_still_out_for_one_id_is_not_failed_yet() {
        let a = addon("both");
        let jobs = vec![(a.clone(), "tt0000000".into()), (a, "kitsu:1".into())];
        let so_far = summary(&jobs, &[Some(None), None]);
        assert!(so_far.failed.is_empty());
        assert_eq!(so_far.waiting, vec!["both".to_string()]);
    }

    fn no_cache(_: &StreamJob) -> Option<Arc<[Stream]>> {
        None
    }

    fn no_open_circuit(_: &StreamJob) -> bool {
        false
    }

    fn equal_priority(_: &StreamJob) -> (bool, f64) {
        (true, 100.0)
    }

    #[tokio::test]
    async fn streams_tail_cap_cuts_off_hanging_addon_after_first_streams() {
        let jobs = vec![
            StreamJob {
                manifest_url: "https://fast.example.invalid/manifest.json".into(),
                addon_name: "FastAddon".into(),
                req_id: "tt0000001:1:1".into(),
            },
            StreamJob {
                manifest_url: "https://hanging.example.invalid/manifest.json".into(),
                addon_name: "HangingAddon".into(),
                req_id: "tt0000001:1:1".into(),
            },
        ];
        let started = tokio::time::Instant::now();
        let mut partials = Vec::new();
        let res = run_streams_fanout(
            &jobs,
            vec!["tt0000001:1:1".into()],
            Settings::default().stream_filter("series"),
            None,
            FanoutOptions {
                max_concurrency: 4,
                tail_cap: Duration::from_millis(120),
                tail_floor: Duration::from_millis(120),
                partial_debounce: Duration::from_millis(40),
                bypass_cache: false,
            },
            no_cache,
            no_open_circuit,
            equal_priority,
            |job| {
                let name = job.addon_name.clone();
                async move {
                    if name == "FastAddon" {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                        Some(Arc::from([source("Silver Harbor S01E01 1080p")]))
                    } else {
                        tokio::time::sleep(Duration::from_secs(10)).await;
                        Some(Arc::from([source("Never Reached 1080p")]))
                    }
                }
            },
            |snap| partials.push(snap),
        )
        .await;

        assert!(started.elapsed() < Duration::from_secs(1), "tail cap did not cut off hanging addon");
        assert_eq!(partials.len(), 1, "first playable arrival should emit immediately");
        assert_eq!(partials[0].waiting, vec!["HangingAddon".to_string()]);
        assert_eq!(res.streams.len(), 1);
        assert!(res.waiting.is_empty());
        assert_eq!(res.failed, vec!["HangingAddon".to_string()]);
    }

    #[tokio::test]
    async fn streams_partial_emits_coalesce_bursts_and_bound_concurrency() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let jobs: Vec<StreamJob> = (0..10)
            .map(|i| StreamJob {
                manifest_url: format!("https://addon-{i}.example.invalid/manifest.json"),
                addon_name: format!("Addon{i}"),
                req_id: "tt0000002".into(),
            })
            .collect();
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let mut partials = 0usize;

        let res = run_streams_fanout(
            &jobs,
            vec!["tt0000002".into()],
            Settings::default().stream_filter("movie"),
            None,
            FanoutOptions {
                max_concurrency: 3,
                tail_cap: Duration::from_secs(2),
                tail_floor: Duration::from_secs(2),
                partial_debounce: Duration::from_millis(80),
                bypass_cache: false,
            },
            no_cache,
            no_open_circuit,
            equal_priority,
            |job| {
                let title = format!("Titan Vanguard {} 1080p", job.addon_name);
                let in_flight = Arc::clone(&in_flight);
                let max_seen = Arc::clone(&max_seen);
                async move {
                    let cur = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    max_seen.fetch_max(cur, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(8)).await;
                    in_flight.fetch_sub(1, Ordering::SeqCst);
                    Some(Arc::from([source(&title)]))
                }
            },
            |_| partials += 1,
        )
        .await;

        assert!(max_seen.load(Ordering::SeqCst) <= 3, "concurrency exceeded cap: {}", max_seen.load(Ordering::SeqCst));
        assert_eq!(res.streams.len(), 10);
        assert!(res.waiting.is_empty());
        assert!((1..=3).contains(&partials), "expected coalesced partial emits, got {partials}");
    }

    #[tokio::test]
    async fn cache_hit_fast_lane_emits_instant_partial_without_starving_slow_addons() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let jobs = vec![
            StreamJob {
                manifest_url: "https://cached.example.invalid/manifest.json".into(),
                addon_name: "CachedAddon".into(),
                req_id: "tt0000003".into(),
            },
            StreamJob {
                manifest_url: "https://slow.example.invalid/manifest.json".into(),
                addon_name: "SlowAddon".into(),
                req_id: "tt0000003".into(),
            },
        ];
        let network_calls = Arc::new(AtomicUsize::new(0));
        let started = tokio::time::Instant::now();
        let mut partial_times = Vec::new();
        let mut partials = Vec::new();

        let res = run_streams_fanout(
            &jobs,
            vec!["tt0000003".into()],
            Settings::default().stream_filter("movie"),
            None,
            FanoutOptions {
                max_concurrency: 4,
                tail_cap: Duration::from_millis(60),
                tail_floor: Duration::from_millis(350),
                partial_debounce: Duration::from_millis(40),
                bypass_cache: false,
            },
            |job| (job.addon_name == "CachedAddon").then(|| Arc::from([source("Northwind Chronicle Cached 1080p")])),
            no_open_circuit,
            equal_priority,
            |job| {
                let name = job.addon_name.clone();
                let calls = Arc::clone(&network_calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(name, "SlowAddon", "cached addon must never hit network fetch");
                    // Longer than `tail_cap` (60ms) but inside `tail_floor` (350ms): must NOT be starved!
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    Some(Arc::from([source("Northwind Chronicle Fresh 2160p")]))
                }
            },
            |snap| {
                partial_times.push(started.elapsed());
                partials.push(snap);
            },
        )
        .await;

        assert_eq!(network_calls.load(Ordering::SeqCst), 1);
        assert_eq!(partials.len(), 1, "cache fast lane should emit one combined instant partial");
        assert!(partial_times[0] < Duration::from_millis(60), "instant partial took {:?}", partial_times[0]);
        assert_eq!(partials[0].streams.len(), 1);
        assert_eq!(partials[0].waiting, vec!["SlowAddon".to_string()]);
        assert_eq!(res.streams.len(), 2, "tail_floor must let slow uncached addon finish");
        assert!(res.waiting.is_empty());
        assert!(res.failed.is_empty());
    }

    #[tokio::test]
    async fn soft_tail_cap_ignores_filtered_and_other_episode_and_detaches_slow_addon() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let jobs = vec![
            StreamJob {
                manifest_url: "https://cam.example.invalid/manifest.json".into(),
                addon_name: "CamAddon".into(),
                req_id: "tt0000010:1:5".into(),
            },
            StreamJob {
                manifest_url: "https://wrong-ep.example.invalid/manifest.json".into(),
                addon_name: "WrongEpAddon".into(),
                req_id: "tt0000010:1:5".into(),
            },
            StreamJob {
                manifest_url: "https://real.example.invalid/manifest.json".into(),
                addon_name: "RealAddon".into(),
                req_id: "tt0000010:1:5".into(),
            },
            StreamJob {
                manifest_url: "https://slow-tail.example.invalid/manifest.json".into(),
                addon_name: "SlowTailAddon".into(),
                req_id: "tt0000010:1:5".into(),
            },
        ];

        let settings = Settings { hide_cam: true, ..Default::default() };
        let filter = settings.stream_filter("series");
        let wanted = WantedEpisode::from_ids(["tt0000010:1:5"], &[]);
        let slow_completed = Arc::new(AtomicBool::new(false));
        let slow_completed_ref = Arc::clone(&slow_completed);

        let started = tokio::time::Instant::now();
        let res = run_streams_fanout(
            &jobs,
            vec!["tt0000010:1:5".into()],
            filter,
            wanted,
            FanoutOptions {
                max_concurrency: 4,
                tail_cap: Duration::from_millis(70),
                tail_floor: Duration::from_millis(70),
                partial_debounce: Duration::from_millis(200),
                bypass_cache: false,
            },
            no_cache,
            no_open_circuit,
            equal_priority,
            |job| {
                let name = job.addon_name.clone();
                let slow_completed = Arc::clone(&slow_completed_ref);
                async move {
                    match name.as_str() {
                        "CamAddon" => {
                            tokio::time::sleep(Duration::from_millis(10)).await;
                            Some(Arc::from([source("Starlight Drift S01E05 CAM")]))
                        }
                        "WrongEpAddon" => {
                            tokio::time::sleep(Duration::from_millis(15)).await;
                            Some(Arc::from([source("Starlight Drift S01E02 1080p")]))
                        }
                        "RealAddon" => {
                            // Arrives well after `tail_cap` (70ms) from CamAddon/WrongEpAddon:
                            // must NOT be cut off because neither armed `has_playable_match()`.
                            tokio::time::sleep(Duration::from_millis(150)).await;
                            Some(Arc::from([source("Starlight Drift S01E05 1080p")]))
                        }
                        _ => {
                            // Past `RealAddon` (150ms) + `tail_cap` (70ms) = 220ms, so cut off by soft tail cap,
                            // yet detached so it MUST still finish in background.
                            tokio::time::sleep(Duration::from_millis(320)).await;
                            slow_completed.store(true, Ordering::SeqCst);
                            Some(Arc::from([source("Starlight Drift S01E05 2160p")]))
                        }
                    }
                }
            },
            |_| {},
        )
        .await;

        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(200), "real addon + tail cap returned too early: {elapsed:?}");
        assert!(elapsed < Duration::from_millis(300), "soft tail cap did not cut off SlowTailAddon: {elapsed:?}");
        assert!(
            res.streams.iter().any(|s| s.addon == "RealAddon" && !s.other_episode),
            "expected playable match from RealAddon"
        );
        assert_eq!(res.failed, vec!["SlowTailAddon".to_string()]);
        assert!(res.waiting.is_empty());
        assert!(!slow_completed.load(Ordering::SeqCst), "SlowTailAddon should still be running in background");

        // Wait for the detached SlowTailAddon task to finish warming cache/health in background.
        tokio::time::sleep(Duration::from_millis(160)).await;
        assert!(slow_completed.load(Ordering::SeqCst), "detached SlowTailAddon task was aborted instead of completing");
    }

    #[tokio::test]
    async fn soft_tail_cap_enforces_floor_from_request_start() {
        let jobs = vec![
            StreamJob {
                manifest_url: "https://cached.example.invalid/manifest.json".into(),
                addon_name: "CachedFast".into(),
                req_id: "tt0000011".into(),
            },
            StreamJob {
                manifest_url: "https://hanging.example.invalid/manifest.json".into(),
                addon_name: "Hanging".into(),
                req_id: "tt0000011".into(),
            },
        ];
        let started = tokio::time::Instant::now();
        let res = run_streams_fanout(
            &jobs,
            vec!["tt0000011".into()],
            Settings::default().stream_filter("movie"),
            None,
            FanoutOptions {
                max_concurrency: 2,
                tail_cap: Duration::from_millis(40),
                tail_floor: Duration::from_millis(200),
                partial_debounce: Duration::from_millis(40),
                bypass_cache: false,
            },
            |job| (job.addon_name == "CachedFast").then(|| Arc::from([source("Solaris Drift 1080p")])),
            no_open_circuit,
            equal_priority,
            |_| async move {
                tokio::time::sleep(Duration::from_secs(5)).await;
                Some(Arc::from([source("Never 1080p")]))
            },
            |_| {},
        )
        .await;

        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(180), "tail_floor was not respected: {elapsed:?}");
        assert!(elapsed < Duration::from_secs(1), "tail cap failed to expire: {elapsed:?}");
        assert_eq!(res.streams.len(), 1);
        assert_eq!(res.failed, vec!["Hanging".to_string()]);
    }

    #[tokio::test]
    async fn health_prioritized_scheduling_and_open_circuit_skip() {
        let jobs = vec![
            StreamJob {
                manifest_url: "https://open.example.invalid/manifest.json".into(),
                addon_name: "OpenCircuit".into(),
                req_id: "tt0000020:1:1".into(),
            },
            StreamJob {
                manifest_url: "https://slow-primary.example.invalid/manifest.json".into(),
                addon_name: "SlowPrimary".into(),
                req_id: "tt0000020:1:1".into(),
            },
            StreamJob {
                manifest_url: "https://fast-alt.example.invalid/manifest.json".into(),
                addon_name: "FastAlt".into(),
                req_id: "kitsu:99:1".into(),
            },
            StreamJob {
                manifest_url: "https://fast-primary.example.invalid/manifest.json".into(),
                addon_name: "FastPrimary".into(),
                req_id: "tt0000020:1:1".into(),
            },
        ];

        let launch_order: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(Vec::new()));
        let launch_order_ref = Arc::clone(&launch_order);

        let res = run_streams_fanout(
            &jobs,
            vec!["tt0000020:1:1".into(), "kitsu:99:1".into()],
            Settings::default().stream_filter("series"),
            None,
            FanoutOptions {
                max_concurrency: 1,
                tail_cap: Duration::from_secs(2),
                tail_floor: Duration::from_secs(2),
                partial_debounce: Duration::from_millis(40),
                bypass_cache: false,
            },
            no_cache,
            |job| job.addon_name == "OpenCircuit",
            |job| match job.addon_name.as_str() {
                "SlowPrimary" => (true, 1200.0),
                "FastAlt" => (true, 40.0),
                "FastPrimary" => (true, 80.0),
                _ => (false, 5000.0),
            },
            |job| {
                let name = job.addon_name.clone();
                let order = Arc::clone(&launch_order_ref);
                async move {
                    order.locked().push(name.clone());
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    Some(Arc::from([source(&format!("Horizon {name} 1080p"))]))
                }
            },
            |_| {},
        )
        .await;

        assert_eq!(
            *launch_order.locked(),
            vec!["FastPrimary".to_string(), "SlowPrimary".to_string(), "FastAlt".to_string()],
            "primary healthy lowest-EWMA addon must launch first and open-circuit addon must be skipped"
        );
        assert_eq!(res.failed, vec!["OpenCircuit".to_string()]);
        assert!(res.waiting.is_empty());
        // Original user addon slot order must still govern ranking tie-breaks!
        let ranked_addons: Vec<&str> = res.streams.iter().map(|s| s.addon.as_str()).collect();
        assert_eq!(ranked_addons, vec!["SlowPrimary", "FastAlt", "FastPrimary"]);
    }

    #[tokio::test]
    async fn bypass_cache_skips_fast_lane_cache_and_open_circuit_skip() {
        let jobs = vec![StreamJob {
            manifest_url: "https://addon.example.invalid/manifest.json".into(),
            addon_name: "RefreshAddon".into(),
            req_id: "tt0000030".into(),
        }];

        let res = run_streams_fanout(
            &jobs,
            vec!["tt0000030".into()],
            Settings::default().stream_filter("movie"),
            None,
            FanoutOptions {
                max_concurrency: 2,
                tail_cap: Duration::from_secs(2),
                tail_floor: Duration::from_secs(2),
                partial_debounce: Duration::from_millis(40),
                bypass_cache: true,
            },
            |_| Some(Arc::from([source("Stale Cached 720p")])),
            |_| true,
            equal_priority,
            |_| async move { Some(Arc::from([source("Fresh Network 1080p")])) },
            |_| {},
        )
        .await;

        assert_eq!(res.streams.len(), 1);
        assert_eq!(res.streams[0].stream.title.as_deref(), Some("Fresh Network 1080p"));
        assert!(res.failed.is_empty());
    }

    #[tokio::test]
    async fn is_anime_local_resolution_never_blocks_on_network() {
        let dir = std::env::temp_dir().join(format!("polar-cmd-is-anime-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fixture = r#"[
            {"type":"TV","anilist_id":21,"mal_id":21,"kitsu_id":12,"imdb_id":"tt0388629","themoviedb_id":{"tv":37854}},
            {"type":"MOVIE","anilist_id":199,"mal_id":199,"kitsu_id":176,"imdb_id":"tt0245429","themoviedb_id":{"movie":129}}
        ]"#;
        std::fs::write(dir.join("anime-list-mini.json"), fixture).unwrap();

        let lists = polar_anime::AnimeLists::new(dir.clone());
        assert!(check_is_anime_local(&lists, "tt0388629").await);
        assert!(check_is_anime_local(&lists, "tt0388629:1:5").await);
        assert!(check_is_anime_local(&lists, "tt0245429").await);
        assert!(!check_is_anime_local(&lists, "tt0111161").await);
        assert!(!check_is_anime_local(&lists, "tt0111161:1:1").await);

        assert!(check_is_anime_local(&lists, "tmdb:37854").await);
        assert!(check_is_anime_local(&lists, "tmdb:series:37854").await);
        assert!(check_is_anime_local(&lists, "tmdb:tv:37854").await);
        assert!(!check_is_anime_local(&lists, "tmdb:movie:37854").await);
        assert!(check_is_anime_local(&lists, "tmdb:movie:129").await);
        assert!(check_is_anime_local(&lists, "tmdb:129").await);
        assert!(!check_is_anime_local(&lists, "tmdb:999999").await);

        assert!(check_is_anime_local(&lists, "kitsu:12").await);
        assert!(check_is_anime_local(&lists, "kitsu:12:5").await);
        assert!(check_is_anime_local(&lists, "anilist:21").await);
        assert!(check_is_anime_local(&lists, "mal:21").await);
        assert!(!check_is_anime_local(&lists, "kitsu:abc").await);
        assert!(!check_is_anime_local(&lists, "").await);
        assert!(!check_is_anime_local(&lists, "tt").await);

        // Local RAM enrichment of Kitsu alt_ids from the already-loaded index.
        assert_eq!(local_anime_alt_ids(&lists, "series", "tt0388629:1:5"), vec!["kitsu:12:5".to_string()]);
        assert_eq!(local_anime_alt_ids(&lists, "movie", "tt0245429"), vec!["kitsu:176".to_string()]);
        assert!(local_anime_alt_ids(&lists, "series", "tt0111161:1:1").is_empty());

        // Cold empty directory (no disk cache): must return false immediately without blocking on network.
        let cold_dir = std::env::temp_dir().join(format!("polar-cmd-is-anime-cold-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cold_dir);
        let cold_lists = polar_anime::AnimeLists::new(cold_dir);
        let t0 = tokio::time::Instant::now();
        assert!(!check_is_anime_local(&cold_lists, "tt0388629").await);
        assert!(t0.elapsed() < Duration::from_millis(100), "cold is_anime blocked on network: {:?}", t0.elapsed());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_skips_empty_url_and_falls_back_to_torrent() {
        let s = Stream {
            url: Some("   ".into()),
            info_hash: Some("0123456789abcdef0123456789abcdef01234567".into()),
            ..Default::default()
        };
        assert!(matches!(resolve(s), Playable::Torrent {}));
    }

    #[test]
    fn resolve_rejects_unowned_local_and_unc_paths_without_probing_filesystem() {
        let existing = std::env::temp_dir().to_string_lossy().into_owned();
        for unowned in [
            existing.as_str(),
            "//host/share/video.mkv",
            r"\\host\share\video.mkv",
            "  //host/share/video.mkv  ",
            "/etc/hosts",
            r"\Windows\win.ini",
            r"C:\Windows\win.ini",
            "C:/Windows/win.ini",
            "C:relative.mkv",
            "file:///etc/hosts",
            "FILE:///C:/Windows/win.ini",
        ] {
            let s = Stream { url: Some(unowned.into()), ..Default::default() };
            assert!(
                matches!(resolve(s), Playable::Unsupported { ref reason } if reason.contains("not available") || reason.contains("isn't available")),
                "expected unowned local path to be rejected: {unowned}"
            );
        }
        // Standard web stream URLs pass through unchanged.
        let web = Stream { url: Some("https://cdn.example.com/movie.mkv".into()), ..Default::default() };
        assert!(matches!(resolve(web), Playable::Url { ref url } if url == "https://cdn.example.com/movie.mkv"));
        // Owned existing path succeeds; owned missing path reports missing download.
        let s_owned = Stream { url: Some(existing.clone()), ..Default::default() };
        assert!(matches!(resolve_with(s_owned, |p| p == existing), Playable::Url { ref url } if url == &existing));
        let missing =
            std::env::temp_dir().join("polar-definitely-missing-file-12345.mkv").to_string_lossy().into_owned();
        let s_missing = Stream { url: Some(missing.clone()), ..Default::default() };
        assert!(matches!(
            resolve_with(s_missing, |p| p == missing),
            Playable::Unsupported { ref reason } if reason.contains("no longer on this device")
        ));
    }

    #[test]
    fn addon_preview_and_install_url_validation() {
        assert!(validate_addon_preview_url("https://addon.example.com/manifest.json").is_ok());
        assert!(validate_addon_preview_url("https://addon.example.com/v1/manifest.json?cfg=1").is_ok());
        for bad_preview in [
            "http://addon.example.com/manifest.json",
            "https://addon.example.com/?x=/manifest.json?",
            "https://addon.example.com/manifest.json#frag",
            "https://user:pass@addon.example.com/manifest.json",
            "https://127.0.0.1/manifest.json",
            "https://localhost/manifest.json",
            "https://192.168.1.10/manifest.json",
            "https://169.254.169.254/manifest.json",
            "https://[fd00:ec2::254]/manifest.json",
            "https://nas.local/manifest.json",
            "https://metadata.goog/manifest.json",
        ] {
            assert!(validate_addon_preview_url(bad_preview).is_err(), "preview must reject {bad_preview}");
        }

        // Manual addon_install preserves direct local/LAN installs while rejecting metadata/creds/non-http.
        assert!(validate_addon_install_url("https://addon.example.com/manifest.json").is_ok());
        assert!(validate_addon_install_url("http://127.0.0.1:7000/manifest.json").is_ok());
        assert!(validate_addon_install_url("http://192.168.1.20:7000").is_ok());
        assert!(validate_addon_install_url("http://nas.local:7000/manifest.json").is_ok());
        for bad_install in [
            "file:///etc/passwd",
            "http://user:pass@127.0.0.1:7000/manifest.json",
            "http://169.254.169.254/latest/meta-data/",
            "http://[fd00:ec2::254]/manifest.json",
            "http://100.100.100.200/manifest.json",
            "http://0.1.2.3/manifest.json",
            "http://metadata.goog/manifest.json",
            "http://metadata.google.internal/manifest.json",
            "http://[fe80::1]/manifest.json",
        ] {
            assert!(validate_addon_install_url(bad_install).is_err(), "install must reject {bad_install}");
        }
    }

    #[test]
    fn subtitle_url_and_payload_validation() {
        assert!(validate_subtitle_url("https://subs.example.com/track.srt").is_ok());
        assert!(validate_subtitle_url("http://subs.example.com/track.vtt").is_ok());
        for bad in [
            "file:///etc/passwd",
            "http://127.0.0.1:8080/a.srt",
            "http://169.254.169.254/latest/meta-data/",
            "http://[fd00:ec2::254]/a.srt",
            "http://192.168.1.5/a.srt",
            "http://nas.local/a.srt",
            "https://user:pass@subs.example.com/a.srt",
            "https://metadata.goog/a.srt",
        ] {
            assert!(validate_subtitle_url(bad).is_err(), "subtitle url must reject {bad}");
        }

        let srt = b"1\r\n00:00:01,000 --> 00:00:02,500\r\nHello world\r\n";
        let vtt = validate_and_convert_subtitle(srt).expect("valid srt");
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(validate_and_convert_subtitle(b"WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n").is_ok());
        assert!(validate_and_convert_subtitle(b"\xef\xbb\xbfWEBVTT\r\n\r\n").is_ok());
        // UTF-16LE SRT
        let u16_srt: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("1\r\n00:00:01,000 --> 00:00:02,000\r\nHi\r\n".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        assert!(validate_and_convert_subtitle(&u16_srt).is_ok());

        for non_sub in [
            &b"<!DOCTYPE html><html><!-- comment --><body>err</body></html>"[..],
            b"<html><body>502 Bad Gateway</body></html>",
            b"{\"error\":\"not found\",\"note\":\"a --> b\"}",
            b"[1, 2, 3]",
            b"ami-id\nhostname\niam/security-credentials/\n",
            b"WEBVTT_NOT_REALLY\nsecret",
            b"\x89PNG\r\n\x1a\n00:00:01,000 --> 00:00:02,000",
            b"   ",
        ] {
            assert!(validate_and_convert_subtitle(non_sub).is_err(), "must reject non-subtitle payload");
        }
    }

    #[tokio::test]
    async fn fetch_subtitle_vtt_rejects_html_json_and_non_subtitle_http_responses() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let client = reqwest::Client::new();
        for (content_type, body, should_succeed) in [
            ("text/plain; charset=utf-8", "1\r\n00:00:01,000 --> 00:00:02,000\r\nHello\r\n", true),
            ("text/vtt", "WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n", true),
            ("text/html; charset=utf-8", "WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n", false),
            ("application/json", "{\"secret\":\"token\"}", false),
            ("text/plain", "ami-id\nhostname\n", false),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let ct = content_type.to_owned();
            let payload = body.to_owned();
            let srv = tokio::spawn(async move {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let _ = sock.read(&mut buf).await;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                        payload.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            });
            let url = reqwest::Url::parse(&format!("http://{addr}/sub.srt")).unwrap();
            let res = fetch_subtitle_vtt_with(&client, url).await;
            assert_eq!(res.is_ok(), should_succeed, "ct={content_type} body={body:?} got {res:?}");
            srv.abort();
        }
    }

    #[test]
    fn picture_log_host_redacts_private_ips_and_local_domains() {
        assert_eq!(picture_log_host("https://192.168.1.50/logo.png"), "a device on your network");
        assert_eq!(picture_log_host("https://nas.local/logo.png"), "a device on your network");
        assert_eq!(picture_log_host("https://router.lan/logo.png"), "a device on your network");
        assert_eq!(picture_log_host("https://svc.internal/logo.png"), "a device on your network");
        assert_eq!(picture_log_host("https://media.home.arpa/logo.png"), "a device on your network");
        assert_eq!(picture_log_host("https://127.0.0.1:8096/logo.png"), "this computer");
        assert_eq!(picture_log_host("https://[::ffff:192.168.1.50]/logo.png"), "a device on your network");
        assert_eq!(picture_log_host("https://cdn.example.com/logo.png"), "cdn.example.com");
        assert_eq!(picture_log_host("not a url"), "unknown host");
    }

    #[test]
    fn status_lists_handles_overflow_above_stack_cap() {
        let jobs: Vec<StreamJob> = (0..20)
            .map(|i| StreamJob {
                manifest_url: format!("https://a{i}.example.invalid/manifest.json"),
                addon_name: format!("A{i}"),
                req_id: "tt0000040".into(),
            })
            .collect();
        let statuses: Vec<SlotState> = (0..20)
            .map(|i| match i % 3 {
                0 => SlotState::Answered,
                1 => SlotState::Pending,
                _ => SlotState::Failed,
            })
            .collect();
        let (failed, waiting) = status_lists(&jobs, &statuses);
        let expected_failed: Vec<String> = (0..20).filter(|i| i % 3 == 2).map(|i| format!("A{i}")).collect();
        let expected_waiting: Vec<String> = (0..20).filter(|i| i % 3 == 1).map(|i| format!("A{i}")).collect();
        assert_eq!(failed, expected_failed);
        assert_eq!(waiting, expected_waiting);
    }

    #[test]
    fn fallback_absolute_skips_specials_and_computes_cumulative_index() {
        let mk = |id: &str, season: u32, episode: u32| polar_addon::Video {
            id: id.into(),
            season,
            episode,
            title: String::new(),
            released: None,
            thumbnail: None,
            overview: None,
            rating: None,
        };
        let mut videos = vec![mk("tt9000001:0:1", 0, 1), mk("tt9000001:0:2", 0, 2)];
        // Season 1: 25 eps, Season 2: 12 eps, Season 3: 22 eps -> S3E17 = 25 + 12 + 17 = 54
        for ep in (1..=25).rev() {
            videos.push(mk(&format!("tt9000001:1:{ep}"), 1, ep));
        }
        for ep in 1..=12 {
            videos.push(mk(&format!("tt9000001:2:{ep}"), 2, ep));
        }
        for ep in 1..=22 {
            videos.push(mk(&format!("tt9000001:3:{ep}"), 3, ep));
        }
        assert_eq!(fallback_absolute_from_videos(&videos, "tt9000001:1:1"), Some(1));
        assert_eq!(fallback_absolute_from_videos(&videos, "tt9000001:2:1"), Some(26));
        assert_eq!(fallback_absolute_from_videos(&videos, "tt9000001:3:17"), Some(54));
        assert_eq!(fallback_absolute_from_videos(&videos, "tt9000001:0:1"), None);

        assert_eq!(series_base_id("tt9000001:3:17"), Some("tt9000001"));
        assert_eq!(series_base_id("kitsu:12345:6"), Some("kitsu:12345"));
        assert_eq!(series_base_id("tt9000001"), None);
    }
}
