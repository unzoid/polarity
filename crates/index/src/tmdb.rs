//! Primary source: TMDB, normalised to IMDb-keyed addon types.
//!
//! TMDB list endpoints don't include IMDb ids or logos, so each result is
//! resolved by one details request carrying both (`external_ids` and `images`
//! appended), a few at a time. Answers are cached for a day, so only the first
//! view of a catalog pays for it. A catalog is one list
//! read on page by page as `skip` grows ([`Run`]), so titles left out for
//! lacking an IMDb id or repeated by a drifting list never shift later pages.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use futures::stream::{self, StreamExt, TryStreamExt};
use polar_addon::{CollectionInfo, Meta, MetaDetails, MetaPreview, Person, Video};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::{Mutex, Semaphore};

use crate::cache::TtlCache;
use crate::{curate, IndexError, Result, PAGE_SIZE};

pub(crate) mod orders;
mod people;
mod recs;

const API: &str = "https://api.themoviedb.org/3";
const IMG: &str = "https://image.tmdb.org/t/p";
/// Requests to TMDB in flight at once, across every shelf: Home opens about a
/// dozen catalogs together, each needing 20 lookups.
const IN_FLIGHT: usize = 12;
/// Tries per request when TMDB answers 429 or a 5xx.
const TRIES: u32 = 4;
/// Longest wait between tries, whatever `Retry-After` asks for.
const MAX_WAIT: Duration = Duration::from_secs(8);
/// TMDB serves at most this many pages of a list.
const LAST_PAGE: u32 = 500;

type LookupInflightMap = std::collections::HashMap<(char, u64), Arc<Mutex<()>>>;

pub struct Tmdb {
    http: reqwest::Client,
    /// [`API`], or a local stand-in in tests.
    api: String,
    key: String,
    language: String,
    limit: Semaphore,
    /// Per TMDB id: its IMDb id (none: left out of lists) and title logo.
    lookups: TtlCache<(char, u64), Lookup>,
    /// Single-flight deduplication for concurrent `lookup()` calls on overlapping titles across Home catalogs.
    lookup_inflight: std::sync::Mutex<LookupInflightMap>,
    /// Reverse index (`(kind, imdb_id)` → `tmdb_id`), filled by `lookup` and `find` so opening a
    /// catalog card or fetching recommendations skips an extra `/find/{imdb_id}` round-trip.
    imdb_ids: TtlCache<(char, String), u64>,
    /// One growing list per catalog (type, id, genre), so a page asked for by
    /// `skip` is a slice of the same sequence whatever the earlier pages held.
    runs: TtlCache<String, Arc<Mutex<Run>>>,
    /// Per TMDB id: details with keywords and credits, for "more like this" (`recs.rs`).
    details: TtlCache<(char, u64), Arc<recs::Detail>>,
    /// Per keyword id: how many titles carry it and the most voted on of them.
    keyword_lists: TtlCache<(char, u64), Arc<recs::KeywordList>>,
    /// Per person id: what they created, directed or produced.
    work: TtlCache<(char, u64), Arc<recs::Work>>,
    /// Per kind and set of genres: the most voted-on titles with all of them.
    genre_lists: TtlCache<String, Arc<Vec<Item>>>,
}

type Query = Vec<(String, String)>;

/// A catalog read page by page. Titles without an IMDb id are left out, so a
/// TMDB page gives 20 or fewer; `skip` counts the titles kept, not pages.
struct Run {
    path: String,
    query: Query,
    next_page: u32,
    done: bool,
    items: Vec<MetaPreview>,
    seen: HashSet<String>,
}

impl Tmdb {
    #[cfg(test)]
    pub fn new(key: String, language: Option<String>) -> Self {
        Self::with_client(key, language, polar_addon::shared_http_client())
    }

    pub fn with_client(key: String, language: Option<String>, http: reqwest::Client) -> Self {
        Self {
            http,
            api: API.to_owned(),
            key: key.trim().to_owned(),
            language: language.unwrap_or_else(|| "en-US".into()),
            limit: Semaphore::new(IN_FLIGHT),
            lookups: TtlCache::new(Duration::from_secs(24 * 60 * 60), 20_000),
            lookup_inflight: std::sync::Mutex::new(std::collections::HashMap::new()),
            imdb_ids: TtlCache::new(Duration::from_secs(24 * 60 * 60), 20_000),
            runs: TtlCache::new(Duration::from_secs(60 * 60), 256),
            details: TtlCache::new(Duration::from_secs(24 * 60 * 60), 4_000),
            keyword_lists: TtlCache::new(Duration::from_secs(24 * 60 * 60), 2_000),
            work: TtlCache::new(Duration::from_secs(24 * 60 * 60), 500),
            genre_lists: TtlCache::new(Duration::from_secs(24 * 60 * 60), 200),
        }
    }

