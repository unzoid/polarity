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

pub async fn get(imdb_id: &str) -> Vec<EpisodeRating> {
    if !imdb_id.starts_with("tt") {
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
