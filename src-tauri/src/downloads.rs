//! Tauri command & platform folder-picker wrapper over [`polar_app::downloads::DownloadsManager`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use polar_addon::net_guard::{
    is_always_blocked_url, is_blocked_error, is_non_public_host_literal, is_redirect_blocked, NoMetadataIpResolver,
    PublicIpResolver, DEFAULT_DNS_TIMEOUT,
};
use polar_addon::Stream;
use polar_app::downloads::{part_path, DownloadsManager, StartDownloadRequest};
use polar_app::platform::EventSink;
use reqwest::{header, Url};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::commands::{is_local_or_unc, resolve, CmdError, Playable, Result};
use crate::local_files::LocalFiles;

#[cfg(test)]
pub use polar_app::downloads::DownloadState;
pub use polar_app::downloads::{is_local, DownloadItem as Download, DownloadsManager as Downloads};

/// What the UI sends to start a download: the title as its cards draw it, and the source.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRequest {
    pub meta_id: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub video_id: String,
    pub name: String,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    pub thumbnail: Option<String>,
    pub quality: String,
    pub stream: Stream,
}

fn proxy_headers(stream: &Stream) -> HashMap<String, String> {
    stream
        .behavior_hints
        .as_ref()
        .and_then(|h| h.pointer("/proxyHeaders/request")?.as_object())
        .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect())
        .unwrap_or_default()
}

const MAX_DOWNLOAD_REDIRECTS: usize = 10;
const DOWNLOAD_PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(12);

fn build_preflight_client(public_only: bool) -> reqwest::Client {
    let builder = reqwest::Client::builder()
        .user_agent("mpv")
        .connect_timeout(DEFAULT_DNS_TIMEOUT)
        .timeout(DOWNLOAD_PREFLIGHT_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none());
    let builder = if public_only {
        builder.dns_resolver(Arc::new(PublicIpResolver::default()))
    } else {
        builder.dns_resolver(Arc::new(NoMetadataIpResolver::default()))
    };
    builder.build().expect("download preflight http client")
}

fn preflight_client(public_only: bool) -> &'static reqwest::Client {
    static PUBLIC: OnceLock<reqwest::Client> = OnceLock::new();
    static LOCAL: OnceLock<reqwest::Client> = OnceLock::new();
    if public_only {
        PUBLIC.get_or_init(|| build_preflight_client(true))
    } else {
        LOCAL.get_or_init(|| build_preflight_client(false))
    }
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme() && a.host_str() == b.host_str() && a.port_or_known_default() == b.port_or_known_default()
}

fn is_sensitive_auth_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("cookie")
        || name.eq_ignore_ascii_case("proxy-authorization")
}

