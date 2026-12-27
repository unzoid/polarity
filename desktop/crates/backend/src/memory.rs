//! What this app remembers beside the settings it has in common with the core.

use crate::ages::Limit;
use crate::backend::{Backend, Settings};
use crate::channel::IS_RELEASED;
use crate::keep;
use crate::presence::Presence;
use crate::spots::Spots;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

pub(crate) const FILE: &str = "native.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// Somebody read what others see of them while a torrent plays.
    pub knows_torrents: bool,
    /// How loud films are, from 0 to 1.
    pub volume: f64,
    pub is_muted: bool,
    pub window: Option<Place>,
    /// Where a film last was in a small window.
    pub small_window: Option<Place>,
    pub episodes: Look,
    pub ratings: Ratings,
    /// What was searched for, the last one first.
    pub searches: Vec<String>,
    /// The next episode of an anime is the next one that the story needs.
    pub skips_extras: bool,
    /// Anime has a page, shelves and results of its own.
    pub shows_anime: bool,
    /// How the names of anime are written on cards.
    pub anime_names: AnimeNames,
    /// Cards of anime say when the next episode comes out.
    pub shows_countdowns: bool,
    /// The calendar has whole months instead of weeks.
    pub shows_months: bool,
    /// Sources in 4K are left out for anime. Nearly all of them were made larger from 1080p.
    pub leaves_out_large_anime: bool,
    pub torrents: Torrenting,
    /// Those of the features of sources that are asked for from the beginning, if there are any with them.
    pub wants: Vec<String>,
    /// What the filters do not want comes last instead of going away.
    pub keeps_unwanted: bool,
    /// Windows says when an episode comes out.
    pub tells_episodes: bool,
    /// Windows says when a download has ended, unless the window is in front.
    pub tells_downloads: bool,
    /// What is said in a film is louder than all else.
    pub lifts_voices: bool,
    /// Sound goes to a receiver as it is in the film.
    pub passes_sound: bool,
    pub cuts_bars: bool,
    /// The screen shows as many pictures as go well with the film, in full screen.
    pub fits_screen: bool,
    /// The language of the subtitles above the picture.
    pub second_subtitles: Option<String>,
    /// Where subtitles are on the picture.
    pub spots: Spots,
    /// After the end of a film or a season, somebody is asked how it was.
    pub asks_rating: bool,
    /// The user rates from 0.0 to 10.0 and not in stars.
    pub rates_in_numbers: bool,
    /// Some pictures tell that a season is new, or how popular the title is.
    pub shows_badges: bool,
    /// The newest version somebody was asked about.
    pub asked_version: String,
    /// The shortcuts of what has other ones than it came with.
    pub keys: BTreeMap<String, Vec<String>>,
    /// The same for the buttons of controllers.
    pub buttons: BTreeMap<String, String>,
    /// The language of the app, by its tag, or nothing for that of Windows.
    pub language: String,
    /// The app was made for a television when it was closed.
    pub is_tv: bool,
    /// What others see at Discord.
    pub presence: Presence,
    /// How often a wrong PIN was typed for a profile, and until when nobody can try again.
    pub tries: BTreeMap<String, (u32, u64)>,
    /// Somebody said what becomes of all that was here before they had an account.
    pub took_along: bool,
    /// Somebody who had the older app was told what is new.
    pub knows_news: bool,
    /// Somebody signed in, but did not show yet that it is them.
    pub owes_step: bool,
    /// What was searched for is offered again.
    pub keeps_searches: bool,
    /// A film stops when its window goes to the taskbar.
    pub pauses_hidden: bool,
    /// Films in HDR are shown in the colours of all others.
    pub flattens_hdr: bool,
    /// The processor decodes films, for graphics cards that do it wrong.
    pub spares_graphics: bool,
    /// mpv also reads what the user wrote for it, in the folder `mpv` beside this file.
    pub has_own_mpv: bool,
    /// Links of Stremio open here.
    pub takes_links: bool,
    /// What may be seen on this computer, for each profile that has no limit of its own.
    pub limits: BTreeMap<String, Limit>,
    /// When all came over from the app before this one. Nothing is left of that one when this is gone.
    pub came_over: Option<u64>,
    /// The languages of subtitles and of sound that do if there are none in the first one.
    pub fallback_subtitles: String,
    pub fallback_audio: String,
    /// Subtitles leave out what is only written for those who can't hear.
    pub hides_sounds: bool,
    /// What is quiet in a film becomes louder, and what is loud quieter.
    pub evens_sound: bool,
    pub skips_credits: bool,
    /// So many seconds before the end the next episode is offered, if the settings don't want it at the credits.
    pub offers_next: u32,
    /// Another source is played if one fails.
    pub tries_others: bool,
    /// The next episode is played from the release this one is of.
    pub keeps_release: bool,
    /// How fast a film goes while the mouse is held down on it, in tenths. Zero is not at all.
    pub hold_speed: u32,
    /// The pictures the settings hide are out of focus instead of gone.
    pub blurs_stills: bool,
    /// The dark theme has darker grays, for OLED screens. The other apps only know that it is dark.
    pub deepens_dark: bool,
    pub home: Vec<HomeRow>,
    /// The window goes to the tray when it is closed.
    pub stays_open: bool,
    /// What drawing costs is shown over everything.
    pub shows_costs: bool,
}

