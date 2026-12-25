//! UniFFI v1 [`PolarClient`] backed by [`polar_app::AppCore`] with foreign Keychain and event
//! callbacks for the native iOS, iPadOS, and tvOS SwiftUI apps (`PolarKit`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

/// Stack size for `polar-ffi` Tokio worker and blocking threads (4 MiB).
///
/// Swift Concurrency's cooperative thread pool on iOS/tvOS uses 512 KiB stacks, which
/// overflows when UniFFI polls deep `reqwest`/`hyper_rustls`/`polar_index` futures directly
/// on the calling Swift thread (especially in unoptimized simulator/debug builds). Offloading
/// async work onto this runtime keeps Swift's cooperative stack to a tiny `JoinHandle` poll.
const FFI_WORKER_STACK_SIZE: usize = 4 * 1024 * 1024;

/// Process-wide Tokio runtime backing both synchronous FFI calls that spawn background tasks
/// (such as `download_start` and `download_resume`) and all async [`PolarClient`] methods.
/// Using a `OnceLock` ensures we never drop a Tokio runtime inside an async context.
fn ffi_runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        let workers = std::thread::available_parallelism().map(|n| n.get().clamp(2, 4)).unwrap_or(2);
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(workers)
            .thread_stack_size(FFI_WORKER_STACK_SIZE)
            .thread_name("polar-ffi-rt")
            .enable_all()
            .build()
            .expect("polar-ffi Tokio runtime")
    })
}

/// Boxes `f()` out-of-line on the worker thread so its state machine is neither embedded in
/// the spawned wrapper future nor allocated on the caller's (Swift cooperative) stack frame.
#[inline(never)]
fn box_future<F, Fut>(f: F) -> std::pin::Pin<Box<Fut>>
where
    F: FnOnce() -> Fut,
{
    Box::pin(f())
}

/// Executes an async closure on [`ffi_runtime`] (4 MiB worker stack) instead of the caller's
/// thread. Dropping the returned future aborts the spawned task to preserve cancellation
/// semantics; panics are re-unwound on the awaiting side.
async fn on_ffi_runtime<F, Fut, T>(f: F) -> T
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);
    impl<T> Drop for AbortOnDrop<T> {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    impl<T> std::future::Future for AbortOnDrop<T> {
        type Output = Result<T, tokio::task::JoinError>;
        fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Self::Output> {
            std::pin::Pin::new(&mut self.0).poll(cx)
        }
    }

    let handle = AbortOnDrop(ffi_runtime().spawn(async move {
        let fut = box_future(f);
        fut.await
    }));
    match handle.await {
        Ok(value) => value,
        Err(err) if err.is_panic() => std::panic::resume_unwind(err.into_panic()),
        Err(err) => panic!("polar-ffi runtime task failed: {err}"),
    }
}

use polar_account::{AvatarGroup, Profile, SecretsSyncState, AVATARS};
use polar_addon::probe::{ProbeEvent, Readiness};
use polar_anime::{AnimeBrowseQuery, AnimeItem, AnimeRichDetails};
use polar_app::account::{AccountStatus, TvClaimOutcome};
use polar_app::calendar::CalendarEpisode;
use polar_app::catalog::{self, CardShape as AppCardShape, ShelfKind as AppShelfKind};
use polar_app::downloads::{DownloadItem, DownloadState, DownloadsStorageInfo, StartDownloadRequest};
use polar_app::locks::Locked;
use polar_app::platform::{AppEvent, ArcSecretStore, EventSink, PlatformPaths, SecretStore, StoreError};
use polar_app::playback::{self, DeviceForm, DeviceProfile, MatchContext, UpNextKind as AppUpNextKind};
use polar_app::playlists::{Playlist, PlaylistItem};
use polar_app::{AppCore, AppError};
use polar_library::export::{Export, ExportPlaylist, ExportPlaylistItem};
use polar_library::vault::Place;
use polar_library::LibraryItem;

use crate::map_vec;

use crate::model::{Card, Header, Resume, Source, Title};
use crate::social::{
    self, FriendItem, FriendRequestOutcome, FriendSettingsInfo, ImmediateNotificationInfo, PartyEngineState,
    PartyExitInfo, PartyFollowerAction, PartyFollowerStep, PartyMediaInfo, PartyOutboundFrames, PartySnapshot,
    PartySocketInfo, PartyStartResult, PlannedNotificationInfo, ScrobbleInput, TrackerClientConfig,
    TrackerDeviceCodeInfo, TrackerDevicePollState, TrackerImportResult, TrackerKind, TrackerOAuthInfo,
    TrackerStatusInfo,
};
use crate::CoreError;

impl From<AppError> for CoreError {
    fn from(e: AppError) -> Self {
        match e {
            AppError::Network(message) | AppError::Source(message) => Self::Network { message },
            AppError::NotFound => Self::NotFound,
            AppError::Unsupported(message) | AppError::Invalid(message) => Self::Unsupported { message },
            AppError::Storage(message) => Self::Storage { message },
        }
    }
}

/// Errors reported by a native host's [`KeychainStore`] implementation (e.g. Swift `Security.framework`).
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum KeychainError {
    #[error("keychain unavailable: {message}")]
    Unavailable { message: String },
    #[error("keychain failed: {message}")]
    Failed { message: String },
}

/// Native OS keychain bridge implemented by the Swift (or Kotlin) host and passed into [`PolarClient`].
#[uniffi::export(with_foreign)]
pub trait KeychainStore: Send + Sync {
    fn get(&self, name: String) -> Result<Option<Vec<u8>>, KeychainError>;
    fn set(&self, name: String, value: Vec<u8>) -> Result<(), KeychainError>;
    fn delete(&self, name: String) -> Result<(), KeychainError>;
}

impl From<KeychainError> for StoreError {
    fn from(e: KeychainError) -> Self {
        match e {
            KeychainError::Unavailable { message } => Self::Unavailable(message),
            KeychainError::Failed { message } => Self::Failed(message),
        }
    }
}

struct ForeignSecretStore(Arc<dyn KeychainStore>);

impl SecretStore for ForeignSecretStore {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self.0.get(name.to_owned())?)
    }
    fn set(&self, name: &str, value: &[u8]) -> Result<(), StoreError> {
        Ok(self.0.set(name.to_owned(), value.to_vec())?)
    }
    fn delete(&self, name: &str) -> Result<(), StoreError> {
        Ok(self.0.delete(name.to_owned())?)
    }
}

/// Events emitted asynchronously from [`PolarClient`] to the host UI.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ClientEvent {
    Probe { id: u32, stage: String, detail: String },
    LibraryChanged,
    ProgressChanged { meta_id: String },
    AddonsChanged,
    SettingsChanged,
    AccountChanged,
    PlaylistsChanged,
    DownloadsChanged,
    PartyChanged,
    TrackersChanged,
}

/// Callback interface implemented by the native host to observe [`ClientEvent`] updates.
#[uniffi::export(with_foreign)]
pub trait ClientEventSink: Send + Sync {
    fn on_event(&self, event: ClientEvent);
}

struct ForeignEventSink(Arc<dyn ClientEventSink>);

impl EventSink for ForeignEventSink {
    fn emit(&self, event: AppEvent) {
        let mapped = match event {
            AppEvent::Probe { id, event } => {
                let (stage, detail) = format_probe_event(&event);
                ClientEvent::Probe { id, stage, detail }
            }
            AppEvent::LibraryChanged => ClientEvent::LibraryChanged,
            AppEvent::ProgressChanged { meta_id } => ClientEvent::ProgressChanged { meta_id },
            AppEvent::AddonsChanged => ClientEvent::AddonsChanged,
            AppEvent::SettingsChanged => ClientEvent::SettingsChanged,
            AppEvent::AccountChanged => ClientEvent::AccountChanged,
            AppEvent::PlaylistsChanged => ClientEvent::PlaylistsChanged,
            AppEvent::DownloadsChanged => ClientEvent::DownloadsChanged,
            AppEvent::PartyChanged => ClientEvent::PartyChanged,
            AppEvent::TrackersChanged => ClientEvent::TrackersChanged,
        };
        self.0.on_event(mapped);
    }
}

