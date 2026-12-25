//! Lists of titles. What was there last time is there at once, and a newer list replaces it.
//!
//! A list is one request. Logos and IMDb ids are looked up title by title once somebody sees them,
//! and are kept, so nothing on the screen waits for them.

use crate::ages::Limit;
use crate::keep::{self, Kept, now};
use crate::memory::{self, AnimeNames};
use crate::title::{Art, ArtKey, Kind, Title};
use crate::tmdb::{Shelf, Tmdb};
use crate::words::t;
use futures::StreamExt as _;
use polar_addon::{Meta, MetaPreview};
use polar_anime::{AnimeBrowseQuery, AnimeHome};
use polar_app::AppCore;
use polar_app::episode_ratings::{self, EpisodeRating};
use polar_index::{MetaMask, PersonPage};
use serde::{Deserialize, Serialize};
use std::borrow::{Borrow, Cow};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnimeShelf {
    Trending,
    Season,
    Upcoming,
    Top,
    Popular,
    Movies,
}

/// Whatever a shelf or a grid can show.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum List {
    Titles {
        kind: Kind,
        shelf: Shelf,
        genre: Option<String>,
    },
    Anime(AnimeShelf),
    AnimeGenre {
        genre: String,
        shelf: AnimeShelf,
    },
    /// Like the title with this IMDb id.
    Similar {
        kind: Kind,
        imdb: String,
    },
    Search {
        kind: Kind,
        words: String,
    },
    AnimeSearch(String),
    /// What fits a description.
    Described(String),
}

impl List {
    /// How old, in seconds, a list can be before a newer one is asked for.
    fn lasts(&self) -> u64 {
        match self {
            Self::Titles { .. } | Self::Search { .. } | Self::AnimeSearch(_) | Self::Described(_) => 60 * 60,
            Self::Anime(_) | Self::AnimeGenre { .. } => 2 * 60 * 60,
            Self::Similar { .. } => 24 * 60 * 60,
        }
    }

    pub fn is_search(&self) -> bool {
        matches!(self, Self::Search { .. } | Self::AnimeSearch(_) | Self::Described(_))
    }

    /// Searches are asked once. Everything else is likely to be seen again.
    fn is_anime(&self) -> bool {
        matches!(self, Self::Anime(_) | Self::AnimeGenre { .. } | Self::AnimeSearch(_))
    }

    fn is_kept(&self) -> bool {
        !self.is_search()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub titles: Vec<Title>,
    /// Asks for what comes after this page.
    pub next: Option<u32>,
}

/// What makes a shelf of anime out of all there is.
fn narrowed(shelf: AnimeShelf) -> AnimeBrowseQuery {
    let sorted = |sort: &str| AnimeBrowseQuery { sort: sort.to_owned(), ..Default::default() };
    match shelf {
        AnimeShelf::Trending => sorted("TRENDING_DESC"),
        AnimeShelf::Top => sorted("SCORE_DESC"),
        AnimeShelf::Popular => sorted("POPULARITY_DESC"),
        AnimeShelf::Movies => AnimeBrowseQuery { format: "MOVIE".to_owned(), ..Default::default() },
        AnimeShelf::Season => {
            let (season, year) = polar_anime::catalog::current_anime_season(now());
            AnimeBrowseQuery { season: season.to_owned(), year: year as u16, ..Default::default() }
        }
        AnimeShelf::Upcoming => AnimeBrowseQuery { status: "NOT_YET_RELEASED".to_owned(), ..Default::default() },
    }
}

/// The genres lists of a kind can be narrowed to.
pub fn genres(kind: Kind) -> &'static [&'static str] {
    polar_app::catalog::browse_genres(kind.name())
}

/// How many pages are asked for at most when a limit leaves nothing of the first ones.
const MOST_PAGES: usize = 5;
/// How long somebody who pressed a title waits to hear whether they may see it.
const PATIENCE: Duration = Duration::from_secs(8);
/// How many titles are looked up at the same time.
const AT_ONCE: usize = 8;
/// How long a logo that was looked up is trusted.
const ART_LASTS: u64 = 14 * 24 * 60 * 60;
const MOST_ART: usize = 8_000;
/// Short negative cache TTL so missing art responses do not hammer TMDB.
const MISS_LASTS: u64 = 15 * 60;
const MOST_MISSES: usize = 2_000;
const META_LASTS: u64 = 6 * 60 * 60;
const PERSON_LASTS: u64 = 7 * 24 * 60 * 60;
/// Bounded in-memory LRU capacities for recently read disk cache entries.
const MEM_LISTS: usize = if cfg!(target_os = "macos") { 24 } else { 48 };
const MEM_METAS: usize = if cfg!(target_os = "macos") { 12 } else { 24 };
const MEM_PEOPLE: usize = if cfg!(target_os = "macos") { 8 } else { 16 };
/// Disk cache limits applied lazily in the background.
const LISTS_DISK_LIMIT: u64 = 16 << 20;
const METAS_DISK_LIMIT: u64 = 32 << 20;
const PEOPLE_DISK_LIMIT: u64 = 16 << 20;

#[derive(Clone, PartialEq, Eq, Hash)]
struct ListFlightKey {
    source: String,
    list: List,
    cursor: Option<u32>,
}

/// Tiny bounded LRU cache holding `Arc<V>` so reads never copy values under lock.
struct MemCache<K, V> {
    cap: usize,
    tick: u64,
    entries: HashMap<K, (u64, u64, Arc<V>)>,
}

