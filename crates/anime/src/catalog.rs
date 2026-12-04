//! Show-first anime catalog, seasonal feeds, schedules, browse/search and lazy character details.
//!
//! Powered by batched AniList GraphQL queries in Rust with polite rate pacing, singleflight
//! coalescing, per-key atomic disk caching in the app cache folder, and stale-while-error fallback.
//!
//! Unlike per-card frontend GraphQL waterfalls, the entire Anime home screen (all 6 shelves) is
//! fetched in a **single** batched GraphQL POST (or 2 seasonal aliases when TMDB Discover serves
//! evergreen shelves) and cached on disk for 4–12 hours. Every entry is mapped onto a show-level
//! canonical id (`tt…`, `kitsu:…`, or `mal:…`) using the local [`AnimeLists`] index (0ms) so the
//! UI renders immediately with zero per-card network calls.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::{Notify, OnceCell};

use crate::anime_lists::{AnimeIndexRef, AnimeLists, CardMapping};

const ANILIST_ENDPOINT: &str = "https://graphql.anilist.co";
const CACHE_DIR: &str = "anime-catalog";
const CACHE_VERSION: u32 = 4;
/// Minimum spacing between outbound AniList requests (~2.8 req/s burst, widened dynamically via `X-RateLimit-Remaining`).
const ANILIST_PACE: Duration = Duration::from_millis(350);
const LOW_QUOTA_PACE: Duration = Duration::from_millis(1200);
const MAX_RETRIES: u32 = 3;
const MAX_MEM_ENTRIES: usize = 64;
const MAX_DISK_FILES: usize = 256;
const MAX_DISK_AGE: Duration = Duration::from_secs(14 * 24 * 60 * 60);
const DISK_PRUNE_INTERVAL: u64 = 32;

pub const TTL_SEASONAL: Duration = Duration::from_secs(4 * 60 * 60);
pub const TTL_SCHEDULE: Duration = Duration::from_secs(2 * 60 * 60);
pub const TTL_EVERGREEN: Duration = Duration::from_secs(12 * 60 * 60);
pub const TTL_BROWSE: Duration = Duration::from_secs(15 * 60);
pub const TTL_CHARACTERS: Duration = Duration::from_secs(7 * 24 * 60 * 60);
pub const TTL_META: Duration = Duration::from_secs(6 * 60 * 60);

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

macro_rules! card_query {
    ($body:expr) => {
        concat!(
            $body,
            r#"
fragment Card on Media {
  id
  idMal
  title { english romaji native }
  format
  status
  episodes
  duration
  seasonYear
  averageScore
  description(asHtml: false)
  genres
  isAdult
  startDate { year month day }
  coverImage { extraLarge large }
  bannerImage
  nextAiringEpisode { airingAt episode }
}
"#
        )
    };
}

const QUERY_HOME_FULL: &str = card_query!(
    r#"
query ($season: MediaSeason, $seasonYear: Int, $nextSeason: MediaSeason, $nextYear: Int) {
  season: Page(page: 1, perPage: 25) {
    media(type: ANIME, season: $season, seasonYear: $seasonYear, sort: POPULARITY_DESC, isAdult: false) { ...Card }
  }
  upcoming: Page(page: 1, perPage: 25) {
    media(type: ANIME, season: $nextSeason, seasonYear: $nextYear, sort: POPULARITY_DESC, isAdult: false) { ...Card }
  }
  trending: Page(page: 1, perPage: 25) {
    media(type: ANIME, sort: TRENDING_DESC, isAdult: false) { ...Card }
  }
  top: Page(page: 1, perPage: 25) {
    media(type: ANIME, sort: SCORE_DESC, isAdult: false) { ...Card }
  }
  popular: Page(page: 1, perPage: 25) {
    media(type: ANIME, sort: POPULARITY_DESC, isAdult: false) { ...Card }
  }
  movies: Page(page: 1, perPage: 25) {
    media(type: ANIME, format: MOVIE, sort: POPULARITY_DESC, isAdult: false) { ...Card }
  }
}
"#
);

const QUERY_HOME_SEASONAL: &str = card_query!(
    r#"
query ($season: MediaSeason, $seasonYear: Int, $nextSeason: MediaSeason, $nextYear: Int) {
  season: Page(page: 1, perPage: 25) {
    media(type: ANIME, season: $season, seasonYear: $seasonYear, sort: POPULARITY_DESC, isAdult: false) { ...Card }
  }
  upcoming: Page(page: 1, perPage: 25) {
    media(type: ANIME, season: $nextSeason, seasonYear: $nextYear, sort: POPULARITY_DESC, isAdult: false) { ...Card }
  }
}
"#
);

const QUERY_GENRE: &str = card_query!(
    r#"
query ($page: Int, $genre: String) {
  Page(page: $page, perPage: 25) {
    pageInfo { hasNextPage }
    media(type: ANIME, genre: $genre, sort: POPULARITY_DESC, isAdult: false) { ...Card }
  }
}
"#
);

const QUERY_SEASON_PAGE: &str = card_query!(
    r#"
query ($page: Int, $season: MediaSeason, $year: Int) {
  Page(page: $page, perPage: 25) {
    pageInfo { hasNextPage }
    media(type: ANIME, season: $season, seasonYear: $year, sort: POPULARITY_DESC, isAdult: false) { ...Card }
  }
}
"#
);

const QUERY_SORTED_FORMAT: &str = card_query!(
    r#"
query ($page: Int, $sort: [MediaSort], $format: MediaFormat) {
  Page(page: $page, perPage: 25) {
    pageInfo { hasNextPage }
    media(type: ANIME, format: $format, sort: $sort, isAdult: false) { ...Card }
  }
}
"#
);

const QUERY_SORTED: &str = card_query!(
    r#"
query ($page: Int, $sort: [MediaSort]) {
  Page(page: $page, perPage: 25) {
    pageInfo { hasNextPage }
    media(type: ANIME, sort: $sort, isAdult: false) { ...Card }
  }
}
"#
);

const QUERY_SCHEDULE: &str = card_query!(
    r#"
query ($from: Int, $to: Int) {
  Page(page: 1, perPage: 50) {
    airingSchedules(airingAt_greater: $from, airingAt_lesser: $to, sort: TIME) {
      airingAt
      episode
      media { ...Card }
    }
  }
}
"#
);

const QUERY_BROWSE: &str = card_query!(
    r#"
query (
  $page: Int,
  $search: String,
  $genre: String,
  $tag: String,
  $season: MediaSeason,
  $seasonYear: Int,
  $format: MediaFormat,
  $status: MediaStatus,
  $sort: [MediaSort]
) {
  Page(page: $page, perPage: 25) {
    pageInfo { hasNextPage }
    media(
      type: ANIME,
      search: $search,
      genre: $genre,
      tag: $tag,
      season: $season,
      seasonYear: $seasonYear,
      format: $format,
      status: $status,
      sort: $sort,
      isAdult: false
    ) { ...Card }
  }
}
"#
);

macro_rules! details_query {
    ($arg:expr) => {
        concat!(
            "query ($id: Int) {\n  Media(",
            $arg,
            ", type: ANIME) {",
            r#"
    id
    idMal
    title { english romaji native }
    synonyms
    format
    episodes
    duration
    status
    season
    seasonYear
    startDate { year month day }
    endDate { year month day }
    source
    averageScore
    favourites
    studios {
      edges {
        isMain
        node { name isAnimationStudio }
      }
    }
    rankings {
      rank
      context
      allTime
      year
      season
    }
    tags {
      name
      rank
      description
      isMediaSpoiler
      isGeneralSpoiler
    }
    externalLinks {
      site
      url
      type
      icon
      color
      language
    }
    characters(sort: [ROLE, RELEVANCE], perPage: 24) {
      edges {
        role
        node {
          id
          name { full }
          image { large medium }
        }
        voiceActors(language: JAPANESE, sort: RELEVANCE) {
          id
          name { full }
          image { large medium }
        }
        voiceActorsEn: voiceActors(language: ENGLISH, sort: RELEVANCE) {
          id
          name { full }
          image { large medium }
        }
      }
    }
  }
}
"#
        )
    };
}

const QUERY_DETAILS_AL: &str = details_query!("id: $id");
const QUERY_DETAILS_MAL: &str = details_query!("idMal: $id");

const QUERY_SINGLE_MAL: &str = card_query!(
    r#"
query ($id: Int) {
  Media(idMal: $id, type: ANIME) {
    ...Card
    streamingEpisodes { title }
  }
}
"#
);

const QUERY_SINGLE_AL: &str = card_query!(
    r#"
query ($id: Int) {
  Media(id: $id, type: ANIME) {
    ...Card
    streamingEpisodes { title }
  }
}
"#
);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeTitle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub english: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub romaji: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeAiring {
    /// Unix timestamp (seconds) of the next scheduled broadcast.
    pub airing_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode: Option<u32>,
}