fn format_probe_event(event: &ProbeEvent) -> (String, String) {
    match event {
        ProbeEvent::Request { host, attempt } => ("request".into(), format!("{host} (#{attempt})")),
        ProbeEvent::Redirect { to, status, .. } => ("redirect".into(), format!("{status} → {to}")),
        ProbeEvent::Response { host, status, content_type, container, .. } => {
            let ct = container.as_deref().or(content_type.as_deref()).unwrap_or("");
            ("response".into(), format!("{host} {status} {ct}").trim().to_owned())
        }
        ProbeEvent::Retry { after_ms } => ("retry".into(), format!("{after_ms} ms")),
        ProbeEvent::Unreachable { host, error, .. } => ("unreachable".into(), format!("{host}: {error}")),
        ProbeEvent::Skipped { reason } => ("skipped".into(), reason.clone()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ClientPaths {
    pub data_dir: String,
    pub cache_dir: String,
    pub downloads_dir: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SecretsPlace {
    Keychain,
    File,
    Unreadable,
}

impl From<Place> for SecretsPlace {
    fn from(p: Place) -> Self {
        map_enum!(p, Place => SecretsPlace { Keychain, File, Unreadable })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CardShape {
    Poster,
    Landscape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ShelfKind {
    Catalog,
    Because,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Shelf {
    pub key: String,
    pub kind: ShelfKind,
    pub content_type: String,
    pub catalog_id: String,
    pub genre: Option<String>,
    pub seed_id: Option<String>,
    pub title: String,
    pub shape: CardShape,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatalogInfo {
    pub id: String,
    pub kind: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PersonResult {
    pub id: u64,
    pub name: String,
    pub photo: Option<String>,
    pub known_for: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PersonRoleInfo {
    pub id: String,
    pub list: String,
    pub name: Option<String>,
    pub episodes: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PersonPageInfo {
    pub id: u64,
    pub name: String,
    pub photo: Option<String>,
    pub biography: Option<String>,
    pub born: Option<String>,
    pub died: Option<String>,
    pub birthplace: Option<String>,
    pub known_for: Option<String>,
    pub acting: Vec<Card>,
    pub directing: Vec<Card>,
    pub writing: Vec<Card>,
    pub roles: Vec<PersonRoleInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TitlePersonInfo {
    pub name: String,
    pub character: Option<String>,
    pub photo: Option<String>,
    pub tmdb_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TitleCollectionRef {
    pub id: u64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TitleExtraVideo {
    pub name: String,
    pub kind: String,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TitleRichInfo {
    pub title: Title,
    pub tagline: Option<String>,
    pub status: Option<String>,
    pub released: Option<String>,
    pub original_language: Option<String>,
    pub original_title: Option<String>,
    pub studios: Vec<String>,
    pub writers: Vec<String>,
    pub tmdb_id: Option<u64>,
    pub collection: Option<TitleCollectionRef>,
    pub people: Vec<TitlePersonInfo>,
    pub crew: Vec<TitlePersonInfo>,
    pub trailer_yt_id: Option<String>,
    pub extras: Vec<TitleExtraVideo>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EpisodeOrderOption {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub description: Option<String>,
    pub episode_count: u32,
    pub group_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EpisodeOrderGroupInfo {
    pub name: String,
    pub episodes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EpisodeOrderResult {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub groups: Vec<EpisodeOrderGroupInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AddonCatalogInfo {
    pub manifest_url: String,
    pub addon_name: String,
    pub kind: String,
    pub catalog_id: String,
    pub title: String,
    pub genres: Vec<String>,
    pub supports_skip: bool,
}

/// Presence-only summary of configured API keys in the Keychain vault (never exposes secret values).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct ConfiguredSecretsInfo {
    pub has_tmdb_key: bool,
    pub has_mdblist_key: bool,
    pub has_omdb_key: bool,
    pub has_seekr_key: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct LibraryImportSummary {
    pub library: u32,
    pub progress: u32,
    pub links: u32,
    pub playlists: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SearchResponse {
    pub movies: Vec<Card>,
    pub series: Vec<Card>,
    pub people: Vec<PersonResult>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TitleRatings {
    pub rotten_tomatoes: Option<u32>,
    pub audience: Option<u32>,
    pub metacritic: Option<u32>,
    pub letterboxd: Option<f64>,
    pub trakt: Option<u32>,
    pub imdb: Option<f64>,
    pub imdb_votes: Option<u64>,
    pub tmdb: Option<u32>,
    pub mal: Option<f64>,
    pub awards: Option<String>,
    pub rated: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrailerVideo {
    pub name: String,
    pub url: String,
    pub quality: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SkipSpan {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SkipSegments {
    pub intro: Option<SkipSpan>,
    pub recap: Option<SkipSpan>,
    pub outro: Option<SkipSpan>,
    pub post_credits: Option<SkipSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeekCue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub sheet: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeekPreviewTrack {
    pub cues: Vec<SeekCue>,
    pub source_duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SubtitleTrack {
    pub addon: String,
    pub id: String,
    pub lang: String,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StreamReadiness {
    Ready,
    Slow,
    NotReady,
    Unchecked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DeviceFormFactor {
    Phone,
    Tablet,
    Desktop,
    Tv,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DeviceCapabilities {
    pub screen: u16,
    pub prefer_screen: bool,
    pub hdr: Option<bool>,
    pub dolby_vision: Option<bool>,
    pub hevc: Option<bool>,
    pub av1: Option<bool>,
    pub form: DeviceFormFactor,
}

/// What the ranker read off a source's name and title, for the sources list's filters and badges.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SourceQualityInfo {
    /// Vertical resolution (2160, 1080, 720…), when the row names one.
    pub resolution: Option<u16>,
    pub hdr: bool,
    pub hdr10_plus: bool,
    pub dolby_vision: bool,
    pub codec: Option<String>,
    pub size_bytes: Option<u64>,
    /// CAM / telesync rips.
    pub low_quality_source: bool,
    /// Audio languages the row mentions (ISO 639-1, plus "multi").
    pub languages: Vec<String>,
    /// Release details worth filtering on: "Remux", "Atmos", "HDR10+", "10-bit"…
    pub tags: Vec<String>,
    /// The release group or origin named in the row.
    pub source: Option<String>,
}

impl From<&polar_addon::rank::StreamQuality> for SourceQualityInfo {
    fn from(q: &polar_addon::rank::StreamQuality) -> Self {
        map_struct!(q => Self {
            resolution, hdr, hdr10_plus, dolby_vision, size_bytes, low_quality_source;
            codec: q.codec.map(str::to_owned),
            languages: q.languages.iter().map(|&l| l.to_owned()).collect(),
            tags: q.tags.iter().map(|&t| t.to_owned()).collect(),
            source: q.source.clone(),
        })
    }
}

/// One episode's IMDb rating, for the Episode Ratings grid.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EpisodeRatingInfo {
    pub season: u32,
    pub episode: u32,
    /// Out of 10.
    pub rating: f64,
    pub votes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ScoredSourceItem {
    pub source: Source,
    pub quality: SourceQualityInfo,
    pub score: f64,
    pub rank_position: u32,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ScoredSourcesResponse {
    pub sources: Vec<ScoredSourceItem>,
    pub asked: Vec<String>,
    pub failed: Vec<String>,
    pub hidden: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UpNextKind {
    Start,
    Resume,
    Next,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PlayTargetInfo {
    pub video_id: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    pub resume_at: Option<f64>,
    pub kind: UpNextKind,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SavedTitle {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub poster: Option<String>,
    pub added_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InstalledAddonInfo {
    pub manifest_url: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub logo: Option<String>,
    pub disabled: bool,
    pub serves_streams: bool,
    pub serves_subtitles: bool,
    pub catalog_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SecretsSyncMode {
    Plain,
    Sealed,
    Locked,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AvatarOption {
    pub id: String,
    pub style: String,
    pub from_hex: String,
    pub to_hex: String,
    pub group: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountProfile {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub position: i32,
    pub has_pin: bool,
    pub viewing_limit: Option<u8>,
    pub hide_unrated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ProfilePinUpdate {
    Keep,
    Set { pin: String },
    Clear,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountStatusInfo {
    pub configured: bool,
    pub signed_in: bool,
    pub email: Option<String>,
    pub user_id: Option<String>,
    pub profiles: Vec<AccountProfile>,
    pub active_profile_id: Option<String>,
    pub active_space: String,
    pub secrets_mode: SecretsSyncMode,
    pub has_unopened_secrets: bool,
    pub last_synced_at_ms: Option<u64>,
    pub settings_problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountSyncResult {
    pub pulled_library: u32,
    pub pulled_progress: u32,
    pub pulled_links: u32,
    pub pushed_library: u32,
    pub pushed_progress: u32,
    pub pushed_links: u32,
    pub settings_changed: bool,
    pub secrets_locked: bool,
    pub hydrated_titles: u32,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TvCodeRequest {
    pub code: String,
    pub formatted_code: String,
    pub poll: String,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TvClaimStatus {
    Pending,
    Denied,
    Expired,
    Approved { status: AccountStatusInfo },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SetupSourceInfo {
    pub space_id: String,
    pub label: String,
    pub key_count: u32,
    pub addon_count: u32,
}

/// Returns the complete Polarity profile avatar catalog (matching Desktop's `avatars.ts`).
#[uniffi::export]
pub fn avatar_options() -> Vec<AvatarOption> {
    AVATARS
        .iter()
        .map(|a| AvatarOption {
            id: a.id.to_owned(),
            style: a.style.to_owned(),
            from_hex: a.from.to_owned(),
            to_hex: a.to.to_owned(),
            group: match a.group {
                AvatarGroup::Abstract => "abstract".into(),
                AvatarGroup::People => "people".into(),
                AvatarGroup::Friends => "friends".into(),
            },
        })
        .collect()
}

/// Formats a TV/device sign-in code as `"ABCD-EFGH"`.
#[uniffi::export]
pub fn format_tv_sign_in_code(typed: String) -> String {
    polar_account::format_tv_code(&typed)
}

/// Checks whether a typed TV/device sign-in code matches the 8-character server alphabet.
#[uniffi::export]
pub fn is_valid_tv_sign_in_code(typed: String) -> bool {
    polar_account::is_tv_code(&typed)
}

/// Checks whether `pin` is a valid 4-digit numeric profile lock PIN.
#[uniffi::export]
pub fn is_valid_profile_pin(pin: String) -> bool {
    polar_account::is_pin(&pin)
}

// --- Phase 5 Records: Anime, Playlists, Downloads & Calendar ---

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AnimeCard {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub title_english: Option<String>,
    pub title_romaji: Option<String>,
    pub title_native: Option<String>,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub description: Option<String>,
    pub year: Option<u16>,
    pub score: Option<f32>,
    pub genres: Vec<String>,
    pub format: Option<String>,
    pub status: Option<String>,
    pub episodes: Option<u32>,
    pub duration: Option<u32>,
    pub season_hint: Option<u32>,
    pub season_label: Option<String>,
    pub airing_at: Option<u64>,
    pub airing_episode: Option<u32>,
    pub airing_label: Option<String>,
    pub mal_id: Option<u32>,
    pub anilist_id: Option<u32>,
    pub kitsu_id: Option<u32>,
    pub mature: bool,
    #[uniffi(default = None)]
    pub poster_fallback: Option<String>,
    #[uniffi(default = None)]
    pub logo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AnimeHomeFeed {
    pub season: Vec<AnimeCard>,
    pub trending: Vec<AnimeCard>,
    pub upcoming: Vec<AnimeCard>,
    pub top: Vec<AnimeCard>,
    pub popular: Vec<AnimeCard>,
    pub movies: Vec<AnimeCard>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct AnimeBrowseFilter {
    pub search: String,
    pub genre: String,
    pub season: String,
    pub year: u16,
    pub format: String,
    pub status: String,
    pub sort: String,
    pub page: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AnimeBrowseResult {
    pub items: Vec<AnimeCard>,
    pub has_next_page: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AnimeSeasonMapping {
    pub anilist_id: Option<u32>,
    pub mal_id: Option<u32>,
    pub kitsu_id: Option<u32>,
    pub imdb_id: Option<String>,
    pub season: Option<u32>,
    pub title: Option<String>,
    #[uniffi(default = None)]
    pub tmdb_season: Option<u32>,
    #[uniffi(default = None)]
    pub tvdb_season: Option<u32>,
    #[uniffi(default = None)]
    pub episode_offset: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AnimeShowIdentity {
    pub is_anime: bool,
    pub mal_id: Option<u32>,
    pub anilist_id: Option<u32>,
    pub kitsu_id: Option<u32>,
    pub imdb_id: Option<String>,
    pub seasons: Vec<AnimeSeasonMapping>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AnimeCharacterInfo {
    pub id: u32,
    pub name: String,
    pub image: Option<String>,
    pub role: String,
    pub voice_ja_name: Option<String>,
    pub voice_ja_image: Option<String>,
    pub voice_en_name: Option<String>,
    pub voice_en_image: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AnimeDetailsInfo {
    pub anilist_id: u32,
    pub mal_id: Option<u32>,
    pub format: Option<String>,
    pub episodes: Option<u32>,
    pub duration: Option<u32>,
    pub status: Option<String>,
    pub season: Option<String>,
    pub season_year: Option<u16>,
    pub source: Option<String>,
    pub average_score: Option<u32>,
    pub favourites: Option<u32>,
    pub studios: Vec<String>,
    pub tags: Vec<String>,
    pub characters: Vec<AnimeCharacterInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AnimeEpisodeFlagsInfo {
    pub filler: Vec<u32>,
    pub recap: Vec<u32>,
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlaylistEntry {
    pub id: String,
    pub kind: String,
    pub name: Option<String>,
    pub poster: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlaylistRecord {
    pub id: String,
    pub name: String,
    pub items: Vec<PlaylistEntry>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OfflineDownloadState {
    Downloading,
    Paused,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StartDownloadInput {
    pub meta_id: String,
    pub kind: String,
    pub video_id: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    pub quality: String,
    pub url: String,
    pub headers: Vec<Header>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OfflineDownload {
    pub id: String,
    pub meta_id: String,
    pub kind: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    pub quality: String,
    pub url: String,
    pub file: String,
    pub received: u64,
    pub total: Option<u64>,
    pub state: OfflineDownloadState,
    pub error: Option<String>,
    pub added_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DownloadsStorageSummary {
    pub dir: String,
    pub used_bytes: u64,
    pub completed_count: u32,
    pub active_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CalendarEntryInfo {
    pub air_date: String,
    pub day_offset: i32,
    pub show_id: String,
    pub show_name: String,
    pub show_poster: Option<String>,
    pub show_background: Option<String>,
    pub video_id: String,
    pub season: u32,
    pub episode: u32,
    pub episode_title: Option<String>,
    pub thumbnail: Option<String>,
}

/// Computes distinct franchise season labels matching Desktop's `distinctLabels`.
#[uniffi::export]
pub fn anime_distinct_season_labels(titles: Vec<Vec<Option<String>>>, fallbacks: Vec<String>) -> Vec<String> {
    polar_anime::distinct_labels(&titles, &fallbacks)
}

/// Full Phase 1 UniFFI client backed by [`AppCore`] (shared Rust store, vault, indexer, add-ons,
/// ratings, skip segments, seek previews, playback scoring, and catalog shelf rules).
#[derive(uniffi::Object)]
pub struct PolarClient {
    core: Arc<AppCore>,
}

#[uniffi::export(async_runtime = "tokio")]
impl PolarClient {
    #[uniffi::constructor]
    pub fn new(
        paths: ClientPaths,
        secrets: Option<Arc<dyn KeychainStore>>,
        events: Option<Arc<dyn ClientEventSink>>,
    ) -> Result<Arc<Self>, CoreError> {
        let _rt = ffi_runtime().enter();
        let app_paths = PlatformPaths::new(
            PathBuf::from(paths.data_dir),
            PathBuf::from(paths.cache_dir),
            PathBuf::from(paths.downloads_dir),
        );
        let secret_store = secrets
            .map(|s| ArcSecretStore::new(Arc::new(ForeignSecretStore(s))))
            .unwrap_or_else(ArcSecretStore::unavailable);
        let event_sink: Arc<dyn EventSink> = events
            .map(|e| Arc::new(ForeignEventSink(e)) as Arc<dyn EventSink>)
            .unwrap_or_else(|| Arc::new(polar_app::NoopEventSink));
        Ok(Arc::new(Self { core: AppCore::open(app_paths, secret_store, event_sink)? }))
    }

    pub fn index_source(&self) -> String {
        self.core.index_source()
    }

    pub fn secrets_place(&self) -> SecretsPlace {
        self.core.secrets_place().into()
    }

    pub fn storage_problem(&self) -> Option<String> {
        self.core.storage_problem().map(|p| self.sanitize_text(&p))
    }

    pub fn flush(&self) -> Result<(), CoreError> {
        Ok(self.core.flush()?)
    }

    // --- Catalog, Discovery & Metadata ---

    pub fn home_shelves(&self) -> Vec<Shelf> {
        map_vec(self.core.home_shelves(), |s| {
            map_struct!(s => Shelf {
                key, content_type, catalog_id, genre, seed_id, title;
                kind: map_enum!(s.kind, AppShelfKind => ShelfKind { Catalog, Because }),
                shape: map_enum!(s.shape, AppCardShape => CardShape { Poster, Landscape }),
            })
        })
    }

    pub fn discover_catalogs(&self, kind: String) -> Vec<CatalogInfo> {
        map_vec(catalog::discover_catalogs(&kind), |c| map_struct!(c => CatalogInfo { id, kind, title }))
    }

    pub fn browse_genres(&self, kind: String) -> Vec<String> {
        catalog::browse_genres(&kind).iter().map(|&g| g.to_owned()).collect()
    }

    pub fn genre_of(&self, query: String) -> Option<String> {
        catalog::genre_of(&query).map(str::to_owned)
    }

    pub async fn catalog(
        &self,
        kind: String,
        id: String,
        skip: u32,
        genre: Option<String>,
    ) -> Result<Vec<Card>, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(map_vec(core.catalog(&kind, &id, skip, genre.as_deref()).await?, Card::from))
        })
        .await
    }

    pub async fn recommend(&self, kind: String, id: String) -> Result<Vec<Card>, CoreError> {
        self.on_runtime(move |core| async move { Ok(map_vec(core.recommend(&kind, &id).await?, Card::from)) }).await
    }

    pub async fn search(&self, query: String) -> Result<SearchResponse, CoreError> {
        self.on_runtime(move |core| async move {
            let res = core.search(&query).await?;
            Ok(SearchResponse {
                movies: map_vec(res.movies, Card::from),
                series: map_vec(res.series, Card::from),
                people: map_vec(res.people, |p| map_struct!(p => PersonResult { id, name, photo, known_for })),
            })
        })
        .await
    }

    pub async fn meta(&self, kind: String, id: String) -> Result<Title, CoreError> {
        self.on_runtime(move |core| async move { Ok(core.meta(&kind, &id).await?.into()) }).await
    }

    pub async fn meta_rich(&self, kind: String, id: String) -> Result<TitleRichInfo, CoreError> {
        self.on_runtime(move |core| async move {
            let mut meta = core.meta(&kind, &id).await?;
            let map_person =
                |p: polar_addon::Person| map_struct!(p => TitlePersonInfo { name, character, photo, tmdb_id });
            let people = map_vec(std::mem::take(&mut meta.people), map_person);
            let crew = map_vec(std::mem::take(&mut meta.crew), map_person);
            let extras =
                map_vec(std::mem::take(&mut meta.extras), |e| map_struct!(e => TitleExtraVideo { name, kind, key }));
            let (d, trailer_yt_id) = (std::mem::take(&mut meta.details), meta.trailer_yt_id.take());
            Ok(map_struct!(d => TitleRichInfo {
                tagline, status, released, original_language, original_title, studios, writers, tmdb_id;
                title: meta.into(),
                collection: d.collection.map(|c| map_struct!(c => TitleCollectionRef { id, name })),
                people: people, crew: crew, trailer_yt_id: trailer_yt_id, extras: extras,
            }))
        })
        .await
    }

    pub async fn person(&self, tmdb_id: u64) -> Result<PersonPageInfo, CoreError> {
        self.on_runtime(move |core| async move {
            let page = core.indexer().person(tmdb_id).await?;
            Ok(map_struct!(page => PersonPageInfo {
                id, name, photo, biography, born, died, birthplace, known_for;
                acting: map_vec(page.acting, Card::from),
                directing: map_vec(page.directing, Card::from),
                writing: map_vec(page.writing, Card::from),
                roles: map_vec(page.roles, |r| map_struct!(r => PersonRoleInfo { id, list, name, episodes })),
            }))
        })
        .await
    }

    pub async fn collection(&self, collection_id: u64) -> Result<Vec<Card>, CoreError> {
        self.on_runtime(
            move |core| async move { Ok(map_vec(core.indexer().collection(collection_id).await?, Card::from)) },
        )
        .await
    }

    pub async fn smart_search(&self, query: String, limit: u32) -> Vec<Card> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        self.on_runtime(move |core| async move {
            let trimmed = query.trim();
            let k = (limit as usize).clamp(1, 50);
            map_vec(core.smart_search.search(trimmed, k).await, |h| Card::from(h.to_meta_preview()))
        })
        .await
    }

    pub async fn smart_search_v2(
        &self,
        req: crate::model::SmartSearchRequestFfi,
    ) -> crate::model::SmartSearchOutputFfi {
        self.on_runtime(move |core| async move {
            let core_req: polar_index::SmartSearchRequest = req.into();
            core.smart_search_v2(&core_req).await.into()
        })
        .await
    }

    pub async fn hydrate_smart_hits(&self, ids: Vec<crate::model::HydrateItemFfi>) -> Vec<Card> {
        self.on_runtime(move |core| async move {
            let pairs: Vec<(String, String)> = ids.into_iter().map(|it| (it.id, it.media_type)).collect();
            core.hydrate_smart_hits(pairs).await.into_iter().map(Card::from).collect()
        })
        .await
    }

    pub async fn episode_orders(&self, imdb_id: String) -> Result<Vec<EpisodeOrderOption>, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(map_vec(
                core.indexer().episode_orders(&imdb_id).await?,
                |o| map_struct!(o => EpisodeOrderOption { id, name, kind, description, episode_count, group_count }),
            ))
        })
        .await
    }

    pub async fn episode_order(&self, imdb_id: String, group_id: String) -> Result<EpisodeOrderResult, CoreError> {
        self.on_runtime(move |core| async move {
            let ord = core.indexer().episode_order(&imdb_id, &group_id).await?;
            Ok(map_struct!(ord => EpisodeOrderResult {
                id, name, kind;
                groups: map_vec(ord.groups, |g| map_struct!(g => EpisodeOrderGroupInfo { name, episodes })),
            }))
        })
        .await
    }

    pub fn addon_catalogs(&self) -> Vec<AddonCatalogInfo> {
        self.core
            .addons()
            .into_iter()
            .filter(|a| !a.disabled)
            .flat_map(|addon| {
                addon.manifest.catalogs.into_iter().filter(|c| c.extra.iter().all(|e| !e.is_required)).map(move |cat| {
                    AddonCatalogInfo {
                        manifest_url: addon.manifest_url.clone(),
                        addon_name: addon.manifest.name.clone(),
                        kind: cat.ty.clone(),
                        title: cat.name.clone().unwrap_or_else(|| cat.id.clone()),
                        genres: cat.extra("genre").and_then(|e| e.options.clone()).unwrap_or_default(),
                        supports_skip: cat.extra("skip").is_some(),
                        catalog_id: cat.id,
                    }
                })
            })
            .collect()
    }

    pub async fn addon_catalog(
        &self,
        manifest_url: String,
        kind: String,
        catalog_id: String,
        skip: u32,
        genre: Option<String>,
    ) -> Result<Vec<Card>, CoreError> {
        self.on_runtime(move |core| async move {
            let base = polar_addon::AddonClient::base_url(&manifest_url);
            let skip_str = skip.to_string();
            let mut extra: Vec<(&str, &str)> =
                genre.as_deref().map(str::trim).filter(|g| !g.is_empty()).map(|g| ("genre", g)).into_iter().collect();
            if skip > 0 {
                extra.push(("skip", &skip_str));
            }
            Ok(map_vec(core.addons.catalog(base, &kind, &catalog_id, &extra).await?, Card::from))
        })
        .await
    }

    pub async fn ratings(&self, imdb_id: String, kind: String) -> TitleRatings {
        self.on_runtime(move |core| async move {
            let r = core.ratings(&imdb_id, &kind).await;
            map_struct!(r => TitleRatings {
                rotten_tomatoes, audience, metacritic, letterboxd, trakt, imdb, imdb_votes, tmdb, mal, awards, rated
            })
        })
        .await
    }

    /// Every rated episode of the show `imdb_id` (IMDb's, specials left out); empty when none are known.
    pub async fn episode_ratings(&self, imdb_id: String) -> Vec<EpisodeRatingInfo> {
        on_ffi_runtime(move || async move {
            map_vec(
                polar_app::episode_ratings::get(&imdb_id).await,
                |r| map_struct!(r => EpisodeRatingInfo { season, episode, rating, votes }),
            )
        })
        .await
    }

    pub async fn trailer(&self, imdb_id: String) -> Option<TrailerVideo> {
        self.on_runtime(move |core| async move {
            core.trailer(&imdb_id).await.map(|t| map_struct!(t => TrailerVideo { name, url, quality }))
        })
        .await
    }

    // --- Streams, Subtitles, Skip Segments, Seek Previews & Playback ---

    pub async fn sources(
        &self,
        kind: String,
        video_id: String,
        device: DeviceCapabilities,
        runtime_sec: Option<f64>,
        connection_mbps: Option<f64>,
    ) -> ScoredSourcesResponse {
        self.sources_for(kind, video_id, device, runtime_sec, connection_mbps, false).await
    }

    pub async fn sources_for(
        &self,
        kind: String,
        video_id: String,
        device: DeviceCapabilities,
        runtime_sec: Option<f64>,
        connection_mbps: Option<f64>,
        is_anime: bool,
    ) -> ScoredSourcesResponse {
        self.sources_for_options(kind, video_id, device, runtime_sec, connection_mbps, is_anime, is_anime).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn sources_for_options(
        &self,
        kind: String,
        video_id: String,
        device: DeviceCapabilities,
        runtime_sec: Option<f64>,
        connection_mbps: Option<f64>,
        is_anime: bool,
        anime_no_4k: bool,
    ) -> ScoredSourcesResponse {
        self.on_runtime(move |core| async move {
            let settings = core.settings();
            let title_id = video_id.split(':').next().unwrap_or(video_id.as_str());
            let original_language = if title_id.starts_with("tt") {
                core.indexer().cached_meta(&kind, title_id).and_then(|m| m.details.original_language.clone())
            } else {
                None
            };
            let effective_audio = resolve_audio_language(
                &settings.audio_language,
                &settings.anime_audio_language,
                is_anime,
                original_language.as_deref(),
            );
            let own_language = original_language.or_else(|| is_anime.then(|| "ja".to_owned()));
            let ctx = MatchContext {
                device: DeviceProfile {
                    screen: device.screen,
                    prefer_screen: device.prefer_screen && settings.prefer_screen_resolution,
                    hdr: device.hdr,
                    dolby_vision: device.dolby_vision,
                    hevc: device.hevc,
                    av1: device.av1,
                    hevc_4k: device.hevc,
                    av1_4k: device.av1,
                    form: map_enum!(device.form, DeviceFormFactor => DeviceForm { Phone, Tablet, Desktop, Tv }),
                },
                connection_mbps,
                runtime_sec,
                audio_language: effective_audio,
                subtitle_language: if is_anime && settings.anime_subtitle_language != "same" {
                    settings.anime_subtitle_language
                } else {
                    settings.subtitle_language
                },
                own_language,
                preferred_tags: settings.source_auto_tags,
                now_ms: polar_app::store::now(),
                ..MatchContext::default()
            };
            let mut meta = core.streams(&kind, &video_id).await;
            let mut streams = std::mem::take(&mut meta.streams);
            if is_anime {
                meta.hidden = meta.hidden.saturating_add(apply_anime_stream_rules(&mut streams, anime_no_4k));
            }
            let scored = playback::score_sources(streams, &ctx);
            let sources = scored
                .into_iter()
                .filter_map(|item| {
                    let quality = SourceQualityInfo::from(&item.stream.quality);
                    let source = Source::from_ranked(item.stream)?;
                    Some(ScoredSourceItem {
                        source,
                        quality,
                        score: item.score,
                        rank_position: item.rank_position,
                        reasons: item.reasons.into_iter().map(|r| r.reason).collect(),
                    })
                })
                .collect();
            ScoredSourcesResponse { sources, asked: meta.asked, failed: meta.failed, hidden: meta.hidden }
        })
        .await
    }

    pub async fn subtitles(&self, kind: String, video_id: String) -> Vec<SubtitleTrack> {
        self.on_runtime(move |core| async move {
            map_vec(
                core.subtitles(&kind, &video_id).await,
                |s| map_struct!(s => SubtitleTrack { addon, id, lang, url }),
            )
        })
        .await
    }

    pub async fn skip_segments(&self, video_id: String) -> Result<SkipSegments, CoreError> {
        self.on_runtime(move |core| async move {
            let seg = core.skip_segments(&video_id).await?;
            let map_span = |s: polar_app::introdb::Span| map_struct!(s => SkipSpan { start, end });
            Ok(SkipSegments {
                intro: seg.intro.map(map_span),
                recap: seg.recap.map(map_span),
                outro: seg.outro.map(map_span),
                post_credits: seg.post_credits.map(map_span),
            })
        })
        .await
    }

    pub async fn seek_previews(
        &self,
        video_id: String,
        duration_ms: u64,
    ) -> Result<Option<SeekPreviewTrack>, CoreError> {
        self.on_runtime(move |core| async move {
            let track = core.seek_previews(&video_id, duration_ms).await?;
            Ok(track.map(|t| SeekPreviewTrack {
                cues: map_vec(t.cues, |c| map_struct!(c => SeekCue { start_ms, end_ms, sheet, x, y, w, h })),
                source_duration_ms: t.source_duration_ms,
            }))
        })
        .await
    }

    pub async fn probe_stream(
        &self,
        url: String,
        headers: Vec<Header>,
        probe_id: Option<u32>,
        is_user_link: bool,
    ) -> Result<String, CoreError> {
        self.on_runtime(move |core| async move {
            let map: HashMap<String, String> = headers.into_iter().map(|h| (h.name, h.value)).collect();
            Ok(core.probe_stream(&url, &map, probe_id, is_user_link).await?)
        })
        .await
    }

    pub async fn stream_ready(&self, url: String, headers: Vec<Header>) -> StreamReadiness {
        self.on_runtime(move |core| async move {
            let map: HashMap<String, String> = headers.into_iter().map(|h| (h.name, h.value)).collect();
            match core.stream_ready(&url, &map).await {
                Readiness::Ready { .. } => StreamReadiness::Ready,
                Readiness::Slow { .. } => StreamReadiness::Slow,
                Readiness::NotReady { .. } => StreamReadiness::NotReady,
                Readiness::Unchecked => StreamReadiness::Unchecked,
            }
        })
        .await
    }

    pub fn play_target_for_movie(&self, meta_id: String) -> PlayTargetInfo {
        map_play_target(self.core.play_target("movie", &meta_id, None))
    }

    pub async fn play_target_for_series(&self, meta_id: String) -> Result<PlayTargetInfo, CoreError> {
        self.on_runtime(move |core| async move {
            let meta = core.meta("series", &meta_id).await?;
            Ok(map_play_target(core.play_target("series", &meta_id, Some(&meta))))
        })
        .await
    }

    // --- Library & Progress ---

    pub fn library(&self) -> Vec<SavedTitle> {
        self.core
            .library()
            .into_iter()
            .map(|l| SavedTitle { id: l.id, kind: l.ty, name: l.name, poster: l.poster, added_at: l.added_at })
            .collect()
    }

    pub fn in_library(&self, id: String) -> bool {
        self.core.in_library(&id)
    }

    pub fn toggle_library(&self, item: SavedTitle) -> Result<bool, CoreError> {
        Ok(self.core.toggle_library(LibraryItem {
            id: item.id,
            ty: item.kind,
            name: item.name,
            poster: item.poster,
            added_at: item.added_at,
            updated_at: 0,
        })?)
    }

    pub fn continue_watching(&self) -> Vec<Resume> {
        self.core.continue_watching().into_iter().map(Resume::from).collect()
    }

    pub fn watch_history(&self) -> Vec<Resume> {
        self.core.watch_history().into_iter().map(Resume::from).collect()
    }

    pub fn progress_for(&self, meta_id: String) -> Vec<Resume> {
        self.core.progress_for(&meta_id).into_iter().map(Resume::from).collect()
    }

    pub fn save_progress(&self, resume: Resume) -> Result<(), CoreError> {
        Ok(self.core.progress_save(resume.into())?)
    }

    // --- Add-ons ---

    pub fn addons(&self) -> Vec<InstalledAddonInfo> {
        self.core.addons().into_iter().map(map_addon).collect()
    }

    pub async fn addon_preview(&self, url: String) -> Result<InstalledAddonInfo, CoreError> {
        self.on_runtime(move |core| async move {
            let manifest = core.addon_preview(&url).await?;
            Ok(map_addon(polar_app::store::InstalledAddon { manifest_url: url, manifest, disabled: false }))
        })
        .await
    }

    pub async fn addon_install(&self, url: String) -> Result<InstalledAddonInfo, CoreError> {
        self.on_runtime(move |core| async move { Ok(map_addon(core.addon_install(&url).await?)) }).await
    }

    pub fn addon_remove(&self, manifest_url: String) -> Result<bool, CoreError> {
        Ok(self.core.addon_remove(&manifest_url)?)
    }

    pub fn addon_set_disabled(&self, manifest_url: String, disabled: bool) -> Result<bool, CoreError> {
        Ok(self.core.addon_set_disabled(&manifest_url, disabled)?)
    }

    pub fn addon_move(&self, from: u32, to: u32) -> Result<bool, CoreError> {
        let from_idx = from as usize;
        let to_idx = to as usize;
        let mut moved = false;
        self.core.persist_now(|data| {
            let len = data.addons.len();
            if from_idx < len && to_idx < len && from_idx != to_idx {
                let item = data.addons.remove(from_idx);
                data.addons.insert(to_idx, item);
                moved = true;
            }
        })?;
        if moved {
            self.core.emit_event(AppEvent::AddonsChanged);
        }
        Ok(moved)
    }

    pub async fn addon_refresh(&self, manifest_url: String) -> Result<InstalledAddonInfo, CoreError> {
        self.on_runtime(move |core| async move {
            let normalized = polar_addon::normalize_manifest_url(&manifest_url);
            let was_disabled = core
                .addons()
                .into_iter()
                .find(|a| a.manifest_url == manifest_url || a.manifest_url == normalized)
                .is_some_and(|a| a.disabled);
            let mut refreshed = core.addon_install(&manifest_url).await?;
            if was_disabled {
                let _ = core.addon_set_disabled(&refreshed.manifest_url, true);
                refreshed.disabled = true;
            }
            Ok(map_addon(refreshed))
        })
        .await
    }

    // --- Settings ---

    pub fn settings_json(&self) -> Result<String, CoreError> {
        serde_json::to_string(&self.core.settings()).map_err(|e| CoreError::Storage { message: e.to_string() })
    }

    pub fn update_settings_json(&self, json: String) -> Result<(), CoreError> {
        let next: polar_app::store::Settings =
            serde_json::from_str(&json).map_err(|e| CoreError::Unsupported { message: e.to_string() })?;
        Ok(self.core.update_settings(next)?)
    }

    pub fn secrets_status(&self) -> ConfiguredSecretsInfo {
        let s = self.core.settings();
        let has = |v: &Option<String>| v.as_deref().map(str::trim).is_some_and(|x| !x.is_empty());
        ConfiguredSecretsInfo {
            has_tmdb_key: has(&s.tmdb_key),
            has_mdblist_key: has(&s.mdblist_key),
            has_omdb_key: has(&s.omdb_key),
            has_seekr_key: has(&s.seekr_key),
        }
    }

    pub fn reset_settings(&self, keep_secrets: bool) -> Result<(), CoreError> {
        let prev = self.core.settings();
        let mut next = polar_app::store::Settings::default();
        if keep_secrets {
            next.tmdb_key = prev.tmdb_key;
            next.mdblist_key = prev.mdblist_key;
            next.omdb_key = prev.omdb_key;
            next.seekr_key = prev.seekr_key;
        }
        Ok(self.core.update_settings(next)?)
    }

    pub fn set_tmdb(&self, key: Option<String>, language: Option<String>) -> Result<(), CoreError> {
        Ok(self.core.set_tmdb(key, language)?)
    }

    // --- Accounts, Multi-Profile & Encrypted Sync ---

    pub fn configure_account(&self, url: String, publishable_key: String) -> bool {
        let _rt = ffi_runtime().enter();
        self.core.configure_account(&url, &publishable_key)
    }

    pub fn account_status(&self) -> AccountStatusInfo {
        map_account_status(self.core.account_status())
    }

    pub async fn account_send_code(&self, email: String, captcha_token: Option<String>) -> Result<(), CoreError> {
        self.on_runtime(move |core| async move { Ok(core.account_send_code(&email, captcha_token.as_deref()).await?) })
            .await
    }

    pub async fn account_verify_code(&self, email: String, code: String) -> Result<AccountStatusInfo, CoreError> {
        self.on_runtime(
            move |core| async move { Ok(map_account_status(core.account_verify_code(&email, &code).await?)) },
        )
        .await
    }

    pub async fn account_tv_start(&self, device_label: String) -> Result<TvCodeRequest, CoreError> {
        self.on_runtime(move |core| async move {
            let req = core.account_tv_start(&device_label).await?;
            Ok(TvCodeRequest {
                formatted_code: polar_account::format_tv_code(&req.code),
                code: req.code,
                poll: req.poll,
                expires_at_ms: req.expires_at_ms,
            })
        })
        .await
    }

    pub async fn account_tv_claim(&self, poll: String) -> Result<TvClaimStatus, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(match core.account_tv_claim(&poll).await? {
                TvClaimOutcome::Pending => TvClaimStatus::Pending,
                TvClaimOutcome::Denied => TvClaimStatus::Denied,
                TvClaimOutcome::Expired => TvClaimStatus::Expired,
                TvClaimOutcome::Approved(st) => TvClaimStatus::Approved { status: map_account_status(st) },
            })
        })
        .await
    }

    pub async fn account_tv_look(&self, code: String) -> Result<String, CoreError> {
        self.on_runtime(move |core| async move { Ok(core.account_tv_look(&code).await?) }).await
    }

    pub async fn account_tv_answer(&self, code: String, approve: bool) -> Result<(), CoreError> {
        self.on_runtime(move |core| async move { Ok(core.account_tv_answer(&code, approve).await?) }).await
    }

    pub async fn account_refresh_profiles(&self) -> Result<Vec<AccountProfile>, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(core.account_refresh_profiles().await?.into_iter().map(map_profile).collect())
        })
        .await
    }

    pub async fn account_create_profile(
        &self,
        name: String,
        avatar: Option<String>,
    ) -> Result<AccountProfile, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(map_profile(core.account_create_profile(&name, avatar.as_deref()).await?))
        })
        .await
    }

    pub async fn account_update_profile(
        &self,
        profile_id: String,
        name: Option<String>,
        avatar: Option<String>,
    ) -> Result<AccountProfile, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(map_profile(core.account_update_profile(&profile_id, name.as_deref(), avatar.as_deref()).await?))
        })
        .await
    }

    pub async fn account_delete_profile(&self, profile_id: String) -> Result<AccountStatusInfo, CoreError> {
        self.on_runtime(
            move |core| async move { Ok(map_account_status(core.account_delete_profile(&profile_id).await?)) },
        )
        .await
    }

    pub async fn account_select_profile(
        &self,
        profile_id: String,
        import_local: bool,
    ) -> Result<AccountStatusInfo, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(map_account_status(core.account_select_profile(&profile_id, import_local).await?))
        })
        .await
    }

    /// Verifies a 4-digit profile PIN against the cached PBKDF2-HMAC-SHA256 hash.
    /// Returns `true` when the profile has no PIN lock or the PIN matches.
    pub fn account_verify_profile_pin(&self, profile_id: String, pin: String) -> bool {
        self.core.account_verify_profile_pin(&profile_id, &pin)
    }

    /// Async non-blocking profile PIN verification running PBKDF2 on Tokio's blocking pool.
    pub async fn account_verify_profile_pin_async(&self, profile_id: String, pin: String) -> bool {
        self.on_runtime(move |core| async move { core.account_verify_profile_pin_async(&profile_id, pin).await }).await
    }

    /// Updates a profile's PIN lock (`Keep` / `Set(4-digit pin)` / `Clear`), viewing age limit
    /// (`None` or `Some(0)` clears; `1..=21` sets), and `hide_unrated` flag on Supabase, then
    /// updates the cached profile list in place.
    pub async fn account_update_profile_lock(
        &self,
        profile_id: String,
        pin: ProfilePinUpdate,
        viewing_limit: Option<u8>,
        hide_unrated: bool,
    ) -> Result<AccountProfile, CoreError> {
        self.on_runtime(move |core| async move {
            let pin_change = match pin {
                ProfilePinUpdate::Keep => None,
                ProfilePinUpdate::Clear => Some(None),
                ProfilePinUpdate::Set { pin } => Some(Some(pin)),
            };
            let updated =
                core.account_update_profile_lock(&profile_id, pin_change, viewing_limit, hide_unrated).await?;
            Ok(map_profile(updated))
        })
        .await
    }

    pub async fn account_sign_out(&self, flush_first: bool) -> Result<AccountStatusInfo, CoreError> {
        self.on_runtime(move |core| async move { Ok(map_account_status(core.account_sign_out(flush_first).await?)) })
            .await
    }

    pub async fn account_sync_now(&self) -> Result<AccountSyncResult, CoreError> {
        self.on_runtime(move |core| async move { Ok(map_sync_summary(core.account_sync_now().await?)) }).await
    }

    pub fn account_set_passphrase(&self, passphrase: String) -> Result<(), CoreError> {
        Ok(self.core.account_set_passphrase(&passphrase)?)
    }

    pub async fn account_unlock_passphrase(&self, passphrase: String) -> Result<AccountSyncResult, CoreError> {
        self.on_runtime(
            move |core| async move { Ok(map_sync_summary(core.account_unlock_passphrase(&passphrase).await?)) },
        )
        .await
    }

    pub fn account_remove_passphrase(&self) -> Result<(), CoreError> {
        Ok(self.core.account_remove_passphrase()?)
    }

    pub fn account_setup_sources(&self) -> Vec<SetupSourceInfo> {
        map_vec(
            self.core.account_setup_sources(),
            |s| map_struct!(s => SetupSourceInfo { space_id, label, key_count, addon_count }),
        )
    }

    pub async fn account_copy_setup(&self, from_space_id: String) -> Result<Vec<String>, CoreError> {
        self.on_runtime(move |core| async move { Ok(core.account_copy_setup(&from_space_id).await?) }).await
    }

    // --- Watched State ---

    pub fn mark_watched(&self, resume: Resume) -> Result<(), CoreError> {
        Ok(self.core.mark_watched(resume.into())?)
    }

    pub fn mark_unwatched(&self, video_id: String) -> Result<bool, CoreError> {
        Ok(self.core.mark_unwatched(&video_id)?)
    }

    /// Resets in-progress entries for `meta_id` so the title leaves Continue Watching cleanly.
    pub fn remove_from_continue_watching(&self, meta_id: String) -> Result<bool, CoreError> {
        Ok(self.core.remove_from_continue_watching(&meta_id)?)
    }

    /// Exports the active space's library, watch history, anime links, and playlists as JSON.
    pub fn export_library_json(&self) -> Result<String, CoreError> {
        let playlists = map_vec(self.core.playlists(), |p| ExportPlaylist {
            id: p.id,
            name: p.name,
            items: map_vec(p.items, |i| map_struct!(i => ExportPlaylistItem { id, ty, name, poster })),
            updated_at: p.updated_at,
        });
        let space = self.core.store.locked().data.space().cloned().unwrap_or_default();
        let export = Export::of(&space, playlists, polar_app::store::now());
        serde_json::to_string_pretty(&export).map_err(|e| CoreError::Storage { message: e.to_string() })
    }

    /// Imports a Polarity JSON backup into the active space, preserving newer local records.
    pub fn import_library_json(&self, json: String) -> Result<LibraryImportSummary, CoreError> {
        let export = Export::read(&json).map_err(|message| CoreError::Unsupported { message })?;
        let playlists_to_import = export.playlists.clone();
        let at = polar_app::store::now();
        let mut counts = (0usize, 0usize, 0usize);
        self.core.persist_now(|data| counts = export.import_into(data.space_mut(), at))?;
        let incoming_playlists: Vec<(String, Vec<PlaylistItem>)> = playlists_to_import
            .into_iter()
            .map(|pl| (pl.name, map_vec(pl.items, |i| map_struct!(i => PlaylistItem { id, ty, name, poster }))))
            .collect();
        let imported_playlists = self.core.playlists_import_batch(incoming_playlists).unwrap_or(0);
        if counts.0 > 0 || counts.2 > 0 {
            self.core.emit_event(AppEvent::LibraryChanged);
        }
        if counts.1 > 0 {
            self.core.emit_event(AppEvent::ProgressChanged { meta_id: String::new() });
        }
        Ok(LibraryImportSummary {
            library: counts.0 as u32,
            progress: counts.1 as u32,
            links: counts.2 as u32,
            playlists: imported_playlists,
        })
    }

    // --- Anime Hub, Identity & Fillers ---

    pub async fn anime_home(&self, include_evergreen: bool) -> Result<AnimeHomeFeed, CoreError> {
        self.on_runtime(move |core| async move {
            let h = core.anime_home(include_evergreen).await?;
            Ok(AnimeHomeFeed {
                season: map_vec(h.season, map_anime_item),
                trending: map_vec(h.trending, map_anime_item),
                upcoming: map_vec(h.upcoming, map_anime_item),
                top: map_vec(h.top, map_anime_item),
                popular: map_vec(h.popular, map_anime_item),
                movies: map_vec(h.movies, map_anime_item),
            })
        })
        .await
    }

    pub async fn anime_schedule(&self, day: Option<String>) -> Result<Vec<AnimeCard>, CoreError> {
        self.on_runtime(
            move |core| async move { Ok(map_vec(core.anime_schedule(day.as_deref()).await?, map_anime_item)) },
        )
        .await
    }

    pub async fn anime_browse(&self, filter: AnimeBrowseFilter) -> Result<AnimeBrowseResult, CoreError> {
        self.anime_browse_tagged(filter, String::new()).await
    }

    pub async fn anime_browse_tagged(
        &self,
        filter: AnimeBrowseFilter,
        tag: String,
    ) -> Result<AnimeBrowseResult, CoreError> {
        self.on_runtime(move |core| async move {
            let page_num = filter.page.max(1);
            let q = map_struct!(filter => AnimeBrowseQuery { search, genre, season, year, format, status, sort; tag: tag, page: page_num });
            let page = core.anime_browse(&q).await?;
            Ok(AnimeBrowseResult { items: map_vec(page.items, map_anime_item), has_next_page: page.has_next_page })
        })
        .await
    }

    pub async fn anime_show_info(&self, id: String) -> AnimeShowIdentity {
        self.on_runtime(move |core| async move {
            let info = core.anime_show_info(&id).await;
            map_struct!(info => AnimeShowIdentity {
                is_anime, mal_id, anilist_id, kitsu_id, imdb_id;
                seasons: map_vec(info.seasons, |m| {
                    let (tmdb, tvdb) = (m.season.and_then(|s| s.tmdb), m.season.and_then(|s| s.tvdb));
                    map_struct!(m => AnimeSeasonMapping {
                        anilist_id, mal_id, kitsu_id, imdb_id;
                        season: tmdb.or(tvdb),
                        title: m.ty,
                        tmdb_season: tmdb,
                        tvdb_season: tvdb,
                        episode_offset: m.episode_offset.and_then(|o| o.tmdb.or(o.tvdb)),
                    })
                }),
            })
        })
        .await
    }

    pub async fn anime_details(
        &self,
        anilist_id: Option<u32>,
        mal_id: Option<u32>,
    ) -> Result<AnimeDetailsInfo, CoreError> {
        self.on_runtime(move |core| async move { Ok(map_anime_details(core.anime_details(anilist_id, mal_id).await?)) })
            .await
    }

    pub async fn anime_episode_flags(&self, mal_id: u32, titles: Vec<String>) -> AnimeEpisodeFlagsInfo {
        self.on_runtime(move |core| async move {
            let flags = core.anime_episode_flags(mal_id, &titles).await;
            AnimeEpisodeFlagsInfo {
                filler: flags.filler,
                recap: flags.recap,
                source: flags.source.map(|s| match s {
                    polar_anime::Source::Jikan => "jikan".into(),
                    polar_anime::Source::AnimeFillerList => "animefillerlist".into(),
                }),
            }
        })
        .await
    }

    // --- Playlists ---

    pub fn playlists(&self) -> Vec<PlaylistRecord> {
        self.core.playlists().into_iter().map(map_playlist).collect()
    }

    pub fn playlist_create(&self, name: String, first: Option<PlaylistEntry>) -> Result<PlaylistRecord, CoreError> {
        let first_item = first.map(|e| PlaylistItem { id: e.id, ty: e.kind, name: e.name, poster: e.poster });
        Ok(map_playlist(self.core.playlist_create(&name, first_item)?))
    }

    pub fn playlist_rename(&self, id: String, name: String) -> Result<bool, CoreError> {
        Ok(self.core.playlist_rename(&id, &name)?)
    }

    pub fn playlist_delete(&self, id: String) -> Result<bool, CoreError> {
        Ok(self.core.playlist_delete(&id)?)
    }

    pub fn playlist_add_item(&self, id: String, item: PlaylistEntry) -> Result<bool, CoreError> {
        Ok(self.core.playlist_add_item(
            &id,
            PlaylistItem { id: item.id, ty: item.kind, name: item.name, poster: item.poster },
        )?)
    }

    pub fn playlist_remove_item(&self, id: String, item_id: String) -> Result<bool, CoreError> {
        Ok(self.core.playlist_remove_item(&id, &item_id)?)
    }

    pub fn playlist_move_item(&self, id: String, from: u32, to: u32) -> Result<bool, CoreError> {
        Ok(self.core.playlist_move_item(&id, from as usize, to as usize)?)
    }

    // --- Offline Downloads ---

    pub fn downloads(&self) -> Vec<OfflineDownload> {
        self.core.downloads().into_iter().map(map_download).collect()
    }

    pub fn download_for_video(&self, video_id: String) -> Option<OfflineDownload> {
        self.core.download_for_video(&video_id).map(map_download)
    }

    pub fn download_start(&self, input: StartDownloadInput) -> Result<OfflineDownload, CoreError> {
        let _rt = ffi_runtime().enter();
        let req = map_struct!(input => StartDownloadRequest {
            meta_id, video_id, name, poster, background, season, episode, episode_title, quality, url;
            ty: input.kind,
            logo: None,
            thumbnail: None,
            headers: input.headers.into_iter().map(|h| (h.name, h.value)).collect(),
        });
        Ok(map_download(self.core.download_start(req)?))
    }

    pub fn download_pause(&self, video_id: String) {
        self.core.download_pause(&video_id);
    }

    pub fn download_resume(&self, video_id: String) {
        let _rt = ffi_runtime().enter();
        self.core.download_resume(&video_id);
    }

    pub fn download_delete(&self, video_id: String) -> bool {
        self.core.download_delete(&video_id)
    }

    pub fn downloads_storage(&self) -> DownloadsStorageSummary {
        map_downloads_storage(self.core.downloads_storage())
    }

    // --- Calendar ---

    pub async fn calendar_episodes(&self, include_all: bool) -> Vec<CalendarEntryInfo> {
        self.on_runtime(move |core| async move {
            core.calendar_episodes(include_all).await.into_iter().map(map_calendar_entry).collect()
        })
        .await
    }

    // --- Watch Parties ---

    pub fn party_state(&self) -> Option<PartySnapshot> {
        let snap = self.core.party_snapshot_data()?;
        let behind = snap.behind_seconds;
        Some(social::map_party_state(snap.state, snap.expected_position, |id| behind.get(id).copied()))
    }

    pub fn party_exit(&self) -> Option<PartyExitInfo> {
        self.core.party_exit().map(social::map_party_exit)
    }

    pub fn party_dismiss_exit(&self) {
        self.core.party_dismiss_exit();
    }

    pub fn party_log(&self, about: Vec<String>) -> String {
        self.core.party_log(&about)
    }

    pub fn party_start(&self, media: PartyMediaInfo, position: f64, paused: bool) -> PartyStartResult {
        let (code, out) = self.core.party_start(social::to_party_media(media), position, paused);
        PartyStartResult { code, outbound: social::map_outbound(out) }
    }

    pub fn party_join(&self, code: String) -> Result<PartyStartResult, CoreError> {
        let (code, out) = self.core.party_join(&code)?;
        Ok(PartyStartResult { code, outbound: social::map_outbound(out) })
    }

    pub fn party_leave(&self) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_leave())
    }

    pub async fn party_socket_plan(&self) -> Result<PartySocketInfo, CoreError> {
        self.on_runtime(move |core| async move { Ok(social::map_socket_plan(core.party_socket_plan().await?)) }).await
    }

    pub fn party_receive_frame(&self, raw_json: String) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_receive_frame(&raw_json))
    }

    pub fn party_transport_closed(&self, reason: Option<String>) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_transport_closed(reason.as_deref()))
    }

    pub fn party_tick(&self) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_tick())
    }

    pub fn party_act(
        &self,
        media: Option<PartyMediaInfo>,
        paused: Option<bool>,
        position: Option<f64>,
    ) -> PartyOutboundFrames {
        let patch = polar_party::ActPatch { media: media.map(social::to_party_media), paused, held: None, position };
        social::map_outbound(self.core.party_act(patch).1)
    }

    pub fn party_set_waiting(&self, waiting: bool) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_set_waiting(waiting))
    }

    pub fn party_set_buffering(&self, buffering: bool) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_set_buffering(buffering))
    }

    pub fn party_set_away(&self, away: bool) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_set_away(away))
    }

    pub fn party_report_position(
        &self,
        video_id: String,
        position: f64,
        paused: bool,
        stalled: bool,
    ) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_report_position(&video_id, position, paused, stalled))
    }

    pub fn party_send_reaction(&self, emoji: String) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_send_reaction(&emoji).1)
    }

    pub fn party_send_chat(&self, text: String) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_send_chat(&text).1)
    }

    pub fn party_sync_now(&self) {
        self.core.party_sync_now();
    }

    pub fn party_sync_everyone(&self, position: Option<f64>) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_sync_everyone(position).1)
    }

    pub fn party_set_quiet(&self, on: bool) {
        self.core.party_set_quiet(on);
    }

    pub fn party_set_rules(
        &self,
        locked: Option<bool>,
        host_only_control: Option<bool>,
        wait_for_loading: Option<bool>,
        wait_for_stalls: Option<bool>,
        approve_joins: Option<bool>,
    ) -> PartyOutboundFrames {
        let patch = polar_party::RulesPatch {
            locked,
            control: host_only_control.map(|h| {
                if h {
                    polar_party::RoomControl::Host
                } else {
                    polar_party::RoomControl::Everyone
                }
            }),
            wait: wait_for_loading,
            stall: wait_for_stalls,
            approve: approve_joins,
            ..Default::default()
        };
        social::map_outbound(self.core.party_set_rules(patch))
    }

    pub fn party_make_host(&self, member_id: String) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_make_host(&member_id))
    }

    pub fn party_kick(&self, member_id: String) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_kick(&member_id))
    }

    pub fn party_admit(&self, member_id: String) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_admit(&member_id))
    }

    pub fn party_deny(&self, member_id: String) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_deny(&member_id))
    }

    pub fn party_end(&self) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_end())
    }

    pub fn party_follower_attach(&self, video_id: String) {
        self.core.party_follower_attach(&video_id);
    }

    pub fn party_follower_detach(&self) -> Vec<PartyFollowerAction> {
        social::map_follower_cmds(self.core.party_follower_detach())
    }

    pub fn party_follower_tick(&self, engine: PartyEngineState) -> PartyFollowerStep {
        let (cmds, out) = self.core.party_follower_tick(social::to_engine_snapshot(engine));
        PartyFollowerStep { actions: social::map_follower_cmds(cmds), outbound: social::map_outbound(out) }
    }

    pub fn party_follower_on_play_pause(&self, engine: PartyEngineState) -> PartyOutboundFrames {
        social::map_outbound(self.core.party_follower_on_play_pause(social::to_engine_snapshot(engine)))
    }

    pub fn party_follower_on_seeking(&self, engine: PartyEngineState) {
        self.core.party_follower_on_seeking(social::to_engine_snapshot(engine));
    }

    pub fn party_follower_jump(&self, engine: PartyEngineState) -> Vec<PartyFollowerAction> {
        social::map_follower_cmds(self.core.party_follower_jump(social::to_engine_snapshot(engine)))
    }

    // --- Friends ---

    pub async fn friends_settings(&self) -> Result<Option<FriendSettingsInfo>, CoreError> {
        self.on_runtime(move |core| async move { Ok(core.friends_settings().await?.map(social::map_friend_settings)) })
            .await
    }

    pub async fn friends_set_enabled(&self, enabled: bool) -> Result<Option<FriendSettingsInfo>, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(core.friends_set_enabled(enabled).await?.map(social::map_friend_settings))
        })
        .await
    }

    pub async fn friends_set_privacy(&self, online: bool, watching: bool, joinable: bool) -> Result<(), CoreError> {
        self.on_runtime(move |core| async move { Ok(core.friends_set_privacy(online, watching, joinable).await?) })
            .await
    }

    pub async fn friends_reset_code(&self) -> Result<String, CoreError> {
        self.on_runtime(move |core| async move { Ok(core.friends_reset_code().await?) }).await
    }

    pub async fn friends_list(&self) -> Result<Vec<FriendItem>, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(core.friends_list().await?.into_iter().map(social::map_friend_entry).collect())
        })
        .await
    }

    pub async fn friends_request(&self, code: String) -> Result<FriendRequestOutcome, CoreError> {
        self.on_runtime(
            move |core| async move { Ok(social::map_friend_request_result(core.friends_request(&code).await?)) },
        )
        .await
    }

    pub async fn friends_respond(&self, other_id: String, accept: bool) -> Result<(), CoreError> {
        self.on_runtime(move |core| async move { Ok(core.friends_respond(&other_id, accept).await?) }).await
    }

    pub async fn friends_remove(&self, other_id: String) -> Result<(), CoreError> {
        self.on_runtime(move |core| async move { Ok(core.friends_remove(&other_id).await?) }).await
    }

    pub async fn friends_block(&self, other_id: String) -> Result<(), CoreError> {
        self.on_runtime(move |core| async move { Ok(core.friends_block(&other_id).await?) }).await
    }

    pub async fn friends_unblock(&self, other_id: String) -> Result<(), CoreError> {
        self.on_runtime(move |core| async move { Ok(core.friends_unblock(&other_id).await?) }).await
    }

    pub async fn friends_invite(&self, other_id: String, party_code: String) -> Result<(), CoreError> {
        self.on_runtime(move |core| async move { Ok(core.friends_invite(&other_id, &party_code).await?) }).await
    }

    // --- Trackers (Trakt, Simkl, AniList, MyAnimeList) ---

    pub fn configure_trackers(&self, config: TrackerClientConfig) {
        self.core.configure_trackers(polar_app::trackers::TrackerClientIds {
            trakt: config.trakt_client_id,
            simkl: config.simkl_client_id,
            anilist: config.anilist_client_id,
            mal: config.mal_client_id,
        });
    }

    pub fn trackers_status(&self) -> Vec<TrackerStatusInfo> {
        self.core.trackers_status().into_iter().map(social::map_tracker_status).collect()
    }

    pub async fn tracker_unlink(&self, service: TrackerKind) -> Result<(), CoreError> {
        self.on_runtime(move |core| async move { Ok(core.tracker_unlink(social::to_tracker_service(service)).await?) })
            .await
    }

    pub async fn tracker_start_device_sign_in(&self, service: TrackerKind) -> Result<TrackerDeviceCodeInfo, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(social::map_device_code(core.tracker_start_device_sign_in(social::to_tracker_service(service)).await?))
        })
        .await
    }

    pub async fn tracker_poll_device_sign_in(
        &self,
        service: TrackerKind,
        device_code: String,
    ) -> Result<TrackerDevicePollState, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(social::map_device_poll(
                core.tracker_poll_device_sign_in(social::to_tracker_service(service), &device_code).await?,
            ))
        })
        .await
    }

    pub fn tracker_start_oauth(
        &self,
        service: TrackerKind,
        redirect_uri: Option<String>,
    ) -> Result<TrackerOAuthInfo, CoreError> {
        Ok(social::map_oauth_start(
            self.core.tracker_start_oauth(social::to_tracker_service(service), redirect_uri.as_deref())?,
        ))
    }

    pub async fn tracker_finish_oauth(
        &self,
        service: TrackerKind,
        callback_or_token: String,
    ) -> Result<TrackerStatusInfo, CoreError> {
        self.on_runtime(move |core| async move {
            Ok(social::map_tracker_status(
                core.tracker_finish_oauth(social::to_tracker_service(service), &callback_or_token).await?,
            ))
        })
        .await
    }

    pub async fn trackers_scrobble(&self, input: ScrobbleInput) -> u32 {
        self.on_runtime(move |core| async move { core.trackers_scrobble(social::to_scrobble_payload(input)).await })
            .await
    }

    pub async fn trackers_rate(&self, kind: String, meta_id: String, score_10: u8) -> u32 {
        self.on_runtime(move |core| async move { core.trackers_rate(&kind, &meta_id, score_10).await }).await
    }

    pub async fn tracker_import_library(&self, service: TrackerKind) -> Result<TrackerImportResult, CoreError> {
        self.on_runtime(move |core| async move {
            let summary = core.tracker_import_library(social::to_tracker_service(service)).await?;
            Ok(social::map_import_summary(service, summary))
        })
        .await
    }

    // --- Notifications ---

    pub async fn plan_episode_notifications(&self, now_ms: i64) -> Vec<PlannedNotificationInfo> {
        self.on_runtime(move |core| async move {
            core.plan_episode_notifications(now_ms).await.into_iter().map(social::map_planned_note).collect()
        })
        .await
    }

    pub fn download_notification(&self, video_id: String) -> Option<ImmediateNotificationInfo> {
        let dl = self.core.download_for_video(&video_id)?;
        social::download_note_for(&dl)
    }

    // --- Advanced: Cache & Redacted Diagnostics ---

    pub fn cache_size_bytes(&self) -> u64 {
        self.core.cache_size_bytes()
    }

    pub fn clear_cache(&self) -> u64 {
        self.core.clear_cache()
    }

    pub fn redacted_diagnostics_report(&self) -> String {
        self.sanitize_text(&self.core.redacted_diagnostics_report())
    }
}

