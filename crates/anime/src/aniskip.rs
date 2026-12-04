//! AniSkip (`api.aniskip.com`) client: crowd-sourced anime opening, ending, and recap timestamps
//! keyed by MyAnimeList ID and episode number (`src/lib/anime/aniskip.ts`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;

const ANISKIP_BASE: &str = "https://api.aniskip.com/v2/skip-times";
const CACHE_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CACHE_ENTRIES: usize = 512;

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

#[derive(Deserialize)]
struct AniSkipResponse {
    #[serde(default)]
    results: Vec<AniSkipItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AniSkipItem {
    #[serde(default)]
    skip_type: String,
    #[serde(default)]
    interval: Option<AniSkipInterval>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AniSkipInterval {
    start_time: f64,
    end_time: f64,
}

type InflightCell = Arc<OnceCell<AniSkipSegments>>;

pub struct AniSkip {
    http: reqwest::Client,
    base_url: String,
    cache: Mutex<HashMap<(u32, u32), (Instant, AniSkipSegments)>>,
    inflight: Mutex<HashMap<(u32, u32), InflightCell>>,
}

impl AniSkip {
    pub fn with_client(http: reqwest::Client) -> Self {
        Self::with_endpoint(http, ANISKIP_BASE)
    }

    pub fn with_endpoint(http: reqwest::Client, base_url: &str) -> Self {
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
            cache: Mutex::new(HashMap::new()),
            inflight: Mutex::new(HashMap::new()),
        }
    }

    /// Fetches OP/ED/recap skip intervals for a MAL entry and episode number.
    /// Returns empty segments on network failure or 404 (strictly best-effort).
    /// Only authoritative responses (200 OK or 404) are cached for 6 hours; transient 5xx/timeouts are not cached.
    pub async fn segments(&self, mal_id: u32, episode: u32) -> AniSkipSegments {
        if mal_id == 0 || episode == 0 {
            return AniSkipSegments::default();
        }
        let key = (mal_id, episode);
        if let Some(hit) = self.get_cached(key) {
            return hit;
        }

        // Singleflight coalescing per `(mal_id, episode)` so concurrent callers share one request.
        let (cell, is_owner) = {
            let mut map = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = map.get(&key) {
                (Arc::clone(existing), false)
            } else {
                let c: InflightCell = Arc::new(OnceCell::new());
                map.insert(key, Arc::clone(&c));
                (c, true)
            }
        };
        let _guard = InflightGuard { map: &self.inflight, key, cell: Arc::clone(&cell), active: is_owner };

        cell.get_or_init(|| async {
            if let Some(hit) = self.get_cached(key) {
                return hit;
            }
            let url = format!(
                "{}/{mal_id}/{episode}?types=op&types=ed&types=recap&types=mixed-op&types=mixed-ed&episodeLength=0",
                self.base_url
            );
            let parsed = match self.http.get(url).timeout(TIMEOUT).send().await {
                Ok(resp) if resp.status().is_success() => {
                    resp.json::<AniSkipResponse>().await.ok().map(extract_segments)
                }
                Ok(resp) if resp.status().as_u16() == 404 => Some(AniSkipSegments::default()),
                _ => None,
            };

            if let Some(result) = parsed {
                self.insert_cached(key, result.clone());
                result
            } else {
                // Transient network/5xx/timeout: return empty without poisoning the 6-hour cache.
                AniSkipSegments::default()
            }
        })
        .await
        .clone()
    }

    fn get_cached(&self, key: (u32, u32)) -> Option<AniSkipSegments> {
        let guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let (at, seg) = guard.get(&key)?;
        (at.elapsed() < CACHE_TTL).then(|| seg.clone())
    }

    fn insert_cached(&self, key: (u32, u32), seg: AniSkipSegments) {
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if !guard.contains_key(&key) && guard.len() >= MAX_CACHE_ENTRIES {
            // Prune expired entries first, then evict the oldest entry instead of cliff-clearing all 512.
            guard.retain(|_, (at, _)| now.saturating_duration_since(*at) < CACHE_TTL);
            if guard.len() >= MAX_CACHE_ENTRIES {
                if let Some(oldest_key) = guard.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| *k) {
                    guard.remove(&oldest_key);
                }
            }
        }
        guard.insert(key, (now, seg));
    }
}