    /// One TMDB request: at most [`IN_FLIGHT`] at a time, 429 and 5xx tried
    /// again after `Retry-After` (or 1, 2, 4 s). Errors never carry the URL,
    /// which holds a v3 key.
    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let res = {
                let _permit = self.limit.acquire().await.map_err(|_| IndexError::Upstream("closed".into()))?;
                let mut req = self
                    .http
                    .get(format!("{}{path}", self.api))
                    .query(&[("language", self.language.as_str())])
                    .query(query);
                // v4 read tokens are JWTs; v3 keys are 32 hex chars.
                req = if self.key.starts_with("eyJ") {
                    req.bearer_auth(&self.key)
                } else {
                    req.query(&[("api_key", self.key.as_str())])
                };
                req.send().await?
            };
            let status = res.status();
            if status == reqwest::StatusCode::NOT_FOUND {
                return Err(IndexError::NotFound);
            }
            if (status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error()) && attempt < TRIES {
                tokio::time::sleep(retry_wait(res.headers().get(reqwest::header::RETRY_AFTER), attempt)).await;
                continue;
            }
            return Ok(res.error_for_status()?.json().await?);
        }
    }

    /// `skip` titles in, up to [`PAGE_SIZE`] of them; fewer at the end of the
    /// list, or when the page after them failed.
    #[cfg(test)]
    pub async fn catalog(&self, ty: &str, id: &str, skip: u32, genre: Option<&str>) -> Result<Vec<MetaPreview>> {
        self.catalog_within(ty, id, skip, genre, None).await
    }

    /// [`Tmdb::catalog`], with films from `/discover` kept at or below a certification (`(country, highest)`,
    /// e.g. `("US", "PG-13")`) so a profile's age limit doesn't leave its pages short. Other lists ignore it.
    pub async fn catalog_within(
        &self,
        ty: &str,
        id: &str,
        skip: u32,
        genre: Option<&str>,
        bound: Option<(&str, &str)>,
    ) -> Result<Vec<MetaPreview>> {
        let (path, mut query, first_page) = list_request(ty, id, genre)?;
        let bound = bound.filter(|_| path == "/discover/movie");
        let mut key = format!("{ty}/{id}/{}", genre.unwrap_or(""));
        if let Some((country, highest)) = bound {
            key.push_str(&format!("/{country}<={highest}"));
            query.push(("certification_country".into(), country.into()));
            query.push(("certification.lte".into(), highest.into()));
        }
        let run = self.runs.get_or_insert_with(key, || {
            Arc::new(Mutex::new(Run {
                path,
                query,
                next_page: first_page,
                done: false,
                items: Vec::new(),
                seen: HashSet::new(),
            }))
        });
        // Held while reading on, so two asks for the same catalog fetch once.
        let mut run = run.lock().await;
        let want = skip as usize + PAGE_SIZE as usize;
        while run.items.len() < want && !run.done {
            let page = run.next_page.to_string();
            let mut query: Vec<(&str, &str)> = run.query.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            query.push(("page", &page));
            // A failed page (or lookup in it) leaves the run where it was. What
            // is already read past `skip` is still handed out: a short page,
            // and the next ask (`skip` = titles so far) tries the page again.
            let fetched = match self.get::<Paged>(&run.path, &query).await {
                Ok(list) => {
                    let last = list.results.is_empty() || run.next_page >= list.total_pages.min(LAST_PAGE);
                    self.previews(ty, list.results).await.map(|p| (p, last))
                }
                Err(e) => Err(e),
            };
            let (previews, last) = match fetched {
                Ok(page) => page,
                Err(_) if run.items.len() > skip as usize => break,
                Err(e) => return Err(e),
            };
            let run = &mut *run;
            for p in previews {
                if run.seen.insert(p.id.clone()) {
                    run.items.push(p);
                }
            }
            run.next_page += 1;
            run.done = last;
        }
        Ok(run.items.iter().skip(skip as usize).take(PAGE_SIZE as usize).cloned().collect())
    }

    /// Films in a TMDB collection / franchise (`/collection/{id}`), in release order.
    pub async fn collection(&self, id: u64) -> Result<Vec<MetaPreview>> {
        #[derive(Deserialize)]
        struct Collection {
            #[serde(default)]
            parts: Vec<Item>,
        }
        let mut col: Collection = self.get(&format!("/collection/{id}"), &[]).await?;
        col.parts.sort_by(|a, b| {
            let da = a.release_date.as_deref().filter(|s| !s.is_empty()).unwrap_or("9999-99-99");
            let db = b.release_date.as_deref().filter(|s| !s.is_empty()).unwrap_or("9999-99-99");
            da.cmp(db)
        });
        Ok(curate::dedupe(self.previews("movie", col.parts).await?))
    }

    async fn find(&self, ty: &str, imdb_id: &str) -> Result<u64> {
        let key = (ty.chars().next().unwrap_or('m'), imdb_id.to_owned());
        if let Some(hit) = self.imdb_ids.get(&key) {
            return Ok(hit);
        }
        let found: Value = self.get(&format!("/find/{imdb_id}"), &[("external_source", "imdb_id")]).await?;
        let bucket = if ty == "series" { "tv_results" } else { "movie_results" };
        let id = found[bucket][0]["id"].as_u64().ok_or(IndexError::NotFound)?;
        self.imdb_ids.insert(key, id);
        Ok(id)
    }

    /// A search, narrowed to titles released in `year` (any region's release
    /// for films) when one is given.
    pub async fn search(&self, ty: &str, query: &str, year: Option<u16>) -> Result<Vec<MetaPreview>> {
        let path = format!("/search/{}", tmdb_kind(ty));
        let year = year.map(|y| y.to_string());
        let mut params = vec![("query", query)];
        if let Some(y) = &year {
            params.push((if ty == "series" { "first_air_date_year" } else { "year" }, y));
        }
        let list: Paged = self.get(&path, &params).await?;
        self.previews(ty, list.results).await
    }

    /// List results with their IMDb ids and logos; titles TMDB has no IMDb id
    /// for are left out. Any lookup that fails fails the whole list, so a
    /// thinned list is never cached.
    async fn previews(&self, ty: &str, items: Vec<Item>) -> Result<Vec<MetaPreview>> {
        // By value, not `&Item`: a closure over a borrow makes the future not
        // `Send` enough for axum (rust-lang/rust#64552).
        let tmdb_ids: Vec<u64> = items.iter().map(|item| item.id).collect();
        let found: Vec<Lookup> =
            stream::iter(tmdb_ids).map(|id| self.lookup(ty, id)).buffered(IN_FLIGHT).try_collect().await?;
        Ok(items
            .into_iter()
            .zip(found)
            .filter_map(|(item, found)| {
                let mut preview = item.into_preview(ty, found.imdb_id?, found.logos);
                preview.certification = found.certification;
                Some(preview)
            })
            .collect())
    }

    /// A list result's IMDb id and logos, from one details request with only
    /// English and language-free images, as [`Tmdb::meta`] picks its logo.
    async fn lookup(&self, ty: &str, tmdb_id: u64) -> Result<Lookup> {
        let key = (ty.chars().next().unwrap_or('m'), tmdb_id);
        if let Some(hit) = self.lookups.get(&key) {
            return Ok(hit);
        }
        // Coalesce concurrent lookups for the same title across simultaneous Home catalog shelves.
        let gate = {
            let mut map = self.lookup_inflight.lock().unwrap_or_else(|e| e.into_inner());
            map.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
        };
        let _guard = gate.lock().await;
        let res = if let Some(hit) = self.lookups.get(&key) {
            Ok(hit)
        } else {
            match self
                .get::<Value>(
                    &format!("/{}/{tmdb_id}", tmdb_kind(ty)),
                    &[("append_to_response", lookup_append(ty)), ("include_image_language", "en,null")],
                )
                .await
            {
                Ok(d) => {
                    let found = Lookup {
                        imdb_id: str_of(&d["external_ids"]["imdb_id"]).filter(|i| i.starts_with("tt")),
                        logos: self.logos(tmdb_kind(ty), tmdb_id, &d).await,
                        certification: pick_certification(ty, &d, &self.region()),
                        poster: str_of(&d["poster_path"]).map(|p| format!("{IMG}/w342{p}")),
                        background: str_of(&d["backdrop_path"]).map(|p| format!("{IMG}/w1280{p}")),
                    };
                    if let Some(imdb) = &found.imdb_id {
                        self.imdb_ids.insert((key.0, imdb.clone()), tmdb_id);
                    }
                    self.lookups.insert(key, found.clone());
                    Ok(found)
                }
                Err(e) => Err(e),
            }
        };
        drop(_guard);
        if Arc::strong_count(&gate) <= 2 {
            let mut map = self.lookup_inflight.lock().unwrap_or_else(|e| e.into_inner());
            if map.get(&key).is_some_and(|g| Arc::ptr_eq(g, &gate) && Arc::strong_count(g) == 2) {
                map.remove(&key);
            }
        }
        res
    }

    /// Cached 16:9 fanart, poster, transparent logos, IMDb id and certification for an anime title,
    /// resolved from either its TMDB id or its IMDb id (using the shared 24h `lookups` cache).
    pub async fn art_for(&self, ty: &str, tmdb_id: Option<u64>, imdb_id: Option<&str>) -> Option<TmdbArt> {
        let id = match tmdb_id {
            Some(id) => id,
            None => self.find(ty, imdb_id?).await.ok()?,
        };
        let found = self.lookup(ty, id).await.ok()?;
        Some(TmdbArt {
            tmdb_id: id,
            imdb_id: found.imdb_id,
            poster: found.poster,
            background: found.background,
            logo: found.logos.first().cloned(),
            logos: found.logos,
            certification: found.certification,
        })
    }

    /// Evergreen Japanese animation catalogs directly from TMDB `/discover` (`with_genres=16`,
    /// `with_original_language=ja`). Returns `Err(IndexError::NotFound)` for anime-only genres
    /// that TMDB TV doesn't distinguish, so the caller can fall back to Jikan.
    pub async fn anime_discover(
        &self,
        shelf: &str,
        genre: Option<&str>,
        page: u32,
    ) -> Result<(Vec<MetaPreview>, bool)> {
        let p = page.max(1);
        let page_str = p.to_string();
        let (ty, path, mut params): (&str, &str, Vec<(&str, &str)>) =
            if let Some(g) = genre.filter(|g| !g.trim().is_empty()) {
                let genres_param = match g.trim().to_ascii_lowercase().as_str() {
                    "action" | "adventure" => "16,10759",
                    "comedy" => "16,35",
                    "drama" => "16,18",
                    "fantasy" | "sci-fi" => "16,10765",
                    "mystery" => "16,9648",
                    _ => return Err(IndexError::NotFound),
                };
                let sort = if g.eq_ignore_ascii_case("adventure") || g.eq_ignore_ascii_case("sci-fi") {
                    "vote_count.desc"
                } else {
                    "popularity.desc"
                };
                (
                    "series",
                    "/discover/tv",
                    vec![
                        ("with_genres", genres_param),
                        ("with_original_language", "ja"),
                        ("sort_by", sort),
                        ("vote_count.gte", "30"),
                    ],
                )
            } else {
                match shelf {
                    "trending" => (
                        "series",
                        "/discover/tv",
                        vec![
                            ("with_genres", "16"),
                            ("with_original_language", "ja"),
                            ("sort_by", "popularity.desc"),
                            ("vote_count.gte", "25"),
                        ],
                    ),
                    "top" => (
                        "series",
                        "/discover/tv",
                        vec![
                            ("with_genres", "16"),
                            ("with_original_language", "ja"),
                            ("sort_by", "vote_average.desc"),
                            ("vote_count.gte", "300"),
                        ],
                    ),
                    "popular" => (
                        "series",
                        "/discover/tv",
                        vec![("with_genres", "16"), ("with_original_language", "ja"), ("sort_by", "vote_count.desc")],
                    ),
                    "movies" => (
                        "movie",
                        "/discover/movie",
                        vec![
                            ("with_genres", "16"),
                            ("with_original_language", "ja"),
                            ("sort_by", "popularity.desc"),
                            ("vote_count.gte", "50"),
                        ],
                    ),
                    _ => return Err(IndexError::NotFound),
                }
            };
        params.push(("page", &page_str));
        let list: Paged = self.get(path, &params).await?;
        let has_next = p < list.total_pages.min(LAST_PAGE) && !list.results.is_empty();
        let previews = self.previews(ty, list.results).await?;
        Ok((previews, has_next))
    }

    /// The IMDb id of TMDB's title `tmdb_id`, if TMDB lists one ("Open in Polarity" from a TMDB
    /// page, #208). The same cached details request as list results.
    pub async fn imdb_of(&self, ty: &str, tmdb_id: u64) -> Result<Option<String>> {
        Ok(self.lookup(ty, tmdb_id).await?.imdb_id)
    }

    pub async fn meta_with_episodes(&self, ty: &str, imdb_id: &str, fetch_episodes: bool) -> Result<Meta> {
        let tmdb_id = self.find(ty, imdb_id).await?;
        let kind = tmdb_kind(ty);

        let d: Value = self
            .get(
                &format!("/{kind}/{tmdb_id}"),
                &[("append_to_response", meta_append(ty)), ("include_image_language", "en,null")],
            )
            .await?;

        let (videos, logos) = if ty == "series" && fetch_episodes {
            let (v, l) = futures::join!(self.episodes(tmdb_id, imdb_id, &d), self.logos(kind, tmdb_id, &d));
            (v?, l)
        } else {
            (Vec::new(), self.logos(kind, tmdb_id, &d).await)
        };
        let mut meta = detail_to_meta(ty, imdb_id, &d, videos, logos);
        meta.preview.certification = pick_certification(ty, &d, &self.region());
        Ok(meta)
    }

    /// Lightweight metadata projection (`MetaMask::Display` / `Overview`): skips per-season
    /// episode fan-out (and for `Display`, skips credits/videos/release_dates) so synced library
    /// hydration (`fillUntitled`) uses a single TMDB call instead of N+2 calls.
    pub async fn meta_projection(&self, ty: &str, imdb_id: &str, include_overview: bool) -> Result<Meta> {
        let tmdb_id = self.find(ty, imdb_id).await?;
        let kind = tmdb_kind(ty);
        let d: Value = if include_overview {
            self.get(
                &format!("/{kind}/{tmdb_id}"),
                &[("append_to_response", meta_append(ty)), ("include_image_language", "en,null")],
            )
            .await?
        } else {
            self.get(&format!("/{kind}/{tmdb_id}"), &[]).await?
        };
        let logos = if include_overview { self.logos(kind, tmdb_id, &d).await } else { Vec::new() };
        let mut meta = detail_to_meta(ty, imdb_id, &d, Vec::new(), logos);
        if include_overview {
            meta.preview.certification = pick_certification(ty, &d, &self.region());
        }
        Ok(meta)
    }

    /// The country whose age ratings are shown: the metadata language's region (`de-DE` → `DE`), else the US.
    fn region(&self) -> String {
        region_of(&self.language)
    }

    /// The logos of a details answer (`pick_logos`). A title with no English or
    /// language-free logo gets those in its original language, by one more
    /// request (#454: a show made in another language may have only those);
    /// when that fails the title has none, as the name shows just as well.
    async fn logos(&self, kind: &str, tmdb_id: u64, d: &Value) -> Vec<String> {
        let found = pick_logos(&d["images"]["logos"]);
        if !found.is_empty() {
            return found;
        }
        let Some(original) = str_of(&d["original_language"]).filter(|l| l != "en") else { return found };
        let images: Result<Value> =
            self.get(&format!("/{kind}/{tmdb_id}/images"), &[("include_image_language", original.as_str())]).await;
        images.map(|i| pick_logos(&i["logos"])).unwrap_or_default()
    }

    /// All seasons, 20 per request via `append_to_response=season/N,...`.
    async fn episodes(&self, tmdb_id: u64, imdb_id: &str, detail: &Value) -> Result<Vec<Video>> {
        let seasons: Vec<u64> = detail["seasons"]
            .as_array()
            .map(|s| s.iter().filter_map(|s| s["season_number"].as_u64()).collect())
            .unwrap_or_default();

        let requests = seasons.chunks(20).map(|chunk| {
            let append = chunk.iter().map(|n| format!("season/{n}")).collect::<Vec<_>>().join(",");
            async move {
                self.get::<Value>(&format!("/tv/{tmdb_id}"), &[("append_to_response", &append)])
                    .await
                    .map(|v| (chunk.to_vec(), v))
            }
        });

        let mut videos = Vec::new();
        for result in futures::future::join_all(requests).await {
            let (chunk, value) = result?;
            for n in chunk {
                let Some(eps) = value[format!("season/{n}")]["episodes"].as_array() else { continue };
                for ep in eps {
                    let (Some(season), Some(episode)) = (ep["season_number"].as_u64(), ep["episode_number"].as_u64())
                    else {
                        continue;
                    };
                    videos.push(Video {
                        id: format!("{imdb_id}:{season}:{episode}"),
                        title: str_of(&ep["name"]).unwrap_or_else(|| format!("Episode {episode}")),
                        season: season as u32,
                        episode: episode as u32,
                        released: str_of(&ep["air_date"]),
                        thumbnail: str_of(&ep["still_path"]).map(|p| format!("{IMG}/w400{p}")),
                        overview: str_of(&ep["overview"]),
                        rating: ep["vote_average"].as_f64().filter(|r| *r > 0.0).map(|r| format!("{r:.1}")),
                    });
                }
            }
        }
        videos.sort_by_key(|v| (v.season, v.episode));
        Ok(videos)
    }
}

