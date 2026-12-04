//! Bounded TTL + singleflight cache over `polar_app::trailers::imdb_trailer`.

pub use polar_app::trailers::Trailer;

use std::sync::OnceLock;
use std::time::Duration;

use crate::ttl_cache::SingleflightCache;

const MAX_ENTRIES: usize = 256;
const HIT_TTL: Duration = Duration::from_secs(30 * 60);
const MISS_TTL: Duration = Duration::from_secs(3 * 60);

fn cache() -> &'static SingleflightCache<String, Option<Trailer>> {
    static CACHE: OnceLock<SingleflightCache<String, Option<Trailer>>> = OnceLock::new();
    CACHE.get_or_init(|| SingleflightCache::new(MAX_ENTRIES))
}

pub async fn imdb_trailer(imdb_id: &str) -> Option<Trailer> {
    if !imdb_id.starts_with("tt") {
        return None;
    }
    cache()
        .get_or_fetch(imdb_id.to_owned(), || async move {
            let found = polar_app::trailers::imdb_trailer(imdb_id).await;
            let ttl = if found.is_some() { HIT_TTL } else { MISS_TTL };
            (found, ttl)
        })
        .await
}
