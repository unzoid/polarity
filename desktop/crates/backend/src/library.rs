//! What the user keeps and how far they got, as the core stores it.

use crate::backend::Backend;
use crate::title::{Title, Video};
use crate::words::{self, t};
use chrono::{DateTime, Local, NaiveDate};
pub use polar_app::playback::{PlayTarget, UpNextKind, next_video, previous_video};
use polar_app::playlists::PlaylistItem;
pub use polar_library::{LibraryItem, Progress};
use std::collections::HashSet;
use std::sync::{Arc, PoisonError};

/// A day as one says it today.
pub fn name_of(day: NaiveDate) -> String {
    said(day, Local::now().date_naive())
}

/// The day of a moment, in milliseconds since 1970, as one says it today.
pub fn day_of(moment: u64) -> Option<String> {
    let local = |moment: DateTime<_>| moment.with_timezone(&Local).date_naive();
    Some(name_of(local(DateTime::from_timestamp_millis(moment.try_into().ok()?)?)))
}

fn said(day: NaiveDate, today: NaiveDate) -> String {
    use chrono::Datelike as _;
    match (today - day).num_days() {
        ..=0 => t("Today").to_owned(),
        1 => t("Yesterday").to_owned(),
        2..=6 => words::weekday(day),
        _ if day.year() == today.year() => words::day(day),
        _ => words::full_day(day),
    }
}

impl Backend {
    /// Whether a title is on the user's list. `id` is the one it is asked by.
    pub fn is_kept(&self, id: &str) -> bool {
        self.core.in_library(id)
    }

    /// Puts a title on the user's list, or takes it off.
    pub fn toggle_kept(&self, title: &Title, id: &str) {
        let item = LibraryItem {
            id: id.to_owned(),
            ty: title.kind.name().to_owned(),
            name: title.name.clone(),
            poster: title.wide.first().cloned(),
            added_at: 0,
            updated_at: 0,
        };
        if let Err(error) = self.core.toggle_library(item) {
            tracing::error!("the list was not saved: {error}");
        }
    }

    /// Makes a list with a name and puts titles on it, each with the id it is kept by.
    pub fn new_playlist(&self, name: &str, titles: &[(&Title, &str)]) {
        // The one that was added last is shown first.
        let mut items = titles.iter().rev().map(|(title, id)| on_list(title, id));
        match self.core.playlist_create(name, items.next()) {
            Ok(list) => items.for_each(|item| {
                if let Err(error) = self.core.playlist_add_item(&list.id, item) {
                    tracing::error!("the playlist was not saved: {error}");
                }
            }),
            Err(error) => tracing::error!("the playlist was not made: {error}"),
        }
    }

    /// Puts titles on a list of the user. Those that are on it stay where they are.
    pub fn add_to_playlist(&self, list: &str, titles: &[(&Title, &str)]) {
        let known = self.core.playlists().into_iter().find(|known| known.id == list);
        let known: HashSet<_> = known.into_iter().flat_map(|list| list.items).map(|item| item.id).collect();
        for (title, id) in titles.iter().rev().filter(|(_, id)| !known.contains(*id)) {
            if let Err(error) = self.core.playlist_add_item(list, on_list(title, id)) {
                tracing::error!("the playlist was not saved: {error}");
            }
        }
    }

    /// Puts a title on a list of the user, or takes it off.
    pub fn toggle_in_playlist(&self, list: &str, title: &Title, id: &str) {
        let result = match self.core.playlist_remove_item(list, id) {
            Ok(false) => self.core.playlist_add_item(list, on_list(title, id)),
            other => other,
        };
        if let Err(error) = result {
            tracing::error!("the playlist was not saved: {error}");
        }
    }

    /// Where somebody stopped in a film or an episode. `id` is the one its title is kept by.
    pub fn left_at(&self, id: &str, video: &str) -> Option<f64> {
        let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
        let watched = store.data.settings.watched_fraction();
        let space = store.data.space()?;
        let direct = space.progress.get(video).filter(|progress| progress.meta_id == id);
        if let Some(begun) = direct {
            return (!begun.finished(watched)).then_some(begun.position);
        }
        if space.links.is_empty() {
            return None;
        }
        space
            .progress_for(id)
            .into_iter()
            .find(|progress| progress.video_id == video && !progress.finished(watched))
            .map(|progress| progress.position)
    }