/// A row on the first page, where somebody wants it. Those that are not known here are where they always are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeRow {
    pub id: String,
    /// What somebody calls it.
    pub name: Option<String>,
    pub is_hidden: bool,
}

/// All of `ids` as somebody arranged them. A new one goes behind the one it always follows.
pub fn arranged(ids: &[&str], own: &[HomeRow]) -> Vec<HomeRow> {
    let mut all: Vec<HomeRow> = Vec::with_capacity(ids.len());
    for row in own.iter().filter(|row| ids.contains(&row.id.as_str())) {
        if all.iter().all(|known| known.id != row.id) {
            all.push(row.clone());
        }
    }
    for (index, id) in ids.iter().enumerate() {
        if all.iter().any(|row| row.id == *id) {
            continue;
        }
        let before = index.checked_sub(1).and_then(|before| all.iter().position(|row| row.id == ids[before]));
        let row = HomeRow { id: (*id).to_owned(), ..HomeRow::default() };
        all.insert(before.map_or(0, |before| before + 1), row);
    }
    all
}

/// The language the name of an anime is written in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnimeNames {
    #[default]
    English,
    /// Japanese in Latin letters.
    Romaji,
    Japanese,
}

/// What torrents may take of this computer and its connection. Nothing goes out unless somebody turns that on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Torrenting {
    /// In gigabytes. Zero is as much as there is.
    pub room: u32,
    /// In megabits each second. Zero is as fast as it goes.
    pub down: u32,
    /// The same for what is given to others, or nothing if they get nothing.
    pub up: Option<u32>,
    /// They go on getting it after the end.
    pub keeps_sharing: bool,
}

/// How the episodes of a season are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    /// Below each other, with a few words about each.
    #[default]
    List,
    Cards,
    /// One row that goes on to the right.
    Row,
    /// Only their numbers, for shows with very many.
    Numbers,
}

/// How what people think of the episodes is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Chart {
    /// Seasons beside episodes, as in a table.
    #[default]
    Grid,
    /// One tile for each episode, with its name.
    Tiles,
    /// A line through all of them.
    Timeline,
    /// Below each other, one season at a time.
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ratings {
    pub chart: Chart,
    /// The seasons are the rows of the table, not its columns.
    pub has_rows: bool,
    /// The line goes from season to season.
    pub by_season: bool,
    /// Which way it goes is shown behind the line.
    pub has_trend: bool,
}

impl Default for Ratings {
    fn default() -> Self {
        Self { chart: Chart::default(), has_rows: false, by_season: false, has_trend: true }
    }
}

const MOST_SEARCHES: usize = 8;

impl Memory {
    /// As it was at first, except for what is not a setting: where things are, who somebody is, and what they typed.
    fn plain(&self) -> Self {
        let own = self.clone();
        Self {
            knows_torrents: own.knows_torrents,
            volume: own.volume,
            is_muted: own.is_muted,
            window: own.window,
            small_window: own.small_window,
            searches: own.searches,
            keys: own.keys,
            buttons: own.buttons,
            language: own.language,
            is_tv: own.is_tv,
            tries: own.tries,
            took_along: own.took_along,
            knows_news: own.knows_news,
            owes_step: own.owes_step,
            limits: own.limits,
            came_over: own.came_over,
            ..Self::default()
        }
    }

    pub fn searched(&mut self, words: &str) {
        let words = words.trim();
        if !self.keeps_searches || words.chars().count() < 2 {
            return;
        }
        self.forget_search(words);
        self.searches.insert(0, words.to_owned());
        self.searches.truncate(MOST_SEARCHES);
    }

    pub fn forget_search(&mut self, words: &str) {
        self.searches.retain(|known| known.to_lowercase() != words.to_lowercase());
    }
}

