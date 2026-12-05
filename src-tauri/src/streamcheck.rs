//! A look at a stream before the player gets it (`polar_addon::probe`: follow
//! redirects, retry a link that isn't ready, spot placeholder clips). Each step
//! goes to the player's loading screen as a `player://probe` event; the events
//! name hosts only, never the rest of a link.
//!
//! `polar_addon::probe` memoizes successful probes for 45 s so `prepare()` reuses
//! `stream_ready()` results in 0 ms; this layer adds singleflight coalescing across
//! concurrent `stream_ready()` calls AND lets `prepare()` await an in-flight
//! `stream_ready()` for the same `(url, headers)` (when `placeholders == true`) so
//! pressing Play while readiness is in flight never fires a duplicate HTTP request.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use polar_addon::probe::{self, ProbeEvent, Readiness};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::sync::OnceCell;

use crate::commands::CmdError;
use crate::locks::Locked;

#[derive(Hash, PartialEq, Eq, Clone)]
struct ReadyKey {
    url: String,
    headers: Vec<(String, String)>,
}

impl ReadyKey {
    fn new(url: &str, headers: &[(String, String)]) -> Self {
        let mut sorted = headers.to_vec();
        sorted.sort();
        Self { url: url.to_owned(), headers: sorted }
    }
}

fn inflight_ready() -> &'static Mutex<HashMap<ReadyKey, Weak<OnceCell<Readiness>>>> {
    static INFLIGHT: OnceLock<Mutex<HashMap<ReadyKey, Weak<OnceCell<Readiness>>>>> = OnceLock::new();
    INFLIGHT.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Serialize, Clone)]
struct Step<'a> {
    /// The player's id for this check, so it can ignore a previous one's late steps.
    id: u32,
    event: &'a ProbeEvent,
}

/// If a `stream_ready()` check is currently in flight for `(url, headers)` and `placeholders`
/// matches its check mode (`true`), wait for it to finish so it can populate `polar_addon::probe`'s
/// 45 s cache before `prepare()` runs.
async fn await_inflight_ready(url: &str, headers: &[(String, String)], placeholders: bool) -> Option<Readiness> {
    if !placeholders {
        return None;
    }
    let key = ReadyKey::new(url, headers);
    let existing = inflight_ready().locked().get(&key).and_then(Weak::upgrade)?;
    let u = url.to_owned();
    let h = headers.to_vec();
    Some(existing.get_or_init(|| async move { probe::readiness(&u, h).await }).await.clone())
}

async fn run_ready_coalesced<F, Fut>(url: &str, headers: &[(String, String)], run: F) -> Readiness
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Readiness>,
{
    let key = ReadyKey::new(url, headers);
    let cell = {
        let mut map = inflight_ready().locked();
        if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
            existing
        } else {
            if map.len() >= 128 {
                map.retain(|_, w| w.strong_count() > 0);
            }
            let created = Arc::new(OnceCell::new());
            map.insert(key.clone(), Arc::downgrade(&created));
            created
        }
    };
    let result = cell.get_or_init(run).await.clone();
    {
        let mut map = inflight_ready().locked();
        if let Some(weak) = map.get(&key) {
            if weak.strong_count() <= 1 && weak.as_ptr() == Arc::as_ptr(&cell) {
                map.remove(&key);
            }
        }
    }
    result
}

/// The URL the player should open, or why this source won't play.
/// With `id`, every step is reported to the webview. `headers` are the ones
/// the player sends (`polar_player::headers::playback_headers`). `link`: a link the user chose
/// (Watch a Link), not an add-on's stream, so a short video isn't taken for a placeholder (#474).
pub async fn prepare(
    app: &AppHandle,
    url: &str,
    headers: Vec<(String, String)>,
    id: Option<u32>,
    link: bool,
) -> Result<String, CmdError> {
    prepare_with(url, headers, !link, |event| {
        if let Some(id) = id {
            let _ = app.emit("player://probe", Step { id, event: &event });
        }
    })
    .await
}

