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

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub mod anime_lists;
pub mod aniskip;
pub mod catalog;
pub mod fillers;
pub mod season_labels;

pub use anime_lists::{AnimeKey, AnimeLists, AnimeMapping};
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

/// Replaces `path` via a sibling `.tmp` file so a crash never leaves a half-written cache.
pub(crate) async fn write_atomic(path: &Path, bytes: &[u8]) {
    if let Some(dir) = path.parent() {
        let _ = tokio::fs::create_dir_all(dir).await;
    }
    let tmp = path.with_extension("json.tmp");
    if tokio::fs::write(&tmp, bytes).await.is_ok() {
        let _ = tokio::fs::rename(&tmp, path).await;
    }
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
