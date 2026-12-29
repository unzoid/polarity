//! TMDB's lists, one request for each. What the lists leave out, such as logos and IMDb ids, is looked
//! up later through the index, and only for titles somebody sees.

use crate::title::{Kind, Title};
use anyhow::Context;
use serde::Deserialize;
use std::borrow::Cow;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

const API: &str = "https://api.themoviedb.org/3";
/// Wide pictures come as small ones. [`crate::pictures`] asks for a bigger one where it is drawn bigger.
const PICTURES: &str = "https://image.tmdb.org/t/p/w780";
const LAST_PAGE: u32 = 500;
/// Cap on TMDB JSON response body size (16 MiB, matching `polar_index`).
const MAX_BODY_BYTES: usize = 16 << 20;
const IN_FLIGHT: usize = 12;
const TRIES: u32 = 3;
const MAX_WAIT: Duration = Duration::from_secs(4);

struct Throttle {
    limit: Semaphore,
    epoch: Instant,
    cooldown_until_ms: AtomicU64,
}

fn throttle() -> &'static Throttle {
    static THROTTLE: OnceLock<Throttle> = OnceLock::new();
    THROTTLE.get_or_init(|| Throttle {
        limit: Semaphore::new(IN_FLIGHT),
        epoch: Instant::now(),
        cooldown_until_ms: AtomicU64::new(0),
    })
}

fn cooldown_remaining(t: &Throttle) -> Option<Duration> {
    let now_ms = t.epoch.elapsed().as_millis() as u64;
    let until_ms = t.cooldown_until_ms.load(Ordering::Acquire);
    (until_ms > now_ms).then(|| Duration::from_millis(until_ms - now_ms))
}

fn extend_cooldown(t: &Throttle, wait: Duration) {
    let target = (t.epoch.elapsed() + wait).as_millis() as u64;
    t.cooldown_until_ms.fetch_max(target, Ordering::AcqRel);
}

fn retry_after(response: &reqwest::Response, attempt: u32) -> Duration {
    let from_header = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(Duration::from_secs);
    let fallback = Duration::from_millis(250u64 << attempt.min(4));
    from_header.unwrap_or(fallback).min(MAX_WAIT)
}

#[derive(Clone)]
pub struct Tmdb {
    pub http: reqwest::Client,
    pub key: String,
    pub language: String,
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    results: Vec<Listed>,
    #[serde(default)]
    total_pages: u32,
}

#[derive(Deserialize)]
struct Listed {
    id: u64,
    title: Option<String>,
    name: Option<String>,
    overview: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    vote_average: Option<f32>,
    #[serde(default)]
    genre_ids: Vec<u32>,
    backdrop_path: Option<String>,
    poster_path: Option<String>,
}

/// The lists every kind of title has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Shelf {
    Trending,
    Popular,
    New,
    TopRated,
    Gems,
    Classics,
    Short,
    Crossovers,
    TimeCapsule,
}

impl Shelf {
    /// What the index calls it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Trending => "trending",
            Self::Popular => "popular",
            Self::New => "new",
            Self::TopRated => "top_rated",
            Self::Gems => "gems",
            Self::Classics => "classics",
            Self::Short => "short",
            Self::Crossovers => "crossovers",
            Self::TimeCapsule => "timecapsule",
        }
    }

    pub fn hosted_only(self) -> bool {
        matches!(self, Self::Short | Self::Crossovers | Self::TimeCapsule)
    }
}

type Question = (String, Vec<(&'static str, Cow<'static, str>)>);

