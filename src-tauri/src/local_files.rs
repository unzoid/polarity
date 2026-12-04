//! Video files on this device that the user opened (#204): dropped on the window, picked in the
//! file dialog, or opened again from Recent files. The player opens these and the other videos in
//! their folder (for Next Episode), never a path the page names by itself (`mpv_load`).
//!
//! Recent files are kept in `recent-files.json` in the app's local data folder. They stay on this
//! device: file paths are personal, so they are never synced.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use polar_library::saver::Saver;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::commands::CmdError;
use crate::locks::Locked;

/// What a video file can end in. Anything else dropped on the window is left out.
pub const VIDEO_EXTENSIONS: &[&str] =
    &["mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "flv", "ts", "m2ts", "mts", "mpg", "mpeg", "ogv", "3gp", "vob"];

/// How many recent files are kept.
const RECENT_MAX: usize = 30;

/// Sent with the files dropped on the window, once the player may open them.
pub const DROPPED_EVENT: &str = "local-files://dropped";

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalFile {
    pub path: String,
    /// The file's name, with its extension.
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecentFile {
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    /// Where playback stopped, in seconds.
    #[serde(default)]
    pub position: f64,
    #[serde(default)]
    pub duration: f64,
    /// Unix milliseconds.
    #[serde(default)]
    pub opened_at: u64,
}

pub struct LocalFiles {
    granted: Mutex<HashSet<String>>,
    recent: Arc<Mutex<Vec<RecentFile>>>,
    /// Writes `recent-files.json` off the UI thread and Tokio workers.
    saver: Saver,
}

impl LocalFiles {
    fn load(file: PathBuf) -> Self {
        let recent: Vec<RecentFile> =
            std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let recent = Arc::new(Mutex::new(recent));
        let saver_recent = recent.clone();
        let saver = Saver::spawn(Duration::from_secs(1), move || {
            let json = {
                let list = saver_recent.locked();
                serde_json::to_vec(&*list).map_err(|e| e.to_string())?
            };
            polar_library::saver::write_atomic(&file, &json).map_err(|e| {
                tracing::warn!("recent files weren't saved: {e}");
                e.to_string()
            })
        });
        Self { granted: Mutex::default(), recent, saver }
    }

    /// True when the player may open `path`.
    pub fn owns(&self, path: &str) -> bool {
        self.granted.locked().contains(path)
    }

    /// Flushes any pending `recent-files.json` write synchronously (app exit).
    pub fn flush(&self) {
        self.saver.flush();
    }

    /// The videos among `paths` (a folder stands for the videos in it), which the player may then open.
    fn grant(&self, paths: impl IntoIterator<Item = PathBuf>) -> Vec<LocalFile> {
        let mut files = Vec::new();
        for path in paths {
            if path.is_dir() {
                files.extend(videos_in(&path));
            } else if let Some(f) = video_file(&path) {
                files.push(f);
            }
        }
        let mut granted = self.granted.locked();
        granted.extend(files.iter().map(|f| f.path.clone()));
        files
    }

    fn mark_save(&self, now: bool) {
        if now {
            self.saver.mark_now();
        } else {
            self.saver.mark();
        }
    }
}

pub fn manage(app: &AppHandle) -> tauri::Result<()> {
    let file = app.path().app_local_data_dir()?.join("recent-files.json");
    app.manage(Arc::new(LocalFiles::load(file)));
    Ok(())
}

/// Files dropped on the window: scanned off the UI thread, allowed, then handed to the page.
pub fn dropped(app: &AppHandle, paths: Vec<PathBuf>) {
    let app = app.clone();
    let state = app.state::<Arc<LocalFiles>>().inner().clone();
    tauri::async_runtime::spawn(async move {
        let files = tokio::task::spawn_blocking(move || state.grant(paths)).await.unwrap_or_default();
        if let Err(e) = app.emit(DROPPED_EVENT, files) {
            tracing::warn!("dropped files weren't passed on: {e}");
        }
    });
}

fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTENSIONS.iter().any(|v| v.eq_ignore_ascii_case(e)))
}

fn video_file(path: &Path) -> Option<LocalFile> {
    if !is_video(path) || !path.is_absolute() {
        return None;
    }
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some(LocalFile {
        path: path.to_string_lossy().into_owned(),
        name: path.file_name()?.to_string_lossy().into_owned(),
        size: meta.len(),
    })
}

/// The videos directly in `dir`, in episode order.
fn videos_in(dir: &Path) -> Vec<LocalFile> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<LocalFile> = entries.flatten().filter_map(|e| video_file(&e.path())).collect();
    files.sort_by(|a, b| natural_cmp(&a.name, &b.name));
    files
}