async fn prepare_with(
    url: &str,
    headers: Vec<(String, String)>,
    placeholders: bool,
    on: impl FnMut(ProbeEvent),
) -> Result<String, CmdError> {
    // Coalesce with an in-flight `stream_ready()` for the same `(url, headers)` (C9) so pressing
    // Play while readiness is still running reuses its cached resolution instead of firing a 2nd RTT.
    let _ = await_inflight_ready(url, &headers, placeholders).await;
    probe::prepare(url, headers, placeholders, on).await.map_err(CmdError::Source)
}

/// The same check for the built-in (WebView) player; `mpv_load` runs it itself.
#[tauri::command]
/// `<video>` can't send the add-on's headers itself, so a source that needs them
/// passes here and may still be refused when the page opens it.
pub async fn stream_probe(
    app: AppHandle,
    url: String,
    probe_id: Option<u32>,
    headers: Option<HashMap<String, String>>,
    link: Option<bool>,
) -> Result<String, CmdError> {
    // The torrent engine's own link needs no check.
    if !polar_player::allow::is_web_url(&url) || crate::torrent::owns(&app, &url) {
        return Ok(url);
    }
    let headers = polar_player::headers::playback_headers(&headers.unwrap_or_default());
    prepare(&app, &url, headers, probe_id, link.unwrap_or(false)).await
}

/// Whether a source's link would start now (#21): one look ahead of time, for the source lists.
/// The same first request pressing Play makes; no retries, a short deadline.
/// Coalesces concurrent checks for the same `(url, headers)` and populates `polar_addon::probe`'s
/// 45 s cache so pressing Play reuses the resolved CDN URL in 0 ms.
#[tauri::command]
pub async fn stream_ready(url: String, headers: Option<HashMap<String, String>>) -> Readiness {
    if !polar_player::allow::is_web_url(&url) {
        return Readiness::Unchecked;
    }
    let headers = polar_player::headers::playback_headers(&headers.unwrap_or_default());
    let u = url.clone();
    let h = headers.clone();
    run_ready_coalesced(&url, &headers, || async move { probe::readiness(&u, h).await }).await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn prepare_coalesces_with_inflight_stream_ready_when_placeholders_enabled() {
        let url = "https://streamcheck-coalesce.example.invalid/video.mkv";
        let headers = vec![("Referer".to_owned(), "https://example.invalid".to_owned())];
        let hits = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());

        let ready_task = {
            let headers = headers.clone();
            let hits = Arc::clone(&hits);
            let started = Arc::clone(&started);
            let release = Arc::clone(&release);
            tokio::spawn(async move {
                run_ready_coalesced(url, &headers, || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    started.notify_one();
                    release.notified().await;
                    Readiness::Ready { ms: 42 }
                })
                .await
            })
        };

        started.notified().await;
        // With placeholders == false (Watch a Link), does not coalesce onto stream_ready.
        assert!(await_inflight_ready(url, &headers, false).await.is_none());

        // With placeholders == true, waits for the in-flight stream_ready without starting a 2nd probe.
        let waiter = {
            let headers = headers.clone();
            tokio::spawn(async move { await_inflight_ready(url, &headers, true).await })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiter.is_finished(), "prepare should wait for in-flight stream_ready");

        release.notify_one();
        let (r1, r2) = tokio::join!(ready_task, waiter);
        assert_eq!(r1.unwrap(), Readiness::Ready { ms: 42 });
        assert_eq!(r2.unwrap(), Some(Readiness::Ready { ms: 42 }));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn stream_ready_and_prepare_issue_single_http_request() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(AtomicUsize::new(0));
        let req_count = Arc::clone(&requests);

        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let req_count = Arc::clone(&req_count);
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let _ = sock.read(&mut buf).await;
                    req_count.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    let body = b"\x1a\x45\xdf\xa3"; // EBML Matroska header
                    let resp = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nContent-Range: bytes 0-3/50000000\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                });
            }
        });

        let url = format!("http://{addr}/silver-harbor.mkv");
        let ready = tokio::spawn({
            let url = url.clone();
            async move { stream_ready(url, None).await }
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        let prepared = prepare_with(&url, Vec::new(), true, |_| {}).await.unwrap();

        let readiness = ready.await.unwrap();
        assert!(matches!(readiness, Readiness::Ready { .. }), "expected Ready, got {readiness:?}");
        assert_eq!(prepared, url);
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        server.abort();
    }
}
