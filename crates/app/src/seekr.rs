//! Seek-bar thumbnails from Seekr (seekr.tv) — optional, enabled by an API key.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::locks::Locked;

const API: &str = "https://api.seekr.tv";
/// Largest thumbnail index read; a long film's is well under 1 MB.
const VTT_MAX: usize = 4 << 20;
const CACHE_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const CACHE_MAX: usize = 64;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub sheet: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewTrack {
    pub cues: Vec<Cue>,
    /// Duration of the release the sprites were made from. `source - played` is the
    /// constant offset to apply when the user plays a slightly different release.
    pub source_duration_ms: u64,
}

#[derive(Deserialize)]
struct Lookup {
    vtt_url: String,
    #[serde(default)]
    source_duration_ms: u64,
}

#[derive(Deserialize)]
struct Validation {
    #[serde(default)]
    valid: bool,
    #[serde(default)]
    tier: Option<String>,
}

pub struct Seekr {
    http: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, Option<PreviewTrack>)>>,
    #[cfg(test)]
    base_override: Mutex<Option<String>>,
}

impl Default for Seekr {
    fn default() -> Self {
        Self::with_client(polar_addon::shared_http_client())
    }
}

impl Seekr {
    pub fn with_client(http: reqwest::Client) -> Self {
        Self {
            http,
            cache: Mutex::new(HashMap::new()),
            #[cfg(test)]
            base_override: Mutex::new(None),
        }
    }

    fn api_base(&self) -> String {
        #[cfg(test)]
        if let Some(b) = self.base_override.locked().clone() {
            return b;
        }
        API.to_owned()
    }

    /// `video_id` is a movie `tt…` or an episode `tt…:season:episode`.
    pub async fn track(&self, key: &str, video_id: &str, duration_ms: u64) -> Result<Option<PreviewTrack>, String> {
        let cache_key = format!("{video_id}@{}", duration_ms / 1000);
        if let Some((at, hit)) = self.cache.locked().get(&cache_key) {
            if at.elapsed() < CACHE_TTL {
                return Ok(hit.clone());
            }
        }

        let mut parts = video_id.split(':');
        let imdb = parts.next().filter(|id| id.starts_with("tt")).ok_or("Seekr needs an IMDb id")?;
        let mut query = vec![("duration_ms", duration_ms.to_string())];
        match (parts.next(), parts.next()) {
            (Some(season), Some(episode)) => {
                query.push(("show_imdb_id", imdb.to_owned()));
                query.push(("season", season.to_owned()));
                query.push(("episode", episode.to_owned()));
            }
            _ => query.push(("imdb_id", imdb.to_owned())),
        }

        let res = self
            .http
            .get(format!("{}/sprites", self.api_base()))
            .timeout(Duration::from_secs(12))
            .header("X-API-Key", key)
            .query(&query)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let track = match res.status() {
            s if s.is_success() => {
                let lookup: Lookup = res.json().await.map_err(|e| e.to_string())?;
                let mut vtt = reqwest::Url::parse(&lookup.vtt_url).map_err(|e| e.to_string())?;
                vtt.query_pairs_mut().append_pair("st", "1");
                let res = self
                    .http
                    .get(vtt)
                    .timeout(Duration::from_secs(12))
                    .send()
                    .await
                    .and_then(|r| r.error_for_status())
                    .map_err(|e| e.without_url().to_string())?;
                let vtt = polar_addon::client::read_capped(res, VTT_MAX).await.map_err(|e| e.to_string())?;
                let cues = parse_vtt(&String::from_utf8_lossy(&vtt));
                (!cues.is_empty()).then_some(PreviewTrack { cues, source_duration_ms: lookup.source_duration_ms })
            }
            reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN => {
                return Err("Seekr rejected the API key".into())
            }
            reqwest::StatusCode::NOT_FOUND => None,
            status => return Err(format!("Seekr answered {}", status.as_u16())),
        };
        {
            let mut cache = self.cache.locked();
            if cache.len() >= CACHE_MAX && !cache.contains_key(&cache_key) {
                cache.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
                if cache.len() >= CACHE_MAX {
                    if let Some(oldest) = cache.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone()) {
                        cache.remove(&oldest);
                    }
                }
            }
            cache.insert(cache_key, (Instant::now(), track.clone()));
        }
        Ok(track)
    }

    /// `Some(tier)` when the key is valid.
    pub async fn validate(&self, key: &str) -> Result<Option<String>, String> {
        let v: Validation = self
            .http
            .get(format!("{API}/v1/keys/validate"))
            .timeout(Duration::from_secs(12))
            .header("X-API-Key", key)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        Ok(v.valid.then(|| v.tier.unwrap_or_else(|| "valid".into())))
    }
}