/// Render-ready, show-grouped anime card returned by every shelf, hero, schedule, and browse query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeItem {
    /// Canonical Polarity id (`tt…`, `kitsu:…`, or `mal:…`).
    pub id: String,
    /// `"series"` or `"movie"`.
    #[serde(rename = "type")]
    pub ty: String,
    pub name: String,
    pub titles: AnimeTitle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster_fallback: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logos: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    /// Score out of 10 (e.g. 8.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episodes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certification: Option<String>,
    /// Season number to auto-select inside the unified show view when opened from a seasonal/schedule shelf.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season_hint: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub airing: Option<AnimeAiring>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mal_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anilist_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kitsu_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_date: Option<String>,
    #[serde(default)]
    pub mature: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeHome {
    pub season: Vec<AnimeItem>,
    pub trending: Vec<AnimeItem>,
    pub upcoming: Vec<AnimeItem>,
    pub top: Vec<AnimeItem>,
    pub popular: Vec<AnimeItem>,
    pub movies: Vec<AnimeItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeBrowseQuery {
    #[serde(default)]
    pub search: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub season: String,
    #[serde(default)]
    pub year: u16,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub sort: String,
    #[serde(default = "default_page")]
    pub page: u32,
}

fn default_page() -> u32 {
    1
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeBrowsePage {
    pub items: Vec<AnimeItem>,
    pub has_next_page: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeVoiceActor {
    pub id: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeCharacter {
    pub id: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_ja: Option<AnimeVoiceActor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_en: Option<AnimeVoiceActor>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeRanking {
    pub rank: u32,
    pub context: String,
    pub all_time: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeTag {
    pub name: String,
    pub rank: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub spoiler: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeExternalLink {
    pub site: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// Lazy-loaded rich anime details + characters & voice actors (1 AniList request, cached 7 days on disk).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeRichDetails {
    pub anilist_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mal_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episodes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season_year: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub average_score: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favourites: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub studios: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub producers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rankings: Vec<AnimeRanking>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<AnimeTag>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub streaming_links: Vec<AnimeExternalLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub characters: Vec<AnimeCharacter>,
}

/// Fast local anime identity info for any IMDb/Kitsu/MAL show opened in the unified title dialog.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeShowInfo {
    pub is_anime: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mal_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anilist_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kitsu_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imdb_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seasons: Vec<crate::anime_lists::AnimeMapping>,
}

/// Basic episode metadata for unmapped (`mal:` / `kitsu:`) shows that have no IMDb/TMDB entry yet.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JikanEpisode {
    pub number: u32,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aired: Option<String>,
    #[serde(default)]
    pub filler: bool,
    #[serde(default)]
    pub recap: bool,
}

type RawJson = Arc<Vec<u8>>;
type InflightCell = Arc<OnceCell<Result<RawJson, String>>>;

struct MemEntry {
    fetched_at: u64,
    last_used: u64,
    data: RawJson,
}

#[derive(Default)]
struct MemCache {
    clock: u64,
    entries: HashMap<String, MemEntry>,
}

impl MemCache {
    fn get_fresh(&mut self, key: &str, now: u64, ttl_secs: u64) -> Option<RawJson> {
        let entry = self.entries.get_mut(key)?;
        if now.saturating_sub(entry.fetched_at) < ttl_secs {
            self.clock = self.clock.wrapping_add(1);
            entry.last_used = self.clock;
            return Some(Arc::clone(&entry.data));
        }
        None
    }

    fn insert(&mut self, key: String, fetched_at: u64, data: RawJson) {
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        if !self.entries.contains_key(&key) && self.entries.len() >= MAX_MEM_ENTRIES {
            if let Some(evict_key) =
                self.entries.iter().min_by_key(|(_, e)| e.last_used).map(|(k, _)| k.clone())
            {
                self.entries.remove(&evict_key);
            }
        }
        self.entries.insert(key, MemEntry { fetched_at, last_used: tick, data });
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

struct RateState {
    next_slot: Option<Instant>,
    cooldown_until: Option<Instant>,
    remaining: Option<u32>,
}

pub struct AnimeCatalog {
    cache_dir: PathBuf,
    http: reqwest::Client,
    endpoint: String,
    pace: Duration,
    rate: StdMutex<RateState>,
    inflight: StdMutex<HashMap<String, InflightCell>>,
    mem: StdMutex<MemCache>,
    writes_since_prune: AtomicU64,
    pending_writes: Arc<AtomicUsize>,
    writes_done: Arc<Notify>,
}

impl AnimeCatalog {
    pub fn with_client(cache_dir: PathBuf, http: reqwest::Client) -> Self {
        Self::with_endpoint(cache_dir, http, ANILIST_ENDPOINT, ANILIST_PACE)
    }

    pub fn with_endpoint(cache_dir: PathBuf, http: reqwest::Client, endpoint: &str, pace: Duration) -> Self {
        Self {
            cache_dir: cache_dir.join(CACHE_DIR),
            http,
            endpoint: endpoint.trim_end_matches('/').to_owned(),
            pace,
            rate: StdMutex::new(RateState { next_slot: None, cooldown_until: None, remaining: None }),
            inflight: StdMutex::new(HashMap::new()),
            mem: StdMutex::new(MemCache::default()),
            writes_since_prune: AtomicU64::new(0),
            pending_writes: Arc::new(AtomicUsize::new(0)),
            writes_done: Arc::new(Notify::new()),
        }
    }

    /// Waits for any in-flight background disk writes to finish (used by `clear()` and deterministic tests).
    async fn flush_writes(&self) {
        while self.pending_writes.load(Ordering::Acquire) > 0 {
            let notified = self.writes_done.notified();
            tokio::pin!(notified);
            // Register waiter BEFORE re-checking the counter so `notify_waiters()` cannot be missed.
            notified.as_mut().enable();
            if self.pending_writes.load(Ordering::Acquire) == 0 {
                break;
            }
            notified.await;
        }
    }

    /// Total bytes on disk across cached anime catalog files.
    pub async fn size(&self) -> u64 {
        self.flush_writes().await;
        let mut total = 0u64;
        let Ok(mut rd) = tokio::fs::read_dir(&self.cache_dir).await else { return 0 };
        while let Ok(Some(entry)) = rd.next_entry().await {
            if let Ok(meta) = entry.metadata().await {
                if meta.is_file() {
                    total += meta.len();
                }
            }
        }
        total
    }

    /// Clears both in-memory and disk anime catalog caches.
    pub async fn clear(&self) {
        self.flush_writes().await;
        self.mem.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.inflight.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let _ = tokio::fs::remove_dir_all(&self.cache_dir).await;
    }

    /// Fetches the Anime home shelves in **one single batched GraphQL POST**.
    ///
    /// When `include_evergreen` is `false` (TMDB Discover serves evergreen shelves), only `season`
    /// and `upcoming` are requested. When `true`, all 6 shelves come back in one request.
    pub async fn home(&self, lists: &AnimeLists, include_evergreen: bool) -> Result<AnimeHome, String> {
        let (season, season_year) = current_anime_season(now_unix());
        let (next_season, next_year) = next_anime_season(season, season_year);

        let key = if include_evergreen {
            format!("home_full_{season}_{season_year}")
        } else {
            format!("home_seasonal_{season}_{season_year}")
        };
        let query = if include_evergreen { QUERY_HOME_FULL } else { QUERY_HOME_SEASONAL };

        let raw = self
            .cached_query(&key, query, TTL_SEASONAL, move || {
                json!({
                    "season": season,
                    "seasonYear": season_year,
                    "nextSeason": next_season,
                    "nextYear": next_year,
                })
            })
            .await?;
        let data: RawHomeData = serde_json::from_slice(&raw).map_err(|e| format!("decode anime home: {e}"))?;

        // Single batched `AnimeLists` read-lock acquisition for all 6 shelves (zero `AnimeMapping` clones).
        Ok(lists
            .with_lookup(|idx| AnimeHome {
                season: map_media_list(data.season.map(|p| p.media).unwrap_or_default(), idx, true),
                upcoming: map_media_list(data.upcoming.map(|p| p.media).unwrap_or_default(), idx, true),
                trending: map_media_list(data.trending.map(|p| p.media).unwrap_or_default(), idx, false),
                top: map_media_list(data.top.map(|p| p.media).unwrap_or_default(), idx, false),
                popular: map_media_list(data.popular.map(|p| p.media).unwrap_or_default(), idx, false),
                movies: map_media_list(data.movies.map(|p| p.media).unwrap_or_default(), idx, false),
            })
            .await)
    }

    pub async fn catalog_shelf(
        &self,
        shelf: &str,
        genre: Option<&str>,
        page: u32,
        lists: &AnimeLists,
    ) -> Result<AnimeBrowsePage, String> {
        let p = page.max(1);
        if let Some(g) = genre.map(str::trim).filter(|g| !g.is_empty()) {
            let key = format!("genre_{}_p{p}", g.to_ascii_lowercase());
            return self
                .page_query(&key, QUERY_GENRE, TTL_EVERGREEN, lists, false, || json!({ "page": p, "genre": g }))
                .await;
        }

        let (season, season_year) = current_anime_season(now_unix());
        let (next_season, next_year) = next_anime_season(season, season_year);
        match shelf {
            "season" => {
                self.page_query(
                    &format!("season_{season}_{season_year}_p{p}"),
                    QUERY_SEASON_PAGE,
                    TTL_SEASONAL,
                    lists,
                    true,
                    || json!({ "page": p, "season": season, "year": season_year }),
                )
                .await
            }
            "upcoming" => {
                self.page_query(
                    &format!("upcoming_{next_season}_{next_year}_p{p}"),
                    QUERY_SEASON_PAGE,
                    TTL_SEASONAL,
                    lists,
                    true,
                    || json!({ "page": p, "season": next_season, "year": next_year }),
                )
                .await
            }
            "trending" => self.sorted_shelf("trending", "TRENDING_DESC", None, p, TTL_SEASONAL, lists).await,
            "top" => self.sorted_shelf("top", "SCORE_DESC", None, p, TTL_EVERGREEN, lists).await,
            "popular" => self.sorted_shelf("popular", "POPULARITY_DESC", None, p, TTL_EVERGREEN, lists).await,
            "movies" => self.sorted_shelf("movies", "POPULARITY_DESC", Some("MOVIE"), p, TTL_EVERGREEN, lists).await,
            _ => Err(format!("unknown anime shelf: {shelf}")),
        }
    }

    async fn sorted_shelf(
        &self,
        name: &str,
        sort: &str,
        format_filter: Option<&str>,
        page: u32,
        ttl: Duration,
        lists: &AnimeLists,
    ) -> Result<AnimeBrowsePage, String> {
        let key = format!("shelf_{name}_p{page}");
        let query = if format_filter.is_some() { QUERY_SORTED_FORMAT } else { QUERY_SORTED };
        self.page_query(&key, query, ttl, lists, false, || {
            let mut vars = json!({ "page": page, "sort": [sort] });
            if let Some(f) = format_filter {
                vars["format"] = json!(f);
            }
            vars
        })
        .await
    }

    /// Airing schedule for one weekday (`"monday"`..`"sunday"`) or the next 7 days when `None`.
    pub async fn schedule(&self, day: Option<&str>, lists: &AnimeLists) -> Result<Vec<AnimeItem>, String> {
        let now = now_unix();
        let (key, from, to) = match day.and_then(parse_weekday) {
            Some(target_wd) => {
                let (start, end) = weekday_utc_window(now, target_wd);
                let bucket = start / 86_400;
                (format!("schedule_{target_wd}_{bucket}"), start, end)
            }
            None => {
                let bucket = now / 3600;
                (format!("schedule_week_{bucket}"), now.saturating_sub(1800), now + 7 * 86_400)
            }
        };

        let raw = self.cached_query(&key, QUERY_SCHEDULE, TTL_SCHEDULE, || json!({ "from": from, "to": to })).await?;
        let resp: RawScheduleResp = serde_json::from_slice(&raw).map_err(|e| format!("decode schedule: {e}"))?;

        let mut items = lists
            .with_lookup(|idx| {
                let mut out = Vec::with_capacity(resp.page.airing_schedules.len());
                let mut seen = HashSet::with_capacity(resp.page.airing_schedules.len());
                for slot in resp.page.airing_schedules {
                    let Some(media) = slot.media else { continue };
                    if media.is_adult {
                        continue;
                    }
                    let mapped = idx.and_then(|i| i.card_mapping(media.id, media.id_mal));
                    let ids = resolve_canonical_ids(&media, mapped);
                    if !seen.insert(ids.id.clone()) {
                        continue;
                    }
                    let mut item = raw_to_item(media, mapped, ids, true);
                    item.airing =
                        Some(AnimeAiring { airing_at: slot.airing_at, label: None, episode: Some(slot.episode) });
                    out.push(item);
                }
                out
            })
            .await;

        items.sort_by_key(|a| a.airing.as_ref().map(|x| x.airing_at).unwrap_or(u64::MAX));
        Ok(items)
    }

    /// Filterable/searchable anime browse grid powered by batched AniList GraphQL.
    pub async fn browse(&self, q: &AnimeBrowseQuery, lists: &AnimeLists) -> Result<AnimeBrowsePage, String> {
        let page = q.page.max(1);
        let search = q.search.trim();
        let genre = q.genre.trim();
        let tag = q.tag.trim();
        let season = anilist_season(&q.season);
        let format = anilist_format(&q.format);
        let status = anilist_status(&q.status);
        let sort: &'static [&'static str] = match q.sort.trim() {
            "SCORE_DESC" => &["SCORE_DESC"],
            "START_DATE_DESC" => &["START_DATE_DESC"],
            "TITLE_ROMAJI" => &["TITLE_ROMAJI"],
            "TRENDING_DESC" => &["TRENDING_DESC"],
            "POPULARITY_DESC" => &["POPULARITY_DESC"],
            _ if !search.is_empty() => &["SEARCH_MATCH", "POPULARITY_DESC"],
            _ => &["POPULARITY_DESC"],
        };

        // Compute cache key directly from normalized fields without building `serde_json::Map` on cache hits.
        let mut h = 0xcbf29ce484222325u64;
        fnv1a_feed(&mut h, &page.to_le_bytes());
        fnv1a_field(&mut h, search);
        fnv1a_field(&mut h, genre);
        fnv1a_field(&mut h, tag);
        fnv1a_field(&mut h, season.unwrap_or(""));
        fnv1a_feed(&mut h, &q.year.to_le_bytes());
        fnv1a_field(&mut h, format.unwrap_or(""));
        fnv1a_field(&mut h, status.unwrap_or(""));
        for s in sort {
            fnv1a_field(&mut h, s);
        }
        let key = format!("browse_{h:x}");
        let seasonal = season.is_some();

        self.page_query(&key, QUERY_BROWSE, TTL_BROWSE, lists, seasonal, || {
            let mut vars = serde_json::Map::new();
            vars.insert("page".into(), json!(page));
            vars.insert("sort".into(), json!(sort));
            if !search.is_empty() {
                vars.insert("search".into(), json!(search));
            }
            if !genre.is_empty() {
                vars.insert("genre".into(), json!(genre));
            }
            if !tag.is_empty() {
                vars.insert("tag".into(), json!(tag));
            }
            if let Some(s) = season {
                vars.insert("season".into(), json!(s));
            }
            if q.year > 0 {
                vars.insert("seasonYear".into(), json!(q.year));
            }
            if let Some(f) = format {
                vars.insert("format".into(), json!(f));
            }
            if let Some(st) = status {
                vars.insert("status".into(), json!(st));
            }
            serde_json::Value::Object(vars)
        })
        .await
    }

    /// Lazy-loaded rich anime details (rankings, facts, studios, tags, official links, characters & VAs)
    /// in a single AniList request, cached 7 days on disk.
    pub async fn details(&self, anilist_id: Option<u32>, mal_id: Option<u32>) -> Result<AnimeRichDetails, String> {
        let (key, query, id) = if let Some(al) = anilist_id.filter(|&n| n > 0) {
            (format!("details_al_{al}"), QUERY_DETAILS_AL, al)
        } else if let Some(mal) = mal_id.filter(|&n| n > 0) {
            (format!("details_mal_{mal}"), QUERY_DETAILS_MAL, mal)
        } else {
            return Err("anime details needs anilist_id or mal_id".into());
        };
        let raw = self.cached_query(&key, query, TTL_CHARACTERS, || json!({ "id": id })).await?;
        let resp: RawRichDetailsResp = serde_json::from_slice(&raw).map_err(|e| format!("decode anime details: {e}"))?;
        let Some(m) = resp.media else { return Ok(AnimeRichDetails::default()) };

        let mut studios = Vec::new();
        let mut producers = Vec::new();
        for edge in m.studios.edges {
            let name = edge.node.name.trim();
            if name.is_empty() {
                continue;
            }
            if edge.node.is_animation_studio {
                if !studios.iter().any(|s: &String| s.eq_ignore_ascii_case(name)) {
                    studios.push(name.to_owned());
                }
            } else if !producers.iter().any(|p: &String| p.eq_ignore_ascii_case(name)) {
                producers.push(name.to_owned());
            }
        }
        producers.truncate(5);

        let mut synonyms = Vec::new();
        for cand in [m.title.romaji, m.title.english, m.title.native].into_iter().flatten().chain(m.synonyms) {
            let t = cand.trim();
            if !t.is_empty() && !synonyms.iter().any(|s: &String| s.eq_ignore_ascii_case(t)) {
                synonyms.push(t.to_owned());
            }
        }
        synonyms.truncate(5);

        let rankings: Vec<AnimeRanking> = m
            .rankings
            .into_iter()
            .filter(|r| r.rank > 0 && r.rank <= 100)
            .take(4)
            .map(|r| AnimeRanking {
                rank: r.rank,
                context: r.context,
                all_time: r.all_time,
                year: r.year,
                season: r.season,
            })
            .collect();

        let tags: Vec<AnimeTag> = m
            .tags
            .into_iter()
            .filter(|t| t.rank >= 40)
            .take(24)
            .map(|t| AnimeTag {
                name: t.name,
                rank: t.rank,
                description: t.description.filter(|s| !s.trim().is_empty()),
                spoiler: t.is_media_spoiler || t.is_general_spoiler,
            })
            .collect();

        let mut seen_sites = HashSet::new();
        let streaming_links: Vec<AnimeExternalLink> = m
            .external_links
            .into_iter()
            .filter(|l| l.ty.as_deref() == Some("STREAMING") && l.url.starts_with("https://"))
            .filter(|l| seen_sites.insert((l.site.clone(), l.language.clone())))
            .map(|l| AnimeExternalLink {
                site: l.site,
                url: l.url,
                icon: l.icon.filter(|u| u.starts_with("https://")),
                color: l.color,
                language: l.language.filter(|s| !s.trim().is_empty()),
            })
            .collect();

        let characters = map_characters(m.characters.edges);

        Ok(AnimeRichDetails {
            anilist_id: m.id,
            mal_id: m.id_mal,
            format: m.format,
            episodes: m.episodes,
            duration: m.duration,
            status: m.status,
            season: m.season,
            season_year: m.season_year,
            start_date: format_fuzzy_date(m.start_date.as_ref()),
            end_date: format_fuzzy_date(m.end_date.as_ref()),
            source: m.source,
            average_score: m.average_score,
            favourites: m.favourites,
            studios,
            producers,
            synonyms,
            rankings,
            tags,
            streaming_links,
            characters,
        })
    }

    /// Lazy-loaded character & voice actor list for an anime by MAL id (cached 7 days on disk).
    /// Shares the `details_mal_{mal_id}` cache so opening a show page + characters costs 1 AniList query, not 2.
    pub async fn characters(&self, mal_id: u32) -> Result<Vec<AnimeCharacter>, String> {
        if mal_id == 0 {
            return Ok(Vec::new());
        }
        self.details(None, Some(mal_id)).await.map(|d| d.characters)
    }

    /// Fallback details + episode list for a brand-new or Kitsu-only anime that isn't on IMDb/TMDB yet.
    pub async fn mal_entry(&self, mal_id: u32, lists: &AnimeLists) -> Result<(AnimeItem, Vec<JikanEpisode>), String> {
        let key = format!("mal_detail_{mal_id}");
        self.single_entry(&key, QUERY_SINGLE_MAL, mal_id, Some(mal_id), lists).await
    }

    /// Fallback details + episode list by AniList id for brand-new entries without an IMDb/MAL id yet.
    pub async fn anilist_entry(
        &self,
        anilist_id: u32,
        lists: &AnimeLists,
    ) -> Result<(AnimeItem, Vec<JikanEpisode>), String> {
        let key = format!("al_detail_{anilist_id}");
        self.single_entry(&key, QUERY_SINGLE_AL, anilist_id, None, lists).await
    }

    async fn single_entry(
        &self,
        key: &str,
        query: &str,
        id: u32,
        fallback_mal: Option<u32>,
        lists: &AnimeLists,
    ) -> Result<(AnimeItem, Vec<JikanEpisode>), String> {
        let raw = self.cached_query(key, query, TTL_META, || json!({ "id": id })).await?;
        let resp: RawSingleMediaResp = serde_json::from_slice(&raw).map_err(|e| format!("decode anime: {e}"))?;
        let RawSingleMedia { card, streaming_episodes } =
            resp.media.ok_or_else(|| format!("anime {key} not found"))?;
        let item = lists
            .with_lookup(|idx| {
                let mapped = idx.and_then(|i| i.card_mapping(card.id, card.id_mal.or(fallback_mal)));
                let ids = resolve_canonical_ids(&card, mapped);
                raw_to_item(card, mapped, ids, false)
            })
            .await;

        let episodes: Vec<JikanEpisode> = streaming_episodes
            .into_iter()
            .enumerate()
            .map(|(idx, e)| {
                let num = (idx + 1) as u32;
                let title = e.title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| format!("Episode {num}"));
                JikanEpisode { number: num, title, aired: None, filler: false, recap: false }
            })
            .collect();
        Ok((item, episodes))
    }

    async fn page_query(
        &self,
        cache_key: &str,
        query: &str,
        ttl: Duration,
        lists: &AnimeLists,
        seasonal: bool,
        build_vars: impl FnOnce() -> serde_json::Value,
    ) -> Result<AnimeBrowsePage, String> {
        let raw = self.cached_query(cache_key, query, ttl, build_vars).await?;
        let resp: RawPageResp = serde_json::from_slice(&raw).map_err(|e| format!("decode anime page: {e}"))?;
        let has_next_page = resp.page.page_info.has_next_page;
        let items = lists.with_lookup(|idx| map_media_list(resp.page.media, idx, seasonal)).await;
        Ok(AnimeBrowsePage { items, has_next_page })
    }

    async fn cached_query(
        &self,
        key: &str,
        query: &str,
        ttl: Duration,
        build_vars: impl FnOnce() -> serde_json::Value,
    ) -> Result<RawJson, String> {
        let now = now_unix();
        // 1. Hot in-memory hit: O(1) `Arc::clone()` under a brief `std::sync::Mutex`.
        if let Some(val) = self.mem.lock().unwrap_or_else(|e| e.into_inner()).get_fresh(key, now, ttl.as_secs()) {
            return Ok(val);
        }

        // 2. Singleflight coalescing (covers BOTH cold disk read AND upstream fetch + error coalescing).
        let (cell, is_owner) = {
            let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = map.get(key) {
                (Arc::clone(existing), false)
            } else {
                let c: InflightCell = Arc::new(OnceCell::new());
                map.insert(key.to_owned(), Arc::clone(&c));
                (c, true)
            }
        };
        let _guard = InflightGuard { map: &self.inflight, key, cell: Arc::clone(&cell), active: is_owner };

        let result = cell
            .get_or_init(|| async {
                // Re-check hot mem inside the flight in case an earlier flight just finished.
                let now_inner = now_unix();
                if let Some(val) =
                    self.mem.lock().unwrap_or_else(|e| e.into_inner()).get_fresh(key, now_inner, ttl.as_secs())
                {
                    return Ok(val);
                }

                // Cold disk read inside singleflight so N concurrent callers only read the file once.
                let disk = self.read_disk(key).await;
                if let Some((fetched_at, ref data)) = disk {
                    if now_inner.saturating_sub(fetched_at) < ttl.as_secs() {
                        self.mem.lock().unwrap_or_else(|e| e.into_inner()).insert(
                            key.to_owned(),
                            fetched_at,
                            Arc::clone(data),
                        );
                        return Ok(Arc::clone(data));
                    }
                }

                let variables = build_vars();
                match self.post_anilist(query, &variables).await {
                    Ok(val) => {
                        let ts = now_unix();
                        self.mem.lock().unwrap_or_else(|e| e.into_inner()).insert(
                            key.to_owned(),
                            ts,
                            Arc::clone(&val),
                        );
                        self.spawn_write_disk(key.to_owned(), ts, Arc::clone(&val));
                        Ok(val)
                    }
                    Err(e) => {
                        if let Some((stale_ts, stale_data)) = disk {
                            tracing::warn!("anime catalog {key} failed ({e}); serving stale disk cache");
                            self.mem.lock().unwrap_or_else(|e| e.into_inner()).insert(
                                key.to_owned(),
                                stale_ts,
                                Arc::clone(&stale_data),
                            );
                            Ok(stale_data)
                        } else {
                            Err(e)
                        }
                    }
                }
            })
            .await
            .clone();

        result
    }

    async fn post_anilist(&self, query: &str, variables: &serde_json::Value) -> Result<RawJson, String> {
        let body = json!({ "query": query, "variables": variables });
        let mut attempt = 0u32;
        loop {
            // Slot-reservation pacing: lock is NEVER held across `.await`, and 429 cooldowns are shared!
            let sleep_until = {
                let mut rate = self.rate.lock().unwrap_or_else(|e| e.into_inner());
                let now = Instant::now();
                let mut target = now;
                if let Some(next) = rate.next_slot {
                    if next > target {
                        target = next;
                    }
                }
                if let Some(cd) = rate.cooldown_until {
                    if cd > target {
                        target = cd;
                    }
                }
                let step = if self.pace.is_zero() {
                    Duration::ZERO
                } else if rate.remaining.is_some_and(|r| r <= 5) {
                    self.pace.max(LOW_QUOTA_PACE)
                } else {
                    self.pace
                };
                rate.next_slot = if step.is_zero() { None } else { Some(target + step) };
                (target > now).then_some(target)
            };
            if let Some(until) = sleep_until {
                tokio::time::sleep_until(until.into()).await;
            }

            attempt += 1;
            let res = self
                .http
                .post(&self.endpoint)
                .header("Accept", "application/json")
                .json(&body)
                .timeout(Duration::from_secs(12))
                .send()
                .await
                .map_err(|e| format!("anilist request failed: {e}"))?;
            let status = res.status().as_u16();
            let retry_after =
                res.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<u64>().ok());
            let remaining = res
                .headers()
                .get("x-ratelimit-remaining")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u32>().ok());
            if let Some(rem) = remaining {
                let mut rate = self.rate.lock().unwrap_or_else(|e| e.into_inner());
                rate.remaining = Some(rem);
            }

            if (status == 429 || status >= 500) && attempt < MAX_RETRIES {
                let wait = retry_after
                    .map(|s| Duration::from_secs(s.min(10)))
                    .unwrap_or_else(|| Duration::from_millis(1500 * u64::from(attempt)));
                if status == 429 {
                    let cd = Instant::now() + wait;
                    let mut rate = self.rate.lock().unwrap_or_else(|e| e.into_inner());
                    if rate.cooldown_until.is_none_or(|prev| cd > prev) {
                        rate.cooldown_until = Some(cd);
                    }
                }
                tokio::time::sleep(wait).await;
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(format!("anilist answered {status}"));
            }
            let bytes = res.bytes().await.map_err(|e| format!("anilist body failed: {e}"))?;
            if let Some(data_slice) = extract_json_field(&bytes, "data") {
                if data_slice != b"null" {
                    return Ok(Arc::new(data_slice.to_vec()));
                }
            }
            let err_env: GraphQlErrorEnvelope = serde_json::from_slice(&bytes).unwrap_or_default();
            let msg = err_env
                .errors
                .first()
                .and_then(|e| e.message.as_deref())
                .unwrap_or("empty response");
            return Err(format!("anilist error: {msg}"));
        }
    }

    fn cache_path(&self, key: &str) -> PathBuf {
        cache_path_in(&self.cache_dir, key)
    }

    async fn read_disk(&self, key: &str) -> Option<(u64, RawJson)> {
        let bytes = tokio::fs::read(self.cache_path(key)).await.ok()?;
        parse_disk_envelope(&bytes)
    }

    /// Persists raw `"data"` JSON bytes asynchronously off the caller's hot path with unique temp files
    /// and periodic background disk cache pruning.
    fn spawn_write_disk(&self, key: String, fetched_at: u64, data: RawJson) {
        let cache_dir = self.cache_dir.clone();
        let pending = Arc::clone(&self.pending_writes);
        let done = Arc::clone(&self.writes_done);
        let should_prune = self.writes_since_prune.fetch_add(1, Ordering::Relaxed).is_multiple_of(DISK_PRUNE_INTERVAL);
        pending.fetch_add(1, Ordering::AcqRel);

        tokio::spawn(async move {
            let _finish = PendingWriteGuard { pending, done };
            let path = cache_path_in(&cache_dir, &key);
            if let Some(parent) = path.parent() {
                let _ = tokio::fs::create_dir_all(parent).await;
            }
            let header = format!(r#"{{"version":{CACHE_VERSION},"fetched_at":{fetched_at},"data":"#);
            let mut buf = Vec::with_capacity(header.len() + data.len() + 1);
            buf.extend_from_slice(header.as_bytes());
            buf.extend_from_slice(&data);
            buf.push(b'}');

            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let tmp = path.with_extension(format!("json.tmp.{}.{seq}", std::process::id()));
            if tokio::fs::write(&tmp, &buf).await.is_err() || tokio::fs::rename(&tmp, &path).await.is_err() {
                let _ = tokio::fs::remove_file(&tmp).await;
            }
            if should_prune {
                prune_disk_cache(&cache_dir).await;
            }
        });
    }
}

struct InflightGuard<'a> {
    map: &'a StdMutex<HashMap<String, InflightCell>>,
    key: &'a str,
    cell: InflightCell,
    active: bool,
}

impl Drop for InflightGuard<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if map.get(self.key).is_some_and(|c| Arc::ptr_eq(c, &self.cell)) {
            map.remove(self.key);
        }
    }
}

struct PendingWriteGuard {
    pending: Arc<AtomicUsize>,
    done: Arc<Notify>,
}

impl Drop for PendingWriteGuard {
    fn drop(&mut self) {
        if self.pending.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.done.notify_waiters();
        }
    }
}

