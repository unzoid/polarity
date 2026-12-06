//! Bounded TTL + singleflight cache over `polar_app::episode_ratings`.

pub use polar_app::episode_ratings::EpisodeRating;

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::ttl_cache::SingleflightCache;

const MAX_ENTRIES: usize = 256;
const HIT_TTL: Duration = Duration::from_secs(12 * 60 * 60);
const EMPTY_TTL: Duration = Duration::from_secs(2 * 60);

fn cache() -> &'static SingleflightCache<String, Arc<Vec<EpisodeRating>>> {
    static CACHE: OnceLock<SingleflightCache<String, Arc<Vec<EpisodeRating>>>> = OnceLock::new();
    CACHE.get_or_init(|| SingleflightCache::new(MAX_ENTRIES))
}

fn is_valid_imdb_id(imdb_id: &str) -> bool {
    imdb_id.strip_prefix("tt").is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

pub async fn get(imdb_id: &str) -> Vec<EpisodeRating> {
    if !is_valid_imdb_id(imdb_id) {
        return Vec::new();
    }
    let hit = cache()
        .get_or_fetch(imdb_id.to_owned(), || async move {
            let ratings = polar_app::episode_ratings::get(imdb_id).await;
            let ttl = if ratings.is_empty() { EMPTY_TTL } else { HIT_TTL };
            (Arc::new(ratings), ttl)
        })
        .await;
    (*hit).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_imdb_id_digits_only() {
        assert!(is_valid_imdb_id("tt0903747"));
        assert!(is_valid_imdb_id("tt1"));
        assert!(!is_valid_imdb_id("tt"));
        assert!(!is_valid_imdb_id("tt0903747:1:1"));
        assert!(!is_valid_imdb_id("tt0903747/../../x"));
        assert!(!is_valid_imdb_id("tmdb:1396"));
        assert!(!is_valid_imdb_id(""));
    }
}
