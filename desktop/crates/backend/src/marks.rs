//! What the user thinks of titles, and how far they say they are with them.
//!
//! A film or a show has one mark. Anime that is one show here can be several at AniList and MyAnimeList, and
//! then each of those has its own.

use crate::diary::{Entry, News};
use crate::household::LOCAL;
use crate::keep;
use crate::say;
use crate::title::{Kind, Meta, Title, Video};
use crate::words::t;
use chrono::{Days, NaiveDate};
use polar_anime::anime_lists::{AnimeMapping, SeasonNumbers};
use polar_app::trackers::TrackerService as Service;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// An anime part that nothing came out of for this many days has ended.
const QUIET: u64 = 30;
/// How many changes wait for an account at most.
const MOST_WAITING: usize = 5000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Watching,
    Planned,
    Completed,
    Paused,
    Dropped,
    /// Seen before, and watched once more.
    Again,
}

impl Status {
    pub const ALL: [Self; 6] =
        [Self::Watching, Self::Planned, Self::Completed, Self::Paused, Self::Dropped, Self::Again];

    pub fn name(self) -> &'static str {
        match self {
            Self::Watching => t("Watching"),
            Self::Planned => t("Planned"),
            Self::Completed => t("Completed"),
            Self::Paused => t("On hold"),
            Self::Dropped => t("Dropped"),
            Self::Again => t("Rewatching"),
        }
    }

    /// Whether somebody with this status still wants to see it.
    pub fn is_wanted(self) -> bool {
        !matches!(self, Self::Completed | Self::Dropped)
    }
}

/// What the two services call an anime.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Anime {
    pub anilist: Option<u32>,
    pub mal: Option<u32>,
}

impl Anime {
    pub fn is_same(&self, other: &Self) -> bool {
        self == other
            || self.anilist.is_some() && self.anilist == other.anilist
            || self.mal.is_some() && self.mal == other.mal
    }

    pub fn id_at(&self, service: Service) -> Option<u32> {
        match service {
            Service::Anilist => self.anilist,
            Service::Mal => self.mal,
            _ => None,
        }
    }

    pub fn is_any(&self) -> bool {
        self.anilist.is_some() || self.mal.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub anime: Anime,
    /// The season here it begins with, if it is not all of the title.
    pub season: Option<u32>,
    /// From 1 to 100, as AniList keeps it. 0 is none.
    pub score: u8,
    pub status: Option<Status>,
    /// How many episodes were seen.
    pub seen: u32,
    /// How many there are, as far as that is known.
    pub total: Option<u32>,
    /// How often it was seen again.
    pub again: u32,
    pub started: Option<NaiveDate>,
    pub finished: Option<NaiveDate>,
    /// What the user wrote about it for themselves.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// When it was changed, in milliseconds since 1970.
    pub at: u64,
}

impl Mark {
    /// The score in halves of a star, from 1 to 10.
    pub fn halves(&self) -> Option<u8> {
        halves(self.score)
    }

    /// The score as the user reads it, in stars or from 0.1 to 10.
    pub fn told(&self, in_numbers: bool) -> Option<String> {
        told(self.score, in_numbers)
    }

    /// The same after `episode` was seen to its end. `None` if that changes nothing.
    pub fn watched(&self, episode: u32, today: NaiveDate) -> Option<Self> {
        let total = self.total.filter(|total| *total > 0);
        let episode = episode.min(total.unwrap_or(episode));
        let is_last = total == Some(episode);
        let mut then = self.clone();
        match self.status {
            Some(Status::Completed) => {
                // One episode somebody liked is not all of it again.
                if is_last || episode != 1 {
                    return None;
                }
                (then.status, then.seen) = (Some(Status::Again), 1);
                return Some(then);
            }
            Some(Status::Watching | Status::Again) if episode <= self.seen => return None,
            _ => {}
        }
        then.seen = episode.max(self.seen);
        let is_again = self.status == Some(Status::Again);
        if self.seen == 0 && !is_again {
            then.started = self.started.or(Some(today));
        }
        if is_last {
            then.status = Some(Status::Completed);
            then.again += u32::from(is_again);
            then.finished = self.finished.or(Some(today));
        } else if !is_again {
            then.status = Some(Status::Watching);
        }
        Some(then)
    }