fn cache_path_in(cache_dir: &std::path::Path, key: &str) -> PathBuf {
    let mut name = String::with_capacity(key.len() + 5);
    for c in key.chars() {
        name.push(if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' });
    }
    name.push_str(".json");
    cache_dir.join(name)
}

/// Prunes stale (> `MAX_DISK_AGE`), leftover `.tmp`, and excess (> `MAX_DISK_FILES`) files in `anime-catalog/`.
async fn prune_disk_cache(cache_dir: &std::path::Path) {
    let Ok(mut rd) = tokio::fs::read_dir(cache_dir).await else { return };
    let now = SystemTime::now();
    let mut files: Vec<(SystemTime, PathBuf)> = Vec::new();
    while let Ok(Some(entry)) = rd.next_entry().await {
        let path = entry.path();
        let Ok(meta) = entry.metadata().await else { continue };
        if !meta.is_file() {
            continue;
        }
        let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
        let age = now.duration_since(mtime).unwrap_or_default();
        let is_tmp = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains(".json.tmp"));
        if (is_tmp && age > Duration::from_secs(300)) || (!is_tmp && age > MAX_DISK_AGE) {
            let _ = tokio::fs::remove_file(&path).await;
        } else if !is_tmp {
            files.push((mtime, path));
        }
    }
    if files.len() > MAX_DISK_FILES {
        files.sort_unstable_by_key(|(t, _)| *t);
        for (_, path) in &files[..files.len() - MAX_DISK_FILES] {
            let _ = tokio::fs::remove_file(path).await;
        }
    }
}

