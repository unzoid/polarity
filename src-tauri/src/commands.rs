//! The IPC surface the UI talks to. Every command is async and never blocks
//! the UI thread; shared orchestration lives in [`polar_app`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::Duration;

use futures::future::FutureExt;
use futures::stream::{FuturesUnordered, StreamExt};
use polar_addon::{Asked, Manifest, Meta, MetaPreview, RankedStream, Stream, StreamAccumulator, WantedEpisode};
use polar_app::anime as app_anime;
use polar_app::core::{fetch_subtitles, filter_ratings, SearchResults, SubtitleOption};
use polar_index::Indexer;
use polar_library::AnimeLink;
use serde::Serialize;
use tauri::State;

use crate::downloads::Downloads;
use crate::locks::Locked;
use crate::store::{now, InstalledAddon, LibraryItem, Progress, Settings};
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

const ADDON_TIMEOUT: Duration = Duration::from_secs(8);
/// Once at least one addon has delivered streams, wait at most this long for slower/hanging
/// addons before finishing (matches `polar_app::core::STREAM_TAIL_CAP`).
const STREAM_TAIL_CAP: Duration = Duration::from_secs(2);
/// Coalesces rapid bursts of addon responses after the first non-empty partial emit so the UI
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
        // `Indexer::meta` resolves synchronously on the first poll when warm in cache,
        // without blocking on any network request when cold.
        if let Some(Ok(meta)) = state.indexer().meta(ty, base_id).now_or_never() {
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
    // Partial results beat a dead search: only fail when both movie & series live searches fail.
    let (movies, series) = match (movies, series) {
        (Ok(m), Ok(s)) => (m, s),
        (Ok(m), Err(e)) => {
            tracing::warn!("series search failed, returning movies only: {e}");
            (m, Vec::new())
        }
        (Err(e), Ok(s)) => {
            tracing::warn!("movie search failed, returning series only: {e}");
            (Vec::new(), s)
        }
        (Err(e), Err(_)) => return Err(e.into()),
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

#[tauri::command]
pub async fn meta(state: State<'_, AppState>, ty: String, id: String) -> Result<Meta> {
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

/// Query every installed stream addon concurrently (with bounded concurrency and a tail cap after
/// the first non-empty result), then rank and dedupe. Partial snapshots go to `partial` immediately
/// on the first non-empty arrival and debounced for subsequent bursts; what's returned is the whole answer.
#[tauri::command]
pub async fn streams(
    state: State<'_, AppState>,
    ty: String,
    video_id: String,
    alt_ids: Option<Vec<String>>,
    absolute: Option<Vec<u32>>,
    season_names: Option<Vec<String>>,
    partial: tauri::ipc::Channel<StreamsResult>,
) -> Result<StreamsResult> {
    let mut abs = absolute.unwrap_or_default();
    if abs.is_empty() {
        if let Some(fallback) = cached_fallback_absolute(&state, &ty, &video_id) {
            abs.push(fallback);
        }
    }
    let mut ids = vec![video_id];
    ids.extend(alt_ids.unwrap_or_default());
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
            .filter(|a| !a.disabled)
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

    let client = &state.addons;
    let kind = ty.as_str();
    let result = run_streams_fanout(
        &jobs,
        ids,
        filter,
        wanted,
        STREAM_MAX_CONCURRENCY,
        STREAM_TAIL_CAP,
        PARTIAL_DEBOUNCE,
        |job| async move {
            // Pass `ADDON_TIMEOUT` directly into `streams_with_budget` so `AddonClient`'s own
            // hedged timeout triggers first and records timeout failures into its circuit breaker.
            client.streams_with_budget(&job.manifest_url, kind, &job.req_id, ADDON_TIMEOUT).await.ok()
        },
        |snap| {
            // The page may have moved on: nothing to do about a list nobody listens to.
            let _ = partial.send(snap);
        },
    )
    .await;
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
async fn run_streams_fanout<'a, F, Fut>(
    jobs: &'a [StreamJob],
    ids: Vec<String>,
    filter: polar_addon::StreamFilter,
    wanted: Option<WantedEpisode>,
    max_concurrency: usize,
    tail_cap: Duration,
    partial_debounce: Duration,
    fetch_job: F,
    mut on_partial: impl FnMut(StreamsResult),
) -> StreamsResult
where
    F: Fn(&'a StreamJob) -> Fut,
    Fut: std::future::Future<Output = Option<Vec<Stream>>>,
{
    let asked = unique_addon_names(jobs);
    if jobs.is_empty() {
        return StreamsResult {
            streams: Vec::new(),
            failed: Vec::new(),
            hidden: 0,
            asked,
            ids,
            waiting: Vec::new(),
        };
    }
    let sem = Arc::new(tokio::sync::Semaphore::new(max_concurrency.max(1)));
    let mut pending: FuturesUnordered<_> = jobs
        .iter()
        .enumerate()
        .map(|(at, job)| {
            let sem = Arc::clone(&sem);
            let fut = fetch_job(job);
            async move {
                let _permit = sem.acquire_owned().await.ok();
                (at, fut.await)
            }
        })
        .collect();

    // Each job's answer in the add-ons' order, whatever order they come in: ties in the ranking keep that order.
    // `StreamAccumulator` parses each slot once and produces `Arc`-shared partial snapshots with zero deep clones.
    let mut statuses: Vec<SlotState> = vec![SlotState::Pending; jobs.len()];
    let mut acc = StreamAccumulator::new(jobs.len(), filter, wanted);
    let mut ranked_cache: (Vec<Arc<RankedStream>>, usize) = (Vec::new(), 0);
    let mut tail_deadline: Option<tokio::time::Instant> = None;
    let mut flush_at: Option<tokio::time::Instant> = None;
    let mut first_non_empty_sent = false;
    let mut dirty_streams = false;
    let mut dirty_partial = false;

    loop {
        if pending.is_empty() {
            break;
        }
        enum Event {
            Done(Option<(usize, Option<Vec<Stream>>)>),
            Flush,
            TailExpired,
        }
        let event = tokio::select! {
            biased;
            item = pending.next() => Event::Done(item),
            () = async {
                match flush_at {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending::<()>().await,
                }
            } => Event::Flush,
            () = async {
                match tail_deadline {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending::<()>().await,
                }
            } => Event::TailExpired,
        };
        match event {
            Event::Done(None) => break,
            Event::Done(Some((at, answer))) => {
                let job = &jobs[at];
                let got_streams = match answer {
                    Some(streams) => {
                        statuses[at] = SlotState::Answered;
                        let non_empty = !streams.is_empty();
                        if non_empty {
                            acc.set_slot_asked(
                                at,
                                streams.into_iter().map(|stream| Asked {
                                    addon: job.addon_name.clone(),
                                    request: Some(job.req_id.clone()),
                                    stream,
                                }),
                            );
                        }
                        non_empty
                    }
                    None => {
                        statuses[at] = SlotState::Failed;
                        false
                    }
                };
                if got_streams {
                    dirty_streams = true;
                    if tail_deadline.is_none() {
                        tail_deadline = Some(tokio::time::Instant::now() + tail_cap);
                    }
                }
                dirty_partial = true;
                if !pending.is_empty() {
                    if got_streams && !first_non_empty_sent {
                        first_non_empty_sent = true;
                        ranked_cache = acc.snapshot_arcs();
                        dirty_streams = false;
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
                        flush_at = Some(tokio::time::Instant::now() + partial_debounce);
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
    use std::collections::HashSet;
    let mut seen = HashSet::with_capacity(jobs.len());
    jobs.iter().filter(|j| seen.insert(j.manifest_url.as_str())).map(|j| j.addon_name.clone()).collect()
}

/// Who failed and who is still out, in one pass over `jobs` and `statuses`.
fn status_lists(jobs: &[StreamJob], statuses: &[SlotState]) -> (Vec<String>, Vec<String>) {
    use std::collections::HashSet;
    // Add-ons go by their manifest URL here: two may share a name (L22).
    let mut answered = HashSet::new();
    let mut out = HashSet::new();
    for (j, &st) in jobs.iter().zip(statuses) {
        match st {
            SlotState::Answered => {
                answered.insert(j.manifest_url.as_str());
            }
            SlotState::Pending => {
                out.insert(j.manifest_url.as_str());
            }
            SlotState::Failed => {}
        }
    }
    let mut seen_failed = HashSet::new();
    let mut seen_waiting = HashSet::new();
    let mut failed = Vec::new();
    let mut waiting = Vec::new();
    for (j, &st) in jobs.iter().zip(statuses) {
        let url = j.manifest_url.as_str();
        if st == SlotState::Failed && !answered.contains(url) && !out.contains(url) && seen_failed.insert(url) {
            failed.push(j.addon_name.clone());
        }
        if st == SlotState::Pending && !answered.contains(url) && seen_waiting.insert(url) {
            waiting.push(j.addon_name.clone());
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

/// Turn a stream into something playable: a link, a torrent, or a YouTube video opened outside.
#[tauri::command]
pub async fn resolve_stream(stream: Stream) -> Result<Playable> {
    if stream.url.as_deref().is_some_and(crate::downloads::is_local) {
        return tokio::task::spawn_blocking(move || resolve(stream)).await.map_err(|e| CmdError::Other(e.to_string()));
    }
    Ok(resolve(stream))
}

pub fn resolve(stream: Stream) -> Playable {
    if let Some(url) = stream.url {
        if crate::downloads::is_local(&url) && !std::path::Path::new(&url).exists() {
            return Playable::Unsupported { reason: "This download is no longer on this device.".into() };
        }
        return Playable::Url { url };
    }
    if stream.info_hash.is_some() {
        return Playable::Torrent {};
    }
    if let Some(yt) = stream.yt_id {
        if !is_youtube_id(&yt) {
            return Playable::Unsupported { reason: "This stream's YouTube id isn't valid.".into() };
        }
        return Playable::External { url: format!("https://www.youtube.com/watch?v={yt}") };
    }
    if let Some(url) = stream.external_url {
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

#[tauri::command]
pub async fn addon_preview(state: State<'_, AppState>, url: String) -> Result<Manifest> {
    if !url.starts_with("https://") || !(url.ends_with("/manifest.json") || url.contains("/manifest.json?")) {
        return Err(CmdError::Unsupported("Not an add-on's address".into()));
    }
    Ok(state.addons.manifest(&url).await?)
}

#[tauri::command]
pub async fn addon_install(state: State<'_, AppState>, url: String) -> Result<InstalledAddon> {
    let url = url.trim().replace("stremio://", "https://");
    let manifest_url =
        if url.ends_with("/manifest.json") { url } else { format!("{}/manifest.json", url.trim_end_matches('/')) };
    let mut manifest = state.addons.manifest(&manifest_url).await?;
    manifest.behavior_hints.get_or_insert_with(Default::default);
    let mut addon = InstalledAddon { manifest_url, manifest, disabled: false };
    state.persist_now(|d| match d.addons.iter_mut().find(|a| a.manifest.id == addon.manifest.id) {
        Some(slot) => {
            addon.disabled = slot.disabled;
            *slot = addon.clone();
        }
        None => d.addons.push(addon.clone()),
    })?;
    Ok(addon)
}

#[tauri::command(async)]
pub fn addon_set_enabled(state: State<'_, AppState>, id: String, enabled: bool) -> Result<()> {
    state.persist_now_if(|d| {
        if let Some(a) = d.addons.iter_mut().find(|a| a.manifest.id == id) {
            let next = !enabled;
            if a.disabled != next {
                a.disabled = next;
                return true;
            }
        }
        false
    })?;
    Ok(())
}

#[tauri::command(async)]
pub fn addon_reorder(state: State<'_, AppState>, ids: Vec<String>) -> Result<()> {
    state.persist_now(|d| {
        d.addons.sort_by_key(|a| ids.iter().position(|id| *id == a.manifest.id).unwrap_or(usize::MAX));
    })
}

#[tauri::command(async)]
pub fn addon_remove(state: State<'_, AppState>, id: String) -> Result<()> {
    state.persist_now_if(|d| {
        let before = d.addons.len();
        d.addons.retain(|a| a.manifest.id != id);
        d.addons.len() != before
    })?;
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
) -> Result<Imported> {
    let mut added = (0, 0);
    state.persist_now(|d| added = d.space_mut().import_exported(library, progress, now()))?;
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

#[tauri::command(async)]
pub fn settings_set(state: State<'_, AppState>, mut settings: Settings) -> Result<SettingsView> {
    settings.bound_custom_themes();
    state.core().update_settings(settings.clone())?;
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
    Ok(fetch_subtitles(&state.addons, &active(&state), &state.subtitle_urls, &ty, &video_id, &file, false).await)
}

#[tauri::command]
pub async fn subtitle_vtt(state: State<'_, AppState>, url: String) -> Result<String> {
    if !state.subtitle_urls.was_offered(&url) {
        return Err(CmdError::Unsupported("not a subtitle an addon offered".into()));
    }
    Ok(polar_addon::subs::to_vtt(&state.addons.fetch_bytes(&url).await?))
}

#[tauri::command]
pub async fn picture_bytes(state: State<'_, AppState>, url: String) -> Result<tauri::ipc::Response> {
    match state.pictures().fetch(&url).await {
        Ok(bytes) => Ok(tauri::ipc::Response::new(bytes)),
        Err(reason) => {
            let host = reqwest::Url::parse(&url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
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
            4,
            Duration::from_millis(120),
            Duration::from_millis(40),
            |job| {
                let name = job.addon_name.clone();
                async move {
                    if name == "FastAddon" {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                        Some(vec![source("Silver Harbor S01E01 1080p")])
                    } else {
                        tokio::time::sleep(Duration::from_secs(10)).await;
                        Some(vec![source("Never Reached 1080p")])
                    }
                }
            },
            |snap| partials.push(snap),
        )
        .await;

        assert!(started.elapsed() < Duration::from_secs(1), "tail cap did not cut off hanging addon");
        assert_eq!(partials.len(), 1, "first non-empty arrival should emit immediately");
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
            3,
            Duration::from_secs(2),
            Duration::from_millis(80),
            |job| {
                let title = format!("Titan Vanguard {} 1080p", job.addon_name);
                let in_flight = Arc::clone(&in_flight);
                let max_seen = Arc::clone(&max_seen);
                async move {
                    let cur = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    max_seen.fetch_max(cur, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(8)).await;
                    in_flight.fetch_sub(1, Ordering::SeqCst);
                    Some(vec![source(&title)])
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
