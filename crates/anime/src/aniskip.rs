//! AniSkip (`api.aniskip.com`) client: crowd-sourced anime opening, ending, and recap timestamps
//! keyed by MyAnimeList ID and episode number (`src/lib/anime/aniskip.ts`).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

const ANISKIP_BASE: &str = "https://api.aniskip.com/v2/skip-times";
const CACHE_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SkipInterval {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AniSkipSegments {
    pub intro: Option<SkipInterval>,
    pub recap: Option<SkipInterval>,
    pub outro: Option<SkipInterval>,
}

impl AniSkipSegments {
    pub fn is_empty(&self) -> bool {
        self.intro.is_none() && self.recap.is_none() && self.outro.is_none()
    }
}

pub struct AniSkip {
    http: reqwest::Client,
    base_url: String,
    cache: Mutex<HashMap<(u32, u32), (Instant, AniSkipSegments)>>,
}

impl AniSkip {
    pub fn with_client(http: reqwest::Client) -> Self {
        Self::with_endpoint(http, ANISKIP_BASE)
    }

    pub fn with_endpoint(http: reqwest::Client, base_url: &str) -> Self {
        Self { http, base_url: base_url.trim_end_matches('/').to_owned(), cache: Mutex::new(HashMap::new()) }
    }

    /// Fetches OP/ED/recap skip intervals for a MAL entry and episode number.
    /// Returns empty segments on network failure or 404 (strictly best-effort).
    pub async fn segments(&self, mal_id: u32, episode: u32) -> AniSkipSegments {
        if mal_id == 0 || episode == 0 {
            return AniSkipSegments::default();
        }
        if let Some((_, seg)) =
            self.cache.lock().await.get(&(mal_id, episode)).filter(|(at, _)| at.elapsed() < CACHE_TTL)
        {
            return seg.clone();
        }
        let url = format!(
            "{}/{mal_id}/{episode}?types=op&types=ed&types=recap&types=mixed-op&types=mixed-ed&episodeLength=0",
            self.base_url
        );
        let result = match self.http.get(url).timeout(TIMEOUT).send().await {
            Ok(resp) if resp.status().is_success() => {
                resp.json::<serde_json::Value>().await.ok().map(|v| parse_aniskip_response(&v)).unwrap_or_default()
            }
            _ => AniSkipSegments::default(),
        };
        let mut guard = self.cache.lock().await;
        if guard.len() > 512 {
            guard.clear();
        }
        guard.insert((mal_id, episode), (Instant::now(), result.clone()));
        result
    }
}

/// Parses an AniSkip v2 JSON payload into [`AniSkipSegments`], preferring `op`/`mixed-op`,
/// `ed`/`mixed-ed`, and `recap` matching `src/lib/anime/aniskip.ts`.
pub fn parse_aniskip_response(value: &serde_json::Value) -> AniSkipSegments {
    let Some(results) = value.get("results").and_then(|v| v.as_array()) else {
        return AniSkipSegments::default();
    };
    let found: Vec<(&str, SkipInterval)> = results
        .iter()
        .filter_map(|item| {
            let kind = item.get("skipType")?.as_str()?;
            let iv = item.get("interval")?.as_object()?;
            let (start, end) = (iv.get("startTime")?.as_f64()?, iv.get("endTime")?.as_f64()?);
            (start.is_finite() && end.is_finite() && start >= 0.0 && end > start)
                .then_some((kind, SkipInterval { start, end }))
        })
        .collect();
    let pick = |kinds: &[&str]| found.iter().find(|(k, _)| kinds.contains(k)).map(|(_, span)| *span);
    AniSkipSegments { intro: pick(&["op", "mixed-op"]), recap: pick(&["recap"]), outro: pick(&["ed", "mixed-ed"]) }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::test_support::serve;

    #[test]
    fn parses_op_ed_recap_intervals_and_ignores_invalid() {
        let body = serde_json::json!({
            "found": true,
            "results": [
                { "skipType": "op", "interval": { "startTime": 12.5, "endTime": 102.5 } },
                { "skipType": "ed", "interval": { "startTime": 1320.0, "endTime": 1410.0 } },
                { "skipType": "recap", "interval": { "startTime": 0.0, "endTime": 45.0 } },
                { "skipType": "mixed-op", "interval": { "startTime": 50.0, "endTime": 40.0 } }
            ]
        });
        let seg = parse_aniskip_response(&body);
        assert_eq!(seg.intro, Some(SkipInterval { start: 12.5, end: 102.5 }));
        assert_eq!(seg.outro, Some(SkipInterval { start: 1320.0, end: 1410.0 }));
        assert_eq!(seg.recap, Some(SkipInterval { start: 0.0, end: 45.0 }));
    }

    #[tokio::test]
    async fn fetches_and_caches_from_mock_endpoint() {
        let (base, hits) = serve(|_| {
            (
                200,
                r#"{"found":true,"results":[{"skipType":"mixed-op","interval":{"startTime":10.0,"endTime":95.0}}]}"#
                    .into(),
            )
        })
        .await;
        let client = AniSkip::with_endpoint(reqwest::Client::new(), &base);
        let first = client.segments(5114, 1).await;
        assert_eq!(first.intro, Some(SkipInterval { start: 10.0, end: 95.0 }));
        assert_eq!(client.segments(5114, 1).await, first);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
}
