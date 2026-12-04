//! Unified Tauri-free [`AppCore`] shared by Polarity's native Apple apps and desktop/mobile shells.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use futures::future::join_all;
use polar_addon::offered::Offered;
use polar_addon::probe::{self, Readiness};
use polar_addon::{rank_asked, AddonClient, Asked, Manifest, Meta, MetaPreview, RankedStream, Subtitle, WantedEpisode};
use polar_anime::{AniSkip, AnimeCatalog, AnimeLists, Fillers};
use polar_index::{IndexError, Indexer, PersonHit, SmartSearch};
use polar_library::keychain::Chunked;
use polar_library::moved;
use polar_library::saver::{write_atomic, Saver};
use polar_library::vault::{Place, Secrets, Vault};
use polar_library::{LibraryItem, Progress};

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
const ADDON_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_SECRET_ENTRY: usize = 1 << 20;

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

#[derive(Debug, Clone, Default)]
pub struct SearchResults {
    pub movies: Vec<MetaPreview>,
    pub series: Vec<MetaPreview>,
    pub people: Vec<PersonHit>,
}

#[derive(Debug, Clone, Default)]
pub struct StreamsResult {
    pub streams: Vec<RankedStream>,
    pub asked: Vec<String>,
    pub failed: Vec<String>,
    pub hidden: u32,
}

#[derive(Debug, Clone)]
pub struct SubtitleOption {
    pub addon: String,
    pub id: String,
    pub lang: String,
    pub url: String,
}

pub struct AppCore {
    pub paths: PlatformPaths,
    pub indexer: RwLock<Arc<Indexer>>,
    pub addons: AddonClient,
    pub subtitle_urls: Offered,
    pub store: Arc<Mutex<Store>>,
    pub saver: Saver,
    pub vault: Arc<Mutex<Vault<ArcSecretStore>>>,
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
        std::fs::create_dir_all(&paths.data_dir).map_err(|e| AppError::Storage(e.to_string()))?;
        std::fs::create_dir_all(&paths.cache_dir).map_err(|e| AppError::Storage(e.to_string()))?;
        std::fs::create_dir_all(&paths.downloads_dir).map_err(|e| AppError::Storage(e.to_string()))?;

        let (data_path, _) =
            moved::take_over_or_keep(&paths.data_dir.join("polar.json"), &paths.data_dir.join("polarity.json"));
        let mut store = Store::load(data_path);
        let account = AccountState::open(&paths.data_dir, secrets.clone());
        let playlists = PlaylistsStore::open(&paths.data_dir);
        let downloads = DownloadsManager::open(&paths.data_dir, paths.downloads_dir.clone(), events.clone());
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
        store.data.fill_secrets(&loaded_secrets);

        let initial_index_cfg = store.data.settings.index_config();
        let store = Arc::new(Mutex::new(store));
        let vault = Arc::new(Mutex::new(vault));
        let saver = spawn_saver(store.clone(), vault.clone(), vault_lock.clone());

        let http = polar_addon::shared_http_client();
        let indexer = Indexer::with_client(initial_index_cfg, http.clone());
        let cache = paths.cache_dir.clone();