/// Names compared as people number them: "Episode 2" before "Episode 10" (zero heap allocations).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut ia, mut ib) = (0usize, 0usize);
    let (ba, bb) = (a.as_bytes(), b.as_bytes());
    while ia < ba.len() && ib < bb.len() {
        if ba[ia].is_ascii_digit() && bb[ib].is_ascii_digit() {
            let start_a = ia;
            while ia < ba.len() && ba[ia].is_ascii_digit() {
                ia += 1;
            }
            let start_b = ib;
            while ib < bb.len() && bb[ib].is_ascii_digit() {
                ib += 1;
            }
            let ma = a[start_a..ia].trim_start_matches('0');
            let mb = b[start_b..ib].trim_start_matches('0');
            let ord = ma.len().cmp(&mb.len()).then_with(|| ma.cmp(mb));
            if ord != Ordering::Equal {
                return ord;
            }
            continue;
        }
        let ca = a[ia..].chars().next().unwrap();
        let cb = b[ib..].chars().next().unwrap();
        let ord = ca.to_lowercase().cmp(cb.to_lowercase());
        if ord != Ordering::Equal {
            return ord;
        }
        ia += ca.len_utf8();
        ib += cb.len_utf8();
    }
    (ba.len() - ia).cmp(&(bb.len() - ib))
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The system's file dialog; the videos picked (none when it's cancelled).
#[tauri::command]
pub async fn local_pick(app: AppHandle, files: State<'_, Arc<LocalFiles>>) -> Result<Vec<LocalFile>, CmdError> {
    #[cfg(desktop)]
    {
        use tauri_plugin_dialog::DialogExt;
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog().file().set_title("Open video files").add_filter("Videos", VIDEO_EXTENSIONS).pick_files(
            move |picked| {
                let _ = tx.send(picked);
            },
        );
        let picked = rx.await.ok().flatten().unwrap_or_default();
        let paths: Vec<PathBuf> = picked.into_iter().filter_map(|p| p.into_path().ok()).collect();
        let files = files.inner().clone();
        tokio::task::spawn_blocking(move || files.grant(paths)).await.map_err(|e| CmdError::Other(e.to_string()))
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, files);
        Err(CmdError::Unsupported("Opening files isn't available on this device yet.".into()))
    }
}

/// The other videos in the folder of `path` (an opened file), in order, which the player may then open.
#[tauri::command]
pub async fn local_folder(files: State<'_, Arc<LocalFiles>>, path: String) -> Result<Vec<LocalFile>, CmdError> {
    if !files.owns(&path) {
        return Err(CmdError::Unsupported("Only files you opened can be played.".into()));
    }
    let files = files.inner().clone();
    tokio::task::spawn_blocking(move || {
        let dir = Path::new(&path).parent().ok_or_else(|| CmdError::NotFound("This file has no folder.".into()))?;
        let videos = videos_in(dir);
        files.granted.locked().extend(videos.iter().map(|f| f.path.clone()));
        Ok(videos)
    })
    .await
    .map_err(|e| CmdError::Other(e.to_string()))?
}

#[tauri::command(async)]
pub fn local_recent(files: State<'_, Arc<LocalFiles>>) -> Vec<RecentFile> {
    files.recent.locked().clone()
}

/// Open a recent file again; fails when it's no longer on this device.
#[tauri::command]
pub async fn local_reopen(files: State<'_, Arc<LocalFiles>>, path: String) -> Result<LocalFile, CmdError> {
    if !files.recent.locked().iter().any(|r| r.path == path) {
        return Err(CmdError::Unsupported("Only files you opened can be played.".into()));
    }
    let files = files.inner().clone();
    tokio::task::spawn_blocking(move || {
        files
            .grant([PathBuf::from(&path)])
            .pop()
            .ok_or_else(|| CmdError::NotFound("This file is no longer on this device.".into()))
    })
    .await
    .map_err(|e| CmdError::Other(e.to_string()))?
}

/// Where playback of `path` is; `opened` moves it to the top of Recent files.
#[tauri::command]
pub async fn local_seen(
    files: State<'_, Arc<LocalFiles>>,
    path: String,
    position: f64,
    duration: f64,
    opened: bool,
) -> Result<(), CmdError> {
    if !files.owns(&path) {
        return Err(CmdError::Unsupported("Only files you opened can be played.".into()));
    }
    let needs_meta = !files.recent.locked().iter().any(|r| r.path == path);
    let size = if needs_meta {
        tokio::fs::metadata(&path).await.map(|m| m.len()).unwrap_or(0)
    } else {
        0
    };
    {
        let mut recent = files.recent.locked();
        let at = recent.iter().position(|r| r.path == path);
        let mut entry = match at {
            Some(i) => recent.remove(i),
            None => {
                let p = Path::new(&path);
                RecentFile {
                    name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone()),
                    size,
                    path: path.clone(),
                    position: 0.0,
                    duration: 0.0,
                    opened_at: 0,
                }
            }
        };
        if position.is_finite() && position >= 0.0 {
            entry.position = position;
        }
        if duration.is_finite() && duration > 0.0 {
            entry.duration = duration;
        }
        if opened || entry.opened_at == 0 {
            entry.opened_at = now_ms();
            recent.insert(0, entry);
        } else {
            let i = at.unwrap_or(0).min(recent.len());
            recent.insert(i, entry);
        }
        recent.truncate(RECENT_MAX);
    }
    files.mark_save(opened);
    Ok(())
}

/// Take `path` off Recent files, or every file without one.
#[tauri::command]
pub async fn local_forget(files: State<'_, Arc<LocalFiles>>, path: Option<String>) -> Result<(), CmdError> {
    let changed = {
        let mut recent = files.recent.locked();
        let before = recent.len();
        match path {
            Some(p) => recent.retain(|r| r.path != p),
            None => recent.clear(),
        }
        recent.len() != before
    };
    if changed {
        files.mark_save(true);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn episodes_sort_by_number() {
        let mut names = vec!["Show 10.mkv", "show 2.mkv", "Show 1.mkv", "Show 01b.mkv"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, ["Show 1.mkv", "Show 01b.mkv", "show 2.mkv", "Show 10.mkv"]);
    }

    #[test]
    fn only_videos_are_granted() {
        let dir = std::env::temp_dir().join(format!("polar-local-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["b 2.mkv", "b 10.MP4", "notes.txt"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let files = LocalFiles::load(dir.join("recent.json"));
        let got = files.grant([dir.clone(), dir.join("notes.txt"), PathBuf::from("relative.mkv")]);
        let names: Vec<_> = got.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["b 2.mkv", "b 10.MP4"]);
        assert!(files.owns(&got[0].path));
        assert!(!files.owns(&dir.join("notes.txt").to_string_lossy()));
        std::fs::remove_dir_all(dir).ok();
    }
}
