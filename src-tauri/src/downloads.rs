//! Tauri command & platform folder-picker wrapper over [`polar_app::downloads::DownloadsManager`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use polar_addon::Stream;
use polar_app::downloads::{part_path, DownloadsManager, StartDownloadRequest};
use polar_app::platform::NoopEventSink;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::commands::{resolve, CmdError, Playable, Result};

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

type Shared<'a> = State<'a, Arc<Downloads>>;

#[tauri::command(async)]
pub fn downloads_list(downloads: Shared<'_>) -> Vec<Download> {
    downloads.list()
}

#[tauri::command]
pub async fn download_start(downloads: Shared<'_>, req: DownloadRequest) -> Result<Download> {
    let url = match resolve(req.stream.clone()) {
        Playable::Url { url } if !is_local(&url) => url,
        Playable::Url { .. } => return Err(CmdError::Unsupported("This is already on your device.".into())),
        Playable::External { .. } => {
            return Err(CmdError::Unsupported("This source plays in a browser and can't be downloaded.".into()))
        }
        Playable::Torrent {} => {
            return Err(CmdError::Unsupported("Torrent sources play in the player but can't be downloaded yet.".into()))
        }
        Playable::Unsupported { reason } => return Err(CmdError::Unsupported(reason)),
    };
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
        url,
        headers: proxy_headers(&req.stream),
    };
    Ok(downloads.inner().start(start_req)?)
}

#[tauri::command(async)]
pub fn download_pause(downloads: Shared<'_>, id: String) {
    downloads.pause(&id);
}

#[tauri::command]
pub async fn download_resume(downloads: Shared<'_>, id: String) -> Result<()> {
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
    if cfg!(target_os = "ios") {
        return Err(CmdError::Unsupported("Downloads stay in the app's own folder on this device.".into()));
    }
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

pub fn manage(app: &AppHandle, app_data: &Path) -> tauri::Result<()> {
    let state = app.path().app_local_data_dir()?.join("downloads");
    #[cfg(not(target_os = "ios"))]
    let dir = app.path().video_dir().map(|v| v.join("Polarity")).unwrap_or_else(|_| state.clone());
    #[cfg(target_os = "ios")]
    let dir = ios_dir(&state);
    let legacy = app_data.join("downloads");
    let mgr = DownloadsManager::open_deferred(
        &state,
        dir,
        Some(&legacy),
        Arc::new(NoopEventSink),
        Some(Arc::new(crate::disk::is_disk_full)),
    );
    let bg = mgr.clone();
    tauri::async_runtime::spawn_blocking(move || bg.reconcile_missing_files());
    app.manage(mgr);
    Ok(())
}

#[cfg(target_os = "ios")]
fn ios_dir(state: &Path) -> PathBuf {
    extern "C" {
        fn polar_exclude_from_backup(path: *const std::ffi::c_char) -> std::ffi::c_int;
    }
    let _ = std::fs::create_dir_all(state);
    match std::ffi::CString::new(state.to_string_lossy().as_bytes()) {
        Ok(path) if unsafe { polar_exclude_from_backup(path.as_ptr()) } == 1 => {}
        _ => tracing::warn!("downloads may be backed up: couldn't exclude their folder"),
    }
    state.to_path_buf()
}
