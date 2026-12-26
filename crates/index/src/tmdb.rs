//! Primary source: TMDB, normalised to IMDb-keyed addon types.
//!
//! TMDB list endpoints don't include IMDb ids or logos, so each result is
//! resolved by one details request carrying both (`external_ids` and `images`
//! appended), a few at a time. Answers are cached for a day, so only the first
//! view of a catalog pays for it. A catalog is one list
//! read on page by page as `skip` grows ([`Run`]), so titles left out for
//! lacking an IMDb id or repeated by a drifting list never shift later pages.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant};

use futures::stream::{self, StreamExt, TryStreamExt};
use polar_addon::{CollectionInfo, Meta, MetaDetails, MetaPreview, Person, Video};
use serde::{Deserialize, Deserializer};
use tokio::sync::{Mutex, Semaphore};

use crate::cache::{jittered, SingleFlight, TtlCache};
use crate::{curate, is_valid_imdb_id, IndexError, Result, MAX_SKIP, PAGE_SIZE};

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
/// Cap on TMDB JSON response body size (16 MiB, matching `polar_addon::JSON_MAX`).
const MAX_BODY_BYTES: usize = 16 << 20;
/// Short TTL for negative (`404 NotFound`) cache entries so unmapped/deleted IDs don't hammer TMDB.
const NEGATIVE_TTL: Duration = Duration::from_secs(15 * 60);

pub struct Tmdb {
    http: reqwest::Client,
    /// [`API`], or a local stand-in in tests.
    api: String,
    key: String,
    language: String,
    /// Precomputed region extracted from `language` (`de-DE` → `DE`, else `US`).
    region: String,
    limit: Semaphore,
    /// Monotonic epoch + shared cooldown timestamp (ms since `epoch`) set on HTTP 429 so all
    /// concurrent permits pause together instead of cascading 429s.
    epoch: Instant,
    cooldown_until_ms: AtomicU64,
    /// Per TMDB id: its IMDb id (none: left out of lists) and title logo; outer `None` = negative 404 cache.
    lookups: TtlCache<(char, u64), Option<Arc<Lookup>>>,
    /// Single-flight deduplication for concurrent `lookup()` calls on overlapping titles across Home catalogs.
    lookup_sf: SingleFlight<(char, u64), Option<Arc<Lookup>>>,
    /// Reverse index (`(kind, imdb_id)` → `Some(tmdb_id)` or `None` negative cache).
    imdb_ids: TtlCache<(char, String), Option<u64>>,
    /// Single-flight deduplication for concurrent `/find/{imdb_id}` calls (`meta` + `recommend` + `episode_orders`).
    find_sf: SingleFlight<(char, String), Option<u64>>,
    /// One growing list per catalog (type, id, genre), with separate read snapshot & page-fetch lock
    /// so reads of already-fetched pages (`skip=0`) never block behind a page-2 network fetch.
    runs: TtlCache<String, Arc<Run>>,
    /// Per TMDB id: details with keywords and credits, for "more like this" (`recs.rs`).
    details: TtlCache<(char, u64), Arc<recs::Detail>>,
    detail_sf: SingleFlight<(char, u64), Arc<recs::Detail>>,
    /// Per keyword id: how many titles carry it and the most voted on of them.
    keyword_lists: TtlCache<(char, u64), Arc<recs::KeywordList>>,
    keyword_sf: SingleFlight<(char, u64), Arc<recs::KeywordList>>,
    /// Per person id: what they created, directed or produced.
    work: TtlCache<(char, u64), Arc<recs::Work>>,
    work_sf: SingleFlight<(char, u64), Arc<recs::Work>>,
    /// Per kind and set of genres: the most voted-on titles with all of them.
    genre_lists: TtlCache<String, Arc<Vec<Item>>>,
    genre_sf: SingleFlight<String, Arc<Vec<Item>>>,
    /// Optional on-device Smart Search index used for zero-network `imdb_id <-> tmdb_id` crosswalks.
    smart_search: Option<crate::SmartSearch>,
}

type Query = Vec<(String, String)>;

struct RunSnapshot {
    items: Vec<MetaPreview>,
    done: bool,
}

struct RunFetcher {
    path: String,
    query: Query,
    next_page: u32,
    seen: HashSet<String>,
}

/// A catalog read page by page. Titles without an IMDb id are left out, so a
/// TMDB page gives 20 or fewer; `skip` counts the titles kept, not pages.
struct Run {
    snapshot: RwLock<RunSnapshot>,
    fetch: Mutex<RunFetcher>,
}

impl Tmdb {
    #[cfg(test)]
    pub fn new(key: String, language: Option<String>) -> Self {
        Self::with_client(key, language, polar_addon::shared_http_client())
    }

    pub fn with_client(key: String, language: Option<String>, http: reqwest::Client) -> Self {
        let language = language.unwrap_or_else(|| "en-US".into());
        let region = region_of(&language);
        let day = Duration::from_secs(24 * 60 * 60);
        Self {
            http,
            api: API.to_owned(),
            key: key.trim().to_owned(),
            language,
            region,
            limit: Semaphore::new(IN_FLIGHT),
            epoch: Instant::now(),
            cooldown_until_ms: AtomicU64::new(0),
            lookups: TtlCache::new(day, 20_000),
            lookup_sf: SingleFlight::new(),
            imdb_ids: TtlCache::new(day, 20_000),
            find_sf: SingleFlight::new(),
            runs: TtlCache::new(Duration::from_secs(60 * 60), 256),
            details: TtlCache::new(day, 4_000),
            detail_sf: SingleFlight::new(),
            keyword_lists: TtlCache::new(day, 2_000),
            keyword_sf: SingleFlight::new(),
            work: TtlCache::new(day, 500),
            work_sf: SingleFlight::new(),
            genre_lists: TtlCache::new(day, 200),
            genre_sf: SingleFlight::new(),
            smart_search: None,
        }
    }

    pub fn set_smart_search(&mut self, smart_search: crate::SmartSearch) {
        self.smart_search = Some(smart_search);
    }

