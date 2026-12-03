//! UniFFI v1 [`PolarClient`] backed by [`polar_app::AppCore`] with foreign Keychain and event
//! callbacks for the native iOS/iPadOS (and future tvOS) SwiftUI apps.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Process-wide Tokio runtime backing synchronous FFI calls (such as `download_start` and
/// `download_resume`) that spawn background Tokio tasks from non-Tokio host threads (e.g. Swift's
/// main thread). Using a `OnceLock` ensures we never drop a Tokio runtime inside an async context.
fn ffi_runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("polar-ffi-rt")
            .enable_all()
            .build()
            .expect("polar-ffi Tokio runtime")
    })
}

use polar_account::{
    AuthSession, AvatarGroup, Profile, ProfileLockPatch, SecretsSyncState, SupabaseClient, SupabaseConfig, AVATARS,
};
use polar_addon::probe::{ProbeEvent, Readiness};
use polar_anime::{AnimeBrowseQuery, AnimeItem, AnimeRichDetails};
use polar_app::account::{AccountStatus, TvClaimOutcome};
use polar_app::calendar::CalendarEpisode;
use polar_app::catalog::{self, CardShape as AppCardShape, ShelfKind as AppShelfKind};
use polar_app::downloads::{DownloadItem, DownloadState, DownloadsStorageInfo, StartDownloadRequest};
use polar_app::platform::{AppEvent, ArcSecretStore, EventSink, PlatformPaths, SecretStore, StoreError};
use polar_app::playback::{self, DeviceForm, DeviceProfile, MatchContext, UpNextKind as AppUpNextKind};
use polar_app::playlists::{Playlist, PlaylistItem};
use polar_app::{AppCore, AppError};
use polar_library::export::{Export, ExportPlaylist, ExportPlaylistItem};
use polar_library::keychain::Chunked;
use polar_library::vault::Place;
use polar_library::LibraryItem;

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

struct ForeignSecretStore(Arc<dyn KeychainStore>);