impl<K: Eq + std::hash::Hash + Clone, V> MemCache<K, V> {
    fn new(cap: usize) -> Self {
        Self { cap, tick: 0, entries: HashMap::new() }
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }

    fn get<Q>(&mut self, key: &Q) -> Option<(u64, Arc<V>)>
    where
        K: Borrow<Q>,
        Q: Eq + std::hash::Hash + ?Sized,
    {
        let next = self.next_tick();
        let entry = self.entries.get_mut(key)?;
        entry.0 = next;
        Some((entry.1, entry.2.clone()))
    }

    fn insert(&mut self, key: K, saved: u64, value: Arc<V>) {
        if self.cap == 0 {
            return;
        }
        let next = self.next_tick();
        if !self.entries.contains_key(&key)
            && self.entries.len() >= self.cap
            && let Some(oldest) = self.entries.iter().min_by_key(|(_, (seen, _, _))| *seen).map(|(k, _)| k.clone())
        {
            self.entries.remove(&oldest);
        }
        self.entries.insert(key, (next, saved, value));
    }
}

/// Cancellation-safe single-flight coalescer for concurrent identical requests.
struct Flight<K, V> {
    inflight: Mutex<HashMap<K, Weak<tokio::sync::OnceCell<Result<V, String>>>>>,
}

impl<K: Eq + std::hash::Hash + Clone, V: Clone> Flight<K, V> {
    fn new() -> Self {
        Self { inflight: Mutex::new(HashMap::new()) }
    }

    async fn run<F, Fut>(&self, key: K, work: F) -> anyhow::Result<V>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = anyhow::Result<V>>,
    {
        let (cell, is_leader) = {
            let mut map = self.inflight.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
                (existing, false)
            } else {
                let cell = Arc::new(tokio::sync::OnceCell::new());
                map.insert(key.clone(), Arc::downgrade(&cell));
                (cell, true)
            }
        };
        struct Guard<'a, K: Eq + std::hash::Hash, V> {
            map: &'a Mutex<HashMap<K, Weak<tokio::sync::OnceCell<Result<V, String>>>>>,
            key: Option<K>,
            cell: &'a Arc<tokio::sync::OnceCell<Result<V, String>>>,
        }
        impl<K: Eq + std::hash::Hash, V> Drop for Guard<'_, K, V> {
            fn drop(&mut self) {
                if let Some(key) = self.key.take() {
                    let mut map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
                    if map.get(&key).is_some_and(|weak| weak.as_ptr() == Arc::as_ptr(self.cell)) {
                        map.remove(&key);
                    }
                }
            }
        }
        let result = if is_leader {
            let _guard = Guard { map: &self.inflight, key: Some(key), cell: &cell };
            cell.get_or_init(|| async { work().await.map_err(|error| format!("{error:#}")) }).await
        } else {
            cell.get_or_init(|| async { work().await.map_err(|error| format!("{error:#}")) }).await
        };
        result.clone().map_err(anyhow::Error::msg)
    }
}

pub struct Catalog {
    pub(crate) core: Arc<AppCore>,
    http: reqwest::Client,
    memory: Arc<memory::Kept>,
    folder: PathBuf,
    lists: keep::Folder,
    metas: keep::Folder,
    people: keep::Folder,
    lists_mem: Mutex<MemCache<String, Page>>,
    metas_mem: Mutex<MemCache<String, Meta>>,
    people_mem: Mutex<MemCache<String, PersonPage>>,
    list_flight: Flight<ListFlightKey, Arc<Page>>,
    meta_flight: Flight<String, Arc<Meta>>,
    person_flight: Flight<String, Arc<PersonPage>>,
    art_file: PathBuf,
    art: Mutex<HashMap<ArtKey, Kept<Art>>>,
    art_misses: Mutex<HashMap<ArtKey, u64>>,
    art_write: Mutex<()>,
    art_changed: AtomicBool,
    tidied: AtomicBool,
    /// Descriptions can be looked for, or could not be learned this time.
    pub(crate) learned: tokio::sync::OnceCell<()>,
}

