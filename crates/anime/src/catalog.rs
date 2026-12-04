//! Show-first anime catalog, seasonal feeds, schedules, browse/search and lazy character details.
//!
//! Powered by batched AniList GraphQL queries in Rust with polite rate pacing, singleflight
//! coalescing, per-key atomic disk caching in the app cache folder, and stale-while-error fallback.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::{Mutex, OnceCell};

use crate::anime_lists::{AnimeKey, AnimeLists, AnimeMapping};
use crate::{now_unix, write_atomic};

const ANILIST_ENDPOINT: &str = "https://graphql.anilist.co";
const CACHE_DIR: &str = "anime-catalog";
const CACHE_VERSION: u32 = 3;
/// Minimum spacing between outbound AniList requests (~2.8 req/s, well under the 30/min cap).
const ANILIST_PACE: Duration = Duration::from_millis(350);
const MAX_RETRIES: u32 = 3;

pub const TTL_SEASONAL: Duration = Duration::from_secs(4 * 60 * 60);
pub const TTL_SCHEDULE: Duration = Duration::from_secs(2 * 60 * 60);
pub const TTL_EVERGREEN: Duration = Duration::from_secs(12 * 60 * 60);
pub const TTL_BROWSE: Duration = Duration::from_secs(15 * 60);
pub const TTL_CHARACTERS: Duration = Duration::from_secs(7 * 24 * 60 * 60);
pub const TTL_META: Duration = Duration::from_secs(6 * 60 * 60);

const CARD_FRAGMENT: &str = r#"
fragment Card on Media {
  id idMal title { english romaji native } format status episodes duration seasonYear averageScore
  description(asHtml: false) genres isAdult startDate { year month day }
  coverImage { extraLarge large } bannerImage nextAiringEpisode { airingAt episode }
}
"#;

const CHARACTERS_QUERY_FIELD: &str = r#"characters(sort: [ROLE, RELEVANCE], perPage: 24) {
  edges {
    role
    node { id name { full } image { large medium } }
    voiceActors(language: JAPANESE, sort: RELEVANCE) { id name { full } image { large medium } }
    voiceActorsEn: voiceActors(language: ENGLISH, sort: RELEVANCE) { id name { full } image { large medium } }
  }
}"#;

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
    pub rank: u32,
    pub context: String,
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
    pub seasons: Vec<AnimeMapping>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedBlob {
    version: u32,
    fetched_at: u64,
    data: serde_json::Value,
}