    #[inline]
    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    /// One TMDB request: at most [`IN_FLIGHT`] at a time, shared 429 cooldown across all permits,
    /// jittered retry backoff on 429/5xx, single retry on transient transport errors, and 16 MiB
    /// body cap. Errors never carry the URL, which holds a v3 key.
    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let url = format!("{}{path}", self.api);
        let is_bearer = self.key.starts_with("eyJ");
        let mut attempt = 0;
        loop {
            attempt += 1;
            let until = self.cooldown_until_ms.load(Ordering::Relaxed);
            let now = self.now_ms();
            if until > now {
                tokio::time::sleep(Duration::from_millis(until - now)).await;
            }
            let send_res = {
                let _permit = self.limit.acquire().await.map_err(|_| IndexError::Upstream("closed".into()))?;
                let mut req = self.http.get(&url).query(&[("language", self.language.as_str())]).query(query);
                // v4 read tokens are JWTs; v3 keys are 32 hex chars.
                req = if is_bearer { req.bearer_auth(&self.key) } else { req.query(&[("api_key", self.key.as_str())]) };
                req.send().await
            };
            let res = match send_res {
                Ok(r) => r,
                Err(e) if attempt < 2 && (e.is_connect() || e.is_timeout() || e.is_body()) => {
                    tokio::time::sleep(jittered(Duration::from_millis(300))).await;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let status = res.status();
            if status == reqwest::StatusCode::NOT_FOUND {
                return Err(IndexError::NotFound);
            }
            if (status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error()) && attempt < TRIES {
                let base_wait = retry_wait(res.headers().get(reqwest::header::RETRY_AFTER), attempt);
                let wait = if base_wait.is_zero() { Duration::ZERO } else { jittered(base_wait).min(MAX_WAIT) };
                if status == reqwest::StatusCode::TOO_MANY_REQUESTS && !wait.is_zero() {
                    let target = self.now_ms().saturating_add(wait.as_millis() as u64);
                    self.cooldown_until_ms.fetch_max(target, Ordering::Relaxed);
                }
                if !wait.is_zero() {
                    tokio::time::sleep(wait).await;
                }
                continue;
            }
            let mut res = res.error_for_status()?;
            if let Some(len) = res.content_length() {
                if len > MAX_BODY_BYTES as u64 {
                    return Err(IndexError::Upstream(format!("response too large ({len} bytes)")));
                }
            }
            let mut body = Vec::with_capacity(res.content_length().unwrap_or(0).min(MAX_BODY_BYTES as u64) as usize);
            while let Some(chunk) = res.chunk().await? {
                if body.len() + chunk.len() > MAX_BODY_BYTES {
                    return Err(IndexError::Upstream("response exceeded 16 MiB cap".into()));
                }
                body.extend_from_slice(&chunk);
            }
            return serde_json::from_slice(&body).map_err(|e| IndexError::Upstream(format!("json decode: {e}")));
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
        if skip > MAX_SKIP {
            return Ok(Vec::new());
        }
        let Some(want) = skip.checked_add(PAGE_SIZE).and_then(|v| usize::try_from(v).ok()) else {
            return Ok(Vec::new());
        };
        let run = self.runs.get_or_insert_with(key, || {
            Arc::new(Run {
                snapshot: RwLock::new(RunSnapshot { items: Vec::new(), done: false }),
                fetch: Mutex::new(RunFetcher { path, query, next_page: first_page, seen: HashSet::new() }),
            })
        });
        // Fast path: serve already-fetched pages under a shared read lock without blocking on
        // an in-progress fetch for a deeper page (`skip=20` never stalls `skip=0`!).
        {
            let snap = run.snapshot.read().unwrap_or_else(PoisonError::into_inner);
            if snap.items.len() >= want || snap.done {
                return Ok(snap.items.iter().skip(skip as usize).take(PAGE_SIZE as usize).cloned().collect());
            }
        }
        // Slow path: serialize page-advancement only.
        let mut fetcher = run.fetch.lock().await;
        loop {
            let current_len = {
                let snap = run.snapshot.read().unwrap_or_else(PoisonError::into_inner);
                if snap.items.len() >= want || snap.done {
                    return Ok(snap.items.iter().skip(skip as usize).take(PAGE_SIZE as usize).cloned().collect());
                }
                snap.items.len()
            };
            let page = fetcher.next_page.to_string();
            let mut q: Vec<(&str, &str)> = fetcher.query.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            q.push(("page", &page));
            // A failed page (or lookup in it) leaves the run where it was. What
            // is already read past `skip` is still handed out: a short page,
            // and the next ask (`skip` = titles so far) tries the page again.
            let fetched = match self.get::<Paged>(&fetcher.path, &q).await {
                Ok(list) => {
                    let last = list.results.is_empty() || fetcher.next_page >= list.total_pages.min(LAST_PAGE);
                    self.previews(ty, list.results).await.map(|p| (p, last))
                }
                Err(e) => Err(e),
            };
            let (previews, last) = match fetched {
                Ok(page) => page,
                Err(_) if current_len > skip as usize => break,
                Err(e) => return Err(e),
            };
            let mut fresh = Vec::with_capacity(previews.len());
            for p in previews {
                if fetcher.seen.insert(p.id.clone()) {
                    fresh.push(p);
                }
            }
            fetcher.next_page += 1;
            let mut snap = run.snapshot.write().unwrap_or_else(PoisonError::into_inner);
            snap.items.extend(fresh);
            snap.done = last;
        }
        let snap = run.snapshot.read().unwrap_or_else(PoisonError::into_inner);
        Ok(snap.items.iter().skip(skip as usize).take(PAGE_SIZE as usize).cloned().collect())
    }

    /// Films in a TMDB collection / franchise (`/collection/{id}`), in release order.
    pub async fn collection(&self, id: u64) -> Result<Vec<MetaPreview>> {
        let mut col: Collection = self.get(&format!("/collection/{id}"), &[]).await?;
        col.parts.sort_by(|a, b| {
            let da = a.release_date.as_deref().filter(|s| !s.is_empty()).unwrap_or("9999-99-99");
            let db = b.release_date.as_deref().filter(|s| !s.is_empty()).unwrap_or("9999-99-99");
            da.cmp(db)
        });
        Ok(curate::dedupe(self.previews("movie", col.parts).await?))
    }

    async fn find(&self, ty: &str, imdb_id: &str) -> Result<u64> {
        if !is_valid_imdb_id(imdb_id) {
            return Err(IndexError::UnsupportedId(imdb_id.into()));
        }
        let key = (ty.chars().next().unwrap_or('m'), imdb_id.to_owned());
        if let Some(hit) = self.imdb_ids.get(&key) {
            return hit.ok_or(IndexError::NotFound);
        }
        if let Some(ss) = &self.smart_search {
            if let Some(id) = ss.tmdb_id_for_imdb(ty, imdb_id).await {
                self.imdb_ids.insert(key, Some(id));
                return Ok(id);
            }
        }
        let res = self
            .find_sf
            .run(key.clone(), || async {
                if let Some(hit) = self.imdb_ids.get(&key) {
                    return Ok::<Option<u64>, IndexError>(hit);
                }
                let id = match self
                    .get::<FindResponse>(&format!("/find/{imdb_id}"), &[("external_source", "imdb_id")])
                    .await
                {
                    Ok(found) => {
                        if ty == "series" {
                            found.tv_results.first().map(|r| r.id)
                        } else {
                            found.movie_results.first().map(|r| r.id)
                        }
                    }
                    Err(IndexError::NotFound) => None,
                    Err(e) => return Err(e),
                };
                match id {
                    Some(id) => {
                        self.imdb_ids.insert(key.clone(), Some(id));
                        Ok(Some(id))
                    }
                    None => {
                        self.imdb_ids.insert_with_ttl(key.clone(), None, NEGATIVE_TTL);
                        Ok(None)
                    }
                }
            })
            .await?;
        res.ok_or(IndexError::NotFound)
    }

    /// A search, narrowed to titles released in `year` (any region's release
    /// for films) when one is given. Tolerates individual tail lookup failures
    /// so one flaky/rate-limited item out of 20 never wipes out valid hits.
    pub async fn search(&self, ty: &str, query: &str, year: Option<u16>) -> Result<Vec<MetaPreview>> {
        let path = format!("/search/{}", tmdb_kind(ty));
        let year = year.map(|y| y.to_string());
        let mut params = vec![("query", query)];
        if let Some(y) = &year {
            params.push((if ty == "series" { "first_air_date_year" } else { "year" }, y));
        }
        let list: Paged = self.get(&path, &params).await?;
        self.search_previews(ty, list.results).await
    }

    /// Tolerant variant of [`Tmdb::previews`] for live search: skips individual lookup errors
    /// (falling back to the local Smart Search TMDB→IMDb crosswalk when available) and only fails
    /// the search if every non-404 lookup failed while producing zero results.
    async fn search_previews(&self, ty: &str, items: Vec<Item>) -> Result<Vec<MetaPreview>> {
        let targets: Vec<(u64, Option<String>)> =
            items.iter().map(|item| (item.id, item.original_language.clone())).collect();
        let outcomes: Vec<Result<Option<Arc<Lookup>>>> = stream::iter(targets)
            .map(|(id, lang)| async move {
                match self.lookup_with_lang(ty, id, lang.as_deref()).await {
                    Ok(l) => Ok(Some(l)),
                    Err(IndexError::NotFound) => Ok(None),
                    Err(e) => Err(e),
                }
            })
            .buffered(IN_FLIGHT)
            .collect()
            .await;

        let mut out = Vec::with_capacity(items.len());
        let mut first_err: Option<IndexError> = None;
        for (item, res) in items.into_iter().zip(outcomes) {
            match res {
                Ok(Some(found)) => {
                    if let Some(imdb_id) = found.imdb_id.clone() {
                        let mut preview = item.into_preview(ty, imdb_id, found.logos.clone());
                        preview.certification = found.certification.clone();
                        out.push(preview);
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!("tmdb search lookup failed for {ty}/{}: {e}", item.id);
                    if let Some(ss) = &self.smart_search {
                        if let Some(local_imdb) = ss.imdb_id_for_tmdb(ty, item.id).await {
                            out.push(item.into_preview(ty, local_imdb, Vec::new()));
                            continue;
                        }
                    }
                    first_err.get_or_insert(e);
                }
            }
        }
        if out.is_empty() {
            if let Some(e) = first_err {
                return Err(e);
            }
        }
        Ok(out)
    }

    /// List results with their IMDb ids and logos; titles TMDB has no IMDb id
    /// for are left out. Any lookup that fails fails the whole list, so a
    /// thinned list is never cached.
    async fn previews(&self, ty: &str, items: Vec<Item>) -> Result<Vec<MetaPreview>> {
        // Pass each item's `original_language` so non-English titles fetch their original-language
        // logos in the first request instead of paying a second sequential `/images` RTT.
        let targets: Vec<(u64, Option<String>)> =
            items.iter().map(|item| (item.id, item.original_language.clone())).collect();
        let found: Vec<Option<Arc<Lookup>>> = stream::iter(targets)
            .map(|(id, lang)| async move {
                match self.lookup_with_lang(ty, id, lang.as_deref()).await {
                    Ok(l) => Ok(Some(l)),
                    Err(IndexError::NotFound) => Ok(None),
                    Err(e) => Err(e),
                }
            })
            .buffered(IN_FLIGHT)
            .try_collect()
            .await?;
        Ok(items
            .into_iter()
            .zip(found)
            .filter_map(|(item, found)| {
                let found = found?;
                let mut preview = item.into_preview(ty, found.imdb_id.clone()?, found.logos.clone());
                preview.certification = found.certification.clone();
                Some(preview)
            })
            .collect())
    }

    /// A list result's IMDb id and logos, from one details request with only
    /// English and language-free images, as [`Tmdb::meta`] picks its logo.
    async fn lookup(&self, ty: &str, tmdb_id: u64) -> Result<Arc<Lookup>> {
        self.lookup_with_lang(ty, tmdb_id, None).await
    }

    /// Like [`Tmdb::lookup`], but when `orig_lang` is already known from the list response,
    /// includes it in `include_image_language=en,null,{orig_lang}` to eliminate a 2nd `/images` RTT.
    async fn lookup_with_lang(&self, ty: &str, tmdb_id: u64, orig_lang: Option<&str>) -> Result<Arc<Lookup>> {
        let key = (ty.chars().next().unwrap_or('m'), tmdb_id);
        if let Some(hit) = self.lookups.get(&key) {
            return hit.ok_or(IndexError::NotFound);
        }
        let (img_lang, requested_orig) = image_lang_param(orig_lang);
        let res = self
            .lookup_sf
            .run(key, || async {
                if let Some(hit) = self.lookups.get(&key) {
                    return Ok(hit);
                }
                match self
                    .get::<LookupPayload>(
                        &format!("/{}/{tmdb_id}", tmdb_kind(ty)),
                        &[("append_to_response", lookup_append(ty)), ("include_image_language", img_lang.as_str())],
                    )
                    .await
                {
                    Ok(d) => {
                        let logos = self
                            .logos_typed(
                                tmdb_kind(ty),
                                tmdb_id,
                                &d.images,
                                d.original_language.as_deref(),
                                requested_orig,
                            )
                            .await;
                        let found = Arc::new(Lookup {
                            imdb_id: d.external_ids.imdb_id.filter(|i| is_valid_imdb_id(i)),
                            logos,
                            certification: pick_certification_typed(
                                ty,
                                &d.content_ratings,
                                &d.release_dates,
                                &self.region,
                            ),
                            poster: non_empty(d.poster_path).map(|p| format!("{IMG}/w342{p}")),
                            background: non_empty(d.backdrop_path).map(|p| format!("{IMG}/w1280{p}")),
                        });
                        if let Some(imdb) = &found.imdb_id {
                            self.imdb_ids.insert((key.0, imdb.clone()), Some(tmdb_id));
                        }
                        self.lookups.insert(key, Some(found.clone()));
                        Ok(Some(found))
                    }
                    Err(IndexError::NotFound) => {
                        self.lookups.insert_with_ttl(key, None, NEGATIVE_TTL);
                        Ok(None)
                    }
                    Err(e) => Err(e),
                }
            })
            .await?;
        res.ok_or(IndexError::NotFound)
    }

    /// Cached 16:9 fanart, poster, transparent logos, IMDb id and certification for an anime title,
    /// resolved from either its TMDB id or its IMDb id (using the shared 24h `lookups` cache).
    pub async fn art_for(&self, ty: &str, tmdb_id: Option<u64>, imdb_id: Option<&str>) -> Option<TmdbArt> {
        let id = match tmdb_id {
            Some(id) => id,
            None => {
                let imdb = imdb_id.filter(|i| is_valid_imdb_id(i))?;
                self.find(ty, imdb).await.ok()?
            }
        };
        let found = self.lookup_with_lang(ty, id, Some("ja")).await.ok()?;
        Some(TmdbArt {
            tmdb_id: id,
            imdb_id: found.imdb_id.clone(),
            poster: found.poster.clone(),
            background: found.background.clone(),
            logo: found.logos.first().cloned(),
            logos: found.logos.clone(),
            certification: found.certification.clone(),
        })
    }

    pub async fn anime_discover(
        &self,
        shelf: &str,
        genre: Option<&str>,
        page: u32,
    ) -> Result<(Vec<MetaPreview>, bool)> {
        let (p, page_str) = (page.max(1), page.max(1).to_string());
        let (ty, genres, sort, min_votes) = if let Some(g) = genre.map(str::trim).filter(|g| !g.is_empty()) {
            let (genres, sort) = match g.to_ascii_lowercase().as_str() {
                "action" => ("16,10759", "popularity.desc"),
                "adventure" => ("16,10759", "vote_count.desc"),
                "comedy" => ("16,35", "popularity.desc"),
                "drama" => ("16,18", "popularity.desc"),
                "fantasy" => ("16,10765", "popularity.desc"),
                "sci-fi" => ("16,10765", "vote_count.desc"),
                "mystery" => ("16,9648", "popularity.desc"),
                _ => return Err(IndexError::NotFound),
            };
            ("series", genres, sort, Some("30"))
        } else {
            match shelf {
                "trending" => ("series", "16", "popularity.desc", Some("25")),
                "top" => ("series", "16", "vote_average.desc", Some("300")),
                "popular" => ("series", "16", "vote_count.desc", None),
                "movies" => ("movie", "16", "popularity.desc", Some("50")),
                _ => return Err(IndexError::NotFound),
            }
        };
        let mut params =
            vec![("with_genres", genres), ("with_original_language", "ja"), ("sort_by", sort), ("page", &page_str)];
        if let Some(votes) = min_votes {
            params.push(("vote_count.gte", votes));
        }
        let list: Paged = self.get(&format!("/discover/{}", tmdb_kind(ty)), &params).await?;
        let has_next = p < list.total_pages.min(LAST_PAGE) && !list.results.is_empty();
        Ok((self.previews(ty, list.results).await?, has_next))
    }

    /// The IMDb id of TMDB's title `tmdb_id`, if TMDB lists one ("Open in Polarity" from a TMDB
    /// page, #208). The same cached details request as list results.
    pub async fn imdb_of(&self, ty: &str, tmdb_id: u64) -> Result<Option<String>> {
        Ok(self.lookup(ty, tmdb_id).await?.imdb_id.clone())
    }

    pub async fn meta_with_episodes(&self, ty: &str, imdb_id: &str, fetch_episodes: bool) -> Result<Meta> {
        let tmdb_id = self.find(ty, imdb_id).await?;
        let kind = tmdb_kind(ty);
        let key = (ty.chars().next().unwrap_or('m'), tmdb_id);
        let cached_lookup = self.lookups.get(&key).flatten();

        // When `lookups` already holds logos + certification (e.g. user clicked a catalog card),
        // omit `images` and `content_ratings`/`release_dates` to shrink payload and avoid a 2nd `/images` call.
        let d: TitleDetailPayload = if cached_lookup.is_some() {
            let append = format!("credits,videos,{TITLE_NAMES}");
            self.get(&format!("/{kind}/{tmdb_id}"), &[("append_to_response", &append)]).await?
        } else {
            let append = format!("{},{TITLE_NAMES}", meta_append(ty));
            self.get(
                &format!("/{kind}/{tmdb_id}"),
                &[("append_to_response", &append), ("include_image_language", "en,null")],
            )
            .await?
        };

        let (videos, logos, certification) = if let Some(ref l) = cached_lookup {
            let videos = if ty == "series" && fetch_episodes {
                self.episodes(tmdb_id, imdb_id, &d.seasons).await?
            } else {
                Vec::new()
            };
            (videos, l.logos.clone(), l.certification.clone())
        } else {
            let (videos, logos) = if ty == "series" && fetch_episodes {
                let (v, l) = futures::join!(
                    self.episodes(tmdb_id, imdb_id, &d.seasons),
                    self.logos_typed(kind, tmdb_id, &d.images, d.original_language.as_deref(), None)
                );
                (v?, l)
            } else {
                (Vec::new(), self.logos_typed(kind, tmdb_id, &d.images, d.original_language.as_deref(), None).await)
            };
            let cert = pick_certification_typed(ty, &d.content_ratings, &d.release_dates, &self.region);
            // Populate `lookups` cache so subsequent catalog/art lookups skip TMDB.
            let lookup = Arc::new(Lookup {
                imdb_id: Some(imdb_id.to_owned()),
                logos: logos.clone(),
                certification: cert.clone(),
                poster: d.poster_path.as_deref().filter(|s| !s.is_empty()).map(|p| format!("{IMG}/w342{p}")),
                background: d.backdrop_path.as_deref().filter(|s| !s.is_empty()).map(|p| format!("{IMG}/w1280{p}")),
            });
            self.lookups.insert(key, Some(lookup));
            (videos, logos, cert)
        };

        let mut meta = detail_payload_to_meta(ty, imdb_id, d, videos, logos);
        meta.preview.certification = certification;
        Ok(meta)
    }

    /// Lightweight metadata projection (`MetaMask::Display` / `Overview`): skips per-season
    /// episode fan-out (and for `Display`, skips credits/videos/release_dates) so synced library
    /// hydration (`fillUntitled`) uses a single TMDB call instead of N+2 calls.
    pub async fn meta_projection(&self, ty: &str, imdb_id: &str, include_overview: bool) -> Result<Meta> {
        let tmdb_id = self.find(ty, imdb_id).await?;
        let kind = tmdb_kind(ty);
        let path = format!("/{kind}/{tmdb_id}");
        let d: TitleDetailPayload = if include_overview {
            self.get(&path, &[("append_to_response", meta_append(ty)), ("include_image_language", "en,null")]).await?
        } else {
            self.get(&path, &[]).await?
        };
        let logos = if include_overview {
            self.logos_typed(kind, tmdb_id, &d.images, d.original_language.as_deref(), None).await
        } else {
            Vec::new()
        };
        let cert = if include_overview {
            pick_certification_typed(ty, &d.content_ratings, &d.release_dates, &self.region)
        } else {
            None
        };
        let mut meta = detail_payload_to_meta(ty, imdb_id, d, Vec::new(), logos);
        meta.preview.certification = cert;
        Ok(meta)
    }

    /// The logos of a details answer (`pick_logos_typed`). When no English/language-free logo came
    /// back and the title's actual `original_language` was NOT already included via `requested_orig`,
    /// fetches logos in `original_language` by one fallback request.
    async fn logos_typed(
        &self,
        kind: &str,
        tmdb_id: u64,
        images: &ImagesPayload,
        original_language: Option<&str>,
        requested_orig: Option<&str>,
    ) -> Vec<String> {
        let found = pick_logos_typed(&images.logos);
        if !found.is_empty() {
            return found;
        }
        let Some(original) = original_language.filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("en")) else {
            return found;
        };
        if requested_orig.is_some_and(|r| original.eq_ignore_ascii_case(r)) {
            return found;
        }
        let res: Result<ImagesPayload> =
            self.get(&format!("/{kind}/{tmdb_id}/images"), &[("include_image_language", original)]).await;
        res.map(|i| pick_logos_typed(&i.logos)).unwrap_or_default()
    }

    /// All non-empty seasons: direct `/season/{n}` for single-season shows (avoids re-downloading
    /// root `/tv/{id}`), else 20 per request via `append_to_response=season/N,...` using a typed
    /// map visitor that skips root fields, episode `crew`, and `guest_stars`.
    async fn episodes(&self, tmdb_id: u64, imdb_id: &str, raw_seasons: &[SeasonSummary]) -> Result<Vec<Video>> {
        let seasons: Vec<u64> = raw_seasons
            .iter()
            .filter(|s| s.episode_count.is_none_or(|c| c > 0))
            .filter_map(|s| s.season_number)
            .collect();
        if seasons.is_empty() {
            return Ok(Vec::new());
        }
        let mut videos = Vec::new();
        if seasons.len() == 1 {
            let n = seasons[0];
            let s: SeasonPayload = self.get(&format!("/tv/{tmdb_id}/season/{n}"), &[]).await?;
            push_season_episodes(&mut videos, imdb_id, s.episodes);
            videos.sort_unstable_by_key(|v| (v.season, v.episode));
            return Ok(videos);
        }

        let requests = seasons.chunks(20).map(|chunk| {
            let append = chunk.iter().map(|n| format!("season/{n}")).collect::<Vec<_>>().join(",");
            async move {
                self.get::<SeasonChunkPayload>(&format!("/tv/{tmdb_id}"), &[("append_to_response", &append)]).await
            }
        });

        for result in futures::future::join_all(requests).await {
            let chunk = result?;
            for s in chunk.seasons.into_values() {
                push_season_episodes(&mut videos, imdb_id, s.episodes);
            }
        }
        videos.sort_unstable_by_key(|v| (v.season, v.episode));
        Ok(videos)
    }
}

fn push_season_episodes(out: &mut Vec<Video>, imdb_id: &str, episodes: Vec<EpisodePayload>) {
    out.reserve(episodes.len());
    for ep in episodes {
        let (Some(season), Some(episode)) = (ep.season_number, ep.episode_number) else {
            continue;
        };
        out.push(Video {
            id: format!("{imdb_id}:{season}:{episode}"),
            title: non_empty(ep.name).unwrap_or_else(|| format!("Episode {episode}")),
            season: season as u32,
            episode: episode as u32,
            released: non_empty(ep.air_date),
            thumbnail: non_empty(ep.still_path).map(|p| format!("{IMG}/w400{p}")),
            overview: non_empty(ep.overview),
            rating: ep.vote_average.filter(|r| *r > 0.0).map(|r| format!("{r:.1}")),
        });
    }
}

#[inline]
fn image_lang_param(orig_lang: Option<&str>) -> (String, Option<&str>) {
    match orig_lang.map(str::trim) {
        Some(l) if l.len() == 2 && !l.eq_ignore_ascii_case("en") && l.bytes().all(|b| b.is_ascii_alphabetic()) => {
            (format!("en,null,{l}"), Some(l))
        }
        _ => ("en,null".to_owned(), None),
    }
}

#[inline]
fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|v| !v.is_empty())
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

/// TMDB genre id → its Cinemeta-style name, the reverse of [`genre_id`]: O(1) zero-alloc lookup.
#[inline]
fn genre_name(ty: &str, id: u32) -> Option<&'static str> {
    let movie = ty != "series";
    Some(match (id, movie) {
        (28, true) | (10759, false) => "Action",
        (12, true) => "Adventure",
        (16, _) => "Animation",
        (35, _) => "Comedy",
        (80, _) => "Crime",
        (99, _) => "Documentary",
        (18, _) => "Drama",
        (10751, _) => "Family",
        (14, true) | (10765, false) => "Fantasy",
        (36, true) => "History",
        (27, true) => "Horror",
        (10402, true) => "Music",
        (9648, _) => "Mystery",
        (10749, true) => "Romance",
        (878, true) => "Sci-Fi",
        (53, true) => "Thriller",
        (10752, true) | (10768, false) => "War",
        (37, _) => "Western",
        _ => return None,
    })
}