/// The list endpoint behind a catalog, its query and the page to start on.
/// The curated shelves are `/discover` queries; gems and classics start on a
/// page that rotates daily, so they don't open on the same titles.
fn list_request(ty: &str, id: &str, genre: Option<&str>) -> Result<(String, Query, u32)> {
    let kind = tmdb_kind(ty);
    let genre = genre.map(|name| genre_id(ty, name).ok_or(IndexError::NotFound)).transpose()?;
    let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
    if matches!(id, "new" | "gems" | "classics") {
        let day = curate::today();
        let date_field = if ty == "series" { "first_air_date" } else { "primary_release_date" };
        let mut query = match id {
            "new" => vec![
                pair(&format!("{date_field}.gte"), &curate::date(day.saturating_sub(240))),
                pair(&format!("{date_field}.lte"), &curate::date(day)),
                pair("sort_by", "popularity.desc"),
                pair("vote_count.gte", "25"),
            ],
            "gems" => vec![
                pair("sort_by", "vote_average.desc"),
                pair("vote_average.gte", "7.3"),
                pair("vote_count.gte", "150"),
                pair("vote_count.lte", "2500"),
            ],
            _ => vec![
                pair(&format!("{date_field}.lte"), "2009-12-31"),
                pair("sort_by", "vote_average.desc"),
                pair("vote_count.gte", if ty == "series" { "400" } else { "1500" }),
            ],
        };
        let offset = match id {
            "gems" => day % 4,
            "classics" => day % 6,
            _ => 0,
        } as u32;
        if let Some(g) = genre {
            query.push(pair("with_genres", &g.to_string()));
        }
        return Ok((format!("/discover/{kind}"), query, 1 + offset));
    }
    if let Some(g) = genre {
        let (sort, min_votes) = if id == "top_rated" { ("vote_average.desc", "300") } else { ("popularity.desc", "0") };
        let query = vec![pair("with_genres", &g.to_string()), pair("sort_by", sort), pair("vote_count.gte", min_votes)];
        return Ok((format!("/discover/{kind}"), query, 1));
    }
    let path = match id {
        "trending" => format!("/trending/{kind}/week"),
        "top_rated" => format!("/{kind}/top_rated"),
        "popular" => format!("/{kind}/popular"),
        _ => return Err(IndexError::NotFound),
    };
    Ok((path, Vec::new(), 1))
}