    /// The same after somebody changed it themselves.
    pub fn with(&self, wish: &Wish, today: NaiveDate) -> Self {
        let mut then = self.clone();
        match *wish {
            Wish::Notes(ref notes) => then.notes = notes.trim().to_owned(),
            Wish::Score(score) => then.score = score.min(100),
            Wish::Again(count) => then.again = count,
            Wish::Status(status) => {
                then.status = status;
                match status {
                    Some(Status::Completed) => {
                        then.seen = self.total.unwrap_or(self.seen);
                        then.finished = self.finished.or(Some(today));
                    }
                    Some(Status::Again) if self.status == Some(Status::Completed) => then.seen = 0,
                    Some(Status::Watching) => then.started = self.started.or(Some(today)),
                    _ => {}
                }
            }
            Wish::Seen(seen) => {
                then.seen = seen.min(self.total.unwrap_or(seen));
                if self.total.is_some_and(|total| total > 0 && then.seen == total) {
                    then.again += u32::from(self.status == Some(Status::Again));
                    then.status = Some(Status::Completed);
                    then.finished = self.finished.or(Some(today));
                } else if then.seen > 0 && matches!(self.status, None | Some(Status::Planned | Status::Completed)) {
                    then.status = Some(Status::Watching);
                    then.started = self.started.or(Some(today));
                }
            }
        }
        then
    }

    /// What an account knows, with what it does not say taken from here.
    pub fn joined(&self, theirs: &Self) -> Self {
        let (newer, older) = if self.at > theirs.at { (self, theirs) } else { (theirs, self) };
        Self {
            anime: Anime {
                anilist: self.anime.anilist.or(theirs.anime.anilist),
                mal: self.anime.mal.or(theirs.anime.mal),
            },
            season: self.season.or(theirs.season),
            score: match (newer.score, older.score) {
                (0, score) => score,
                // Most services only keep whole points of ten.
                (score, own)
                    if own == self.score && own > 0 && score.is_multiple_of(10) && halves(own) == halves(score) =>
                {
                    own
                }
                (score, _) => score,
            },
            status: newer.status.or(older.status),
            // Whoever watches it again begins at 0.
            seen: if newer.status == Some(Status::Again) { newer.seen } else { newer.seen.max(older.seen) },
            total: theirs.total.or(self.total),
            again: newer.again.max(older.again),
            started: newer.started.or(older.started),
            finished: newer.finished.or(older.finished),
            notes: if newer.notes.is_empty() { &older.notes } else { &newer.notes }.clone(),
            at: newer.at,
        }
    }
}

/// A score as it is written, such as `4.5` stars or `8.7`.
pub fn told(score: u8, in_numbers: bool) -> Option<String> {
    if in_numbers {
        return (score > 0)
            .then(|| if score >= 100 { "10".to_owned() } else { format!("{}.{}", score / 10, score % 10) });
    }
    let halves = halves(score)?;
    Some(if halves.is_multiple_of(2) { (halves / 2).to_string() } else { format!("{}.5", halves / 2) })
}

fn halves(score: u8) -> Option<u8> {
    (score > 0).then(|| ((u16::from(score) + 5) / 10).clamp(1, 10) as u8)
}

/// One thing the user changes on a mark.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Notes(String),
    Score(u8),
    Status(Option<Status>),
    Seen(u32),
    Again(u32),
}

/// A title with its marks. There is enough of it to show its card.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marked {
    pub kind: Kind,
    pub name: String,
    #[serde(default)]
    pub art: Option<String>,
    #[serde(default)]
    pub anime: bool,
    #[serde(default)]
    pub marks: Vec<Mark>,
}

impl Marked {
    pub fn of(title: &Title) -> Self {
        Self {
            kind: title.kind,
            name: title.name.clone(),
            art: title.wide.first().cloned(),
            anime: title.anime,
            marks: Vec::new(),
        }
    }