/// Where the list is and what narrows it, with the same limits as the index has.
fn question(kind: Kind, shelf: Shelf, genre: Option<&str>) -> anyhow::Result<Question> {
    let name = tmdb_kind(kind);
    let released = match kind {
        Kind::Movie => ["primary_release_date.gte", "primary_release_date.lte"],
        Kind::Series => ["first_air_date.gte", "first_air_date.lte"],
    };
    let day = polar_index::curate::today();
    let mut narrow: Vec<(&'static str, Cow<'static, str>)> = match shelf {
        Shelf::New => vec![
            (released[0], Cow::Owned(polar_index::curate::date(day.saturating_sub(240)))),
            (released[1], Cow::Owned(polar_index::curate::date(day))),
            ("sort_by", Cow::Borrowed("popularity.desc")),
            ("vote_count.gte", Cow::Borrowed("25")),
        ],
        Shelf::Gems => vec![
            ("sort_by", Cow::Borrowed("vote_average.desc")),
            ("vote_average.gte", Cow::Borrowed("7.3")),
            ("vote_count.gte", Cow::Borrowed("150")),
            ("vote_count.lte", Cow::Borrowed("2500")),
        ],
        Shelf::Classics => vec![
            (released[1], Cow::Borrowed("2009-12-31")),
            ("sort_by", Cow::Borrowed("vote_average.desc")),
            ("vote_count.gte", Cow::Borrowed(if kind == Kind::Series { "400" } else { "1500" })),
        ],
        _ if genre.is_none() => {
            let path = match shelf {
                Shelf::Trending => format!("/trending/{name}/week"),
                Shelf::TopRated => format!("/{name}/top_rated"),
                _ => format!("/{name}/popular"),
            };
            return Ok((path, Vec::new()));
        }
        Shelf::TopRated => {
            vec![("sort_by", Cow::Borrowed("vote_average.desc")), ("vote_count.gte", Cow::Borrowed("300"))]
        }
        _ => vec![("sort_by", Cow::Borrowed("popularity.desc"))],
    };
    if let Some(genre) = genre {
        let id = genre_id(kind, genre).with_context(|| format!("no genre {genre}"))?;
        narrow.push(("with_genres", Cow::Owned(id.to_string())));
    }
    Ok((format!("/discover/{name}"), narrow))
}

impl Tmdb {
    /// Page `page` of a list, counted from 1, and whether there are more.
    pub async fn list(
        &self,
        kind: Kind,
        shelf: Shelf,
        genre: Option<&str>,
        page: u32,
    ) -> anyhow::Result<(Vec<Title>, bool)> {
        let (path, narrow) = question(kind, shelf, genre)?;
        self.ask(kind, &path, &narrow, page).await
    }

    pub async fn search(&self, kind: Kind, words: &str) -> anyhow::Result<Vec<Title>> {
        let path = format!("/search/{}", tmdb_kind(kind));
        Ok(self.ask(kind, &path, &[("query", Cow::Owned(words.to_owned()))], 1).await?.0)
    }

    async fn ask(
        &self,
        kind: Kind,
        path: &str,
        narrow: &[(&str, Cow<'static, str>)],
        page: u32,
    ) -> anyhow::Result<(Vec<Title>, bool)> {
        // The address holds the key, so it stays out of what is told about errors.
        let hide = |error: reqwest::Error| error.without_url();
        let page_number = page.to_string();
        let url = format!("{API}{path}");
        let is_bearer = self.key.starts_with("eyJ");
        let t = throttle();
        let body = {
            let mut attempt = 0u32;
            loop {
                if let Some(remaining) = cooldown_remaining(t) {
                    tokio::time::sleep(remaining.min(MAX_WAIT)).await;
                }
                let _permit = t.limit.acquire().await.map_err(|_| anyhow::anyhow!("TMDB throttle closed"))?;
                let mut request = self
                    .http
                    .get(&url)
                    .query(&[("language", self.language.as_str()), ("page", page_number.as_str())])
                    .query(narrow);
                // Tokens of version 4 are JWTs, keys of version 3 are 32 digits.
                request =
                    if is_bearer { request.bearer_auth(&self.key) } else { request.query(&[("api_key", &self.key)]) };
                let response = request.send().await.map_err(hide)?;
                let status = response.status();
                if status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                    attempt += 1;
                    if attempt < TRIES {
                        let wait = retry_after(&response, attempt);
                        drop(_permit);
                        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                            extend_cooldown(t, wait);
                        }
                        tokio::time::sleep(wait).await;
                        continue;
                    }
                }
                let mut response = response.error_for_status().map_err(hide)?;
                if response.content_length().is_some_and(|len| len > MAX_BODY_BYTES as u64) {
                    anyhow::bail!("TMDB response exceeded {MAX_BODY_BYTES} bytes");
                }
                let cap =
                    response.content_length().map_or(0, |len| usize::try_from(len).unwrap_or(0)).min(MAX_BODY_BYTES);
                let mut buf = Vec::with_capacity(cap);
                while let Some(chunk) = response.chunk().await.map_err(hide)? {
                    if buf.len().saturating_add(chunk.len()) > MAX_BODY_BYTES {
                        anyhow::bail!("TMDB response exceeded {MAX_BODY_BYTES} bytes");
                    }
                    buf.extend_from_slice(&chunk);
                }
                break buf;
            }
        };
        let found: Page = serde_json::from_slice(&body)?;
        let more = !found.results.is_empty() && page < found.total_pages.min(LAST_PAGE);
        Ok((found.results.into_iter().filter_map(|listed| listed.into_title(kind)).collect(), more))
    }
}