fn tmdb_kind(ty: &str) -> &'static str {
    if ty == "series" {
        "tv"
    } else {
        "movie"
    }
}

fn year_str(date: Option<&str>) -> Option<String> {
    date.and_then(|d| d.get(..4)).map(str::to_owned)
}

// ---------------------------------------------------------------------------
// Lean typed TMDB response payloads (skip unknown fields in-place with zero Value DOM).
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct IdOnly {
    id: u64,
}

#[derive(Deserialize)]
struct FindResponse {
    #[serde(default)]
    movie_results: Vec<IdOnly>,
    #[serde(default)]
    tv_results: Vec<IdOnly>,
}

#[derive(Default, Deserialize)]
pub(super) struct ExternalIds {
    #[serde(default)]
    pub(super) imdb_id: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct LogoEntry {
    #[serde(default)]
    iso_639_1: Option<String>,
    #[serde(default)]
    file_path: Option<String>,
    #[serde(default)]
    aspect_ratio: Option<f64>,
}

#[derive(Default, Deserialize)]
pub(super) struct ImagesPayload {
    #[serde(default)]
    pub(super) logos: Vec<LogoEntry>,
}

#[derive(Default, Deserialize)]
pub(super) struct ContentRatingEntry {
    #[serde(default)]
    iso_3166_1: Option<String>,
    #[serde(default)]
    rating: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct ContentRatingsPayload {
    #[serde(default)]
    results: Vec<ContentRatingEntry>,
}

#[derive(Default, Deserialize)]
pub(super) struct ReleaseDateItem {
    #[serde(default)]
    certification: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct ReleaseDateCountry {
    #[serde(default)]
    iso_3166_1: Option<String>,
    #[serde(default)]
    release_dates: Vec<ReleaseDateItem>,
}

#[derive(Default, Deserialize)]
pub(super) struct ReleaseDatesPayload {
    #[serde(default)]
    results: Vec<ReleaseDateCountry>,
}

#[derive(Deserialize)]
struct LookupPayload {
    #[serde(default)]
    original_language: Option<String>,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default)]
    backdrop_path: Option<String>,
    #[serde(default)]
    external_ids: ExternalIds,
    #[serde(default)]
    images: ImagesPayload,
    #[serde(default)]
    content_ratings: ContentRatingsPayload,
    #[serde(default)]
    release_dates: ReleaseDatesPayload,
}

#[derive(Default, Deserialize)]
struct Named {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Default, Deserialize)]
struct SpokenLang {
    #[serde(default)]
    english_name: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct CreatorEntry {
    #[serde(default)]
    pub(super) id: Option<u64>,
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) profile_path: Option<String>,
}

