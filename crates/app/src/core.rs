//! Unified Tauri-free [`AppCore`] shared by Polarity's native Apple apps and desktop/mobile shells.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use futures::stream::{FuturesUnordered, StreamExt};
use futures::FutureExt;
use polar_addon::offered::Offered;
use polar_addon::probe::{self, Readiness};
use polar_addon::{
    rank_prepared, AddonClient, Asked, Manifest, Meta, MetaPreview, RankedStream, StreamAccumulator, StreamFilter,
    Subtitle, Video, VideoFile, WantedEpisode,
};
use polar_anime::{AniSkip, AnimeCatalog, AnimeLists, Fillers};
use polar_index::{IndexError, Indexer, PersonHit, SmartSearch};
use polar_library::keychain::Chunked;
use polar_library::moved;
use polar_library::saver::{write_atomic, Saver};
use polar_library::vault::{Place, Secrets, Vault};
use polar_library::{LibraryItem, Progress};
use serde::Serialize;

use crate::account::AccountState;
use crate::catalog::{self, Seed, SeedSource, ShelfDescriptor};
use crate::downloads::{DownloadItem, DownloadsManager, DownloadsStorageInfo, StartDownloadRequest};
use crate::introdb::{IntroDb, Segments};
use crate::locks::{Locked, ReadWrite};
use crate::party::PartyService;
use crate::platform::{AppEvent, ArcSecretStore, EventSink, PlatformPaths};
use crate::playback::{self, MatchContext, PlayTarget, ScoredSource};
use crate::playlists::{Playlist, PlaylistItem, PlaylistsStore};
use crate::ratings::{Ratings, RatingsClient};
use crate::seekr::{PreviewTrack, Seekr};
use crate::store::{now, Data, InstalledAddon, Settings, Store, BUNDLED_ADDONS};
use crate::trackers::TrackerManager;
use crate::trailers::{self, Trailer};

const SAVE_DELAY: Duration = Duration::from_secs(1);
const ADDON_TIMEOUT: Duration = Duration::from_secs(10);
/// After the first playable matching stream arrives, wait at least this long for slower tail addons.
const STREAM_TAIL_CAP: Duration = Duration::from_millis(3_500);
/// Minimum total elapsed time from request start before the soft stream tail cap can fire.
const STREAM_TAIL_FLOOR: Duration = Duration::from_millis(5_000);
/// Debounce interval for progressive partial snapshots after the first playable batch.
const PARTIAL_DEBOUNCE: Duration = Duration::from_millis(60);
/// After the first subtitle addon responds with results, wait at most this long for slower tails.
const SUBTITLE_TAIL_CAP: Duration = Duration::from_millis(1_500);
/// Windows Credential Manager refuses entries over 2,560 bytes; other platforms allow large entries.
#[cfg(windows)]
pub const MAX_SECRET_ENTRY: usize = 2048;
#[cfg(not(windows))]
pub const MAX_SECRET_ENTRY: usize = 1 << 20;

fn encode_place(place: Place) -> u8 {
    match place {
        Place::File => 0,
        Place::Keychain => 1,
        Place::Unreadable => 2,
    }
}