impl SecretStore for ForeignSecretStore {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.0.get(name.to_owned()).map_err(|e| match e {
            KeychainError::Unavailable { message } => StoreError::Unavailable(message),
            KeychainError::Failed { message } => StoreError::Failed(message),
        })
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), StoreError> {
        self.0.set(name.to_owned(), value.to_vec()).map_err(|e| match e {
            KeychainError::Unavailable { message } => StoreError::Unavailable(message),
            KeychainError::Failed { message } => StoreError::Failed(message),
        })
    }

    fn delete(&self, name: &str) -> Result<(), StoreError> {
        self.0.delete(name.to_owned()).map_err(|e| match e {
            KeychainError::Unavailable { message } => StoreError::Unavailable(message),
            KeychainError::Failed { message } => StoreError::Failed(message),
        })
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
        match p {
            Place::Keychain => Self::Keychain,
            Place::File => Self::File,
            Place::Unreadable => Self::Unreadable,
        }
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
        Self {
            resolution: q.resolution,
            hdr: q.hdr,
            hdr10_plus: q.hdr10_plus,
            dolby_vision: q.dolby_vision,
            codec: q.codec.map(str::to_owned),
            size_bytes: q.size_bytes,
            low_quality_source: q.low_quality_source,
            languages: q.languages.iter().map(|l| (*l).to_owned()).collect(),
            tags: q.tags.iter().map(|t| (*t).to_owned()).collect(),
            source: q.source.clone(),
        }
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
    account_config: RwLock<Option<SupabaseConfig>>,
    secret_store: ArcSecretStore,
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
        let secret_store = match secrets {
            Some(s) => ArcSecretStore::new(Arc::new(ForeignSecretStore(s))),
            None => ArcSecretStore::unavailable(),
        };
        let event_sink: Arc<dyn EventSink> = match events {
            Some(e) => Arc::new(ForeignEventSink(e)),
            None => Arc::new(polar_app::NoopEventSink),
        };
        let core = AppCore::open(app_paths, secret_store.clone(), event_sink)?;
        Ok(Arc::new(Self { core, account_config: RwLock::new(None), secret_store }))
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
        self.core
            .home_shelves()
            .into_iter()
            .map(|s| Shelf {
                key: s.key,
                kind: match s.kind {
                    AppShelfKind::Catalog => ShelfKind::Catalog,
                    AppShelfKind::Because => ShelfKind::Because,
                },
                content_type: s.content_type,
                catalog_id: s.catalog_id,
                genre: s.genre,
                seed_id: s.seed_id,
                title: s.title,
                shape: match s.shape {
                    AppCardShape::Poster => CardShape::Poster,
                    AppCardShape::Landscape => CardShape::Landscape,
                },
            })
            .collect()
    }

    pub fn discover_catalogs(&self, kind: String) -> Vec<CatalogInfo> {
        catalog::discover_catalogs(&kind)
            .into_iter()
            .map(|c| CatalogInfo { id: c.id, kind: c.kind, title: c.title })
            .collect()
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
        let items = self.core.catalog(&kind, &id, skip, genre.as_deref()).await?;
        Ok(items.into_iter().map(Card::from).collect())
    }

    pub async fn recommend(&self, kind: String, id: String) -> Result<Vec<Card>, CoreError> {
        let items = self.core.recommend(&kind, &id).await?;
        Ok(items.into_iter().map(Card::from).collect())
    }

    pub async fn search(&self, query: String) -> Result<SearchResponse, CoreError> {
        let res = self.core.search(&query).await?;
        Ok(SearchResponse {
            movies: res.movies.into_iter().map(Card::from).collect(),
            series: res.series.into_iter().map(Card::from).collect(),
            people: res
                .people
                .into_iter()
                .map(|p| PersonResult { id: p.id, name: p.name, photo: p.photo, known_for: p.known_for })
                .collect(),
        })
    }

    pub async fn meta(&self, kind: String, id: String) -> Result<Title, CoreError> {
        Ok(self.core.meta(&kind, &id).await?.into())
    }

    pub async fn meta_rich(&self, kind: String, id: String) -> Result<TitleRichInfo, CoreError> {
        let meta = self.core.meta(&kind, &id).await?;
        let people = meta
            .people
            .iter()
            .map(|p| TitlePersonInfo {
                name: p.name.clone(),
                character: p.character.clone(),
                photo: p.photo.clone(),
                tmdb_id: p.tmdb_id,
            })
            .collect();
        let crew = meta
            .crew
            .iter()
            .map(|p| TitlePersonInfo {
                name: p.name.clone(),
                character: p.character.clone(),
                photo: p.photo.clone(),
                tmdb_id: p.tmdb_id,
            })
            .collect();
        let extras = meta
            .extras
            .iter()
            .map(|e| TitleExtraVideo { name: e.name.clone(), kind: e.kind.clone(), key: e.key.clone() })
            .collect();
        let collection =
            meta.details.collection.as_ref().map(|c| TitleCollectionRef { id: c.id, name: c.name.clone() });
        let tagline = meta.details.tagline.clone();
        let status = meta.details.status.clone();
        let released = meta.details.released.clone();
        let original_language = meta.details.original_language.clone();
        let original_title = meta.details.original_title.clone();
        let studios = meta.details.studios.clone();
        let writers = meta.details.writers.clone();
        let tmdb_id = meta.details.tmdb_id;
        let trailer_yt_id = meta.trailer_yt_id.clone();
        Ok(TitleRichInfo {
            title: meta.into(),
            tagline,
            status,
            released,
            original_language,
            original_title,
            studios,
            writers,
            tmdb_id,
            collection,
            people,
            crew,
            trailer_yt_id,
            extras,
        })
    }

    pub async fn person(&self, tmdb_id: u64) -> Result<PersonPageInfo, CoreError> {
        let page = self.core.indexer().person(tmdb_id).await?;
        Ok(PersonPageInfo {
            id: page.id,
            name: page.name,
            photo: page.photo,
            biography: page.biography,
            born: page.born,
            died: page.died,
            birthplace: page.birthplace,
            known_for: page.known_for,
            acting: page.acting.into_iter().map(Card::from).collect(),
            directing: page.directing.into_iter().map(Card::from).collect(),
            writing: page.writing.into_iter().map(Card::from).collect(),
            roles: page
                .roles
                .into_iter()
                .map(|r| PersonRoleInfo { id: r.id, list: r.list, name: r.name, episodes: r.episodes })
                .collect(),
        })
    }

    pub async fn collection(&self, collection_id: u64) -> Result<Vec<Card>, CoreError> {
        let items = self.core.indexer().collection(collection_id).await?;
        Ok(items.into_iter().map(Card::from).collect())
    }

    pub async fn smart_search(&self, query: String, limit: u32) -> Vec<Card> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let k = (limit as usize).clamp(1, 50);
        self.core.smart_search.search(trimmed, k).await.into_iter().map(|h| Card::from(h.to_meta_preview())).collect()
    }

    pub async fn episode_orders(&self, imdb_id: String) -> Result<Vec<EpisodeOrderOption>, CoreError> {
        let list = self.core.indexer().episode_orders(&imdb_id).await?;
        Ok(list
            .into_iter()
            .map(|o| EpisodeOrderOption {
                id: o.id,
                name: o.name,
                kind: o.kind,
                description: o.description,
                episode_count: o.episode_count,
                group_count: o.group_count,
            })
            .collect())
    }

    pub async fn episode_order(&self, imdb_id: String, group_id: String) -> Result<EpisodeOrderResult, CoreError> {
        let ord = self.core.indexer().episode_order(&imdb_id, &group_id).await?;
        Ok(EpisodeOrderResult {
            id: ord.id,
            name: ord.name,
            kind: ord.kind,
            groups: ord
                .groups
                .into_iter()
                .map(|g| EpisodeOrderGroupInfo { name: g.name, episodes: g.episodes })
                .collect(),
        })
    }

    pub fn addon_catalogs(&self) -> Vec<AddonCatalogInfo> {
        let mut out = Vec::new();
        for addon in self.core.addons() {
            if addon.disabled {
                continue;
            }
            for cat in &addon.manifest.catalogs {
                if cat.extra.iter().any(|e| e.is_required) {
                    continue;
                }
                let genres = cat.extra("genre").and_then(|e| e.options.clone()).unwrap_or_default();
                let supports_skip = cat.extra("skip").is_some();
                out.push(AddonCatalogInfo {
                    manifest_url: addon.manifest_url.clone(),
                    addon_name: addon.manifest.name.clone(),
                    kind: cat.ty.clone(),
                    catalog_id: cat.id.clone(),
                    title: cat.name.clone().unwrap_or_else(|| cat.id.clone()),
                    genres,
                    supports_skip,
                });
            }
        }
        out
    }

    pub async fn addon_catalog(
        &self,
        manifest_url: String,
        kind: String,
        catalog_id: String,
        skip: u32,
        genre: Option<String>,
    ) -> Result<Vec<Card>, CoreError> {
        let base = polar_addon::AddonClient::base_url(&manifest_url);
        let skip_str = skip.to_string();
        let mut extra: Vec<(&str, &str)> = Vec::new();
        if let Some(ref g) = genre {
            let trimmed = g.trim();
            if !trimmed.is_empty() {
                extra.push(("genre", trimmed));
            }
        }
        if skip > 0 {
            extra.push(("skip", &skip_str));
        }
        let items = self.core.addons.catalog(base, &kind, &catalog_id, &extra).await?;
        Ok(items.into_iter().map(Card::from).collect())
    }

    pub async fn ratings(&self, imdb_id: String, kind: String) -> TitleRatings {
        let r = self.core.ratings(&imdb_id, &kind).await;
        TitleRatings {
            rotten_tomatoes: r.rotten_tomatoes,
            audience: r.audience,
            metacritic: r.metacritic,
            letterboxd: r.letterboxd,
            trakt: r.trakt,
            imdb: r.imdb,
            imdb_votes: r.imdb_votes,
            tmdb: r.tmdb,
            mal: r.mal,
            awards: r.awards,
            rated: r.rated,
        }
    }

    /// Every rated episode of the show `imdb_id` (IMDb's, specials left out); empty when none are known.
    pub async fn episode_ratings(&self, imdb_id: String) -> Vec<EpisodeRatingInfo> {
        polar_app::episode_ratings::get(&imdb_id)
            .await
            .into_iter()
            .map(|r| EpisodeRatingInfo { season: r.season, episode: r.episode, rating: r.rating, votes: r.votes })
            .collect()
    }

    pub async fn trailer(&self, imdb_id: String) -> Option<TrailerVideo> {
        self.core.trailer(&imdb_id).await.map(|t| TrailerVideo { name: t.name, url: t.url, quality: t.quality })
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
        let settings = self.core.settings();
        let effective_audio =
            if is_anime && !settings.anime_audio_language.is_empty() && settings.anime_audio_language != "same" {
                settings.anime_audio_language.clone()
            } else {
                settings.audio_language.clone()
            };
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
                form: match device.form {
                    DeviceFormFactor::Phone => DeviceForm::Phone,
                    DeviceFormFactor::Tablet => DeviceForm::Tablet,
                    DeviceFormFactor::Desktop => DeviceForm::Desktop,
                    DeviceFormFactor::Tv => DeviceForm::Tv,
                },
            },
            connection_mbps,
            runtime_sec,
            audio_language: effective_audio,
            preferred_tags: settings.source_auto_tags,
            now_ms: polar_app::store::now(),
            ..MatchContext::default()
        };
        let (scored, meta) = self.core.scored_sources(&kind, &video_id, &ctx).await;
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
    }

    pub async fn subtitles(&self, kind: String, video_id: String) -> Vec<SubtitleTrack> {
        self.core
            .subtitles(&kind, &video_id)
            .await
            .into_iter()
            .map(|s| SubtitleTrack { addon: s.addon, id: s.id, lang: s.lang, url: s.url })
            .collect()
    }

    pub async fn skip_segments(&self, video_id: String) -> Result<SkipSegments, CoreError> {
        let seg = self.core.skip_segments(&video_id).await?;
        let map_span = |s: polar_app::introdb::Span| SkipSpan { start: s.start, end: s.end };
        Ok(SkipSegments {
            intro: seg.intro.map(map_span),
            recap: seg.recap.map(map_span),
            outro: seg.outro.map(map_span),
            post_credits: seg.post_credits.map(map_span),
        })
    }

    pub async fn seek_previews(
        &self,
        video_id: String,
        duration_ms: u64,
    ) -> Result<Option<SeekPreviewTrack>, CoreError> {
        let track = self.core.seek_previews(&video_id, duration_ms).await?;
        Ok(track.map(|t| SeekPreviewTrack {
            cues: t
                .cues
                .into_iter()
                .map(|c| SeekCue {
                    start_ms: c.start_ms,
                    end_ms: c.end_ms,
                    sheet: c.sheet,
                    x: c.x,
                    y: c.y,
                    w: c.w,
                    h: c.h,
                })
                .collect(),
            source_duration_ms: t.source_duration_ms,
        }))
    }

    pub async fn probe_stream(
        &self,
        url: String,
        headers: Vec<Header>,
        probe_id: Option<u32>,
        is_user_link: bool,
    ) -> Result<String, CoreError> {
        let map: HashMap<String, String> = headers.into_iter().map(|h| (h.name, h.value)).collect();
        Ok(self.core.probe_stream(&url, &map, probe_id, is_user_link).await?)
    }

    pub async fn stream_ready(&self, url: String, headers: Vec<Header>) -> StreamReadiness {
        let map: HashMap<String, String> = headers.into_iter().map(|h| (h.name, h.value)).collect();
        match self.core.stream_ready(&url, &map).await {
            Readiness::Ready { .. } => StreamReadiness::Ready,
            Readiness::Slow { .. } => StreamReadiness::Slow,
            Readiness::NotReady { .. } => StreamReadiness::NotReady,
            Readiness::Unchecked => StreamReadiness::Unchecked,
        }
    }

    pub fn play_target_for_movie(&self, meta_id: String) -> PlayTargetInfo {
        map_play_target(self.core.play_target("movie", &meta_id, None))
    }

    pub async fn play_target_for_series(&self, meta_id: String) -> Result<PlayTargetInfo, CoreError> {
        let meta = self.core.meta("series", &meta_id).await?;
        Ok(map_play_target(self.core.play_target("series", &meta_id, Some(&meta))))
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
        let manifest = self.core.addon_preview(&url).await?;
        Ok(map_addon(polar_app::store::InstalledAddon { manifest_url: url, manifest, disabled: false }))
    }

    pub async fn addon_install(&self, url: String) -> Result<InstalledAddonInfo, CoreError> {
        Ok(map_addon(self.core.addon_install(&url).await?))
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
        Ok(moved)
    }

    pub async fn addon_refresh(&self, manifest_url: String) -> Result<InstalledAddonInfo, CoreError> {
        let was_disabled =
            self.core.addons().into_iter().find(|a| a.manifest_url == manifest_url).is_some_and(|a| a.disabled);
        let mut refreshed = self.core.addon_install(&manifest_url).await?;
        if was_disabled {
            let _ = self.core.addon_set_disabled(&manifest_url, true);
            refreshed.disabled = true;
        }
        Ok(map_addon(refreshed))
    }

    // --- Settings ---

    pub fn settings_json(&self) -> Result<String, CoreError> {
        serde_json::to_string(&self.core.settings()).map_err(|e| CoreError::Storage { message: e.to_string() })
    }

    pub fn update_settings_json(&self, json: String) -> Result<(), CoreError> {
        let _rt = ffi_runtime().enter();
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
        let _rt = ffi_runtime().enter();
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
        let _rt = ffi_runtime().enter();
        Ok(self.core.set_tmdb(key, language)?)
    }

    // --- Accounts, Multi-Profile & Encrypted Sync ---

    pub fn configure_account(&self, url: String, publishable_key: String) -> bool {
        let _rt = ffi_runtime().enter();
        let ok = self.core.configure_account(&url, &publishable_key);
        let cfg = if ok { SupabaseConfig::normalized(&url, &publishable_key) } else { None };
        *self.account_config.write().unwrap_or_else(PoisonError::into_inner) = cfg;
        ok
    }

    pub fn account_status(&self) -> AccountStatusInfo {
        map_account_status(self.core.account_status())
    }

    pub async fn account_send_code(&self, email: String, captcha_token: Option<String>) -> Result<(), CoreError> {
        Ok(self.core.account_send_code(&email, captcha_token.as_deref()).await?)
    }

    pub async fn account_verify_code(&self, email: String, code: String) -> Result<AccountStatusInfo, CoreError> {
        Ok(map_account_status(self.core.account_verify_code(&email, &code).await?))
    }

    pub async fn account_tv_start(&self, device_label: String) -> Result<TvCodeRequest, CoreError> {
        let req = self.core.account_tv_start(&device_label).await?;
        Ok(TvCodeRequest {
            formatted_code: polar_account::format_tv_code(&req.code),
            code: req.code,
            poll: req.poll,
            expires_at_ms: req.expires_at_ms,
        })
    }

    pub async fn account_tv_claim(&self, poll: String) -> Result<TvClaimStatus, CoreError> {
        Ok(match self.core.account_tv_claim(&poll).await? {
            TvClaimOutcome::Pending => TvClaimStatus::Pending,
            TvClaimOutcome::Denied => TvClaimStatus::Denied,
            TvClaimOutcome::Expired => TvClaimStatus::Expired,
            TvClaimOutcome::Approved(st) => TvClaimStatus::Approved { status: map_account_status(st) },
        })
    }

    pub async fn account_tv_look(&self, code: String) -> Result<String, CoreError> {
        Ok(self.core.account_tv_look(&code).await?)
    }

    pub async fn account_tv_answer(&self, code: String, approve: bool) -> Result<(), CoreError> {
        Ok(self.core.account_tv_answer(&code, approve).await?)
    }

    pub async fn account_refresh_profiles(&self) -> Result<Vec<AccountProfile>, CoreError> {
        Ok(self.core.account_refresh_profiles().await?.into_iter().map(map_profile).collect())
    }

    pub async fn account_create_profile(
        &self,
        name: String,
        avatar: Option<String>,
    ) -> Result<AccountProfile, CoreError> {
        Ok(map_profile(self.core.account_create_profile(&name, avatar.as_deref()).await?))
    }

    pub async fn account_update_profile(
        &self,
        profile_id: String,
        name: Option<String>,
        avatar: Option<String>,
    ) -> Result<AccountProfile, CoreError> {
        Ok(map_profile(self.core.account_update_profile(&profile_id, name.as_deref(), avatar.as_deref()).await?))
    }

    pub async fn account_delete_profile(&self, profile_id: String) -> Result<AccountStatusInfo, CoreError> {
        Ok(map_account_status(self.core.account_delete_profile(&profile_id).await?))
    }

    pub async fn account_select_profile(
        &self,
        profile_id: String,
        import_local: bool,
    ) -> Result<AccountStatusInfo, CoreError> {
        Ok(map_account_status(self.core.account_select_profile(&profile_id, import_local).await?))
    }

    /// Verifies a 4-digit profile PIN against the cached PBKDF2-HMAC-SHA256 hash.
    /// Returns `true` when the profile has no PIN lock or the PIN matches.
    pub fn account_verify_profile_pin(&self, profile_id: String, pin: String) -> bool {
        let status = self.core.account_status();
        let Some(profile) = status.profiles.iter().find(|p| p.id == profile_id) else {
            return false;
        };
        let Some(stored_hash) = profile.lock.as_ref().and_then(|l| l.pin_hash.as_deref()) else {
            return true;
        };
        polar_account::verify_pin(&pin, stored_hash)
    }

    /// Updates a profile's PIN lock (`Keep` / `Set(4-digit pin)` / `Clear`), viewing age limit
    /// (`None` or `Some(0)` clears; `1..=21` sets), and `hide_unrated` flag on Supabase, then
    /// refreshes the cached profile list.
    pub async fn account_update_profile_lock(
        &self,
        profile_id: String,
        pin: ProfilePinUpdate,
        viewing_limit: Option<u8>,
        hide_unrated: bool,
    ) -> Result<AccountProfile, CoreError> {
        let cfg = self.account_config.read().unwrap_or_else(PoisonError::into_inner).clone().ok_or_else(|| {
            CoreError::Unsupported { message: "Account server is not configured in this build.".into() }
        })?;
        let pin_hash = match pin {
            ProfilePinUpdate::Keep => None,
            ProfilePinUpdate::Clear => Some(None),
            ProfilePinUpdate::Set { pin } => {
                let hash = polar_account::hash_pin(&pin).map_err(|message| CoreError::Unsupported { message })?;
                Some(Some(hash))
            }
        };
        let normalized_limit = match viewing_limit {
            None | Some(0) => None,
            Some(age) if (1..=21).contains(&age) => Some(age),
            Some(_) => {
                return Err(CoreError::Unsupported { message: "Viewing limit must be between 1 and 21.".into() });
            }
        };
        let patch = ProfileLockPatch {
            pin_hash,
            viewing_limit: Some(normalized_limit),
            hide_unrated: Some(normalized_limit.is_some() && hide_unrated),
        };

        let chunked = Chunked::new(self.secret_store.clone(), 1 << 20);
        let session_bytes = chunked
            .get("polar.account.session")
            .ok()
            .flatten()
            .ok_or_else(|| CoreError::Unsupported { message: "Sign in to update profile locks.".into() })?;
        let session: AuthSession = serde_json::from_slice(&session_bytes)
            .map_err(|_| CoreError::Unsupported { message: "Sign in to update profile locks.".into() })?;

        let client = SupabaseClient::new(cfg, polar_addon::shared_http_client());
        let now_sec = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let access_token = if session.needs_refresh(now_sec) {
            let refreshed = client
                .refresh_session(&session.refresh_token)
                .await
                .map_err(|e| CoreError::Network { message: e.to_string() })?;
            if let Ok(bytes) = serde_json::to_vec(&refreshed) {
                let _ = chunked.set("polar.account.session", &bytes);
            }
            refreshed.access_token
        } else {
            session.access_token
        };

        let updated = client.update_profile_lock(&access_token, &profile_id, &patch).await.map_err(|e| match e {
            polar_account::AccountError::Network(message) => CoreError::Network { message },
            other => CoreError::Unsupported { message: other.to_string() },
        })?;
        // Refresh AppCore's cached profile list so `account_status()` and `account.json` reflect the change immediately.
        let _ = self.core.account_refresh_profiles().await;
        Ok(map_profile(updated))
    }

    pub async fn account_sign_out(&self, flush_first: bool) -> Result<AccountStatusInfo, CoreError> {
        Ok(map_account_status(self.core.account_sign_out(flush_first).await?))
    }

    pub async fn account_sync_now(&self) -> Result<AccountSyncResult, CoreError> {
        Ok(map_sync_summary(self.core.account_sync_now().await?))
    }

    pub fn account_set_passphrase(&self, passphrase: String) -> Result<(), CoreError> {
        Ok(self.core.account_set_passphrase(&passphrase)?)
    }

    pub async fn account_unlock_passphrase(&self, passphrase: String) -> Result<AccountSyncResult, CoreError> {
        Ok(map_sync_summary(self.core.account_unlock_passphrase(&passphrase).await?))
    }

    pub fn account_remove_passphrase(&self) -> Result<(), CoreError> {
        Ok(self.core.account_remove_passphrase()?)
    }

    pub fn account_setup_sources(&self) -> Vec<SetupSourceInfo> {
        self.core
            .account_setup_sources()
            .into_iter()
            .map(|s| SetupSourceInfo {
                space_id: s.space_id,
                label: s.label,
                key_count: s.key_count,
                addon_count: s.addon_count,
            })
            .collect()
    }

    pub async fn account_copy_setup(&self, from_space_id: String) -> Result<Vec<String>, CoreError> {
        Ok(self.core.account_copy_setup(&from_space_id).await?)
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
        let entries = self.core.progress_for(&meta_id);
        let mut changed = false;
        for entry in entries {
            if self.core.mark_unwatched(&entry.video_id)? {
                changed = true;
            }
        }
        Ok(changed)
    }

    /// Exports the active space's library, watch history, anime links, and playlists as JSON.
    pub fn export_library_json(&self) -> Result<String, CoreError> {
        let playlists: Vec<ExportPlaylist> = self
            .core
            .playlists()
            .into_iter()
            .map(|p| ExportPlaylist {
                id: p.id,
                name: p.name,
                items: p
                    .items
                    .into_iter()
                    .map(|i| ExportPlaylistItem { id: i.id, ty: i.ty, name: i.name, poster: i.poster })
                    .collect(),
                updated_at: p.updated_at,
            })
            .collect();
        let space = {
            let store = self.core.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            store.data.space().cloned().unwrap_or_default()
        };
        let export = Export::of(&space, playlists, polar_app::store::now());
        serde_json::to_string_pretty(&export).map_err(|e| CoreError::Storage { message: e.to_string() })
    }

    /// Imports a Polarity JSON backup into the active space, preserving newer local records.
    pub fn import_library_json(&self, json: String) -> Result<LibraryImportSummary, CoreError> {
        let export = Export::read(&json).map_err(|message| CoreError::Unsupported { message })?;
        let playlists_to_import = export.playlists.clone();
        let at = polar_app::store::now();
        let mut counts = (0usize, 0usize, 0usize);
        self.core.persist_now(|data| {
            counts = export.import_into(data.space_mut(), at);
        })?;
        let mut imported_playlists = 0u32;
        for pl in playlists_to_import {
            let existing = self.core.playlists().into_iter().find(|p| p.name.eq_ignore_ascii_case(&pl.name));
            let target_id = if let Some(found) = existing {
                found.id
            } else if let Ok(created) = self.core.playlist_create(&pl.name, None) {
                imported_playlists += 1;
                created.id
            } else {
                continue;
            };
            for item in pl.items {
                let _ = self.core.playlist_add_item(
                    &target_id,
                    PlaylistItem { id: item.id, ty: item.ty, name: item.name, poster: item.poster },
                );
            }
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
        let h = self.core.anime_home(include_evergreen).await?;
        Ok(AnimeHomeFeed {
            season: h.season.into_iter().map(map_anime_item).collect(),
            trending: h.trending.into_iter().map(map_anime_item).collect(),
            upcoming: h.upcoming.into_iter().map(map_anime_item).collect(),
            top: h.top.into_iter().map(map_anime_item).collect(),
            popular: h.popular.into_iter().map(map_anime_item).collect(),
            movies: h.movies.into_iter().map(map_anime_item).collect(),
        })
    }

    pub async fn anime_schedule(&self, day: Option<String>) -> Result<Vec<AnimeCard>, CoreError> {
        let items = self.core.anime_schedule(day.as_deref()).await?;
        Ok(items.into_iter().map(map_anime_item).collect())
    }

    pub async fn anime_browse(&self, filter: AnimeBrowseFilter) -> Result<AnimeBrowseResult, CoreError> {
        self.anime_browse_tagged(filter, String::new()).await
    }

    pub async fn anime_browse_tagged(
        &self,
        filter: AnimeBrowseFilter,
        tag: String,
    ) -> Result<AnimeBrowseResult, CoreError> {
        let q = AnimeBrowseQuery {
            search: filter.search,
            genre: filter.genre,
            tag,
            season: filter.season,
            year: filter.year,
            format: filter.format,
            status: filter.status,
            sort: filter.sort,
            page: if filter.page == 0 { 1 } else { filter.page },
        };
        let page = self.core.anime_browse(&q).await?;
        Ok(AnimeBrowseResult {
            items: page.items.into_iter().map(map_anime_item).collect(),
            has_next_page: page.has_next_page,
        })
    }

    pub async fn anime_show_info(&self, id: String) -> AnimeShowIdentity {
        let info = self.core.anime_show_info(&id).await;
        AnimeShowIdentity {
            is_anime: info.is_anime,
            mal_id: info.mal_id,
            anilist_id: info.anilist_id,
            kitsu_id: info.kitsu_id,
            imdb_id: info.imdb_id,
            seasons: info
                .seasons
                .into_iter()
                .map(|m| AnimeSeasonMapping {
                    anilist_id: m.anilist_id,
                    mal_id: m.mal_id,
                    kitsu_id: m.kitsu_id,
                    imdb_id: m.imdb_id,
                    season: m.season.and_then(|s| s.tmdb.or(s.tvdb)),
                    title: m.ty,
                    tmdb_season: m.season.and_then(|s| s.tmdb),
                    tvdb_season: m.season.and_then(|s| s.tvdb),
                    episode_offset: m.episode_offset.and_then(|o| o.tmdb.or(o.tvdb)),
                })
                .collect(),
        }
    }

    pub async fn anime_details(
        &self,
        anilist_id: Option<u32>,
        mal_id: Option<u32>,
    ) -> Result<AnimeDetailsInfo, CoreError> {
        Ok(map_anime_details(self.core.anime_details(anilist_id, mal_id).await?))
    }

    pub async fn anime_episode_flags(&self, mal_id: u32, titles: Vec<String>) -> AnimeEpisodeFlagsInfo {
        let flags = self.core.anime_episode_flags(mal_id, &titles).await;
        AnimeEpisodeFlagsInfo {
            filler: flags.filler,
            recap: flags.recap,
            source: flags.source.map(|s| match s {
                polar_anime::Source::Jikan => "jikan".into(),
                polar_anime::Source::AnimeFillerList => "animefillerlist".into(),
            }),
        }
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
        let req = StartDownloadRequest {
            meta_id: input.meta_id,
            ty: input.kind,
            video_id: input.video_id,
            name: input.name,
            poster: input.poster,
            background: input.background,
            season: input.season,
            episode: input.episode,
            episode_title: input.episode_title,
            quality: input.quality,
            url: input.url,
            headers: input.headers.into_iter().map(|h| (h.name, h.value)).collect(),
        };
        Ok(map_download(self.core.download_start(req)?))
    }

    pub fn download_pause(&self, video_id: String) {
        let _rt = ffi_runtime().enter();
        self.core.download_pause(&video_id);
    }

    pub fn download_resume(&self, video_id: String) {
        let _rt = ffi_runtime().enter();
        self.core.download_resume(&video_id);
    }

    pub fn download_delete(&self, video_id: String) -> bool {
        let _rt = ffi_runtime().enter();
        self.core.download_delete(&video_id)
    }

    pub fn downloads_storage(&self) -> DownloadsStorageSummary {
        map_downloads_storage(self.core.downloads_storage())
    }

    // --- Calendar ---

    pub async fn calendar_episodes(&self, include_all: bool) -> Vec<CalendarEntryInfo> {
        self.core.calendar_episodes(include_all).await.into_iter().map(map_calendar_entry).collect()
    }

    // --- Watch Parties ---

    pub fn party_state(&self) -> Option<PartySnapshot> {
        let st = self.core.party_state()?;
        let exp = self.core.party_expected_position();
        Some(social::map_party_state(st, exp, |id| self.core.party_behind(id)))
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
        Ok(social::map_socket_plan(self.core.party_socket_plan().await?))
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
        let (_, out) = self.core.party_act(patch);
        social::map_outbound(out)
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
        let (_, out) = self.core.party_send_reaction(&emoji);
        social::map_outbound(out)
    }

    pub fn party_send_chat(&self, text: String) -> PartyOutboundFrames {
        let (_, out) = self.core.party_send_chat(&text);
        social::map_outbound(out)
    }

    pub fn party_sync_now(&self) {
        self.core.party_sync_now();
    }

    pub fn party_sync_everyone(&self, position: Option<f64>) -> PartyOutboundFrames {
        let (_, out) = self.core.party_sync_everyone(position);
        social::map_outbound(out)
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
        Ok(self.core.friends_settings().await?.map(social::map_friend_settings))
    }

    pub async fn friends_set_enabled(&self, enabled: bool) -> Result<Option<FriendSettingsInfo>, CoreError> {
        Ok(self.core.friends_set_enabled(enabled).await?.map(social::map_friend_settings))
    }

    pub async fn friends_set_privacy(&self, online: bool, watching: bool, joinable: bool) -> Result<(), CoreError> {
        Ok(self.core.friends_set_privacy(online, watching, joinable).await?)
    }

    pub async fn friends_reset_code(&self) -> Result<String, CoreError> {
        Ok(self.core.friends_reset_code().await?)
    }

    pub async fn friends_list(&self) -> Result<Vec<FriendItem>, CoreError> {
        Ok(self.core.friends_list().await?.into_iter().map(social::map_friend_entry).collect())
    }

    pub async fn friends_request(&self, code: String) -> Result<FriendRequestOutcome, CoreError> {
        Ok(social::map_friend_request_result(self.core.friends_request(&code).await?))
    }

    pub async fn friends_respond(&self, other_id: String, accept: bool) -> Result<(), CoreError> {
        Ok(self.core.friends_respond(&other_id, accept).await?)
    }

    pub async fn friends_remove(&self, other_id: String) -> Result<(), CoreError> {
        Ok(self.core.friends_remove(&other_id).await?)
    }

    pub async fn friends_block(&self, other_id: String) -> Result<(), CoreError> {
        Ok(self.core.friends_block(&other_id).await?)
    }

    pub async fn friends_unblock(&self, other_id: String) -> Result<(), CoreError> {
        Ok(self.core.friends_unblock(&other_id).await?)
    }

    pub async fn friends_invite(&self, other_id: String, party_code: String) -> Result<(), CoreError> {
        Ok(self.core.friends_invite(&other_id, &party_code).await?)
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
        Ok(self.core.tracker_unlink(social::to_tracker_service(service)).await?)
    }

    pub async fn tracker_start_device_sign_in(&self, service: TrackerKind) -> Result<TrackerDeviceCodeInfo, CoreError> {
        Ok(social::map_device_code(self.core.tracker_start_device_sign_in(social::to_tracker_service(service)).await?))
    }

    pub async fn tracker_poll_device_sign_in(
        &self,
        service: TrackerKind,
        device_code: String,
    ) -> Result<TrackerDevicePollState, CoreError> {
        Ok(social::map_device_poll(
            self.core.tracker_poll_device_sign_in(social::to_tracker_service(service), &device_code).await?,
        ))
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
        Ok(social::map_tracker_status(
            self.core.tracker_finish_oauth(social::to_tracker_service(service), &callback_or_token).await?,
        ))
    }

    pub async fn trackers_scrobble(&self, input: ScrobbleInput) -> u32 {
        self.core.trackers_scrobble(social::to_scrobble_payload(input)).await
    }

    pub async fn trackers_rate(&self, kind: String, meta_id: String, score_10: u8) -> u32 {
        self.core.trackers_rate(&kind, &meta_id, score_10).await
    }

    pub async fn tracker_import_library(&self, service: TrackerKind) -> Result<TrackerImportResult, CoreError> {
        let summary = self.core.tracker_import_library(social::to_tracker_service(service)).await?;
        Ok(social::map_import_summary(service, summary))
    }

    // --- Notifications ---

    pub async fn plan_episode_notifications(&self, now_ms: i64) -> Vec<PlannedNotificationInfo> {
        self.core.plan_episode_notifications(now_ms).await.into_iter().map(social::map_planned_note).collect()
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
    fn sanitize_text(&self, input: &str) -> String {
        let extra = [
            self.core.paths.data_dir.to_string_lossy().into_owned(),
            self.core.paths.cache_dir.to_string_lossy().into_owned(),
            self.core.paths.downloads_dir.to_string_lossy().into_owned(),
        ];
        redact_diagnostics_text(input, &extra)
    }
}

/// Strictly redacts filesystem paths, emails, URL credentials/tokens, and private LAN IPs
/// from diagnostics text before it crosses to UI / clipboard / share sheets (AGENTS.md rule 10).
pub(crate) fn redact_diagnostics_text(input: &str, extra_paths: &[String]) -> String {
    let mut out = input.to_owned();
    for path in extra_paths {
        if !path.is_empty() {
            out = out.replace(path.as_str(), "[redacted-path]");
        }
    }
    let mut result = String::with_capacity(out.len());
    for (line_idx, line) in out.lines().enumerate() {
        if line_idx > 0 {
            result.push('\n');
        }
        let mut first_word = true;
        for word in line.split(' ') {
            if !first_word {
                result.push(' ');
            }
            first_word = false;
            result.push_str(&redact_token(word));
        }
    }
    result
}

fn redact_token(token: &str) -> String {
    let trimmed = token.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'' | ',' | ';'));
    if looks_like_filesystem_path(trimmed)
        || looks_like_email(trimmed)
        || looks_like_sensitive_url(trimmed)
        || looks_like_private_ip(trimmed)
    {
        return token.replace(trimmed, "[redacted]");
    }
    token.to_owned()
}

