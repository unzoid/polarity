//! What crosses to Swift: plain records made from the core's types, with only
//! what the Apple TV app shows or plays.

use polar_addon::{Meta, MetaPreview, RankedStream, Video};
use polar_library::Progress;

/// A title on a shelf.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Card {
    /// `tt…` for titles from the index; an add-on's own id otherwise.
    pub id: String,
    /// `movie` or `series` (add-ons may name others).
    pub kind: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
    /// The year, or years for a show ("2019–2023").
    pub release_info: Option<String>,
    pub rating: Option<String>,
}

impl From<MetaPreview> for Card {
    fn from(m: MetaPreview) -> Self {
        Self {
            id: m.id,
            kind: m.ty,
            name: m.name,
            poster: m.poster,
            background: m.background,
            logo: m.logo,
            release_info: m.release_info,
            rating: m.imdb_rating,
        }
    }
}

/// One shelf on Home.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Row {
    /// Stable across loads: `index/<kind>/<catalog>` or `addon/<n>/<kind>/<catalog>`.
    pub key: String,
    pub title: String,
    pub cards: Vec<Card>,
}

/// One episode of a show.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Episode {
    /// What add-ons are asked for its sources (`tt…:1:5`).
    pub id: String,
    pub season: u32,
    pub episode: u32,
    pub title: String,
    pub overview: Option<String>,
    pub thumbnail: Option<String>,
    /// `YYYY-MM-DD` or a full date-time, as the source gives it.
    pub released: Option<String>,
}

impl From<Video> for Episode {
    fn from(v: Video) -> Self {
        Self {
            id: v.id,
            season: v.season,
            episode: v.episode,
            title: v.title,
            overview: v.overview,
            thumbnail: v.thumbnail,
            released: v.released,
        }
    }
}

/// A title page.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Title {
    pub card: Card,
    pub description: Option<String>,
    pub genres: Vec<String>,
    pub runtime: Option<String>,
    pub cast: Vec<String>,
    pub director: Vec<String>,
    /// In season and episode order; season 0 (specials) last. Empty for a movie.
    pub episodes: Vec<Episode>,
}

impl From<Meta> for Title {
    fn from(m: Meta) -> Self {
        let mut preview = m.preview;
        let description = preview.description.take();
        let genres = std::mem::take(&mut preview.genres);
        let mut episodes: Vec<Episode> = m.videos.into_iter().map(Episode::from).collect();
        episodes.sort_by_key(|e| (e.season == 0, e.season, e.episode));
        Self {
            card: preview.into(),
            description,
            genres,
            runtime: m.runtime,
            cast: m.cast,
            director: m.director,
            episodes,
        }
    }
}

/// A request header the player sends with a source (`User-Agent`, `Referer`, `Origin` only).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Header {
    pub name: String,
    pub value: String,
}

/// A source the player can open as it is: an http(s) link.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Source {
    /// The add-on's name, as its manifest gives it.
    pub addon: String,
    /// Short quality line, e.g. "4K · HDR · 12.4 GB"; may be empty.
    pub label: String,
    /// The add-on's own lines for it (`name`, `title`), joined.
    pub text: String,
    pub url: String,
    pub headers: Vec<Header>,
    /// Its file names another episode than the one asked for: listed last, never played by itself.
    pub other_episode: bool,
    /// The add-on's whole answer for it (JSON), kept with the progress so resume plays the same file.
    pub stream_json: String,
}

impl Source {
    /// `None` for what the Apple TV can't open: torrents (no engine there), YouTube ids and
    /// links meant for a browser.
    pub(crate) fn from_ranked(r: RankedStream) -> Option<Self> {
        let url = r.stream.url.clone().filter(|u| polar_player::allow::is_web_url(u))?;
        let text = [&r.stream.name, &r.stream.title]
            .into_iter()
            .flatten()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        Some(Self {
            addon: r.addon,
            label: r.label,
            text,
            headers: headers_of(&r.stream),
            other_episode: r.other_episode,
            stream_json: serde_json::to_string(&r.stream).unwrap_or_default(),
            url,
        })
    }
}

/// `behaviorHints.proxyHeaders.request`, as far as playback passes them on.
fn headers_of(stream: &polar_addon::Stream) -> Vec<Header> {
    let Some(obj) = stream
        .behavior_hints
        .as_ref()
        .and_then(|h| h.pointer("/proxyHeaders/request"))
        .and_then(|r| r.as_object())
    else {
        return Vec::new();
    };
    if obj.is_empty() {
        return Vec::new();
    }
    let asked: std::collections::HashMap<String, String> =
        obj.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect();
    polar_player::headers::playback_headers(&asked).into_iter().map(|(name, value)| Header { name, value }).collect()
}