    /// The score of all of it, in halves of a star.
    pub fn halves(&self) -> Option<u8> {
        halves(self.score()?)
    }

    /// The score of all of it, from 1 to 100.
    pub fn score(&self) -> Option<u8> {
        let (sum, count) = self
            .marks
            .iter()
            .filter(|mark| mark.score > 0)
            .fold((0u32, 0u32), |(sum, count), mark| (sum + u32::from(mark.score), count + 1));
        Some(sum.checked_div(count)? as u8)
    }

    /// How it stands with all of it. What comes next counts more than what is over.
    pub fn status(&self) -> Option<Status> {
        use Status::*;
        let rank = |status: Status| match status {
            Watching => 0u8,
            Again => 1,
            Paused => 2,
            Planned => 3,
            Dropped => 4,
            Completed => 5,
        };
        let (mut main, mut any) = (None::<(u8, Status)>, None::<(u8, Status)>);
        for mark in &self.marks {
            let Some(status) = mark.status else { continue };
            let r = rank(status);
            if any.is_none_or(|(best, _)| r < best) {
                any = Some((r, status));
            }
            if mark.season != Some(0) && main.is_none_or(|(best, _)| r < best) {
                main = Some((r, status));
            }
        }
        main.or(any).map(|(_, status)| status)
    }

    /// How far somebody is with the part they are at.
    pub fn going(&self) -> Option<&Mark> {
        let status = self.status()?;
        self.marks.iter().rev().find(|mark| mark.status == Some(status))
    }

    /// When any of it was changed last.
    pub fn at(&self) -> u64 {
        self.marks.iter().map(|mark| mark.at).max().unwrap_or(0)
    }

    pub fn mark(&self, anime: &Anime) -> Option<&Mark> {
        self.marks.iter().find(|mark| mark.anime.is_same(anime))
    }

    fn put(&mut self, mark: Mark) {
        match self.marks.iter_mut().find(|known| known.anime.is_same(&mark.anime)) {
            Some(known) => *known = mark,
            None => self.marks.push(mark),
        }
        self.marks.sort_by_key(|mark| (mark.season.is_none_or(|season| season == 0), mark.season));
    }
}

/// What an account has yet to hear.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Waiting {
    pub service: Service,
    /// What the service calls it.
    pub anime: u32,
    /// What it is kept by here.
    pub title: String,
    pub change: Change,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Change {
    /// This episode was seen. What that means there depends on what they have.
    Watched(u32),
    /// The user wants to see it. That only counts if it is on no list there.
    Planned,
    Set(Set),
    /// It is on no list any more.
    Clear,
}

/// What of a mark is different.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Set {
    pub score: Option<u8>,
    pub status: Option<Status>,
    pub seen: Option<u32>,
    pub again: Option<u32>,
    pub started: Option<NaiveDate>,
    pub finished: Option<NaiveDate>,
    /// Nothing between the quotes takes them away.
    pub notes: Option<String>,
}