impl Catalog {
    pub fn open(core: Arc<AppCore>, http: reqwest::Client, folder: PathBuf, memory: Arc<memory::Kept>) -> Self {
        let art_file = folder.join("art.json");
        let art: HashMap<ArtKey, Kept<Art>> = std::fs::read(&art_file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .map(|mut art: HashMap<ArtKey, Kept<Art>>| {
                art.retain(|_, kept| kept.age() < ART_LASTS);
                art
            })
            .unwrap_or_default();
        Self {
            core,
            http,
            memory,
            lists: keep::Folder::new(folder.join("lists")),
            metas: keep::Folder::new(folder.join("titles")),
            people: keep::Folder::new(folder.join("people")),
            lists_mem: Mutex::new(MemCache::new(MEM_LISTS)),
            metas_mem: Mutex::new(MemCache::new(MEM_METAS)),
            people_mem: Mutex::new(MemCache::new(MEM_PEOPLE)),
            list_flight: Flight::new(),
            meta_flight: Flight::new(),
            person_flight: Flight::new(),
            folder,
            art_file,
            art: Mutex::new(art),
            art_misses: Mutex::new(HashMap::new()),
            art_write: Mutex::new(()),
            art_changed: AtomicBool::new(false),
            tidied: AtomicBool::new(false),
            learned: tokio::sync::OnceCell::new(),
        }
    }

    fn save_arc<T: Serialize + Send + Sync + 'static>(&self, folder: keep::Folder, key: String, value: Arc<T>) {
        self.schedule_tidy();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(move || folder.save(&key, &*value));
        } else {
            folder.save(&key, &*value);
        }
    }

    fn schedule_tidy(&self) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
        if self.tidied.swap(true, Ordering::AcqRel) {
            return;
        }
        let folder = self.folder.clone();
        handle.spawn(async move {
            tokio::time::sleep(Duration::from_secs(15)).await;
            let _ = tokio::task::spawn_blocking(move || {
                keep::shrink(&folder.join("lists"), LISTS_DISK_LIMIT);
                keep::shrink(&folder.join("titles"), METAS_DISK_LIMIT);
                keep::shrink(&folder.join("people"), PEOPLE_DISK_LIMIT);
            })
            .await;
        });
    }

    fn load_list(&self, key: &str) -> Option<(u64, Page)> {
        if let Some((saved, arc)) = self.lists_mem.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
            return Some((saved, (*arc).clone()));
        }
        let kept: Kept<Page> = self.lists.load(key)?;
        let arc = Arc::new(kept.value);
        self.lists_mem.lock().unwrap_or_else(PoisonError::into_inner).insert(key.to_owned(), kept.saved, arc.clone());
        Some((kept.saved, Arc::unwrap_or_clone(arc)))
    }

    fn load_title(&self, key: &str) -> Option<(u64, Meta)> {
        if let Some((saved, arc)) = self.metas_mem.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
            return Some((saved, (*arc).clone()));
        }
        let kept: Kept<Meta> = self.metas.load(key)?;
        let arc = Arc::new(kept.value);
        self.metas_mem.lock().unwrap_or_else(PoisonError::into_inner).insert(key.to_owned(), kept.saved, arc.clone());
        Some((kept.saved, Arc::unwrap_or_clone(arc)))
    }

    fn load_person(&self, key: &str) -> Option<(u64, PersonPage)> {
        if let Some((saved, arc)) = self.people_mem.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
            return Some((saved, (*arc).clone()));
        }
        let kept: Kept<PersonPage> = self.people.load(key)?;
        let arc = Arc::new(kept.value);
        self.people_mem.lock().unwrap_or_else(PoisonError::into_inner).insert(key.to_owned(), kept.saved, arc.clone());
        Some((kept.saved, Arc::unwrap_or_clone(arc)))
    }

    fn tmdb(&self) -> Option<Tmdb> {
        let config = self.core.settings().index_config();
        let key = config.tmdb_key.map(|key| key.trim().to_owned()).filter(|key| !key.is_empty())?;
        let language = config.language.filter(|language| !language.is_empty()).unwrap_or_else(|| "en-US".into());
        Some(Tmdb { http: self.http.clone(), key, language })
    }

    /// Whether TMDB takes the key that is in the settings.
    pub async fn try_key(&self) -> anyhow::Result<()> {
        let Some(tmdb) = self.tmdb() else { return Ok(()) };
        tmdb.list(Kind::Movie, Shelf::Popular, None, 1).await.map(|_| ())
    }

    /// Where lists come from. What is kept of one source is not shown for another.
    fn source(&self) -> Cow<'static, str> {
        let config = self.core.settings().index_config();
        let has_key = config.tmdb_key.as_deref().is_some_and(|key| !key.trim().is_empty());
        if !has_key {
            return Cow::Borrowed("cinemeta");
        }
        let parts = config.tmdb_modules;
        let without = [
            (parts.artwork, "artwork"),
            (parts.basic_info, "info"),
            (parts.credits, "credits"),
            (parts.episodes, "episodes"),
            (parts.more_like_this, "similar"),
        ];
        let without: String = without.iter().filter(|(is_on, _)| !is_on).map(|(_, name)| format!(" -{name}")).collect();
        match config.language.as_deref().filter(|language| !language.is_empty()) {
            None | Some("en-US") if without.is_empty() => Cow::Borrowed("tmdb en-US"),
            language => Cow::Owned(format!("tmdb {}{without}", language.unwrap_or("en-US"))),
        }
    }

    fn key(&self, list: &List) -> String {
        format!("{} {}", self.source_of(list), serde_json::to_string(list).unwrap_or_default())
    }

    /// The same with what is wanted of anime.
    fn source_of(&self, list: &List) -> String {
        let source = self.source();
        if !list.is_anime() {
            return source.into_owned();
        }
        self.memory.with(|memory| match (memory.shows_anime, memory.anime_names) {
            (false, _) => format!("{source} -anime"),
            (_, AnimeNames::English) => source.into_owned(),
            (_, AnimeNames::Romaji) => format!("{source} romaji"),
            (_, AnimeNames::Japanese) => format!("{source} japanese"),
        })
    }

    /// The first page as it was last time, and whether it is still new enough.
    pub fn remembered(&self, list: &List) -> Option<(Page, bool)> {
        let (saved, mut page) = self.load_list(&self.key(list))?;
        let fresh = now().saturating_sub(saved) < list.lasts();
        let limit = self.limit();
        let has_tmdb = limit.is_some() && self.core.indexer().has_tmdb();
        let art = self.art.lock().unwrap_or_else(PoisonError::into_inner);
        for title in &mut page.titles {
            if let Some(known) = title.art_key_compact().and_then(|key| art.get(&key)) {
                title.learn(&known.value);
            }
        }
        let Some(limit) = limit else { return Some((page, fresh)) };
        // Of some nobody knows the age yet.
        let is_known = !has_tmdb
            || !page.titles.iter().any(|title| title.art_key_compact().is_some_and(|key| !art.contains_key(&key)));
        page.titles.retain(|title| is_title_within(&art, title, limit));
        drop(art);
        Some((page, fresh && is_known))
    }

    /// The first page with all that is on it, whoever watches, if it is not from days ago.
    pub(crate) fn whole(&self, list: &List) -> Option<Page> {
        let (saved, page) = self.load_list(&self.key(list))?;
        (now().saturating_sub(saved) < 24 * 60 * 60).then_some(page)
    }

    /// What whoever watches now may see, if not everything.
    fn limit(&self) -> Option<Limit> {
        let status = self.core.account_status();
        let active = status.profiles.iter().find(|profile| Some(&profile.id) == status.active_profile_id.as_ref());
        let own = active.and_then(|profile| {
            let lock = profile.lock.as_ref()?;
            Some(Limit { age: lock.viewing_limit?, hides_unrated: lock.hide_unrated })
        });
        own.or_else(|| self.memory.with(|memory| memory.limits.get(&status.active_space).copied()))
    }

    pub fn has_limit(&self) -> bool {
        self.limit().is_some()
    }

    /// Whether anybody can be asked from which age titles are.
    pub fn knows_ages(&self) -> bool {
        self.core.indexer().has_tmdb()
    }

    fn is_recent_miss(&self, key: &ArtKey) -> bool {
        let misses = self.art_misses.lock().unwrap_or_else(PoisonError::into_inner);
        misses.get(key).is_some_and(|&at| now().saturating_sub(at) < MISS_LASTS)
    }

    fn record_miss(&self, key: ArtKey) {
        let t = now();
        let mut misses = self.art_misses.lock().unwrap_or_else(PoisonError::into_inner);
        if misses.len() >= MOST_MISSES {
            misses.retain(|_, &mut at| t.saturating_sub(at) < MISS_LASTS);
            if misses.len() >= MOST_MISSES {
                misses.clear();
            }
        }
        misses.insert(key, t);
    }

    fn clear_miss(&self, key: &ArtKey) {
        self.art_misses.lock().unwrap_or_else(PoisonError::into_inner).remove(key);
    }

    /// By what is known now. A title that should have been looked up and was not is out.
    fn is_within(&self, title: &Title, limit: Limit) -> bool {
        let Some(key) = title.art_key_compact() else { return limit.allows(title.certification.as_deref()) };
        let art = self.art.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(known) = art.get(&key) else { return false };
        limit.allows(known.value.certification.as_deref().or(title.certification.as_deref()))
    }

    #[cfg(test)]
    pub fn know(&self, title: &Title, certification: Option<&str>) {
        let key = title.art_key_compact().unwrap();
        let art = Art { certification: certification.map(str::to_owned), ..Art::default() };
        self.art.lock().unwrap().insert(key.clone(), Kept { saved: now(), value: art });
        self.clear_miss(&key);
    }

    async fn learn_ages(self: &Arc<Self>, titles: &[Title]) {
        let needed: Vec<(Kind, Option<u64>, Option<String>, ArtKey)> = {
            if !self.core.indexer().has_tmdb() {
                return;
            }
            let art = self.art.lock().unwrap_or_else(PoisonError::into_inner);
            let mut seen = HashSet::with_capacity(titles.len());
            let mut candidates = Vec::new();
            for title in titles {
                let Some(key) = title.art_key_compact() else { continue };
                if !art.contains_key(&key) && seen.insert(key.clone()) {
                    candidates.push((title.kind, title.tmdb, title.imdb.clone(), key));
                }
            }
            drop(art);
            let misses = self.art_misses.lock().unwrap_or_else(PoisonError::into_inner);
            let t = now();
            candidates
                .into_iter()
                .filter(|(.., key)| !misses.get(key).is_some_and(|&at| t.saturating_sub(at) < MISS_LASTS))
                .collect()
        };
        futures::stream::iter(needed)
            .for_each_concurrent(AT_ONCE, async |(kind, tmdb, imdb, key)| {
                self.fetch_art(key, kind, tmdb, imdb.as_deref(), false).await;
            })
            .await;
    }

    async fn learn_person_ages(self: &Arc<Self>, person: &mut PersonPage) {
        let needed: Vec<(Kind, Option<u64>, Option<String>, ArtKey)> = {
            if !self.core.indexer().has_tmdb() {
                return;
            }
            let art = self.art.lock().unwrap_or_else(PoisonError::into_inner);
            let mut seen = HashSet::new();
            let mut candidates = Vec::new();
            for list in works_of(person) {
                for preview in list.iter() {
                    let Some(key) = ArtKey::from_preview(preview) else { continue };
                    if !art.contains_key(&key) && seen.insert(key.clone()) {
                        let kind = Kind::of(&preview.ty);
                        let tmdb = preview.id.strip_prefix("tmdb:").and_then(|id| id.parse().ok());
                        let imdb = preview.id.starts_with("tt").then(|| preview.id.clone());
                        candidates.push((kind, tmdb, imdb, key));
                    }
                }
            }
            drop(art);
            let misses = self.art_misses.lock().unwrap_or_else(PoisonError::into_inner);
            let t = now();
            candidates
                .into_iter()
                .filter(|(.., key)| !misses.get(key).is_some_and(|&at| t.saturating_sub(at) < MISS_LASTS))
                .collect()
        };
        futures::stream::iter(needed)
            .for_each_concurrent(AT_ONCE, async |(kind, tmdb, imdb, key)| {
                self.fetch_art(key, kind, tmdb, imdb.as_deref(), false).await;
            })
            .await;
    }

    /// Whether whoever watches now may see a title.
    pub async fn may_see(self: &Arc<Self>, title: &Title) -> bool {
        let Some(limit) = self.limit() else { return true };
        let Some(key) = title.art_key_compact() else {
            return limit.allows(title.certification.as_deref());
        };
        if let Some(known) = self.art.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
            return limit.allows(known.value.certification.as_deref().or(title.certification.as_deref()));
        }
        if !self.is_recent_miss(&key) && self.core.indexer().has_tmdb() {
            // Without an answer it is as if nobody knew.
            tokio::time::timeout(PATIENCE, self.fetch_art(key, title.kind, title.tmdb, title.imdb.as_deref(), false))
                .await
                .ok();
        }
        self.is_within(title, limit)
    }

    /// Adds what is known about the pictures of `titles`.
    fn teach(&self, titles: &mut [Title]) {
        let art = self.art.lock().unwrap_or_else(PoisonError::into_inner);
        for title in titles {
            if let Some(known) = title.art_key_compact().and_then(|key| art.get(&key)) {
                title.learn(&known.value);
            }
        }
    }

    /// Asks for the page after `cursor`, or for the first one.
    pub async fn fetch(self: &Arc<Self>, list: &List, cursor: Option<u32>) -> anyhow::Result<Page> {
        let mut page = self.fetch_all(list, cursor).await?;
        let Some(limit) = self.limit() else { return Ok(page) };
        for _ in 0..MOST_PAGES {
            self.learn_ages(&page.titles).await;
            {
                let art = self.art.lock().unwrap_or_else(PoisonError::into_inner);
                for title in &mut page.titles {
                    if let Some(known) = title.art_key_compact().and_then(|key| art.get(&key)) {
                        title.learn(&known.value);
                    }
                }
                page.titles.retain(|title| is_title_within(&art, title, limit));
            }
            match page.next {
                Some(next) if page.titles.is_empty() => page = self.fetch_all(list, Some(next)).await?,
                _ => return Ok(page),
            }
        }
        page.titles.clear();
        Ok(page)
    }

    pub(crate) async fn fetch_all(&self, list: &List, cursor: Option<u32>) -> anyhow::Result<Page> {
        let source = self.source_of(list);
        let flight_key = ListFlightKey { source: source.clone(), list: list.clone(), cursor };
        let page = self
            .list_flight
            .run(flight_key, || async move {
                let mut page = self.ask(list, cursor).await?;
                let keep: Vec<bool> = {
                    let mut seen = HashSet::with_capacity(page.titles.len());
                    page.titles.iter().map(|title| seen.insert(title.id.as_str())).collect()
                };
                let mut iter = keep.into_iter();
                page.titles.retain(|_| iter.next().unwrap_or(false));
                self.teach(&mut page.titles);
                let arc = Arc::new(page);
                if cursor.is_none() && list.is_kept() && !arc.titles.is_empty() {
                    let key = format!("{source} {}", serde_json::to_string(list).unwrap_or_default());
                    self.lists_mem.lock().unwrap_or_else(PoisonError::into_inner).insert(
                        key.clone(),
                        now(),
                        arc.clone(),
                    );
                    self.save_arc(self.lists.clone(), key, arc.clone());
                }
                Ok(arc)
            })
            .await?;
        Ok(Arc::unwrap_or_clone(page))
    }

    async fn ask(&self, list: &List, cursor: Option<u32>) -> anyhow::Result<Page> {
        let index = self.core.indexer();
        let previews = |previews: Vec<_>| previews.into_iter().map(Title::from_preview).collect::<Vec<_>>();
        let number = cursor.unwrap_or(1);
        let (shows_anime, names) = self.memory.with(|memory| (memory.shows_anime, memory.anime_names));
        if list.is_anime() && !shows_anime {
            return Ok(Page::default());
        }
        let anime_title = |item| Title::from_anime(item, names);
        Ok(match list {
            List::Titles { kind, shelf, genre } => {
                if let Some(tmdb) = self.tmdb() {
                    let (titles, more) = tmdb.list(*kind, *shelf, genre.as_deref(), number).await?;
                    return Ok(Page { titles, next: more.then_some(number + 1) });
                }
                // Cinemeta counts titles, not pages.
                let skip = cursor.unwrap_or(0);
                let titles = previews(index.catalog(kind.name(), shelf.id(), skip, genre.as_deref()).await?);
                let next = (!titles.is_empty()).then_some(skip + titles.len() as u32);
                Page { titles, next }
            }
            List::Described(words) => Page { titles: self.described(words).await, next: None },
            List::Similar { kind, imdb } => {
                Page { titles: previews(index.recommend(kind.name(), imdb).await?), next: None }
            }
            List::Search { kind, words } => {
                let titles = match self.tmdb() {
                    Some(tmdb) => tmdb.search(*kind, words).await?,
                    None => previews(index.search(kind.name(), words).await?),
                };
                Page { titles, next: None }
            }
            List::Anime(shelf) if cursor.is_none() => {
                // One question for all shelves. Asked at the same time, they share the answer.
                let home =
                    self.core.anime_catalog.home(&self.core.anime_lists, true).await.map_err(anyhow::Error::msg)?;
                let AnimeHome { season, trending, upcoming, top, popular, movies } = home;
                let items = match shelf {
                    AnimeShelf::Trending => trending,
                    AnimeShelf::Season => season,
                    AnimeShelf::Upcoming => upcoming,
                    AnimeShelf::Top => top,
                    AnimeShelf::Popular => popular,
                    AnimeShelf::Movies => movies,
                };
                Page { titles: items.into_iter().map(anime_title).collect(), next: Some(2) }
            }
            List::Anime(_) | List::AnimeGenre { .. } | List::AnimeSearch(_) => {
                let (anime, lists) = (&self.core.anime_catalog, &self.core.anime_lists);
                let found = match list {
                    List::Anime(shelf) => {
                        let name = match shelf {
                            AnimeShelf::Trending => "trending",
                            AnimeShelf::Season => "season",
                            AnimeShelf::Upcoming => "upcoming",
                            AnimeShelf::Top => "top",
                            AnimeShelf::Popular => "popular",
                            AnimeShelf::Movies => "movies",
                        };
                        anime.catalog_shelf(name, None, number, lists).await
                    }
                    List::AnimeGenre { genre, shelf: AnimeShelf::Popular } => {
                        anime.catalog_shelf("popular", Some(genre), number, lists).await
                    }
                    List::AnimeGenre { genre, shelf } => {
                        let query = AnimeBrowseQuery { genre: genre.clone(), page: number, ..narrowed(*shelf) };
                        anime.browse(&query, lists).await
                    }
                    List::AnimeSearch(words) => {
                        let query = AnimeBrowseQuery { search: words.clone(), page: number, ..Default::default() };
                        anime.browse(&query, lists).await
                    }
                    _ => unreachable!("the other lists were asked above"),
                };
                let found = found.map_err(anyhow::Error::msg)?;
                let next = found.has_next_page.then_some(number + 1);
                Page { titles: found.items.into_iter().map(anime_title).collect(), next }
            }
        })
    }

    /// Whether a look at the title itself would tell more about it.
    pub fn is_worth_a_look(&self, title: &Title) -> bool {
        let Some(key) = title.art_key_compact() else { return false };
        if !self.core.indexer().has_tmdb() {
            return false;
        }
        if self.art.lock().unwrap_or_else(PoisonError::into_inner).contains_key(&key) {
            return false;
        }
        !self.is_recent_miss(&key)
    }

    /// One request, and none once the answer is known.
    pub async fn look_up(self: &Arc<Self>, title: &Title) -> Option<Art> {
        let key = title.art_key_compact()?;
        self.fetch_art(key, title.kind, title.tmdb, title.imdb.as_deref(), true).await
    }

    async fn fetch_art(
        self: &Arc<Self>,
        key: ArtKey,
        kind: Kind,
        tmdb: Option<u64>,
        imdb: Option<&str>,
        want_value: bool,
    ) -> Option<Art> {
        if let Some(known) = self.art.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
            return want_value.then(|| known.value.clone());
        }
        if self.is_recent_miss(&key) {
            return None;
        }
        let Some(found) = self.core.indexer().anime_art(kind.name(), tmdb, imdb).await else {
            self.record_miss(key);
            return None;
        };
        let art = Art {
            imdb: found.imdb_id,
            tmdb: Some(found.tmdb_id),
            wide: found.background.map(|url| url.replace("/w1280/", "/w780/")),
            logo: found.logo,
            certification: found.certification,
        };
        let returned = want_value.then(|| art.clone());
        let kept = Kept { saved: now(), value: art };
        self.art.lock().unwrap_or_else(PoisonError::into_inner).insert(key.clone(), kept);
        self.clear_miss(&key);
        if !self.art_changed.swap(true, Ordering::AcqRel) {
            let catalog = self.clone();
            tokio::spawn(async move {
                // Look-ups come by the dozen.
                tokio::time::sleep(Duration::from_secs(2)).await;
                let _ = tokio::task::spawn_blocking(move || catalog.keep_art()).await;
            });
        }
        returned
    }

    /// Writes down what was looked up. Called a moment after a look-up and when the app quits.
    pub fn keep_art(&self) {
        if !self.art_changed.load(Ordering::Acquire) {
            return;
        }
        let _writing = self.art_write.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.art_changed.swap(false, Ordering::AcqRel) {
            return;
        }
        let snapshot: HashMap<ArtKey, Kept<Art>> = {
            let mut art = self.art.lock().unwrap_or_else(PoisonError::into_inner);
            if art.len() > MOST_ART {
                let drop_count = art.len() - MOST_ART;
                let mut ages: Vec<u64> = art.values().map(|kept| kept.saved).collect();
                let (_, &mut oldest, _) = ages.select_nth_unstable(drop_count);
                art.retain(|_, kept| kept.saved >= oldest);
                if art.len() > MOST_ART {
                    let mut excess = art.len() - MOST_ART;
                    art.retain(|_, kept| {
                        if excess > 0 && kept.saved == oldest {
                            excess -= 1;
                            false
                        } else {
                            true
                        }
                    });
                }
            }
            art.iter().map(|(key, kept)| (key.clone(), Kept { saved: kept.saved, value: kept.value.clone() })).collect()
        };
        if let Err(error) = serde_json::to_vec(&snapshot)
            .map_err(std::io::Error::other)
            .and_then(|bytes| keep::write(&self.art_file, &bytes))
        {
            tracing::warn!("could not keep what was looked up: {error}");
        }
    }

    /// The id episodes and sources are asked by.
    pub async fn id_of(self: &Arc<Self>, title: &Title) -> String {
        if let Some(imdb) = &title.imdb {
            return imdb.clone();
        }
        let looked_up = if title.tmdb.is_some() { self.look_up(title).await } else { None };
        looked_up.and_then(|art| art.imdb).unwrap_or_else(|| title.id.clone())
    }

    /// What has a name, in English and with its IMDb id, whichever source the catalog has.
    pub async fn named(&self, kind: Kind, words: &str) -> anyhow::Result<Vec<Title>> {
        let found = self.core.indexer().search(kind.name(), words).await?;
        Ok(found.into_iter().map(Title::from_preview).collect())
    }

    /// Everything about a title as it was last time, and whether it is still new enough.
    pub fn remembered_title(&self, kind: Kind, id: &str) -> Option<(Meta, bool)> {
        self.kept_title(kind, id).map(|(meta, age)| (meta, age < META_LASTS))
    }

    /// The same with how many seconds ago that was.
    pub fn kept_title(&self, kind: Kind, id: &str) -> Option<(Meta, u64)> {
        let (saved, meta) = self.load_title(&format!("{} {} {id}", self.source(), kind.name()))?;
        let age = now().saturating_sub(saved);
        Some((meta, age))
    }

    /// A title of which somebody only has the id.
    pub async fn title_of(&self, kind: Kind, id: &str) -> anyhow::Result<Title> {
        let meta = match self.kept_title(kind, id) {
            Some((meta, _)) => meta,
            None => self.title(kind, id).await?,
        };
        Ok(Title { id: id.to_owned(), ..Title::from_preview(meta.preview) })
    }

    /// The words about a title without its episodes, which take longer.
    pub async fn overview(&self, kind: Kind, id: &str) -> anyhow::Result<Meta> {
        Ok(self.core.indexer().meta_with(kind.name(), id, MetaMask::Overview).await?)
    }

    pub async fn title(&self, kind: Kind, id: &str) -> anyhow::Result<Meta> {
        let key = format!("{} {} {id}", self.source(), kind.name());
        let fetched = self
            .meta_flight
            .run(key.clone(), || async move {
                let meta = Arc::new(self.core.meta(kind.name(), id).await?);
                self.metas_mem.lock().unwrap_or_else(PoisonError::into_inner).insert(key.clone(), now(), meta.clone());
                self.save_arc(self.metas.clone(), key, meta.clone());
                Ok(meta)
            })
            .await?;
        Ok(Arc::unwrap_or_clone(fetched))
    }

    pub(crate) fn keep_title(&self, kind: Kind, id: &str, meta: &Meta) {
        let key = format!("{} {} {id}", self.source(), kind.name());
        let arc = Arc::new(meta.clone());
        self.metas_mem.lock().unwrap_or_else(PoisonError::into_inner).insert(key.clone(), now(), arc.clone());
        self.save_arc(self.metas.clone(), key, arc);
    }

    /// A show with what IMDb's users think of each episode, or `None` if they have not said.
    /// How many of them said so is beside it.
    pub async fn rated(&self, id: &str, mut meta: Meta) -> Option<(Meta, Votes)> {
        let ratings = episode_ratings::get(id).await;
        rate(&mut meta, &ratings).then(|| {
            self.keep_title(Kind::Series, id, &meta);
            let votes =
                ratings.iter().filter_map(|rating| Some(((rating.season, rating.episode), rating.votes?))).collect();
            (meta, votes)
        })
    }

    /// The link to a trailer. It is good for a day.
    pub async fn trailer(&self, imdb: &str) -> Option<String> {
        self.core.trailer(imdb).await.map(|trailer| trailer.url)
    }

    fn person_key(&self, id: u64) -> String {
        format!("{} {id}", self.source())
    }

    /// Somebody as they were known last time, and whether that is still new enough.
    pub fn remembered_person(&self, id: u64) -> Option<(PersonPage, bool)> {
        let (saved, mut person) = self.load_person(&self.person_key(id))?;
        let fresh = now().saturating_sub(saved) < PERSON_LASTS;
        let Some(limit) = self.limit() else { return Some((person, fresh)) };
        let has_tmdb = self.core.indexer().has_tmdb();
        let art = self.art.lock().unwrap_or_else(PoisonError::into_inner);
        let is_known = !has_tmdb
            || !works_of(&mut person)
                .iter()
                .flat_map(|list| list.iter())
                .any(|preview| ArtKey::from_preview(preview).is_some_and(|key| !art.contains_key(&key)));
        for list in works_of(&mut person) {
            list.retain(|preview| is_preview_within(&art, preview, limit));
        }
        drop(art);
        Some((person, fresh && is_known))
    }

    pub async fn person(self: &Arc<Self>, id: u64) -> anyhow::Result<PersonPage> {
        let key = self.person_key(id);
        let fetched = self
            .person_flight
            .run(key.clone(), || async move {
                let person = Arc::new(self.core.indexer().person(id).await?);
                self.people_mem.lock().unwrap_or_else(PoisonError::into_inner).insert(
                    key.clone(),
                    now(),
                    person.clone(),
                );
                self.save_arc(self.people.clone(), key, person.clone());
                Ok(person)
            })
            .await?;
        let mut person = Arc::unwrap_or_clone(fetched);
        if self.has_limit() {
            self.learn_person_ages(&mut person).await;
        }
        self.narrow(&mut person);
        Ok(person)
    }

    /// Leaves out what whoever watches now may not see.
    fn narrow(&self, person: &mut PersonPage) {
        let Some(limit) = self.limit() else { return };
        let art = self.art.lock().unwrap_or_else(PoisonError::into_inner);
        for list in works_of(person) {
            list.retain(|preview| is_preview_within(&art, preview, limit));
        }
    }
}

