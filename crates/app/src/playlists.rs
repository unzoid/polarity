//! Per-profile named playlists (`playlists.json`) with tombstone tracking, LWW sync merge,
//! and binary packing via `polar_account::encode_playlist_items` / `decode_playlist_items`
//! (`src/lib/library/playlists.ts`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use polar_account::{
    decode_playlist_items, encode_playlist_items, from_pg_hex, to_pg_hex, PlaylistRef, RemotePlaylist,
};
use polar_library::opened::{self, Opened};
use polar_library::saver::write_atomic;
use serde::{Deserialize, Serialize};

use crate::core::AppError;
use crate::locks::Locked;
use crate::store::{now, LOCAL_SPACE};

pub const MAX_PLAYLISTS: usize = 100;
pub const MAX_PLAYLIST_ITEMS: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistItem {
    pub id: String,
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub items: Vec<PlaylistItem>,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    /// Unknown future-version binary payload (Postgres `\x` hex) preserved untouched (critique H5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packed: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistSpace {
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub dirty: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pulled_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistsFile {
    #[serde(default)]
    spaces: HashMap<String, PlaylistSpace>,
}

pub struct PlaylistsStore {
    path: PathBuf,
    file: Mutex<PlaylistsFile>,
}

impl PlaylistsStore {
    pub fn open(data_dir: &Path) -> Self {
        let path = data_dir.join("playlists.json");
        let file = match opened::open::<PlaylistsFile>(std::fs::read(&path)) {
            Opened::Data(f) => f,
            _ => PlaylistsFile::default(),
        };
        Self { path, file: Mutex::new(file) }
    }

    fn save(&self, snapshot: &PlaylistsFile) -> Result<(), AppError> {
        let bytes = serde_json::to_vec(snapshot).map_err(|e| AppError::Storage(e.to_string()))?;
        write_atomic(&self.path, &bytes).map_err(|e| AppError::Storage(e.to_string()))
    }

    /// Count of visible (non-deleted) playlists for `space` without cloning.
    pub fn count(&self, space: &str) -> usize {
        self.file
            .locked()
            .spaces
            .get(space)
            .map(|s| s.playlists.iter().filter(|p| !p.deleted).count())
            .unwrap_or(0)
    }

    /// Visible (non-deleted) playlists for `space`, newest updated first.
    pub fn list(&self, space: &str) -> Vec<Playlist> {
        let file = self.file.locked();
        let Some(s) = file.spaces.get(space) else { return Vec::new() };
        let mut out: Vec<Playlist> = s.playlists.iter().filter(|p| !p.deleted).cloned().collect();
        out.sort_by_key(|p| std::cmp::Reverse(p.updated_at));
        out
    }

    pub fn create(&self, space: &str, name: &str, first: Option<PlaylistItem>) -> Result<Playlist, AppError> {
        let trimmed: String = name.trim().chars().take(60).collect();
        let final_name = if trimmed.is_empty() { "Untitled Playlist".into() } else { trimmed };
        let mut file = self.file.locked();
        let s = file.spaces.entry(space.to_owned()).or_default();
        let live = s.playlists.iter().filter(|p| !p.deleted).count();
        if live >= MAX_PLAYLISTS {
            return Err(AppError::Invalid(format!("A profile can have up to {MAX_PLAYLISTS} playlists.")));
        }
        let playlist = Playlist {
            id: uuid::Uuid::new_v4().to_string(),
            name: final_name,
            items: first.into_iter().collect(),
            updated_at: now(),
            deleted: false,
            packed: None,
        };
        s.dirty.push(playlist.id.clone());
        s.playlists.push(playlist.clone());
        let snapshot = file.clone();
        drop(file);
        self.save(&snapshot)?;
        Ok(playlist)
    }

    pub fn rename(&self, space: &str, id: &str, name: &str) -> Result<bool, AppError> {
        let trimmed: String = name.trim().chars().take(60).collect();
        if trimmed.is_empty() {
            return Ok(false);
        }
        self.mutate(space, id, |p| {
            if p.name == trimmed {
                return false;
            }
            p.name = trimmed;
            true
        })
    }

    pub fn delete(&self, space: &str, id: &str) -> Result<bool, AppError> {
        self.mutate(space, id, |p| {
            if p.deleted {
                return false;
            }
            p.deleted = true;
            p.items.clear();
            p.packed = None;
            true
        })
    }

    pub fn add_item(&self, space: &str, id: &str, item: PlaylistItem) -> Result<bool, AppError> {
        self.mutate(space, id, |p| {
            if p.deleted || p.packed.is_some() || p.items.len() >= MAX_PLAYLIST_ITEMS {
                return false;
            }
            if p.items.iter().any(|existing| existing.id == item.id) {
                return false;
            }
            p.items.push(item);
            true
        })
    }

    pub fn remove_item(&self, space: &str, id: &str, item_id: &str) -> Result<bool, AppError> {
        self.mutate(space, id, |p| {
            if p.deleted || p.packed.is_some() {
                return false;
            }
            let before = p.items.len();
            p.items.retain(|i| i.id != item_id);
            p.items.len() != before
        })
    }

    pub fn move_item(&self, space: &str, id: &str, from: usize, to: usize) -> Result<bool, AppError> {
        self.mutate(space, id, |p| {
            if p.deleted || p.packed.is_some() || from == to || from >= p.items.len() || to >= p.items.len() {
                return false;
            }
            let item = p.items.remove(from);
            p.items.insert(to, item);
            true
        })
    }

    pub fn forget_space(&self, space: &str) -> Result<(), AppError> {
        if space == LOCAL_SPACE {
            return Ok(());
        }
        let snapshot = {
            let mut file = self.file.locked();
            file.spaces.remove(space);
            file.clone()
        };
        self.save(&snapshot)
    }

    pub fn forget_non_local(&self) -> Result<(), AppError> {
        let snapshot = {
            let mut file = self.file.locked();
            file.spaces.retain(|k, _| k == LOCAL_SPACE);
            file.clone()
        };
        self.save(&snapshot)
    }

    // --- Sync helpers --------------------------------------------------------

    pub fn unpushed(&self, space: &str) -> (Vec<RemotePlaylist>, HashMap<String, u64>, Option<String>) {
        let file = self.file.locked();
        let Some(s) = file.spaces.get(space) else {
            return (Vec::new(), HashMap::new(), None);
        };
        let mut rows = Vec::new();
        let mut receipt = HashMap::new();
        for id in &s.dirty {
            let Some(p) = s.playlists.iter().find(|x| &x.id == id) else { continue };
            let bytes = match &p.packed {
                Some(hex) => from_pg_hex(hex).unwrap_or_else(|| encode_playlist_items(&[])),
                None => {
                    let refs: Vec<PlaylistRef> =
                        p.items.iter().map(|i| PlaylistRef { id: i.id.clone(), ty: i.ty.clone() }).collect();
                    encode_playlist_items(&refs)
                }
            };
            receipt.insert(p.id.clone(), p.updated_at);
            rows.push(RemotePlaylist {
                id: p.id.clone(),
                name: p.name.clone(),
                items: bytes,
                deleted: p.deleted,
                updated_at: p.updated_at,
            });
        }
        (rows, receipt, s.pulled_at.clone())
    }

    pub fn mark_pushed(&self, space: &str, receipt: &HashMap<String, u64>) -> Result<(), AppError> {
        if receipt.is_empty() {
            return Ok(());
        }
        let snapshot = {
            let mut file = self.file.locked();
            let Some(s) = file.spaces.get_mut(space) else { return Ok(()) };
            s.dirty.retain(|id| {
                let Some(p) = s.playlists.iter().find(|x| &x.id == id) else { return false };
                receipt.get(id) != Some(&p.updated_at)
            });
            file.clone()
        };
        self.save(&snapshot)
    }

    pub fn apply_remote(
        &self,
        space: &str,
        remote: Vec<RemotePlaylist>,
        cursor: Option<String>,
    ) -> Result<bool, AppError> {
        let mut changed = false;
        let snapshot = {
            let mut file = self.file.locked();
            if remote.is_empty() {
                let cursor_changed = cursor.is_some()
                    && file.spaces.get(space).is_none_or(|s| s.pulled_at != cursor);
                if !cursor_changed {
                    return Ok(false);
                }
                let s = file.spaces.entry(space.to_owned()).or_default();
                s.pulled_at = cursor;
                Some(file.clone())
            } else {
                let s = file.spaces.entry(space.to_owned()).or_default();
                let mut by_id: HashMap<String, Playlist> = s.playlists.drain(..).map(|p| (p.id.clone(), p)).collect();

                for r in remote {
                    if by_id.get(&r.id).is_some_and(|local| local.updated_at >= r.updated_at) {
                        continue;
                    }
                    let known: HashMap<String, PlaylistItem> = by_id
                        .get(&r.id)
                        .map(|l| l.items.iter().map(|i| (i.id.clone(), i.clone())).collect())
                        .unwrap_or_default();
                    let (items, packed) = if r.deleted {
                        (Vec::new(), None)
                    } else if let Some(refs) = decode_playlist_items(&r.items) {
                        let mapped = refs
                            .into_iter()
                            .map(|rf| match known.get(&rf.id) {
                                Some(k) => {
                                    PlaylistItem { id: rf.id, ty: rf.ty, name: k.name.clone(), poster: k.poster.clone() }
                                }
                                None => PlaylistItem { id: rf.id, ty: rf.ty, name: None, poster: None },
                            })
                            .collect();
                        (mapped, None)
                    } else {
                        (Vec::new(), Some(to_pg_hex(&r.items)))
                    };
                    by_id.insert(
                        r.id.clone(),
                        Playlist { id: r.id, name: r.name, items, updated_at: r.updated_at, deleted: r.deleted, packed },
                    );
                    changed = true;
                }

                s.playlists = by_id.into_values().collect();
                let cursor_changed = cursor.is_some() && s.pulled_at != cursor;
                if cursor_changed {
                    s.pulled_at = cursor;
                }
                (changed || cursor_changed).then(|| file.clone())
            }
        };
        if let Some(snapshot) = snapshot {
            self.save(&snapshot)?;
        }
        Ok(changed)
    }

    /// Batched playlist import: merges all incoming `(name, items)` playlists in a single lock &
    /// single atomic disk write, returning the number of newly created playlists.
    pub fn import_batch(&self, space: &str, incoming: Vec<(String, Vec<PlaylistItem>)>) -> Result<(u32, bool), AppError> {
        if incoming.is_empty() {
            return Ok((0, false));
        }
        let mut created_count = 0u32;
        let mut any_changed = false;
        let snapshot = {
            let mut file = self.file.locked();
            let s = file.spaces.entry(space.to_owned()).or_default();
            let ts = now();
            for (raw_name, items) in incoming {
                let trimmed: String = raw_name.trim().chars().take(60).collect();
                let final_name = if trimmed.is_empty() { "Untitled Playlist".into() } else { trimmed };
                let existing_idx = s
                    .playlists
                    .iter()
                    .position(|p| !p.deleted && p.name.eq_ignore_ascii_case(&final_name));
                let idx = if let Some(i) = existing_idx {
                    i
                } else {
                    let live = s.playlists.iter().filter(|p| !p.deleted).count();
                    if live >= MAX_PLAYLISTS {
                        continue;
                    }
                    let id = uuid::Uuid::new_v4().to_string();
                    s.dirty.push(id.clone());
                    s.playlists.push(Playlist {
                        id,
                        name: final_name,
                        items: Vec::new(),
                        updated_at: ts,
                        deleted: false,
                        packed: None,
                    });
                    created_count += 1;
                    any_changed = true;
                    s.playlists.len() - 1
                };
                let mut added_any = false;
                {
                    let p = &mut s.playlists[idx];
                    if !p.deleted && p.packed.is_none() {
                        let mut existing_ids: HashSet<String> = p.items.iter().map(|i| i.id.clone()).collect();
                        for item in items {
                            if p.items.len() >= MAX_PLAYLIST_ITEMS {
                                break;
                            }
                            if existing_ids.insert(item.id.clone()) {
                                p.items.push(item);
                                added_any = true;
                            }
                        }
                        if added_any {
                            p.updated_at = ts;
                        }
                    }
                }
                if added_any {
                    let id = s.playlists[idx].id.clone();
                    if !s.dirty.iter().any(|d| d == &id) {
                        s.dirty.push(id);
                    }
                    any_changed = true;
                }
            }
            any_changed.then(|| file.clone())
        };
        if let Some(snapshot) = snapshot {
            self.save(&snapshot)?;
        }
        Ok((created_count, any_changed))
    }

    fn mutate(&self, space: &str, id: &str, f: impl FnOnce(&mut Playlist) -> bool) -> Result<bool, AppError> {
        let mut modified = false;
        let snapshot = {
            let mut file = self.file.locked();
            let s = file.spaces.entry(space.to_owned()).or_default();
            if let Some(p) = s.playlists.iter_mut().find(|x| x.id == id) {
                if f(p) {
                    p.updated_at = now();
                    if !s.dirty.iter().any(|d| d == id) {
                        s.dirty.push(id.to_owned());
                    }
                    modified = true;
                }
            }
            modified.then(|| file.clone())
        };
        if let Some(snapshot) = snapshot {
            self.save(&snapshot)?;
        }
        Ok(modified)
    }

    /// Imports guest (`"local"`) playlists into `target_space` without duplicates.
    pub fn import_local_into(&self, target_space: &str) -> Result<(), AppError> {
        if target_space == LOCAL_SPACE {
            return Ok(());
        }
        let snapshot = {
            let mut file = self.file.locked();
            let local_lists: Vec<Playlist> = file
                .spaces
                .get(LOCAL_SPACE)
                .map(|s| s.playlists.iter().filter(|p| !p.deleted).cloned().collect())
                .unwrap_or_default();
            if local_lists.is_empty() {
                return Ok(());
            }
            let target = file.spaces.entry(target_space.to_owned()).or_default();
            let existing: HashSet<String> = target.playlists.iter().map(|p| p.id.clone()).collect();
            for p in local_lists {
                if !existing.contains(&p.id) {
                    if !target.dirty.contains(&p.id) {
                        target.dirty.push(p.id.clone());
                    }
                    target.playlists.push(p);
                }
            }
            file.clone()
        };
        self.save(&snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, name: &str) -> PlaylistItem {
        PlaylistItem { id: id.into(), ty: "movie".into(), name: Some(name.into()), poster: None }
    }

    #[test]
    fn crud_reorder_tombstone_and_sync_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let store = PlaylistsStore::open(dir.path());
        let p = store.create("local", "Weekend Picks", Some(item("tt0000100", "Big Buck Bunny"))).unwrap();
        assert!(store.add_item("local", &p.id, item("tt0000105", "Sintel")).unwrap());
        assert!(!store.add_item("local", &p.id, item("tt0000105", "Sintel")).unwrap()); // dedup
        assert!(store.move_item("local", &p.id, 1, 0).unwrap());
        assert_eq!(store.list("local")[0].items[0].id, "tt0000105");
        assert!(store.rename("local", &p.id, "Top Open Films").unwrap());

        let (rows, receipt, _) = store.unpushed("local");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Top Open Films");
        store.mark_pushed("local", &receipt).unwrap();
        assert!(store.unpushed("local").0.is_empty());

        // Remote merge onto another space preserves items and decodes cleanly.
        assert!(store.apply_remote("prof-1", rows, Some("2026-12-01T00:00:00Z".into())).unwrap());
        let synced = store.list("prof-1");
        assert_eq!(synced.len(), 1);
        assert_eq!(synced[0].items.len(), 2);
        assert_eq!(synced[0].items[0].id, "tt0000105");

        // Deleting creates a tombstone so other devices learn of the deletion.
        assert!(store.delete("local", &p.id).unwrap());
        assert!(store.list("local").is_empty());
        let (tombstones, _, _) = store.unpushed("local");
        assert_eq!(tombstones.len(), 1);
        assert!(tombstones[0].deleted);
    }

    #[test]
    fn import_batch_and_noop_apply_remote_avoid_redundant_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");
        let store = PlaylistsStore::open(dir.path());

        // Empty remote pull with no cursor does not even create playlists.json.
        assert!(!store.apply_remote("prof-1", Vec::new(), None).unwrap());
        assert!(!path.exists());

        // Batch import writes once and preserves items and deduplication.
        let (added, any_changed) = store
            .import_batch(
                "local",
                vec![
                    ("Open Films".into(), vec![item("tt0000100", "Big Buck Bunny"), item("tt0000105", "Sintel")]),
                    ("Sci-Fi".into(), vec![item("tt0000200", "Tears of Steel")]),
                ],
            )
            .unwrap();
        assert_eq!(added, 2);
        assert!(any_changed);
        assert_eq!(store.count("local"), 2);
        assert!(path.exists());

        // Empty pull with a cursor records the cursor; repeating the same cursor skips rewriting disk.
        assert!(!store.apply_remote("prof-1", Vec::new(), Some("2026-12-01T00:00:00Z".into())).unwrap());
        std::fs::remove_file(&path).unwrap();
        assert!(!store.apply_remote("prof-1", Vec::new(), Some("2026-12-01T00:00:00Z".into())).unwrap());
        assert!(!path.exists(), "unchanged empty pull should not rewrite playlists.json");
    }
}
