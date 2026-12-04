//! Bounded TTL + singleflight wrapper over `polar_app::seekr`:
//! - bounds memory to 64 sprite tracks (`Arc<PreviewTrack>`),
//! - expires signed CDN sprite URLs after 2h instead of keeping them forever,
//! - short negative TTL (5m) so transient 5xx/429 responses don't permanently cache `None`,
//! - includes API-key fingerprint in cache key so fixing a key takes effect immediately.

#[cfg(test)]
pub use polar_app::seekr::Cue;
pub use polar_app::seekr::PreviewTrack;

use std::sync::Arc;
use std::time::Duration;

use crate::ttl_cache::{key_fingerprint, SingleflightCache};

const MAX_ENTRIES: usize = 64;
const HIT_TTL: Duration = Duration::from_secs(2 * 60 * 60);
const MISS_TTL: Duration = Duration::from_secs(5 * 60);

#[derive(Hash, PartialEq, Eq, Clone)]
struct CacheKey {
    video_id: String,
    duration_s: u64,
    key_fp: u64,
}

pub struct Seekr {
    http: reqwest::Client,
    cache: SingleflightCache<CacheKey, Option<Arc<PreviewTrack>>>,
}

impl Seekr {
    pub fn with_client(http: reqwest::Client) -> Self {
        Self { http, cache: SingleflightCache::new(MAX_ENTRIES) }
    }

    pub async fn track(&self, key: &str, video_id: &str, duration_ms: u64) -> Result<Option<PreviewTrack>, String> {
        let cache_key = CacheKey {
            video_id: video_id.to_owned(),
            duration_s: duration_ms / 1000,
            key_fp: key_fingerprint(Some(key)),
        };
        let http = self.http.clone();
        let hit = self
            .cache
            .get_or_try_fetch(cache_key, || async move {
                let client = polar_app::seekr::Seekr::with_client(http);
                let track = client.track(key, video_id, duration_ms).await?;
                let ttl = if track.is_some() { HIT_TTL } else { MISS_TTL };
                Ok::<_, String>((track.map(Arc::new), ttl))
            })
            .await?;
        Ok(hit.map(|t| (*t).clone()))
    }

    pub async fn validate(&self, key: &str) -> Result<Option<String>, String> {
        polar_app::seekr::Seekr::with_client(self.http.clone()).validate(key).await
    }
}