fn parse_download_url(url: &str) -> Result<Url> {
    if !polar_player::allow::is_web_url(url) {
        return Err(CmdError::Unsupported("Only direct HTTP/HTTPS video sources can be downloaded.".into()));
    }
    let parsed = Url::parse(url.trim()).map_err(|_| CmdError::Unsupported("The source link isn't valid.".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(CmdError::Unsupported("Only direct HTTP/HTTPS video sources can be downloaded.".into()));
    }
    if is_always_blocked_url(&parsed) {
        return Err(CmdError::Unsupported("The source points to a blocked address. Choose another source.".into()));
    }
    Ok(parsed)
}

#[derive(Debug)]
struct ResolvedDownload {
    url: String,
    cross_origin: bool,
}

fn filter_download_headers(mut headers: HashMap<String, String>, cross_origin: bool) -> HashMap<String, String> {
    if cross_origin {
        headers.retain(|k, _| !is_sensitive_auth_header(k));
    }
    headers
}

/// Validates the download URL and resolves its redirect chain with DNS pinning and
/// public-to-private / metadata SSRF protection before handing the resolved URL to `DownloadsManager`.
async fn validate_and_resolve_download_url(url: &str, headers: &[(String, String)]) -> Result<ResolvedDownload> {
    let start = parse_download_url(url)?;
    let origin_is_local = is_non_public_host_literal(&start);
    let client = preflight_client(!origin_is_local);
    let mut start_non_public: Option<bool> = origin_is_local.then_some(true);
    let mut current = start.clone();
    let mut hops = 0usize;
    let mut crossed_origin = false;

    loop {
        let mut req = client.get(current.clone()).header(header::RANGE, "bytes=0-0");
        let cross_origin = crossed_origin || !same_origin(&start, &current);
        for (k, v) in headers {
            if cross_origin && is_sensitive_auth_header(k) {
                continue;
            }
            req = req.header(k.as_str(), v.as_str());
        }
        let res = match req.send().await {
            Ok(r) => r,
            Err(e) if is_blocked_error(&e) => {
                return Err(CmdError::Unsupported(
                    "The source points to a blocked address. Choose another source.".into(),
                ));
            }
            Err(_) => {
                return Err(CmdError::Upstream("Couldn't reach the source to start the download.".into()));
            }
        };
        let next = res
            .status()
            .is_redirection()
            .then(|| res.headers().get(header::LOCATION)?.to_str().ok().and_then(|l| current.join(l).ok()))
            .flatten();
        let Some(next) = next else {
            return Ok(ResolvedDownload { url: current.into(), cross_origin });
        };
        if !matches!(next.scheme(), "http" | "https") {
            return Err(CmdError::Unsupported(
                "The source redirected to an unsupported link. Choose another source.".into(),
            ));
        }
        if is_redirect_blocked(&start, &mut start_non_public, &next, DEFAULT_DNS_TIMEOUT).await {
            return Err(CmdError::Unsupported(
                "The source redirected to a private or blocked address. Choose another source.".into(),
            ));
        }
        hops += 1;
        if hops > MAX_DOWNLOAD_REDIRECTS {
            return Err(CmdError::Unsupported("The source redirected too many times. Choose another source.".into()));
        }
        if !same_origin(&start, &next) {
            crossed_origin = true;
        }
        current = next;
    }
}

type Shared<'a> = State<'a, Arc<Downloads>>;

#[tauri::command(async)]
pub fn downloads_list(downloads: Shared<'_>) -> Vec<Download> {
    downloads.list()
}

#[tauri::command]
pub async fn download_start(
    downloads: Shared<'_>,
    local_files: State<'_, Arc<LocalFiles>>,
    req: DownloadRequest,
) -> Result<Download> {
    if let Some(raw_url) = req.stream.url.as_deref().filter(|u| !u.trim().is_empty()) {
        if is_local_or_unc(raw_url) {
            if downloads.owns(raw_url) || local_files.owns(raw_url) {
                return Err(CmdError::Unsupported("This is already on your device.".into()));
            }
            return Err(CmdError::Unsupported("This file isn't available to Polarity.".into()));
        }
    }
    let url = match resolve(req.stream.clone()) {
        Playable::Url { url } if !is_local_or_unc(&url) => url,
        Playable::Url { .. } => return Err(CmdError::Unsupported("This is already on your device.".into())),
        Playable::External { .. } => {
            return Err(CmdError::Unsupported("This source plays in a browser and can't be downloaded.".into()))
        }
        Playable::Torrent {} => {
            return Err(CmdError::Unsupported("Torrent sources play in the player but can't be downloaded yet.".into()))
        }
        Playable::Unsupported { reason } => return Err(CmdError::Unsupported(reason)),
    };
    let raw_headers = proxy_headers(&req.stream);
    let playback_headers = polar_player::headers::playback_headers(&raw_headers);
    let resolved = validate_and_resolve_download_url(&url, &playback_headers).await?;
    let headers = filter_download_headers(raw_headers, resolved.cross_origin);
    let start_req = StartDownloadRequest {
        meta_id: req.meta_id,
        ty: req.ty,
        video_id: req.video_id,
        name: req.name,
        poster: req.poster,
        background: req.background,
        logo: req.logo,
        season: req.season,
        episode: req.episode,
        episode_title: req.episode_title,
        thumbnail: req.thumbnail,
        quality: req.quality,
        url: resolved.url,
        headers,
    };
    Ok(downloads.inner().start(start_req)?)
}

#[tauri::command(async)]
pub fn download_pause(downloads: Shared<'_>, id: String) {
    downloads.pause(&id);
}

#[tauri::command]
pub async fn download_resume(downloads: Shared<'_>, id: String) -> Result<()> {
    if let Some(item) = downloads.get(&id) {
        let playback_headers = polar_player::headers::playback_headers(&item.headers);
        let _ = validate_and_resolve_download_url(&item.url, &playback_headers).await?;
    }
    downloads.inner().resume(&id);
    Ok(())
}

/// Show a download's file in Explorer / Finder. By id, so the webview can't point it anywhere else.
#[tauri::command]
pub async fn download_reveal(downloads: Shared<'_>, id: String) -> Result<()> {
    let file = downloads.get(&id).map(|d| d.file).ok_or_else(|| CmdError::NotFound("No such download.".into()))?;
    tokio::task::spawn_blocking(move || {
        // Unfinished, it is still the `.part` file.
        let shown = [PathBuf::from(&file), part_path(&file)]
            .into_iter()
            .find(|p| p.exists())
            .ok_or_else(|| CmdError::NotFound("The file isn't there any more.".into()))?;
        tauri_plugin_opener::reveal_item_in_dir(&shown).map_err(|e| CmdError::Other(e.to_string()))
    })
    .await
    .map_err(|e| CmdError::Other(e.to_string()))?
}

#[derive(Debug, Serialize)]
pub struct Storage {
    dir: String,
    free: Option<u64>,
    custom: bool,
}

fn storage(downloads: &Downloads) -> Storage {
    let dir = downloads.dir();
    Storage { dir: dir.display().to_string(), free: crate::disk::free_bytes(&dir), custom: downloads.is_custom_dir() }
}

#[tauri::command]
pub async fn downloads_storage(downloads: Shared<'_>) -> Result<Storage> {
    let downloads = downloads.inner().clone();
    Ok(tokio::task::spawn_blocking(move || storage(&downloads)).await.unwrap_or_else(|_| Storage {
        dir: String::new(),
        free: None,
        custom: false,
    }))
}

#[derive(Debug, Clone, Serialize)]
pub struct Volume {
    path: String,
    label: String,
}

#[tauri::command]
pub async fn downloads_volumes(app: AppHandle) -> Vec<Volume> {
    tokio::task::spawn_blocking(move || volumes(&app)).await.unwrap_or_default()
}

#[cfg(target_os = "android")]
fn volumes(app: &AppHandle) -> Vec<Volume> {
    let id = app.config().identifier.clone();
    let Ok(entries) = std::fs::read_dir("/storage") else { return Vec::new() };
    let mut found: Vec<Volume> = entries
        .flatten()
        .filter(|e| !matches!(e.file_name().to_str(), Some("emulated" | "self")))
        .map(|e| e.path().join("Android").join("data").join(&id).join("files"))
        .filter(|p| p.is_dir())
        .map(|p| Volume { path: p.display().to_string(), label: "SD card".into() })
        .collect();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    if found.len() > 1 {
        for (i, v) in found.iter_mut().enumerate() {
            v.label = format!("SD card {}", i + 1);
        }
    }
    found
}

#[cfg(not(target_os = "android"))]
fn volumes(_: &AppHandle) -> Vec<Volume> {
    Vec::new()
}

#[tauri::command]
pub async fn downloads_set_folder(app: AppHandle, downloads: Shared<'_>, dir: Option<String>) -> Result<Storage> {
    let downloads = downloads.inner().clone();
    tokio::task::spawn_blocking(move || {
        if let Some(dir) = &dir {
            if !volumes(&app).iter().any(|v| v.path == *dir) {
                return Err(CmdError::Unsupported("Choose a folder from the list.".into()));
            }
        }
        downloads.set_folder(dir.map(PathBuf::from)).map_err(CmdError::Save)?;
        Ok(storage(&downloads))
    })
    .await
    .map_err(|e| CmdError::Other(e.to_string()))?
}

#[tauri::command]
pub async fn downloads_pick_folder(app: AppHandle, downloads: Shared<'_>) -> Result<Option<Storage>> {
    #[cfg(desktop)]
    {
        use tauri_plugin_dialog::DialogExt;
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog().file().set_title("Download folder").set_directory(downloads.dir()).pick_folder(move |picked| {
            let _ = tx.send(picked);
        });
        let Some(picked) = rx.await.ok().flatten().and_then(|p| p.into_path().ok()) else { return Ok(None) };
        let downloads = downloads.inner().clone();
        let st = tokio::task::spawn_blocking(move || {
            downloads.set_folder(Some(picked)).map_err(CmdError::Save)?;
            Ok::<Storage, CmdError>(storage(&downloads))
        })
        .await
        .map_err(|e| CmdError::Other(e.to_string()))??;
        Ok(Some(st))
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, downloads);
        Err(CmdError::Unsupported("Choosing a folder isn't available on this device.".into()))
    }
}

