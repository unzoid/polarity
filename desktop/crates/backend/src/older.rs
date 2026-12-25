//! What another Polarity keeps on this computer. It is only read, and only when the user asks.

use crate::backend::Backend;
use crate::channel::{Channel, IS_RELEASED, LOCAL, RELEASE};
use polar_app::store::{Data, LOCAL_SPACE};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};

/// How much came along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Brought {
    pub titles: usize,
    pub watched: usize,
    pub addons: usize,
}

/// The one that was used before this one: the released one before somebody built their own, and the other way
/// round.
const OTHER: Channel = if IS_RELEASED { LOCAL } else { RELEASE };

impl Backend {
    /// The file of the older app, if there is one.
    pub fn older(&self) -> Option<PathBuf> {
        Some(self.folders.roaming.join(OTHER.folder).join("polarity.json")).filter(|file| file.is_file())
    }

    /// How much there is here of whoever watches now.
    pub fn held(&self) -> Brought {
        let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
        let (titles, watched) = store.data.space().map_or((0, 0), |space| (space.library.len(), space.progress.len()));
        Brought { titles, watched, addons: store.data.addons.len() }
    }

    /// Adds the list, the progress, the add-ons and the settings that this app has too. What is here
    /// already stays, so it can be done again. Keys stay where the older app put them.
    pub fn bring(self: &Arc<Self>, file: &Path) -> anyhow::Result<Brought> {
        let older = read(file)?;
        let from = older.settings.clone();
        let mut brought = Brought::default();
        self.core.persist_now(|data| brought = add(older, data))?;
        self.change_settings(|own| {
            own.language = from.language;
            own.audio_language = from.audio_language;
            own.subtitle_language = from.subtitle_language;
            own.subtitle_mode = from.subtitle_mode;
            own.subtitle_style = from.subtitle_style;
            own.autoplay_next = from.autoplay_next;
            own.auto_skip = from.auto_skip;
            own.resume_playback = from.resume_playback;
            own.start_fullscreen = from.start_fullscreen;
            own.seek_step = from.seek_step;
            own.hide_cam = from.hide_cam;
            own.max_resolution = from.max_resolution;
            own.prefer_screen_resolution = from.prefer_screen_resolution;
            own.hero_autoplay = from.hero_autoplay;
            own.reduce_motion = from.reduce_motion;
        })?;
        Ok(brought)
    }

    /// What would come along that is not here.
    pub fn could_bring(&self, file: &Path) -> anyhow::Result<Brought> {
        let older = read(file)?;
        let mut own = self.core.store.lock().unwrap_or_else(PoisonError::into_inner).data.clone();
        Ok(add(older, &mut own))
    }
}

fn read(file: &Path) -> anyhow::Result<Data> {
    Ok(serde_json::from_slice(&std::fs::read(file)?)?)
}

fn add(mut older: Data, data: &mut Data) -> Brought {
    let mut brought = Brought::default();
    for addon in older.addons {
        if !data.addons.iter().any(|own| own.manifest_url == addon.manifest_url) {
            data.addons.push(addon);
            brought.addons += 1;
        }
    }
    let space = older.spaces.remove(&older.active_space).or_else(|| older.spaces.remove(LOCAL_SPACE));
    let Some(space) = space else { return brought };
    let own = data.space_mut();
    for (id, item) in space.library {
        if let std::collections::hash_map::Entry::Vacant(place) = own.library.entry(id) {
            place.insert(item);
            brought.titles += 1;
        }
    }
    for (video, progress) in space.progress {
        let newer = own.progress.get(&video).is_none_or(|known| known.updated_at < progress.updated_at);
        if newer {
            own.progress.insert(video, progress);
            brought.watched += 1;
        }
    }
    own.links.extend(space.links);
    brought
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Folders;

    #[test]
    fn what_the_older_app_keeps_comes_along_once() {
        let root = std::env::temp_dir().join(format!("polarity-older-{}", std::process::id()));
        let kept = root.join("roaming").join(OTHER.folder);
        std::fs::create_dir_all(&kept).unwrap();
        let backend = Backend::open(Folders::under(root.clone()), polar_app::ArcSecretStore::unavailable()).unwrap();
        assert_eq!(backend.older(), None);
        let older = serde_json::json!({
            "version": 1,
            "activeSpace": "local",
            "settings": { "seekStep": 15, "tmdbKey": "not to be read" },
            "addons": [{ "manifestUrl": "https://example.org/manifest.json",
                "manifest": { "id": "org.example", "version": "1.0.0", "name": "Example" } }],
            "spaces": { "local": {
                "library": { "tt1": { "id": "tt1", "type": "movie", "name": "One", "poster": null, "addedAt": 5 } },
                "progress": { "tt2": { "metaId": "tt2", "videoId": "tt2", "type": "movie", "name": "Two", "background": null,
                    "poster": null, "season": null, "episode": null, "episodeTitle": null, "position": 600.0,
                    "duration": 6000.0, "updatedAt": 7 } },
            } },
        });
        std::fs::write(kept.join("polarity.json"), older.to_string()).unwrap();
        let found = backend.older().expect("the file is there");
        let all = Brought { titles: 1, watched: 1, addons: 1 };
        assert_eq!(backend.could_bring(&found).unwrap(), all);
        assert!(!backend.is_kept("tt1"), "asking brings nothing");
        assert_eq!(backend.bring(&found).unwrap(), all);
        assert_eq!(backend.could_bring(&found).unwrap(), Brought::default());
        assert_eq!(backend.bring(&found).unwrap(), Brought::default(), "nothing comes twice");
        assert!(backend.is_kept("tt1"));
        assert_eq!(backend.core.continue_watching().len(), 1);
        let settings = backend.core.settings();
        assert_eq!((settings.seek_step, settings.tmdb_key), (15, None));
        drop(backend);
        std::fs::remove_dir_all(root).ok();
    }
}