/// The answer to a sources request.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Sources {
    /// Best first; the first one not `other_episode` is the one to play.
    pub sources: Vec<Source>,
    /// Add-ons asked, whatever they answered: none means no add-on serves this title.
    pub asked: Vec<String>,
    /// Add-ons that failed or timed out.
    pub failed: Vec<String>,
}

/// An installed add-on, as its manifest describes it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Addon {
    pub url: String,
    pub name: String,
    pub streams: bool,
    /// Home rows it adds (catalogs that need nothing typed in).
    pub rows: u32,
}

/// Where someone got to in one video, kept on the TV.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Resume {
    /// The title's id.
    pub meta_id: String,
    /// The video's: the movie's id, or the episode's (`tt…:1:5`).
    pub video_id: String,
    pub kind: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    /// Seconds.
    pub position: f64,
    pub duration: f64,
    /// [`Source::stream_json`] of what was playing, or empty.
    pub stream_json: String,
    /// When it was saved (ms since 1970); set by the core.
    pub updated_at: u64,
}

impl From<Progress> for Resume {
    fn from(p: Progress) -> Self {
        Self {
            meta_id: p.meta_id,
            video_id: p.video_id,
            kind: p.ty,
            name: p.name,
            poster: p.poster,
            background: p.background,
            season: p.season,
            episode: p.episode,
            episode_title: p.episode_title,
            position: p.position,
            duration: p.duration,
            stream_json: p.stream.and_then(|s| serde_json::to_string(&s).ok()).unwrap_or_default(),
            updated_at: p.updated_at,
        }
    }
}

impl From<Resume> for Progress {
    fn from(r: Resume) -> Self {
        Self {
            meta_id: r.meta_id,
            video_id: r.video_id,
            ty: r.kind,
            name: r.name,
            background: r.background,
            poster: r.poster,
            season: r.season,
            episode: r.episode,
            episode_title: r.episode_title,
            stream: serde_json::from_str(&r.stream_json).ok(),
            position: r.position,
            duration: r.duration,
            updated_at: r.updated_at,
        }
    }
}

/// One mpv option, set before the player starts (`mpv_set_option_string`).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PlayerOption {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PlayerDrcProfile {
    Pure,
    LivingRoom,
    LateNight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PlayerDebandMode {
    Off,
    Auto,
    On,
}

/// Picture and sound tuning presets forwarded to `polar_player::tune::Tune`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlayerTune {
    pub dialogue_boost: bool,
    pub volume_leveling: bool,
    pub drc_profile: PlayerDrcProfile,
    pub deband: PlayerDebandMode,
    pub hwdec: bool,
    pub audio_channels: u8,
}

/// Build and runtime metadata reported by `polar-app`, used for smoke checks and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreInfo {
    pub version: String,
    pub target_os: String,
    pub target_arch: String,
    pub crates: Vec<String>,
}

impl From<polar_app::CoreInfo> for CoreInfo {
    fn from(info: polar_app::CoreInfo) -> Self {
        Self { version: info.version, target_os: info.target_os, target_arch: info.target_arch, crates: info.crates }
    }
}

/// Optional `"Like X, but ..."` pivot passed into [`SmartSearchRequestFfi`] (`SPEC_V2.md §4.3`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SmartPivotInput {
    pub anchor_id: String,
    pub anchor_title: Option<String>,
    pub modifier: String,
}

/// Smart Search v2 request across UniFFI (`SPEC_V2.md §4.3`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SmartSearchRequestFfi {
    pub query: String,
    pub limit: u32,
    pub exclude_signals: Vec<String>,
    pub allow_anime: bool,
    pub cert_max: Option<u8>,
    pub hide_unrated: bool,
    pub pivot: Option<SmartPivotInput>,
}

impl From<SmartSearchRequestFfi> for polar_index::SmartSearchRequest {
    fn from(r: SmartSearchRequestFfi) -> Self {
        Self {
            query: r.query,
            limit: (r.limit as usize).clamp(1, 60),
            exclude_signals: r.exclude_signals,
            allow_anime: r.allow_anime,
            cert_max: r.cert_max,
            hide_unrated: r.hide_unrated,
            pivot: r.pivot.map(|p| polar_index::SmartPivot {
                anchor_id: p.anchor_id,
                anchor_title: p.anchor_title,
                modifier: p.modifier,
            }),
        }
    }
}