fn decode_place(raw: u8) -> Place {
    match raw {
        1 => Place::Keychain,
        2 => Place::Unreadable,
        _ => Place::File,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    Network(String),
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Storage(String),
    #[error("{0}")]
    Source(String),
    #[error("{0}")]
    Invalid(String),
}

impl From<IndexError> for AppError {
    fn from(e: IndexError) -> Self {
        match e {
            IndexError::NotFound => Self::NotFound,
            IndexError::UnsupportedId(id) => Self::Unsupported(format!("unsupported id {id}")),
            IndexError::Upstream(msg) => Self::Network(msg),
        }
    }
}

impl From<polar_addon::AddonError> for AppError {
    fn from(e: polar_addon::AddonError) -> Self {
        Self::Network(e.to_string())
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SearchResults {
    pub movies: Vec<MetaPreview>,
    pub series: Vec<MetaPreview>,
    pub people: Vec<PersonHit>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamsResult {
    pub streams: Vec<RankedStream>,
    pub failed: Vec<String>,
    pub hidden: u32,
    pub asked: Vec<String>,
    pub ids: Vec<String>,
    pub waiting: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleOption {
    pub id: String,
    pub url: String,
    pub lang: String,
    pub addon: String,
}

/// Filters `Ratings` in-place according to the user's enabled provider flags.
pub fn filter_ratings(r: &mut Ratings, p: &crate::store::RatingsProviders) {
    if !p.imdb {
        r.imdb = None;
        r.imdb_votes = None;
        r.links.remove("imdb");
    }
    macro_rules! drop_if_off {
        ($flag:expr, $field:ident, $key:literal) => {
            if !$flag {
                r.$field = None;
                r.links.remove($key);
            }
        };
    }
    drop_if_off!(p.tmdb, tmdb, "tmdb");
    drop_if_off!(p.rotten_tomatoes, rotten_tomatoes, "rottenTomatoes");
    drop_if_off!(p.audience, audience, "audience");
    drop_if_off!(p.metacritic, metacritic, "metacritic");
    drop_if_off!(p.trakt, trakt, "trakt");
    drop_if_off!(p.letterboxd, letterboxd, "letterboxd");
    drop_if_off!(p.mal, mal, "mal");
}

pub fn merge_smart_and_live(smart: Vec<MetaPreview>, live: Vec<MetaPreview>, smart_first: bool) -> Vec<MetaPreview> {
    if smart.is_empty() {
        return live;
    }
    let live_by_id: HashMap<String, MetaPreview> = live.iter().cloned().map(|m| (m.id.clone(), m)).collect();
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(live.len() + smart.len());
    if smart_first {
        for s in smart {
            if seen.insert(s.id.clone()) {
                out.push(live_by_id.get(&s.id).cloned().unwrap_or(s));
            }
        }
        out.extend(live.into_iter().filter(|l| seen.insert(l.id.clone())));
    } else {
        let live_len = live.len();
        out.extend(live.into_iter().filter(|l| seen.insert(l.id.clone())));
        if live_len < 6 {
            out.extend(smart.into_iter().filter(|s| seen.insert(s.id.clone())));
        }
    }
    out
}

pub async fn search_combined(ix: &Indexer, smart: &SmartSearch, query: &str) -> Result<SearchResults, IndexError> {
    let (movies, series, people, smart_hits) = tokio::join!(
        ix.search("movie", query),
        ix.search("series", query),
        ix.search_people(query),
        smart.search(query, 36)
    );
    let (mut smart_movies, mut smart_series) = (Vec::new(), Vec::new());
    for hit in smart_hits {
        match hit.media_type.as_str() {
            "movie" => smart_movies.push(hit.to_meta_preview()),
            "series" => smart_series.push(hit.to_meta_preview()),
            _ => {}
        }
    }
    let (live_movies, live_series) = match (movies, series) {
        (Ok(m), Ok(s)) => (m, s),
        (Ok(m), Err(e)) => {
            tracing::warn!("series search failed, returning movies only: {e}");
            (m, Vec::new())
        }
        (Err(e), Ok(s)) => {
            tracing::warn!("movie search failed, returning series only: {e}");
            (Vec::new(), s)
        }
        (Err(e), Err(_)) => {
            if smart_movies.is_empty() && smart_series.is_empty() {
                return Err(e);
            }
            tracing::warn!("upstream search failed, serving local smart search hits: {e}");
            (Vec::new(), Vec::new())
        }
    };
    let smart_first = polar_index::should_lead_with_smart(query, &live_movies, &live_series);
    Ok(SearchResults {
        movies: merge_smart_and_live(smart_movies, live_movies, smart_first),
        series: merge_smart_and_live(smart_series, live_series, smart_first),
        people: people.unwrap_or_else(|e| {
            tracing::warn!("people search failed: {e}");
            Vec::new()
        }),
    })
}

pub type PreparedAnswer = Option<Vec<RankedStream>>;

pub fn summarize_streams(
    jobs: &[(InstalledAddon, String)],
    slots: &[Option<PreparedAnswer>],
    filter: &StreamFilter,
    ids: &[String],
) -> StreamsResult {
    let (mut all, mut answered, mut out) = (Vec::new(), HashSet::new(), HashSet::new());
    for ((a, _), slot) in jobs.iter().zip(slots) {
        match slot {
            Some(Some(streams)) => {
                answered.insert(&a.manifest_url);
                all.extend(streams.iter().cloned());
            }
            None => {
                out.insert(&a.manifest_url);
            }
            Some(None) => {}
        }
    }
    let named = |keep: &dyn Fn(&String, &Option<PreparedAnswer>) -> bool| {
        let mut seen = HashSet::new();
        jobs.iter()
            .zip(slots)
            .filter(|((a, _), slot)| keep(&a.manifest_url, slot) && seen.insert(&a.manifest_url))
            .map(|((a, _), _)| a.manifest.name.clone())
            .collect::<Vec<_>>()
    };
    let failed = named(&|url, slot| matches!(slot, Some(None)) && !answered.contains(url) && !out.contains(url));
    let waiting = named(&|url, slot| slot.is_none() && !answered.contains(url));
    let asked = named(&|_, _| true);
    let (streams, hidden) = rank_prepared(all, filter);
    StreamsResult { streams, failed, hidden: hidden as u32, asked, ids: ids.to_vec(), waiting }
}

const STREAM_FANOUT_CONCURRENCY: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotState {
    Pending,
    Answered,
    Failed,
}

fn slot_addon_lists(
    jobs: &[(InstalledAddon, String)],
    states: &[SlotState],
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut answered = HashSet::new();
    let mut pending = HashSet::new();
    for ((a, _), st) in jobs.iter().zip(states) {
        match st {
            SlotState::Answered => {
                answered.insert(&a.manifest_url);
            }
            SlotState::Pending => {
                pending.insert(&a.manifest_url);
            }
            SlotState::Failed => {}
        }
    }
    let collect_names = |keep: &dyn Fn(&String, SlotState) -> bool| {
        let mut seen = HashSet::new();
        jobs.iter()
            .zip(states)
            .filter(|((a, _), &st)| keep(&a.manifest_url, st) && seen.insert(&a.manifest_url))
            .map(|((a, _), _)| a.manifest.name.clone())
            .collect::<Vec<_>>()
    };
    let failed = collect_names(&|url, st| st == SlotState::Failed && !answered.contains(url) && !pending.contains(url));
    let waiting = collect_names(&|url, st| st == SlotState::Pending && !answered.contains(url));
    let asked = collect_names(&|_, _| true);
    (failed, waiting, asked)
}

/// Computes the fallback 1-based absolute episode number of `video_id` from cumulative regular
/// episodes (`season > 0`) in `videos`, when AniZip hasn't populated an explicit absolute mapping.
pub fn fallback_absolute_episode(videos: &[Video], video_id: &str) -> Vec<u32> {
    let mut regular: Vec<&Video> = videos.iter().filter(|v| v.season > 0).collect();
    if regular.is_empty() {
        return Vec::new();
    }
    regular.sort_by_key(|v| (v.season, v.episode));
    regular.dedup_by_key(|v| (v.season, v.episode));
    if regular.first().is_none_or(|v| v.season != 1) {
        return Vec::new();
    }
    regular.iter().position(|v| v.id == video_id).map(|idx| vec![(idx + 1) as u32]).unwrap_or_default()
}

pub async fn collect_streams(
    client: &AddonClient,
    active: &[InstalledAddon],
    ty: &str,
    ids: &[String],
    wanted: Option<&WantedEpisode>,
    filter: &StreamFilter,
    mut on_partial: impl FnMut(StreamsResult),
) -> StreamsResult {
    let jobs: Vec<(InstalledAddon, String)> = active
        .iter()
        .filter(|a| !a.manifest_url.trim().is_empty())
        .flat_map(|a| {
            ids.iter()
                .filter(|id| a.manifest.serves("stream", ty, id))
                .map(|id| (a.clone(), id.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    if jobs.is_empty() {
        return StreamsResult { ids: ids.to_vec(), ..StreamsResult::default() };
    }

    let started = tokio::time::Instant::now();
    let mut acc = StreamAccumulator::new(jobs.len(), filter.clone(), wanted.cloned());
    let mut states = vec![SlotState::Pending; jobs.len()];
    let mut net_slots: Vec<usize> = Vec::with_capacity(jobs.len());
    let mut had_cache_hit = false;

    // Fast lane: serve instant RAM/disk cache hits and skip open circuits BEFORE semaphore slots.
    for (at, (addon, req_id)) in jobs.iter().enumerate() {
        if let Some(cached) = client.try_cached_streams(&addon.manifest_url, ty, req_id) {
            states[at] = SlotState::Answered;
            acc.set_slot_asked(
                at,
                cached.iter().cloned().map(|stream| Asked {
                    addon: addon.manifest.name.clone(),
                    request: Some(req_id.clone()),
                    stream,
                }),
            );
            had_cache_hit = true;
        } else if client.is_stream_circuit_open(&addon.manifest_url) {
            states[at] = SlotState::Failed;
        } else {
            net_slots.push(at);
        }
    }

    let mut tail_deadline: Option<tokio::time::Instant> = None;
    let mut first_playable_sent = false;
    let mut dirty = false;
    let mut flush_deadline: Option<tokio::time::Instant> = None;

    if acc.has_playable_match() {
        let now = tokio::time::Instant::now();
        tail_deadline = Some((now + STREAM_TAIL_CAP).max(started + STREAM_TAIL_FLOOR));
    }
    if had_cache_hit && !net_slots.is_empty() {
        let (streams, hidden) = acc.snapshot();
        let (failed, waiting, asked) = slot_addon_lists(&jobs, &states);
        if acc.has_playable_match() {
            first_playable_sent = true;
        }
        on_partial(StreamsResult { streams, failed, hidden: hidden as u32, asked, ids: ids.to_vec(), waiting });
    }

    if !net_slots.is_empty() {
        let primary_id = ids.first().map(String::as_str);
        net_slots.sort_by(|&a, &b| {
            let (aa, ida) = &jobs[a];
            let (ab, idb) = &jobs[b];
            let pa = primary_id.is_some_and(|p| ida == p);
            let pb = primary_id.is_some_and(|p| idb == p);
            let (ca, ea) = client.stream_health_priority(&aa.manifest_url);
            let (cb, eb) = client.stream_health_priority(&ab.manifest_url);
            pb.cmp(&pa).then(cb.cmp(&ca)).then(ea.total_cmp(&eb)).then(a.cmp(&b))
        });

        let sem = Arc::new(tokio::sync::Semaphore::new(STREAM_FANOUT_CONCURRENCY));
        // Spawn each fetch onto Tokio so dropping remaining JoinHandles on soft tail expiration
        // DETACHES slow addons instead of cancelling them, letting them warm caches & health.
        let mut pending: FuturesUnordered<_> = net_slots
            .into_iter()
            .map(|at| {
                let sem = Arc::clone(&sem);
                let client = client.clone();
                let manifest_url = jobs[at].0.manifest_url.clone();
                let addon_name = jobs[at].0.manifest.name.clone();
                let req_id = jobs[at].1.clone();
                let ty_owned = ty.to_owned();
                tokio::spawn(async move {
                    let _permit = sem.acquire_owned().await.ok();
                    let res =
                        client.streams_with_options(&manifest_url, &ty_owned, &req_id, ADDON_TIMEOUT, false).await;
                    if let Err(ref e) = res {
                        tracing::warn!(addon = %addon_name, "stream fetch failed: {e}");
                    }
                    (at, res.ok())
                })
            })
            .collect();

        let apply_completion = |at: usize,
                                answer: Option<Arc<[polar_addon::Stream]>>,
                                jobs: &[(InstalledAddon, String)],
                                states: &mut [SlotState],
                                acc: &mut StreamAccumulator| {
            let (addon, req_id) = &jobs[at];
            match answer {
                Some(streams) => {
                    states[at] = SlotState::Answered;
                    acc.set_slot_asked(
                        at,
                        streams.iter().cloned().map(|stream| Asked {
                            addon: addon.manifest.name.clone(),
                            request: Some(req_id.clone()),
                            stream,
                        }),
                    );
                }
                None => {
                    states[at] = SlotState::Failed;
                }
            }
        };

        type FetchItem = (usize, Option<Arc<[polar_addon::Stream]>>);
        enum Event {
            Done(Option<Result<FetchItem, tokio::task::JoinError>>),
            Flush,
            TailExpired,
        }

        loop {
            let ev = match (tail_deadline, flush_deadline) {
                (Some(tail), Some(flush)) => {
                    tokio::select! {
                        biased;
                        item = pending.next() => Event::Done(item),
                        _ = tokio::time::sleep_until(flush) => Event::Flush,
                        _ = tokio::time::sleep_until(tail) => Event::TailExpired,
                    }
                }
                (Some(tail), None) => {
                    tokio::select! {
                        biased;
                        item = pending.next() => Event::Done(item),
                        _ = tokio::time::sleep_until(tail) => Event::TailExpired,
                    }
                }
                (None, Some(flush)) => {
                    tokio::select! {
                        biased;
                        item = pending.next() => Event::Done(item),
                        _ = tokio::time::sleep_until(flush) => Event::Flush,
                    }
                }
                (None, None) => Event::Done(pending.next().await),
            };

            match ev {
                Event::Done(None) => break,
                Event::Done(Some(joined)) => {
                    if let Ok((at, answer)) = joined {
                        apply_completion(at, answer, &jobs, &mut states, &mut acc);
                    }
                    // Drain all other immediately-ready completions in the same tick.
                    while let Some(Some(joined2)) = pending.next().now_or_never() {
                        if let Ok((at2, answer2)) = joined2 {
                            apply_completion(at2, answer2, &jobs, &mut states, &mut acc);
                        }
                    }
                    let has_playable = acc.has_playable_match();
                    if has_playable && tail_deadline.is_none() {
                        let now = tokio::time::Instant::now();
                        tail_deadline = Some((now + STREAM_TAIL_CAP).max(started + STREAM_TAIL_FLOOR));
                    }
                    if !pending.is_empty() {
                        if !first_playable_sent && has_playable {
                            first_playable_sent = true;
                            dirty = false;
                            flush_deadline = None;
                            let (streams, hidden) = acc.snapshot();
                            let (failed, waiting, asked) = slot_addon_lists(&jobs, &states);
                            on_partial(StreamsResult {
                                streams,
                                failed,
                                hidden: hidden as u32,
                                asked,
                                ids: ids.to_vec(),
                                waiting,
                            });
                        } else {
                            dirty = true;
                            if flush_deadline.is_none() {
                                flush_deadline = Some(tokio::time::Instant::now() + PARTIAL_DEBOUNCE);
                            }
                        }
                    }
                }
                Event::Flush => {
                    flush_deadline = None;
                    if dirty && !pending.is_empty() {
                        dirty = false;
                        let (streams, hidden) = acc.snapshot();
                        let (failed, waiting, asked) = slot_addon_lists(&jobs, &states);
                        on_partial(StreamsResult {
                            streams,
                            failed,
                            hidden: hidden as u32,
                            asked,
                            ids: ids.to_vec(),
                            waiting,
                        });
                    }
                }
                Event::TailExpired => break,
            }
        }
    }

    // Mark any unfinished tail jobs as timed-out so callers never see stale `waiting` entries.
    for st in &mut states {
        if *st == SlotState::Pending {
            *st = SlotState::Failed;
        }
    }
    let (streams, hidden) = acc.finish();
    let (failed, waiting, asked) = slot_addon_lists(&jobs, &states);
    StreamsResult { streams, failed, hidden: hidden as u32, asked, ids: ids.to_vec(), waiting }
}

pub async fn fetch_subtitles(
    client: &AddonClient,
    active: &[InstalledAddon],
    offered: &Offered,
    ty: &str,
    video_id: &str,
    file: &VideoFile,
    web_urls_only: bool,
) -> Vec<SubtitleOption> {
    let addons: Vec<&InstalledAddon> = active.iter().filter(|a| a.manifest.serves("subtitles", ty, video_id)).collect();
    let sem = Arc::new(tokio::sync::Semaphore::new(STREAM_FANOUT_CONCURRENCY));
    let mut pending: FuturesUnordered<_> = addons
        .iter()
        .map(|a| {
            let sem = Arc::clone(&sem);
            async move {
                let _permit = sem.acquire_owned().await.ok();
                let res = client.subtitles_with_budget(&a.manifest_url, ty, video_id, file, ADDON_TIMEOUT).await;
                (a.manifest.name.clone(), a.manifest_url.clone(), res)
            }
        })
        .collect();
    let mut options: Vec<SubtitleOption> = Vec::new();
    let mut tail_deadline: Option<tokio::time::Instant> = None;
    loop {
        let next = match tail_deadline {
            Some(deadline) => match tokio::time::timeout_at(deadline, pending.next()).await {
                Ok(item) => item,
                Err(_) => break,
            },
            None => pending.next().await,
        };
        let Some((addon, manifest_url, res)) = next else { break };
        if let Ok(subs) = res {
            let before = options.len();
            options.extend(
                subs.into_iter()
                    .filter(|s| {
                        (!web_urls_only || polar_player::allow::is_web_url(&s.url))
                            && polar_addon::net_guard::is_allowed_subtitle_url(&s.url, Some(&manifest_url))
                    })
                    .map(|Subtitle { id, url, lang }| SubtitleOption { id, url, lang, addon: addon.clone() }),
            );
            if options.len() > before && tail_deadline.is_none() {
                tail_deadline = Some(tokio::time::Instant::now() + SUBTITLE_TAIL_CAP);
            }
        }
    }
    offered.offer(options.iter().map(|o| o.url.as_str()));
    options
}

pub struct AppCore {
    pub paths: PlatformPaths,
    pub indexer: RwLock<Arc<Indexer>>,
    pub addons: AddonClient,
    pub subtitle_urls: Offered,
    pub store: Arc<Mutex<Store>>,
    pub saver: Saver,
    pub vault: Arc<Mutex<Vault<ArcSecretStore>>>,
    vault_place: Arc<AtomicU8>,
    pub seekr: Seekr,
    pub introdb: IntroDb,
    pub ratings: RatingsClient,
    pub fillers: Fillers,
    pub anime_lists: AnimeLists,
    pub anime_catalog: AnimeCatalog,
    pub aniskip: AniSkip,
    pub smart_search: SmartSearch,
    pub account: AccountState,
    pub playlists: PlaylistsStore,
    pub downloads: Arc<DownloadsManager>,
    pub party: PartyService,
    pub trackers: TrackerManager,
    pictures: std::sync::OnceLock<polar_addon::pictures::Pictures>,
    pub(crate) events: Arc<dyn EventSink>,
}

impl AppCore {
    /// Opens `polarity.json` in `paths.data_dir`, hydrates secrets from `secrets` via `Vault`,
    /// spawns the background atomic saver, and initializes all shared core services.
    pub fn open(
        paths: PlatformPaths,
        secrets: ArcSecretStore,
        events: Arc<dyn EventSink>,
    ) -> Result<Arc<Self>, AppError> {
        for dir in [&paths.data_dir, &paths.cache_dir] {
            std::fs::create_dir_all(dir).map_err(|e| AppError::Storage(e.to_string()))?;
        }
        if let Err(e) = std::fs::create_dir_all(&paths.downloads_dir) {
            tracing::warn!("downloads directory unavailable at startup: {e}");
        }
        let downloads = DownloadsManager::open(&paths.data_dir, paths.downloads_dir.clone(), events.clone());
        Self::open_with_downloads(paths, secrets, events, downloads)
    }

    /// Like [`Self::open`], but injects a host-configured [`DownloadsManager`] (e.g. Tauri's
    /// deferred desktop/Android manager with custom local data paths and disk-full checks).
    pub fn open_with_downloads(
        paths: PlatformPaths,
        secrets: ArcSecretStore,
        events: Arc<dyn EventSink>,
        downloads: Arc<DownloadsManager>,
    ) -> Result<Arc<Self>, AppError> {
        for dir in [&paths.data_dir, &paths.cache_dir] {
            std::fs::create_dir_all(dir).map_err(|e| AppError::Storage(e.to_string()))?;
        }
        if let Err(e) = std::fs::create_dir_all(&paths.downloads_dir) {
            tracing::warn!("downloads directory unavailable at startup: {e}");
        }

        let (data_path, _) =
            moved::take_over_or_keep(&paths.data_dir.join("polar.json"), &paths.data_dir.join("polarity.json"));
        let mut store = Store::load(data_path);
        let account = AccountState::open(&paths.data_dir, secrets.clone());
        let playlists = PlaylistsStore::open(&paths.data_dir);
        let tracker_secrets = secrets.clone();
        let vault_lock = Arc::new(Mutex::new(()));
        let (vault, loaded_secrets) = {
            let in_file = extract_secrets(&store.data);
            let _guard = vault_lock.locked();
            Vault::open_secrets(
                Chunked::new(secrets, MAX_SECRET_ENTRY),
                store.data.secrets_in_keychain,
                in_file,
                BUNDLED_ADDONS,
            )
        };
        let vault_place = Arc::new(AtomicU8::new(encode_place(vault.place())));
        match vault.place() {
            Place::Unreadable => {
                tracing::warn!("the keychain couldn't be read: keys and add-on links kept there aren't loaded")
            }
            Place::Keychain => tracing::info!("keys and add-on links read from the keychain"),
            Place::File => {}
        }
        store.data.fill_secrets(&loaded_secrets);

        let initial_index_cfg = store.data.settings.index_config();
        let store = Arc::new(Mutex::new(store));
        let vault = Arc::new(Mutex::new(vault));
        let saver = spawn_store_saver(store.clone(), vault.clone(), vault_lock, vault_place.clone());

        let http = polar_addon::shared_http_client();
        let cache = paths.cache_dir.clone();
        let smart_search = SmartSearch::with_client(cache.clone(), http.clone());
        let indexer = Indexer::with_client(initial_index_cfg, http.clone()).with_smart_search(smart_search.clone());

        Ok(Arc::new(Self {
            paths,
            indexer: RwLock::new(Arc::new(indexer)),
            addons: AddonClient::with_client(http.clone()).with_disk_cache(cache.join("addon-http-cache")),
            subtitle_urls: Offered::default(),
            store,
            saver,
            vault,
            vault_place,
            seekr: Seekr::with_client(http.clone()),
            introdb: IntroDb::with_client(http.clone()),
            ratings: RatingsClient::with_client(http.clone()),
            fillers: Fillers::with_client(cache.clone(), http.clone()),
            anime_lists: AnimeLists::with_client(cache.clone(), http.clone()),
            anime_catalog: AnimeCatalog::with_client(cache.clone(), http.clone()),
            aniskip: AniSkip::with_client(http.clone()),
            smart_search,
            account,
            playlists,
            downloads,
            party: PartyService::new(),
            trackers: TrackerManager::new(tracker_secrets, http),
            pictures: std::sync::OnceLock::new(),
            events,
        }))
    }

    pub fn pictures(&self) -> &polar_addon::pictures::Pictures {
        self.pictures.get_or_init(polar_addon::pictures::Pictures::default)
    }

    pub fn indexer(&self) -> Arc<Indexer> {
        self.indexer.reading().clone()
    }

    pub fn index_source(&self) -> String {
        self.indexer().source().to_owned()
    }

    pub fn storage_problem(&self) -> Option<String> {
        self.store.locked().problem().map(str::to_owned)
    }

    pub fn secrets_place(&self) -> Place {
        decode_place(self.vault_place.load(Ordering::Acquire))
    }

    pub fn emit_event(&self, event: AppEvent) {
        self.events.emit(event);
    }

    /// Flushes pending writes to disk synchronously.
    pub fn flush(&self) -> Result<(), AppError> {
        self.saver.flush();
        match self.saver.error() {
            Some(e) => Err(AppError::Storage(format!("could not save: {e}"))),
            None => Ok(()),
        }
    }

    pub fn persist(&self, f: impl FnOnce(&mut Data)) -> Result<(), AppError> {
        self.persist_if(|d| {
            f(d);
            true
        })
        .map(|_| ())
    }

    pub fn persist_if(&self, f: impl FnOnce(&mut Data) -> bool) -> Result<bool, AppError> {
        save_store_change_if(&self.store, &self.saver, f, false).map_err(AppError::Storage)
    }

    pub fn persist_now(&self, f: impl FnOnce(&mut Data)) -> Result<(), AppError> {
        self.persist_now_if(|d| {
            f(d);
            true
        })
        .map(|_| ())
    }

    pub fn persist_now_if(&self, f: impl FnOnce(&mut Data) -> bool) -> Result<bool, AppError> {
        save_store_change_if(&self.store, &self.saver, f, true).map_err(AppError::Storage)
    }

    // --- Catalog, Discovery & Metadata ---

    pub fn home_shelves(&self) -> Vec<ShelfDescriptor> {
        let seeds = self.recent_seeds();
        let day = now() / 86_400_000;
        catalog::todays_shelves(&seeds, day)
    }

    fn recent_seeds(&self) -> Vec<Seed> {
        let store = self.store.locked();
        let Some(space) = store.data.space() else {
            return Vec::new();
        };
        // Find top 2 most recent distinct meta_ids from progress without cloning/sorting the whole space.
        let mut best_prog: Vec<&Progress> = Vec::with_capacity(2);
        for p in space.progress.values() {
            if p.position <= 30.0 {
                continue;
            }
            if let Some(slot) = best_prog.iter_mut().find(|x| x.meta_id == p.meta_id) {
                if p.updated_at > slot.updated_at {
                    *slot = p;
                }
            } else if best_prog.len() < 2 {
                best_prog.push(p);
            } else if let Some((min_idx, min_p)) = best_prog.iter().enumerate().min_by_key(|(_, x)| x.updated_at) {
                if p.updated_at > min_p.updated_at {
                    best_prog[min_idx] = p;
                }
            }
        }
        best_prog.sort_by_key(|p| std::cmp::Reverse(p.updated_at));

        let mut seeds: Vec<Seed> = best_prog
            .into_iter()
            .map(|p| Seed {
                content_type: p.ty.clone(),
                id: p.meta_id.clone(),
                name: p.name.clone(),
                source: SeedSource::Watched,
            })
            .collect();
        if seeds.len() == 2 {
            return seeds;
        }

        // Fill remaining slots (at most 2) from library items newest by added_at.
        let need = 2 - seeds.len();
        let mut best_lib: Vec<&LibraryItem> = Vec::with_capacity(need);
        for l in space.library.values() {
            if seeds.iter().any(|s| s.id == l.id) {
                continue;
            }
            if best_lib.len() < need {
                best_lib.push(l);
            } else if let Some((min_idx, min_l)) = best_lib.iter().enumerate().min_by_key(|(_, x)| x.added_at) {
                if l.added_at > min_l.added_at {
                    best_lib[min_idx] = l;
                }
            }
        }
        best_lib.sort_by_key(|l| std::cmp::Reverse(l.added_at));
        for l in best_lib {
            seeds.push(Seed {
                content_type: l.ty.clone(),
                id: l.id.clone(),
                name: l.name.clone(),
                source: SeedSource::Saved,
            });
        }
        seeds
    }

    pub async fn catalog(
        &self,
        kind: &str,
        id: &str,
        skip: u32,
        genre: Option<&str>,
    ) -> Result<Vec<MetaPreview>, AppError> {
        Ok(self.indexer().catalog(kind, id, skip, genre).await?)
    }

    pub async fn recommend(&self, kind: &str, id: &str) -> Result<Vec<MetaPreview>, AppError> {
        Ok(self.indexer().recommend(kind, id).await?)
    }

    pub async fn search(&self, query: &str) -> Result<SearchResults, AppError> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(SearchResults::default());
        }
        let idx = self.indexer();
        let (movies, series, people) =
            tokio::join!(idx.search("movie", q), idx.search("series", q), idx.search_people(q));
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
        Ok(SearchResults { movies, series, people: people.unwrap_or_default() })
    }

    pub async fn smart_search_v2(&self, req: &polar_index::SmartSearchRequest) -> polar_index::SmartSearchOutput {
        self.smart_search.search_request(req).await
    }

    /// Hydrates up to 24 smart-search hits in bounded parallel (`buffer_unordered(8)`)
    /// using `MetaMask::Display` so artwork, IMDb ratings, and certifications upgrade in-place.
    pub async fn hydrate_smart_hits(&self, items: Vec<(String, String)>) -> Vec<MetaPreview> {
        use futures::stream::{self, StreamExt};
        let idx = self.indexer();
        stream::iter(items.into_iter().take(24))
            .map(move |(id, media_type)| {
                let idx = idx.clone();
                async move {
                    if !id.starts_with("tt") {
                        return None;
                    }
                    let ty = if media_type == "movie" { "movie" } else { "series" };
                    idx.meta_with(ty, &id, polar_index::MetaMask::Display).await.ok().map(|m| m.preview)
                }
            })
            .buffer_unordered(8)
            .filter_map(|x| async move { x })
            .collect()
            .await
    }

    pub async fn meta(&self, kind: &str, id: &str) -> Result<Meta, AppError> {
        if id.starts_with("tt") {
            return Ok(self.indexer().meta(kind, id).await?);
        }
        if let Some(res) =
            crate::anime::resolve_anime_meta(&self.indexer(), &self.anime_lists, &self.anime_catalog, kind, id).await
        {
            if let Ok(meta) = res {
                return Ok(meta);
            }
            if let Some(addon) = self.enabled_addons().into_iter().find(|a| a.manifest.serves("meta", kind, id)) {
                return Ok(self.addons.meta(&addon.manifest_url, kind, id).await?);
            }
            return res;
        }
        let addon = self
            .enabled_addons()
            .into_iter()
            .find(|a| a.manifest.serves("meta", kind, id))
            .ok_or_else(|| AppError::Unsupported(format!("no add-on describes {id}")))?;
        Ok(self.addons.meta(&addon.manifest_url, kind, id).await?)
    }

    pub async fn ratings(&self, imdb_id: &str, kind: &str) -> Ratings {
        let (enabled, mdblist, omdb, providers) = {
            let store = self.store.locked();
            let s = &store.data.settings;
            (s.ratings_enabled, s.mdblist_key.clone(), s.omdb_key.clone(), s.ratings_providers.clone())
        };
        if !enabled || !providers.any_enabled() {
            return Ratings::default();
        }
        let mut out = self.ratings.get(imdb_id, kind, mdblist.as_deref(), omdb.as_deref()).await;
        filter_ratings(&mut out, &providers);
        out
    }

    pub async fn trailer(&self, imdb_id: &str) -> Option<Trailer> {
        trailers::imdb_trailer(imdb_id).await
    }

    // --- Streams, Subtitles, Skip Segments, Seek Previews & Probing ---

    pub async fn streams(&self, kind: &str, video_id: &str) -> StreamsResult {
        let filter = self.store.locked().data.settings.stream_filter(kind);
        let active = self.enabled_addons();
        let ids = [video_id.to_owned()];
        let mut absolute = Vec::new();
        if kind == "series" {
            if let Some(imdb_id) = video_id.split(':').next().filter(|s| s.starts_with("tt")) {
                if let Some(meta) = self.indexer().cached_meta("series", imdb_id) {
                    absolute = fallback_absolute_episode(&meta.videos, video_id);
                }
            }
        }
        let wanted = WantedEpisode::from_ids([video_id], &absolute);
        collect_streams(&self.addons, &active, kind, &ids, wanted.as_ref(), &filter, |_| {}).await
    }

    pub async fn scored_sources(
        &self,
        kind: &str,
        video_id: &str,
        ctx: &MatchContext,
    ) -> (Vec<ScoredSource>, StreamsResult) {
        let mut res = self.streams(kind, video_id).await;
        let streams = std::mem::take(&mut res.streams);
        let scored = playback::score_sources(streams, ctx);
        (scored, res)
    }

    pub async fn subtitles(&self, kind: &str, video_id: &str) -> Vec<SubtitleOption> {
        let active = self.enabled_addons();
        fetch_subtitles(&self.addons, &active, &self.subtitle_urls, kind, video_id, &VideoFile::default(), true).await
    }

    pub async fn skip_segments(&self, video_id: &str) -> Result<Segments, AppError> {
        let (intro_res, mal_ep) = tokio::join!(self.introdb.segments(video_id), self.resolve_mal_episode(video_id));
        let mut base = intro_res.unwrap_or_default();
        if base.intro.is_some() && base.outro.is_some() && base.recap.is_some() {
            return Ok(base);
        }
        if let Some((mal_id, episode)) = mal_ep {
            let ani = self.aniskip.segments(mal_id, episode).await;
            if base.intro.is_none() {
                base.intro = ani.intro.map(|s| crate::introdb::Span { start: s.start, end: s.end });
            }
            if base.recap.is_none() {
                base.recap = ani.recap.map(|s| crate::introdb::Span { start: s.start, end: s.end });
            }
            if base.outro.is_none() {
                base.outro = ani.outro.map(|s| crate::introdb::Span { start: s.start, end: s.end });
            }
        }
        Ok(base)
    }

    pub async fn seek_previews(&self, video_id: &str, duration_ms: u64) -> Result<Option<PreviewTrack>, AppError> {
        let (enabled, key) = {
            let store = self.store.locked();
            (store.data.settings.seek_previews, store.data.settings.seekr_key.clone())
        };
        let Some(key) = key.filter(|k| enabled && !k.trim().is_empty()) else {
            return Ok(None);
        };
        self.seekr.track(&key, video_id, duration_ms).await.map_err(AppError::Network)
    }

    pub async fn probe_stream(
        &self,
        url: &str,
        headers: &HashMap<String, String>,
        probe_id: Option<u32>,
        is_user_link: bool,
    ) -> Result<String, AppError> {
        if !polar_player::allow::is_web_url(url) {
            return Ok(url.to_owned());
        }
        let allowed = polar_player::headers::playback_headers(headers);
        let events = self.events.clone();
        probe::prepare(url, allowed, !is_user_link, move |event| {
            if let Some(id) = probe_id {
                events.emit(AppEvent::Probe { id, event });
            }
        })
        .await
        .map_err(AppError::Source)
    }

    pub async fn stream_ready(&self, url: &str, headers: &HashMap<String, String>) -> Readiness {
        if !polar_player::allow::is_web_url(url) {
            return Readiness::Unchecked;
        }
        probe::readiness(url, polar_player::headers::playback_headers(headers)).await
    }

    pub fn play_target(&self, kind: &str, meta_id: &str, meta: Option<&Meta>) -> PlayTarget {
        let (progress, watched_frac) = {
            let store = self.store.locked();
            let prog = store.data.space().map(|s| s.progress_for(meta_id)).unwrap_or_default();
            (prog, store.data.settings.watched_fraction())
        };
        playback::play_target(kind, meta_id, meta, &progress, watched_frac)
    }

    // --- Library & Watch Progress ---

    pub fn library(&self) -> Vec<LibraryItem> {
        self.store.locked().data.space().map(|s| s.library_list()).unwrap_or_default()
    }

    pub fn in_library(&self, id: &str) -> bool {
        self.store.locked().data.space().is_some_and(|s| s.library.contains_key(id))
    }

    /// Adds `item` to the active profile's library if absent, or removes it if present.
    /// Returns `true` when the item is now in the library.
    pub fn toggle_library(&self, item: LibraryItem) -> Result<bool, AppError> {
        let mut added = false;
        let ts = now();
        self.persist_now(|data| {
            added = data.space_mut().library_toggle(item, ts);
        })?;
        self.events.emit(AppEvent::LibraryChanged);
        Ok(added)
    }

    pub fn continue_watching(&self) -> Vec<Progress> {
        let store = self.store.locked();
        let watched_frac = store.data.settings.watched_fraction();
        store.data.space().map(|s| s.continue_watching(watched_frac)).unwrap_or_default()
    }

    pub fn watch_history(&self) -> Vec<Progress> {
        let store = self.store.locked();
        let watched_frac = store.data.settings.watched_fraction();
        store.data.space().map(|s| s.watch_history(watched_frac)).unwrap_or_default()
    }

    pub fn progress_for(&self, meta_id: &str) -> Vec<Progress> {
        let store = self.store.locked();
        store.data.space().map(|s| s.progress_for(meta_id)).unwrap_or_default()
    }

    pub fn progress_for_many(&self, meta_ids: &[String]) -> Vec<(Vec<usize>, Vec<Progress>)> {
        let store = self.store.locked();
        store.data.space().map(|s| s.progress_for_many(meta_ids)).unwrap_or_default()
    }

    pub fn progress_save(&self, progress: Progress) -> Result<(), AppError> {
        let meta_id = progress.meta_id.clone();
        let ts = now();
        self.persist(|data| {
            data.space_mut().progress_save(vec![progress], ts);
        })?;
        self.events.emit(AppEvent::ProgressChanged { meta_id });
        Ok(())
    }

    pub fn mark_watched(&self, mut progress: Progress) -> Result<(), AppError> {
        let dur = if progress.duration > 60.0 { progress.duration } else { 3600.0 };
        progress.duration = dur;
        progress.position = dur;
        self.progress_save(progress)
    }

    pub fn mark_unwatched(&self, video_id: &str) -> Result<bool, AppError> {
        let ts = now();
        let mut meta_id = None;
        self.persist(|data| {
            if let Some(existing) = data.space_mut().progress.get(video_id).cloned() {
                meta_id = Some(existing.meta_id.clone());
                let mut reset = existing;
                reset.position = 0.0;
                data.space_mut().progress_save(vec![reset], ts);
            }
        })?;
        if let Some(id) = meta_id {
            self.events.emit(AppEvent::ProgressChanged { meta_id: id });
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Resets all progress entries for `meta_id` in a single atomic store update and UI event.
    pub fn remove_from_continue_watching(&self, meta_id: &str) -> Result<bool, AppError> {
        let ts = now();
        let mut changed = false;
        self.persist(|data| {
            let space = data.space_mut();
            let resets: Vec<Progress> = space
                .progress_for(meta_id)
                .into_iter()
                .map(|mut p| {
                    p.position = 0.0;
                    p
                })
                .collect();
            if !resets.is_empty() {
                space.progress_save(resets, ts);
                changed = true;
            }
        })?;
        if changed {
            self.events.emit(AppEvent::ProgressChanged { meta_id: meta_id.to_owned() });
        }
        Ok(changed)
    }

    // --- Playlists ---

    fn active_space_id(&self) -> String {
        self.store.locked().data.active_space.clone()
    }

    pub fn playlists(&self) -> Vec<Playlist> {
        self.playlists.list(&self.active_space_id())
    }

    pub fn playlist_create(&self, name: &str, first: Option<PlaylistItem>) -> Result<Playlist, AppError> {
        let p = self.playlists.create(&self.active_space_id(), name, first)?;
        self.events.emit(AppEvent::PlaylistsChanged);
        Ok(p)
    }

    fn playlist_edit(&self, f: impl FnOnce(&str) -> Result<bool, AppError>) -> Result<bool, AppError> {
        let changed = f(&self.active_space_id())?;
        if changed {
            self.events.emit(AppEvent::PlaylistsChanged);
        }
        Ok(changed)
    }

    pub fn playlists_import_batch(&self, incoming: Vec<(String, Vec<PlaylistItem>)>) -> Result<u32, AppError> {
        let (created, changed) = self.playlists.import_batch(&self.active_space_id(), incoming)?;
        if changed {
            self.events.emit(AppEvent::PlaylistsChanged);
        }
        Ok(created)
    }
    // --- Add-ons ---

    pub fn addons(&self) -> Vec<InstalledAddon> {
        self.store.locked().data.addons.clone()
    }

    fn enabled_addons(&self) -> Vec<InstalledAddon> {
        self.store.locked().data.addons.iter().filter(|a| !a.disabled).cloned().collect()
    }

    pub async fn addon_preview(&self, url: &str) -> Result<Manifest, AppError> {
        Ok(self.addons.manifest(url).await?)
    }

    pub async fn addon_install(&self, url: &str) -> Result<InstalledAddon, AppError> {
        let manifest_url = polar_addon::normalize_manifest_url(url);
        let manifest = self.addons.manifest_fresh(&manifest_url).await?;
        let installed = InstalledAddon { manifest_url, manifest, disabled: false };
        self.persist_now(|data| {
            if let Some(existing) = data.addons.iter_mut().find(|a| a.manifest_url == installed.manifest_url) {
                *existing = installed.clone();
            } else {
                data.addons.push(installed.clone());
            }
        })?;
        self.addons.clear_cache();
        self.events.emit(AppEvent::AddonsChanged);
        Ok(installed)
    }

    pub fn addon_remove(&self, manifest_url: &str) -> Result<bool, AppError> {
        let mut removed = false;
        self.persist_now(|data| {
            let before = data.addons.len();
            data.addons.retain(|a| a.manifest_url != manifest_url);
            removed = data.addons.len() != before;
        })?;
        if removed {
            self.addons.clear_cache();
            self.events.emit(AppEvent::AddonsChanged);
        }
        Ok(removed)
    }

    pub fn addon_set_disabled(&self, manifest_url: &str, disabled: bool) -> Result<bool, AppError> {
        let mut found = false;
        self.persist_now(|data| {
            if let Some(a) = data.addons.iter_mut().find(|a| a.manifest_url == manifest_url) {
                a.disabled = disabled;
                found = true;
            }
        })?;
        if found {
            self.addons.clear_cache();
            self.events.emit(AppEvent::AddonsChanged);
        }
        Ok(found)
    }

    /// Pre-warms DNS + TCP + TLS + HTTP/2 sockets for enabled stream add-ons.
    pub async fn preconnect_stream_addons(&self) {
        let urls: Vec<String> = self
            .enabled_addons()
            .into_iter()
            .filter(|a| !a.manifest_url.trim().is_empty())
            .map(|a| a.manifest_url)
            .collect();
        self.addons.preconnect_addons(&urls).await;
    }

    // --- Settings ---

    pub fn settings(&self) -> Settings {
        self.store.locked().data.settings.clone()
    }

    pub fn update_settings(&self, mut next: Settings) -> Result<(), AppError> {
        next.bound_custom_themes();
        let new_cfg = next.index_config();
        let rebuild_index = {
            let prev = self.settings();
            prev.tmdb_key != next.tmdb_key
                || prev.tmdb_enabled != next.tmdb_enabled
                || prev.language != next.language
                || prev.tmdb_modules != next.tmdb_modules
        };
        self.persist_now(|data| {
            data.settings = next;
        })?;
        if rebuild_index {
            let idx = Indexer::with_client(new_cfg, polar_addon::shared_http_client())
                .with_smart_search(self.smart_search.clone());
            *self.indexer.writing() = Arc::new(idx);
        }
        self.events.emit(AppEvent::SettingsChanged);
        Ok(())
    }

    pub fn set_tmdb(&self, key: Option<String>, language: Option<String>) -> Result<(), AppError> {
        let mut s = self.settings();
        s.tmdb_key = key.filter(|k| !k.trim().is_empty());
        if let Some(lang) = language.filter(|l| !l.trim().is_empty()) {
            s.language = lang;
        }
        self.update_settings(s)
    }

    // --- Advanced: Cache & Redacted Diagnostics ---

    /// Total disk usage in bytes under `paths.cache_dir`.
    pub fn cache_size_bytes(&self) -> u64 {
        dir_size_bytes(&self.paths.cache_dir)
    }

    /// Removes cached files under `paths.cache_dir` (leaving `data_dir` and `downloads_dir`
    /// untouched), clears in-memory addon caches & health circuits, and returns the approximate
    /// number of bytes reclaimed.
    pub fn clear_cache(&self) -> u64 {
        let before = self.cache_size_bytes();
        self.addons.clear_cache();
        if let Ok(entries) = std::fs::read_dir(&self.paths.cache_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let _ = std::fs::remove_dir_all(&path);
                } else {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        let _ = std::fs::create_dir_all(&self.paths.cache_dir);
        before.saturating_sub(self.cache_size_bytes())
    }

    /// Produces a strictly redacted support/diagnostics summary containing zero API keys, tokens,
    /// add-on URLs, email addresses, local paths, or LAN addresses.
    pub fn redacted_diagnostics_report(&self) -> String {
        let (info, acct, dl) = (crate::core_info(), self.account_status(), self.downloads_storage());
        let cache_bytes = self.cache_size_bytes();
        let (library_count, watching_count, history_count, addons_count) = {
            let store = self.store.locked();
            let watched_frac = store.data.settings.watched_fraction();
            let (lib, cw, hist) = store
                .data
                .space()
                .map(|s| {
                    (s.library.len(), s.continue_watching(watched_frac).len(), s.watch_history(watched_frac).len())
                })
                .unwrap_or((0, 0, 0));
            (lib, cw, hist, store.data.addons.len())
        };
        let playlists_count = self.playlists.count(&self.active_space_id());
        let trackers: Vec<&str> =
            self.trackers_status().into_iter().filter(|t| t.linked).map(|t| t.service.display_name()).collect();
        let secrets = match self.secrets_place() {
            Place::Keychain => "Keychain",
            Place::File => "File",
            Place::Unreadable => "Unreadable",
        };
        let extra_paths = [
            self.paths.data_dir.to_string_lossy().into_owned(),
            self.paths.cache_dir.to_string_lossy().into_owned(),
            self.paths.downloads_dir.to_string_lossy().into_owned(),
        ];
        let storage = self
            .storage_problem()
            .map(|p| polar_library::logfile::redact_diagnostics_text(&p, &extra_paths))
            .unwrap_or_else(|| "OK".into());
        [
            format!("Polarity {}", info.version),
            format!("Platform: {}/{}", info.target_os, info.target_arch),
            format!("Index: {}", self.index_source()),
            format!("Secrets Vault: {secrets}"),
            format!("Storage: {storage}"),
            format!("Account Signed In: {}", if acct.signed_in { "Yes" } else { "No" }),
            format!("Profiles: {}", acct.profiles.len()),
            format!(
                "Library: {library_count} saved · {watching_count} watching · {history_count} history · {playlists_count} playlists",
            ),
            format!("Installed Add-ons: {addons_count} (URLs redacted)"),
            format!("Linked Trackers: {}", if trackers.is_empty() { "None".into() } else { trackers.join(", ") }),
            format!("Watch Party: {}", if self.party_state().is_some() { "Active" } else { "Idle" }),
            format!("Downloads: {} ready · {} active · {} bytes", dl.completed_count, dl.active_count, dl.used_bytes),
            format!("Cache: {cache_bytes} bytes"),
        ]
        .join("\n")
    }
}

macro_rules! core_delegates {
    (playlist { $($pn:ident($($pa:ident: $pt:ty),*) => $pm:ident;)* }
     download { $($dn:ident($($da:ident: $dt:ty),*) -> $dr:ty => $dm:ident;)* }) => {
        impl AppCore {
            $(pub fn $pn(&self, $($pa: $pt),*) -> Result<bool, AppError> {
                self.playlist_edit(|space| self.playlists.$pm(space $(, $pa)*))
            })*
            $(pub fn $dn(&self, $($da: $dt),*) -> $dr { self.downloads.$dm($($da),*) })*
        }
    };
}

core_delegates! {
    playlist {
        playlist_rename(id: &str, name: &str) => rename;
        playlist_delete(id: &str) => delete;
        playlist_add_item(id: &str, item: PlaylistItem) => add_item;
        playlist_remove_item(id: &str, item_id: &str) => remove_item;
        playlist_move_item(id: &str, from: usize, to: usize) => move_item;
    }
    download {
        downloads() -> Vec<DownloadItem> => list;
        download_for_video(video_id: &str) -> Option<DownloadItem> => get;
        download_start(req: StartDownloadRequest) -> Result<DownloadItem, AppError> => start;
        download_pause(video_id: &str) -> () => pause;
        download_resume(video_id: &str) -> () => resume;
        download_delete(video_id: &str) -> bool => delete;
        downloads_storage() -> DownloadsStorageInfo => storage_info;
    }
}

fn dir_size_bytes(path: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else { return 0 };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// Extracts only the non-public secrets stored in `Data` (the 4 API keys and non-bundled add-on URLs)
/// directly into `polar_library::vault::Secrets`, completely eliminating `serde_json::Value` DOM allocation.
fn extract_secrets(data: &Data) -> Secrets {
    let mut secrets = Secrets::default();
    for (field, value) in [
        ("tmdbKey", data.settings.tmdb_key.as_deref()),
        ("seekrKey", data.settings.seekr_key.as_deref()),
        ("mdblistKey", data.settings.mdblist_key.as_deref()),
        ("omdbKey", data.settings.omdb_key.as_deref()),
    ] {
        if let Some(key) = value {
            if !key.is_empty() {
                secrets.keys.insert(field.into(), key.into());
            }
        }
    }
    if !data.addons.is_empty() {
        let mut seen: HashMap<&str, usize> = HashMap::with_capacity(data.addons.len());
        for addon in &data.addons {
            let n = seen.entry(addon.manifest.id.as_str()).or_default();
            let idx = *n;
            *n += 1;
            let url = addon.manifest_url.as_str();
            if !url.is_empty() && !BUNDLED_ADDONS.contains(&url) {
                secrets.addons.insert(format!("{}#{idx}", addon.manifest.id), url.into());
            }
        }
    }
    secrets
}

pub fn save_store_change(
    store: &Mutex<Store>,
    saver: &Saver,
    f: impl FnOnce(&mut Data),
    immediate: bool,
) -> Result<(), String> {
    save_store_change_if(
        store,
        saver,
        |d| {
            f(d);
            true
        },
        immediate,
    )
    .map(|_| ())
}

pub fn save_store_change_if(
    store: &Mutex<Store>,
    saver: &Saver,
    f: impl FnOnce(&mut Data) -> bool,
    immediate: bool,
) -> Result<bool, String> {
    let (changed, problem) = {
        let mut s = store.locked();
        let changed = f(&mut s.data);
        (changed, s.problem().map(str::to_owned))
    };
    if !changed {
        return Ok(false);
    }
    if let Some(problem) = problem {
        return Err(format!("could not save: not saved: {problem}"));
    }
    if immediate {
        saver.mark_now();
    } else {
        saver.mark();
    }
    match saver.error() {
        Some(e) => Err(format!("could not save: {e}")),
        None => Ok(true),
    }
}

fn spawn_store_saver(
    store: Arc<Mutex<Store>>,
    vault: Arc<Mutex<Vault<ArcSecretStore>>>,
    vault_lock: Arc<Mutex<()>>,
    vault_place: Arc<AtomicU8>,
) -> Saver {
    Saver::spawn(SAVE_DELAY, move || {
        let (path, mut data) = {
            let store = store.locked();
            (store.path().to_owned(), store.clone_data()?)
        };
        let secrets = extract_secrets(&data);
        let plan = {
            let _guard = vault_lock.locked();
            let mut v = vault.locked();
            let res = v.sync_secrets(secrets);
            vault_place.store(encode_place(v.place()), Ordering::Release);
            match res {
                Ok(plan) => plan,
                Err(e) => {
                    tracing::warn!("keys and add-on links stay in polarity.json: {e}");
                    polar_library::vault::TakePlan { strip: false, flag: false }
                }
            }
        };
        data.secrets_in_keychain = plan.flag;
        if plan.strip {
            data.settings.tmdb_key = None;
            data.settings.seekr_key = None;
            data.settings.mdblist_key = None;
            data.settings.omdb_key = None;
            for addon in &mut data.addons {
                if !BUNDLED_ADDONS.contains(&addon.manifest_url.as_str()) {
                    addon.manifest_url.clear();
                }
            }
        }
        let bytes = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
        write_atomic(&path, &bytes).map_err(|e| {
            tracing::warn!("{} wasn't saved: {e}", path.display());
            e.to_string()
        })
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use polar_library::keychain::{SecretStore, StoreError};

    use super::*;

    #[derive(Default)]
    pub(crate) struct MemSecrets(Mutex<HashMap<String, Vec<u8>>>);

    impl SecretStore for MemSecrets {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
            Ok(self.0.locked().get(name).cloned())
        }
        fn set(&self, name: &str, value: &[u8]) -> Result<(), StoreError> {
            self.0.locked().insert(name.to_owned(), value.to_vec());
            Ok(())
        }
        fn delete(&self, name: &str) -> Result<(), StoreError> {
            self.0.locked().remove(name);
            Ok(())
        }
    }

    #[derive(Default)]
    struct RecordingSink(Mutex<Vec<&'static str>>);

    impl EventSink for RecordingSink {
        fn emit(&self, event: AppEvent) {
            let tag = match event {
                AppEvent::Probe { .. } => "probe",
                AppEvent::LibraryChanged => "library",
                AppEvent::ProgressChanged { .. } => "progress",
                AppEvent::AddonsChanged => "addons",
                AppEvent::SettingsChanged => "settings",
                AppEvent::AccountChanged => "account",
                AppEvent::PlaylistsChanged => "playlists",
                AppEvent::DownloadsChanged => "downloads",
                AppEvent::PartyChanged => "party",
                AppEvent::TrackersChanged => "trackers",
            };
            self.0.locked().push(tag);
        }
    }

    #[test]
    fn app_core_persists_library_progress_and_vault_secrets_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let paths = PlatformPaths::under(dir.path().to_path_buf());
        let secrets = Arc::new(MemSecrets::default());
        let sink = Arc::new(RecordingSink::default());

        let core = AppCore::open(paths.clone(), ArcSecretStore::new(secrets.clone()), sink.clone()).unwrap();
        assert_eq!(core.storage_problem(), None);
        assert!(core.library().is_empty());

        let item = LibraryItem {
            id: "tt0000001".into(),
            ty: "movie".into(),
            name: "Big Buck Bunny".into(),
            poster: None,
            added_at: 1000,
            updated_at: 0,
        };
        assert!(core.toggle_library(item.clone()).unwrap());
        assert!(core.in_library("tt0000001"));

        core.progress_save(Progress {
            meta_id: "tt0000001".into(),
            video_id: "tt0000001".into(),
            ty: "movie".into(),
            name: "Big Buck Bunny".into(),
            background: None,
            poster: None,
            season: None,
            episode: None,
            episode_title: None,
            stream: None,
            position: 180.0,
            duration: 600.0,
            updated_at: 0,
        })
        .unwrap();

        core.set_tmdb(Some("TOKEN".into()), Some("en-US".into())).unwrap();
        core.flush().unwrap();

        assert_eq!(core.secrets_place(), Place::Keychain);
        // Secret must be stripped from polarity.json on disk and stored in the vault.
        let disk_json = std::fs::read_to_string(paths.data_dir.join("polarity.json")).unwrap();
        assert!(!disk_json.contains("\"TOKEN\""), "secret leaked to disk: {disk_json}");
        assert!(disk_json.contains("\"secretsInKeychain\":true"));

        let events = sink.0.locked().clone();
        assert!(events.contains(&"library"));
        assert!(events.contains(&"progress"));
        assert!(events.contains(&"settings"));

        // Reopen with the same keychain store: secrets, library, and progress all restore cleanly.
        let reopened = AppCore::open(paths, ArcSecretStore::new(secrets), sink).unwrap();
        assert!(reopened.in_library("tt0000001"));
        assert_eq!(reopened.continue_watching().len(), 1);
        assert_eq!(reopened.settings().tmdb_key.as_deref(), Some("TOKEN"));
        assert_eq!(reopened.index_source(), "TMDB");
        assert!(!reopened.home_shelves().is_empty());
        assert_eq!(reopened.home_shelves()[0].title, "Because you watched Big Buck Bunny");
    }

    #[test]
    fn clear_cache_and_redacted_diagnostics_protect_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let paths = PlatformPaths::under(dir.path().to_path_buf());
        let secrets = Arc::new(MemSecrets::default());
        let sink = Arc::new(RecordingSink::default());
        let core = AppCore::open(paths.clone(), ArcSecretStore::new(secrets), sink).unwrap();

        core.set_tmdb(Some("SUPER_SECRET_TMDB_KEY_999".into()), Some("en-US".into())).unwrap();
        std::fs::write(paths.cache_dir.join("sample.bin"), vec![1u8; 4096]).unwrap();
        assert!(core.cache_size_bytes() >= 4096);

        let report = core.redacted_diagnostics_report();
        assert!(report.contains("Polarity"));
        assert!(!report.contains("SUPER_SECRET_TMDB_KEY_999"));
        assert!(!report.contains(&dir.path().to_string_lossy().to_string()));

        let freed = core.clear_cache();
        assert!(freed >= 4096);
        assert_eq!(core.cache_size_bytes(), 0);
    }

    #[test]
    fn open_with_downloads_and_conditional_persist_share_one_core() {
        let dir = tempfile::tempdir().unwrap();
        let paths = PlatformPaths::under(dir.path().to_path_buf());
        let secrets = Arc::new(MemSecrets::default());
        let sink: Arc<dyn EventSink> = Arc::new(RecordingSink::default());
        let dl = DownloadsManager::open_deferred(
            &paths.data_dir.join("downloads-state"),
            paths.downloads_dir.clone(),
            None,
            sink.clone(),
            None,
        );
        let core = AppCore::open_with_downloads(paths.clone(), ArcSecretStore::new(secrets), sink, dl.clone()).unwrap();
        assert!(Arc::ptr_eq(&core.downloads, &dl));
        assert_eq!(core.secrets_place(), Place::File);
        assert!(!core.persist_if(|_| false).unwrap());
        assert!(!core.persist_now_if(|_| false).unwrap());
        assert!(core
            .persist_now_if(|d| {
                d.settings.language = "fr-FR".into();
                true
            })
            .unwrap());
        core.flush().unwrap();
        assert_eq!(core.settings().language, "fr-FR");
    }

    #[test]
    fn fallback_absolute_episode_counts_regular_episodes_and_skips_specials() {
        let ep = |season: u32, episode: u32| Video {
            id: format!("tt0000100:{season}:{episode}"),
            title: format!("Ep {episode}"),
            season,
            episode,
            ..Default::default()
        };
        let videos = vec![ep(0, 1), ep(1, 1), ep(1, 2), ep(1, 3), ep(2, 1), ep(2, 2)];
        assert_eq!(fallback_absolute_episode(&videos, "tt0000100:1:2"), vec![2]);
        assert_eq!(fallback_absolute_episode(&videos, "tt0000100:2:1"), vec![4]);
        assert_eq!(fallback_absolute_episode(&videos, "tt0000100:2:2"), vec![5]);
        assert!(fallback_absolute_episode(&videos, "tt0000100:0:1").is_empty());
        // Missing Season 1 refuses to fabricate an absolute number.
        let no_s1 = vec![ep(2, 1), ep(2, 2)];
        assert!(fallback_absolute_episode(&no_s1, "tt0000100:2:1").is_empty());
    }

    #[tokio::test]
    async fn collect_streams_records_timeouts_into_circuit_breaker() {
        use polar_addon::{CircuitStateKind, HealthConfig, ManifestResource};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hang_base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let mut held = Vec::new();
            loop {
                let Ok((sock, _)) = listener.accept().await else { return };
                held.push(sock);
            }
        });

        let client = AddonClient::with_health_config(
            polar_addon::shared_http_client(),
            HealthConfig {
                failure_threshold: 2,
                default_timeout: Duration::from_millis(80),
                base_cooldown: Duration::from_secs(30),
                ..HealthConfig::default()
            },
        );
        let addon = InstalledAddon {
            manifest_url: format!("{hang_base}/manifest.json"),
            manifest: Manifest {
                id: "org.example.hanging".into(),
                version: "1.0.0".into(),
                name: "Hanging".into(),
                description: None,
                logo: None,
                resources: vec![ManifestResource::Name("stream".into())],
                types: vec!["movie".into()],
                catalogs: Vec::new(),
                id_prefixes: Some(vec!["tt".into()]),
                behavior_hints: None,
            },
            disabled: false,
        };
        let ids = vec!["tt0000001".to_owned()];
        let filter = StreamFilter::default();

        let _ = collect_streams(&client, std::slice::from_ref(&addon), "movie", &ids, None, &filter, |_| {}).await;
        let _ = collect_streams(&client, std::slice::from_ref(&addon), "movie", &ids, None, &filter, |_| {}).await;
        assert_eq!(client.health().circuit_state(&hang_base), CircuitStateKind::Open);

        let t0 = std::time::Instant::now();
        let res = collect_streams(&client, &[addon], "movie", &ids, None, &filter, |_| {}).await;
        assert_eq!(res.failed, vec!["Hanging".to_string()]);
        assert!(t0.elapsed() < Duration::from_millis(40), "open circuit should fail fast, took {:?}", t0.elapsed());
    }

    #[tokio::test]
    async fn collect_streams_serves_cached_fast_lane_and_clears_addon_circuits() {
        use polar_addon::ManifestResource;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    let body = r#"{"streams":[{"url":"https://cdn.example.invalid/ep1.mkv","title":"Silver.Harbor.S01E01.1080p.WEB"}]}"#;
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nCache-Control: max-age=180\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(reply.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        let client = AddonClient::new();
        let addon = InstalledAddon {
            manifest_url: format!("{base}/manifest.json"),
            manifest: Manifest {
                id: "org.example.addona".into(),
                version: "1.0.0".into(),
                name: "AddonA".into(),
                description: None,
                logo: None,
                resources: vec![ManifestResource::Name("stream".into())],
                types: vec!["series".into()],
                catalogs: Vec::new(),
                id_prefixes: Some(Vec::new()),
                behavior_hints: None,
            },
            disabled: false,
        };
        let ids = vec!["tt0000001:1:1".to_owned()];
        let filter = StreamFilter::default();

        // Warm cache on first fetch.
        let r1 = collect_streams(&client, std::slice::from_ref(&addon), "series", &ids, None, &filter, |_| {}).await;
        assert_eq!(r1.streams.len(), 1);

        // Second fetch hits cache fast lane with zero network wait.
        let t_hit = std::time::Instant::now();
        let r2 = collect_streams(&client, &[addon], "series", &ids, None, &filter, |_| {}).await;
        assert_eq!(r2.streams.len(), 1);
        assert!(t_hit.elapsed() < Duration::from_millis(20), "cache hit took {:?}", t_hit.elapsed());
    }

    #[test]
    fn open_survives_unavailable_downloads_dir() {
        let root = tempfile::tempdir().unwrap();
        let blocker = root.path().join("disconnected-drive");
        std::fs::write(&blocker, b"not a directory").unwrap();
        let paths = PlatformPaths::new(root.path().join("data"), root.path().join("cache"), blocker.join("Movies"));
        let core = AppCore::open(paths.clone(), ArcSecretStore::unavailable(), Arc::new(crate::NoopEventSink))
            .expect("startup should succeed even when downloads_dir cannot be created");
        assert_eq!(core.downloads.dir(), blocker.join("Movies"));
    }

    #[test]
    fn redacted_diagnostics_report_redacts_storage_problem_paths() {
        let root = tempfile::tempdir().unwrap();
        let paths = PlatformPaths::under(root.path().to_path_buf());
        // Making `polarity.json` a directory triggers an unreadable `storage_problem()` containing the local path.
        std::fs::create_dir_all(paths.data_dir.join("polarity.json")).unwrap();
        let core = AppCore::open(paths.clone(), ArcSecretStore::unavailable(), Arc::new(crate::NoopEventSink)).unwrap();
        assert!(core.storage_problem().is_some());
        let report = core.redacted_diagnostics_report();
        assert!(
            !report.contains(&paths.data_dir.to_string_lossy().to_string()),
            "storage_problem path leaked in report: {report}"
        );
        assert!(report.contains("Storage: [redacted-path]"), "expected redacted path in report: {report}");
        let _ = core.pictures();
    }

    #[tokio::test]
    async fn ratings_respects_provider_flags_and_short_circuits_when_all_disabled() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf).await;
                let body = r#"{"Response":"True","imdbRating":"8.6","Metascore":"84"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let paths = PlatformPaths::under(dir.path().to_path_buf());
        let core =
            AppCore::open(paths, ArcSecretStore::new(Arc::new(MemSecrets::default())), Arc::new(crate::NoopEventSink))
                .unwrap();
        *core.ratings.base_override.locked() = Some(base);

        // 1. All provider flags false -> must short-circuit with 0 HTTP hits.
        let mut s = core.settings();
        s.ratings_enabled = true;
        s.omdb_key = Some("omdb_test_key".into());
        s.ratings_providers = crate::store::RatingsProviders {
            imdb: false,
            tmdb: false,
            rotten_tomatoes: false,
            metacritic: false,
            trakt: false,
            letterboxd: false,
            audience: false,
            mal: false,
        };
        core.update_settings(s.clone()).unwrap();
        let none = core.ratings("tt0000123", "movie").await;
        assert!(none.imdb.is_none() && none.metacritic.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // 2. Enable only metacritic -> fetches, keeps metacritic, filters out imdb + imdb link.
        s.ratings_providers.metacritic = true;
        core.update_settings(s).unwrap();
        let filtered = core.ratings("tt0000123", "movie").await;
        assert_eq!(filtered.metacritic, Some(84));
        assert_eq!(filtered.imdb, None);
        assert!(!filtered.links.contains_key("imdb"));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
}