impl PolarClient {
    fn on_runtime<F, Fut, T>(&self, f: F) -> impl std::future::Future<Output = T> + Send + 'static
    where
        F: FnOnce(Arc<AppCore>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let core = Arc::clone(&self.core);
        on_ffi_runtime(move || f(core))
    }

    fn sanitize_text(&self, input: &str) -> String {
        let extra = [
            self.core.paths.data_dir.to_string_lossy().into_owned(),
            self.core.paths.cache_dir.to_string_lossy().into_owned(),
            self.core.paths.downloads_dir.to_string_lossy().into_owned(),
        ];
        redact_diagnostics_text(input, &extra)
    }
}

/// Strictly redacts filesystem paths (including space-containing paths), emails, URLs (including
/// path-embedded add-on tokens and URL-wrapped private/link-local/IPv6 addresses), and bare
/// non-public IPv4/IPv6 literals before text crosses to UI / clipboard / share sheets.
pub(crate) fn redact_diagnostics_text(input: &str, extra_paths: &[String]) -> String {
    polar_library::logfile::redact_diagnostics_text(input, extra_paths)
}

fn map_anime_item(a: AnimeItem) -> AnimeCard {
    let airing_at = a.airing.as_ref().map(|x| x.airing_at);
    let airing_episode = a.airing.as_ref().and_then(|x| x.episode);
    let airing_label = a.airing.and_then(|x| x.label);
    map_struct!(a => AnimeCard {
        id, name, poster, background, description, year, score, genres, format, status, episodes, duration,
        season_hint, season_label, mal_id, anilist_id, kitsu_id, mature, poster_fallback;
        kind: a.ty,
        title_english: a.titles.english,
        title_romaji: a.titles.romaji,
        title_native: a.titles.native,
        airing_at: airing_at,
        airing_episode: airing_episode,
        airing_label: airing_label,
        logo: a.logo.or_else(|| a.logos.into_iter().next()),
    })
}