pub struct AnimeCatalog {
    cache_dir: PathBuf,
    http: reqwest::Client,
    endpoint: String,
    pace: Duration,
    last_req: Mutex<Option<Instant>>,
    inflight: Mutex<HashMap<String, Arc<OnceCell<serde_json::Value>>>>,
    mem: Mutex<HashMap<String, (u64, serde_json::Value)>>,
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
            last_req: Mutex::new(None),
            inflight: Mutex::new(HashMap::new()),
            mem: Mutex::new(HashMap::new()),
        }
    }

    /// Total bytes on disk across cached anime catalog files.
    pub async fn size(&self) -> u64 {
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
        self.mem.lock().await.clear();
        self.inflight.lock().await.clear();
        let _ = tokio::fs::remove_dir_all(&self.cache_dir).await;
    }

    /// Fetches the Anime home shelves in **one single batched GraphQL POST**.
    pub async fn home(&self, lists: &AnimeLists, include_evergreen: bool) -> Result<AnimeHome, String> {
        let (season, season_year) = current_anime_season(now_unix());
        let (next_season, next_year) = next_anime_season(season, season_year);
        let key = format!("home_{}_{season}_{season_year}", if include_evergreen { "full" } else { "seasonal" });
        let evergreen = if include_evergreen {
            "\n  trending: Page(page: 1, perPage: 25) { media(type: ANIME, sort: TRENDING_DESC, isAdult: false) { ...Card } }\
             \n  top: Page(page: 1, perPage: 25) { media(type: ANIME, sort: SCORE_DESC, isAdult: false) { ...Card } }\
             \n  popular: Page(page: 1, perPage: 25) { media(type: ANIME, sort: POPULARITY_DESC, isAdult: false) { ...Card } }\
             \n  movies: Page(page: 1, perPage: 25) { media(type: ANIME, format: MOVIE, sort: POPULARITY_DESC, isAdult: false) { ...Card } }"
        } else {
            ""
        };
        let query = format!(
            "query ($season: MediaSeason, $seasonYear: Int, $nextSeason: MediaSeason, $nextYear: Int) {{\
             \n  season: Page(page: 1, perPage: 25) {{ media(type: ANIME, season: $season, seasonYear: $seasonYear, sort: POPULARITY_DESC, isAdult: false) {{ ...Card }} }}\
             \n  upcoming: Page(page: 1, perPage: 25) {{ media(type: ANIME, season: $nextSeason, seasonYear: $nextYear, sort: POPULARITY_DESC, isAdult: false) {{ ...Card }} }}{evergreen}\n}}\n{CARD_FRAGMENT}"
        );
        let vars =
            json!({ "season": season, "seasonYear": season_year, "nextSeason": next_season, "nextYear": next_year });
        let data: RawHomeData = self.query_decoded(&key, &query, vars, TTL_SEASONAL, "anime home").await?;
        Ok(AnimeHome {
            season: map_page(data.season, lists, true).await,
            upcoming: map_page(data.upcoming, lists, true).await,
            trending: map_page(data.trending, lists, false).await,
            top: map_page(data.top, lists, false).await,
            popular: map_page(data.popular, lists, false).await,
            movies: map_page(data.movies, lists, false).await,
        })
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
            let query = page_graphql("$page: Int, $genre: String", "genre: $genre, sort: POPULARITY_DESC");
            return self
                .page_query(
                    &format!("genre_{}_p{p}", g.to_ascii_lowercase()),
                    &query,
                    json!({ "page": p, "genre": g }),
                    TTL_EVERGREEN,
                    lists,
                    false,
                )
                .await;
        }
        let (season, season_year) = current_anime_season(now_unix());
        let (next_season, next_year) = next_anime_season(season, season_year);
        match shelf {
            "season" | "upcoming" => {
                let (s, y) = if shelf == "season" { (season, season_year) } else { (next_season, next_year) };
                let query = page_graphql(
                    "$page: Int, $season: MediaSeason, $year: Int",
                    "season: $season, seasonYear: $year, sort: POPULARITY_DESC",
                );
                self.page_query(
                    &format!("{shelf}_{s}_{y}_p{p}"),
                    &query,
                    json!({ "page": p, "season": s, "year": y }),
                    TTL_SEASONAL,
                    lists,
                    true,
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
        let (decl, args) = if format_filter.is_some() {
            ("$page: Int, $sort: [MediaSort], $format: MediaFormat", "format: $format, sort: $sort")
        } else {
            ("$page: Int, $sort: [MediaSort]", "sort: $sort")
        };
        let mut vars = json!({ "page": page, "sort": [sort] });
        if let Some(f) = format_filter {
            vars["format"] = json!(f);
        }
        self.page_query(&format!("shelf_{name}_p{page}"), &page_graphql(decl, args), vars, ttl, lists, false).await
    }

    /// Airing schedule for one weekday (`"monday"`..`"sunday"`) or the next 7 days when `None`.
    pub async fn schedule(&self, day: Option<&str>, lists: &AnimeLists) -> Result<Vec<AnimeItem>, String> {
        let now = now_unix();
        let (key, from, to) = match day.and_then(parse_weekday) {
            Some(wd) => {
                let (start, end) = weekday_utc_window(now, wd);
                (format!("schedule_{wd}_{}", start / 86_400), start, end)
            }
            None => (format!("schedule_week_{}", now / 3600), now.saturating_sub(1800), now + 7 * 86_400),
        };
        let query = format!(
            "query ($from: Int, $to: Int) {{ Page(page: 1, perPage: 50) {{ airingSchedules(airingAt_greater: $from, airingAt_lesser: $to, sort: TIME) {{ airingAt episode media {{ ...Card }} }} }} }}\n{CARD_FRAGMENT}"
        );
        let resp: RawPageWrap<RawSchedulePage> =
            self.query_decoded(&key, &query, json!({ "from": from, "to": to }), TTL_SCHEDULE, "schedule").await?;

        let (mut items, mut seen) = (Vec::new(), HashSet::new());
        for slot in resp.page.airing_schedules {
            let Some(media) = slot.media.filter(|m| !m.is_adult) else { continue };
            let mapped = lookup_mapping(lists, media.id, media.id_mal).await;
            let mut item = raw_to_item(media, mapped.as_ref(), true);
            item.airing = Some(AnimeAiring { airing_at: slot.airing_at, label: None, episode: Some(slot.episode) });
            if seen.insert(item.id.clone()) {
                items.push(item);
            }
        }
        items.sort_by_key(|a| a.airing.as_ref().map_or(u64::MAX, |x| x.airing_at));
        Ok(items)
    }

    /// Filterable/searchable anime browse grid powered by batched AniList GraphQL.
    pub async fn browse(&self, q: &AnimeBrowseQuery, lists: &AnimeLists) -> Result<AnimeBrowsePage, String> {
        let (search, genre, tag) = (q.search.trim(), q.genre.trim(), q.tag.trim());
        let season = match q.season.trim().to_ascii_uppercase().as_str() {
            "AUTUMN" => Some("FALL"),
            _ => match_upper(&q.season, &["WINTER", "SPRING", "SUMMER", "FALL"]),
        };
        let sort: &[&str] = match q.sort.trim() {
            "SCORE_DESC" => &["SCORE_DESC"],
            "START_DATE_DESC" => &["START_DATE_DESC"],
            "TITLE_ROMAJI" => &["TITLE_ROMAJI"],
            "TRENDING_DESC" => &["TRENDING_DESC"],
            "POPULARITY_DESC" => &["POPULARITY_DESC"],
            _ if !search.is_empty() => &["SEARCH_MATCH", "POPULARITY_DESC"],
            _ => &["POPULARITY_DESC"],
        };
        let mut vars =
            serde_json::Map::from_iter([("page".into(), json!(q.page.max(1))), ("sort".into(), json!(sort))]);
        for (k, v) in [
            ("search", (!search.is_empty()).then_some(search)),
            ("genre", (!genre.is_empty()).then_some(genre)),
            ("tag", (!tag.is_empty()).then_some(tag)),
            ("season", season),
            ("format", match_upper(&q.format, &["TV", "TV_SHORT", "MOVIE", "ONA", "OVA", "SPECIAL"])),
            ("status", match_upper(&q.status, &["RELEASING", "FINISHED", "NOT_YET_RELEASED", "HIATUS", "CANCELLED"])),
        ] {
            if let Some(val) = v {
                vars.insert(k.into(), json!(val));
            }
        }
        if q.year > 0 {
            vars.insert("seasonYear".into(), json!(q.year));
        }
        let query = page_graphql(
            "$page: Int, $search: String, $genre: String, $tag: String, $season: MediaSeason, $seasonYear: Int, $format: MediaFormat, $status: MediaStatus, $sort: [MediaSort]",
            "search: $search, genre: $genre, tag: $tag, season: $season, seasonYear: $seasonYear, format: $format, status: $status, sort: $sort",
        );
        let vars_val = serde_json::Value::Object(vars);
        let key = format!("browse_{:x}", fnv1a(vars_val.to_string().as_bytes()));
        self.page_query(&key, &query, vars_val, TTL_BROWSE, lists, season.is_some()).await
    }

    /// Lazy-loaded rich anime details (rankings, facts, studios, tags, official links, characters & VAs)
    /// in a single AniList request, cached 7 days on disk.
    pub async fn details(&self, anilist_id: Option<u32>, mal_id: Option<u32>) -> Result<AnimeRichDetails, String> {
        let (key, lookup_arg, id) = if let Some(al) = anilist_id.filter(|&n| n > 0) {
            (format!("details_al_{al}"), "id: $id", al)
        } else if let Some(mal) = mal_id.filter(|&n| n > 0) {
            (format!("details_mal_{mal}"), "idMal: $id", mal)
        } else {
            return Err("anime details needs anilist_id or mal_id".into());
        };
        let query = format!(
            "query ($id: Int) {{ Media({lookup_arg}, type: ANIME) {{\
             \n  id idMal title {{ english romaji native }} synonyms format episodes duration status season seasonYear\
             \n  startDate {{ year month day }} endDate {{ year month day }} source averageScore favourites\
             \n  studios {{ edges {{ isMain node {{ name isAnimationStudio }} }} }}\
             \n  rankings {{ rank context allTime year season }}\
             \n  tags {{ name rank description isMediaSpoiler isGeneralSpoiler }}\
             \n  externalLinks {{ site url type icon color language }}\
             \n  {CHARACTERS_QUERY_FIELD}\n}} }}"
        );
        let resp: RawMediaResp<RawRichDetailsMedia> =
            self.query_decoded(&key, &query, json!({ "id": id }), TTL_CHARACTERS, "anime details").await?;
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
            .filter(|l| seen_sites.insert(format!("{}:{}", l.link.site, l.link.language.as_deref().unwrap_or(""))))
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
    pub async fn characters(&self, mal_id: u32) -> Result<Vec<AnimeCharacter>, String> {
        let query =
            format!("query ($malId: Int) {{ Media(idMal: $malId, type: ANIME) {{ {CHARACTERS_QUERY_FIELD} }} }}");
        let resp: RawMediaResp<RawRichDetailsMedia> = self
            .query_decoded(&format!("chars_{mal_id}"), &query, json!({ "malId": mal_id }), TTL_CHARACTERS, "characters")
            .await?;
        Ok(resp.media.map_or_else(Vec::new, |m| map_characters(m.characters.edges)))
    }

    /// Fallback details + episode list for a brand-new or Kitsu-only anime that isn't on IMDb/TMDB yet.
    pub async fn mal_entry(&self, mal_id: u32, lists: &AnimeLists) -> Result<(AnimeItem, Vec<JikanEpisode>), String> {
        self.single_entry(&format!("mal_detail_{mal_id}"), "idMal: $id", mal_id, Some(mal_id), lists).await
    }

    /// Fallback details + episode list by AniList id for brand-new entries without an IMDb/MAL id yet.
    pub async fn anilist_entry(
        &self,
        anilist_id: u32,
        lists: &AnimeLists,
    ) -> Result<(AnimeItem, Vec<JikanEpisode>), String> {
        self.single_entry(&format!("al_detail_{anilist_id}"), "id: $id", anilist_id, None, lists).await
    }

    async fn single_entry(
        &self,
        key: &str,
        lookup_arg: &str,
        id: u32,
        fallback_mal: Option<u32>,
        lists: &AnimeLists,
    ) -> Result<(AnimeItem, Vec<JikanEpisode>), String> {
        let query = format!("query ($id: Int) {{ Media({lookup_arg}, type: ANIME) {{ ...Card streamingEpisodes {{ title }} }} }}\n{CARD_FRAGMENT}");
        let resp: RawMediaResp<RawSingleMedia> =
            self.query_decoded(key, &query, json!({ "id": id }), TTL_META, "anime").await?;
        let media = resp.media.ok_or_else(|| format!("anime {key} not found"))?;
        let mapped = lookup_mapping(lists, media.card.id, media.card.id_mal.or(fallback_mal)).await;
        let item = raw_to_item(media.card, mapped.as_ref(), false);
        let episodes = media
            .streaming_episodes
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
        variables: serde_json::Value,
        ttl: Duration,
        label: &str,
    ) -> Result<T, String> {
        let raw = self.cached_query(key, query, variables, ttl).await?;
        serde_json::from_value(raw).map_err(|e| format!("decode {label}: {e}"))
    }

    async fn page_query(
        &self,
        cache_key: &str,
        query: &str,
        variables: serde_json::Value,
        ttl: Duration,
        lists: &AnimeLists,
        seasonal: bool,
    ) -> Result<AnimeBrowsePage, String> {
        let resp: RawPageWrap<RawMediaPage> =
            self.query_decoded(cache_key, query, variables, ttl, "anime page").await?;
        Ok(AnimeBrowsePage {
            has_next_page: resp.page.page_info.has_next_page,
            items: map_media_list(resp.page.media, lists, seasonal).await,
        })
    }

    async fn cached_query(
        &self,
        key: &str,
        query: &str,
        variables: serde_json::Value,
        ttl: Duration,
    ) -> Result<serde_json::Value, String> {
        let now = now_unix();
        if let Some((fetched, val)) = self.mem.lock().await.get(key).cloned() {
            if now.saturating_sub(fetched) < ttl.as_secs() {
                return Ok(val);
            }
        }
        let disk = self.read_disk(key).await;
        if let Some(blob) = disk.as_ref().filter(|b| now.saturating_sub(b.fetched_at) < ttl.as_secs()) {
            self.mem.lock().await.insert(key.to_owned(), (blob.fetched_at, blob.data.clone()));
            return Ok(blob.data.clone());
        }
        let cell =
            self.inflight.lock().await.entry(key.to_owned()).or_insert_with(|| Arc::new(OnceCell::new())).clone();
        let result = cell
            .get_or_try_init(|| async {
                let val = self.post_anilist(query, &variables).await?;
                let ts = now_unix();
                self.mem.lock().await.insert(key.to_owned(), (ts, val.clone()));
                if let Ok(bytes) =
                    serde_json::to_vec(&CachedBlob { version: CACHE_VERSION, fetched_at: ts, data: val.clone() })
                {
                    write_atomic(&self.cache_path(key), &bytes).await;
                }
                Ok::<serde_json::Value, String>(val)
            })
            .await
            .cloned();
        self.inflight.lock().await.remove(key);

        match result {
            Ok(v) => Ok(v),
            Err(e) => match disk {
                Some(stale) => {
                    tracing::warn!("anime catalog {key} failed ({e}); serving stale disk cache");
                    self.mem.lock().await.insert(key.to_owned(), (stale.fetched_at, stale.data.clone()));
                    Ok(stale.data)
                }
                None => Err(e),
            },
        }
    }

    async fn post_anilist(&self, query: &str, variables: &serde_json::Value) -> Result<serde_json::Value, String> {
        let body = json!({ "query": query, "variables": variables });
        for attempt in 1..=MAX_RETRIES {
            {
                let mut last = self.last_req.lock().await;
                if let Some(wait) = last.and_then(|prev| self.pace.checked_sub(prev.elapsed())) {
                    tokio::time::sleep(wait).await;
                }
                *last = Some(Instant::now());
            }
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
            if (status == 429 || status >= 500) && attempt < MAX_RETRIES {
                let retry =
                    res.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<u64>().ok());
                tokio::time::sleep(Duration::from_millis(
                    retry.map_or(1500 * u64::from(attempt), |s| s.min(10) * 1000),
                ))
                .await;
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(format!("anilist answered {status}"));
            }
            let envelope: serde_json::Value = res.json().await.map_err(|e| format!("anilist json failed: {e}"))?;
            if let Some(data) = envelope.get("data").filter(|d| !d.is_null()) {
                return Ok(data.clone());
            }
            let msg = envelope
                .get("errors")
                .and_then(|e| e.get(0))
                .and_then(|err| err.get("message"))
                .and_then(|m| m.as_str())
                .unwrap_or("empty response");
            return Err(format!("anilist error: {msg}"));
        }
        unreachable!()
    }

    fn cache_path(&self, key: &str) -> PathBuf {
        let safe: String =
            key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
        self.cache_dir.join(format!("{safe}.json"))
    }

    async fn read_disk(&self, key: &str) -> Option<CachedBlob> {
        let bytes = tokio::fs::read(self.cache_path(key)).await.ok()?;
        serde_json::from_slice::<CachedBlob>(&bytes).ok().filter(|b| b.version == CACHE_VERSION)
    }
}

// --- AniList Wire Types & Mapping Helpers ----------------------------------

fn page_graphql(vars_decl: &str, media_args: &str) -> String {
    format!(
        "query ({vars_decl}) {{ Page(page: $page, perPage: 25) {{ pageInfo {{ hasNextPage }} media(type: ANIME, {media_args}, isAdult: false) {{ ...Card }} }} }}\n{CARD_FRAGMENT}"
    )
}

fn push_unique_ci(target: &mut Vec<String>, raw: &str) {
    let t = raw.trim();
    if !t.is_empty() && !target.iter().any(|s| s.eq_ignore_ascii_case(t)) {
        target.push(t.to_owned());
    }
}

fn map_characters(edges: Vec<RawCharacterEdge>) -> Vec<AnimeCharacter> {
    let to_va = |v: &RawPersonEntity| AnimeVoiceActor {
        id: v.id,
        name: v.name.full.clone().unwrap_or_default(),
        image: v.image.large.clone().or_else(|| v.image.medium.clone()),
    };
    let mut out: Vec<AnimeCharacter> = edges
        .into_iter()
        .filter_map(|edge| {
            let node = edge.node?;
            let role = match edge.role.as_deref() {
                Some("MAIN") => "Main",
                Some("SUPPORTING") | None => "Supporting",
                Some("BACKGROUND") => "Background",
                Some(other) => other,
            }
            .to_owned();
            Some(AnimeCharacter {
                id: node.id,
                name: node.name.full.unwrap_or_default(),
                image: node.image.large.or(node.image.medium),
                role,
                voice_ja: edge.voice_actors.first().map(to_va),
                voice_en: edge.voice_actors_en.first().map(to_va),
            })
        })
        .collect();
    out.sort_by_key(|c| u8::from(!c.role.eq_ignore_ascii_case("main")));
    out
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
struct RawPageWrap<T> {
    #[serde(rename = "Page")]
    page: T,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawMediaPage {
    page_info: RawPageInfo,
    media: Vec<RawMedia>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawPageInfo {
    has_next_page: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawSchedulePage {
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

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawMedia {
    id: u32,
    id_mal: Option<u32>,
    title: AnimeTitle,
    format: Option<String>,
    status: Option<String>,
    episodes: Option<u32>,
    duration: Option<u32>,
    season_year: Option<u16>,
    average_score: Option<u32>,
    description: Option<String>,
    genres: Vec<String>,
    is_adult: bool,
    start_date: Option<RawFuzzyDate>,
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
    #[serde(rename = "Media")]
    media: Option<T>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawEdges<T> {
    edges: Vec<T>,
}

#[derive(Default, Deserialize)]
struct RawNode<T> {
    node: T,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawRichDetailsMedia {
    #[serde(flatten)]
    media: RawMedia,
    synonyms: Vec<String>,
    season: Option<String>,
    end_date: Option<RawFuzzyDate>,
    source: Option<String>,
    favourites: Option<u32>,
    studios: RawEdges<RawNode<RawStudioNode>>,
    rankings: Vec<AnimeRanking>,
    tags: Vec<RawTag>,
    external_links: Vec<RawExternalLink>,
    characters: RawEdges<RawCharacterEdge>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStudioNode {
    name: String,
    #[serde(default)]
    is_animation_studio: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawTag {
    name: String,
    rank: u32,
    description: Option<String>,
    is_media_spoiler: bool,
    is_general_spoiler: bool,
}

#[derive(Deserialize)]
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
    voice_actors: Vec<RawPersonEntity>,
    voice_actors_en: Vec<RawPersonEntity>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawPersonEntity {
    id: u32,
    name: RawPersonName,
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

async fn lookup_mapping(lists: &AnimeLists, anilist_id: u32, mal_id: Option<u32>) -> Option<AnimeMapping> {
    if let Some(m) = lists.find(&AnimeKey::Anilist(anilist_id)).await {
        return Some(m);
    }
    match mal_id {
        Some(mal) => lists.find(&AnimeKey::Mal(mal)).await,
        None => None,
    }
}

async fn map_page(page: Option<RawMediaPage>, lists: &AnimeLists, seasonal: bool) -> Vec<AnimeItem> {
    match page {
        Some(p) => map_media_list(p.media, lists, seasonal).await,
        None => Vec::new(),
    }
}

async fn map_media_list(list: Vec<RawMedia>, lists: &AnimeLists, seasonal: bool) -> Vec<AnimeItem> {
    let (mut items, mut seen) = (Vec::with_capacity(list.len()), HashSet::new());
    for entry in list.into_iter().filter(|e| !e.is_adult) {
        let mapped = lookup_mapping(lists, entry.id, entry.id_mal).await;
        let item = raw_to_item(entry, mapped.as_ref(), seasonal);
        if seen.insert(item.id.clone()) {
            items.push(item);
        }
    }
    items
}

fn raw_to_item(a: RawMedia, mapped: Option<&AnimeMapping>, seasonal: bool) -> AnimeItem {
    let is_movie = a.format.as_deref().is_some_and(|f| f.eq_ignore_ascii_case("MOVIE"));
    let imdb = mapped.and_then(|m| m.imdb_id.clone()).filter(|s| s.starts_with("tt"));
    let kitsu = mapped.and_then(|m| m.kitsu_id);
    let mal = a.id_mal.or_else(|| mapped.and_then(|m| m.mal_id));
    let id = imdb
        .clone()
        .or_else(|| kitsu.map(|k| format!("kitsu:{k}")))
        .or_else(|| mal.map(|m| format!("mal:{m}")))
        .unwrap_or_else(|| format!("anilist:{}", a.id));

    let metahub = |kind| imdb.as_deref().map(|tt| format!("https://images.metahub.space/{kind}/{tt}/img"));
    let anilist_cover = a.cover_image.extra_large.or(a.cover_image.large);
    let poster = metahub("poster/medium").or_else(|| anilist_cover.clone());
    let background = metahub("background/large").or(a.banner_image);
    let logo = metahub("logo/medium");
    let logos = logo.clone().into_iter().collect();

    let non_empty = |opt: Option<String>| opt.filter(|s| !s.trim().is_empty());
    let (english, romaji, native) = (non_empty(a.title.english), non_empty(a.title.romaji), non_empty(a.title.native));
    let name = english.clone().or_else(|| romaji.clone()).or_else(|| native.clone()).unwrap_or_default();

    let season_num = mapped
        .and_then(|m| m.season)
        .and_then(|s| s.tmdb.or(s.tvdb))
        .or_else(|| parse_season_number(english.as_deref()))
        .or_else(|| parse_season_number(romaji.as_deref()));

    AnimeItem {
        id,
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
        mal_id: mal,
        anilist_id: Some(a.id),
        kitsu_id: kitsu,
        tmdb_id: mapped.and_then(|m| m.themoviedb_id),
        start_date: format_fuzzy_date(a.start_date.as_ref(), true),
    }
}

/// Strips simple HTML tags & collapses blank lines in AniList descriptions.
fn strip_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    for (ent, rep) in [("&quot;", "\""), ("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&#039;", "'"), ("&apos;", "'")]
    {
        out = out.replace(ent, rep);
    }
    out.trim().to_owned()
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
fn weekday_utc_window(now_utc: u64, target_wd: u32) -> (u64, u64) {
    const DAY: u64 = 86_400;
    let today_days = now_utc / DAY;
    let cur_wd = ((today_days + 4) % 7) as u32;
    let start = (today_days + u64::from((target_wd + 7 - cur_wd) % 7)) * DAY;
    (start, start + DAY)
}

fn parse_weekday(day: &str) -> Option<u32> {
    match day.trim().to_ascii_lowercase().trim_end_matches('s') {
        "sunday" | "sun" => Some(0),
        "monday" | "mon" => Some(1),
        "tuesday" | "tue" => Some(2),
        "wednesday" | "wed" => Some(3),
        "thursday" | "thu" => Some(4),
        "friday" | "fri" => Some(5),
        "saturday" | "sat" => Some(6),
        _ => None,
    }
}

/// Extracts an explicit season number from a title like `"Re:Zero Season 4"` or `"Black Clover 2nd Season"`.
pub fn parse_season_number(title: Option<&str>) -> Option<u32> {
    let t = title?.to_ascii_lowercase();
    let tokens: Vec<&str> = t.split(|c: char| !c.is_ascii_alphanumeric()).filter(|s| !s.is_empty()).collect();
    tokens.windows(2).find_map(|w| {
        let cand = if w[0] == "season" {
            w[1]
        } else if w[1] == "season" {
            w[0].trim_end_matches("st").trim_end_matches("nd").trim_end_matches("rd").trim_end_matches("th")
        } else {
            return None;
        };
        cand.parse::<u32>().ok().filter(|n| (1..=30).contains(n))
    })
}

fn match_upper<'a>(input: &str, allowed: &[&'a str]) -> Option<&'a str> {
    let up = input.trim().to_ascii_uppercase();
    allowed.iter().copied().find(|&v| v == up)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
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

        let catalog2 = AnimeCatalog::with_endpoint(dir.clone(), http, &endpoint, Duration::ZERO);
        assert_eq!(catalog2.home(&lists, true).await.unwrap().season.len(), 1);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(catalog2.size().await > 0);
        catalog2.clear().await;
        assert_eq!(catalog2.size().await, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