/// Parses our v4 disk cache envelope without building a `serde_json::Value` DOM tree.
fn parse_disk_envelope(bytes: &[u8]) -> Option<(u64, RawJson)> {
    let ver_slice = extract_json_field(bytes, "version")?;
    let ver: u32 = std::str::from_utf8(ver_slice).ok()?.parse().ok()?;
    if ver != CACHE_VERSION {
        return None;
    }
    let ts_slice = extract_json_field(bytes, "fetched_at")?;
    let fetched_at: u64 = std::str::from_utf8(ts_slice).ok()?.parse().ok()?;
    let data_slice = extract_json_field(bytes, "data")?;
    if data_slice == b"null" {
        return None;
    }
    Some((fetched_at, Arc::new(data_slice.to_vec())))
}

/// Zero-DOM RFC-8259 scanner extracting the raw byte slice of a top-level field from a JSON object.
fn extract_json_field<'a>(bytes: &'a [u8], target: &str) -> Option<&'a [u8]> {
    let mut i = skip_ws(bytes, 0);
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    let target_bytes = target.as_bytes();
    loop {
        i = skip_ws(bytes, i);
        if i >= bytes.len() || bytes[i] == b'}' {
            return None;
        }
        if bytes[i] != b'"' {
            return None;
        }
        let key_start = i + 1;
        let key_end = scan_string_end(bytes, i)?;
        let key = &bytes[key_start..key_end - 1];
        i = skip_ws(bytes, key_end);
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i = skip_ws(bytes, i + 1);
        let val_start = i;
        let val_end = scan_value_end(bytes, i)?;
        if key == target_bytes {
            return Some(bytes[val_start..val_end].trim_ascii());
        }
        i = skip_ws(bytes, val_end);
        match bytes.get(i) {
            Some(&b',') => i += 1,
            Some(&b'}') => return None,
            _ => return None,
        }
    }
}