fn looks_like_filesystem_path(s: &str) -> bool {
    const PREFIXES: &[&str] =
        &["/Users/", "/var/", "/private/", "/tmp/", "/Applications/", "/Library/", "/home/", "file://", "C:\\", "c:\\"];
    PREFIXES.iter().any(|p| s.starts_with(p))
}

fn looks_like_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else { return false };
    !local.is_empty() && !local.contains("://") && domain.contains('.') && domain.len() >= 3
}

fn looks_like_sensitive_url(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("stremio://")) {
        return false;
    }
    // Redact any URL carrying credentials, query tokens, or manifest paths.
    if let Some((_, rest)) = lower.split_once("://") {
        let authority = rest.split('/').next().unwrap_or("");
        if authority.contains('@') {
            return true;
        }
    }
    lower.contains("token=")
        || lower.contains("api_key=")
        || lower.contains("apikey=")
        || lower.contains("key=")
        || lower.contains("secret=")
        || lower.contains("manifest.json")
}

fn looks_like_private_ip(s: &str) -> bool {
    let host = s.split(':').next().unwrap_or(s);
    let mut parts = host.split('.');
    let (Some(a), Some(b), Some(c), Some(d), None) =
        (parts.next(), parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let (Ok(a), Ok(b), Ok(_c), Ok(_d)) = (a.parse::<u8>(), b.parse::<u8>(), c.parse::<u8>(), d.parse::<u8>()) else {
        return false;
    };
    a == 10 || (a == 192 && b == 168) || (a == 172 && (16..=31).contains(&b))
}

fn map_anime_item(a: AnimeItem) -> AnimeCard {
    AnimeCard {
        id: a.id,
        kind: a.ty,
        name: a.name,
        title_english: a.titles.english,
        title_romaji: a.titles.romaji,
        title_native: a.titles.native,
        poster: a.poster,
        background: a.background,
        description: a.description,
        year: a.year,
        score: a.score,
        genres: a.genres,
        format: a.format,
        status: a.status,
        episodes: a.episodes,
        duration: a.duration,
        season_hint: a.season_hint,
        season_label: a.season_label,
        airing_at: a.airing.as_ref().map(|x| x.airing_at),
        airing_episode: a.airing.as_ref().and_then(|x| x.episode),
        airing_label: a.airing.and_then(|x| x.label),
        mal_id: a.mal_id,
        anilist_id: a.anilist_id,
        kitsu_id: a.kitsu_id,
        mature: a.mature,
        poster_fallback: a.poster_fallback,
        logo: a.logo.or_else(|| a.logos.into_iter().next()),
    }
}

fn map_anime_details(d: AnimeRichDetails) -> AnimeDetailsInfo {
    AnimeDetailsInfo {
        anilist_id: d.anilist_id,
        mal_id: d.mal_id,
        format: d.format,
        episodes: d.episodes,
        duration: d.duration,
        status: d.status,
        season: d.season,
        season_year: d.season_year,
        source: d.source,
        average_score: d.average_score,
        favourites: d.favourites,
        studios: d.studios,
        tags: d.tags.into_iter().filter(|t| !t.spoiler).map(|t| t.name).collect(),
        characters: d
            .characters
            .into_iter()
            .map(|c| AnimeCharacterInfo {
                id: c.id,
                name: c.name,
                image: c.image,
                role: c.role,
                voice_ja_name: c.voice_ja.as_ref().map(|v| v.name.clone()),
                voice_ja_image: c.voice_ja.and_then(|v| v.image),
                voice_en_name: c.voice_en.as_ref().map(|v| v.name.clone()),
                voice_en_image: c.voice_en.and_then(|v| v.image),
            })
            .collect(),
    }
}

fn map_playlist(p: Playlist) -> PlaylistRecord {
    PlaylistRecord {
        id: p.id,
        name: p.name,
        items: p
            .items
            .into_iter()
            .map(|i| PlaylistEntry { id: i.id, kind: i.ty, name: i.name, poster: i.poster })
            .collect(),
        updated_at: p.updated_at,
    }
}

fn map_download(d: DownloadItem) -> OfflineDownload {
    OfflineDownload {
        id: d.id,
        meta_id: d.meta_id,
        kind: d.ty,
        name: d.name,
        poster: d.poster,
        background: d.background,
        season: d.season,
        episode: d.episode,
        episode_title: d.episode_title,
        quality: d.quality,
        url: d.url,
        file: d.file,
        received: d.received,
        total: d.total,
        state: match d.state {
            DownloadState::Downloading => OfflineDownloadState::Downloading,
            DownloadState::Paused => OfflineDownloadState::Paused,
            DownloadState::Done => OfflineDownloadState::Done,
            DownloadState::Failed => OfflineDownloadState::Failed,
        },
        error: d.error,
        added_at: d.added_at,
    }
}

fn map_downloads_storage(s: DownloadsStorageInfo) -> DownloadsStorageSummary {
    DownloadsStorageSummary {
        dir: s.dir,
        used_bytes: s.used_bytes,
        completed_count: s.completed_count,
        active_count: s.active_count,
    }
}

fn map_calendar_entry(e: CalendarEpisode) -> CalendarEntryInfo {
    CalendarEntryInfo {
        air_date: e.air_date,
        day_offset: e.day_offset,
        show_id: e.show_id,
        show_name: e.show_name,
        show_poster: e.show_poster,
        show_background: e.show_background,
        video_id: e.video_id,
        season: e.season,
        episode: e.episode,
        episode_title: e.episode_title,
        thumbnail: e.thumbnail,
    }
}

fn map_profile(p: Profile) -> AccountProfile {
    let has_pin = p.lock.as_ref().and_then(|l| l.pin_hash.as_ref()).is_some();
    let viewing_limit = p.lock.as_ref().and_then(|l| l.viewing_limit);
    let hide_unrated = p.lock.as_ref().is_some_and(|l| l.hide_unrated);
    AccountProfile {
        id: p.id,
        name: p.name,
        avatar: p.avatar,
        position: p.position,
        has_pin,
        viewing_limit,
        hide_unrated,
    }
}

fn map_account_status(s: AccountStatus) -> AccountStatusInfo {
    AccountStatusInfo {
        configured: s.configured,
        signed_in: s.signed_in,
        email: s.email,
        user_id: s.user_id,
        profiles: s.profiles.into_iter().map(map_profile).collect(),
        active_profile_id: s.active_profile_id,
        active_space: s.active_space,
        secrets_mode: match s.secrets_state {
            SecretsSyncState::Plain => SecretsSyncMode::Plain,
            SecretsSyncState::Sealed => SecretsSyncMode::Sealed,
            SecretsSyncState::Locked => SecretsSyncMode::Locked,
        },
        has_unopened_secrets: s.has_unopened_secrets,
        last_synced_at_ms: s.last_synced_at_ms,
        settings_problem: s.settings_problem,
    }
}

fn map_sync_summary(s: polar_account::SyncSummary) -> AccountSyncResult {
    AccountSyncResult {
        pulled_library: s.pulled_library,
        pulled_progress: s.pulled_progress,
        pulled_links: s.pulled_links,
        pushed_library: s.pushed_library,
        pushed_progress: s.pushed_progress,
        pushed_links: s.pushed_links,
        settings_changed: s.settings_changed,
        secrets_locked: s.secrets_locked,
        hydrated_titles: s.hydrated_titles,
        warnings: s.warnings,
    }
}

fn map_play_target(t: playback::PlayTarget) -> PlayTargetInfo {
    PlayTargetInfo {
        video_id: t.video_id,
        season: t.season,
        episode: t.episode,
        episode_title: t.episode_title,
        resume_at: t.resume_at,
        kind: match t.kind {
            AppUpNextKind::Start => UpNextKind::Start,
            AppUpNextKind::Resume => UpNextKind::Resume,
            AppUpNextKind::Next => UpNextKind::Next,
        },
        label: t.label,
    }
}

fn map_addon(a: polar_app::store::InstalledAddon) -> InstalledAddonInfo {
    let serves = |wanted: &str| {
        a.manifest.resources.iter().any(|r| match r {
            polar_addon::ManifestResource::Name(n) => n == wanted,
            polar_addon::ManifestResource::Full { name, .. } => name == wanted,
        })
    };
    InstalledAddonInfo {
        manifest_url: a.manifest_url,
        id: a.manifest.id,
        name: a.manifest.name,
        version: a.manifest.version,
        description: a.manifest.description,
        disabled: a.disabled,
        serves_streams: serves("stream"),
        serves_subtitles: serves("subtitles"),
        catalog_count: a.manifest.catalogs.len() as u32,
    }
}