    /// Says whether a film was seen, or an episode of a show. `id` is the one the title is asked by.
    pub fn mark(&self, title: &Title, id: &str, episode: Option<&Video>, is_watched: bool) {
        let video = episode.map_or(id, |episode| &episode.id);
        let result = if is_watched {
            let known = {
                let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
                store.data.space().and_then(|space| {
                    let direct = space.progress.get(video).filter(|progress| progress.meta_id == id);
                    if let Some(progress) = direct {
                        Some(progress.clone())
                    } else if space.links.is_empty() {
                        None
                    } else {
                        space.progress_for(id).into_iter().find(|progress| progress.video_id == video)
                    }
                })
            };
            self.core.mark_watched(known.unwrap_or_else(|| Progress {
                meta_id: id.to_owned(),
                video_id: video.to_owned(),
                ty: title.kind.name().to_owned(),
                name: title.name.clone(),
                background: title.wide.first().cloned(),
                poster: None,
                season: episode.map(|episode| episode.season),
                episode: episode.map(|episode| episode.episode),
                episode_title: episode.map(|episode| episode.title.clone()).filter(|title| !title.is_empty()),
                stream: None,
                position: 0.0,
                duration: 0.0,
                updated_at: 0,
            }))
        } else {
            self.core.mark_unwatched(video).map(|_| ())
        };
        if let Err(error) = result {
            tracing::error!("what was seen was not saved: {error}");
        }
    }

    /// Says that what was begun was seen to its end.
    pub fn finish_watching(&self, going: &Progress) {
        if let Err(error) = self.core.mark_watched(going.clone()) {
            tracing::error!("what was seen was not saved: {error}");
        }
        self.own_files_stay();
    }

    /// Writes down how far somebody is.
    pub fn keep_place(&self, progress: Progress) {
        let is_file = crate::files::path_of(&progress.meta_id).is_some();
        if let Err(error) = self.core.progress_save(progress) {
            tracing::error!("where the film is was not saved: {error}");
        }
        if is_file {
            self.own_files_stay();
        }
    }

    /// Forgets that a film, or any episode of a show, was seen.
    pub fn forget(self: &Arc<Self>, title: &Title, id: &str) {
        let seen: Vec<_> = self.done(id).into_iter().collect();
        self.stop_going_on(id);
        self.tell_unseen(title.kind, id, &seen);
    }

    /// Takes a title out of what is gone on with. Its place in the film is forgotten.
    pub fn stop_going_on(&self, id: &str) {
        if let Err(error) = self.core.remove_from_continue_watching(id) {
            tracing::error!("what is gone on with was not saved: {error}");
        }
        self.own_files_stay();
    }
}

fn on_list(title: &Title, id: &str) -> PlaylistItem {
    PlaylistItem {
        id: id.to_owned(),
        ty: title.kind.name().to_owned(),
        name: Some(title.name.clone()),
        poster: title.wide.first().cloned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Folders;

    #[test]
    fn a_title_goes_on_a_list_and_off_again() {
        let root = std::env::temp_dir().join(format!("polarity-playlists-{}", std::process::id()));
        let backend = Backend::open(Folders::under(root.clone()), polar_app::ArcSecretStore::unavailable()).unwrap();
        let title = |name: &str| Title {
            name: name.into(),
            wide: vec![format!("https://a/{name}")],
            ..Title::of_file("a.mkv".as_ref())
        };
        backend.new_playlist("  Rainy days ", &[(&title("One"), "tt1")]);
        let lists = backend.core.playlists();
        let list = lists[0].id.clone();
        assert_eq!((lists[0].name.as_str(), lists[0].items.len()), ("Rainy days", 1));
        backend.toggle_in_playlist(&list, &title("Two"), "tt2");
        let names =
            || backend.core.playlists()[0].items.iter().map(|item| Title::from_playlist(item).name).collect::<Vec<_>>();
        assert_eq!(names(), ["One", "Two"]);
        backend.toggle_in_playlist(&list, &title("One"), "tt1");
        assert_eq!(names(), ["Two"]);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn days_are_said_as_people_do() {
        let on = |year, month, day| {
            said(NaiveDate::from_ymd_opt(year, month, day).unwrap(), NaiveDate::from_ymd_opt(2026, 1, 8).unwrap())
        };
        assert_eq!(on(2026, 1, 8), "Today");
        assert_eq!(on(2026, 1, 9), "Today", "a clock that went back");
        assert_eq!(on(2026, 1, 7), "Yesterday");
        assert_eq!(on(2026, 1, 2), "Friday");
        assert_eq!(on(2026, 1, 1), "1 January");
        assert_eq!(on(2025, 12, 31), "31 December 2025");
    }
}