/// How long to wait before try `attempt + 1`: TMDB's `Retry-After` seconds
/// when it sends them, else 1, 2, 4 s; never more than [`MAX_WAIT`].
fn retry_wait(retry_after: Option<&reqwest::header::HeaderValue>, attempt: u32) -> Duration {
    let asked = retry_after.and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
    let wait = asked.map(Duration::from_secs).unwrap_or(Duration::from_secs(1 << (attempt - 1).min(3)));
    wait.min(MAX_WAIT)
}

/// Cinemeta-style genre names → TMDB genre ids (movie and TV lists differ).
fn genre_id(ty: &str, name: &str) -> Option<u32> {
    let movie = ty != "series";
    Some(match (name.to_ascii_lowercase().as_str(), movie) {
        ("action", true) => 28,
        ("action", false) | ("adventure", false) => 10759,
        ("adventure", true) => 12,
        ("animation", _) => 16,
        ("comedy", _) => 35,
        ("crime", _) => 80,
        ("documentary", _) => 99,
        ("drama", _) => 18,
        ("family", _) => 10751,
        ("fantasy", true) => 14,
        ("fantasy", false) | ("sci-fi", false) => 10765,
        ("history", true) => 36,
        ("horror", true) => 27,
        ("music", true) => 10402,
        ("mystery", _) => 9648,
        ("romance", true) => 10749,
        ("sci-fi", true) => 878,
        ("thriller", true) => 53,
        ("war", true) => 10752,
        ("war", false) => 10768,
        ("western", _) => 37,
        _ => return None,
    })
}

/// Cinemeta-style names [`genre_id`] knows, in the order a name is picked when ids are shared.
const GENRE_NAMES: [&str; 18] = [
    "Action",
    "Adventure",
    "Animation",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "Sci-Fi",
    "History",
    "Horror",
    "Music",
    "Mystery",
    "Romance",
    "Thriller",
    "War",
    "Western",
];

/// TMDB genre id → its Cinemeta-style name, the reverse of [`genre_id`]: search results name their
/// genres only by id, and the app tells animation by name (re-test 28: a typo search's retry).
fn genre_name(ty: &str, id: u32) -> Option<&'static str> {
    GENRE_NAMES.into_iter().find(|n| genre_id(ty, n) == Some(id))
}

fn tmdb_kind(ty: &str) -> &'static str {
    if ty == "series" {
        "tv"
    } else {
        "movie"
    }
}

fn str_of(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

fn year(date: &Value) -> Option<String> {
    date.as_str().and_then(|d| d.get(..4)).map(str::to_owned)
}

/// The YouTube key of a title's best video from TMDB's `videos`: an official
/// trailer, then any trailer, then a teaser.
fn pick_trailer(videos: &[Value]) -> Option<String> {
    let youtube = |v: &&Value| v["site"] == "YouTube" && str_of(&v["key"]).is_some();
    let rank = |v: &Value| match (v["type"].as_str(), v["official"].as_bool().unwrap_or(false)) {
        (Some("Trailer"), true) => 0,
        (Some("Trailer"), false) => 1,
        (Some("Teaser"), _) => 2,
        _ => 3,
    };
    videos.iter().filter(youtube).filter(|v| rank(v) < 3).min_by_key(|v| rank(v)).and_then(|v| str_of(&v["key"]))
}

/// The logos from a details answer's `images.logos` (asked for as English or
/// language-free only), English first, and in each group the wide ones before
/// the rest, otherwise in TMDB's order. The first is the title's logo; the app
/// may choose another that reads better on the backdrop (#215), but never one
/// that isn't wide (`logoShaped`), so square ones listed first mustn't crowd
/// the wide ones out of the few kept (#454).
fn pick_logos(logos: &Value) -> Vec<String> {
    let Some(logos) = logos.as_array() else { return Vec::new() };
    let mut ordered: Vec<&Value> = logos.iter().collect();
    // Stable: TMDB's order stays within each kind. No aspect ratio given counts as wide.
    ordered.sort_by_key(|l| (l["iso_639_1"] != "en", l["aspect_ratio"].as_f64().is_some_and(|r| r < LOGO_ASPECT)));
    ordered
        .into_iter()
        .filter_map(|l| str_of(&l["file_path"]))
        .map(|p| format!("{IMG}/w500{p}"))
        .take(MAX_LOGOS)
        .collect()
}

/// What a list result's details request appends: its IMDb id, logos and age ratings.
fn lookup_append(ty: &str) -> &'static str {
    if ty == "series" {
        "external_ids,images,content_ratings"
    } else {
        "external_ids,images,release_dates"
    }
}

/// What a title page's details request appends.
fn meta_append(ty: &str) -> &'static str {
    if ty == "series" {
        "credits,videos,images,content_ratings"
    } else {
        "credits,videos,images,release_dates"
    }
}