impl Listed {
    fn into_title(self, kind: Kind) -> Option<Title> {
        let name = self.title.or(self.name).filter(|name| !name.is_empty())?;
        let picture =
            |path: Option<String>| path.filter(|path| !path.is_empty()).map(|path| format!("{PICTURES}{path}"));
        let mut genres = Vec::with_capacity(self.genre_ids.len());
        for &id in &self.genre_ids {
            if let Some(genre) = genre_name(kind, id)
                && !genres.iter().any(|known: &String| known == genre)
            {
                genres.push(genre.to_owned());
            }
        }
        Some(Title {
            kind,
            id: format!("tmdb:{}", self.id),
            imdb: None,
            tmdb: Some(self.id),
            name,
            year: self.release_date.or(self.first_air_date).as_deref().and_then(|date| date.get(..4)?.parse().ok()),
            rating: self.vote_average.filter(|rating| *rating > 0.0),
            genres,
            overview: self.overview.filter(|text| !text.is_empty()),
            certification: None,
            wide: [picture(self.backdrop_path), picture(self.poster_path)].into_iter().flatten().collect(),
            logo: None,
            anime: false,
            note: None,
            airs: None,
            is_written: false,
            season: None,
        })
    }
}

fn tmdb_kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Movie => "movie",
        Kind::Series => "tv",
    }
}

/// TMDB's numbers for the genres the catalogs offer.
const GENRES: &[(&str, Option<u32>, Option<u32>)] = &[
    ("Action", Some(28), Some(10759)),
    ("Adventure", Some(12), Some(10759)),
    ("Animation", Some(16), Some(16)),
    ("Comedy", Some(35), Some(35)),
    ("Crime", Some(80), Some(80)),
    ("Documentary", Some(99), Some(99)),
    ("Drama", Some(18), Some(18)),
    ("Family", Some(10751), Some(10751)),
    ("Fantasy", Some(14), Some(10765)),
    ("History", Some(36), None),
    ("Horror", Some(27), None),
    ("Music", Some(10402), None),
    ("Mystery", Some(9648), Some(9648)),
    ("Romance", Some(10749), None),
    ("Sci-Fi", Some(878), Some(10765)),
    ("Thriller", Some(53), None),
    ("War", Some(10752), Some(10768)),
    ("Western", Some(37), Some(37)),
];

fn genre_id(kind: Kind, name: &str) -> Option<u32> {
    let (_, movie, series) = GENRES.iter().find(|(known, ..)| known.eq_ignore_ascii_case(name))?;
    if kind == Kind::Movie { *movie } else { *series }
}

fn genre_name(kind: Kind, id: u32) -> Option<&'static str> {
    GENRES
        .iter()
        .find(|(_, movie, series)| if kind == Kind::Movie { *movie == Some(id) } else { *series == Some(id) })
        .map(|(name, ..)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listed_title_is_shown_without_asking_again() {
        let page: Page = serde_json::from_str(
            r#"{"total_pages": 3, "results": [
                {"id": 7, "name": "A show", "first_air_date": "2019-05-01", "vote_average": 8.25, "genre_ids": [10765, 18, 1],
                 "backdrop_path": "/b.jpg", "poster_path": null, "overview": ""},
                {"id": 8, "name": ""}]}"#,
        )
        .unwrap();
        let titles: Vec<_> = page.results.into_iter().filter_map(|listed| listed.into_title(Kind::Series)).collect();
        let [title] = &titles[..] else { panic!("{titles:?}") };
        assert_eq!((title.id.as_str(), title.year, title.rating), ("tmdb:7", Some(2019), Some(8.25)));
        assert_eq!(title.genres, ["Fantasy", "Drama"]);
        assert_eq!(title.wide, ["https://image.tmdb.org/t/p/w780/b.jpg"]);
        assert_eq!(title.overview, None);
    }

    #[test]
    fn every_list_has_a_place_for_every_kind_and_genre() {
        use Shelf::*;
        for kind in [Kind::Movie, Kind::Series] {
            for shelf in [Trending, Popular, New, TopRated, Gems, Classics] {
                assert!(question(kind, shelf, None).is_ok());
                for genre in polar_app::catalog::browse_genres(kind.name()) {
                    let (path, narrow) = question(kind, shelf, Some(genre)).expect(genre);
                    assert!(path.starts_with("/discover/") && narrow.iter().any(|(name, _)| *name == "with_genres"));
                }
            }
        }
        assert!(question(Kind::Series, Popular, Some("Horror")).is_err());
    }
}