#[derive(Default, Deserialize)]
struct CastRole {
    #[serde(default)]
    character: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct CastMember {
    #[serde(default)]
    pub(super) id: Option<u64>,
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    character: Option<String>,
    #[serde(default)]
    roles: Vec<CastRole>,
    #[serde(default)]
    profile_path: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct CrewMember {
    #[serde(default)]
    pub(super) id: Option<u64>,
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) job: Option<String>,
    #[serde(default)]
    pub(super) profile_path: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct TitleCredits {
    #[serde(default)]
    pub(super) cast: Vec<CastMember>,
    #[serde(default)]
    pub(super) crew: Vec<CrewMember>,
}

#[derive(Default, Deserialize)]
pub(super) struct VideoEntry {
    #[serde(default)]
    pub(super) site: Option<String>,
    #[serde(default)]
    pub(super) key: Option<String>,
    #[serde(rename = "type", default)]
    pub(super) kind: Option<String>,
    #[serde(default)]
    pub(super) official: bool,
    #[serde(default)]
    pub(super) name: Option<String>,
}

#[derive(Default, Deserialize)]
struct VideosPayload {
    #[serde(default)]
    results: Vec<VideoEntry>,
}

#[derive(Default, Deserialize)]
struct CollectionStub {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Default, Deserialize)]
struct SeasonSummary {
    #[serde(default)]
    season_number: Option<u64>,
    #[serde(default)]
    episode_count: Option<u64>,
}

#[derive(Default, Deserialize)]
struct EpisodePayload {
    #[serde(default)]
    season_number: Option<u64>,
    #[serde(default)]
    episode_number: Option<u64>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    air_date: Option<String>,
    #[serde(default)]
    still_path: Option<String>,
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    vote_average: Option<f64>,
}

#[derive(Default, Deserialize)]
struct SeasonPayload {
    #[serde(default)]
    episodes: Vec<EpisodePayload>,
}

/// Custom visitor for `/tv/{id}?append_to_response=season/N,...` that skips all root TV keys
/// in-place and only parses `season/*` objects (and skips episode `crew` / `guest_stars`).
struct SeasonChunkPayload {
    seasons: HashMap<String, SeasonPayload>,
}

impl<'de> Deserialize<'de> for SeasonChunkPayload {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = SeasonChunkPayload;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("TMDB TV object with appended season/* keys")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> std::result::Result<Self::Value, A::Error> {
                let mut seasons = HashMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if key.starts_with("season/") {
                        if let Ok(season) = map.next_value::<SeasonPayload>() {
                            seasons.insert(key, season);
                        }
                    } else {
                        let _ = map.next_value::<serde::de::IgnoredAny>()?;
                    }
                }
                Ok(SeasonChunkPayload { seasons })
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

#[derive(Default, Deserialize)]
struct TitleDetailPayload {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    original_title: Option<String>,
    #[serde(default)]
    original_name: Option<String>,
    #[serde(default)]
    original_language: Option<String>,
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    tagline: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default)]
    backdrop_path: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    first_air_date: Option<String>,
    #[serde(default)]
    last_air_date: Option<String>,
    #[serde(default)]
    runtime: Option<u64>,
    #[serde(default)]
    episode_run_time: Vec<u64>,
    #[serde(default)]
    vote_average: Option<f64>,
    #[serde(default)]
    vote_count: Option<u64>,
    #[serde(default)]
    budget: Option<u64>,
    #[serde(default)]
    revenue: Option<u64>,
    #[serde(default)]
    number_of_seasons: Option<u64>,
    #[serde(default)]
    number_of_episodes: Option<u64>,
    #[serde(default)]
    genres: Vec<Named>,
    #[serde(default)]
    created_by: Vec<CreatorEntry>,
    #[serde(default)]
    production_countries: Vec<Named>,
    #[serde(default)]
    origin_country: Vec<String>,
    #[serde(default)]
    spoken_languages: Vec<SpokenLang>,
    #[serde(default)]
    networks: Vec<Named>,
    #[serde(default)]
    production_companies: Vec<Named>,
    #[serde(default)]
    belongs_to_collection: Option<CollectionStub>,
    #[serde(default)]
    credits: TitleCredits,
    #[serde(default)]
    videos: VideosPayload,
    #[serde(default)]
    images: ImagesPayload,
    #[serde(default)]
    content_ratings: ContentRatingsPayload,
    #[serde(default)]
    release_dates: ReleaseDatesPayload,
    #[serde(default)]
    seasons: Vec<SeasonSummary>,
    #[serde(default)]
    alternative_titles: AlternativeTitles,
    #[serde(default)]
    translations: Translations,
}

