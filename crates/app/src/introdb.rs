//! Skip segments from IntroDB (introdb.app): community-timed intros, recaps,
//! end credits and post-credit scenes, keyed by IMDb id (+ season/episode).
//! Reads are anonymous; "nothing known" is an empty result, never an error.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use polar_anime::{AniSkipSegments, SkipInterval};
use serde::{Deserialize, Serialize};

use crate::locks::Locked;

const API: &str = "https://api.introdb.app/segments";
/// Community data changes slowly; an hour keeps replays and rewatches free.
const TTL: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    /// Seconds.
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segments {
    pub intro: Option<Span>,
    pub recap: Option<Span>,
    /// End credits.
    pub outro: Option<Span>,
    /// A scene after the credits — don't skip past it.
    pub post_credits: Option<Span>,
}

impl Segments {
    /// Adds what AniSkip knows about an episode of anime. It keeps openings apart from recaps, which end up as
    /// intros here now and then, so its opening is the intro. Everything else only fills what is missing.
    pub fn with_anime(self, ani: AniSkipSegments) -> Self {
        let span = |s: SkipInterval| Span { start: s.start, end: s.end };
        Self {
            intro: ani.intro.map(span).or(self.intro),
            recap: self.recap.or(ani.recap.map(span)),
            outro: self.outro.or(ani.outro.map(span)),
            post_credits: self.post_credits,
        }
    }
}

#[derive(Deserialize)]
struct RawSpan {
    start_sec: f64,
    end_sec: f64,
}

#[derive(Deserialize)]
struct Raw {
    intro: Option<RawSpan>,
    recap: Option<RawSpan>,
    outro: Option<RawSpan>,
    post_credits: Option<RawSpan>,
}

fn span(r: Option<RawSpan>) -> Option<Span> {
    r.filter(|s| s.end_sec > s.start_sec).map(|s| Span { start: s.start_sec, end: s.end_sec })
}

pub struct IntroDb {
    http: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, Segments)>>,
}

impl Default for IntroDb {
    fn default() -> Self {
        Self::with_client(polar_addon::shared_http_client())
    }
}

impl IntroDb {
    pub fn with_client(http: reqwest::Client) -> Self {
        Self { http, cache: Mutex::new(HashMap::new()) }
    }

    /// `video_id` is a movie `tt…` or an episode `tt…:season:episode`.
    pub async fn segments(&self, video_id: &str) -> Result<Segments, String> {
        if let Some((at, hit)) = self.cache.locked().get(video_id) {
            if at.elapsed() < TTL {
                return Ok(hit.clone());
            }
        }
        let mut parts = video_id.split(':');
        let Some(imdb) = parts.next().filter(|id| id.starts_with("tt")) else {
            return Ok(Segments::default()); // non-IMDb ids: IntroDB can't know them
        };
        let mut query = vec![("imdb_id", imdb.to_owned())];
        match (parts.next(), parts.next()) {
            (Some(season), Some(episode)) => {
                query.push(("season", season.to_owned()));
                query.push(("episode", episode.to_owned()));
            }
            _ => query.push(("is_movie", "true".to_owned())),
        }

        let res = self
            .http
            .get(API)
            .timeout(Duration::from_secs(10))
            .query(&query)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        let segments = if res.status().is_success() {
            let raw: Raw = res.json().await.map_err(|e| e.without_url().to_string())?;
            Segments {
                intro: span(raw.intro),
                recap: span(raw.recap),
                outro: span(raw.outro),
                post_credits: span(raw.post_credits),
            }
        } else if res.status() == reqwest::StatusCode::NOT_FOUND {
            Segments::default()
        } else {
            // Rate limited or down: report, but don't cache, so it's retried next time.
            return Err(format!("IntroDB returned {}", res.status()));
        };
        {
            let mut cache = self.cache.locked();
            if cache.len() >= 256 && !cache.contains_key(video_id) {
                cache.retain(|_, (at, _)| at.elapsed() < TTL);
                if cache.len() >= 256 {
                    if let Some(oldest) = cache.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone()) {
                        cache.remove(&oldest);
                    }
                }
            }
            cache.insert(video_id.to_owned(), (Instant::now(), segments.clone()));
        }
        Ok(segments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_opening_of_anime_is_the_one_that_is_told_apart_from_a_recap() {
        let known = Segments {
            intro: Some(Span { start: 0.0, end: 118.0 }),
            outro: Some(Span { start: 1310.0, end: 1400.0 }),
            ..Segments::default()
        };
        let ani = AniSkipSegments {
            intro: Some(SkipInterval { start: 121.75, end: 211.75 }),
            recap: Some(SkipInterval { start: 0.0, end: 118.0 }),
            outro: Some(SkipInterval { start: 1300.0, end: 1390.0 }),
        };
        let both = known.clone().with_anime(ani);
        assert_eq!(both.intro, Some(Span { start: 121.75, end: 211.75 }));
        assert_eq!(both.recap, Some(Span { start: 0.0, end: 118.0 }));
        assert_eq!(both.outro, known.outro);
        assert_eq!(known.clone().with_anime(AniSkipSegments::default()).intro, known.intro, "nothing gets lost");
    }
}
