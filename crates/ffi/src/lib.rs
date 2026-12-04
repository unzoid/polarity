//! The core crates for the native apps, through UniFFI: the Apple TV app
//! (`apple-tv/`) calls [`Core`] from Swift. Home's rows, title pages, sources
//! ranked by `polar_addon`, and watch progress kept by `polar_library` on the
//! device. Sign-in stays in Swift: the app fetches the account's settings
//! document, [`account_settings`] reads it, and the app hands the core the
//! add-ons and keys.
//!
//! The Swift side is generated: `scripts/apple-tv-core.sh`.

macro_rules! map_enum {
    ($v:expr, $From:ident => $To:ident { $($var:ident),+ $(,)? }) => {
        match $v { $($From::$var => $To::$var,)+ }
    };
}

macro_rules! map_struct {
    ($src:expr => $To:ident { $($f:ident),* $(,)? ; $($tf:ident : $e:expr),* $(,)? }) => {
        $To { $($f: $src.$f,)* $($tf: $e,)* }
    };
    ($src:expr => $To:ident { $($f:ident),* $(,)? }) => {
        $To { $($f: $src.$f,)* }
    };
}

macro_rules! map_fns {
    ($( $name:ident ($src:ident : $From:ty) -> $To:ident { $($body:tt)* } )*) => {
        $( pub(crate) fn $name($src: $From) -> $To { map_struct!($src => $To { $($body)* }) } )*
    };
}

pub(crate) fn map_vec<A, B>(v: Vec<A>, f: impl FnMut(A) -> B) -> Vec<B> {
    v.into_iter().map(f).collect()
}

mod account;
mod client;
mod model;
mod social;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use futures::future::join_all;
use polar_addon::{AddonClient, Manifest, StreamFilter, WantedEpisode};
use polar_app::locks::{Locked, ReadWrite};
use polar_app::store::InstalledAddon;
use polar_index::{IndexConfig, Indexer};
use polar_library::opened::{open as open_file, Opened};
use polar_library::saver::write_atomic;
use polar_library::Space;

pub use account::{account_settings, AccountSettings};
pub use client::{
    is_valid_profile_pin, AddonCatalogInfo, CardShape, CatalogInfo, ClientEvent, ClientEventSink, ClientPaths,
    ConfiguredSecretsInfo, DeviceCapabilities, DeviceFormFactor, EpisodeOrderGroupInfo, EpisodeOrderOption,
    EpisodeOrderResult, InstalledAddonInfo, KeychainError, KeychainStore, LibraryImportSummary, PersonPageInfo,
    PersonResult, PersonRoleInfo, PlayTargetInfo, PolarClient, ProfilePinUpdate, SavedTitle, ScoredSourceItem,
    ScoredSourcesResponse, SearchResponse, SecretsPlace, SeekCue, SeekPreviewTrack, Shelf, ShelfKind, SkipSegments,
    SkipSpan, StreamReadiness, SubtitleTrack, TitleCollectionRef, TitleExtraVideo, TitlePersonInfo, TitleRatings,
    TitleRichInfo, TrailerVideo, UpNextKind,
};
pub use model::{
    Addon, Card, CoreInfo, Episode, Header, HydrateItemFfi, PlayerDebandMode, PlayerDrcProfile, PlayerOption,
    PlayerTune, Resume, Row, SmartHitFfi, SmartPivotInput, SmartRelaxationFfi, SmartSearchOutputFfi,
    SmartSearchRequestFfi, SmartSignalFfi, Source, Sources, Title,
};

uniffi::setup_scaffolding!();

/// How long an add-on gets to answer, as on the other apps.
const ADDON_TIMEOUT: Duration = Duration::from_secs(8);

/// Past this share of a video it counts as watched (the apps' default in Settings → Playback).
const WATCHED: f64 = 0.92;

