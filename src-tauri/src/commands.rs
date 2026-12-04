//! The IPC surface the UI talks to. Every command is async and never blocks
//! the UI thread; shared orchestration lives in [`polar_app`].

use std::sync::Arc;
use std::time::Duration;

use polar_addon::{Manifest, Meta, MetaPreview, Stream, WantedEpisode};
use polar_app::anime as app_anime;
use polar_app::core::{
    collect_streams, fetch_subtitles, filter_ratings, search_combined, SearchResults, StreamsResult, SubtitleOption,
};
use polar_index::Indexer;
use polar_library::AnimeLink;
use serde::Serialize;
use tauri::State;

use crate::downloads::Downloads;
use crate::locks::{Locked, ReadWrite};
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

#[tauri::command]
pub async fn smart_search(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<SmartSearchResponse> {
    let out = state.smart_search.search_detailed(&query, limit.unwrap_or(36).clamp(1, 60)).await;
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

#[tauri::command]
pub async fn search(state: State<'_, AppState>, query: String) -> Result<SearchResults> {
    Ok(search_combined(&state.indexer(), &state.smart_search, &query).await?)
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
    if id.starts_with("tt") {
        return Ok(indexer.meta(&ty, &id).await?);
    }
    if let Some(res) = app_anime::resolve_anime_meta(&indexer, &state.anime_lists, &state.anime_catalog, &ty, &id).await
    {
        return Ok(res?);
    }
    let addon = active(&state)
        .into_iter()
        .find(|a| a.manifest.serves("meta", &ty, &id))
        .ok_or_else(|| CmdError::Unsupported(format!("no addon provides metadata for {id}")))?;
    Ok(state.addons.meta(&addon.manifest_url, &ty, &id).await?)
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
    let mut ids = vec![video_id];
    ids.extend(alt_ids.unwrap_or_default());
    let names = season_names.unwrap_or_default();
    let wanted = WantedEpisode::from_ids(ids.iter().map(String::as_str), &absolute.unwrap_or_default())
        .map(|w| w.with_names(names.iter().map(String::as_str)));
    let active_addons = active(&state);
    let filter = state.store.locked().data.settings.stream_filter(&ty);
    Ok(collect_streams(&state.addons, &active_addons, &ty, &ids, wanted.as_ref(), &filter, |p| {
        let _ = partial.send(p);
    })
    .await)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Playable {
    Url { url: String },
    Torrent {},
    External { url: String },
    Unsupported { reason: String },
}

#[tauri::command(async)]
pub fn resolve_stream(stream: Stream) -> Result<Playable> {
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

fn active(state: &State<'_, AppState>) -> Vec<InstalledAddon> {
    state.store.locked().data.addons.iter().filter(|a| !a.disabled).cloned().collect()
}

#[tauri::command(async)]
pub fn addons_list(state: State<'_, AppState>) -> Vec<InstalledAddon> {
    state.store.locked().data.addons.clone()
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
    state.persist_now(|d| {
        if let Some(a) = d.addons.iter_mut().find(|a| a.manifest.id == id) {
            a.disabled = !enabled;
        }
    })
}

#[tauri::command(async)]
pub fn addon_reorder(state: State<'_, AppState>, ids: Vec<String>) -> Result<()> {
    state.persist_now(|d| {
        d.addons.sort_by_key(|a| ids.iter().position(|id| *id == a.manifest.id).unwrap_or(usize::MAX));
    })
}

#[tauri::command(async)]
pub fn addon_remove(state: State<'_, AppState>, id: String) -> Result<()> {
    state.persist_now(|d| d.addons.retain(|a| a.manifest.id != id))
}

// --- Library & progress --------------------------------------------------

#[tauri::command(async)]
pub fn library_list(state: State<'_, AppState>) -> Vec<LibraryItem> {
    state.store.locked().data.space().map(|s| s.library_list()).unwrap_or_default()
}

#[tauri::command(async)]
pub fn library_toggle(state: State<'_, AppState>, item: MetaPreview) -> Result<bool> {
    let item =
        LibraryItem { id: item.id, ty: item.ty, name: item.name, poster: item.poster, added_at: 0, updated_at: 0 };
    let mut added = false;
    state.persist_now(|d| added = d.space_mut().library_toggle(item, now()))?;
    Ok(added)
}

#[tauri::command(async)]
pub fn progress_for(state: State<'_, AppState>, meta_id: String) -> Vec<Progress> {
    state.store.locked().data.space().map(|s| s.progress_for(&meta_id)).unwrap_or_default()
}

#[tauri::command(async)]
pub fn progress_save(state: State<'_, AppState>, progress: Progress) -> Result<()> {
    state.persist(|d| d.space_mut().progress_save(vec![progress], now()))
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
    let store = state.store.locked();
    let watched = store.data.settings.watched_fraction();
    store.data.space().map(|s| s.continue_watching(watched)).unwrap_or_default()
}

#[tauri::command(async)]
pub fn watch_history(state: State<'_, AppState>) -> Vec<Progress> {
    let store = state.store.locked();
    let watched = store.data.settings.watched_fraction();
    store.data.space().map(|s| s.watch_history(watched)).unwrap_or_default()
}

#[tauri::command]
pub async fn link_anime(state: State<'_, AppState>, mut link: AnimeLink) -> Result<bool> {
    if !link.is_valid() {
        return Err(CmdError::Unsupported(format!("not a title id Polarity keys by: {}", link.canonical)));
    }
    let already_same = state
        .store
        .locked()
        .data
        .space()
        .is_some_and(|s| s.links.get(&link.anilist).is_some_and(|old| old.same_target(&link)));
    if already_same {
        return Ok(false);
    }
    let listed = state.anime_lists.find(&polar_anime::AnimeKey::Anilist(link.anilist)).await.and_then(|m| m.imdb_id);
    let skip = state.store.locked().data.space().is_some_and(|s| {
        s.links.get(&link.anilist).is_some_and(|old| old.same_target(&link)) || !s.needs_link(&link, listed.as_deref())
    });
    if skip {
        return Ok(false);
    }
    link.updated_at = now();
    let mut changed = false;
    state.persist(|d| changed = d.space_mut().link_anime(link))?;
    Ok(changed)
}

#[tauri::command]
pub async fn unlink_anime(state: State<'_, AppState>, anilist: u32) -> Result<bool> {
    let mut changed = false;
    state.persist(|d| changed = d.space_mut().unlink_anime(anilist, now()))?;
    Ok(changed)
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
    state.store.locked().problem().map(str::to_owned).or_else(|| downloads.problem().map(str::to_owned))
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
    SettingsView { settings: state.store.locked().data.settings.clone(), metadata_source: state.indexer().source() }
}

#[tauri::command(async)]
pub fn settings_set(state: State<'_, AppState>, mut settings: Settings) -> Result<SettingsView> {
    settings.bound_custom_themes();
    let rebuild = {
        let prev = &state.store.locked().data.settings;
        prev.tmdb_key != settings.tmdb_key
            || prev.tmdb_enabled != settings.tmdb_enabled
            || prev.language != settings.language
            || prev.tmdb_modules != settings.tmdb_modules
    };
    if rebuild {
        *state.indexer.writing() = Arc::new(Indexer::new(settings.index_config()));
    }
    let next = settings.clone();
    state.persist_now(|d| d.settings = next)?;
    Ok(SettingsView { settings, metadata_source: state.indexer().source() })
}

#[tauri::command]
pub fn settings_defaults() -> Settings {
    Settings::default()
}

#[tauri::command(async)]
pub fn settings_reset(state: State<'_, AppState>) -> Result<SettingsView> {
    let current = state.store.locked().data.settings.clone();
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
    match state.pictures.fetch(&url).await {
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
        let s = &state.store.locked().data.settings;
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
        let s = &state.store.locked().data.settings;
        let key = |k: &Option<String>| {
            k.as_deref().map(str::trim).filter(|k| s.ratings_enabled && !k.is_empty()).map(str::to_owned)
        };
        (key(&s.mdblist_key), key(&s.omdb_key), s.ratings_providers.clone())
    };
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
    Ok(CacheInfo {
        path,
        bytes: state.fillers.size().await
            + state.anime_lists.size().await
            + state.anime_catalog.size().await
            + state.smart_search.size().await,
    })
}

#[tauri::command]
pub async fn anime_cache_clear(state: State<'_, AppState>) -> Result<()> {
    state.fillers.clear().await;
    state.anime_lists.clear().await;
    state.anime_catalog.clear().await;
    state.smart_search.clear().await;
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

#[tauri::command]
pub async fn anime_browse(
    state: State<'_, AppState>,
    query: polar_anime::AnimeBrowseQuery,
) -> Result<polar_anime::AnimeBrowsePage> {
    Ok(app_anime::anime_browse(
        &state.indexer(),
        &state.anime_lists,
        &state.anime_catalog,
        &query,
        Some(&state.smart_search),
    )
    .await?)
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

#[tauri::command(async)]
pub fn open_external(app: tauri::AppHandle, url: String) -> Result<()> {
    use tauri_plugin_opener::OpenerExt;
    if !url.starts_with("https://") {
        return Err(CmdError::Unsupported("only https links can be opened".into()));
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| CmdError::Other(e.to_string()))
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
    use polar_addon::{prepare_asked, Asked};
    use polar_app::core::{summarize_streams, PreparedAnswer};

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
        let prepared: Vec<Option<PreparedAnswer>> = jobs
            .iter()
            .zip(slots)
            .map(|((a, id), slot)| {
                slot.as_ref().map(|ans| {
                    ans.as_ref().map(|streams| {
                        let asked = streams.iter().cloned().map(|stream| Asked {
                            addon: a.manifest.name.clone(),
                            request: Some(id.clone()),
                            stream,
                        });
                        prepare_asked(asked, None)
                    })
                })
            })
            .collect();
        summarize_streams(jobs, &prepared, &Settings::default().stream_filter("movie"), &["tt0000000".into()])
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
}