/// Where the window was as it closed, in points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub screen: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub is_maximized: bool,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            knows_torrents: false,
            volume: 1.0,
            is_muted: false,
            window: None,
            small_window: None,
            episodes: Look::default(),
            ratings: Ratings::default(),
            searches: Vec::new(),
            skips_extras: false,
            shows_anime: true,
            anime_names: AnimeNames::default(),
            shows_countdowns: true,
            shows_months: false,
            leaves_out_large_anime: false,
            torrents: Torrenting::default(),
            wants: Vec::new(),
            keeps_unwanted: false,
            tells_episodes: false,
            tells_downloads: false,
            lifts_voices: false,
            passes_sound: false,
            cuts_bars: false,
            fits_screen: false,
            second_subtitles: None,
            spots: Spots::default(),
            asks_rating: true,
            rates_in_numbers: false,
            shows_badges: true,
            asked_version: String::new(),
            keys: BTreeMap::new(),
            buttons: BTreeMap::new(),
            language: String::new(),
            is_tv: false,
            presence: Presence::default(),
            tries: BTreeMap::new(),
            took_along: false,
            knows_news: false,
            owes_step: false,
            keeps_searches: true,
            pauses_hidden: false,
            flattens_hdr: false,
            spares_graphics: false,
            has_own_mpv: false,
            takes_links: IS_RELEASED,
            limits: BTreeMap::new(),
            came_over: None,
            fallback_subtitles: String::new(),
            fallback_audio: String::new(),
            hides_sounds: false,
            evens_sound: false,
            skips_credits: false,
            offers_next: 15,
            tries_others: true,
            keeps_release: true,
            hold_speed: 20,
            blurs_stills: false,
            deepens_dark: false,
            home: Vec::new(),
            stays_open: false,
            shows_costs: false,
        }
    }
}

pub struct Kept {
    /// Nothing is written without it.
    file: Option<PathBuf>,
    memory: RwLock<Arc<Memory>>,
    save_lock: Mutex<()>,
    dirty_rev: AtomicU64,
    saved_rev: AtomicU64,
    save_queued: AtomicBool,
}