#[tauri::command]
pub async fn download_remove(downloads: Shared<'_>, id: String) -> Result<()> {
    let downloads = downloads.inner().clone();
    tokio::task::spawn_blocking(move || {
        downloads.delete(&id);
    })
    .await
    .map_err(|e| CmdError::Other(e.to_string()))?;
    Ok(())
}

pub fn manage(app: &AppHandle, app_data: &Path, events: Arc<dyn EventSink>) -> tauri::Result<Arc<Downloads>> {
    let state = app.path().app_local_data_dir()?.join("downloads");
    let dir = app.path().video_dir().map(|v| v.join("Polarity")).unwrap_or_else(|_| state.clone());
    let legacy = app_data.join("downloads");
    let mgr =
        DownloadsManager::open_deferred(&state, dir, Some(&legacy), events, Some(Arc::new(crate::disk::is_disk_full)));
    let bg = mgr.clone();
    tauri::async_runtime::spawn_blocking(move || bg.reconcile_missing_files());
    app.manage(mgr.clone());
    Ok(mgr)
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    #[test]
    fn parse_download_url_blocks_metadata_unspecified_and_non_web() {
        for bad in [
            "file:///etc/passwd",
            "//host/share/video.mkv",
            r"\\host\share\video.mkv",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.100.100.200/latest/meta-data/",
            "http://[fd00:ec2::254]/latest/meta-data/",
            "http://[fe80::1]/video.mkv",
            "http://0.1.2.3/video.mkv",
            "http://metadata.goog/computeMetadata/v1/",
            "http://metadata.google.internal/computeMetadata/v1/",
        ] {
            assert!(parse_download_url(bad).is_err(), "expected download url to reject {bad}");
        }
        assert!(parse_download_url("https://cdn.example.com/video.mkv").is_ok());
        assert!(parse_download_url("http://192.168.1.20:8096/video.mkv").is_ok());
        assert!(parse_download_url("http://127.0.0.1:8080/video.mkv").is_ok());
    }

    #[tokio::test]
    async fn download_preflight_blocks_redirects_to_metadata_and_non_http() {
        for location in [
            "http://169.254.169.254/latest/meta-data/",
            "http://100.100.100.200/latest/meta-data/",
            "http://[fd00:ec2::254]/latest/meta-data/",
            "http://0.1.2.3/secret",
            "http://metadata.goog/computeMetadata/v1/",
            "file:///etc/passwd",
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let loc = location.to_owned();
            let srv = tokio::spawn(async move {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let _ = sock.read(&mut buf).await;
                    let resp = format!(
                        "HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            });
            let url = format!("http://{addr}/start.mkv");
            let err = validate_and_resolve_download_url(&url, &[]).await.expect_err("redirect must be blocked");
            assert!(matches!(err, CmdError::Unsupported(_)), "unexpected err for {location}: {err}");
            srv.abort();
        }
    }

    #[tokio::test]
    async fn download_preflight_strips_auth_headers_on_cross_origin_redirect_and_preserves_same_origin() {
        // Cross-origin redirect (different port): strips sensitive auth headers in both preflight and StartDownloadRequest.
        let final_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let final_addr = final_listener.local_addr().unwrap();
        let (hdr_tx, hdr_rx) = tokio::sync::oneshot::channel::<String>();
        let final_srv = tokio::spawn(async move {
            if let Ok((mut sock, _)) = final_listener.accept().await {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let _ = hdr_tx.send(String::from_utf8_lossy(&buf[..n]).into_owned());
                let resp = "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx";
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        let target = format!("http://{final_addr}/movie.mkv");

        let redir_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let redir_addr = redir_listener.local_addr().unwrap();
        let target_clone = target.clone();
        let redir_srv = tokio::spawn(async move {
            if let Ok((mut sock, _)) = redir_listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: {target_clone}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let raw_headers = HashMap::from([
            ("Authorization".to_owned(), "Bearer secret-token".to_owned()),
            ("Cookie".to_owned(), "sid=abc".to_owned()),
            ("Proxy-Authorization".to_owned(), "Basic xyz".to_owned()),
            ("Referer".to_owned(), "https://addon.example.com/".to_owned()),
        ]);
        let preflight_headers: Vec<(String, String)> =
            raw_headers.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let start = format!("http://{redir_addr}/resolve");
        let resolved = validate_and_resolve_download_url(&start, &preflight_headers)
            .await
            .expect("local cross-origin redirect allowed");
        assert_eq!(resolved.url, target);
        assert!(resolved.cross_origin);

        let received = hdr_rx.await.unwrap().to_ascii_lowercase();
        assert!(!received.contains("authorization:"), "preflight leaked auth header: {received}");
        assert!(!received.contains("cookie:"), "preflight leaked cookie header: {received}");
        assert!(!received.contains("proxy-authorization:"), "preflight leaked proxy-auth header: {received}");
        assert!(received.contains("referer:"), "preflight dropped non-auth header: {received}");

        let filtered = filter_download_headers(raw_headers.clone(), resolved.cross_origin);
        assert!(!filtered.contains_key("Authorization"));
        assert!(!filtered.contains_key("Cookie"));
        assert!(!filtered.contains_key("Proxy-Authorization"));
        assert_eq!(filtered.get("Referer").map(String::as_str), Some("https://addon.example.com/"));
        final_srv.abort();
        redir_srv.abort();

        // Same-origin redirect (same host + port): preserves sensitive auth headers.
        let same_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let same_addr = same_listener.local_addr().unwrap();
        let (same_tx, same_rx) = tokio::sync::oneshot::channel::<String>();
        let same_srv = tokio::spawn(async move {
            let mut same_tx = Some(same_tx);
            for _ in 0..2 {
                let Ok((mut sock, _)) = same_listener.accept().await else { break };
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                if req.starts_with("GET /start ") {
                    let resp =
                        "HTTP/1.1 302 Found\r\nLocation: /final.mkv\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else {
                    if let Some(tx) = same_tx.take() {
                        let _ = tx.send(req);
                    }
                    let resp = "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx";
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            }
        });
        let same_start = format!("http://{same_addr}/start");
        let same_resolved = validate_and_resolve_download_url(&same_start, &preflight_headers)
            .await
            .expect("same-origin redirect allowed");
        assert_eq!(same_resolved.url, format!("http://{same_addr}/final.mkv"));
        assert!(!same_resolved.cross_origin);

        let same_received = same_rx.await.unwrap().to_ascii_lowercase();
        assert!(same_received.contains("authorization: bearer secret-token"), "same-origin must keep auth header");
        assert!(same_received.contains("cookie: sid=abc"), "same-origin must keep cookie header");
        let preserved = filter_download_headers(raw_headers, same_resolved.cross_origin);
        assert_eq!(preserved.get("Authorization").map(String::as_str), Some("Bearer secret-token"));
        assert_eq!(preserved.get("Cookie").map(String::as_str), Some("sid=abc"));
        assert_eq!(preserved.get("Proxy-Authorization").map(String::as_str), Some("Basic xyz"));
        same_srv.abort();
    }
}