/// Home's rows from the index, in the order the other apps' Home uses them (no genre or
/// "Because you watched" rows yet).
const INDEX_ROWS: &[(&str, &str, &str)] = &[
    ("series", "trending", "Trending Series"),
    ("movie", "new", "New Movies"),
    ("series", "popular", "Popular Series"),
    ("movie", "popular", "Popular Movies"),
    ("movie", "gems", "Hidden Gems"),
    ("series", "new", "New Series"),
    ("movie", "classics", "Classic Movies"),
    ("series", "top_rated", "Top Rated Series"),
    ("series", "gems", "Hidden Gem Series"),
    ("movie", "top_rated", "Top Rated Movies"),
    ("series", "classics", "Classic Series"),
];

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    /// A source or add-on couldn't be reached or answered badly. Never carries a link
    /// (an add-on's can hold the user's token).
    #[error("{message}")]
    Network { message: String },
    #[error("not found")]
    NotFound,
    /// No installed add-on or index serves this kind of id.
    #[error("{message}")]
    Unsupported { message: String },
    /// The data file couldn't be read or written.
    #[error("{message}")]
    Storage { message: String },
}

impl From<polar_index::IndexError> for CoreError {
    fn from(e: polar_index::IndexError) -> Self {
        match e {
            polar_index::IndexError::NotFound => Self::NotFound,
            polar_index::IndexError::UnsupportedId(id) => Self::Unsupported { message: format!("unsupported id {id}") },
            polar_index::IndexError::Upstream(message) => Self::Network { message },
        }
    }
}

impl From<polar_addon::AddonError> for CoreError {
    fn from(e: polar_addon::AddonError) -> Self {
        Self::Network { message: e.to_string() }
    }
}

/// Catalogs Home can show: no extra the user must type or pick.
fn catalog_rows(m: &Manifest) -> impl Iterator<Item = &polar_addon::ManifestCatalog> {
    m.catalogs.iter().filter(|c| c.extra.iter().all(|e| !e.is_required))
}

pub(crate) fn serves_resource(m: &Manifest, wanted: &str) -> bool {
    m.resources.iter().any(|r| match r {
        polar_addon::ManifestResource::Name(n) | polar_addon::ManifestResource::Full { name: n, .. } => n == wanted,
    })
}

/// The app's one handle on the core. Every method can be called from any thread.
#[derive(uniffi::Object)]
pub struct Core {
    /// `None` in tests: Home then has only the add-ons' rows.
    index: RwLock<Option<Arc<Indexer>>>,
    smart_search: polar_index::SmartSearch,
    addons: AddonClient,
    installed: RwLock<Vec<InstalledAddon>>,
    space: Mutex<Space>,
    file: TvStoreFile,
}

struct TvStoreFile {
    path: PathBuf,
    problem: Option<String>,
}

impl TvStoreFile {
    fn open(dir: PathBuf) -> Result<(Self, Space), CoreError> {
        const NAME: &str = "polar-tv.json";
        let err = |e: std::io::Error| CoreError::Storage { message: e.to_string() };
        std::fs::create_dir_all(&dir).map_err(err)?;
        let path = dir.join(NAME);
        let (space, problem) = match open_file::<Space>(std::fs::read(&path)) {
            Opened::Fresh => (Space::default(), None),
            Opened::Data(space) => (space, None),
            Opened::Corrupt(_) => {
                let aside = dir.join(format!("{NAME}.corrupt-{}", polar_app::store::now()));
                std::fs::copy(&path, &aside).map_err(err)?;
                (Space::default(), None)
            }
            Opened::Unreadable(e) => (Space::default(), Some(e)),
        };
        Ok((Self { path, problem }, space))
    }

    fn has_problem(&self) -> bool {
        self.problem.is_some()
    }