#[derive(Default, Deserialize)]
struct AlternativeTitles {
    /// Those of a show are called `results`.
    #[serde(default, alias = "results")]
    titles: Vec<TitleName>,
}

#[derive(Default, Deserialize)]
struct Translations {
    #[serde(default)]
    translations: Vec<Translation>,
}

#[derive(Default, Deserialize)]
struct Translation {
    #[serde(default)]
    data: TitleName,
}

#[derive(Default, Deserialize)]
struct TitleName {
    #[serde(default, alias = "name")]
    title: Option<String>,
}

/// Every other name of a title, each once.
fn other_titles(alternative: AlternativeTitles, translations: Translations, known: [Option<&str>; 2]) -> Vec<String> {
    let translated = translations.translations.into_iter().map(|translation| translation.data);
    let mut names: Vec<String> = Vec::new();
    for name in alternative.titles.into_iter().chain(translated).filter_map(|name| non_empty(name.title)) {
        if !known.contains(&Some(name.as_str())) && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The YouTube key of a title's best video from TMDB's `videos`: an official
/// trailer, then any trailer, then a teaser.
fn pick_trailer_typed(videos: &[VideoEntry]) -> Option<String> {
    let rank = |v: &VideoEntry| match (v.kind.as_deref(), v.official) {
        (Some("Trailer"), true) => 0u8,
        (Some("Trailer"), false) => 1,
        (Some("Teaser"), _) => 2,
        _ => 3,
    };
    videos
        .iter()
        .filter(|v| v.site.as_deref() == Some("YouTube") && v.key.as_deref().is_some_and(|k| !k.is_empty()))
        .filter(|v| rank(v) < 3)
        .min_by_key(|v| rank(v))
        .and_then(|v| v.key.clone())
}

/// The logos from a details answer's `images.logos`: English first, then language-free,
/// then original language, and in each group the wide ones before the rest, otherwise in TMDB's order.
pub(super) fn pick_logos_typed(logos: &[LogoEntry]) -> Vec<String> {
    if logos.is_empty() {
        return Vec::new();
    }
    let mut ordered: Vec<&LogoEntry> = logos.iter().collect();
    // Stable: TMDB's order stays within each kind. No aspect ratio given counts as wide.
    ordered.sort_by_key(|l| {
        let lang_rank = match l.iso_639_1.as_deref() {
            Some("en") => 0u8,
            None | Some("") => 1,
            _ => 2,
        };
        (lang_rank, l.aspect_ratio.is_some_and(|r| r < LOGO_ASPECT))
    });
    ordered
        .into_iter()
        .filter_map(|l| l.file_path.as_deref().filter(|s| !s.is_empty()))
        .map(|p| format!("{IMG}/w500{p}"))
        .take(MAX_LOGOS)
        .collect()
}

fn lookup_append(ty: &str) -> &'static str {
    if ty == "series" {
        "external_ids,images,content_ratings"
    } else {
        "external_ids,images,release_dates"
    }
}

/// What a title is called elsewhere, which files are named by.
const TITLE_NAMES: &str = "alternative_titles,translations";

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
pub(super) fn pick_certification_typed(
    ty: &str,
    content_ratings: &ContentRatingsPayload,
    release_dates: &ReleaseDatesPayload,
    region: &str,
) -> Option<String> {
    let in_country = |country: &str| -> Option<String> {
        if ty == "series" {
            content_ratings
                .results
                .iter()
                .filter(|r| r.iso_3166_1.as_deref() == Some(country))
                .find_map(|r| r.rating.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned))
        } else {
            release_dates
                .results
                .iter()
                .filter(|r| r.iso_3166_1.as_deref() == Some(country))
                .flat_map(|r| r.release_dates.iter())
                .find_map(|r| r.certification.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned))
        }
    };
    in_country(region).or_else(|| (region != "US").then(|| in_country("US")).flatten())
}

/// More logos than this aren't kept: the app measures at most a few.
const MAX_LOGOS: usize = 6;

/// How many times wider than tall a logo must be for the app to show it (`LOGO_ASPECT` in lib/ui/logoContrast.ts).
const LOGO_ASPECT: f64 = 1.2;

