//! A show's IMDb rating for each episode, for the Episode Ratings chart. TMDB's per-episode scores are
//! few and run low, so the chart asks IMDb (the keyless GraphQL API in `imdb.rs`) and keeps TMDB's only for a
//! show IMDb has nothing for. "Nothing known" is an empty list, never an error.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::locks::Locked;

/// Episode ratings move slowly; half a day keeps reopening a show free.
const TTL: Duration = Duration::from_secs(12 * 60 * 60);
/// Episodes per request: IMDb's largest page.
const PAGE: u32 = 250;
/// Pages at most (1,250 episodes): enough for all but a handful of daily shows.
const MAX_PAGES: usize = 5;

const QUERY: &str = "query($id: ID!, $first: Int!, $after: ID) {
  title(id: $id) {
    episodes {
      episodes(first: $first, after: $after) {
        edges { node { series { episodeNumber { seasonNumber episodeNumber } } ratingsSummary { aggregateRating voteCount } } }
        pageInfo { hasNextPage endCursor }
      }
    }
  }
}";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EpisodeRating {
    pub season: u32,
    pub episode: u32,
    /// Out of 10.
    pub rating: f64,
    /// How many people rated it, when IMDb says.
    pub votes: Option<u64>,
}

fn is_valid_imdb_id(imdb_id: &str) -> bool {
    imdb_id.len() > 2 && imdb_id.starts_with("tt") && imdb_id[2..].bytes().all(|b| b.is_ascii_digit())
}

fn should_cache(complete: bool, out: &[EpisodeRating]) -> bool {
    complete && !out.is_empty()
}

/// Every rated episode of the show `imdb_id`, specials (season 0) left out. Cached for [`TTL`]; a failed
/// or empty lookup isn't cached, so the next visit asks again.
pub async fn get(imdb_id: &str) -> Vec<EpisodeRating> {
    if !is_valid_imdb_id(imdb_id) {
        return Vec::new();
    }
    type Cache = Mutex<HashMap<String, (Instant, Vec<EpisodeRating>)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some((at, hit)) = cache.locked().get(imdb_id) {
        if at.elapsed() < TTL {
            return hit.clone();
        }
    }
    let mut out = Vec::new();
    let mut after: Option<String> = None;
    let mut complete = true;
    for _ in 0..MAX_PAGES {
        let mut vars = serde_json::Map::new();
        vars.insert("first".into(), json!(PAGE));
        vars.insert("after".into(), json!(after));
        let Some(title) = crate::imdb::title_with::<Value>(QUERY, imdb_id, vars).await else {
            complete = false;
            break;
        };
        let Some(page) = title.pointer("/episodes/episodes") else {
            complete = false;
            break;
        };
        if let Some(edges) = page.get("edges").and_then(Value::as_array) {
            out.extend(edges.iter().filter_map(|e| rated(e.get("node")?)));
        }
        let has_next = page.pointer("/pageInfo/hasNextPage").and_then(Value::as_bool).unwrap_or(false);
        match page.pointer("/pageInfo/endCursor").and_then(Value::as_str).filter(|_| has_next) {
            Some(cursor) => after = Some(cursor.to_owned()),
            None => break,
        }
    }
    if should_cache(complete, &out) {
        let mut guard = cache.locked();
        if guard.len() >= 256 && !guard.contains_key(imdb_id) {
            guard.retain(|_, (at, _)| at.elapsed() < TTL);
            if guard.len() >= 256 {
                if let Some(oldest) = guard.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone()) {
                    guard.remove(&oldest);
                }
            }
        }
        guard.insert(imdb_id.to_owned(), (Instant::now(), out.clone()));
    }
    out
}

fn rated(node: &Value) -> Option<EpisodeRating> {
    let ep = node.pointer("/series/episodeNumber")?;
    let summary = node.get("ratingsSummary")?;
    let rating = summary.get("aggregateRating")?.as_f64().filter(|&r| r > 0.0 && r <= 10.0)?;
    Some(EpisodeRating {
        season: ep.get("seasonNumber")?.as_u64().filter(|&s| s > 0)? as u32,
        episode: ep.get("episodeNumber")?.as_u64()? as u32,
        rating,
        votes: summary.get("voteCount").and_then(Value::as_u64),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_rated_numbered_episodes_only() {
        let ep = |s: u32, e: u32, r: Value| json!({ "series": { "episodeNumber": { "seasonNumber": s, "episodeNumber": e } }, "ratingsSummary": { "aggregateRating": r, "voteCount": 12 } });
        assert_eq!(
            rated(&ep(1, 2, json!(8.6))),
            Some(EpisodeRating { season: 1, episode: 2, rating: 8.6, votes: Some(12) })
        );
        assert_eq!(rated(&ep(1, 3, json!(null))), None, "unrated");
        assert_eq!(rated(&ep(0, 1, json!(7.0))), None, "a special");
        assert_eq!(rated(&json!({ "series": null, "ratingsSummary": { "aggregateRating": 7.0 } })), None);
    }

    #[test]
    fn validates_imdb_id_and_skips_caching_empty_or_incomplete_results() {
        assert!(is_valid_imdb_id("tt0944947"));
        assert!(!is_valid_imdb_id("tt"));
        assert!(!is_valid_imdb_id("tt123abc"));
        assert!(!is_valid_imdb_id("anilist:123"));

        let sample = vec![EpisodeRating { season: 1, episode: 1, rating: 8.5, votes: Some(10) }];
        assert!(should_cache(true, &sample));
        assert!(!should_cache(false, &sample));
        assert!(!should_cache(true, &[]));
        assert!(!should_cache(false, &[]));
    }
}