fn map_anime_details(d: AnimeRichDetails) -> AnimeDetailsInfo {
    map_struct!(d => AnimeDetailsInfo {
        anilist_id, mal_id, format, episodes, duration, status, season, season_year, source, average_score,
        favourites, studios;
        tags: d.tags.into_iter().filter(|t| !t.spoiler).map(|t| t.name).collect(),
        characters: map_vec(d.characters, |c| map_struct!(c => AnimeCharacterInfo {
            id, name, image, role;
            voice_ja_name: c.voice_ja.as_ref().map(|v| v.name.clone()),
            voice_ja_image: c.voice_ja.and_then(|v| v.image),
            voice_en_name: c.voice_en.as_ref().map(|v| v.name.clone()),
            voice_en_image: c.voice_en.and_then(|v| v.image),
        })),
    })
}

map_fns! {
    map_playlist(p: Playlist) -> PlaylistRecord {
        id, name, updated_at;
        items: map_vec(p.items, |i| map_struct!(i => PlaylistEntry { id, name, poster; kind: i.ty }))
    }
    map_download(d: DownloadItem) -> OfflineDownload {
        id, meta_id, name, poster, background, season, episode, episode_title, quality, url, file, received, total,
        error, added_at;
        kind: d.ty,
        state: map_enum!(d.state, DownloadState => OfflineDownloadState { Downloading, Paused, Done, Failed })
    }
    map_downloads_storage(s: DownloadsStorageInfo) -> DownloadsStorageSummary {
        dir, used_bytes, completed_count, active_count
    }
    map_calendar_entry(e: CalendarEpisode) -> CalendarEntryInfo {
        air_date, day_offset, show_id, show_name, show_poster, show_background, video_id, season, episode,
        episode_title, thumbnail
    }
    map_account_status(s: AccountStatus) -> AccountStatusInfo {
        configured, signed_in, email, user_id, active_profile_id, active_space, has_unopened_secrets,
        last_synced_at_ms, settings_problem;
        profiles: map_vec(s.profiles, map_profile),
        secrets_mode: map_enum!(s.secrets_state, SecretsSyncState => SecretsSyncMode { Plain, Sealed, Locked })
    }
    map_sync_summary(s: polar_account::SyncSummary) -> AccountSyncResult {
        pulled_library, pulled_progress, pulled_links, pushed_library, pushed_progress, pushed_links,
        settings_changed, secrets_locked, hydrated_titles, warnings
    }
    map_play_target(t: playback::PlayTarget) -> PlayTargetInfo {
        video_id, season, episode, episode_title, resume_at, label;
        kind: map_enum!(t.kind, AppUpNextKind => UpNextKind { Start, Resume, Next })
    }
}

