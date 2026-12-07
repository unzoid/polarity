//! Show-first anime catalog, seasonal feeds, schedules, browse/search and lazy character details.
//!
//! Powered by batched AniList GraphQL queries in Rust with polite rate pacing, singleflight
//! coalescing, per-key atomic disk caching in the app cache folder, and stale-while-error fallback.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::{Notify, OnceCell};

use crate::anime_lists::{AnimeIndexRef, AnimeLists, CardMapping};
use crate::now_unix;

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
const MAX_ANILIST_BODY_BYTES: usize = 8 << 20;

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
  id idMal title { english romaji native } format status episodes duration seasonYear averageScore
  description(asHtml: false) genres isAdult startDate { year month day }
  coverImage { extraLarge large } bannerImage nextAiringEpisode { airingAt episode }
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

const MAX_SCHEDULE_PAGES: u32 = 5;

const QUERY_SCHEDULE: &str = card_query!(
    r#"
query ($page: Int, $from: Int, $to: Int) {
  Page(page: $page, perPage: 50) {
    pageInfo { hasNextPage }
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

fn de_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn de_null_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    let opt = Option::<Vec<Option<T>>>::deserialize(deserializer)?;
    Ok(opt.map(|v| v.into_iter().flatten().collect()).unwrap_or_default())
}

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
    #[serde(default, deserialize_with = "de_null_default")]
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
#[serde(rename_all = "camelCase", default)]
pub struct AnimeBrowseQuery {
    pub search: String,
    pub genre: String,
    pub tag: String,
    pub season: String,
    pub year: u16,
    pub format: String,
    pub status: String,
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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AnimeRanking {
    #[serde(default, deserialize_with = "de_null_default")]
    pub rank: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub context: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub all_time: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeExternalLink {
    #[serde(default, deserialize_with = "de_null_default")]
    pub site: String,
    #[serde(default, deserialize_with = "de_null_default")]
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
            if let Some(evict_key) = self.entries.iter().min_by_key(|(_, e)| e.last_used).map(|(k, _)| k.clone()) {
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
            if let Some(meta) = entry.metadata().await.ok().filter(|m| m.is_file()) {
                total += meta.len();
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
    pub async fn home(&self, lists: &AnimeLists, include_evergreen: bool) -> Result<AnimeHome, String> {
        let (season, season_year) = current_anime_season(now_unix());
        let (next_season, next_year) = next_anime_season(season, season_year);
        let key = format!("home_{}_{season}_{season_year}", if include_evergreen { "full" } else { "seasonal" });
        let query = if include_evergreen { QUERY_HOME_FULL } else { QUERY_HOME_SEASONAL };

        let data: RawHomeData = self
            .query_decoded(&key, query, TTL_SEASONAL, "anime home", move || {
                json!({
                    "season": season,
                    "seasonYear": season_year,
                    "nextSeason": next_season,
                    "nextYear": next_year,
                })
            })
            .await?;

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
            "season" | "upcoming" => {
                let (s, y) = if shelf == "season" { (season, season_year) } else { (next_season, next_year) };
                self.page_query(
                    &format!("{shelf}_{s}_{y}_p{p}"),
                    QUERY_SEASON_PAGE,
                    TTL_SEASONAL,
                    lists,
                    true,
                    || json!({ "page": p, "season": s, "year": y }),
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
        let (base_key, from, to, max_pages) = match day.and_then(parse_weekday) {
            Some(wd) => {
                let (start, end) = weekday_utc_window(now, wd);
                (format!("schedule_{wd}_{}", start / 86_400), start, end, 2u32)
            }
            None => (
                format!("schedule_week_{}", now / 3600),
                now.saturating_sub(1800),
                now + 7 * 86_400,
                MAX_SCHEDULE_PAGES,
            ),
        };

        let mut all_slots = Vec::new();
        for page in 1..=max_pages {
            let key = if page == 1 { base_key.clone() } else { format!("{base_key}_p{page}") };
            let resp: RawPageWrap<RawSchedulePage> = match self
                .query_decoded(
                    &key,
                    QUERY_SCHEDULE,
                    TTL_SCHEDULE,
                    "schedule",
                    || json!({ "page": page, "from": from, "to": to }),
                )
                .await
            {
                Ok(r) => r,
                Err(_) if page > 1 => break,
                Err(e) => return Err(e),
            };
            let has_next = resp.page.page_info.has_next_page && !resp.page.airing_schedules.is_empty();
            all_slots.extend(resp.page.airing_schedules);
            if !has_next {
                break;
            }
        }

        let mut items = lists
            .with_lookup(|idx| {
                let mut out = Vec::with_capacity(all_slots.len());
                let mut seen = HashSet::with_capacity(all_slots.len());
                for slot in all_slots {
                    let Some(media) = slot.media.filter(|m| !m.is_adult) else { continue };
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

        items.sort_by_key(|a| a.airing.as_ref().map_or(u64::MAX, |x| x.airing_at));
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
            let mut vars = serde_json::Map::from_iter([("page".into(), json!(page)), ("sort".into(), json!(sort))]);
            for (k, v) in [
                ("search", (!search.is_empty()).then_some(search)),
                ("genre", (!genre.is_empty()).then_some(genre)),
                ("tag", (!tag.is_empty()).then_some(tag)),
                ("season", season),
                ("format", format),
                ("status", status),
            ] {
                if let Some(val) = v {
                    vars.insert(k.into(), json!(val));
                }
            }
            if q.year > 0 {
                vars.insert("seasonYear".into(), json!(q.year));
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
        let resp: RawMediaResp<RawRichDetailsMedia> =
            self.query_decoded(&key, query, TTL_CHARACTERS, "anime details", || json!({ "id": id })).await?;
        let Some(m) = resp.media else { return Ok(AnimeRichDetails::default()) };

        let (mut studios, mut producers, mut synonyms) = (Vec::new(), Vec::new(), Vec::new());
        for edge in m.studios.edges {
            push_unique_ci(if edge.node.is_animation_studio { &mut studios } else { &mut producers }, &edge.node.name);
        }
        producers.truncate(5);
        for cand in
            [m.media.title.romaji, m.media.title.english, m.media.title.native].into_iter().flatten().chain(m.synonyms)
        {
            push_unique_ci(&mut synonyms, &cand);
        }
        synonyms.truncate(5);

        let rankings = m.rankings.into_iter().filter(|r| r.rank > 0 && r.rank <= 100).take(4).collect();
        let tags = m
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
        let streaming_links = m
            .external_links
            .into_iter()
            .filter(|l| l.ty.as_deref() == Some("STREAMING") && l.link.url.starts_with("https://"))
            .filter(|l| seen_sites.insert((l.link.site.clone(), l.link.language.clone())))
            .map(|mut l| {
                l.link.icon = l.link.icon.filter(|u| u.starts_with("https://"));
                l.link.language = l.link.language.filter(|s| !s.trim().is_empty());
                l.link
            })
            .collect();

        Ok(AnimeRichDetails {
            anilist_id: m.media.id,
            mal_id: m.media.id_mal,
            format: m.media.format,
            episodes: m.media.episodes,
            duration: m.media.duration,
            status: m.media.status,
            season: m.season,
            season_year: m.media.season_year,
            start_date: format_fuzzy_date(m.media.start_date.as_ref(), false),
            end_date: format_fuzzy_date(m.end_date.as_ref(), false),
            source: m.source,
            average_score: m.media.average_score,
            favourites: m.favourites,
            studios,
            producers,
            synonyms,
            rankings,
            tags,
            streaming_links,
            characters: map_characters(m.characters.edges),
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
        self.single_entry(&format!("mal_detail_{mal_id}"), QUERY_SINGLE_MAL, mal_id, Some(mal_id), lists).await
    }

    /// Fallback details + episode list by AniList id for brand-new entries without an IMDb/MAL id yet.
    pub async fn anilist_entry(
        &self,
        anilist_id: u32,
        lists: &AnimeLists,
    ) -> Result<(AnimeItem, Vec<JikanEpisode>), String> {
        self.single_entry(&format!("al_detail_{anilist_id}"), QUERY_SINGLE_AL, anilist_id, None, lists).await
    }

    async fn single_entry(
        &self,
        key: &str,
        query: &str,
        id: u32,
        fallback_mal: Option<u32>,
        lists: &AnimeLists,
    ) -> Result<(AnimeItem, Vec<JikanEpisode>), String> {
        let resp: RawMediaResp<RawSingleMedia> =
            self.query_decoded(key, query, TTL_META, "anime", || json!({ "id": id })).await?;
        let RawSingleMedia { card, streaming_episodes } = resp.media.ok_or_else(|| format!("anime {key} not found"))?;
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
                let number = (idx + 1) as u32;
                let title = e.title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| format!("Episode {number}"));
                JikanEpisode { number, title, aired: None, filler: false, recap: false }
            })
            .collect();
        Ok((item, episodes))
    }

    async fn query_decoded<T: serde::de::DeserializeOwned>(
        &self,
        key: &str,
        query: &str,
        ttl: Duration,
        label: &str,
        build_vars: impl FnOnce() -> serde_json::Value,
    ) -> Result<T, String> {
        fn validate_json<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<(), String> {
            serde_json::from_slice::<T>(bytes).map(|_| ()).map_err(|e| e.to_string())
        }
        let raw = self.cached_query(key, query, ttl, label, build_vars, validate_json::<T>).await?;
        serde_json::from_slice(&raw).map_err(|e| format!("decode {label}: {e}"))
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
        let resp: RawPageWrap<RawMediaPage> =
            self.query_decoded(cache_key, query, ttl, "anime page", build_vars).await?;
        let has_next_page = resp.page.page_info.has_next_page;
        let items = lists.with_lookup(|idx| map_media_list(resp.page.media, idx, seasonal)).await;
        Ok(AnimeBrowsePage { items, has_next_page })
    }

    async fn cached_query(
        &self,
        key: &str,
        query: &str,
        ttl: Duration,
        label: &str,
        build_vars: impl FnOnce() -> serde_json::Value,
        validate: fn(&[u8]) -> Result<(), String>,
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

        cell.get_or_init(|| async {
            // Re-check hot mem inside the flight in case an earlier flight just finished.
            let now_inner = now_unix();
            if let Some(val) =
                self.mem.lock().unwrap_or_else(|e| e.into_inner()).get_fresh(key, now_inner, ttl.as_secs())
            {
                return Ok(val);
            }

            // Cold disk read inside singleflight so N concurrent callers only read the file once.
            // Ignore any previously persisted un-decodable payload so corrupted disk entries recover.
            let disk = self.read_disk(key).await.filter(|(_, data)| validate(data).is_ok());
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
            let fetched = match self.post_anilist(query, &variables).await {
                Ok(val) => match validate(&val) {
                    Ok(()) => Ok(val),
                    Err(e) => Err(format!("decode {label}: {e}")),
                },
                Err(e) => Err(e),
            };
            match fetched {
                Ok(val) => {
                    let ts = now_unix();
                    self.mem.lock().unwrap_or_else(|e| e.into_inner()).insert(key.to_owned(), ts, Arc::clone(&val));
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
        .clone()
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
            let bytes = crate::read_response_capped(res, MAX_ANILIST_BODY_BYTES)
                .await
                .map_err(|e| format!("anilist body failed: {e}"))?;
            if let Some(data_slice) = extract_json_field(&bytes, "data") {
                if data_slice != b"null" {
                    return Ok(Arc::new(data_slice.to_vec()));
                }
            }
            let err_env: GraphQlErrorEnvelope = serde_json::from_slice(&bytes).unwrap_or_default();
            let msg = err_env.errors.first().and_then(|e| e.message.as_deref()).unwrap_or("empty response");
            return Err(format!("anilist error: {msg}"));
        }
    }

    fn cache_path(&self, key: &str) -> PathBuf {
        cache_path_in(&self.cache_dir, key)
    }

    async fn read_disk(&self, key: &str) -> Option<(u64, RawJson)> {
        let bytes = crate::read_file_capped_async(&self.cache_path(key), MAX_ANILIST_BODY_BYTES).await?;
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
    #[serde(default, deserialize_with = "de_null_vec")]
    errors: Vec<GraphQlErrorItem>,
}

#[derive(Deserialize)]
struct GraphQlErrorItem {
    #[serde(default)]
    message: Option<String>,
}

fn push_unique_ci(target: &mut Vec<String>, raw: &str) {
    let t = raw.trim();
    if !t.is_empty() && !target.iter().any(|s| s.eq_ignore_ascii_case(t)) {
        target.push(t.to_owned());
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawHomeData {
    season: Option<RawMediaPage>,
    upcoming: Option<RawMediaPage>,
    trending: Option<RawMediaPage>,
    top: Option<RawMediaPage>,
    popular: Option<RawMediaPage>,
    movies: Option<RawMediaPage>,
}

#[derive(Deserialize)]
#[serde(bound(deserialize = "T: Default + Deserialize<'de>"))]
struct RawPageWrap<T> {
    #[serde(rename = "Page", default, deserialize_with = "de_null_default")]
    page: T,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawMediaPage {
    #[serde(default, deserialize_with = "de_null_default")]
    page_info: RawPageInfo,
    #[serde(default, deserialize_with = "de_null_vec")]
    media: Vec<RawMedia>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawPageInfo {
    #[serde(default, deserialize_with = "de_null_default")]
    has_next_page: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawSchedulePage {
    #[serde(default, deserialize_with = "de_null_default")]
    page_info: RawPageInfo,
    #[serde(default, deserialize_with = "de_null_vec")]
    airing_schedules: Vec<RawAiringSlot>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawAiringSlot {
    #[serde(default, deserialize_with = "de_null_default")]
    airing_at: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    episode: u32,
    #[serde(default)]
    media: Option<RawMedia>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawMedia {
    #[serde(default, deserialize_with = "de_null_default")]
    id: u32,
    id_mal: Option<u32>,
    #[serde(default, deserialize_with = "de_null_default")]
    title: AnimeTitle,
    format: Option<String>,
    status: Option<String>,
    episodes: Option<u32>,
    duration: Option<u32>,
    season_year: Option<u16>,
    average_score: Option<u32>,
    description: Option<String>,
    #[serde(default, deserialize_with = "de_null_vec")]
    genres: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    is_adult: bool,
    start_date: Option<RawFuzzyDate>,
    #[serde(default, deserialize_with = "de_null_default")]
    cover_image: RawCoverImage,
    banner_image: Option<String>,
    next_airing_episode: Option<AnimeAiring>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawFuzzyDate {
    year: Option<u16>,
    month: Option<u8>,
    day: Option<u8>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawCoverImage {
    extra_large: Option<String>,
    large: Option<String>,
}

#[derive(Deserialize)]
struct RawMediaResp<T> {
    #[serde(rename = "Media", default)]
    media: Option<T>,
}

#[derive(Deserialize)]
#[serde(default, bound(deserialize = "T: Deserialize<'de>"))]
struct RawEdges<T> {
    #[serde(default, deserialize_with = "de_null_vec")]
    edges: Vec<T>,
}

impl<T> Default for RawEdges<T> {
    fn default() -> Self {
        Self { edges: Vec::new() }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, bound(deserialize = "T: Default + Deserialize<'de>"))]
struct RawNode<T> {
    #[serde(default, deserialize_with = "de_null_default")]
    node: T,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawRichDetailsMedia {
    #[serde(flatten)]
    media: RawMedia,
    #[serde(default, deserialize_with = "de_null_vec")]
    synonyms: Vec<String>,
    season: Option<String>,
    end_date: Option<RawFuzzyDate>,
    source: Option<String>,
    favourites: Option<u32>,
    #[serde(default, deserialize_with = "de_null_default")]
    studios: RawEdges<RawNode<RawStudioNode>>,
    #[serde(default, deserialize_with = "de_null_vec")]
    rankings: Vec<AnimeRanking>,
    #[serde(default, deserialize_with = "de_null_vec")]
    tags: Vec<RawTag>,
    #[serde(default, deserialize_with = "de_null_vec")]
    external_links: Vec<RawExternalLink>,
    #[serde(default, deserialize_with = "de_null_default")]
    characters: RawEdges<RawCharacterEdge>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawStudioNode {
    #[serde(default, deserialize_with = "de_null_default")]
    name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    is_animation_studio: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawTag {
    #[serde(default, deserialize_with = "de_null_default")]
    name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    rank: u32,
    description: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    is_media_spoiler: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    is_general_spoiler: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawExternalLink {
    #[serde(flatten)]
    link: AnimeExternalLink,
    #[serde(rename = "type", default)]
    ty: Option<String>,
}

fn format_fuzzy_date(d: Option<&RawFuzzyDate>, pad: bool) -> Option<String> {
    let d = d?;
    let y = d.year?;
    Some(match (d.month, d.day, pad) {
        (Some(m), Some(day), _) => format!("{y:04}-{m:02}-{day:02}"),
        (Some(m), None, true) => format!("{y:04}-{m:02}-01"),
        (Some(m), None, false) => format!("{y:04}-{m:02}"),
        (None, _, true) => format!("{y:04}-01-01"),
        (None, _, false) => format!("{y:04}"),
    })
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawCharacterEdge {
    role: Option<String>,
    node: Option<RawPersonEntity>,
    #[serde(default, deserialize_with = "de_null_vec")]
    voice_actors: Vec<RawPersonEntity>,
    #[serde(default, deserialize_with = "de_null_vec")]
    voice_actors_en: Vec<RawPersonEntity>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawPersonEntity {
    #[serde(default, deserialize_with = "de_null_default")]
    id: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    name: RawPersonName,
    #[serde(default, deserialize_with = "de_null_default")]
    image: RawPersonImage,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawPersonName {
    full: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawPersonImage {
    large: Option<String>,
    medium: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawSingleMedia {
    #[serde(flatten)]
    card: RawMedia,
    #[serde(default, deserialize_with = "de_null_vec")]
    streaming_episodes: Vec<RawStreamingEpisode>,
}

#[derive(Deserialize)]
struct RawStreamingEpisode {
    #[serde(default)]
    title: Option<String>,
}

fn map_characters(edges: Vec<RawCharacterEdge>) -> Vec<AnimeCharacter> {
    let to_va = |v: RawPersonEntity| AnimeVoiceActor {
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
                Some("SUPPORTING") | None => "Supporting".to_owned(),
                Some("BACKGROUND") => "Background".to_owned(),
                Some(_) => edge.role.unwrap_or_default(),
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
    out.sort_by_key(|c| u8::from(!c.role.eq_ignore_ascii_case("main")));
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
    let metahub = |kind| ids.imdb.map(|tt| format!("https://images.metahub.space/{kind}/{tt}/img"));
    let anilist_cover = a.cover_image.extra_large.or(a.cover_image.large);
    // Deterministic metahub poster (carrying the official title logo), fanart & logo when an IMDb
    // id is known; preserve AniList's textless cover art in `poster_fallback` for 404 fallback and
    // hero slots. TMDB hydration overrides poster/background/logo when a TMDB key is configured.
    let poster = metahub("poster/medium").or_else(|| anilist_cover.clone());
    let background = metahub("background/large").or(a.banner_image);
    let logo = metahub("logo/medium");
    let logos = logo.clone().into_iter().collect();

    let non_empty = |opt: Option<String>| opt.filter(|s| !s.trim().is_empty());
    let (english, romaji, native) = (non_empty(a.title.english), non_empty(a.title.romaji), non_empty(a.title.native));
    let name = english.clone().or_else(|| romaji.clone()).or_else(|| native.clone()).unwrap_or_default();

    let season_num = mapped
        .and_then(|m| m.season)
        .and_then(|s| s.tvdb.or(s.tmdb))
        .or_else(|| parse_season_number(english.as_deref()))
        .or_else(|| parse_season_number(romaji.as_deref()));

    AnimeItem {
        id: ids.id,
        ty: if is_movie { "movie" } else { "series" }.to_owned(),
        name,
        titles: AnimeTitle { english, romaji, native },
        poster,
        poster_fallback: anilist_cover,
        background,
        logo,
        logos,
        description: a.description.map(|s| strip_html(&s)).filter(|s| !s.is_empty()),
        year: a.season_year.or_else(|| a.start_date.as_ref().and_then(|d| d.year)),
        score: a.average_score.filter(|&s| s > 0).map(|s| (s as f32) / 10.0),
        mature: a.is_adult
            || a.genres.iter().any(|g| g.eq_ignore_ascii_case("Ecchi") || g.eq_ignore_ascii_case("Hentai")),
        genres: a.genres,
        format: a.format,
        status: a.status,
        episodes: a.episodes,
        duration: a.duration,
        certification: None,
        season_hint: (seasonal && !is_movie).then(|| season_num.unwrap_or(1)),
        season_label: (seasonal && !is_movie)
            .then(|| season_num.filter(|&n| n > 1).map(|n| format!("Season {n}")))
            .flatten(),
        airing: a.next_airing_episode,
        mal_id: ids.mal,
        anilist_id: Some(a.id),
        kitsu_id: ids.kitsu,
        tmdb_id: ids.tmdb,
        start_date: format_fuzzy_date(a.start_date.as_ref(), true),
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
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((yoe as i64 + era * 400 + i64::from(m <= 2)) as i32, m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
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
///
/// During UTC morning (`00:00..12:00 UTC`), west-of-UTC users are still in the previous UTC weekday,
/// so requesting `cur_wd - 1` resolves to yesterday's UTC day instead of jumping 6 days ahead.
fn weekday_utc_window(now_utc: u64, target_wd: u32) -> (u64, u64) {
    const DAY: u64 = 86_400;
    let today_days = now_utc / DAY;
    let cur_wd = ((today_days + 4) % 7) as u32;
    let delta = (target_wd + 7 - cur_wd) % 7;
    let start_day = if delta == 6 && (now_utc % DAY) < 12 * 3600 {
        today_days.saturating_sub(1)
    } else {
        today_days + u64::from(delta)
    };
    let start = start_day * DAY;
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
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::test_support::{serve, temp_dir};

    #[test]
    fn season_calendar_math() {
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
        const BODY: &str = r#"{"data":{"season":{"media":[
            {"id":20623,"idMal":28171,"title":{"english":"Food Wars!","romaji":"Shokugeki no Souma","native":"食戟のソーマ"},"format":"TV","status":"RELEASING","episodes":24,"duration":24,"seasonYear":2015,"averageScore":82,"genres":["Action"],"isAdult":false,"coverImage":{"extraLarge":"https://img.example.com/s1.jpg"},"nextAiringEpisode":{"airingAt":1795650000,"episode":4}},
            {"id":21087,"idMal":31240,"title":{"english":"Food Wars! Season 2","romaji":"Shokugeki no Souma: Ni no Sara"},"format":"TV","status":"RELEASING","episodes":13,"duration":24,"seasonYear":2016,"averageScore":83,"genres":["Action"],"isAdult":false,"coverImage":{"extraLarge":"https://img.example.com/s2.jpg"}}
        ]},"upcoming":{"media":[]},"trending":{"media":[]},"top":{"media":[]},"popular":{"media":[]},"movies":{"media":[]}}}"#;

        let (endpoint, hits) = serve(|_| (200, BODY.to_owned())).await;
        let dir = temp_dir("catalog-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("anime-list-mini.json"),
            r#"[{"type":"TV","anilist_id":20623,"mal_id":28171,"imdb_id":["tt0000109"],"themoviedb_id":{"tv":65844},"season":{"tmdb":1}},
                {"type":"TV","anilist_id":21087,"mal_id":31240,"imdb_id":["tt0000109"],"themoviedb_id":{"tv":65844},"season":{"tmdb":2}},
                {"type":"TV","anilist_id":99999,"mal_id":55555,"kitsu_id":7777,"season":{"tmdb":3}}]"#,
        )
        .unwrap();
        let http = reqwest::Client::new();
        let lists = AnimeLists::with_client(dir.clone(), http.clone());
        let catalog = AnimeCatalog::with_endpoint(dir.clone(), http.clone(), &endpoint, Duration::ZERO);

        let home1 = catalog.home(&lists, true).await.unwrap();
        assert_eq!(home1.season.len(), 1);
        let item = &home1.season[0];
        assert_eq!(
            (item.id.as_str(), item.tmdb_id, item.season_hint, item.score),
            ("tt0000109", Some(65844), Some(1), Some(8.2))
        );
        assert_eq!(item.poster.as_deref(), Some("https://images.metahub.space/poster/medium/tt0000109/img"));
        assert_eq!(item.poster_fallback.as_deref(), Some("https://img.example.com/s1.jpg"));
        assert_eq!(item.logo.as_deref(), Some("https://images.metahub.space/logo/medium/tt0000109/img"));
        assert!(item.background.as_deref().unwrap().contains("tt0000109"));
        assert_eq!(item.airing.as_ref().and_then(|a| a.episode), Some(4));
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Wait for async background disk write before opening a fresh instance on the same directory.
        catalog.flush_writes().await;

        // Fresh instance hits disk cache without calling upstream again.
        let catalog2 = AnimeCatalog::with_endpoint(dir.clone(), http, &endpoint, Duration::ZERO);
        assert_eq!(catalog2.home(&lists, true).await.unwrap().season.len(), 1);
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
        let catalog =
            Arc::new(AnimeCatalog::with_endpoint(dir.clone(), reqwest::Client::new(), &endpoint, Duration::ZERO));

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

    #[test]
    fn weekday_window_handles_west_of_utc_evening_and_null_tolerant_deserialization() {
        // 2026-11-10 is Tuesday (cur_wd = 2). At 03:00 UTC (Monday evening in Americas), requesting Monday (1)
        // must map to Monday 2026-11-09 (yesterday UTC), NOT next Monday (+6 days).
        const DAY: u64 = 86_400;
        let tue_0300 = 20_767 * DAY + 3 * 3600;
        assert_eq!(((tue_0300 / DAY + 4) % 7) as u32, 2);
        assert_eq!(weekday_utc_window(tue_0300, 1), (20_766 * DAY, 20_767 * DAY));
        assert_eq!(weekday_utc_window(tue_0300, 2), (20_767 * DAY, 20_768 * DAY));
        // At 15:00 UTC, Monday is over everywhere, so Monday wraps to next week (+6 days).
        let tue_1500 = 20_767 * DAY + 15 * 3600;
        assert_eq!(weekday_utc_window(tue_1500, 1), (20_773 * DAY, 20_774 * DAY));

        // Explicit nulls across nullable AniList GraphQL fields must deserialize cleanly.
        let details_with_nulls = r#"{
            "Media": {
                "id": 100,
                "idMal": 200,
                "title": null,
                "genres": null,
                "isAdult": null,
                "coverImage": null,
                "synonyms": [null, "Alt"],
                "studios": {"edges": [null, {"node": {"name": null, "isAnimationStudio": null}}]},
                "rankings": [{"rank": null, "context": null, "allTime": null}],
                "tags": [{"name": "Action", "rank": null, "description": null, "isMediaSpoiler": null, "isGeneralSpoiler": null}],
                "externalLinks": [{"site": null, "url": null, "type": "STREAMING"}],
                "characters": {"edges": [{"role": null, "node": {"id": null, "name": null, "image": null}, "voiceActors": null, "voiceActorsEn": [null]}]}
            }
        }"#;
        let parsed: RawMediaResp<RawRichDetailsMedia> = serde_json::from_str(details_with_nulls).unwrap();
        let media = parsed.media.unwrap();
        assert_eq!(media.media.id, 100);
        assert_eq!(media.synonyms, vec!["Alt".to_string()]);
        assert_eq!(media.tags.len(), 1);
        assert_eq!(media.tags[0].rank, 0);

        let null_page: RawPageWrap<RawMediaPage> =
            serde_json::from_str(r#"{"Page":{"pageInfo":{"hasNextPage":null},"media":null}}"#).unwrap();
        assert!(!null_page.page.page_info.has_next_page);
        assert!(null_page.page.media.is_empty());

        // raw_to_item prefers TVDB season over TMDB season.
        let raw_media = RawMedia { id: 100, ..Default::default() };
        let mapped = CardMapping {
            imdb_id: Some("tt0000100"),
            kitsu_id: None,
            mal_id: Some(200),
            themoviedb_id: Some(300),
            season: Some(crate::anime_lists::SeasonNumbers { tvdb: Some(4), tmdb: Some(1) }),
        };
        let ids = resolve_canonical_ids(&raw_media, Some(mapped));
        let item = raw_to_item(raw_media, Some(mapped), ids, true);
        assert_eq!(item.season_hint, Some(4));
        assert_eq!(item.season_label.as_deref(), Some("Season 4"));
    }

    #[tokio::test]
    async fn undecodable_payload_is_not_cached_and_schedule_paginates() {
        let dir = temp_dir("catalog-validate-paginate");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("anime-list-mini.json"), "[]").unwrap();
        let http = reqwest::Client::new();
        let lists = AnimeLists::with_client(dir.clone(), http.clone());

        // 1. Un-decodable HTTP 200 payload (e.g. wrong type for `Media`) must NOT be cached.
        let step1 = Arc::new(AtomicUsize::new(0));
        let step1_srv = Arc::clone(&step1);
        let (bad_then_good_ep, hits) = serve(move |_| {
            if step1_srv.fetch_add(1, Ordering::SeqCst) == 0 {
                (200, r#"{"data":{"Media":"not-an-object"}}"#.to_owned())
            } else {
                (200, r#"{"data":{"Media":{"id":42,"title":{"english":"Recovered"}}}}"#.to_owned())
            }
        })
        .await;
        let catalog = AnimeCatalog::with_endpoint(dir.clone(), http.clone(), &bad_then_good_ep, Duration::ZERO);
        assert!(catalog.details(Some(42), None).await.is_err());
        catalog.flush_writes().await;
        assert!(!catalog.cache_path("details_al_42").exists(), "corrupt payload must not persist to disk");
        let recovered = catalog.details(Some(42), None).await.unwrap();
        assert_eq!(recovered.anilist_id, 42);
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        // 2. 7-day schedule paginates across `pageInfo.hasNextPage`.
        let step2 = Arc::new(AtomicUsize::new(0));
        let step2_srv = Arc::clone(&step2);
        let (sched_ep, sched_hits) = serve(move |_| {
            if step2_srv.fetch_add(1, Ordering::SeqCst) == 0 {
                (
                    200,
                    r#"{"data":{"Page":{"pageInfo":{"hasNextPage":true},"airingSchedules":[{"airingAt":1800000100,"episode":1,"media":{"id":101,"title":{"english":"Show One"}}}]}}}"#
                        .to_owned(),
                )
            } else {
                (
                    200,
                    r#"{"data":{"Page":{"pageInfo":{"hasNextPage":false},"airingSchedules":[{"airingAt":1800000200,"episode":2,"media":{"id":102,"title":{"english":"Show Two"}}}]}}}"#
                        .to_owned(),
                )
            }
        })
        .await;
        let sched_catalog = AnimeCatalog::with_endpoint(dir.clone(), http, &sched_ep, Duration::ZERO);
        let items = sched_catalog.schedule(None, &lists).await.unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(sched_hits.load(Ordering::SeqCst), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
