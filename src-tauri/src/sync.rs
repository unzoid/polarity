//! Local half of account sync, as commands. Knows nothing about the server:
//! the frontend's sync engine pulls/pushes through whichever account backend
//! is configured and uses these commands to read local changes and merge
//! remote ones. The merge rules live in `polar_library::sync`.

use polar_library::{AnimeLink, Changes, Display, Progress, Pushed, SyncLibraryItem, Untitled};
use serde::Serialize;
use tauri::State;

use crate::commands::Result;
use crate::locks::ReadWrite;
use crate::store::LOCAL_SPACE;
use crate::AppState;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalChanges {
    #[serde(flatten)]
    pub changes: Changes,
    pub pulled_at: Option<String>,
}

/// Switch which space library/progress commands use. `None` = signed out.
#[tauri::command(async)]
pub fn space_activate(state: State<'_, AppState>, space: Option<String>) -> Result<()> {
    state.persist(|d| {
        d.active_space = space.unwrap_or_else(|| LOCAL_SPACE.into());
        d.space_mut();
    })
}

/// Copy the signed-out library, history and anime links into a profile
/// (first sign-in).
#[tauri::command(async)]
pub fn space_import_local(state: State<'_, AppState>, space: String) -> Result<()> {
    state.persist(|d| {
        let local = d.spaces.get(LOCAL_SPACE).cloned().unwrap_or_default();
        let target = d.spaces.entry(space).or_default();
        target.import(&local);
        // Everything imported still has to reach the server.
        target.mark_all_unpushed();
    })
}

/// Forget cached profile data (sign-out, deleted profile). `None` = every
/// profile; the signed-out space is always kept.
#[tauri::command(async)]
pub fn space_forget(state: State<'_, AppState>, space: Option<String>) -> Result<()> {
    state.persist_if(|d| {
        let before_len = d.spaces.len();
        let before_active = d.active_space.clone();
        match space {
            Some(id) if id != LOCAL_SPACE => {
                d.spaces.remove(&id);
            }
            Some(_) => {}
            None => d.spaces.retain(|k, _| k == LOCAL_SPACE),
        }
        if !d.spaces.contains_key(&d.active_space) {
            d.active_space = LOCAL_SPACE.into();
        }
        d.spaces.len() != before_len || d.active_space != before_active
    })?;
    Ok(())
}

/// Everything changed locally since the last push.
#[tauri::command(async)]
pub fn sync_changes(state: State<'_, AppState>, space: String) -> LocalChanges {
    let store = state.store.reading();
    match store.data.spaces.get(&space) {
        Some(s) => LocalChanges { changes: s.unpushed(), pulled_at: s.pulled_at.clone() },
        None => LocalChanges { changes: Changes::default(), pulled_at: None },
    }
}

/// These records reached the server (each with the time it carried).
#[tauri::command(async)]
pub fn sync_mark_pushed(state: State<'_, AppState>, space: String, pushed: Pushed) -> Result<()> {
    state.persist_if(|d| {
        if let Some(s) = d.spaces.get_mut(&space) {
            s.mark_pushed(&pushed);
            true
        } else {
            false
        }
    })?;
    Ok(())
}

/// Merge changes pulled from the server. Returns whether anything changed.
/// `links` is optional until the account backends carry anime links.
#[tauri::command(async)]
pub fn sync_apply(
    state: State<'_, AppState>,
    space: String,
    library: Vec<SyncLibraryItem>,
    progress: Vec<Progress>,
    links: Option<Vec<AnimeLink>>,
    pulled_at: Option<String>,
) -> Result<bool> {
    let mut changed = false;
    state.persist_if(|d| {
        // A pull that finishes after sign-out (or after the profile was
        // deleted) must not bring that profile's data back onto this device.
        let Some(s) = d.spaces.get_mut(&space) else { return false };
        changed = s.merge(Changes { library, progress, links: links.unwrap_or_default() });
        let pulled_changed = pulled_at.is_some() && s.pulled_at != pulled_at;
        if pulled_at.is_some() {
            s.pulled_at = pulled_at;
        }
        changed || pulled_changed
    })?;
    Ok(changed)
}

/// Titles pulled without a name (the account keeps none), most recent first.
#[tauri::command(async)]
pub fn space_untitled(state: State<'_, AppState>, space: String) -> Vec<Untitled> {
    state.store.reading().data.spaces.get(&space).map(|s| s.untitled()).unwrap_or_default()
}

/// Names and pictures found for pulled titles; fills only what is missing
/// and moves no times, so nothing is pushed back.
#[tauri::command(async)]
pub fn space_fill_display(state: State<'_, AppState>, space: String, found: Vec<Display>) -> Result<bool> {
    let mut changed = false;
    state.persist_if(|d| {
        if let Some(s) = d.spaces.get_mut(&space) {
            changed = s.fill_display(found);
        }
        changed
    })?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use crate::store::LOCAL_SPACE;

    // The merge rules are tested in polar_library::sync.

    #[test]
    fn legacy_file_moves_into_local_space() {
        let json = r#"{"library":{"tt1":{"id":"tt1","type":"movie","name":"A","poster":null,"addedAt":1}}}"#;
        let mut d: crate::store::Data = serde_json::from_str(json).unwrap();
        d.migrate();
        assert_eq!(d.active_space, LOCAL_SPACE);
        assert!(d.spaces[LOCAL_SPACE].library.contains_key("tt1"));
        // And the old fields aren't written back out.
        let out = serde_json::to_value(&d).unwrap();
        assert!(out.get("library").is_none() && out.get("progress").is_none());
    }
}