fn map_profile(p: Profile) -> AccountProfile {
    let lock = p.lock.as_ref();
    map_struct!(p => AccountProfile {
        id, name, avatar, position;
        has_pin: lock.and_then(|l| l.pin_hash.as_ref()).is_some(),
        viewing_limit: lock.and_then(|l| l.viewing_limit),
        hide_unrated: lock.is_some_and(|l| l.hide_unrated),
    })
}

fn map_addon(a: polar_app::store::InstalledAddon) -> InstalledAddonInfo {
    let (serves_streams, serves_subtitles, catalog_count) = (
        crate::serves_resource(&a.manifest, "stream"),
        crate::serves_resource(&a.manifest, "subtitles"),
        a.manifest.catalogs.len() as u32,
    );
    map_struct!(a.manifest => InstalledAddonInfo {
        id, name, version, description, logo;
        manifest_url: a.manifest_url, disabled: a.disabled,
        serves_streams: serves_streams, serves_subtitles: serves_subtitles, catalog_count: catalog_count,
    })
}

/// Resolves `"original"` and `"same"` audio language settings to a concrete ISO code (or empty)
/// matching Desktop's `titleLanguages` (`src/lib/playback/titleLanguages.ts`).
fn resolve_audio_language(
    audio_language: &str,
    anime_audio_language: &str,
    is_anime: bool,
    original_language: Option<&str>,
) -> String {
    let orig = original_language.map(str::trim).filter(|s| !s.is_empty());
    if is_anime {
        let raw = if !anime_audio_language.is_empty() && anime_audio_language != "same" {
            anime_audio_language
        } else {
            audio_language
        };
        if raw.eq_ignore_ascii_case("original") {
            orig.unwrap_or("ja").to_owned()
        } else {
            raw.to_owned()
        }
    } else if audio_language.eq_ignore_ascii_case("original") {
        orig.unwrap_or("").to_owned()
    } else {
        audio_language.to_owned()
    }
}