impl Set {
    pub fn between(before: &Mark, then: &Mark) -> Self {
        fn other<T: PartialEq + Copy>(before: T, then: T) -> Option<T> {
            (before != then).then_some(then)
        }
        Self {
            score: other(before.score, then.score),
            status: then.status.filter(|_| before.status != then.status),
            seen: other(before.seen, then.seen),
            again: other(before.again, then.again),
            started: then.started.filter(|_| before.started != then.started),
            finished: then.finished.filter(|_| before.finished != then.finished),
            notes: (before.notes != then.notes).then(|| then.notes.clone()),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn then(&self, later: &Self) -> Self {
        Self {
            score: later.score.or(self.score),
            status: later.status.or(self.status),
            seen: later.seen.or(self.seen),
            again: later.again.or(self.again),
            started: later.started.or(self.started),
            finished: later.finished.or(self.finished),
            notes: later.notes.as_ref().or(self.notes.as_ref()).cloned(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Marks {
    /// By what the titles are kept by.
    pub titles: BTreeMap<String, Marked>,
    pub waiting: Vec<Waiting>,
    /// The last change of each account that was taken over, in milliseconds since 1970.
    pub heard: BTreeMap<String, u64>,
    /// What was on the whole list of each account when it was read last, as [`crate::whole`] names it.
    pub there: BTreeMap<String, BTreeSet<String>>,
    /// When each account was asked last.
    pub synced: BTreeMap<String, u64>,
    /// What Trakt and Simkl have yet to hear.
    pub diary: Vec<Entry>,
    /// What each of them said when it was read last.
    pub last: BTreeMap<String, serde_json::Value>,
}

impl Marks {
    pub fn put(&mut self, id: &str, title: Marked, mark: Mark) {
        let is_empty_mark = mark
            == (Mark { anime: mark.anime, season: mark.season, total: mark.total, at: mark.at, ..Mark::default() });
        let Some(known) = self.titles.get_mut(id) else {
            if is_empty_mark {
                return;
            }
            let mut inserted = Marked { marks: Vec::new(), ..title };
            inserted.anime |= mark.anime.is_any();
            inserted.put(mark);
            self.titles.insert(id.to_owned(), inserted);
            return;
        };
        if !title.name.is_empty() {
            (known.name, known.kind, known.art) = (title.name, title.kind, title.art.or(known.art.take()));
        }
        known.anime |= title.anime || mark.anime.is_any();
        if is_empty_mark {
            known.marks.retain(|other| !other.anime.is_same(&mark.anime));
        } else {
            known.put(mark);
        }
        if known.marks.is_empty() {
            self.titles.remove(id);
        }
    }

    pub fn wait(&mut self, new: Waiting) {
        let last = self.waiting.iter_mut().rev().find(|known| known.service == new.service && known.anime == new.anime);
        match (last.map(|known| &mut known.change), &new.change) {
            (Some(Change::Watched(before)), Change::Watched(now)) if now >= before => *before = *now,
            (Some(Change::Set(before)), Change::Set(now)) => *before = before.then(now),
            _ => self.waiting.push(new),
        }
        let too_many = self.waiting.len().saturating_sub(MOST_WAITING);
        self.waiting.drain(..too_many);
    }

    pub fn note(&mut self, new: Entry) {
        // Of an opinion or a wish only the last one counts.
        self.diary.retain(|known| {
            let is_same = match (&known.news, &new.news) {
                (News::Score { season, anime, .. }, News::Score { season: other, anime: beside, .. }) => {
                    season == other && anime == beside
                }
                (News::Wanted(_), News::Wanted(_)) => true,
                _ => false,
            };
            !is_same || known.service != new.service || known.id != new.id
        });
        self.diary.push(new);
        let too_many = self.diary.len().saturating_sub(MOST_WAITING);
        self.diary.drain(..too_many);
    }

    pub fn is_waiting(&self, anime: &Anime) -> bool {
        self.waiting.iter().any(|waiting| anime.id_at(waiting.service) == Some(waiting.anime))
    }
}

/// Guard around `Marks` that bumps the dirty generation only on mutable access.
pub(crate) struct PageGuard<'a> {
    guard: MutexGuard<'a, Marks>,
    generation: &'a AtomicU64,
    mutated: bool,
}

impl Deref for PageGuard<'_> {
    type Target = Marks;

    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

impl DerefMut for PageGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.mutated = true;
        &mut self.guard
    }
}

impl Drop for PageGuard<'_> {
    fn drop(&mut self) {
        if self.mutated {
            self.generation.fetch_add(1, Ordering::Release);
        }
    }
}

/// The marks on the disk. Everybody who watches has a file of their own.
pub(crate) struct Book {
    folder: PathBuf,
    /// Whose marks these are.
    space: Mutex<String>,
    marks: Mutex<Marks>,
    writing: Mutex<()>,
    generation: AtomicU64,
    written: AtomicU64,
}

fn read(file: &Path) -> Marks {
    match std::fs::read(file).map(|bytes| serde_json::from_slice(&bytes)) {
        Ok(Ok(marks)) => marks,
        Ok(Err(error)) => {
            // Nobody can fetch these again, so whatever is in there stays.
            tracing::error!("the marks can't be read: {error}");
            std::fs::rename(file, file.with_extension("broken.json")).ok();
            Marks::default()
        }
        Err(_) => Marks::default(),
    }
}

impl Book {
    pub fn open(folder: &Path, space: &str) -> Self {
        let marks = read(&file(folder, space));
        Self {
            folder: folder.to_owned(),
            space: Mutex::new(space.to_owned()),
            marks: Mutex::new(marks),
            writing: Mutex::default(),
            generation: AtomicU64::new(0),
            written: AtomicU64::new(0),
        }
    }

    pub fn space(&self) -> String {
        self.space.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Puts the marks of whoever watched away, and takes out those of another one.
    pub fn turn_to(&self, space: &str) {
        if self.space() == space {
            return;
        }
        let one = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        self.write_locked(&one);
        let marks = read(&file(&self.folder, space));
        {
            let mut guard = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
            *guard = marks;
            self.written.store(self.generation.load(Ordering::Acquire), Ordering::Release);
        }
        *self.space.lock().unwrap_or_else(PoisonError::into_inner) = space.to_owned();
    }

    /// Adds the marks somebody made here before they had an account.
    pub fn take_along(&self) {
        let before = read(&file(&self.folder, LOCAL));
        if before.titles.is_empty() {
            return;
        }
        let mut changed = false;
        {
            let mut page = self.open_page();
            for (id, title) in before.titles {
                if let std::collections::btree_map::Entry::Vacant(e) = page.titles.entry(id) {
                    e.insert(title);
                    changed = true;
                }
            }
        }
        if changed {
            self.write();
        }
    }

    pub fn forget(&self, space: &str) {
        if space != LOCAL && self.space() != space {
            std::fs::remove_file(file(&self.folder, space)).ok();
        }
    }

    pub fn open_page(&self) -> PageGuard<'_> {
        PageGuard {
            guard: self.marks.lock().unwrap_or_else(PoisonError::into_inner),
            generation: &self.generation,
            mutated: false,
        }
    }

    pub fn write(&self) {
        let one = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        self.write_locked(&one);
    }

    fn write_locked(&self, _one: &MutexGuard<'_, ()>) {
        if self.generation.load(Ordering::Acquire) == self.written.load(Ordering::Acquire) {
            return;
        }
        let file = file(&self.folder, &self.space());
        let (bytes, snapshot_gen) = {
            let guard = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
            let snapshot_gen = self.generation.load(Ordering::Acquire);
            (serde_json::to_vec(&*guard).map_err(std::io::Error::other), snapshot_gen)
        };
        match bytes.and_then(|bytes| keep::write(&file, &bytes)) {
            Ok(()) => self.written.store(snapshot_gen, Ordering::Release),
            Err(error) => tracing::error!("the marks were not saved: {error}"),
        }
    }
}

fn file(folder: &Path, space: &str) -> PathBuf {
    if space == LOCAL {
        folder.join("marks.json")
    } else {
        folder.join(format!("marks-{}.json", keep::file_name(space)))
    }
}

/// An episode with its number in its part, and in all of the show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numbered {
    pub video: String,
    pub season: u32,
    pub episode: u32,
    pub own: u32,
    pub whole: u32,
}

/// What has a mark of its own: all of a title, or as much of it as is one anime elsewhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub anime: Anime,
    /// The season it begins in, if there are others beside it.
    pub season: Option<u32>,
    pub episodes: Vec<Numbered>,
    /// No more of it comes.
    pub is_over: bool,
}

