//! Anime data the app fetches itself rather than from an addon, with what it
//! keeps of it on disk. Tauri-free, so it is tested here; `src-tauri` gives it
//! a cache folder and exposes it as commands.
//!
//! - [`fillers`]: which episodes are filler or recap (Jikan, then
//!   animefillerlist.com), cached for a day in one JSON file.
//! - [`anime_lists`]: Fribb/anime-lists, the local O(1) cross-id and franchise
//!   index, downloaded once and refreshed weekly.
//! - [`catalog`]: Show-first anime catalog, seasonal feeds, schedules, browse
//!   and lazy character details powered by AniList GraphQL with persistent disk cache.

use std::time::{SystemTime, UNIX_EPOCH};

pub mod anime_lists;
pub mod aniskip;
pub mod catalog;
pub mod fillers;
pub mod season_labels;

pub use anime_lists::{AnimeIndexRef, AnimeKey, AnimeLists, AnimeMapping, CardMapping};
pub use aniskip::{AniSkip, AniSkipSegments, SkipInterval};
pub use catalog::{
    AnimeAiring, AnimeBrowsePage, AnimeBrowseQuery, AnimeCatalog, AnimeCharacter, AnimeExternalLink, AnimeHome,
    AnimeItem, AnimeRanking, AnimeRichDetails, AnimeShowInfo, AnimeTag, AnimeTitle, AnimeVoiceActor, JikanEpisode,
};
pub use fillers::{EpisodeFlags, Fillers, Source};
pub use season_labels::{distinct_labels, filler_slug};

pub(crate) fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Streaming byte-capped HTTP response body reader shared across `polar-anime` clients.
pub(crate) async fn read_response_capped(mut res: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>, String> {
    if let Some(len) = res.content_length() {
        if len > max_bytes as u64 {
            return Err(format!("response exceeds {max_bytes} bytes"));
        }
    }
    const PREALLOC_CAP: usize = 256 << 10;
    let init = res.content_length().map_or(16 << 10, |n| (n as usize).min(PREALLOC_CAP)).min(max_bytes);
    let mut out = Vec::with_capacity(init);
    while let Some(chunk) = res.chunk().await.map_err(|e| e.to_string())? {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("response exceeds {max_bytes} bytes"));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Sync byte-capped disk reader using `Read::take(max_bytes + 1)` so corrupted/oversized cache
/// files cannot trigger unbounded allocations.
pub(crate) fn read_file_capped(path: &std::path::Path, max_bytes: usize) -> Option<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let meta_len = file.metadata().ok().map(|m| m.len());
    if meta_len.is_some_and(|len| len > max_bytes as u64) {
        return None;
    }
    let cap = meta_len.map_or(0, |n| (n as usize).min(max_bytes).min(1 << 20));
    let mut out = Vec::with_capacity(cap);
    file.take((max_bytes as u64).saturating_add(1)).read_to_end(&mut out).ok()?;
    if out.len() > max_bytes {
        return None;
    }
    Some(out)
}

/// Async byte-capped disk reader using `AsyncReadExt::take(max_bytes + 1)`.
pub(crate) async fn read_file_capped_async(path: &std::path::Path, max_bytes: usize) -> Option<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let file = tokio::fs::File::open(path).await.ok()?;
    let meta_len = file.metadata().await.ok().map(|m| m.len());
    if meta_len.is_some_and(|len| len > max_bytes as u64) {
        return None;
    }
    let cap = meta_len.map_or(0, |n| (n as usize).min(max_bytes).min(1 << 20));
    let mut out = Vec::with_capacity(cap);
    file.take((max_bytes as u64).saturating_add(1)).read_to_end(&mut out).await.ok()?;
    if out.len() > max_bytes {
        return None;
    }
    Some(out)
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    pub async fn serve(route: impl Fn(&str) -> (u16, String) + Send + Sync + 'static) -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let (route, counter) = (Arc::new(route), hits.clone());
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let (route, counter) = (route.clone(), counter.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    counter.fetch_add(1, Ordering::SeqCst);
                    let (status, body) = route(&path);
                    let res = format!(
                        "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(res.as_bytes()).await;
                });
            }
        });
        (base, hits)
    }

    pub fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("polar-anime-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }
}
