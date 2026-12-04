//! Bounded TTL + singleflight wrapper over `polar_app::introdb`.

pub use polar_app::introdb::Segments;
#[cfg(test)]
pub use polar_app::introdb::Span;

use std::time::Duration;

use crate::ttl_cache::SingleflightCache;

const MAX_ENTRIES: usize = 512;
const TTL: Duration = Duration::from_secs(60 * 60);

pub struct IntroDb {
    http: reqwest::Client,
    cache: SingleflightCache<String, Segments>,
}

impl IntroDb {
    pub fn with_client(http: reqwest::Client) -> Self {
        Self { http, cache: SingleflightCache::new(MAX_ENTRIES) }
    }

    pub async fn segments(&self, video_id: &str) -> Result<Segments, String> {
        let http = self.http.clone();
        self.cache
            .get_or_try_fetch(video_id.to_owned(), || async move {
                let client = polar_app::introdb::IntroDb::with_client(http);
                let segs = client.segments(video_id).await?;
                Ok((segs, TTL))
            })
            .await
    }
}