fn detail_payload_to_meta(
    ty: &str,
    imdb_id: &str,
    d: TitleDetailPayload,
    videos: Vec<Video>,
    logos: Vec<String>,
) -> Meta {
    let is_series = ty == "series";
    let release_info = if is_series {
        let start = year_str(d.first_air_date.as_deref());
        let ended = matches!(d.status.as_deref(), Some("Ended" | "Canceled"));
        let end = if ended { year_str(d.last_air_date.as_deref()) } else { None };
        start.map(|s| match end {
            Some(e) if e != s => format!("{s}–{e}"),
            Some(_) => s,
            None => format!("{s}–"),
        })
    } else {
        year_str(d.release_date.as_deref())
    };

    let runtime =
        d.runtime.or_else(|| d.episode_run_time.first().copied()).filter(|m| *m > 0).map(|m| format!("{m} min"));

    let director = if is_series {
        d.created_by
            .iter()
            .filter_map(|p| p.name.as_deref().filter(|s| !s.is_empty()).map(str::to_owned))
            .take(3)
            .collect()
    } else {
        d.credits
            .crew
            .iter()
            .filter(|c| c.job.as_deref() == Some("Director"))
            .filter_map(|c| c.name.as_deref().filter(|s| !s.is_empty()).map(str::to_owned))
            .collect()
    };

    let trailer_yt_id = pick_trailer_typed(&d.videos.results);
    let extras = people::extras_typed(&d.videos.results, trailer_yt_id.as_deref());

    let cast: Vec<String> = d
        .credits
        .cast
        .iter()
        .filter_map(|p| p.name.as_deref().filter(|s| !s.is_empty()).map(str::to_owned))
        .take(10)
        .collect();
    let people_list: Vec<Person> = d
        .credits
        .cast
        .iter()
        .filter_map(|p| {
            let name = p.name.as_deref().filter(|s| !s.is_empty())?.to_owned();
            let character = p
                .character
                .as_deref()
                .filter(|s| !s.is_empty())
                .or_else(|| p.roles.first().and_then(|r| r.character.as_deref()).filter(|s| !s.is_empty()))
                .map(str::to_owned);
            let photo = p.profile_path.as_deref().filter(|s| !s.is_empty()).map(|path| format!("{IMG}/w185{path}"));
            Some(Person { name, character, photo, tmdb_id: p.id })
        })
        .take(24)
        .collect();

    let mut writers: Vec<String> = Vec::new();
    for c in
        d.credits.crew.iter().filter(|c| matches!(c.job.as_deref(), Some("Screenplay" | "Writer" | "Story" | "Novel")))
    {
        if let Some(n) = c.name.as_deref().filter(|s| !s.is_empty()) {
            if !writers.iter().any(|w| w == n) {
                writers.push(n.to_owned());
                if writers.len() >= 4 {
                    break;
                }
            }
        }
    }

    let crew = people::crew_typed(&d.created_by, &d.credits.crew, is_series);

    let mut countries: Vec<String> =
        d.production_countries.into_iter().filter_map(|c| non_empty(c.name)).take(3).collect();
    if countries.is_empty() {
        countries = d.origin_country.into_iter().filter(|s| !s.is_empty()).collect();
    }
    let languages: Vec<String> =
        d.spoken_languages.into_iter().filter_map(|l| non_empty(l.english_name)).take(4).collect();
    let studios: Vec<String> = (if is_series { d.networks } else { d.production_companies })
        .into_iter()
        .filter_map(|s| non_empty(s.name))
        .take(3)
        .collect();
    let genres: Vec<String> = d.genres.into_iter().filter_map(|g| non_empty(g.name)).take(4).collect();
    let collection = if is_series {
        None
    } else {
        d.belongs_to_collection.and_then(|c| c.id.zip(non_empty(c.name))).map(|(id, name)| CollectionInfo { id, name })
    };
    let positive = |v: Option<u64>| v.filter(|n| *n > 0);
    let own_names =
        [d.title.as_deref().or(d.name.as_deref()), d.original_title.as_deref().or(d.original_name.as_deref())];
    let other_titles = other_titles(d.alternative_titles, d.translations, own_names);
    let details = MetaDetails {
        other_titles,
        tagline: non_empty(d.tagline),
        status: non_empty(d.status),
        released: non_empty(d.release_date).or_else(|| non_empty(d.first_air_date)),
        countries,
        languages,
        original_language: non_empty(d.original_language),
        original_title: non_empty(d.original_title).or_else(|| non_empty(d.original_name)),
        studios,
        writers,
        awards: None,
        budget: positive(d.budget),
        revenue: positive(d.revenue),
        seasons: positive(d.number_of_seasons).map(|n| n as u32),
        episodes: positive(d.number_of_episodes).map(|n| n as u32),
        votes: positive(d.vote_count),
        tmdb_id: d.id,
        collection,
    };

    Meta {
        people: people_list,
        details,
        preview: MetaPreview {
            id: imdb_id.into(),
            ty: ty.into(),
            name: non_empty(d.title).or_else(|| non_empty(d.name)).unwrap_or_default(),
            poster: non_empty(d.poster_path).map(|p| format!("{IMG}/w500{p}")),
            background: non_empty(d.backdrop_path).map(|p| format!("{IMG}/original{p}")),
            logo: logos.first().cloned(),
            logos,
            description: non_empty(d.overview),
            release_info,
            imdb_rating: d.vote_average.filter(|r| *r > 0.0).map(|r| format!("{r:.1}")),
            genres,
            certification: None,
        },
        runtime,
        cast,
        director,
        trailer_source: trailer_yt_id.as_ref().map(|_| "tmdb".to_string()),
        trailer_yt_id,
        videos,
        crew,
        extras,
    }
}

#[cfg(test)]
fn detail_to_meta(ty: &str, imdb_id: &str, d: &serde_json::Value, videos: Vec<Video>, logos: Vec<String>) -> Meta {
    let payload: TitleDetailPayload = serde_json::from_value(d.clone()).unwrap_or_default();
    detail_payload_to_meta(ty, imdb_id, payload, videos, logos)
}

#[cfg(test)]
fn pick_trailer(videos: &[serde_json::Value]) -> Option<String> {
    let typed: Vec<VideoEntry> = videos.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect();
    pick_trailer_typed(&typed)
}

#[cfg(test)]
fn pick_certification(ty: &str, d: &serde_json::Value, region: &str) -> Option<String> {
    let cr: ContentRatingsPayload = serde_json::from_value(d["content_ratings"].clone()).unwrap_or_default();
    let rd: ReleaseDatesPayload = serde_json::from_value(d["release_dates"].clone()).unwrap_or_default();
    pick_certification_typed(ty, &cr, &rd, region)
}

