//! A look at a stream before the player gets it (`polar_addon::probe`: follow
//! redirects, retry a link that isn't ready, spot placeholder clips). Each step
//! goes to the player's loading screen as a `player://probe` event; the events
//! name hosts only, never the rest of a link.
//!
//! `polar_addon::probe` memoizes successful probes for 45 s so `prepare()` reuses
//! `stream_ready()` results in 0 ms; this layer adds singleflight coalescing across
//! concurrent `stream_ready()` calls for the same `(url, headers)`.

use std::collections::HashMap;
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
    probe::prepare(url, headers, !link, |event| {
        if let Some(id) = id {
            let _ = app.emit("player://probe", Step { id, event: &event });
        }
    })
    .await
    .map_err(CmdError::Source)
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
    let key = ReadyKey::new(&url, &headers);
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
    let result = cell
        .get_or_init(|| async move { probe::readiness(&url, headers).await })
        .await
        .clone();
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