/// One removable intent pill emitted by Smart Search v2 (`SPEC_V2.md §4.3`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SmartSignalFfi {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub removable: bool,
    pub hard_filter: bool,
}

/// Actionable constraint relaxation suggestion when hard filters yield few results (`SPEC_V2.md §4.3`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SmartRelaxationFfi {
    pub drop_signal_id: String,
    pub label: String,
    pub hit_count: u32,
}

/// One local Smart Search v2 hit (`SPEC_V2.md §4.3`).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SmartHitFfi {
    pub card: Card,
    pub media_type: String,
    pub is_movie: bool,
    pub year: u16,
    pub runtime: u16,
    pub country: String,
    pub acclaim: f32,
    pub cert_bucket: u8,
    pub score: f32,
    pub exact_title: bool,
    pub match_reasons: Vec<String>,
    pub why_tags: Vec<String>,
}

impl From<polar_index::SmartHit> for SmartHitFfi {
    fn from(h: polar_index::SmartHit) -> Self {
        let card = Card::from(h.to_meta_preview());
        Self {
            card,
            media_type: h.media_type,
            is_movie: h.is_movie,
            year: h.year,
            runtime: h.runtime,
            country: h.country,
            acclaim: h.acclaim,
            cert_bucket: h.cert_bucket,
            score: h.score,
            exact_title: h.exact_title,
            match_reasons: h.match_reasons,
            why_tags: h.why_tags,
        }
    }
}

/// Full Smart Search v2 response across UniFFI (`SPEC_V2.md §4.3`).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SmartSearchOutputFfi {
    pub query: String,
    pub intent_kind: String,
    pub anchor_id: Option<String>,
    pub anchor_title: Option<String>,
    pub corrected_title: Option<String>,
    pub confidence: f32,
    pub should_fetch_live_text: bool,
    pub mode: String,
    pub signals: Vec<SmartSignalFfi>,
    pub relaxations: Vec<SmartRelaxationFfi>,
    pub disambiguation_query: Option<String>,
    pub disambiguation_label: Option<String>,
    pub hits: Vec<SmartHitFfi>,
    pub neighbors: Vec<SmartHitFfi>,
    pub elapsed_ms: f32,
}

impl From<polar_index::SmartSearchOutput> for SmartSearchOutputFfi {
    fn from(out: polar_index::SmartSearchOutput) -> Self {
        let intent_kind = out.intent.kind_str().to_string();
        let (anchor_id, anchor_title) = match &out.intent {
            polar_index::SmartIntent::ExactTitle { anchor_id, anchor_title }
            | polar_index::SmartIntent::PivotLike { anchor_id, anchor_title } => {
                (Some(anchor_id.clone()), Some(anchor_title.clone()))
            }
            polar_index::SmartIntent::FuzzyTitle { anchor_id, corrected_title } => {
                (Some(anchor_id.clone()), Some(corrected_title.clone()))
            }
            polar_index::SmartIntent::Person { name } => (None, Some(name.clone())),
            polar_index::SmartIntent::FilterBrowse | polar_index::SmartIntent::SemanticVibe => (None, None),
        };
        Self {
            query: out.query,
            intent_kind,
            anchor_id,
            anchor_title,
            corrected_title: out.corrected_title,
            confidence: out.confidence,
            should_fetch_live_text: out.should_fetch_live_text,
            mode: out.mode,
            signals: out
                .signals
                .into_iter()
                .map(|s| SmartSignalFfi {
                    id: s.id,
                    kind: s.kind,
                    label: s.label,
                    removable: s.removable,
                    hard_filter: s.hard_filter,
                })
                .collect(),
            relaxations: out
                .relaxations
                .into_iter()
                .map(|r| SmartRelaxationFfi { drop_signal_id: r.drop_signal_id, label: r.label, hit_count: r.hit_count })
                .collect(),
            disambiguation_query: out.disambiguation_query,
            disambiguation_label: out.disambiguation_label,
            hits: out.hits.into_iter().map(SmartHitFfi::from).collect(),
            neighbors: out.neighbors.into_iter().map(SmartHitFfi::from).collect(),
            elapsed_ms: out.elapsed_ms,
        }
    }
}

/// One Phase-A hit to hydrate in-place via TMDB/Cinemeta (`SPEC_V2.md §4.3`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HydrateItemFfi {
    pub id: String,
    pub media_type: String,
    pub tmdb_id: Option<u64>,
    pub anilist_id: Option<u32>,
}