fn is_title_within(art: &HashMap<ArtKey, Kept<Art>>, title: &Title, limit: Limit) -> bool {
    let Some(key) = title.art_key_compact() else {
        return limit.allows(title.certification.as_deref());
    };
    let Some(known) = art.get(&key) else { return false };
    limit.allows(known.value.certification.as_deref().or(title.certification.as_deref()))
}

fn is_preview_within(art: &HashMap<ArtKey, Kept<Art>>, preview: &MetaPreview, limit: Limit) -> bool {
    let Some(key) = ArtKey::from_preview(preview) else {
        return limit.allows(preview.certification.as_deref());
    };
    let Some(known) = art.get(&key) else { return false };
    limit.allows(known.value.certification.as_deref().or(preview.certification.as_deref()))
}

fn works_of(person: &mut PersonPage) -> [&mut Vec<MetaPreview>; 3] {
    [&mut person.acting, &mut person.directing, &mut person.writing]
}

/// How many people rated an episode, by its season and its number.
pub type Votes = HashMap<(u32, u32), u64>;

/// Writes ratings down with their episodes. Returns whether there was one.
fn rate(meta: &mut Meta, ratings: &[EpisodeRating]) -> bool {
    let known: HashMap<_, _> = ratings.iter().map(|rating| ((rating.season, rating.episode), rating.rating)).collect();
    let mut is_any = false;
    for video in &mut meta.videos {
        if let Some(rating) = known.get(&(video.season, video.episode)) {
            video.rating = Some(format!("{rating:.1}"));
            is_any = true;
        }
    }
    is_any
}