        Ok(Arc::new(Self {
            paths,
            indexer: RwLock::new(Arc::new(indexer)),
            addons: AddonClient::with_client(http.clone()),
            subtitle_urls: Offered::default(),
            store,
            saver,
            vault,
            seekr: Seekr::with_client(http.clone()),
            introdb: IntroDb::with_client(http.clone()),
            ratings: RatingsClient::with_client(http.clone()),
            fillers: Fillers::with_client(cache.clone(), http.clone()),
            anime_lists: AnimeLists::with_client(cache.clone(), http.clone()),
            anime_catalog: AnimeCatalog::with_client(cache.clone(), http.clone()),
            aniskip: AniSkip::with_client(http.clone()),
            smart_search: SmartSearch::with_client(cache, http.clone()),
            account,
            playlists,
            downloads,
            party: PartyService::new(),
            trackers: TrackerManager::new(tracker_secrets, http),
            events,
        }))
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
        self.vault.locked().place()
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
        self.change(f, false)
    }

    pub fn persist_now(&self, f: impl FnOnce(&mut Data)) -> Result<(), AppError> {
        self.change(f, true)
    }

    fn change(&self, f: impl FnOnce(&mut Data), immediate: bool) -> Result<(), AppError> {
        let problem = {
            let mut store = self.store.locked();
            f(&mut store.data);
            store.problem().map(str::to_owned)
        };
        if let Some(problem) = problem {
            return Err(AppError::Storage(format!("could not save: not saved: {problem}")));
        }
        if immediate {
            self.saver.mark_now();
        } else {
            self.saver.mark();
        }
        match self.saver.error() {
            Some(e) => Err(AppError::Storage(format!("could not save: {e}"))),
            None => Ok(()),
        }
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
            } else if let Some((min_idx, min_p)) =
                best_prog.iter().enumerate().min_by_key(|(_, x)| x.updated_at)
            {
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
        Ok(SearchResults {
            movies: movies.unwrap_or_default(),
            series: series.unwrap_or_default(),
            people: people.unwrap_or_default(),
        })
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
        let addon = self
            .enabled_addons()
            .into_iter()
            .find(|a| a.manifest.serves("meta", kind, id))
            .ok_or_else(|| AppError::Unsupported(format!("no add-on describes {id}")))?;
        Ok(self.addons.meta(AddonClient::base_url(&addon.manifest_url), kind, id).await?)
    }

    pub async fn ratings(&self, imdb_id: &str, kind: &str) -> Ratings {
        let (enabled, mdblist, omdb) = {
            let store = self.store.locked();
            let s = &store.data.settings;
            (s.ratings_enabled, s.mdblist_key.clone(), s.omdb_key.clone())
        };
        if !enabled {
            return Ratings::default();
        }
        self.ratings.get(imdb_id, kind, mdblist.as_deref(), omdb.as_deref()).await
    }

    pub async fn trailer(&self, imdb_id: &str) -> Option<Trailer> {
        trailers::imdb_trailer(imdb_id).await
    }

    // --- Streams, Subtitles, Skip Segments, Seek Previews & Probing ---

    pub async fn streams(&self, kind: &str, video_id: &str) -> StreamsResult {
        let filter = self.store.locked().data.settings.stream_filter(kind);
        let jobs: Vec<InstalledAddon> =
            self.enabled_addons().into_iter().filter(|a| a.manifest.serves("stream", kind, video_id)).collect();
        let answers = join_all(jobs.iter().map(|a| async move {
            let fetch = self.addons.streams(AddonClient::base_url(&a.manifest_url), kind, video_id);
            (a, tokio::time::timeout(ADDON_TIMEOUT, fetch).await)
        }))
        .await;

        let mut all = Vec::new();
        let mut failed = Vec::new();
        for (a, answer) in answers {
            match answer {
                Ok(Ok(streams)) => all.extend(streams.into_iter().map(|stream| Asked {
                    addon: a.manifest.name.clone(),
                    request: Some(video_id.to_owned()),
                    stream,
                })),
                _ => failed.push(a.manifest.name.clone()),
            }
        }
        let wanted = WantedEpisode::from_ids([video_id], &[]);
        let (ranked, hidden) = rank_asked(all, &filter, wanted.as_ref());
        StreamsResult {
            streams: ranked,
            asked: jobs.into_iter().map(|a| a.manifest.name).collect(),
            failed,
            hidden: hidden as u32,
        }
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
        let jobs: Vec<InstalledAddon> =
            self.enabled_addons().into_iter().filter(|a| a.manifest.serves("subtitles", kind, video_id)).collect();
        let file = polar_addon::VideoFile::default();
        let answers = join_all(jobs.iter().map(|a| {
            let file = &file;
            async move {
                let fetch = self.addons.subtitles(AddonClient::base_url(&a.manifest_url), kind, video_id, file);
                (a.manifest.name.clone(), tokio::time::timeout(ADDON_TIMEOUT, fetch).await)
            }
        }))
        .await;

        let mut out = Vec::new();
        for (addon_name, answer) in answers {
            if let Ok(Ok(subs)) = answer {
                for Subtitle { id, url, lang } in subs {
                    if polar_player::allow::is_web_url(&url) {
                        self.subtitle_urls.offer([url.as_str()]);
                        out.push(SubtitleOption { addon: addon_name.clone(), id, lang, url });
                    }
                }
            }
        }
        out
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

    pub fn playlist_rename(&self, id: &str, name: &str) -> Result<bool, AppError> {
        let changed = self.playlists.rename(&self.active_space_id(), id, name)?;
        if changed {
            self.events.emit(AppEvent::PlaylistsChanged);
        }
        Ok(changed)
    }

    pub fn playlist_delete(&self, id: &str) -> Result<bool, AppError> {
        let changed = self.playlists.delete(&self.active_space_id(), id)?;
        if changed {
            self.events.emit(AppEvent::PlaylistsChanged);
        }
        Ok(changed)
    }

    pub fn playlist_add_item(&self, id: &str, item: PlaylistItem) -> Result<bool, AppError> {
        let changed = self.playlists.add_item(&self.active_space_id(), id, item)?;
        if changed {
            self.events.emit(AppEvent::PlaylistsChanged);
        }
        Ok(changed)
    }

    pub fn playlist_remove_item(&self, id: &str, item_id: &str) -> Result<bool, AppError> {
        let changed = self.playlists.remove_item(&self.active_space_id(), id, item_id)?;
        if changed {
            self.events.emit(AppEvent::PlaylistsChanged);
        }
        Ok(changed)
    }

    pub fn playlist_move_item(&self, id: &str, from: usize, to: usize) -> Result<bool, AppError> {
        let changed = self.playlists.move_item(&self.active_space_id(), id, from, to)?;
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

    // --- Offline Downloads ---

    pub fn downloads(&self) -> Vec<DownloadItem> {
        self.downloads.list()
    }

    pub fn download_for_video(&self, video_id: &str) -> Option<DownloadItem> {
        self.downloads.get(video_id)
    }

    pub fn download_start(&self, req: StartDownloadRequest) -> Result<DownloadItem, AppError> {
        self.downloads.start(req)
    }

    pub fn download_pause(&self, video_id: &str) {
        self.downloads.pause(video_id);
    }

    pub fn download_resume(&self, video_id: &str) {
        self.downloads.resume(video_id);
    }

    pub fn download_delete(&self, video_id: &str) -> bool {
        self.downloads.delete(video_id)
    }

    pub fn downloads_storage(&self) -> DownloadsStorageInfo {
        self.downloads.storage_info()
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
        let manifest = self.addons.manifest(url).await?;
        let installed = InstalledAddon { manifest_url: url.to_owned(), manifest, disabled: false };
        self.persist_now(|data| {
            if let Some(existing) = data.addons.iter_mut().find(|a| a.manifest_url == installed.manifest_url) {
                *existing = installed.clone();
            } else {
                data.addons.push(installed.clone());
            }
        })?;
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
            self.events.emit(AppEvent::AddonsChanged);
        }
        Ok(found)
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
            let idx = Indexer::with_client(new_cfg, polar_addon::shared_http_client());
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
    /// untouched) and returns the approximate number of bytes reclaimed.
    pub fn clear_cache(&self) -> u64 {
        let before = self.cache_size_bytes();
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
        let info = crate::core_info();
        let acct = self.account_status();
        let dl = self.downloads_storage();
        let cache_bytes = self.cache_size_bytes();
        let (library_count, watching_count, history_count, addons_count) = {
            let store = self.store.locked();
            let watched_frac = store.data.settings.watched_fraction();
            let (lib, cw, hist) = store
                .data
                .space()
                .map(|s| (s.library.len(), s.continue_watching(watched_frac).len(), s.watch_history(watched_frac).len()))
                .unwrap_or((0, 0, 0));
            (lib, cw, hist, store.data.addons.len())
        };
        let playlists_count = self.playlists.count(&self.active_space_id());
        let trackers_linked: Vec<&str> =
            self.trackers_status().into_iter().filter(|t| t.linked).map(|t| t.service.display_name()).collect();
        let secrets_place = match self.secrets_place() {
            Place::Keychain => "Keychain",
            Place::File => "File",
            Place::Unreadable => "Unreadable",
        };
        let storage_status = self.storage_problem().unwrap_or_else(|| "OK".into());
        let party_status = if self.party_state().is_some() { "Active" } else { "Idle" };

        [
            format!("Polarity {}", info.version),
            format!("Platform: {}/{}", info.target_os, info.target_arch),
            format!("Index: {}", self.index_source()),
            format!("Secrets Vault: {secrets_place}"),
            format!("Storage: {storage_status}"),
            format!("Account Signed In: {}", if acct.signed_in { "Yes" } else { "No" }),
            format!("Profiles: {}", acct.profiles.len()),
            format!(
                "Library: {library_count} saved · {watching_count} watching · {history_count} history · {playlists_count} playlists"
            ),
            format!("Installed Add-ons: {addons_count} (URLs redacted)"),
            format!(
                "Linked Trackers: {}",
                if trackers_linked.is_empty() { "None".to_owned() } else { trackers_linked.join(", ") }
            ),
            format!("Watch Party: {party_status}"),
            format!(
                "Downloads: {} ready · {} active · {} bytes",
                dl.completed_count, dl.active_count, dl.used_bytes
            ),
            format!("Cache: {cache_bytes} bytes"),
        ]
        .join("\n")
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

fn spawn_saver(
    store: Arc<Mutex<Store>>,
    vault: Arc<Mutex<Vault<ArcSecretStore>>>,
    vault_lock: Arc<Mutex<()>>,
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
            match v.sync_secrets(secrets) {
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
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use polar_library::keychain::{SecretStore, StoreError};

    use super::*;

    #[derive(Default)]
    struct MemSecrets(Mutex<HashMap<String, Vec<u8>>>);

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
}