/// The region of a TMDB language (`pt-BR` → `BR`), else `US`.
fn region_of(language: &str) -> String {
    language
        .split_once('-')
        .map(|(_, r)| r.trim().to_ascii_uppercase())
        .filter(|r| r.len() == 2 && r.chars().all(|c| c.is_ascii_alphabetic()))
        .unwrap_or_else(|| "US".into())
}

/// A title's age rating from a details answer: `release_dates` for a film (its first release in the
/// country that has one), `content_ratings` for a series; `region`'s first, else the US one.
fn pick_certification(ty: &str, d: &Value, region: &str) -> Option<String> {
    let in_country = |country: &str| -> Option<String> {
        if ty == "series" {
            d["content_ratings"]["results"]
                .as_array()?
                .iter()
                .filter(|r| r["iso_3166_1"] == country)
                .find_map(|r| str_of(&r["rating"]).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()))
        } else {
            d["release_dates"]["results"]
                .as_array()?
                .iter()
                .filter(|r| r["iso_3166_1"] == country)
                .flat_map(|r| r["release_dates"].as_array().into_iter().flatten())
                .find_map(|r| str_of(&r["certification"]).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()))
        }
    };
    in_country(region).or_else(|| if region == "US" { None } else { in_country("US") })
}

/// More logos than this aren't kept: the app measures at most a few.
const MAX_LOGOS: usize = 6;

/// How many times wider than tall a logo must be for the app to show it (`LOGO_ASPECT` in lib/ui/logoContrast.ts).
const LOGO_ASPECT: f64 = 1.2;

fn detail_to_meta(ty: &str, imdb_id: &str, d: &Value, videos: Vec<Video>, logos: Vec<String>) -> Meta {
    let is_series = ty == "series";
    let release_info = if is_series {
        let start = year(&d["first_air_date"]);
        let ended = matches!(d["status"].as_str(), Some("Ended" | "Canceled"));
        let end = if ended { year(&d["last_air_date"]) } else { None };
        start.map(|s| match end {
            Some(e) if e != s => format!("{s}–{e}"),
            Some(_) => s,
            None => format!("{s}–"),
        })
    } else {
        year(&d["release_date"])
    };

    let runtime = d["runtime"]
        .as_u64()
        .or_else(|| d["episode_run_time"][0].as_u64())
        .filter(|m| *m > 0)
        .map(|m| format!("{m} min"));

    let names = |v: &Value, take: usize| -> Vec<String> {
        v.as_array().map(|a| a.iter().filter_map(|p| str_of(&p["name"])).take(take).collect()).unwrap_or_default()
    };
    let director = if is_series {
        names(&d["created_by"], 3)
    } else {
        d["credits"]["crew"]
            .as_array()
            .map(|crew| crew.iter().filter(|c| c["job"] == "Director").filter_map(|c| str_of(&c["name"])).collect())
            .unwrap_or_default()
    };

    let trailer_yt_id = d["videos"]["results"].as_array().map(Vec::as_slice).and_then(pick_trailer);
    let extras = people::extras(&d["videos"]["results"], trailer_yt_id.as_deref());

    let people = d["credits"]["cast"]
        .as_array()
        .map(|cast| {
            cast.iter()
                .filter_map(|p| {
                    Some(Person {
                        name: str_of(&p["name"])?,
                        character: str_of(&p["character"]).or_else(|| str_of(&p["roles"][0]["character"])),
                        photo: str_of(&p["profile_path"]).map(|path| format!("{IMG}/w185{path}")),
                        tmdb_id: p["id"].as_u64(),
                    })
                })
                .take(24)
                .collect()
        })
        .unwrap_or_default();
    let list = |v: &Value, key: &str, take: usize| -> Vec<String> {
        v.as_array().map(|a| a.iter().filter_map(|x| str_of(&x[key])).take(take).collect()).unwrap_or_default()
    };
    let writers: Vec<String> = d["credits"]["crew"]
        .as_array()
        .map(|crew| {
            let mut names: Vec<String> = Vec::new();
            for c in
                crew.iter().filter(|c| matches!(c["job"].as_str(), Some("Screenplay" | "Writer" | "Story" | "Novel")))
            {
                if let Some(n) = str_of(&c["name"]).filter(|n| !names.contains(n)) {
                    names.push(n);
                }
            }
            names.into_iter().take(4).collect()
        })
        .unwrap_or_default();
    let mut countries = list(&d["production_countries"], "name", 3);
    if countries.is_empty() {
        countries = d["origin_country"].as_array().map(|a| a.iter().filter_map(str_of).collect()).unwrap_or_default();
    }
    let positive = |v: &Value| v.as_u64().filter(|n| *n > 0);
    let details = MetaDetails {
        tagline: str_of(&d["tagline"]),
        status: str_of(&d["status"]),
        released: str_of(&d["release_date"]).or_else(|| str_of(&d["first_air_date"])),
        countries,
        languages: list(&d["spoken_languages"], "english_name", 4),
        original_language: str_of(&d["original_language"]),
        original_title: str_of(&d["original_title"]).or_else(|| str_of(&d["original_name"])),
        studios: if is_series { list(&d["networks"], "name", 3) } else { list(&d["production_companies"], "name", 3) },
        writers,
        awards: None,
        budget: positive(&d["budget"]),
        revenue: positive(&d["revenue"]),
        seasons: positive(&d["number_of_seasons"]).map(|n| n as u32),
        episodes: positive(&d["number_of_episodes"]).map(|n| n as u32),
        votes: positive(&d["vote_count"]),
        tmdb_id: d["id"].as_u64(),
        collection: if is_series {
            None
        } else {
            d["belongs_to_collection"]["id"]
                .as_u64()
                .zip(str_of(&d["belongs_to_collection"]["name"]))
                .map(|(id, name)| CollectionInfo { id, name })
        },
    };

    Meta {
        people,
        details,
        preview: MetaPreview {
            id: imdb_id.into(),
            ty: ty.into(),
            name: str_of(&d["title"]).or_else(|| str_of(&d["name"])).unwrap_or_default(),
            poster: str_of(&d["poster_path"]).map(|p| format!("{IMG}/w500{p}")),
            background: str_of(&d["backdrop_path"]).map(|p| format!("{IMG}/original{p}")),
            logo: logos.first().cloned(),
            logos,
            description: str_of(&d["overview"]),
            release_info,
            imdb_rating: d["vote_average"].as_f64().filter(|r| *r > 0.0).map(|r| format!("{r:.1}")),
            genres: names(&d["genres"], 4),
            certification: None,
        },
        runtime,
        cast: names(&d["credits"]["cast"], 10),
        director,
        trailer_source: trailer_yt_id.as_ref().map(|_| "tmdb".to_string()),
        trailer_yt_id,
        videos,
        crew: people::crew(d, is_series),
        extras,
    }
}

#[derive(Deserialize)]
struct Paged {
    #[serde(default)]
    results: Vec<Item>,
    #[serde(default = "one")]
    total_pages: u32,
    #[serde(default)]
    total_results: u32,
}

fn one() -> u32 {
    1
}

#[derive(Clone, Deserialize)]
struct Item {
    id: u64,
    title: Option<String>,
    name: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    overview: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    vote_average: Option<f64>,
    vote_count: Option<u64>,
    original_language: Option<String>,
    /// Lists and searches name genres only by id.
    #[serde(default)]
    genre_ids: Vec<u32>,
}