#[inline]
fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

#[inline]
fn scan_string_end(bytes: &[u8], start_quote: usize) -> Option<usize> {
    let mut i = start_quote + 1;
    let mut escape = false;
    while i < bytes.len() {
        let b = bytes[i];
        if escape {
            escape = false;
        } else if b == b'\\' {
            escape = true;
        } else if b == b'"' {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

fn scan_value_end(bytes: &[u8], start: usize) -> Option<usize> {
    match *bytes.get(start)? {
        b'"' => scan_string_end(bytes, start),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut in_str = false;
            let mut escape = false;
            let mut i = start;
            while i < bytes.len() {
                let b = bytes[i];
                if in_str {
                    if escape {
                        escape = false;
                    } else if b == b'\\' {
                        escape = true;
                    } else if b == b'"' {
                        in_str = false;
                    }
                    i += 1;
                    continue;
                }
                match b {
                    b'"' => in_str = true,
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth = depth.checked_sub(1)?;
                        if depth == 0 {
                            return Some(i + 1);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            None
        }
        _ => {
            let mut i = start;
            while i < bytes.len() && !matches!(bytes[i], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n') {
                i += 1;
            }
            (i > start).then_some(i)
        }
    }
}

// --- AniList Wire Types & Mapping Helpers ----------------------------------

#[derive(Default, Deserialize)]
struct GraphQlErrorEnvelope {
    #[serde(default)]
    errors: Vec<GraphQlErrorItem>,
}

#[derive(Deserialize)]
struct GraphQlErrorItem {
    #[serde(default)]
    message: Option<String>,
}

#[derive(Deserialize)]
struct RawHomeData {
    #[serde(default)]
    season: Option<RawMediaPage>,
    #[serde(default)]
    upcoming: Option<RawMediaPage>,
    #[serde(default)]
    trending: Option<RawMediaPage>,
    #[serde(default)]
    top: Option<RawMediaPage>,
    #[serde(default)]
    popular: Option<RawMediaPage>,
    #[serde(default)]
    movies: Option<RawMediaPage>,
}

#[derive(Deserialize)]
struct RawPageResp {
    #[serde(rename = "Page")]
    page: RawMediaPage,
}

#[derive(Default, Deserialize)]
struct RawMediaPage {
    #[serde(rename = "pageInfo", default)]
    page_info: RawPageInfo,
    #[serde(default)]
    media: Vec<RawMedia>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPageInfo {
    #[serde(default)]
    has_next_page: bool,
}

#[derive(Deserialize)]
struct RawScheduleResp {
    #[serde(rename = "Page")]
    page: RawSchedulePage,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSchedulePage {
    #[serde(default)]
    airing_schedules: Vec<RawAiringSlot>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAiringSlot {
    airing_at: u64,
    episode: u32,
    #[serde(default)]
    media: Option<RawMedia>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMedia {
    id: u32,
    #[serde(default)]
    id_mal: Option<u32>,
    #[serde(default)]
    title: RawTitle,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    episodes: Option<u32>,
    #[serde(default)]
    duration: Option<u32>,
    #[serde(default)]
    season_year: Option<u16>,
    #[serde(default)]
    average_score: Option<u32>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    is_adult: bool,
    #[serde(default)]
    start_date: Option<RawFuzzyDate>,
    #[serde(default)]
    cover_image: RawCoverImage,
    #[serde(default)]
    banner_image: Option<String>,
    #[serde(default)]
    next_airing_episode: Option<RawNextAiring>,
}

#[derive(Default, Deserialize)]
struct RawTitle {
    #[serde(default)]
    english: Option<String>,
    #[serde(default)]
    romaji: Option<String>,
    #[serde(default)]
    native: Option<String>,
}

#[derive(Default, Deserialize)]
struct RawFuzzyDate {
    #[serde(default)]
    year: Option<u16>,
    #[serde(default)]
    month: Option<u8>,
    #[serde(default)]
    day: Option<u8>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCoverImage {
    #[serde(default)]
    extra_large: Option<String>,
    #[serde(default)]
    large: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNextAiring {
    airing_at: u64,
    episode: u32,
}

#[derive(Deserialize)]
struct RawRichDetailsResp {
    #[serde(rename = "Media")]
    media: Option<RawRichDetailsMedia>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRichDetailsMedia {
    id: u32,
    #[serde(default)]
    id_mal: Option<u32>,
    #[serde(default)]
    title: RawTitle,
    #[serde(default)]
    synonyms: Vec<String>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    episodes: Option<u32>,
    #[serde(default)]
    duration: Option<u32>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    season: Option<String>,
    #[serde(default)]
    season_year: Option<u16>,
    #[serde(default)]
    start_date: Option<RawFuzzyDate>,
    #[serde(default)]
    end_date: Option<RawFuzzyDate>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    average_score: Option<u32>,
    #[serde(default)]
    favourites: Option<u32>,
    #[serde(default)]
    studios: RawStudioConnection,
    #[serde(default)]
    rankings: Vec<RawRanking>,
    #[serde(default)]
    tags: Vec<RawTag>,
    #[serde(default)]
    external_links: Vec<RawExternalLink>,
    #[serde(default)]
    characters: RawCharacterConnection,
}

#[derive(Default, Deserialize)]
struct RawStudioConnection {
    #[serde(default)]
    edges: Vec<RawStudioEdge>,
}

#[derive(Deserialize)]
struct RawStudioEdge {
    node: RawStudioNode,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStudioNode {
    name: String,
    #[serde(default)]
    is_animation_studio: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRanking {
    rank: u32,
    #[serde(default)]
    context: String,
    #[serde(default)]
    all_time: bool,
    #[serde(default)]
    year: Option<u16>,
    #[serde(default)]
    season: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTag {
    name: String,
    #[serde(default)]
    rank: u32,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    is_media_spoiler: bool,
    #[serde(default)]
    is_general_spoiler: bool,
}

#[derive(Deserialize)]
struct RawExternalLink {
    site: String,
    url: String,
    #[serde(rename = "type", default)]
    ty: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    language: Option<String>,
}

fn format_fuzzy_date(d: Option<&RawFuzzyDate>) -> Option<String> {
    let d = d?;
    let y = d.year?;
    match (d.month, d.day) {
        (Some(m), Some(day)) => Some(format!("{y:04}-{m:02}-{day:02}")),
        (Some(m), None) => Some(format!("{y:04}-{m:02}")),
        _ => Some(format!("{y:04}")),
    }
}

#[derive(Default, Deserialize)]
struct RawCharacterConnection {
    #[serde(default)]
    edges: Vec<RawCharacterEdge>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCharacterEdge {
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    node: Option<RawCharacterNode>,
    #[serde(default)]
    voice_actors: Vec<RawVoiceActor>,
    #[serde(default)]
    voice_actors_en: Vec<RawVoiceActor>,
}

#[derive(Deserialize)]
struct RawCharacterNode {
    id: u32,
    #[serde(default)]
    name: RawPersonName,
    #[serde(default)]
    image: RawPersonImage,
}

#[derive(Deserialize)]
struct RawVoiceActor {
    id: u32,
    #[serde(default)]
    name: RawPersonName,
    #[serde(default)]
    image: RawPersonImage,
}

#[derive(Default, Deserialize)]
struct RawPersonName {
    #[serde(default)]
    full: Option<String>,
}

#[derive(Default, Deserialize)]
struct RawPersonImage {
    #[serde(default)]
    large: Option<String>,
    #[serde(default)]
    medium: Option<String>,
}

#[derive(Deserialize)]
struct RawSingleMediaResp {
    #[serde(rename = "Media")]
    media: Option<RawSingleMedia>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSingleMedia {
    #[serde(flatten)]
    card: RawMedia,
    #[serde(default)]
    streaming_episodes: Vec<RawStreamingEpisode>,
}

#[derive(Deserialize)]
struct RawStreamingEpisode {
    #[serde(default)]
    title: Option<String>,
}

fn map_characters(edges: Vec<RawCharacterEdge>) -> Vec<AnimeCharacter> {
    let to_va = |v: RawVoiceActor| AnimeVoiceActor {
        id: v.id,
        name: v.name.full.unwrap_or_default(),
        image: v.image.large.or(v.image.medium),
    };
    let mut out: Vec<AnimeCharacter> = edges
        .into_iter()
        .filter_map(|edge| {
            let node = edge.node?;
            let role = match edge.role.as_deref() {
                Some("MAIN") => "Main".to_owned(),
                Some("SUPPORTING") => "Supporting".to_owned(),
                Some("BACKGROUND") => "Background".to_owned(),
                Some(_) => edge.role.unwrap_or_default(),
                None => "Supporting".to_owned(),
            };
            Some(AnimeCharacter {
                id: node.id,
                name: node.name.full.unwrap_or_default(),
                image: node.image.large.or(node.image.medium),
                role,
                voice_ja: edge.voice_actors.into_iter().next().map(to_va),
                voice_en: edge.voice_actors_en.into_iter().next().map(to_va),
            })
        })
        .collect();
    out.sort_by_key(|c| if c.role.eq_ignore_ascii_case("main") { 0 } else { 1 });
    out
}

struct CanonicalIds<'a> {
    id: String,
    imdb: Option<&'a str>,
    kitsu: Option<u32>,
    mal: Option<u32>,
    tmdb: Option<u32>,
}

#[inline]
fn resolve_canonical_ids<'a>(a: &RawMedia, mapped: Option<CardMapping<'a>>) -> CanonicalIds<'a> {
    let imdb = mapped.and_then(|m| m.imdb_id).filter(|s| s.starts_with("tt"));
    let kitsu = mapped.and_then(|m| m.kitsu_id);
    let mal = a.id_mal.or_else(|| mapped.and_then(|m| m.mal_id));
    let tmdb = mapped.and_then(|m| m.themoviedb_id);

    let id = imdb
        .map(str::to_owned)
        .or_else(|| kitsu.map(|k| format!("kitsu:{k}")))
        .or_else(|| mal.map(|m| format!("mal:{m}")))
        .unwrap_or_else(|| format!("anilist:{}", a.id));

    CanonicalIds { id, imdb, kitsu, mal, tmdb }
}

fn map_media_list(list: Vec<RawMedia>, idx: Option<AnimeIndexRef<'_>>, seasonal: bool) -> Vec<AnimeItem> {
    let mut items = Vec::with_capacity(list.len());
    let mut seen = HashSet::with_capacity(list.len());
    for entry in list {
        if entry.is_adult {
            continue;
        }
        let mapped = idx.and_then(|i| i.card_mapping(entry.id, entry.id_mal));
        let ids = resolve_canonical_ids(&entry, mapped);
        // Dedupe BEFORE constructing `AnimeItem` (avoids `strip_html`, `parse_season_number`, and URL formatting on dupes).
        if !seen.insert(ids.id.clone()) {
            continue;
        }
        items.push(raw_to_item(entry, mapped, ids, seasonal));
    }
    items
}

fn raw_to_item(a: RawMedia, mapped: Option<CardMapping<'_>>, ids: CanonicalIds<'_>, seasonal: bool) -> AnimeItem {
    let is_movie = a.format.as_deref().is_some_and(|f| f.eq_ignore_ascii_case("MOVIE"));
    let ty = if is_movie { "movie" } else { "series" }.to_owned();

    let anilist_cover = a.cover_image.extra_large.or(a.cover_image.large);
    // Deterministic metahub poster (carrying the official title logo), fanart & logo when an IMDb
    // id is known; preserve AniList's textless cover art in `poster_fallback` for 404 fallback and
    // hero slots. TMDB hydration overrides poster/background/logo when a TMDB key is configured.
    let poster = ids
        .imdb
        .map(|tt| format!("https://images.metahub.space/poster/medium/{tt}/img"))
        .or_else(|| anilist_cover.clone());
    let poster_fallback = anilist_cover;
    let background =
        ids.imdb.map(|tt| format!("https://images.metahub.space/background/large/{tt}/img")).or(a.banner_image);
    let logo = ids.imdb.map(|tt| format!("https://images.metahub.space/logo/medium/{tt}/img"));
    let logos = logo.clone().into_iter().collect();

    let start_date = a.start_date.as_ref().and_then(|d| {
        let y = d.year?;
        match (d.month, d.day) {
            (Some(m), Some(day)) => Some(format!("{y:04}-{m:02}-{day:02}")),
            (Some(m), None) => Some(format!("{y:04}-{m:02}-01")),
            _ => Some(format!("{y:04}-01-01")),
        }
    });
    let year = a.season_year.or_else(|| a.start_date.as_ref().and_then(|d| d.year));
    let score = a.average_score.filter(|&s| s > 0).map(|s| (s as f32) / 10.0);

    let mature =
        a.is_adult || a.genres.iter().any(|g| g.eq_ignore_ascii_case("Ecchi") || g.eq_ignore_ascii_case("Hentai"));

    let english = a.title.english.filter(|s| !s.trim().is_empty());
    let romaji = a.title.romaji.filter(|s| !s.trim().is_empty());
    let native = a.title.native.filter(|s| !s.trim().is_empty());
    let name = english.clone().or_else(|| romaji.clone()).or_else(|| native.clone()).unwrap_or_default();

    let mapped_season = mapped.and_then(|m| m.season).and_then(|s| s.tmdb.or(s.tvdb));
    let season_num = mapped_season
        .or_else(|| parse_season_number(english.as_deref()))
        .or_else(|| parse_season_number(romaji.as_deref()));
    // On seasonal/schedule shelves, carry season_hint so clicking opens directly to that airing season.
    let season_hint = if seasonal && !is_movie { season_num.or(Some(1)) } else { None };
    let season_label =
        if seasonal && !is_movie { season_num.filter(|&n| n > 1).map(|n| format!("Season {n}")) } else { None };

    let airing =
        a.next_airing_episode.map(|n| AnimeAiring { airing_at: n.airing_at, label: None, episode: Some(n.episode) });

    let description = a.description.map(|s| strip_html(&s)).filter(|s| !s.is_empty());

    AnimeItem {
        id: ids.id,
        ty,
        name,
        titles: AnimeTitle { english, romaji, native },
        poster,
        poster_fallback,
        background,
        logo,
        logos,
        description,
        year,
        score,
        genres: a.genres,
        format: a.format,
        status: a.status,
        episodes: a.episodes,
        duration: a.duration,
        certification: None,
        season_hint,
        season_label,
        airing,
        mal_id: ids.mal,
        anilist_id: Some(a.id),
        kitsu_id: ids.kitsu,
        tmdb_id: ids.tmdb,
        start_date,
        mature,
    }
}

/// Single-pass HTML tag stripper & entity decoder (1 allocation total, no double-unescaping).
fn strip_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let mut in_tag = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_tag {
            if b == b'>' {
                in_tag = false;
            }
            i += 1;
            continue;
        }
        if b == b'<' {
            in_tag = true;
            i += 1;
            continue;
        }
        if b == b'&' {
            let rest = &raw[i..];
            if let Some((ch, len)) = decode_entity(rest) {
                out.push(ch);
                i += len;
                continue;
            }
        }
        // Copy a full UTF-8 character (or ASCII byte fast path).
        if b < 0x80 {
            out.push(b as char);
            i += 1;
        } else {
            let ch = raw[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    let trimmed = out.trim();
    if trimmed.len() == out.len() {
        out
    } else {
        let start = trimmed.as_ptr() as usize - out.as_ptr() as usize;
        let len = trimmed.len();
        out.drain(start + len..);
        out.drain(..start);
        out
    }
}

#[inline]
fn decode_entity(s: &str) -> Option<(char, usize)> {
    if s.starts_with("&quot;") {
        Some(('"', 6))
    } else if s.starts_with("&amp;") {
        Some(('&', 5))
    } else if s.starts_with("&lt;") {
        Some(('<', 4))
    } else if s.starts_with("&gt;") {
        Some(('>', 4))
    } else if s.starts_with("&#039;") || s.starts_with("&apos;") {
        Some(('\'', 6))
    } else {
        None
    }
}

/// Howard Hinnant's civil-from-days algorithm (UTC) returning `(year, month 1..=12, day 1..=31)`.
fn utc_ymd(unix_secs: u64) -> (i32, u32, u32) {
    let z = (unix_secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + i64::from(m <= 2)) as i32;
    (year, m as u32, d as u32)
}

pub fn current_anime_season(unix_secs: u64) -> (&'static str, i32) {
    let (year, month, _) = utc_ymd(unix_secs);
    let season = match month {
        1..=3 => "WINTER",
        4..=6 => "SPRING",
        7..=9 => "SUMMER",
        _ => "FALL",
    };
    (season, year)
}

pub fn next_anime_season(season: &str, year: i32) -> (&'static str, i32) {
    match season {
        "WINTER" => ("SPRING", year),
        "SPRING" => ("SUMMER", year),
        "SUMMER" => ("FALL", year),
        _ => ("WINTER", year + 1),
    }
}

/// Returns `[start_utc, end_utc)` for the current or upcoming occurrence of `target_wd` (`0 = Sun .. 6 = Sat`).
fn weekday_utc_window(now_utc: u64, target_wd: u32) -> (u64, u64) {
    const DAY: u64 = 86_400;
    let today_days = now_utc / DAY;
    // 1970-01-01 was Thursday (4 where 0=Sun..6=Sat).
    let cur_wd = ((today_days + 4) % 7) as u32;
    let delta = u64::from((target_wd + 7 - cur_wd) % 7);
    let start = (today_days + delta) * DAY;
    (start, start + DAY)
}

fn parse_weekday(day: &str) -> Option<u32> {
    let s = day.trim();
    let s = s.strip_suffix('s').or_else(|| s.strip_suffix('S')).unwrap_or(s);
    if s.eq_ignore_ascii_case("sunday") || s.eq_ignore_ascii_case("sun") {
        Some(0)
    } else if s.eq_ignore_ascii_case("monday") || s.eq_ignore_ascii_case("mon") {
        Some(1)
    } else if s.eq_ignore_ascii_case("tuesday") || s.eq_ignore_ascii_case("tue") {
        Some(2)
    } else if s.eq_ignore_ascii_case("wednesday") || s.eq_ignore_ascii_case("wed") {
        Some(3)
    } else if s.eq_ignore_ascii_case("thursday") || s.eq_ignore_ascii_case("thu") {
        Some(4)
    } else if s.eq_ignore_ascii_case("friday") || s.eq_ignore_ascii_case("fri") {
        Some(5)
    } else if s.eq_ignore_ascii_case("saturday") || s.eq_ignore_ascii_case("sat") {
        Some(6)
    } else {
        None
    }
}

/// Zero-allocation extraction of an explicit season number from a title like `"Re:Zero Season 4"` or `"Black Clover 2nd Season"`.
pub fn parse_season_number(title: Option<&str>) -> Option<u32> {
    let t = title?;
    let mut prev: Option<&str> = None;
    for tok in t.split(|c: char| !c.is_ascii_alphanumeric()).filter(|s| !s.is_empty()) {
        if let Some(p) = prev {
            if p.eq_ignore_ascii_case("season") {
                if let Ok(n) = tok.parse::<u32>() {
                    if (1..=30).contains(&n) {
                        return Some(n);
                    }
                }
            }
            if tok.eq_ignore_ascii_case("season") {
                let num = strip_ordinal_suffix(p);
                if let Ok(n) = num.parse::<u32>() {
                    if (1..=30).contains(&n) {
                        return Some(n);
                    }
                }
            }
        }
        prev = Some(tok);
    }
    None
}

#[inline]
fn strip_ordinal_suffix(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() >= 2 {
        let suf = &b[b.len() - 2..];
        if suf.eq_ignore_ascii_case(b"st")
            || suf.eq_ignore_ascii_case(b"nd")
            || suf.eq_ignore_ascii_case(b"rd")
            || suf.eq_ignore_ascii_case(b"th")
        {
            return &s[..b.len() - 2];
        }
    }
    s
}

fn anilist_season(s: &str) -> Option<&'static str> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("WINTER") {
        Some("WINTER")
    } else if s.eq_ignore_ascii_case("SPRING") {
        Some("SPRING")
    } else if s.eq_ignore_ascii_case("SUMMER") {
        Some("SUMMER")
    } else if s.eq_ignore_ascii_case("FALL") || s.eq_ignore_ascii_case("AUTUMN") {
        Some("FALL")
    } else {
        None
    }
}

fn anilist_format(fmt: &str) -> Option<&'static str> {
    let fmt = fmt.trim();
    if fmt.eq_ignore_ascii_case("TV") {
        Some("TV")
    } else if fmt.eq_ignore_ascii_case("TV_SHORT") {
        Some("TV_SHORT")
    } else if fmt.eq_ignore_ascii_case("MOVIE") {
        Some("MOVIE")
    } else if fmt.eq_ignore_ascii_case("ONA") {
        Some("ONA")
    } else if fmt.eq_ignore_ascii_case("OVA") {
        Some("OVA")
    } else if fmt.eq_ignore_ascii_case("SPECIAL") {
        Some("SPECIAL")
    } else {
        None
    }
}

fn anilist_status(st: &str) -> Option<&'static str> {
    let st = st.trim();
    if st.eq_ignore_ascii_case("RELEASING") {
        Some("RELEASING")
    } else if st.eq_ignore_ascii_case("FINISHED") {
        Some("FINISHED")
    } else if st.eq_ignore_ascii_case("NOT_YET_RELEASED") {
        Some("NOT_YET_RELEASED")
    } else if st.eq_ignore_ascii_case("HIATUS") {
        Some("HIATUS")
    } else if st.eq_ignore_ascii_case("CANCELLED") {
        Some("CANCELLED")
    } else {
        None
    }
}

fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[inline]
fn fnv1a_feed(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x100000001b3);
    }
}

#[inline]
fn fnv1a_field(h: &mut u64, s: &str) {
    fnv1a_feed(h, s.as_bytes());
    fnv1a_feed(h, &[0xff]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn season_calendar_math() {
        // 2026-11-25 12:00:00 UTC -> Fall 2026, next Winter 2027.
        assert_eq!(current_anime_season(1_795_608_000), ("FALL", 2026));
        assert_eq!(next_anime_season("FALL", 2026), ("WINTER", 2027));
        assert_eq!(next_anime_season("WINTER", 2027), ("SPRING", 2027));
    }

    #[test]
    fn parses_seasons_and_strips_html() {
        assert_eq!(parse_season_number(Some("Re:Zero Season 4")), Some(4));
        assert_eq!(parse_season_number(Some("Black Clover 2nd Season")), Some(2));
        assert_eq!(parse_season_number(Some("Sousou no Frieren")), None);
        assert_eq!(strip_html("<i>Hello</i> &amp; <b>world</b><br>"), "Hello & world");
        assert_eq!(strip_html("  &amp;lt;tag&amp;gt; &quot;ok&quot; &#039;x&#039; "), "&lt;tag&gt; \"ok\" 'x'");
    }

    #[test]
    fn extracts_raw_json_field_without_dom() {
        let payload = br#"{"errors":null,"data":{"Media":{"id":42,"title":"a \"b\" } c"}}}"#;
        let data = extract_json_field(payload, "data").unwrap();
        assert_eq!(data, br#"{"Media":{"id":42,"title":"a \"b\" } c"}}"#);
        assert_eq!(extract_json_field(br#"{"data":null}"#, "data"), Some(&b"null"[..]));
    }

    #[tokio::test]
    async fn home_batch_dedupes_by_canonical_id_and_caches_on_disk() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let body = r#"{
            "data": {
                "season": {
                    "media": [
                        {
                            "id": 20623,
                            "idMal": 28171,
                            "title": { "english": "Food Wars!", "romaji": "Shokugeki no Souma", "native": "食戟のソーマ" },
                            "format": "TV",
                            "status": "RELEASING",
                            "episodes": 24,
                            "duration": 24,
                            "seasonYear": 2015,
                            "averageScore": 82,
                            "genres": ["Action"],
                            "isAdult": false,
                            "coverImage": { "extraLarge": "https://img.example.com/s1.jpg" },
                            "nextAiringEpisode": { "airingAt": 1795650000, "episode": 4 }
                        },
                        {
                            "id": 21087,
                            "idMal": 31240,
                            "title": { "english": "Food Wars! Season 2", "romaji": "Shokugeki no Souma: Ni no Sara" },
                            "format": "TV",
                            "status": "RELEASING",
                            "episodes": 13,
                            "duration": 24,
                            "seasonYear": 2016,
                            "averageScore": 83,
                            "genres": ["Action"],
                            "isAdult": false,
                            "coverImage": { "extraLarge": "https://img.example.com/s2.jpg" }
                        }
                    ]
                },
                "upcoming": { "media": [] },
                "trending": { "media": [] },
                "top": { "media": [] },
                "popular": { "media": [] },
                "movies": { "media": [] }
            }
        }"#;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                counter.fetch_add(1, Ordering::SeqCst);
                let mut buf = vec![0; 4096];
                let _ = sock.read(&mut buf).await;
                let res = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(res.as_bytes()).await;
            }
        });

        let dir = std::env::temp_dir().join(format!("polar-anime-catalog-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Seed local Fribb file so the test never hits the network and verifies show-level deduplication.
        std::fs::write(
            dir.join("anime-list-mini.json"),
            r#"[
                {"type":"TV","anilist_id":20623,"mal_id":28171,"imdb_id":["tt0000109"],"themoviedb_id":{"tv":65844},"season":{"tmdb":1}},
                {"type":"TV","anilist_id":21087,"mal_id":31240,"imdb_id":["tt0000109"],"themoviedb_id":{"tv":65844},"season":{"tmdb":2}},
                {"type":"TV","anilist_id":99999,"mal_id":55555,"kitsu_id":7777,"season":{"tmdb":3}}
            ]"#,
        )
        .unwrap();
        let http = reqwest::Client::new();
        let lists = AnimeLists::with_client(dir.clone(), http.clone());
        let catalog = AnimeCatalog::with_endpoint(dir.clone(), http.clone(), &endpoint, Duration::ZERO);

        let home1 = catalog.home(&lists, true).await.unwrap();
        // Both AniList entries share tt0000109, so they collapse into a single show-grouped card!
        assert_eq!(home1.season.len(), 1);
        assert_eq!(home1.season[0].id, "tt0000109");
        assert_eq!(home1.season[0].tmdb_id, Some(65844));
        assert_eq!(home1.season[0].season_hint, Some(1));
        assert_eq!(home1.season[0].score, Some(8.2));
        assert_eq!(home1.season[0].poster.as_deref(), Some("https://images.metahub.space/poster/medium/tt0000109/img"));
        assert_eq!(home1.season[0].poster_fallback.as_deref(), Some("https://img.example.com/s1.jpg"));
        assert_eq!(home1.season[0].logo.as_deref(), Some("https://images.metahub.space/logo/medium/tt0000109/img"));
        assert!(home1.season[0].background.as_deref().unwrap().contains("tt0000109"));
        assert_eq!(home1.season[0].airing.as_ref().and_then(|a| a.episode), Some(4));
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Wait for async background disk write before opening a fresh instance on the same directory.
        catalog.flush_writes().await;

        // Fresh instance hits disk cache without calling upstream again.
        let catalog2 = AnimeCatalog::with_endpoint(dir.clone(), http, &endpoint, Duration::ZERO);
        let home2 = catalog2.home(&lists, true).await.unwrap();
        assert_eq!(home2.season.len(), 1);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(catalog2.size().await > 0);
        catalog2.clear().await;
        assert_eq!(catalog2.size().await, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn singleflight_coalesces_errors_and_bounds_memory_cache() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                counter.fetch_add(1, Ordering::SeqCst);
                let mut buf = vec![0; 4096];
                let _ = sock.read(&mut buf).await;
                tokio::time::sleep(Duration::from_millis(60)).await;
                let body = r#"{"errors":[{"message":"bad query"}]}"#;
                let res = format!(
                    "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(res.as_bytes()).await;
            }
        });

        let dir = std::env::temp_dir().join(format!("polar-anime-catalog-err-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let catalog = Arc::new(AnimeCatalog::with_endpoint(dir.clone(), reqwest::Client::new(), &endpoint, Duration::ZERO));

        // 4 concurrent callers on a failing key must share ONE upstream request (no 4x amplification).
        let (r1, r2, r3, r4) = tokio::join!(
            catalog.details(Some(12345), None),
            catalog.details(Some(12345), None),
            catalog.details(Some(12345), None),
            catalog.details(Some(12345), None),
        );
        assert!(r1.is_err() && r2.is_err() && r3.is_err() && r4.is_err());
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Verify bounded in-memory LRU cache stays <= MAX_MEM_ENTRIES.
        {
            let mut mem = catalog.mem.lock().unwrap();
            for i in 0..(MAX_MEM_ENTRIES + 20) {
                mem.insert(format!("k{i}"), 1000, Arc::new(b"{}".to_vec()));
            }
            assert_eq!(mem.entries.len(), MAX_MEM_ENTRIES);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