#[derive(Deserialize)]
struct Collection {
    #[serde(default)]
    parts: Vec<Item>,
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

#[derive(Clone, Default, Deserialize)]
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
pub(super) mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    pub(super) async fn serve_http<F>(handler: F) -> String
    where
        F: Fn(&str, &str) -> (&'static str, String) + Send + Sync + 'static,
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let handler = Arc::new(handler);
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let handler = handler.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]);
                    let target = head.split_whitespace().nth(1).unwrap_or("").to_owned();
                    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
                    let (status, body) = handler(path, query);
                    let answer = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nRetry-After: 0\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(answer.as_bytes()).await;
                });
            }
        });
        base
    }

    pub(super) fn local(api: String) -> Tmdb {
        Tmdb { api, ..Tmdb::new("0123456789abcdef0123456789abcdef".into(), None) }
    }

    fn preview_ids(list: &[MetaPreview]) -> Vec<&str> {
        list.iter().map(|m| m.id.as_str()).collect()
    }

    async fn fake_tmdb() -> (String, Arc<AtomicUsize>) {
        let (hits, refused) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let counter = hits.clone();
        let base = serve_http(move |path, query| {
            let page: u64 =
                query.split('&').find_map(|kv| kv.strip_prefix("page=")).and_then(|p| p.parse().ok()).unwrap_or(1);
            counter.fetch_add(1, Ordering::SeqCst);
            let titles = |ids: &[u64]| ids.iter().map(|id| json!({ "id": id, "title": format!("T{id}") })).collect::<Vec<_>>();
            match path {
                "/search/movie" => {
                    let ids: &[u64] = if query.contains("year=2001") { &[401] } else { &[401, 402, 403] };
                    ("200 OK", json!({ "results": titles(ids) }).to_string())
                }
                "/movie/popular" if page == 1 && refused.fetch_add(1, Ordering::SeqCst) == 0 => {
                    ("429 Too Many Requests", String::new())
                }
                "/movie/popular" => {
                    let mut ids: Vec<u64> = (0..20).map(|i| page * 100 + i).collect();
                    if page == 2 {
                        (ids[0], ids[1]) = (101, 102);
                    }
                    ("200 OK", json!({ "results": titles(&ids), "total_pages": 3 }).to_string())
                }
                "/discover/movie" if query.contains("certification_country=US") && query.contains("certification.lte=PG-13") => {
                    ("200 OK", json!({ "results": titles(&[701, 702]), "total_pages": 1 }).to_string())
                }
                "/person/77" => ("200 OK", fake_person(query).to_string()),
                "/movie/601/images" => {
                    assert!(query.contains("include_image_language=zh"), "{query}");
                    ("200 OK", json!({ "logos": [{ "iso_639_1": "zh", "file_path": "/zh601.png", "aspect_ratio": 3.0 }] }).to_string())
                }
                _ if path.strip_prefix("/movie/").and_then(|id| id.parse::<u64>().ok()).is_some() => {
                    let id = path.strip_prefix("/movie/").unwrap().parse::<u64>().unwrap();
                    assert!(query.contains("append_to_response=external_ids%2Cimages") && query.contains("release_dates") && query.contains("include_image_language=en%2Cnull"), "{query}");
                    if id == 305 {
                        return ("500 Internal Server Error", String::new());
                    }
                    let imdb = if id % 5 == 0 { Value::Null } else { json!(format!("tt{id}")) };
                    let (logos, original) = match id {
                        601 => (json!([]), "zh"),
                        602 => {
                            let mut l: Vec<Value> = (0..7).map(|n| json!({ "iso_639_1": "en", "file_path": format!("/sq{n}.png"), "aspect_ratio": 1.06 })).collect();
                            l.push(json!({ "iso_639_1": "en", "file_path": "/wide.png", "aspect_ratio": 2.19 }));
                            l.push(json!({ "iso_639_1": null, "file_path": "/plain.png", "aspect_ratio": 2.0 }));
                            (json!(l), "ja")
                        }
                        id if id % 2 == 0 => (json!([{ "iso_639_1": "es", "file_path": format!("/es{id}.png") }, { "iso_639_1": "en", "file_path": format!("/en{id}.png") }]), "en"),
                        _ => (json!([]), "en"),
                    };
                    let de = if id == 101 { json!([{ "certification": "", "type": 1 }, { "certification": "12", "type": 3 }]) } else { json!([]) };
                    ("200 OK", json!({
                        "id": id, "original_language": original, "external_ids": { "imdb_id": imdb }, "images": { "logos": logos },
                        "release_dates": { "results": [
                            { "iso_3166_1": "DE", "release_dates": de },
                            { "iso_3166_1": "US", "release_dates": [{ "certification": "PG-13", "type": 3 }] },
                        ] },
                    }).to_string())
                }
                _ => ("404 Not Found", String::new()),
            }
        })
        .await;
        (base, hits)
    }

    fn fake_person(query: &str) -> Value {
        assert!(query.contains("append_to_response=combined_credits"), "{query}");
        let film = |id: u64, votes: u64, character: &str| json!({ "id": id, "media_type": "movie", "title": format!("T{id}"), "vote_count": votes, "character": character });
        let crew = |id: u64, votes: u64, job: &str| json!({ "id": id, "media_type": "movie", "title": format!("T{id}"), "vote_count": votes, "job": job });
        json!({
            "id": 77, "name": "Ada Brennan", "biography": "  An actor and director, made up for tests.  ",
            "birthday": "1970-01-01", "deathday": null, "place_of_birth": "Example Town",
            "known_for_department": "Acting", "profile_path": "/ada.jpg",
            "combined_credits": {
                "cast": [
                    film(102, 40, "Nora"), film(101, 900, "Clara"), film(100, 5000, "Mira"), film(103, 9000, "Self"),
                    { "id": 9, "media_type": "tv", "name": "Late Talk", "vote_count": 99999, "genre_ids": [10767], "character": "Guest" },
                    film(102, 40, "Nora (voice)"),
                ],
                "crew": [crew(104, 10, "Director"), crew(101, 900, "Director"), crew(106, 1, "Producer")],
            },
        })
    }

    #[tokio::test]
    async fn catalog_paging_logos_failures_search_certifications_and_person() {
        let (api, hits) = fake_tmdb().await;
        let tmdb = local(api.clone());
        let img = |p: &str| format!("https://image.tmdb.org/t/p/w500{p}");

        // Person page: deduplicates lookups across acting/directing, filters non-roles & missing IMDb ids.
        let before = hits.load(Ordering::SeqCst);
        let page = tmdb.person(77).await.unwrap();
        assert_eq!(hits.load(Ordering::SeqCst) - before, 5);
        assert_eq!(
            (page.name.as_str(), page.biography.as_deref(), page.photo.as_deref()),
            (
                "Ada Brennan",
                Some("An actor and director, made up for tests."),
                Some("https://image.tmdb.org/t/p/w342/ada.jpg")
            )
        );
        assert_eq!(
            (page.born.as_deref(), page.died, page.known_for.as_deref()),
            (Some("1970-01-01"), None, Some("Acting"))
        );
        assert_eq!(preview_ids(&page.acting), ["tt101", "tt102"]);
        assert_eq!(preview_ids(&page.directing), ["tt101", "tt104"]);
        assert_eq!(page.acting[1].logo.as_deref(), Some(img("/en102.png").as_str()));
        assert!(matches!(tmdb.person(78).await, Err(IndexError::NotFound)));

        // Wide logos lead; original-language fallback makes 2nd request; English with none does not.
        let found = tmdb.lookup("movie", 602).await.unwrap();
        assert_eq!(found.logos[0], img("/wide.png"));
        assert_eq!(found.logos[1..], (0..5).map(|n| img(&format!("/sq{n}.png"))).collect::<Vec<_>>()[..]);
        let before = hits.load(Ordering::SeqCst);
        assert_eq!(tmdb.lookup("movie", 601).await.unwrap().logos, [img("/zh601.png")]);
        assert_eq!(hits.load(Ordering::SeqCst) - before, 2);
        let before = hits.load(Ordering::SeqCst);
        assert!(tmdb.lookup("movie", 101).await.unwrap().logos.is_empty());
        assert_eq!(hits.load(Ordering::SeqCst) - before, 0, "101 already cached by person()");

        // IMDb id lookup + caching.
        assert_eq!(tmdb.imdb_of("movie", 101).await.unwrap().as_deref(), Some("tt101"));
        assert_eq!(tmdb.imdb_of("movie", 100).await.unwrap(), None);
        let before = hits.load(Ordering::SeqCst);
        tmdb.imdb_of("movie", 101).await.unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), before);

        // Catalog paging skips missing IMDb ids, deduplicates drifting pages, carries logos & US ratings.
        let page0 = tmdb.catalog("movie", "popular", 0, None).await.unwrap();
        let first: Vec<String> = page0.iter().map(|m| m.id.clone()).collect();
        assert_eq!(first.len(), PAGE_SIZE as usize);
        assert_eq!(first[..3], ["tt101", "tt102", "tt103"]);
        assert_eq!(first[16..], ["tt202", "tt203", "tt204", "tt206"]);
        assert_eq!(
            (page0[0].certification.as_deref(), page0[1].logo.as_deref(), &page0[2].logo),
            (Some("PG-13"), Some(img("/en102.png").as_str()), &None)
        );
        assert_eq!(page0[1].logos, [img("/en102.png"), img("/es102.png")]);
        assert!(page0[2].logos.is_empty());

        // Failed lookup on page 3 fails skip=40 without leaking api_key, keeps pages 1-2 (31 titles).
        let err = tmdb.catalog("movie", "popular", 40, None).await.unwrap_err();
        assert!(
            matches!(err, IndexError::Upstream(ref m) if !m.contains("api_key") && !m.contains("0123456789abcdef")),
            "{err}"
        );
        let second = tmdb.catalog("movie", "popular", 20, None).await.unwrap();
        assert_eq!((second.len(), second[0].id.as_str()), (11, "tt207"));
        assert!(second.iter().all(|m| !first.contains(&m.id)));
        let before = hits.load(Ordering::SeqCst);
        assert_eq!(
            tmdb.catalog("movie", "popular", 0, None).await.unwrap().iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
            first
        );
        assert_eq!(hits.load(Ordering::SeqCst), before);

        // Search with and without year; certification-bounded discover runs separately.
        assert_eq!(preview_ids(&tmdb.search("movie", "t", Some(2001)).await.unwrap()), ["tt401"]);
        assert_eq!(preview_ids(&tmdb.search("movie", "t", None).await.unwrap()), ["tt401", "tt402", "tt403"]);
        let bound = Some(("US", "PG-13"));
        assert_eq!(
            preview_ids(&tmdb.catalog_within("movie", "popular", 0, Some("Drama"), bound).await.unwrap()),
            ["tt701", "tt702"]
        );
        assert!(tmdb.catalog("movie", "popular", 0, Some("Drama")).await.is_err());
        assert!(tmdb.catalog_within("movie", "popular", 0, None, bound).await.is_ok());

        // German metadata language picks DE rating when present, else US, in the same request.
        let de = Tmdb { api, ..Tmdb::new("0123456789abcdef0123456789abcdef".into(), Some("de-DE".into())) };
        let before = hits.load(Ordering::SeqCst);
        let de_page = de.catalog("movie", "popular", 0, None).await.unwrap();
        assert_eq!(
            (de_page[0].id.as_str(), de_page[0].certification.as_deref(), de_page[1].certification.as_deref()),
            ("tt101", Some("12"), Some("PG-13"))
        );
        assert!(hits.load(Ordering::SeqCst) - before <= 2 + 20 + 20);
    }

    #[test]
    fn pure_helpers_details_genres_trailers_retries_and_ratings() {
        let d = json!({
            "id": 1, "title": "Made Up Film",
            "credits": { "cast": [{ "id": 77, "name": "Ada Brennan", "character": "Nora" }], "crew": [{ "id": 78, "name": "Ines Marchetti", "job": "Director" }] },
            "videos": { "results": [
                { "site": "YouTube", "key": "main", "type": "Trailer", "official": true, "name": "Trailer" },
                { "site": "YouTube", "key": "making", "type": "Featurette", "official": true, "name": "Making Of" },
            ]},
        });
        let meta = detail_to_meta("movie", "tt0000001", &d, Vec::new(), Vec::new());
        assert_eq!(
            (meta.people[0].tmdb_id, meta.crew[0].tmdb_id, meta.trailer_yt_id.as_deref()),
            (Some(77), Some(78), Some("main"))
        );
        assert_eq!(meta.extras.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["making"]);

        let meta_of = |ty: &str, v: Value| detail_to_meta(ty, "tt0000001", &v, Vec::new(), Vec::new()).details;
        assert_eq!(
            meta_of("series", json!({"id": 1, "name": "T", "original_language": "ja"})).original_language.as_deref(),
            Some("ja")
        );
        assert_eq!(meta_of("series", json!({"id": 1, "name": "T", "original_language": ""})).original_language, None);
        assert_eq!(
            meta_of("series", json!({"id": 1, "name": "Port d'Argent", "original_name": "Silver Harbor"}))
                .original_title
                .as_deref(),
            Some("Silver Harbor")
        );
        assert_eq!(
            meta_of("movie", json!({"id": 2, "title": "La Côte de Verre", "original_title": "Glass Coast"}))
                .original_title
                .as_deref(),
            Some("Glass Coast")
        );
        let film = json!({
            "id": 2, "title": "Glass Coast", "original_title": "Glass Coast",
            "alternative_titles": { "titles": [{ "iso_3166_1": "US", "title": "Glass Coast: Part One", "type": "" }] },
            "translations": { "translations": [
                { "iso_639_1": "fr", "data": { "title": "La Côte de Verre", "overview": "" } },
                { "iso_639_1": "en", "data": { "title": "Glass Coast" } },
                { "iso_639_1": "de", "data": { "title": "" } },
            ]},
        });
        assert_eq!(meta_of("movie", film).other_titles, ["Glass Coast: Part One", "La Côte de Verre"]);
        let show = json!({
            "id": 1, "name": "Silver Harbor",
            "alternative_titles": { "results": [{ "iso_3166_1": "JP", "title": "Gin no Minato", "type": "Romaji" }] },
            "translations": { "translations": [{ "iso_639_1": "fr", "data": { "name": "Port d'Argent" } }] },
        });
        assert_eq!(meta_of("series", show).other_titles, ["Gin no Minato", "Port d'Argent"]);
        let item: Item = serde_json::from_value(json!({"id": 1, "name": "T", "genre_ids": [16, 10759, 1]})).unwrap();
        assert_eq!(item.into_preview("series", "tt0000001".into(), Vec::new()).genres, ["Animation", "Action"]);

        let h = |v: &str| reqwest::header::HeaderValue::from_str(v).unwrap();
        for (hdr, attempt, exp) in [
            (Some("3"), 1, Duration::from_secs(3)),
            (Some("120"), 1, MAX_WAIT),
            (Some("Wed, 21 Oct 2015 07:28:00 GMT"), 2, Duration::from_secs(2)),
            (None, 1, Duration::from_secs(1)),
            (None, 3, Duration::from_secs(4)),
        ] {
            assert_eq!(retry_wait(hdr.map(h).as_ref(), attempt), exp);
        }

        let (path, query, first) = list_request("series", "gems", Some("Drama")).unwrap();
        assert_eq!((path.as_str(), first as u64), ("/discover/tv", 1 + curate::today() % 4));
        assert!(query.contains(&("with_genres".into(), "18".into())));
        for (ty, id, exp) in [
            ("series", 16, Some("Animation")),
            ("movie", 16, Some("Animation")),
            ("series", 10759, Some("Action")),
            ("movie", 878, Some("Sci-Fi")),
            ("movie", 1, None),
        ] {
            assert_eq!(genre_name(ty, id), exp);
        }
        assert!(matches!(list_request("movie", "popular", Some("Nope")), Err(IndexError::NotFound)));
        assert_eq!(list_request("movie", "trending", None).unwrap().0, "/trending/movie/week");

        let v = |key: &str, ty: &str, official: bool| json!({ "site": "YouTube", "key": key, "type": ty, "official": official });
        let vids = [
            v("clip", "Clip", true),
            v("teaser", "Teaser", true),
            v("fan", "Trailer", false),
            v("real", "Trailer", true),
        ];
        for (n, exp) in [(4, Some("real")), (3, Some("fan")), (2, Some("teaser")), (1, None)] {
            assert_eq!(pick_trailer(&vids[..n]).as_deref(), exp);
        }
        assert_eq!(pick_trailer(&[json!({ "site": "Vimeo", "key": "x", "type": "Trailer", "official": true })]), None);

        assert_eq!(
            (region_of("de-DE").as_str(), region_of("pt-br").as_str(), region_of("en").as_str()),
            ("DE", "BR", "US")
        );
        let series = json!({ "content_ratings": { "results": [{ "iso_3166_1": "US", "rating": "TV-14" }, { "iso_3166_1": "NL", "rating": "" }] } });
        assert_eq!(pick_certification("series", &series, "NL").as_deref(), Some("TV-14"));
        assert_eq!(pick_certification("series", &series, "US").as_deref(), Some("TV-14"));
        assert_eq!(
            (pick_certification("series", &json!({}), "US"), pick_certification("movie", &series, "US")),
            (None, None)
        );
    }

    #[tokio::test]
    async fn known_non_english_lang_skips_second_images_rtt_and_404_is_negative_cached() {
        let (api, hits) = fake_tmdb().await;
        let tmdb = local(api);
        // When `orig_lang` is already known from the list item, `lookup_with_lang` asks for
        // `en,null,zh` on the first request and never pays a 2nd `/images` RTT.
        let before = hits.load(Ordering::SeqCst);
        let _ = tmdb.lookup_with_lang("movie", 601, Some("zh")).await.unwrap();
        assert_eq!(hits.load(Ordering::SeqCst) - before, 1);

        // Negative cache: a 404 lookup hits TMDB once, then returns NotFound from cache.
        let before = hits.load(Ordering::SeqCst);
        assert!(matches!(tmdb.find("movie", "tt9999999").await, Err(IndexError::NotFound)));
        assert_eq!(hits.load(Ordering::SeqCst) - before, 1);
        assert!(matches!(tmdb.find("movie", "tt9999999").await, Err(IndexError::NotFound)));
        assert_eq!(hits.load(Ordering::SeqCst) - before, 1);
    }

    #[tokio::test]
    async fn search_tolerates_partial_lookup_failures_without_wiping_series() {
        let base = serve_http(|path, _query| match path {
            "/search/tv" => (
                "200 OK",
                json!({
                    "results": [
                        { "id": 2190, "name": "South Park", "first_air_date": "1997-08-13" },
                        { "id": 9998, "name": "Flaky Tail Special" },
                        { "id": 2191, "name": "South Park: Post Covid", "first_air_date": "2021-11-25" },
                    ]
                })
                .to_string(),
            ),
            "/tv/2190" => (
                "200 OK",
                json!({
                    "id": 2190,
                    "original_language": "en",
                    "external_ids": { "imdb_id": "tt0121955" },
                    "images": { "logos": [] },
                    "content_ratings": { "results": [{ "iso_3166_1": "US", "rating": "TV-MA" }] },
                })
                .to_string(),
            ),
            "/tv/9998" => ("500 Internal Server Error", String::new()),
            "/tv/2191" => (
                "200 OK",
                json!({
                    "id": 2191,
                    "original_language": "en",
                    "external_ids": { "imdb_id": "tt15005868" },
                    "images": { "logos": [] },
                    "content_ratings": { "results": [] },
                })
                .to_string(),
            ),
            "/search/movie" => ("200 OK", json!({ "results": [{ "id": 9999, "title": "All Broken" }] }).to_string()),
            "/movie/9999" => ("500 Internal Server Error", String::new()),
            _ => ("404 Not Found", String::new()),
        })
        .await;
        let tmdb = local(base);

        // One failing tail `/tv/9998` lookup must NOT wipe out South Park (`tt0121955`)!
        let series = tmdb.search("series", "south park", None).await.unwrap();
        assert_eq!(preview_ids(&series), ["tt0121955", "tt15005868"]);
        assert_eq!(series[0].certification.as_deref(), Some("TV-MA"));

        // When EVERY search lookup fails with 5xx, search still surfaces an error instead of silent empty Ok.
        assert!(tmdb.search("movie", "broken", None).await.is_err());
    }
}