impl Item {
    fn into_preview(self, ty: &str, imdb_id: String, logos: Vec<String>) -> MetaPreview {
        MetaPreview {
            id: imdb_id,
            ty: ty.into(),
            name: self.title.or(self.name).unwrap_or_default(),
            poster: self.poster_path.map(|p| format!("{IMG}/w342{p}")),
            background: self.backdrop_path.map(|p| format!("{IMG}/w1280{p}")),
            logo: logos.first().cloned(),
            logos,
            description: self.overview.filter(|o| !o.is_empty()),
            release_info: self.release_date.or(self.first_air_date).and_then(|d| d.get(..4).map(str::to_owned)),
            imdb_rating: self.vote_average.filter(|r| *r > 0.0).map(|r| format!("{r:.1}")),
            genres: self.genre_ids.iter().filter_map(|&g| genre_name(ty, g)).map(str::to_owned).collect(),
            certification: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TmdbArt {
    pub tmdb_id: u64,
    pub imdb_id: Option<String>,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub logos: Vec<String>,
    pub certification: Option<String>,
}

#[derive(Clone)]
struct Lookup {
    imdb_id: Option<String>,
    logos: Vec<String>,
    certification: Option<String>,
    poster: Option<String>,
    background: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A stand-in for TMDB on 127.0.0.1. `/movie/popular`: 3 pages of 20,
    /// page 2 repeating two titles of page 1 (lists drift as popularity
    /// moves), page 1 refused once with 429. Details: no IMDb id for multiples
    /// of 5, a 500 every time for 305; even ids have logos (a Spanish one
    /// listed before the English one), odd ids none; 601 has logos only in
    /// its own language, 602 seven square ones before a wide one (#454).
    async fn fake_tmdb() -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        tokio::spawn(async move {
            let refused = Arc::new(AtomicUsize::new(0));
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let (counter, refused) = (counter.clone(), refused.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]);
                    let target = head.split_whitespace().nth(1).unwrap_or("").to_owned();
                    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
                    let page: u64 = query
                        .split('&')
                        .find_map(|kv| kv.strip_prefix("page="))
                        .and_then(|p| p.parse().ok())
                        .unwrap_or(1);
                    counter.fetch_add(1, Ordering::SeqCst);
                    let (status, body) = if path == "/search/movie" {
                        // A year narrows the search to one of its three films.
                        let ids: &[u64] = if query.contains("year=2001") { &[401] } else { &[401, 402, 403] };
                        let results: Vec<Value> =
                            ids.iter().map(|id| json!({ "id": id, "title": format!("T{id}") })).collect();
                        ("200 OK", json!({ "results": results }).to_string())
                    } else if path == "/movie/popular" {
                        if page == 1 && refused.fetch_add(1, Ordering::SeqCst) == 0 {
                            ("429 Too Many Requests", String::new())
                        } else {
                            let mut ids: Vec<u64> = (0..20).map(|i| page * 100 + i).collect();
                            if page == 2 {
                                ids[0] = 101;
                                ids[1] = 102;
                            }
                            let results: Vec<Value> =
                                ids.iter().map(|id| json!({ "id": id, "title": format!("T{id}") })).collect();
                            ("200 OK", json!({ "results": results, "total_pages": 3 }).to_string())
                        }
                    } else if path == "/discover/movie" {
                        // Answers only when asked within a US certification (a profile's age limit).
                        if query.contains("certification_country=US") && query.contains("certification.lte=PG-13") {
                            let results = json!([{ "id": 701, "title": "T701" }, { "id": 702, "title": "T702" }]);
                            ("200 OK", json!({ "results": results, "total_pages": 1 }).to_string())
                        } else {
                            ("404 Not Found", String::new())
                        }
                    } else if path == "/person/77" {
                        ("200 OK", fake_person(query).to_string())
                    } else if path == "/movie/601/images" {
                        // Asked for in the original language only.
                        assert!(query.contains("include_image_language=zh"), "{query}");
                        let logos = json!([{ "iso_639_1": "zh", "file_path": "/zh601.png", "aspect_ratio": 3.0 }]);
                        ("200 OK", json!({ "logos": logos }).to_string())
                    } else if let Some(id) = path.strip_prefix("/movie/").and_then(|id| id.parse::<u64>().ok()) {
                        assert!(query.contains("append_to_response=external_ids%2Cimages"), "{query}");
                        assert!(query.contains("release_dates"), "{query}");
                        assert!(query.contains("include_image_language=en%2Cnull"), "{query}");
                        let imdb = if id % 5 == 0 { Value::Null } else { json!(format!("tt{id}")) };
                        let square = |n: u64| json!({ "iso_639_1": "en", "file_path": format!("/sq{n}.png"), "aspect_ratio": 1.06 });
                        let (logos, original) = match id {
                            // Logos only in the title's own language, which "en,null" doesn't bring (#454).
                            601 => (json!([]), "zh"),
                            // Seven square English logos listed before the one wide one (#454).
                            602 => {
                                let mut l: Vec<Value> = (0..7).map(square).collect();
                                l.push(json!({ "iso_639_1": "en", "file_path": "/wide.png", "aspect_ratio": 2.19 }));
                                l.push(json!({ "iso_639_1": null, "file_path": "/plain.png", "aspect_ratio": 2.0 }));
                                (json!(l), "ja")
                            }
                            id if id % 2 == 0 => (
                                json!([
                                    { "iso_639_1": "es", "file_path": format!("/es{id}.png") },
                                    { "iso_639_1": "en", "file_path": format!("/en{id}.png") },
                                ]),
                                "en",
                            ),
                            _ => (json!([]), "en"),
                        };
                        match id {
                            305 => ("500 Internal Server Error", String::new()),
                            id => (
                                "200 OK",
                                json!({
                                    "id": id,
                                    "original_language": original,
                                    "external_ids": { "imdb_id": imdb },
                                    "images": { "logos": logos },
                                    // A rating in Germany and the US for 101; the US only for the rest.
                                    "release_dates": { "results": [
                                        { "iso_3166_1": "DE", "release_dates": if id == 101 {
                                            json!([{ "certification": "", "type": 1 }, { "certification": "12", "type": 3 }])
                                        } else { json!([]) } },
                                        { "iso_3166_1": "US", "release_dates": [{ "certification": "PG-13", "type": 3 }] },
                                    ] },
                                })
                                .to_string(),
                            ),
                        }
                    } else {
                        ("404 Not Found", String::new())
                    };
                    let answer = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nRetry-After: 0\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(answer.as_bytes()).await;
                });
            }
        });
        (base, hits)
    }

    /// A made-up person: three films acted in (101 the most voted on, 100 without an IMDb id), a talk show
    /// and a film as themselves, which their page leaves out, and two films directed, one also acted in.
    fn fake_person(query: &str) -> Value {
        assert!(query.contains("append_to_response=combined_credits"), "{query}");
        let film = |id: u64, votes: u64, character: &str| json!({ "id": id, "media_type": "movie", "title": format!("T{id}"), "vote_count": votes, "character": character });
        json!({
            "id": 77,
            "name": "Ada Brennan",
            "biography": "  An actor and director, made up for tests.  ",
            "birthday": "1970-01-01",
            "deathday": null,
            "place_of_birth": "Example Town",
            "known_for_department": "Acting",
            "profile_path": "/ada.jpg",
            "combined_credits": {
                "cast": [
                    film(102, 40, "Nora"),
                    film(101, 900, "Clara"),
                    film(100, 5000, "Mira"),
                    film(103, 9000, "Self"),
                    { "id": 9, "media_type": "tv", "name": "Late Talk", "vote_count": 99999, "genre_ids": [10767], "character": "Guest" },
                    film(102, 40, "Nora (voice)"),
                ],
                "crew": [
                    { "id": 104, "media_type": "movie", "title": "T104", "vote_count": 10, "job": "Director" },
                    { "id": 101, "media_type": "movie", "title": "T101", "vote_count": 900, "job": "Director" },
                    { "id": 106, "media_type": "movie", "title": "T106", "vote_count": 1, "job": "Producer" },
                ],
            },
        })
    }

    #[tokio::test]
    async fn a_person_page_lists_roles_and_directing_most_voted_first() {
        let (api, hits) = fake_tmdb().await;
        let tmdb = local(api);
        let before = hits.load(Ordering::SeqCst);
        let page = tmdb.person(77).await.unwrap();
        // The person, then one lookup per title kept (101, 102, 100, 104): 101 is in both lists, asked for once.
        assert_eq!(hits.load(Ordering::SeqCst) - before, 5);
        assert_eq!(page.name, "Ada Brennan");
        assert_eq!(page.biography.as_deref(), Some("An actor and director, made up for tests."));
        assert_eq!(page.photo.as_deref(), Some("https://image.tmdb.org/t/p/w342/ada.jpg"));
        assert_eq!((page.born.as_deref(), page.died), (Some("1970-01-01"), None));
        assert_eq!(page.known_for.as_deref(), Some("Acting"));
        let ids = |list: &[MetaPreview]| list.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        // 100 has no IMDb id; 103 is themselves, the talk show an appearance; 102 once.
        assert_eq!(ids(&page.acting), ["tt101", "tt102"]);
        assert_eq!(ids(&page.directing), ["tt101", "tt104"]);
        assert_eq!(page.acting[1].logo.as_deref(), Some("https://image.tmdb.org/t/p/w500/en102.png"));
        // Without a TMDB person of that id, it's not found.
        assert!(matches!(tmdb.person(78).await, Err(IndexError::NotFound)));
    }

    #[test]
    fn details_name_people_by_id_and_list_extras() {
        let d = json!({
            "id": 1,
            "title": "Made Up Film",
            "credits": {
                "cast": [{ "id": 77, "name": "Ada Brennan", "character": "Nora" }],
                "crew": [{ "id": 78, "name": "Ines Marchetti", "job": "Director" }],
            },
            "videos": { "results": [
                { "site": "YouTube", "key": "main", "type": "Trailer", "official": true, "name": "Trailer" },
                { "site": "YouTube", "key": "making", "type": "Featurette", "official": true, "name": "Making Of" },
            ]},
        });
        let meta = detail_to_meta("movie", "tt0000001", &d, Vec::new(), Vec::new());
        assert_eq!(meta.people[0].tmdb_id, Some(77));
        assert_eq!(meta.crew[0].tmdb_id, Some(78));
        assert_eq!(meta.trailer_yt_id.as_deref(), Some("main"));
        assert_eq!(meta.extras.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["making"]);
    }

    fn local(api: String) -> Tmdb {
        Tmdb { api, ..Tmdb::new("0123456789abcdef0123456789abcdef".into(), None) }
    }

    #[tokio::test]
    async fn pages_by_titles_kept_without_repeats() {
        let (api, _) = fake_tmdb().await;
        let tmdb = local(api);
        let ids = |list: Vec<MetaPreview>| list.into_iter().map(|m| m.id).collect::<Vec<_>>();

        let first = ids(tmdb.catalog("movie", "popular", 0, None).await.unwrap());
        assert_eq!(first.len(), PAGE_SIZE as usize);
        // Page 1 keeps 16 (no id for 100, 105, 110, 115); the rest come from page 2.
        assert_eq!(first[..3], ["tt101", "tt102", "tt103"]);
        assert_eq!(first[16..], ["tt202", "tt203", "tt204", "tt206"]);
        let page = tmdb.catalog("movie", "popular", 0, None).await.unwrap();
        // The row carries each title's English logo, as its page would, and none where TMDB has none.
        assert_eq!(page[1].logo.as_deref(), Some("https://image.tmdb.org/t/p/w500/en102.png"));
        assert_eq!(page[2].logo, None);
        // And all its logos, English first, for the app to choose from by contrast (#215).
        assert_eq!(
            page[1].logos,
            ["https://image.tmdb.org/t/p/w500/en102.png", "https://image.tmdb.org/t/p/w500/es102.png"]
        );
        assert!(page[2].logos.is_empty());

        let second = ids(tmdb.catalog("movie", "popular", 20, None).await.unwrap());
        assert_eq!(second[0], "tt207");
        assert!(second.iter().all(|id| !first.contains(id)), "skip=20 repeats a title");
        // Asking again gives the same slice, from the run already read.
        assert_eq!(ids(tmdb.catalog("movie", "popular", 0, None).await.unwrap()), first);
    }

    #[tokio::test]
    async fn wide_logos_first_and_the_original_language_when_none_else() {
        let (api, hits) = fake_tmdb().await;
        let tmdb = local(api);
        let img = |p: &str| format!("https://image.tmdb.org/t/p/w500{p}");
        // The wide English logo leads, then the square ones, then the language-free one; six kept (#454).
        let found = tmdb.lookup("movie", 602).await.unwrap();
        assert_eq!(found.logos[0], img("/wide.png"));
        assert_eq!(found.logos[1..], (0..5).map(|n| img(&format!("/sq{n}.png"))).collect::<Vec<_>>()[..]);
        // A title with logos only in its own language gets those, by a second request.
        let before = hits.load(Ordering::SeqCst);
        assert_eq!(tmdb.lookup("movie", 601).await.unwrap().logos, [img("/zh601.png")]);
        assert_eq!(hits.load(Ordering::SeqCst) - before, 2);
        // An English title with none asks nothing more.
        let before = hits.load(Ordering::SeqCst);
        assert!(tmdb.lookup("movie", 101).await.unwrap().logos.is_empty());
        assert_eq!(hits.load(Ordering::SeqCst) - before, 1);
    }

    #[tokio::test]
    async fn a_failed_lookup_fails_the_page_and_keeps_the_run() {
        let (api, hits) = fake_tmdb().await;
        let tmdb = local(api);
        // Pages 1 and 2 keep 31 titles; page 3 holds 305, which never resolves.
        let err = tmdb.catalog("movie", "popular", 40, None).await.unwrap_err();
        assert!(
            matches!(err, IndexError::Upstream(ref m) if !m.contains("api_key") && !m.contains("0123456789abcdef")),
            "{err}"
        );
        // Titles already read past `skip` come back as a short page, never a thinned one.
        assert_eq!(tmdb.catalog("movie", "popular", 20, None).await.unwrap().len(), 11);
        let before = hits.load(Ordering::SeqCst);
        assert_eq!(tmdb.catalog("movie", "popular", 0, None).await.unwrap().len(), PAGE_SIZE as usize);
        assert_eq!(hits.load(Ordering::SeqCst), before, "a page already read was asked for again");
    }

    #[tokio::test]
    async fn a_tmdb_id_gives_its_imdb_id() {
        let (api, hits) = fake_tmdb().await;
        let tmdb = local(api);
        assert_eq!(tmdb.imdb_of("movie", 101).await.unwrap().as_deref(), Some("tt101"));
        // TMDB lists none for this one.
        assert_eq!(tmdb.imdb_of("movie", 100).await.unwrap(), None);
        let before = hits.load(Ordering::SeqCst);
        tmdb.imdb_of("movie", 101).await.unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), before, "a title already looked up was asked for again");
    }

    #[tokio::test]
    async fn a_search_can_be_narrowed_to_a_year() {
        let (api, _) = fake_tmdb().await;
        let tmdb = local(api);
        let ids = |list: Vec<MetaPreview>| list.into_iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids(tmdb.search("movie", "t", Some(2001)).await.unwrap()), ["tt401"]);
        assert_eq!(ids(tmdb.search("movie", "t", None).await.unwrap()), ["tt401", "tt402", "tt403"]);
    }

    #[test]
    fn waits_as_asked_within_bounds() {
        let h = |v: &str| reqwest::header::HeaderValue::from_str(v).unwrap();
        assert_eq!(retry_wait(Some(&h("3")), 1), Duration::from_secs(3));
        assert_eq!(retry_wait(Some(&h("120")), 1), MAX_WAIT);
        assert_eq!(retry_wait(Some(&h("Wed, 21 Oct 2015 07:28:00 GMT")), 2), Duration::from_secs(2));
        assert_eq!(retry_wait(None, 1), Duration::from_secs(1));
        assert_eq!(retry_wait(None, 3), Duration::from_secs(4));
    }

    #[test]
    fn rotating_shelves_start_on_todays_page() {
        let (path, query, first) = list_request("series", "gems", Some("Drama")).unwrap();
        assert_eq!(path, "/discover/tv");
        assert_eq!(first as u64, 1 + curate::today() % 4);
        assert!(query.contains(&("with_genres".into(), "18".into())));
        // Search results name genres by id only; animation must come through as a name.
        assert_eq!(genre_name("series", 16), Some("Animation"));
        assert_eq!(genre_name("movie", 16), Some("Animation"));
        assert_eq!(genre_name("series", 10759), Some("Action"));
        assert_eq!(genre_name("movie", 878), Some("Sci-Fi"));
        assert_eq!(genre_name("movie", 1), None);
        assert!(matches!(list_request("movie", "popular", Some("Nope")), Err(IndexError::NotFound)));
        assert_eq!(list_request("movie", "trending", None).unwrap().0, "/trending/movie/week");
    }

    #[test]
    fn picks_official_trailer_then_trailer_then_teaser() {
        let v = |key: &str, ty: &str, official: bool| json!({ "site": "YouTube", "key": key, "type": ty, "official": official });
        let vids = [
            v("clip", "Clip", true),
            v("teaser", "Teaser", true),
            v("fan", "Trailer", false),
            v("real", "Trailer", true),
        ];
        assert_eq!(pick_trailer(&vids).as_deref(), Some("real"));
        assert_eq!(pick_trailer(&vids[..3]).as_deref(), Some("fan"));
        assert_eq!(pick_trailer(&vids[..2]).as_deref(), Some("teaser"));
        assert_eq!(pick_trailer(&vids[..1]), None);
        let vimeo = json!({ "site": "Vimeo", "key": "x", "type": "Trailer", "official": true });
        assert_eq!(pick_trailer(&[vimeo]), None);
    }

    #[test]
    fn a_search_result_names_its_genres() {
        let item: Item =
            serde_json::from_value(json!({"id": 1, "name": "Made Up Toon", "genre_ids": [16, 10759, 1]})).unwrap();
        let preview = item.into_preview("series", "tt0000001".into(), Vec::new());
        assert_eq!(preview.genres, ["Animation", "Action"]);
    }

    #[test]
    fn details_say_the_language_it_was_made_in() {
        let d = json!({"id": 1, "name": "Made Up Toon", "original_language": "ja"});
        assert_eq!(
            detail_to_meta("series", "tt0000001", &d, Vec::new(), Vec::new()).details.original_language.as_deref(),
            Some("ja")
        );
        let d = json!({"id": 1, "name": "Made Up Toon", "original_language": ""});
        assert_eq!(detail_to_meta("series", "tt0000001", &d, Vec::new(), Vec::new()).details.original_language, None);
    }

    #[test]
    fn details_keep_original_title_for_movies_and_series() {
        let show = json!({"id": 1, "name": "Port d'Argent", "original_name": "Silver Harbor"});
        assert_eq!(
            detail_to_meta("series", "tt0000001", &show, Vec::new(), Vec::new()).details.original_title.as_deref(),
            Some("Silver Harbor")
        );
        let film = json!({"id": 2, "title": "La Côte de Verre", "original_title": "Glass Coast"});
        assert_eq!(
            detail_to_meta("movie", "tt0000002", &film, Vec::new(), Vec::new()).details.original_title.as_deref(),
            Some("Glass Coast")
        );
    }

    #[tokio::test]
    async fn list_results_carry_their_age_rating_from_the_same_request() {
        let (api, hits) = fake_tmdb().await;
        let us = local(api.clone());
        let page = us.catalog("movie", "popular", 0, None).await.unwrap();
        assert_eq!(page[0].certification.as_deref(), Some("PG-13"));
        // A German metadata language shows the German rating where there is one, else the US one.
        let de = Tmdb { api, ..Tmdb::new("0123456789abcdef0123456789abcdef".into(), Some("de-DE".into())) };
        let before = hits.load(Ordering::SeqCst);
        let page = de.catalog("movie", "popular", 0, None).await.unwrap();
        assert_eq!(page[0].id, "tt101");
        assert_eq!(page[0].certification.as_deref(), Some("12"));
        assert_eq!(page[1].certification.as_deref(), Some("PG-13"));
        // One list request (after a refused one) and one details request per title: no extra request for ratings.
        assert!(hits.load(Ordering::SeqCst) - before <= 2 + 20 + 20, "ratings cost requests of their own");
    }

    #[tokio::test]
    async fn a_discover_film_list_can_be_kept_within_a_certification() {
        let (api, _) = fake_tmdb().await;
        let tmdb = local(api);
        let ids = |list: Vec<MetaPreview>| list.into_iter().map(|m| m.id).collect::<Vec<_>>();
        let bound = Some(("US", "PG-13"));
        assert_eq!(
            ids(tmdb.catalog_within("movie", "popular", 0, Some("Drama"), bound).await.unwrap()),
            ["tt701", "tt702"]
        );
        // Without the bound the same list is another run (the fake refuses it).
        assert!(tmdb.catalog("movie", "popular", 0, Some("Drama")).await.is_err());
        // Lists that aren't TMDB's discover ignore it.
        assert!(tmdb.catalog_within("movie", "popular", 0, None, bound).await.is_ok());
    }

    #[test]
    fn the_rating_region_follows_the_metadata_language() {
        assert_eq!(region_of("de-DE"), "DE");
        assert_eq!(region_of("pt-br"), "BR");
        assert_eq!(region_of("en"), "US");
        let series = json!({ "content_ratings": { "results": [
            { "iso_3166_1": "US", "rating": "TV-14" },
            { "iso_3166_1": "NL", "rating": "" },
        ] } });
        assert_eq!(pick_certification("series", &series, "NL").as_deref(), Some("TV-14"));
        assert_eq!(pick_certification("series", &series, "US").as_deref(), Some("TV-14"));
        assert_eq!(pick_certification("series", &json!({}), "US"), None);
        assert_eq!(pick_certification("movie", &series, "US"), None);
    }
}