impl Kept {
    pub fn with<R>(&self, read: impl FnOnce(&Memory) -> R) -> R {
        read(&self.memory.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// With `is_brief` all of it is gone when the app closes.
    pub fn open(folder: &Path, is_brief: bool) -> Arc<Self> {
        let file = folder.join(FILE);
        let known = std::fs::read(&file);
        // Where there is none yet, there is one after this start, whatever somebody does.
        let is_first = known.is_err();
        let memory = known.ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Arc::new(Self {
            file: (!is_brief).then_some(file),
            memory: RwLock::new(Arc::new(memory)),
            save_lock: Mutex::new(()),
            dirty_rev: AtomicU64::new(is_first.into()),
            saved_rev: AtomicU64::new(0),
            save_queued: AtomicBool::new(false),
        })
    }

    pub fn flush(&self) {
        let _one = self.save_lock.lock().unwrap_or_else(PoisonError::into_inner);
        let target = self.dirty_rev.load(Ordering::Acquire);
        let Some(file) = self.file.as_ref().filter(|_| self.saved_rev.load(Ordering::Acquire) < target) else {
            return;
        };
        let snapshot = self.memory.read().unwrap_or_else(PoisonError::into_inner).clone();
        if let Err(error) = keep::write_json(file, &*snapshot) {
            tracing::error!("could not remember: {error}");
        } else {
            self.saved_rev.store(target, Ordering::Release);
        }
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.flush();
    }
}

impl Backend {
    /// Settings are temporary while the previous installation is waiting to be imported.
    pub fn import_pending(&self) -> bool {
        self.kept.file.is_none()
    }

    /// All settings are as they were at first. Keys, the language, shortcuts and accounts stay.
    pub fn reset_settings(&self) -> anyhow::Result<()> {
        self.change_settings(|settings| {
            let own = settings.clone();
            *settings = Settings {
                tmdb_key: own.tmdb_key,
                tmdb_enabled: own.tmdb_enabled,
                tmdb_modules: own.tmdb_modules,
                seekr_key: own.seekr_key,
                mdblist_key: own.mdblist_key,
                omdb_key: own.omdb_key,
                language: own.language,
                display_language: own.display_language,
                custom_themes: own.custom_themes,
                ..Settings::default()
            };
        })?;
        self.remember(|memory| *memory = memory.plain());
        Ok(())
    }

    /// The profile whose limit is set on this computer, or nothing if it has one of its own.
    pub fn unlimited_space(&self) -> Option<String> {
        let status = self.core.account_status();
        let active = status.profiles.iter().find(|profile| Some(&profile.id) == status.active_profile_id.as_ref());
        let has_limit = active.and_then(|profile| profile.lock.as_ref()?.viewing_limit).is_some();
        (!has_limit).then_some(status.active_space)
    }

    pub fn memory(&self) -> Memory {
        (**self.kept.memory.read().unwrap_or_else(PoisonError::into_inner)).clone()
    }

    pub fn with_memory<R>(&self, read: impl FnOnce(&Memory) -> R) -> R {
        self.kept.with(read)
    }

    pub fn remember(&self, change: impl FnOnce(&mut Memory)) {
        let mut memory = self.kept.memory.write().unwrap_or_else(PoisonError::into_inner);
        let mut next = (**memory).clone();
        change(&mut next);
        if next == **memory {
            return;
        }
        *memory = Arc::new(next);
        self.kept.dirty_rev.fetch_add(1, Ordering::AcqRel);
        drop(memory);
        if !self.kept.save_queued.swap(true, Ordering::AcqRel) {
            let kept = self.kept.clone();
            self.runtime.spawn_blocking(move || {
                loop {
                    kept.save_queued.store(false, Ordering::Release);
                    let attempted = kept.dirty_rev.load(Ordering::Acquire);
                    kept.flush();
                    if kept.dirty_rev.load(Ordering::Acquire) == attempted
                        || kept.save_queued.swap(true, Ordering::AcqRel)
                    {
                        break;
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Folders;

    #[test]
    fn a_search_is_remembered_once_and_the_last_one_is_first() {
        let mut memory = Memory::default();
        for words in ["first", "Second", " x ", "FIRST ", "third"] {
            memory.searched(words);
        }
        assert_eq!(memory.searches, ["third", "FIRST", "Second"]);
        memory.forget_search("first");
        assert_eq!(memory.searches, ["third", "Second"]);
        for index in 0..20 {
            memory.searched(&format!("film {index}"));
        }
        assert_eq!((memory.searches.len(), memory.searches[0].as_str()), (MOST_SEARCHES, "film 19"));
    }

    #[test]
    fn a_reset_leaves_what_is_no_setting() {
        let root = std::env::temp_dir().join(format!("polarity-reset-{}", std::process::id()));
        let backend = Backend::open(Folders::under(root.clone()), polar_app::ArcSecretStore::unavailable()).unwrap();
        backend
            .change_settings(|settings| (settings.seek_step, settings.tmdb_key) = (30, Some("mine".into())))
            .unwrap();
        backend.remember(|memory| {
            memory.searched("first");
            (memory.keeps_searches, memory.asks_rating, memory.volume, memory.language) =
                (false, false, 0.3, "nl".into());
        });
        backend.reset_settings().unwrap();
        let settings = backend.core.settings();
        assert_eq!((settings.seek_step, settings.tmdb_key.as_deref()), (Settings::default().seek_step, Some("mine")));
        let memory = backend.memory();
        assert!(memory.keeps_searches && memory.asks_rating);
        assert_eq!((memory.volume, memory.language.as_str(), memory.searches.len()), (0.3, "nl", 1));
        drop(backend);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn rows_are_where_somebody_put_them_and_new_ones_where_they_belong() {
        let row = |id: &str, is_hidden| HomeRow { id: id.into(), is_hidden, ..HomeRow::default() };
        let ids = |own: &[HomeRow]| -> Vec<String> {
            arranged(&["going", "mine", "films", "shows"], own).into_iter().map(|row| row.id).collect()
        };
        assert_eq!(ids(&[]), ["going", "mine", "films", "shows"]);
        let own = [row("shows", false), row("gone", false), row("going", true), row("shows", true)];
        assert_eq!(ids(&own), ["shows", "going", "mine", "films"]);
        assert!(arranged(&["going"], &own)[0].is_hidden);
    }

    #[test]
    fn nothing_is_kept_of_a_search_if_somebody_wants_that() {
        let mut memory = Memory { keeps_searches: false, ..Memory::default() };
        memory.searched("first");
        assert!(memory.searches.is_empty());
    }

    #[test]
    fn what_is_remembered_is_there_at_the_next_start() {
        let root = std::env::temp_dir().join(format!("polarity-memory-{}", std::process::id()));
        let open = || Backend::open(Folders::under(root.clone()), polar_app::ArcSecretStore::unavailable()).unwrap();
        let backend = open();
        assert_eq!(backend.memory(), Memory::default());
        let place = Place { screen: "one".into(), x: 10.0, y: 20.5, width: 1280.0, height: 820.0, is_maximized: true };
        backend.remember(|memory| (memory.volume, memory.window) = (0.4, Some(place.clone())));
        drop(backend);
        let backend = open();
        assert_eq!(backend.memory(), Memory { volume: 0.4, window: Some(place), ..Memory::default() });
        drop(backend);
        std::fs::write(root.join("native.json"), "{ half of a").unwrap();
        assert_eq!(open().memory(), Memory::default(), "a broken file is no reason not to start");
        std::fs::remove_dir_all(root).ok();
    }
}
