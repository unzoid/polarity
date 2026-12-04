//! Bounded TTL + singleflight wrapper over `polar_app::ratings`:
//! - caps cache memory (512 entries),
//! - coalesces concurrent title lookups so duplicate requests don't burn API quotas,
//! - distinguishes real scores (6h TTL) from empty/transient failures (60s TTL),
//! - keys by API-key fingerprint so correcting a key invalidates stale empty hits immediately.

pub use polar_app::ratings::Ratings;

use std::sync::Arc;
use std::time::Duration;

use crate::ttl_cache::{key_fingerprint, SingleflightCache};

const MAX_ENTRIES: usize = 512;
const HIT_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const EMPTY_TTL: Duration = Duration::from_secs(60);

#[derive(Hash, PartialEq, Eq, Clone)]
struct CacheKey {
    imdb_id: String,
    ty: String,
    mdblist_fp: u64,
    omdb_fp: u64,
}

pub struct RatingsClient {
    http: reqwest::Client,
    cache: SingleflightCache<CacheKey, Arc<Ratings>>,
}

impl RatingsClient {
    pub fn with_client(http: reqwest::Client) -> Self {
        Self { http, cache: SingleflightCache::new(MAX_ENTRIES) }
    }

    pub async fn get(&self, imdb_id: &str, ty: &str, mdblist: Option<&str>, omdb: Option<&str>) -> Ratings {
        if !imdb_id.starts_with("tt") || (mdblist.is_none() && omdb.is_none()) {
            return Ratings::default();
        }
        let key = CacheKey {
            imdb_id: imdb_id.to_owned(),
            ty: ty.to_owned(),
            mdblist_fp: key_fingerprint(mdblist),
            omdb_fp: key_fingerprint(omdb),
        };
        let http = self.http.clone();
        let res = self
            .cache
            .get_or_fetch(key, || async move {
                // Fresh handle shares the pooled `reqwest::Client` while bypassing `polar_app`'s
                // unbounded 6h failure-caching HashMap.
                let client = polar_app::ratings::RatingsClient::with_client(http);
                let got = client.get(imdb_id, ty, mdblist, omdb).await;
                let ttl = if has_any_data(&got) { HIT_TTL } else { EMPTY_TTL };
                (Arc::new(got), ttl)
            })
            .await;
        (*res).clone()
    }
}

fn has_any_data(r: &Ratings) -> bool {
    r.rotten_tomatoes.is_some()
        || r.audience.is_some()
        || r.metacritic.is_some()
        || r.letterboxd.is_some()
        || r.trakt.is_some()
        || r.imdb.is_some()
        || r.tmdb.is_some()
        || r.mal.is_some()
        || r.awards.is_some()
        || r.rated.is_some()
        || !r.links.is_empty()
}