/// Applies Desktop anime stream rules (`src/lib/net/queries.ts`): optionally filters 4K (`>= 2160p`)
/// streams and defaults unlabeled anime streams' audio language to `"ja"`.
fn apply_anime_stream_rules(streams: &mut Vec<polar_addon::RankedStream>, anime_no_4k: bool) -> u32 {
    let before = streams.len();
    if anime_no_4k {
        streams.retain(|r| r.quality.resolution.unwrap_or(0) < 2160);
    }
    let extra_hidden = (before - streams.len()) as u32;
    for r in streams.iter_mut() {
        if r.quality.languages.is_empty() {
            r.quality.languages.push("ja");
        }
    }
    extra_hidden
}

#[cfg(test)]
mod tests {
    use super::*;
    use polar_addon::{RankedStream, Stream, StreamQuality};

    #[test]
    fn resolves_original_audio_language_for_anime_and_non_anime() {
        assert_eq!(resolve_audio_language("original", "same", true, Some("ja")), "ja");
        assert_eq!(resolve_audio_language("original", "same", true, None), "ja");
        assert_eq!(resolve_audio_language("en", "original", true, Some("zh")), "zh");
        assert_eq!(resolve_audio_language("en", "original", true, None), "ja");
        assert_eq!(resolve_audio_language("en", "same", true, Some("ja")), "en");
        assert_eq!(resolve_audio_language("original", "same", false, Some("fr")), "fr");
        assert_eq!(resolve_audio_language("original", "same", false, None), "");
        assert_eq!(resolve_audio_language("en", "ja", false, Some("fr")), "en");
    }