impl Part {
    /// How many episodes it has, once that is settled.
    pub fn total(&self) -> Option<u32> {
        self.is_over.then_some(self.episodes.len() as u32).filter(|total| *total > 0)
    }

    /// Such as `Season 2`, or `Season 2, episodes 13–24` if there is more of that season.
    pub fn name(&self, all: &[Self]) -> Option<String> {
        let season = self.season?;
        let name = if season == 0 { t("Specials").to_owned() } else { say!("Season {season}"; season = season) };
        let is_split = all.iter().filter(|part| part.season == Some(season)).count() > 1;
        let (first, last) = (self.episodes.first()?.episode, self.episodes.last()?.episode);
        Some(if is_split {
            say!("{name}, episodes {first}–{last}"; name = name, first = first, last = last)
        } else {
            name
        })
    }
}

/// The parts of a show. `known` is what the services call it, and nothing for whatever is no anime.
pub fn parts(meta: &Meta, known: &[AnimeMapping], today: NaiveDate) -> Vec<Part> {
    let mut videos: Vec<_> = meta.videos.iter().filter(|video| video.season > 0 && video.episode > 0).collect();
    videos.sort_by_key(|video| (video.season, video.episode));
    videos.dedup_by_key(|video| (video.season, video.episode));
    let of = |types: &[&str]| {
        known.iter().filter(|anime| anime.ty.as_deref().is_none_or(|ty| types.contains(&ty))).collect::<Vec<_>>()
    };
    let shows = Some(of(&["TV", "ONA"])).filter(|shows| !shows.is_empty()).unwrap_or_else(|| of(&["OVA"]));
    let mut parts: Vec<Part> = Vec::new();
    let mut last: Vec<&Video> = Vec::new();
    for (index, video) in videos.iter().enumerate() {
        let whole = index as u32 + 1;
        let found = match shows[..] {
            [] => Some((Anime::default(), whole)),
            // Shows that go on and on are one there, however many seasons they have elsewhere.
            [only] => Some((Anime { anilist: only.anilist_id, mal: only.mal_id }, whole)),
            _ => part_of(video, &shows),
        };
        let Some((anime, own)) = found else { continue };
        let episode = Numbered { video: video.id.clone(), season: video.season, episode: video.episode, own, whole };
        match parts.iter().position(|part| part.anime.is_same(&anime)) {
            Some(at) => {
                parts[at].episodes.push(episode);
                last[at] = video;
            }
            None => {
                parts.push(Part {
                    anime,
                    season: (shows.len() > 1).then_some(video.season),
                    episodes: vec![episode],
                    is_over: false,
                });
                last.push(video);
            }
        }
    }
    let count = parts.len();
    for (at, part) in parts.iter_mut().enumerate() {
        let day = last[at].released.as_deref().and_then(|day| day.get(..10)?.parse::<NaiveDate>().ok());
        let is_quiet = day.is_some_and(|day| day + Days::new(QUIET) < today);
        part.is_over = at + 1 < count || ended(meta) || !shows.is_empty() && is_quiet;
    }
    parts
}