    fn save_bytes(&self, bytes: &[u8]) -> Result<(), CoreError> {
        if self.problem.is_some() {
            return Ok(());
        }
        write_atomic(&self.path, bytes).map_err(|e| CoreError::Storage { message: e.to_string() })
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl Core {
    /// Opens the progress kept in `data_dir` (the app's Application Support folder). Index rows
    /// come from TMDB once [`Core::set_tmdb`] has a key, from Cinemeta until then.
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Result<Arc<Self>, CoreError> {
        let idx = Indexer::with_client(IndexConfig::default(), polar_addon::shared_http_client());
        Self::open(PathBuf::from(data_dir), Some(idx))
    }

    /// The account's TMDB key and language (`en-US`), from its settings. `None` or empty: Cinemeta.
    pub fn set_tmdb(&self, key: Option<String>, language: Option<String>) {
        let indexer = Indexer::with_client(
            IndexConfig { tmdb_key: key, language, ..IndexConfig::default() },
            polar_addon::shared_http_client(),
        );
        *self.index.writing() = Some(Arc::new(indexer));
    }

    /// Where the index's rows and titles come from: "TMDB" or "Cinemeta (fallback)".
    pub fn index_source(&self) -> Option<String> {
        self.indexer().map(|i| i.source().to_owned())
    }

    /// The account's add-ons, by manifest link, in its order. Each manifest is fetched; one that
    /// fails is left out of the answer (and of Home and sources) until the next call.
    pub async fn set_addons(&self, urls: Vec<String>) -> Vec<Addon> {
        let fetched = join_all(urls.iter().map(|url| async move {
            let got = tokio::time::timeout(ADDON_TIMEOUT, self.addons.manifest(url)).await;
            got.ok()?.ok().map(|manifest| InstalledAddon { manifest_url: url.clone(), manifest, disabled: false })
        }))
        .await;
        let installed: Vec<InstalledAddon> = fetched.into_iter().flatten().collect();
        let listed = installed
            .iter()
            .map(|a| Addon {
                url: a.manifest_url.clone(),
                name: a.manifest.name.clone(),
                streams: serves_resource(&a.manifest, "stream"),
                rows: catalog_rows(&a.manifest).count() as u32,
            })
            .collect();
        *self.installed.writing() = installed;
        listed
    }

    /// Home's rows: the index's, then each add-on's catalogs. Rows that fail or come back empty
    /// are left out; Continue Watching is [`Core::continue_watching`].
    pub async fn home(&self) -> Vec<Row> {
        let index = self.indexer();
        let index_rows = INDEX_ROWS.iter().map(|&(kind, id, title)| {
            let index = index.clone();
            async move {
                let cards = index?.catalog(kind, id, 0, None).await.ok()?;
                Some(row(format!("index/{kind}/{id}"), title.to_owned(), cards))
            }
        });
        let installed = self.installed();
        let addon_rows = installed.iter().enumerate().flat_map(|(n, a)| {
            catalog_rows(&a.manifest).map(move |c| async move {
                let base = AddonClient::base_url(&a.manifest_url);
                let fetch = self.addons.catalog(base, &c.ty, &c.id, &[]);
                let cards = tokio::time::timeout(ADDON_TIMEOUT, fetch).await.ok()?.ok()?;
                let name = c.name.clone().unwrap_or_else(|| c.id.clone());
                Some(row(format!("addon/{n}/{}/{}", c.ty, c.id), format!("{name} · {}", a.manifest.name), cards))
            })
        });
        let (index_rows, addon_rows) = futures::join!(join_all(index_rows), join_all(addon_rows));
        index_rows.into_iter().chain(addon_rows).flatten().filter(|r| !r.cards.is_empty()).collect()
    }

    /// A title page. `tt…` ids come from the index; others from the first add-on that serves them.
    pub async fn title(&self, kind: String, id: String) -> Result<Title, CoreError> {
        if id.starts_with("tt") {
            if let Some(index) = self.indexer() {
                return Ok(index.meta(&kind, &id).await?.into());
            }
        }
        let addon = self
            .installed()
            .into_iter()
            .find(|a| a.manifest.serves("meta", &kind, &id))
            .ok_or_else(|| CoreError::Unsupported { message: format!("no add-on describes {id}") })?;
        let meta = self.addons.meta(AddonClient::base_url(&addon.manifest_url), &kind, &id).await?;
        Ok(meta.into())
    }

    /// Every add-on that serves the video is asked at once; the answers are ranked by the core
    /// and only links the TV can play are kept.
    pub async fn sources(&self, kind: String, video_id: String) -> Sources {
        let installed = self.installed();
        let wanted = WantedEpisode::from_ids([video_id.as_str()], &[]);
        let res = polar_app::core::collect_streams(
            &self.addons,
            &installed,
            &kind,
            &[video_id],
            wanted.as_ref(),
            &StreamFilter::default(),
            |_| {},
        )
        .await;
        Sources {
            sources: res.streams.into_iter().filter_map(Source::from_ranked).collect(),
            asked: res.asked,
            failed: res.failed,
        }
    }

    /// Saves where someone got to, now. `updated_at` is set here.
    pub fn save_progress(&self, resume: Resume) -> Result<(), CoreError> {
        let bytes = {
            let mut space = self.space.locked();
            space.progress_save(vec![resume.into()], polar_app::store::now());
            if self.file.has_problem() {
                return Ok(());
            }
            serde_json::to_vec(&*space).map_err(|e| CoreError::Storage { message: e.to_string() })?
        };
        self.file.save_bytes(&bytes)
    }

    /// The latest unfinished video per title, newest first.
    pub fn continue_watching(&self) -> Vec<Resume> {
        map_vec(self.space.locked().continue_watching(WATCHED), Resume::from)
    }

    /// Every video of one title with progress (each episode of a show).
    pub fn progress_for(&self, meta_id: String) -> Vec<Resume> {
        map_vec(self.space.locked().progress_for(&meta_id), Resume::from)
    }

    /// Why the progress file couldn't be read at start, when it couldn't: the TV then keeps
    /// progress for this run only and never writes over the file.
    pub fn storage_problem(&self) -> Option<String> {
        self.file.problem.clone()
    }

    /// Instant local Smart Search v2 for Apple TV (`SPEC_V2.md §4.3`).
    pub async fn smart_search_v2(&self, req: SmartSearchRequestFfi) -> SmartSearchOutputFfi {
        let core_req: polar_index::SmartSearchRequest = req.into();
        self.smart_search.search_request(&core_req).await.into()
    }

    /// Batch Phase-B display hydration for up to 24 Smart Search hits (`SPEC_V2.md §4.3`).
    pub async fn hydrate_smart_hits(&self, ids: Vec<HydrateItemFfi>) -> Vec<Card> {
        use futures::stream::{self, StreamExt};
        let Some(idx) = self.indexer() else {
            return Vec::new();
        };
        stream::iter(ids.into_iter().take(24))
            .map(move |it| {
                let idx = idx.clone();
                async move {
                    if !it.id.starts_with("tt") {
                        return None;
                    }
                    let ty = if it.media_type == "movie" { "movie" } else { "series" };
                    idx.meta_with(ty, &it.id, polar_index::MetaMask::Display).await.ok().map(|m| Card::from(m.preview))
                }
            })
            .buffer_unordered(8)
            .filter_map(|x| async move { x })
            .collect()
            .await
    }

    /// Live text search (movies, series, people) for Apple TV (`SPEC_V2.md §4.3`).
    pub async fn search(&self, query: String) -> SearchResponse {
        let q = query.trim();
        if q.is_empty() {
            return SearchResponse { movies: Vec::new(), series: Vec::new(), people: Vec::new() };
        }
        let Some(idx) = self.indexer() else {
            return SearchResponse { movies: Vec::new(), series: Vec::new(), people: Vec::new() };
        };
        let (movies, series, people) =
            tokio::join!(idx.search("movie", q), idx.search("series", q), idx.search_people(q));
        SearchResponse {
            movies: movies.unwrap_or_default().into_iter().map(Card::from).collect(),
            series: series.unwrap_or_default().into_iter().map(Card::from).collect(),
            people: people
                .unwrap_or_default()
                .into_iter()
                .map(|p| PersonResult { id: p.id, name: p.name, photo: p.photo, known_for: p.known_for })
                .collect(),
        }
    }
}

/// Build and runtime metadata from the shared `polar-app` core.
#[uniffi::export]
pub fn core_info() -> CoreInfo {
    polar_app::core_info().into()
}

/// mpv's options on Apple TV: the iPhone's (cache, audio output, certificates, VideoToolbox frames
/// copied back), drawing only through the app's render context, and nothing fetched or opened that
/// the app didn't ask for.
#[uniffi::export]
pub fn player_options() -> Vec<PlayerOption> {
    let common = [
        "--vo=libmpv",
        "--config=no",
        "--cache=yes",
        "--cache-secs=90",
        "--network-timeout=30",
        "--ytdl=no",
        "--sub-auto=no",
        "--audio-file-auto=no",
    ];
    common
        .into_iter()
        .chain(polar_player::tune::IOS_ARGS.iter().copied())
        .filter_map(|arg| {
            let (name, value) = arg.strip_prefix("--")?.split_once('=')?;
            Some(PlayerOption { name: name.to_owned(), value: value.to_owned() })
        })
        .collect()
}

/// Converts high-level audio/picture presets into mpv property key/value pairs using
/// `polar_player::tune::Tune`, keeping iOS presets identical to desktop and Android.
#[uniffi::export]
pub fn tune_options(tune: PlayerTune) -> Vec<PlayerOption> {
    use polar_player::tune::{DebandMode, DrcProfile, Tune};
    let core = Tune {
        dialogue_boost: tune.dialogue_boost,
        volume_leveling: tune.volume_leveling,
        drc_profile: map_enum!(tune.drc_profile, PlayerDrcProfile => DrcProfile { Pure, LivingRoom, LateNight }),
        deband: map_enum!(tune.deband, PlayerDebandMode => DebandMode { Off, Auto, On }),
        hwdec: tune.hwdec,
        audio_channels: tune.audio_channels,
        ..Tune::default()
    };
    [
        ("af", core.audio_filters()),
        ("ad-lavc-o", core.drc_scale().to_owned()),
        ("deband", core.deband.mpv_deband().to_owned()),
        ("hwdec", if core.hwdec { "videotoolbox-copy" } else { "no" }.to_owned()),
    ]
    .into_iter()
    .map(|(name, value)| PlayerOption { name: name.into(), value })
    .collect()
}

/// mpv's `http-header-fields` for a source's headers, one `Name: value` each. Set as a list
/// (`MPV_FORMAT_NODE_ARRAY`), as the desktop app does: a value may hold a comma, which mpv's
/// string form would split on.
#[uniffi::export]
pub fn header_fields(headers: Vec<Header>) -> Vec<String> {
    let pairs: Vec<(String, String)> = headers.into_iter().map(|h| (h.name, h.value)).collect();
    polar_player::headers::mpv_fields(&pairs)
}

impl Core {
    fn open(dir: PathBuf, indexer: Option<Indexer>) -> Result<Arc<Self>, CoreError> {
        let smart_search = polar_index::SmartSearch::with_client(dir.clone(), polar_addon::shared_http_client());
        let (file, space) = TvStoreFile::open(dir)?;
        Ok(Arc::new(Self {
            index: RwLock::new(indexer.map(Arc::new)),
            smart_search,
            addons: AddonClient::with_client(polar_addon::shared_http_client()),
            installed: RwLock::default(),
            space: Mutex::new(space),
            file,
        }))
    }

    fn indexer(&self) -> Option<Arc<Indexer>> {
        self.index.reading().clone()
    }

    fn installed(&self) -> Vec<InstalledAddon> {
        self.installed.reading().clone()
    }
}

fn row(key: String, title: String, cards: Vec<polar_addon::MetaPreview>) -> Row {
    Row { key, title, cards: map_vec(cards, Card::from) }
}

#[cfg(test)]
mod tests;