struct InflightGuard<'a> {
    map: &'a Mutex<HashMap<(u32, u32), InflightCell>>,
    key: (u32, u32),
    cell: InflightCell,
    active: bool,
}

impl Drop for InflightGuard<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if map.get(&self.key).is_some_and(|c| Arc::ptr_eq(c, &self.cell)) {
            map.remove(&self.key);
        }
    }
}

#[inline]
fn record_segment(out: &mut AniSkipSegments, kind: &str, start: f64, end: f64) {
    if !(start.is_finite() && end.is_finite() && start >= 0.0 && end > start) {
        return;
    }
    let span = SkipInterval { start, end };
    match kind {
        "op" | "mixed-op" if out.intro.is_none() => out.intro = Some(span),
        "recap" if out.recap.is_none() => out.recap = Some(span),
        "ed" | "mixed-ed" if out.outro.is_none() => out.outro = Some(span),
        _ => {}
    }
}

fn extract_segments(resp: AniSkipResponse) -> AniSkipSegments {
    let mut out = AniSkipSegments::default();
    for item in resp.results {
        if let Some(interval) = item.interval {
            record_segment(&mut out, &item.skip_type, interval.start_time, interval.end_time);
        }
    }
    out
}

/// Parses an AniSkip v2 JSON payload into [`AniSkipSegments`], preferring `op`/`mixed-op`,
/// `ed`/`mixed-ed`, and `recap` matching `src/lib/anime/aniskip.ts`.
pub fn parse_aniskip_response(value: &serde_json::Value) -> AniSkipSegments {
    let Some(results) = value.get("results").and_then(|v| v.as_array()) else {
        return AniSkipSegments::default();
    };
    let mut out = AniSkipSegments::default();
    for item in results {
        let Some(kind) = item.get("skipType").and_then(|v| v.as_str()) else { continue };
        let Some(interval) = item.get("interval").and_then(|v| v.as_object()) else { continue };
        let Some(start) = interval.get("startTime").and_then(|v| v.as_f64()) else { continue };
        let Some(end) = interval.get("endTime").and_then(|v| v.as_f64()) else { continue };
        record_segment(&mut out, kind, start, end);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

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
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let body = r#"{"found":true,"results":[{"skipType":"mixed-op","interval":{"startTime":10.0,"endTime":95.0}}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        let client = AniSkip::with_endpoint(reqwest::Client::new(), &format!("http://{addr}"));
        let first = client.segments(5114, 1).await;
        assert_eq!(first.intro, Some(SkipInterval { start: 10.0, end: 95.0 }));
        // Second call hits in-memory cache (listener only accepted once).
        let second = client.segments(5114, 1).await;
        assert_eq!(second, first);
    }

    #[tokio::test]
    async fn does_not_cache_transient_503_and_coalesces_concurrent_requests() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let n = counter.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let _ = sock.read(&mut buf).await;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    let resp = if n == 0 {
                        "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                    } else {
                        let body = r#"{"found":true,"results":[{"skipType":"op","interval":{"startTime":5.0,"endTime":90.0}}]}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let client = Arc::new(AniSkip::with_endpoint(reqwest::Client::new(), &format!("http://{addr}")));
        // First request hits 503 -> returns empty, MUST NOT cache for 6h.
        let err_res = client.segments(999, 1).await;
        assert!(err_res.is_empty());
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Next 3 concurrent calls must coalesce into ONE singleflight request and succeed!
        let (a, b, c) = tokio::join!(client.segments(999, 1), client.segments(999, 1), client.segments(999, 1));
        assert_eq!(a.intro, Some(SkipInterval { start: 5.0, end: 90.0 }));
        assert_eq!(b, a);
        assert_eq!(c, a);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn evicts_oldest_without_cliff_clearing_cache() {
        let client = AniSkip::with_endpoint(reqwest::Client::new(), "http://127.0.0.1:9");
        for ep in 1..=(MAX_CACHE_ENTRIES as u32 + 5) {
            client.insert_cached((1, ep), AniSkipSegments::default());
        }
        let guard = client.cache.lock().unwrap();
        assert_eq!(guard.len(), MAX_CACHE_ENTRIES);
        assert!(guard.contains_key(&(1, MAX_CACHE_ENTRIES as u32 + 5)));
    }
}