fn part_of(video: &Video, shows: &[&AnimeMapping]) -> Option<(Anime, u32)> {
    let sides: [fn(SeasonNumbers) -> Option<u32>; 2] = [|numbers| numbers.tvdb, |numbers| numbers.tmdb];
    let (offset, anime) = sides.into_iter().find_map(|side| {
        let of_season = shows.iter().filter(|anime| anime.season.and_then(side) == Some(video.season));
        let with_offset = of_season.map(|anime| (anime.episode_offset.and_then(side).unwrap_or(0), *anime));
        with_offset.filter(|(offset, _)| *offset < video.episode).max_by_key(|(offset, _)| *offset)
    })?;
    Some((Anime { anilist: anime.anilist_id, mal: anime.mal_id }, video.episode - offset))
}

/// Whether a show has come to its end, as far as anybody says.
fn ended(meta: &Meta) -> bool {
    if let Some(status) = &meta.details.status {
        let status = status.to_lowercase();
        return status.contains("ended") || status.contains("cancel");
    }
    // Such as `2008–2013`. One that goes on has nothing after the line.
    let years = meta.preview.release_info.as_deref().unwrap_or_default();
    years.split_once(['-', '–']).is_some_and(|(_, last)| !last.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn mark(status: Status, seen: u32, total: u32) -> Mark {
        Mark { status: Some(status), seen, total: Some(total).filter(|total| *total > 0), ..Mark::default() }
    }

    #[test]
    fn episodes_that_were_seen_lead_to_the_end() {
        let today = on("2026-12-23");
        let first = Mark { total: Some(3), ..Mark::default() }.watched(1, today).unwrap();
        assert_eq!(
            (first.status, first.seen, first.started, first.finished),
            (Some(Status::Watching), 1, Some(today), None)
        );
        assert_eq!(first.watched(1, today), None, "nothing new");
        let end = first.watched(3, on("2026-12-24")).unwrap();
        assert_eq!(
            (end.status, end.seen, end.started, end.finished),
            (Some(Status::Completed), 3, Some(today), Some(on("2026-12-24")))
        );
        assert_eq!(end.watched(3, today), None);
        assert_eq!(end.watched(2, today), None, "one that somebody liked");
        let again = end.watched(1, today).unwrap();
        assert_eq!((again.status, again.seen, again.finished), (Some(Status::Again), 1, end.finished));
        let twice = again.watched(3, on("2027-01-01")).unwrap();
        assert_eq!((twice.status, twice.again, twice.finished), (Some(Status::Completed), 1, end.finished));
        // An earlier one takes nothing back, and whoever dropped it watches it now.
        assert_eq!(
            mark(Status::Dropped, 5, 12).watched(2, today).map(|mark| (mark.status, mark.seen)),
            Some((Some(Status::Watching), 5))
        );
        assert_eq!(
            mark(Status::Watching, 5, 0).watched(900, today).map(|mark| (mark.status, mark.seen)),
            Some((Some(Status::Watching), 900))
        );
    }

    #[test]
    fn what_somebody_says_is_so() {
        let today = on("2026-12-23");
        let then = mark(Status::Watching, 4, 12).with(&Wish::Status(Some(Status::Completed)), today);
        assert_eq!((then.seen, then.finished), (12, Some(today)));
        assert_eq!(then.with(&Wish::Status(Some(Status::Again)), today).seen, 0);
        let less = then.with(&Wish::Seen(3), today);
        assert_eq!((less.seen, less.status), (3, Some(Status::Watching)));
        assert_eq!(less.with(&Wish::Seen(99), today).status, Some(Status::Completed));
        assert_eq!(mark(Status::Dropped, 4, 12).with(&Wish::Seen(5), today).status, Some(Status::Dropped));
        assert_eq!([0, 4, 5, 15, 87, 100].map(halves), [None, Some(1), Some(1), Some(2), Some(9), Some(10)]);
        let all = |in_numbers| [0, 4, 87, 90, 100].map(|score| told(score, in_numbers).unwrap_or_default());
        assert_eq!(all(false), ["", "0.5", "4.5", "4.5", "5"]);
        assert_eq!(all(true), ["", "0.4", "8.7", "9.0", "10"]);
        // An account that only keeps whole points does not round what is known here.
        let (own, theirs) = (Mark { score: 87, at: 1, ..Mark::default() }, Mark { at: 2, ..Mark::default() });
        let after = |score| own.joined(&Mark { score, ..theirs.clone() }).score;
        assert_eq!((after(90), after(80), after(86), after(0)), (87, 80, 86, 87));
    }

    #[test]
    fn the_newer_one_counts_and_nothing_is_lost() {
        let here = Mark { score: 90, at: 5, ..mark(Status::Watching, 8, 0) };
        let there = Mark { at: 9, anime: Anime { anilist: Some(1), mal: None }, ..mark(Status::Paused, 6, 12) };
        let both = here.joined(&there);
        assert_eq!(
            (both.score, both.status, both.seen, both.total, both.at),
            (90, Some(Status::Paused), 8, Some(12), 9)
        );
        assert_eq!(both.anime.anilist, Some(1));
        let older = Mark { at: 2, score: 40, ..there };
        assert_eq!(here.joined(&older), Mark { total: Some(12), anime: older.anime, ..here });
    }

    #[test]
    fn changes_wait_as_one() {
        let mut marks = Marks::default();
        let wait = |marks: &mut Marks, anime, change| {
            marks.wait(Waiting { service: Service::Mal, anime, title: "tt1".into(), change })
        };
        wait(&mut marks, 1, Change::Watched(3));
        wait(&mut marks, 1, Change::Watched(4));
        wait(&mut marks, 2, Change::Watched(1));
        wait(&mut marks, 1, Change::Set(Set { score: Some(50), ..Set::default() }));
        wait(&mut marks, 1, Change::Set(Set { score: Some(70), status: Some(Status::Dropped), ..Set::default() }));
        let changes: Vec<_> = marks.waiting.iter().map(|waiting| (waiting.anime, waiting.change.clone())).collect();
        let set = Set { score: Some(70), status: Some(Status::Dropped), ..Set::default() };
        assert_eq!(changes, [(1, Change::Watched(4)), (2, Change::Watched(1)), (1, Change::Set(set))]);
        assert!(marks.is_waiting(&Anime { anilist: None, mal: Some(2) }));
        assert!(!marks.is_waiting(&Anime { anilist: Some(2), mal: None }));
    }

    #[test]
    fn a_title_without_marks_is_forgotten() {
        let mut marks = Marks::default();
        let title = Marked::of(&Title { name: "One".into(), ..Title::of_file("a.mkv".as_ref()) });
        let anime = |id| Anime { anilist: Some(id), mal: None };
        marks.put("tt1", title.clone(), Mark { anime: anime(2), season: Some(2), score: 80, ..Mark::default() });
        marks.put("tt1", title.clone(), Mark { anime: anime(1), season: Some(1), score: 60, ..Mark::default() });
        assert_eq!(marks.titles["tt1"].marks.iter().map(|mark| mark.season).collect::<Vec<_>>(), [Some(1), Some(2)]);
        let part = |season, status| Mark { season: Some(season), status: Some(status), ..Mark::default() };
        let stands = |marks: &[Mark]| Marked { marks: marks.to_vec(), ..title.clone() }.status();
        assert_eq!(
            stands(&[part(1, Status::Completed), part(2, Status::Planned), part(0, Status::Watching)]),
            Some(Status::Planned)
        );
        assert_eq!((stands(&[part(0, Status::Dropped)]), stands(&[])), (Some(Status::Dropped), None));
        assert_eq!((marks.titles["tt1"].halves(), marks.titles["tt1"].anime), (Some(7), true));
        marks.put("tt1", title.clone(), Mark { anime: anime(2), season: Some(2), ..Mark::default() });
        marks.put("tt1", title, Mark { anime: anime(1), at: 4, ..Mark::default() });
        assert!(marks.titles.is_empty());
    }

    #[test]
    fn broken_marks_are_put_aside() {
        let root = std::env::temp_dir().join(format!("polarity-marks-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("marks.json"), "{ half of a").unwrap();
        let book = Book::open(&root, LOCAL);
        let title = Marked::of(&Title { name: "One".into(), ..Title::of_file("a.mkv".as_ref()) });
        book.open_page().put("tt1", title, Mark { score: 80, ..Mark::default() });
        book.write();
        assert_eq!(std::fs::read_to_string(root.join("marks.broken.json")).unwrap(), "{ half of a");
        assert_eq!(*Book::open(&root, LOCAL).open_page(), *book.open_page());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_show_is_over_when_nothing_comes() {
        let show = |years: &str, last: &str| -> Meta {
            let video = |episode: u32, day: &str| serde_json::json!({ "id": format!("tt1:1:{episode}"), "title": "", "season": 1, "episode": episode, "released": day });
            serde_json::from_value(serde_json::json!({ "id": "tt1", "type": "series", "name": "A", "releaseInfo": years, "videos": [video(1, "2020-01-01"), video(2, last)] })).unwrap()
        };
        let anime = [AnimeMapping { ty: Some("TV".into()), mal_id: Some(5), ..Default::default() }];
        let total = |years, last, known: &[AnimeMapping]| parts(&show(years, last), known, on("2026-12-23"))[0].total();
        assert_eq!(total("2020-2021", "2021-01-01", &[]), Some(2));
        assert_eq!(total("2020-", "2021-01-01", &[]), None, "another season may come");
        assert_eq!(total("2020-", "2021-01-01", &anime), Some(2), "that would be another anime");
        assert_eq!(total("2020-", "2026-12-20", &anime), None);
    }
}