/// Seekr's VTT: timing line, then one payload line `URL#xywh=x,y,w,h`.
fn parse_vtt(vtt: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut lines = vtt.lines().map(str::trim);
    while let Some(line) = lines.next() {
        let Some((start, end)) = line.split_once("-->") else { continue };
        let Some(payload) = lines.by_ref().find(|l| !l.is_empty()) else { break };
        let Some((sheet, frag)) = payload.rsplit_once("#xywh=") else { continue };
        let mut nums = frag.split(',').filter_map(|v| v.trim().parse::<u32>().ok());
        let (Some(x), Some(y), Some(w), Some(h)) = (nums.next(), nums.next(), nums.next(), nums.next()) else {
            continue;
        };
        cues.push(Cue {
            start_ms: parse_time(start.trim()),
            end_ms: parse_time(end.trim()),
            sheet: sheet.to_owned(),
            x,
            y,
            w,
            h,
        });
    }
    cues.sort_by_key(|c| c.start_ms);
    cues
}

/// `HH:MM:SS.mmm` or `MM:SS.mmm` → ms.
fn parse_time(t: &str) -> u64 {
    let mut parts = t.split(':').filter_map(|p| p.parse::<f64>().ok());
    let secs = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(h), Some(m), Some(s), None) => h * 3600.0 + m * 60.0 + s,
        (Some(m), Some(s), None, None) => m * 60.0 + s,
        _ => 0.0,
    };
    (secs * 1000.0).round() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_seekr_vtt() {
        let vtt = "WEBVTT\n\n00:00:00.000 --> 00:00:10.000\nhttps://media.example.com/sheet_000.jpg?sig=a#xywh=0,0,320,180\n\n\
                   00:01:10.500 --> 00:01:20.000\nhttps://media.example.com/sheet_001.jpg?sig=a#xywh=320,180,320,180\n";
        let cues = parse_vtt(vtt);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[1].start_ms, 70_500);
        assert_eq!(cues[1].sheet, "https://media.example.com/sheet_001.jpg?sig=a");
        assert_eq!((cues[1].x, cues[1].y, cues[1].w, cues[1].h), (320, 180, 320, 180));
    }

    #[tokio::test]
    async fn caches_404_only_and_errors_without_caching_on_429_and_5xx() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let sprite_hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = sprite_hits.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let hits_srv = hits_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]);
                    let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                    let (status, body) = if path.contains("tt0000404") {
                        hits_srv.fetch_add(1, Ordering::SeqCst);
                        (404, "{}")
                    } else if path.contains("tt0000429") {
                        hits_srv.fetch_add(1, Ordering::SeqCst);
                        (429, "{}")
                    } else {
                        hits_srv.fetch_add(1, Ordering::SeqCst);
                        (503, "{}")
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} ERR\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        let seekr = Seekr::with_client(reqwest::Client::new());
        *seekr.base_override.locked() = Some(base);

        // 429 and 503 return Err and must NOT populate the cache.
        assert!(seekr.track("k", "tt0000429", 600_000).await.is_err());
        assert!(seekr.track("k", "tt0000503", 600_000).await.is_err());
        assert!(seekr.cache.locked().is_empty());

        // 404 returns Ok(None) and IS cached (second call does not hit server).
        let before = sprite_hits.load(Ordering::SeqCst);
        assert!(seekr.track("k", "tt0000404", 600_000).await.unwrap().is_none());
        assert!(seekr.track("k", "tt0000404", 600_000).await.unwrap().is_none());
        assert_eq!(sprite_hits.load(Ordering::SeqCst), before + 1);
    }
}