    #[test]
    fn anime_stream_rules_filter_4k_and_default_unlabeled_to_ja() {
        let mk = |res: Option<u16>, langs: Vec<&'static str>| RankedStream {
            stream: Stream { url: Some("https://media.example.invalid/ep.mkv".into()), ..Default::default() },
            addon: "Addon".into(),
            quality: StreamQuality { resolution: res, languages: langs, direct: true, ..Default::default() },
            label: String::new(),
            request_id: None,
            file_episode: None,
            other_episode: false,
        };
        let mut streams = vec![mk(Some(2160), vec![]), mk(Some(1080), vec![]), mk(Some(1080), vec!["en"])];
        let hidden = apply_anime_stream_rules(&mut streams, true);
        assert_eq!(hidden, 1);
        assert_eq!(streams.len(), 2);
        assert_eq!(streams[0].quality.languages, vec!["ja"]);
        assert_eq!(streams[1].quality.languages, vec!["en"]);

        let mut streams_keep_4k = vec![mk(Some(2160), vec![]), mk(Some(1080), vec![])];
        let hidden2 = apply_anime_stream_rules(&mut streams_keep_4k, false);
        assert_eq!(hidden2, 0);
        assert_eq!(streams_keep_4k.len(), 2);
        assert_eq!(streams_keep_4k[0].quality.languages, vec!["ja"]);
    }

    fn poll_block_on<F: std::future::Future>(fut: F) -> F::Output {
        struct ThreadWaker(std::thread::Thread);
        impl std::task::Wake for ThreadWaker {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = std::task::Waker::from(Arc::new(ThreadWaker(std::thread::current())));
        let mut cx = std::task::Context::from_waker(&waker);
        let mut fut = std::pin::pin!(fut);
        loop {
            match fut.as_mut().poll(&mut cx) {
                std::task::Poll::Ready(out) => return out,
                std::task::Poll::Pending => std::thread::park(),
            }
        }
    }

    #[test]
    fn on_ffi_runtime_runs_deep_stack_work_off_small_caller_thread() {
        #[inline(never)]
        fn touch_stack_frames(depth: usize) -> u8 {
            let mut buf = [0u8; 16 * 1024];
            buf[0] = (depth & 0xff) as u8;
            buf[buf.len() - 1] = buf[0].wrapping_add(1);
            let acc = std::hint::black_box(&buf)[buf.len() - 1];
            if depth == 0 {
                acc
            } else {
                acc.wrapping_add(touch_stack_frames(depth - 1))
            }
        }

        // Simulate Swift's 512 KiB cooperative thread with an even tighter 256 KiB OS thread
        // and no ambient Tokio runtime. Inside `on_ffi_runtime`, touch >1.5 MiB of stack
        // (96 * 16 KiB), which would instantly overflow the caller thread if polled inline.
        let handle = std::thread::Builder::new()
            .name("tiny-host-thread".into())
            .stack_size(256 * 1024)
            .spawn(|| {
                poll_block_on(on_ffi_runtime(|| async move {
                    let worker_name = std::thread::current().name().unwrap_or("").to_owned();
                    let sum = touch_stack_frames(96);
                    (worker_name, sum)
                }))
            })
            .expect("spawn tiny host thread");

        let (worker_name, _sum) = handle.join().expect("on_ffi_runtime must run on 4 MiB worker stack");
        assert_eq!(worker_name, "polar-ffi-rt");
    }

    #[test]
    fn polar_client_async_futures_stay_tiny_on_caller_stack() {
        let root = std::env::temp_dir().join(format!("polar-ffi-future-size-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let client = PolarClient::new(
            ClientPaths {
                data_dir: root.join("data").to_string_lossy().into_owned(),
                cache_dir: root.join("cache").to_string_lossy().into_owned(),
                downloads_dir: root.join("downloads").to_string_lossy().into_owned(),
            },
            None,
            None,
        )
        .unwrap();

        let dev = || DeviceCapabilities {
            screen: 2160,
            prefer_screen: true,
            hdr: Some(true),
            dolby_vision: Some(true),
            hevc: Some(true),
            av1: Some(true),
            form: DeviceFormFactor::Phone,
        };

        let check = |name: &str, bytes: usize| {
            assert!(
                bytes <= 1024,
                "PolarClient::{name} outer future is {bytes} bytes (> 1024 B); inner state machine leaked onto caller stack"
            );
        };

        check("meta", std::mem::size_of_val(&client.meta("movie".into(), "tt0000001".into())));
        check("meta_rich", std::mem::size_of_val(&client.meta_rich("series".into(), "tt0000001".into())));
        check("catalog", std::mem::size_of_val(&client.catalog("movie".into(), "top".into(), 0, None)));
        check("search", std::mem::size_of_val(&client.search("dune".into())));
        check("sources", std::mem::size_of_val(&client.sources("movie".into(), "tt0000001".into(), dev(), None, None)));
        check(
            "sources_for_options",
            std::mem::size_of_val(&client.sources_for_options(
                "movie".into(),
                "tt0000001".into(),
                dev(),
                None,
                None,
                true,
                true,
            )),
        );
        check("anime_home", std::mem::size_of_val(&client.anime_home(true)));
        check("account_sync_now", std::mem::size_of_val(&client.account_sync_now()));
        check("calendar_episodes", std::mem::size_of_val(&client.calendar_episodes(true)));
        check("friends_list", std::mem::size_of_val(&client.friends_list()));
        check("tracker_import_library", std::mem::size_of_val(&client.tracker_import_library(TrackerKind::Trakt)));
        check("plan_episode_notifications", std::mem::size_of_val(&client.plan_episode_notifications(0)));

        // Also execute a real `PolarClient::meta` call from a bare 256 KiB OS thread.
        let client_for_thread = Arc::clone(&client);
        let res = std::thread::Builder::new()
            .name("tiny-meta-caller".into())
            .stack_size(256 * 1024)
            .spawn(move || poll_block_on(client_for_thread.meta("movie".into(), "other:1".into())))
            .expect("spawn tiny meta caller")
            .join()
            .expect("PolarClient::meta must complete safely from 256 KiB thread");
        assert!(matches!(res, Err(CoreError::Unsupported { .. })), "{res:?}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn on_ffi_runtime_propagates_panics_and_aborts_on_drop() {
        use std::future::Future;

        let panicked = std::panic::catch_unwind(|| {
            poll_block_on(on_ffi_runtime(|| async move {
                panic!("boom-from-ffi-worker");
            }));
        });
        assert!(panicked.is_err());

        // Dropping an in-flight future must abort the spawned task on ffi_runtime().
        let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
        let (dropped_tx, dropped_rx) = std::sync::mpsc::channel::<()>();
        struct NotifyOnDrop(std::sync::mpsc::Sender<()>);
        impl Drop for NotifyOnDrop {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }

        let mut fut = Box::pin(on_ffi_runtime(move || async move {
            let _guard = NotifyOnDrop(dropped_tx);
            let _ = started_tx.send(());
            std::future::pending::<()>().await;
        }));
        let waker = futures::task::noop_waker();
        let mut cx = std::task::Context::from_waker(&waker);
        assert!(fut.as_mut().poll(&mut cx).is_pending());
        started_rx.recv_timeout(std::time::Duration::from_secs(2)).expect("spawned task should start");
        drop(fut);
        dropped_rx.recv_timeout(std::time::Duration::from_secs(2)).expect("dropping outer future must abort task");
    }

    #[test]
    fn map_addon_exposes_manifest_logo() {
        let manifest = polar_addon::Manifest {
            id: "org.example.catalog".into(),
            version: "1.2.3".into(),
            name: "Example Addon".into(),
            description: Some("Example description".into()),
            logo: Some("https://addon.example.test/logo.png".into()),
            resources: vec![polar_addon::ManifestResource::Name("stream".into())],
            types: vec!["movie".into()],
            catalogs: vec![],
            id_prefixes: None,
            behavior_hints: None,
        };
        let info = map_addon(polar_app::store::InstalledAddon {
            manifest_url: "https://addon.example.test/manifest.json".into(),
            manifest,
            disabled: false,
        });
        assert_eq!(info.logo.as_deref(), Some("https://addon.example.test/logo.png"));
        assert!(info.serves_streams);
        assert!(!info.serves_subtitles);
        assert_eq!(info.catalog_count, 0);
    }
}