/// What somebody did, and in which titles, with their part in each.
pub fn works(person: &PersonPage) -> Vec<(&'static str, Vec<(Title, Option<String>)>)> {
    let mut roles: HashMap<(&str, &str), Option<&str>> = HashMap::with_capacity(person.roles.len());
    for role in &person.roles {
        roles.entry((role.list.as_str(), role.id.as_str())).or_insert(role.name.as_deref());
    }
    let lists = [
        (t("Acting"), "acting", &person.acting),
        (t("Directing"), "directing", &person.directing),
        (t("Writing"), "writing", &person.writing),
    ];
    let mut works: Vec<_> = lists
        .into_iter()
        .filter(|(.., titles)| !titles.is_empty())
        .map(|(name, list, titles)| {
            (
                name,
                titles
                    .iter()
                    .map(|title| {
                        let part = roles.get(&(list, title.id.as_str())).copied().flatten().map(str::to_owned);
                        (Title::from_preview(title.clone()), part)
                    })
                    .collect(),
            )
        })
        .collect();
    // What they are known for comes first.
    works.sort_by_key(|(name, _)| person.known_for.as_deref() != Some(*name));
    works
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratings_go_to_their_episodes() {
        let mut meta: Meta = serde_json::from_value(serde_json::json!({
            "id": "tt1", "type": "series", "name": "A show",
            "videos": [
                { "id": "tt1:1:1", "title": "One", "season": 1, "episode": 1, "rating": "5" },
                { "id": "tt1:1:2", "title": "Two", "season": 1, "episode": 2, "rating": "6.5" },
            ],
        }))
        .unwrap();
        assert!(!rate(&mut meta, &[]));
        assert!(rate(&mut meta, &[EpisodeRating { season: 1, episode: 1, rating: 9.0, votes: None }]));
        let ratings: Vec<_> = meta.videos.iter().map(|video| video.rating.as_deref()).collect();
        assert_eq!(ratings, [Some("9.0"), Some("6.5")]);
    }

    #[test]
    fn what_somebody_is_known_for_comes_first() {
        let person: PersonPage = serde_json::from_value(serde_json::json!({
            "id": 1, "name": "Somebody", "knownFor": "Directing",
            "acting": [{ "id": "tt1", "type": "movie", "name": "A film" }],
            "directing": [{ "id": "tt1", "type": "movie", "name": "A film" }, { "id": "tt2", "type": "series", "name": "A show" }],
            "roles": [{ "id": "tt1", "list": "acting", "name": "A guest" }, { "id": "tt1", "list": "directing", "name": "Director" }],
        }))
        .unwrap();
        let works = works(&person);
        assert_eq!(
            works.iter().map(|(name, titles)| (*name, titles.len())).collect::<Vec<_>>(),
            [("Directing", 2), ("Acting", 1)]
        );
        assert_eq!(works[0].1[0].1.as_deref(), Some("Director"));
        assert_eq!(works[0].1[1].1, None);
        assert_eq!(works[1].1[0].1.as_deref(), Some("A guest"));
    }
}
