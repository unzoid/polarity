//! Marks go to the accounts of the user, and theirs come here.
//!
//! What the user does is told to every account that is signed in. What an account says is only taken over here,
//! and never told to the other one.

use crate::accounts::Service;
use crate::backend::Backend;
use crate::calendar::today;
use crate::diary::News;
use crate::library::LibraryItem;
use crate::lists::{Listed, Lists, NEWEST, Problem};
use crate::marks::{Anime, Change, Mark, Marked, Numbered, Part, Set, Status, Waiting, Wish, parts};
use crate::say;
use crate::seen::{is_diary, place_of};
use crate::title::{Kind, Meta, Title};
use crate::whole::{Gone, there_name};
use chrono::{Local, NaiveDate, NaiveTime};
use futures::StreamExt as _;
use polar_anime::AnimeKey;
use polar_anime::anime_lists::AnimeMapping;
use polar_app::playlists::PlaylistItem;
use polar_library::Progress;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long a change waits for the next one, so that three clicks are one message.
const GATHERING: Duration = Duration::from_millis(1500);
pub(crate) const AT_ONCE: usize = 4;

/// What came from an account.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brought {
    /// Titles that had no mark before.
    pub titles: usize,
    pub ratings: usize,
    pub playlists: usize,
    /// What is still here, but not at the account any more.
    pub gone: Vec<Gone>,
}

/// Several entries of a list that are one title here.
struct Group {
    kind: Kind,
    name: String,
    art: Option<String>,
    season: Option<u32>,
    listed: Vec<Listed>,
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

fn is_show(anime: &AnimeMapping) -> bool {
    matches!(anime.ty.as_deref(), Some("TV" | "ONA"))
}

/// The moment something seen on `day` is written down with.
fn noon(day: NaiveDate) -> Option<u64> {
    let noon = day.and_time(NaiveTime::from_hms_opt(12, 0, 0)?).and_local_timezone(Local).earliest()?;
    noon.timestamp_millis().try_into().ok()
}

impl Backend {
    /// Waits until a mark is different.
    pub async fn marks_changed(&self) {
        self.marked.notified().await;
    }

    /// All titles with marks, by what they are kept by.
    pub fn marked(&self) -> BTreeMap<String, Marked> {
        self.book.open_page().titles.clone()
    }

    pub(crate) fn write_marks(&self) {
        self.save_marks(true);
    }

    /// Writes marks to disk asynchronously, notifying UI observers only when visible titles changed.
    pub(crate) fn save_marks(&self, notify: bool) {
        if notify {
            self.marked.notify_one();
        }
        let book = self.book.clone();
        self.runtime.spawn_blocking(move || book.write());
    }

    pub(crate) fn hearing(&self) -> Vec<Service> {
        self.accounts()
            .into_iter()
            .filter(|account| account.user.is_some() && !account.is_over)
            .map(|account| account.service)
            .collect()
    }

    /// What of a title has a mark of its own. Nothing if nobody knows its episodes.
    pub async fn parts(self: Arc<Self>, kind: Kind, id: String) -> Vec<Part> {
        let meta = match kind {
            Kind::Movie => None,
            Kind::Series => match self.catalog.kept_title(kind, &id) {
                Some((meta, _)) => Some(meta),
                None => self.catalog.title(kind, &id).await.ok(),
            },
        };
        self.parts_of(kind, &id, meta.as_ref()).await
    }

    pub(crate) async fn parts_of(&self, kind: Kind, id: &str, meta: Option<&Meta>) -> Vec<Part> {
        let show = self.core.anime_show_info(id).await;
        let own = Anime { anilist: show.anilist_id, mal: show.mal_id };
        if kind == Kind::Movie {
            let film = show.seasons.iter().find(|anime| anime.ty.as_deref() == Some("MOVIE"));
            let anime = film.map_or(own, |film| Anime { anilist: film.anilist_id, mal: film.mal_id });
            let whole = Numbered { video: id.to_owned(), season: 0, episode: 1, own: 1, whole: 1 };
            return vec![Part { anime, season: None, episodes: vec![whole], is_over: true }];
        }
        let Some(meta) = meta else { return Vec::new() };
        let alone = [AnimeMapping { anilist_id: own.anilist, mal_id: own.mal, ..Default::default() }];
        let known = if show.seasons.is_empty() && own.is_any() { &alone[..] } else { &show.seasons };
        let found = parts(meta, known, today());
        if found.is_empty() { vec![Part { anime: own, ..Part::default() }] } else { found }
    }

    /// The mark of a part, or what was watched says about it if there is none.
    pub fn mark_of(&self, id: &str, part: &Part) -> Mark {
        self.mark_before(id, part, &[])
    }

    /// The same as it was before `videos` were seen.
    fn mark_before(&self, id: &str, part: &Part, videos: &[String]) -> Mark {
        let mut done_cache = None;
        self.mark_before_with_done(id, part, videos, &mut done_cache)
    }

    fn mark_before_with_done(
        &self,
        id: &str,
        part: &Part,
        videos: &[String],
        done_cache: &mut Option<HashSet<String>>,
    ) -> Mark {
        let kept = self.book.open_page().titles.get(id).and_then(|title| title.mark(&part.anime)).cloned();
        if let Some(mark) = kept {
            return Mark { season: part.season.or(mark.season), total: mark.total.or(part.total()), ..mark };
        }
        let done = done_cache.get_or_insert_with(|| self.done(id));
        let seen =
            part.episodes.iter().filter(|episode| done.contains(&episode.video) && !videos.contains(&episode.video));
        let seen = seen.map(|episode| episode.own).max().unwrap_or(0);
        let status = match part.total() {
            _ if seen == 0 => None,
            Some(total) if total == seen => Some(Status::Completed),
            _ => Some(Status::Watching),
        };
        Mark { anime: part.anime, season: part.season, total: part.total(), seen, status, ..Mark::default() }
    }

    /// The films and episodes of a title that were seen to their end.
    pub fn done(&self, id: &str) -> HashSet<String> {
        let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
        let watched = store.data.settings.watched_fraction();
        let Some(space) = store.data.space() else { return HashSet::new() };
        if space.links.is_empty() {
            space
                .progress
                .values()
                .filter(|progress| progress.meta_id == id && progress.finished(watched))
                .map(|progress| progress.video_id.clone())
                .collect()
        } else {
            space
                .progress_for(id)
                .into_iter()
                .filter(|progress| progress.finished(watched))
                .map(|progress| progress.video_id)
                .collect()
        }
    }

    /// Writes episodes down as seen from `at` on, unless they are already. With `is_told`, by an account that
    /// may know less than this app: what was begun here later stays as it is.
    fn tick(&self, title: &Marked, id: &str, episodes: &[&Numbered], at: u64, is_told: bool) {
        if episodes.is_empty() {
            return;
        }
        let new: Vec<_> = {
            let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
            let watched = store.data.settings.watched_fraction();
            let space = store.data.space();
            let is_film = title.kind == Kind::Movie;
            episodes
                .iter()
                .filter_map(|episode| {
                    let known = space.and_then(|space| space.progress.get(&episode.video));
                    if known.is_some_and(|known| known.finished(watched) || is_told && known.updated_at > at) {
                        return None;
                    }
                    let duration =
                        known.map(|known| known.duration).filter(|duration| *duration > 60.0).unwrap_or(3600.0);
                    Some(Progress {
                        meta_id: id.to_owned(),
                        video_id: episode.video.clone(),
                        ty: title.kind.name().to_owned(),
                        name: title.name.clone(),
                        background: title.art.clone(),
                        poster: None,
                        season: (!is_film).then_some(episode.season),
                        episode: (!is_film).then_some(episode.episode),
                        episode_title: known.and_then(|known| known.episode_title.clone()),
                        stream: None,
                        position: duration,
                        duration,
                        updated_at: 0,
                    })
                })
                .collect()
        };
        if new.is_empty() {
            return;
        }
        if let Err(error) = self.core.persist_now(|data| data.space_mut().progress_save(new, at)) {
            tracing::error!("what was seen was not saved: {error}");
        }
        self.is_behind.store(true, Ordering::Release);
        self.own.notify_one();
    }

    /// The user says what they think of a part, or how it stands with it. `id` is the one its title is kept by.
    pub fn rate(self: &Arc<Self>, title: &Title, id: &str, part: &Part, wish: Wish) {
        let mut done_cache = None;
        let before = self.mark_before_with_done(id, part, &[], &mut done_cache);
        let mut then = before.with(&wish, today());
        if matches!(wish, Wish::Score(1..)) && then.status.is_none() {
            // Nobody thinks something of what they never saw.
            let film = Wish::Status(Some(if title.kind == Kind::Movie { Status::Completed } else { Status::Watching }));
            then = then.with(&film, today());
        }
        then.at = now();
        let known = Marked::of(title);
        // More episodes than there are here can be out, and fewer.
        if then.seen != before.seen || then.status != before.status {
            let done = done_cache.get_or_insert_with(|| self.done(id));
            let (seen, unseen): (Vec<_>, Vec<_>) = part.episodes.iter().partition(|episode| episode.own <= then.seen);
            if then.status != Some(Status::Again) {
                self.tick(&known, id, &seen, now(), false);
                let new: Vec<_> = seen
                    .iter()
                    .filter(|episode| !done.contains(&episode.video))
                    .map(|episode| [episode.season, episode.episode])
                    .collect();
                if !new.is_empty() {
                    let episodes = if title.kind == Kind::Movie { Vec::new() } else { new };
                    self.note(title.kind, id, News::Seen { episodes, at: now() });
                }
            }
            if matches!(wish, Wish::Seen(_)) {
                let gone: Vec<_> = unseen.into_iter().filter(|episode| done.contains(&episode.video)).collect();
                if !gone.is_empty() {
                    let gone_videos: Vec<_> = gone.iter().map(|episode| episode.video.clone()).collect();
                    self.tell_unseen(title.kind, id, &gone_videos);
                    // Batch all episode resets into a single synchronous store write.
                    let resets: Vec<Progress> = {
                        let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
                        store
                            .data
                            .space()
                            .into_iter()
                            .flat_map(|space| {
                                gone_videos.iter().filter_map(|video| {
                                    let mut reset = space.progress.get(video)?.clone();
                                    reset.position = 0.0;
                                    Some(reset)
                                })
                            })
                            .collect()
                    };
                    if !resets.is_empty()
                        && let Err(error) = self.core.persist_now(|data| data.space_mut().progress_save(resets, now()))
                    {
                        tracing::error!("what was seen was not saved: {error}");
                    }
                }
            }
        }
        if matches!(wish, Wish::Status(Some(status)) if status.is_wanted()) && !self.is_kept(id) {
            self.toggle_kept(title, id);
        }
        if wish == Wish::Status(Some(Status::Planned)) {
            self.note(title.kind, id, News::Wanted(true));
        }
        if then.halves() != before.halves() {
            self.note(
                title.kind,
                id,
                News::Score { score: then.halves().unwrap_or(0), season: part.season, anime: part.anime },
            );
        }
        let mut set = Set::between(&before, &then);
        if set.status == Some(Status::Completed) {
            // Whoever completed it has seen all of it, whatever they heard before.
            set.seen = Some(then.seen);
        }
        if before.status.is_none() && !then.notes.is_empty() {
            // Notes about what is on no list wait here until it is on one.
            set.notes = then.status.map(|_| then.notes.clone());
        }
        let is_nothing = then.status.is_none() && then.score == 0 && then.seen == 0 && then.notes.is_empty();
        self.book.open_page().put(id, known, then);
        if is_nothing {
            self.tell(id, &part.anime, Change::Clear);
        } else if !set.is_empty() {
            self.tell(id, &part.anime, Change::Set(set));
        }
        self.write_marks();
    }

    /// Writes down that a film or some episodes were seen to their end just now, here and at the accounts.
    pub fn tell_seen(self: &Arc<Self>, title: &Title, id: &str, videos: Vec<String>) {
        if crate::files::path_of(id).is_some() {
            return;
        }
        let (backend, title, id) = (self.clone(), title.clone(), id.to_owned());
        self.spawn(async move {
            let parts = backend.clone().parts(title.kind, id.clone()).await;
            let of_part = |video: &String| {
                let episode = parts.iter().flat_map(|part| &part.episodes).find(|episode| episode.video == *video)?;
                Some([episode.season, episode.episode])
            };
            let episodes = if title.kind == Kind::Movie {
                Vec::new()
            } else {
                videos.iter().filter_map(|video| place_of(&id, video).or_else(|| of_part(video))).collect()
            };
            backend.note(title.kind, &id, News::Seen { episodes, at: now() });
            let video_set: Option<HashSet<&str>> =
                (videos.len() > 4).then(|| videos.iter().map(String::as_str).collect());
            let has_video = |video: &str| match &video_set {
                Some(set) => set.contains(video),
                None => videos.iter().any(|known| known == video),
            };
            let mut changed = false;
            let mut done_cache = None;
            for part in parts {
                let last = part.episodes.iter().rev().find(|episode| has_video(&episode.video));
                let Some(episode) = last else { continue };
                if let Some(then) =
                    backend.mark_before_with_done(&id, &part, &videos, &mut done_cache).watched(episode.own, today())
                {
                    backend.book.open_page().put(&id, Marked::of(&title), Mark { at: now(), ..then });
                    changed = true;
                }
                backend.tell(&id, &part.anime, Change::Watched(episode.own));
            }
            if changed {
                backend.write_marks();
            }
        });
    }

    /// Puts a title on the list, or takes it off. An anime nobody has begun is planned at the accounts then.
    pub fn toggle_planned(self: &Arc<Self>, title: &Title, id: &str) {
        self.toggle_kept(title, id);
        let is_kept = self.is_kept(id);
        self.note(title.kind, id, News::Wanted(is_kept));
        if !is_kept {
            let mut book = self.book.open_page();
            let Some(known) = book.titles.get(id).cloned() else { return };
            let is_plan = |mark: &&Mark| mark.status == Some(Status::Planned) && mark.score == 0 && mark.seen == 0;
            for mark in known.marks.iter().filter(is_plan) {
                book.waiting.retain(|waiting| {
                    waiting.change != Change::Planned || mark.anime.id_at(waiting.service) != Some(waiting.anime)
                });
                book.put(
                    id,
                    known.clone(),
                    Mark { anime: mark.anime, season: mark.season, total: mark.total, ..Mark::default() },
                );
            }
            drop(book);
            self.write_marks();
            return;
        }
        let (backend, title, id) = (self.clone(), title.clone(), id.to_owned());
        self.spawn(async move {
            let parts = backend.clone().parts(title.kind, id.clone()).await;
            let Some(first) = parts.first().filter(|part| part.anime.is_any()) else { return };
            let is_new = parts.iter().all(|part| backend.mark_of(&id, part).status.is_none());
            if !is_new || !backend.is_kept(&id) {
                return;
            }
            let mark = Mark { status: Some(Status::Planned), at: now(), ..backend.mark_of(&id, first) };
            backend.book.open_page().put(&id, Marked::of(&title), mark);
            backend.tell(&id, &first.anime, Change::Planned);
            backend.write_marks();
        });
    }

    /// The part somebody has just come to the end of and has not rated.
    pub async fn unrated(self: Arc<Self>, kind: Kind, id: String, video: String) -> Option<(Part, Vec<Part>)> {
        if crate::files::path_of(&id).is_some() || !self.done(&id).contains(&video) {
            return None;
        }
        let parts = self.clone().parts(kind, id.clone()).await;
        let is_last =
            |part: &&Part| part.total().is_some() && part.episodes.last().is_some_and(|last| last.video == video);
        let part = parts.iter().find(is_last)?.clone();
        (self.mark_of(&id, &part).score == 0).then_some((part, parts))
    }

    /// Has the accounts hear of a change in a moment.
    fn tell(self: &Arc<Self>, id: &str, anime: &Anime, change: Change) {
        let mut is_any = false;
        for service in self.hearing() {
            let Some(anime) = anime.id_at(service) else { continue };
            self.book.open_page().wait(Waiting { service, anime, title: id.to_owned(), change: change.clone() });
            is_any = true;
        }
        if is_any {
            self.speak_soon();
        }
    }

    /// Says what waits, once the user had time to change it again.
    pub(crate) fn speak_soon(self: &Arc<Self>) {
        if !self.is_telling.swap(true, Ordering::AcqRel) {
            let backend = self.clone();
            self.spawn(async move {
                tokio::time::sleep(backend.services.pace.min(GATHERING)).await;
                // What comes from now on waits for the next time.
                backend.is_telling.store(false, Ordering::Release);
                let _one = backend.syncing.lock().await;
                backend.send().await;
            });
        }
    }

    /// Says everything that waits. What can't be said now waits for the next time.
    /// Returns any renewed list clients so `sync()` can reuse them without re-running token refresh.
    async fn send(self: &Arc<Self>) -> Vec<Lists> {
        self.write_diaries().await;
        if self.book.open_page().waiting.is_empty() {
            return Vec::new();
        }
        let all = self.sign_ins().await;
        for lists in &all {
            let mut dirty_queue = false;
            let mut dirty_titles = false;
            loop {
                let next =
                    self.book.open_page().waiting.iter().find(|waiting| waiting.service == lists.service).cloned();
                let Some(next) = next else { break };
                match self.say_to(lists, &next).await {
                    Ok(changed_titles) => dirty_titles |= changed_titles,
                    Err(Problem::Unknown) => tracing::warn!("{} does not take a change", lists.service.display_name()),
                    Err(problem) => {
                        self.stumble(lists.service, problem);
                        break;
                    }
                }
                // It is another one if the user changed something meanwhile.
                self.book.open_page().waiting.retain(|waiting| *waiting != next);
                dirty_queue = true;
                tokio::time::sleep(self.services.pace).await;
            }
            if dirty_queue || dirty_titles {
                self.save_marks(dirty_titles);
            }
        }
        all
    }

    async fn say_to(&self, lists: &Lists, waiting: &Waiting) -> Result<bool, Problem> {
        let there = match &waiting.change {
            Change::Set(set) if set.status.is_some() => None,
            _ => Some(lists.entry(waiting.anime).await?),
        };
        let set = match (&waiting.change, &there) {
            (Change::Set(set), Some(there)) if there.mark.status.is_none() => {
                // What is on no list there comes with all that is known of it.
                let page = self.book.open_page();
                let here = page
                    .titles
                    .get(&waiting.title)
                    .and_then(|title| title.mark(&there.mark.anime))
                    .cloned()
                    .unwrap_or_default();
                Set {
                    status: here.status.or(Some(Status::Watching)),
                    ..Set::between(&Mark::default(), &here).then(set)
                }
            }
            (Change::Set(set), _) => set.clone(),
            (Change::Watched(episode), Some(there)) => {
                let then = there.mark.watched(*episode, today());
                then.map_or_else(Set::default, |then| Set::between(&there.mark, &then))
            }
            (Change::Planned, Some(there)) if there.mark.status.is_none() => {
                Set { status: Some(Status::Planned), ..Set::default() }
            }
            (Change::Clear, Some(there)) if there.mark.status.is_some() => {
                // Nothing goes away there that somebody wrote or that this app does not know.
                if there.mark.score == 0 && there.mark.seen == 0 && there.mark.notes.is_empty() {
                    lists.remove(waiting.anime, there).await?;
                    self.is_there_now(lists.service, &there_name(waiting.anime), false);
                }
                return Ok(false);
            }
            _ => Set::default(),
        };
        if !set.is_empty() {
            lists.save(waiting.anime, &set).await?;
            self.is_there_now(lists.service, &there_name(waiting.anime), true);
            tracing::info!("{} heard of a change", lists.service.display_name());
        }
        // An episode or a plan says less than what they know. What the user said is more than that.
        let mut changed_titles = false;
        if let Some(there) =
            there.filter(|there| there.mark.status.is_some() && !matches!(waiting.change, Change::Set(_)))
        {
            let mut page = self.book.open_page();
            let is_said = page
                .waiting
                .iter()
                .any(|other| other != waiting && there.mark.anime.id_at(other.service) == Some(other.anime));
            let here = page
                .titles
                .get(&waiting.title)
                .and_then(|title| Some((title.clone(), title.mark(&there.mark.anime)?.clone())));
            if let Some((title, mark)) = here.filter(|_| !is_said) {
                let then = match waiting.change {
                    Change::Watched(episode) => there.mark.watched(episode, today()).unwrap_or(there.mark),
                    _ => there.mark,
                };
                page.put(&waiting.title, title, mark.joined(&Mark { at: mark.at, ..then }));
                changed_titles = true;
            }
        }
        Ok(changed_titles)
    }

    pub(crate) fn stumble(&self, service: Service, problem: Problem) {
        tracing::warn!("{}: {problem:?}", service.display_name());
        if problem == Problem::Over {
            self.refused.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(service);
            self.marked.notify_one();
        }
    }

    /// Hears what changed at the accounts since the last time, and tells them what still waits.
    pub async fn sync(self: Arc<Self>) {
        let _one = self.syncing.lock().await;
        let sent_lists = self.send().await;
        self.read_diaries().await;
        let heard = {
            let page = self.book.open_page();
            if page.heard.is_empty() {
                return;
            }
            page.heard.clone()
        };
        let lists = if !sent_lists.is_empty() {
            let refused = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
            sent_lists.into_iter().filter(|lists| !refused.contains(&lists.service)).collect()
        } else {
            let hearing_any =
                self.hearing().into_iter().any(|service| !is_diary(service) && heard.contains_key(service.as_str()));
            if !hearing_any {
                return;
            }
            self.sign_ins().await
        };
        for lists in lists {
            // Nothing comes from a list before the user asks for it once.
            let Some(heard) = heard.get(lists.service.as_str()).copied() else { continue };
            let found = match lists.newest().await {
                Ok(newest) if newest.len() == NEWEST && newest.iter().all(|entry| entry.mark.at > heard) => {
                    lists.all().await
                }
                other => other,
            };
            match found {
                Ok(found) => {
                    let new = found.into_iter().filter(|entry| entry.mark.at > heard).collect();
                    self.take_over(lists.service, new, false).await;
                }
                Err(problem) => self.stumble(lists.service, problem),
            }
        }
    }

    /// Takes over everything an account knows. From then on its changes come by themselves.
    pub async fn bring_list(self: Arc<Self>, service: Service) -> Result<Brought, String> {
        let _one = self.syncing.lock().await;
        let name = service.display_name();
        let brought = if is_diary(service) {
            self.bring_diary(service).await
        } else {
            let lists = self.sign_ins().await.into_iter().find(|lists| lists.service == service);
            match lists.ok_or_else(|| say!("Sign in to {name} again."; name = name))?.all().await {
                Ok(all) => Ok(self.take_over(service, all, true).await),
                Err(problem) => Err(problem),
            }
        };
        match brought {
            Ok(brought) => Ok(brought),
            Err(problem) => Err(self.excuse(service, problem)),
        }
    }

    /// What to tell the user of a problem.
    pub(crate) fn excuse(&self, service: Service, problem: Problem) -> String {
        self.stumble(service, problem);
        let name = service.display_name();
        match problem {
            Problem::Over => say!("Sign in to {name} again."; name = name),
            Problem::Busy(_) => say!("{name} is busy. Try again in a few minutes."; name = name),
            Problem::Unknown | Problem::Silent => say!("{name} did not answer."; name = name),
        }
    }

    pub(crate) async fn take_over(self: &Arc<Self>, service: Service, listed: Vec<Listed>, is_all: bool) -> Brought {
        let newest = listed.iter().map(|entry| entry.mark.at).max().unwrap_or(0);
        let there: BTreeSet<_> =
            listed.iter().filter_map(|entry| crate::whole::name_of(service, &entry.mark.anime)).collect();
        let groups = self.group(listed).await;
        self.rename_kept(&groups);
        let mut brought = Brought::default();
        if is_all {
            brought.playlists = self.bring_playlists(&groups);
            if !is_diary(service) {
                brought.gone = self.is_there(service, there);
            }
        }
        let mut changed = Vec::new();
        let mut wanted = Vec::new();
        let mut titles_dirty = false;
        {
            let mut book = self.book.open_page();
            for (id, group) in groups {
                let has_known = book.titles.contains_key(&id);
                brought.titles += usize::from(!has_known);
                let mut marks = Vec::new();
                for entry in group.listed {
                    // What the user did here since then is on its way there.
                    if book.is_waiting(&entry.mark.anime) {
                        continue;
                    }
                    let (before, then, is_same, should_put) = {
                        let known = book.titles.get(&id);
                        let before = known.and_then(|title| title.mark(&entry.mark.anime));
                        let then = before.map_or_else(|| entry.mark.clone(), |before| before.joined(&entry.mark));
                        let is_same = before.is_some_and(|before| *before == Mark { at: before.at, ..then.clone() });
                        let at_grew = before.is_none_or(|before| then.at != before.at);
                        let needs_header = known.is_none_or(|title| title.name.is_empty() && !group.name.is_empty());
                        let should_put = !is_same || at_grew || needs_header;
                        let score_new = then.score > 0 && before.is_none_or(|before| before.score != then.score);
                        let wanted_new = then.status.is_some_and(Status::is_wanted)
                            && before.is_none_or(|before| before.status != then.status);
                        ((score_new, wanted_new), then, is_same, should_put)
                    };
                    brought.ratings += usize::from(before.0);
                    if before.1 {
                        wanted.push((id.clone(), then.at));
                    }
                    if should_put {
                        // Its own name is that of a season, and only good until a better one is known.
                        let name = if has_known { String::new() } else { group.name.clone() };
                        let art = group.art.clone();
                        book.put(
                            &id,
                            Marked { kind: group.kind, name, art, anime: true, marks: Vec::new() },
                            then.clone(),
                        );
                        titles_dirty = true;
                    }
                    if !is_same {
                        marks.push(then);
                    }
                }
                if !marks.is_empty() {
                    changed.push((id, group.kind, marks));
                }
            }
            let heard = book.heard.entry(service.as_str().to_owned()).or_default();
            *heard = newest.max(*heard);
            book.synced.insert(service.as_str().to_owned(), now());
        }
        let had_changes = !changed.is_empty();
        if !wanted.is_empty() {
            self.keep_wanted(&wanted);
        }
        self.save_marks(titles_dirty);
        if had_changes {
            // Names, pictures and episodes take a question each.
            let learning = changed.into_iter().map(|(id, kind, marks)| self.learn(kind, id, marks));
            futures::stream::iter(learning).buffer_unordered(AT_ONCE).collect::<Vec<()>>().await;
            if !wanted.is_empty() {
                self.keep_wanted(&wanted);
            }
            self.write_marks();
        }
        brought
    }

    /// Finds what the entries of a list are here.
    async fn group(&self, listed: Vec<Listed>) -> BTreeMap<String, Group> {
        let mut groups: BTreeMap<String, Group> = BTreeMap::new();
        let mut imdb_cache: HashMap<String, Vec<AnimeMapping>> = HashMap::new();
        for mut entry in listed {
            let Anime { anilist, mal } = entry.mark.anime;
            let mut known = None;
            if let Some(id) = anilist {
                known = self.core.anime_lists.find(&AnimeKey::Anilist(id)).await;
            }
            if known.is_none()
                && let Some(id) = mal
            {
                known = self.core.anime_lists.find(&AnimeKey::Mal(id)).await;
            }
            let known = known.unwrap_or_default();
            entry.mark.anime = Anime { anilist: anilist.or(known.anilist_id), mal: mal.or(known.mal_id) };
            let imdb = known.imdb_id.as_ref().filter(|id| id.starts_with("tt"));
            let beside = match imdb {
                Some(imdb) => {
                    if let Some(cached) = imdb_cache.get(imdb) {
                        cached.as_slice()
                    } else {
                        let found = self.core.anime_lists.find_all_for_imdb(imdb).await;
                        imdb_cache.entry(imdb.clone()).or_insert(found).as_slice()
                    }
                }
                None => &[],
            };
            let is_film = entry.is_film && !beside.iter().any(is_show);
            let season = known.season.and_then(|season| season.tvdb.or(season.tmdb));
            if beside.len() > 1 && !is_film {
                entry.mark.season = if is_show(&known) { season } else { Some(0) };
            }
            let Anime { anilist, mal } = entry.mark.anime;
            let own = [("kitsu", known.kitsu_id), ("mal", mal), ("anilist", anilist)];
            let own = || own.into_iter().find_map(|(name, id)| Some(format!("{name}:{}", id?)));
            let Some(id) = imdb.cloned().or_else(own) else { continue };
            let order = entry.mark.season.filter(|season| *season > 0);
            let group = groups.entry(id).or_insert_with(|| Group {
                kind: if is_film { Kind::Movie } else { Kind::Series },
                name: entry.name.clone(),
                art: entry.art.clone(),
                season: order,
                listed: Vec::new(),
            });
            // The first season has the name of the show.
            if order.is_some_and(|season| group.season.is_none_or(|first| season < first)) {
                (group.name, group.art, group.season) = (entry.name.clone(), entry.art.clone(), order);
            }
            group.listed.push(entry);
        }
        groups
    }

    /// Titles that came with an older import are on the list by the number of their service. They are on it once.
    fn rename_kept(&self, groups: &BTreeMap<String, Group>) {
        // Skip string allocations and persist_now_if entirely when no legacy service-keyed items exist.
        let has_legacy = {
            let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
            store.data.space().is_some_and(|space| {
                space.library.keys().any(|key| key.starts_with("anilist:") || key.starts_with("mal:"))
            })
        };
        if !has_legacy {
            return;
        }
        let mut other = Vec::new();
        for (id, group) in groups {
            let names = group.listed.iter().flat_map(|entry| {
                let Anime { anilist, mal } = entry.mark.anime;
                [("anilist", anilist), ("mal", mal)]
                    .into_iter()
                    .filter_map(|(name, number)| Some(format!("{name}:{}", number?)))
            });
            other.extend(names.filter(|name| name != id).map(|name| (name, id)));
        }
        let result = self.core.persist_now_if(|data| {
            let space = data.space_mut();
            other.retain(|(name, _)| space.library.contains_key(name));
            for (name, id) in &other {
                let item = space.library[name].clone();
                let at = item.added_at;
                space.library_toggle(item.clone(), now());
                if !space.library.contains_key(*id) {
                    space.library_toggle(LibraryItem { id: (*id).clone(), ..item }, at);
                }
            }
            !other.is_empty()
        });
        if let Err(error) = result {
            tracing::error!("the list was not saved: {error}");
        }
    }

    fn bring_playlists(&self, groups: &BTreeMap<String, Group>) -> usize {
        let mut lists: BTreeMap<&str, Vec<PlaylistItem>> = BTreeMap::new();
        for (id, group) in groups {
            let names: HashSet<_> = group.listed.iter().flat_map(|entry| &entry.lists).collect();
            for name in names {
                let item = PlaylistItem {
                    id: id.clone(),
                    ty: group.kind.name().to_owned(),
                    name: Some(group.name.clone()),
                    poster: group.art.clone(),
                };
                lists.entry(name).or_default().push(item);
            }
        }
        let lists = lists.into_iter().map(|(name, items)| (name.to_owned(), items)).collect();
        let made = self
            .core
            .playlists_import_batch(lists)
            .inspect_err(|error| tracing::error!("playlists were not saved: {error}"));
        made.unwrap_or(0) as usize
    }

    /// Puts titles somebody still wants to see on their list, with what is known of them by now.
    fn keep_wanted(&self, wanted: &[(String, u64)]) {
        if wanted.is_empty() {
            return;
        }
        // Snapshot only the wanted titles rather than cloning the entire marks map.
        let titles: HashMap<&str, (Kind, String, Option<String>)> = {
            let page = self.book.open_page();
            wanted
                .iter()
                .filter_map(|(id, _)| {
                    let title = page.titles.get(id)?;
                    Some((id.as_str(), (title.kind, title.name.clone(), title.art.clone())))
                })
                .collect()
        };
        let result = self.core.persist_now(|data| {
            let space = data.space_mut();
            for (id, at) in wanted {
                let Some((kind, name, art)) = titles.get(id.as_str()) else { continue };
                match space.library.get_mut(id) {
                    Some(item) if item.name != *name || item.poster.is_none() => {
                        (item.name, item.poster) = (name.clone(), art.clone());
                    }
                    Some(_) => {}
                    None => {
                        let item = LibraryItem {
                            id: id.clone(),
                            ty: kind.name().to_owned(),
                            name: name.clone(),
                            poster: art.clone(),
                            added_at: 0,
                            updated_at: 0,
                        };
                        space.library_toggle(item, *at);
                    }
                }
            }
        });
        if let Err(error) = result {
            tracing::error!("the list was not saved: {error}");
        }
    }

    /// Learns what a title is called here, and writes down which of its episodes were seen elsewhere.
    async fn learn(self: &Arc<Self>, kind: Kind, id: String, marks: Vec<Mark>) {
        let meta = match self.catalog.kept_title(kind, &id) {
            Some((meta, _)) => meta,
            None => match self.catalog.title(kind, &id).await {
                Ok(meta) => meta,
                Err(error) => return tracing::info!("a title of a list is not known here: {error:#}"),
            },
        };
        let parts = self.parts_of(kind, &id, Some(&meta)).await;
        let title = Marked { anime: true, ..Marked::of(&Title::from_preview(meta.preview)) };
        for mark in marks {
            let part = parts.iter().find(|part| part.anime.is_same(&mark.anime));
            {
                let mut book = self.book.open_page();
                // It may have been changed while this was on its way.
                let Some(now) = book.titles.get(&id).and_then(|title| title.mark(&mark.anime)).cloned() else {
                    continue;
                };
                let season = part.map_or(now.season, |part| part.season);
                let total = now.total.or(part.and_then(Part::total));
                book.put(&id, title.clone(), Mark { season, total, ..now });
            }
            let Some(part) = part else { continue };
            // A film that was completed can have no number.
            let seen = if mark.status == Some(Status::Completed) {
                mark.total.unwrap_or(mark.seen).max(mark.seen)
            } else {
                mark.seen
            };
            let seen: Vec<_> = part
                .episodes
                .iter()
                .filter(|episode| episode.own <= seen || kind == Kind::Movie && mark.status == Some(Status::Completed))
                .collect();
            self.tick(&title, &id, &seen, mark.finished.and_then(noon).unwrap_or(mark.at), true);
        }
    }

    /// The accounts that can be asked now, with sign-ins that were renewed if they ran out.
    pub(crate) async fn sign_ins(&self) -> Vec<Lists> {
        let hearing: Vec<_> = self.hearing().into_iter().filter(|service| !is_diary(*service)).collect();
        if hearing.is_empty() {
            return Vec::new();
        }
        self.renew_sign_ins().await;
        let link = |service: Service| {
            let link = self.link(service)?;
            Some(Lists {
                http: self.http.clone(),
                service,
                services: self.services.clone(),
                token: link.access_token,
                user: link.account_id,
            })
        };
        hearing.into_iter().filter_map(link).collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::accounts::read;
    use crate::folders::Folders;
    use crate::lists::Services;
    use crate::secrets::Forgetful;
    use polar_app::ArcSecretStore;
    use polar_app::trackers::StoredTrackerLink;
    use polar_library::keychain::Chunked;
    use serde_json::{Value, json};
    use std::path::PathBuf;
    use std::sync::Mutex;
    use tokio::io::AsyncWriteExt as _;
    use tokio::net::TcpListener;

    type Asked = Arc<Mutex<Vec<(String, String)>>>;
    type Answers = Arc<Mutex<HashMap<&'static str, (u16, Value)>>>;

    /// An app that is signed in to services on this computer, with one show of two anime and one film.
    pub(crate) struct Try {
        root: PathBuf,
        pub backend: Arc<Backend>,
        asked: Asked,
        /// By how a question begins, or for AniList by a word that is in it.
        answers: Answers,
    }

    impl Try {
        pub fn new(name: &str, services: &[Service]) -> Self {
            let root = std::env::temp_dir().join(format!("polarity-sync-{name}-{}", std::process::id()));
            std::fs::create_dir_all(root.join("cache")).unwrap();
            let anime = |ty: &str, id: u32, imdb: &str, season: Option<u32>| json!({ "type": ty, "anilist_id": 100 + id, "mal_id": id, "imdb_id": [imdb], "season": season.map(|season| json!({ "tvdb": season })) });
            let known =
                json!([anime("TV", 1, "tt1", Some(1)), anime("TV", 2, "tt1", Some(2)), anime("MOVIE", 3, "tt3", None)]);
            std::fs::write(root.join("cache/anime-list-mini.json"), known.to_string()).unwrap();
            let secrets = Arc::new(Forgetful::default());
            for service in services {
                let link = json!({
                    "service": service.as_str(), "account_id": "77", "account_name": "Somebody", "access_token": "token",
                    "refresh_token": null, "expires_at_ms": now() + 90 * 24 * 3_600_000, "refused": false,
                });
                let secrets = Chunked::new(ArcSecretStore::new(secrets.clone()), 2048);
                secrets.set(&format!("polar.tracker.{}.local", service.as_str()), link.to_string().as_bytes()).unwrap();
            }
            let mut backend = Backend::open(Folders::under(root.clone()), ArcSecretStore::new(secrets)).unwrap();
            let (asked, answers) = (Asked::default(), Answers::default());
            let port = backend.runtime.block_on(serve(asked.clone(), answers.clone()));
            let services = Services {
                anilist: format!("http://127.0.0.1:{port}/ani"),
                mal: format!("http://127.0.0.1:{port}"),
                trakt: format!("http://127.0.0.1:{port}"),
                simkl: format!("http://127.0.0.1:{port}"),
                pace: Duration::from_millis(5),
            };
            Arc::get_mut(&mut backend).unwrap().services = services;
            let day = "2020-01-01T00:00:00Z";
            let videos: Vec<_> = [(1, 1), (1, 2), (2, 1), (2, 2), (2, 3)]
                .map(|(season, episode)| json!({ "id": format!("tt1:{season}:{episode}"), "title": "", "season": season, "episode": episode, "released": day }))
                .into();
            for (kind, meta) in [
                (
                    Kind::Series,
                    json!({ "id": "tt1", "type": "series", "name": "The Sky House", "releaseInfo": "2019-2020", "videos": videos }),
                ),
                (Kind::Movie, json!({ "id": "tt3", "type": "movie", "name": "The Sky Film" })),
            ] {
                let id = meta["id"].as_str().unwrap().to_owned();
                backend.catalog.keep_title(kind, &id, &serde_json::from_value(meta).unwrap());
            }
            Self { root, backend, asked, answers }
        }

        /// Does something no account hears of.
        pub fn alone(&self, work: impl FnOnce()) {
            let all = [Service::Anilist, Service::Mal, Service::Trakt, Service::Simkl];
            self.backend.refused.lock().unwrap().extend(all);
            work();
            self.backend.refused.lock().unwrap().clear();
        }

        /// Has the sign-in at a service be too old.
        pub fn run_out(&self, service: Service) {
            let link = StoredTrackerLink {
                expires_at_ms: 5,
                refresh_token: Some("again".into()),
                ..self.backend.link(service).unwrap()
            };
            let secrets = Chunked::new(self.backend.secrets.clone(), 2048);
            secrets
                .set(&format!("polar.tracker.{}.local", service.as_str()), &serde_json::to_vec(&link).unwrap())
                .unwrap();
        }

        pub fn answer(&self, to: &'static str, status: u16, with: Value) {
            self.answers.lock().unwrap().insert(to, (status, with));
        }

        /// What was asked since the last time, once nothing waits any more.
        pub fn heard(&self) -> Vec<(String, String)> {
            let quiet = |try_: &Self| {
                !try_.backend.is_telling.load(Ordering::Acquire) && try_.backend.syncing.try_lock().is_ok()
            };
            for _ in 0..200 {
                std::thread::sleep(Duration::from_millis(20));
                if quiet(self) {
                    std::thread::sleep(Duration::from_millis(40));
                    if quiet(self) {
                        break;
                    }
                }
            }
            std::mem::take(&mut *self.asked.lock().unwrap())
        }

        pub fn title(&self, kind: Kind, id: &str) -> (Title, Vec<Part>) {
            let block = |work| self.backend.runtime.block_on(work);
            let title = self.backend.runtime.block_on(self.backend.catalog.title_of(kind, id)).unwrap();
            (title, block(self.backend.clone().parts(kind, id.to_owned())))
        }

        pub fn mark(&self, id: &str, mal: u32) -> Mark {
            self.backend.marked()[id].mark(&Anime { anilist: None, mal: Some(mal) }).unwrap().clone()
        }

        fn waiting(&self) -> usize {
            self.backend.book.open_page().waiting.len()
        }
    }

    impl Drop for Try {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.root).ok();
        }
    }

    async fn serve(asked: Asked, answers: Answers) -> u16 {
        let address = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = address.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = address.accept().await.unwrap();
                let Some((method, target, body)) = read(&mut stream).await else { continue };
                let question = format!("{method} {target}");
                let found = answers
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(to, _)| question.starts_with(**to) || body.contains(**to))
                    .max_by_key(|(to, _)| to.len())
                    .map(|(_, answer)| answer.clone());
                let (status, value) = found.unwrap_or((404, json!({})));
                asked.lock().unwrap().push((question, body));
                let value = value.to_string();
                let text = format!(
                    "HTTP/1.1 {status} So\r\nRetry-After: 0\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{value}",
                    value.len()
                );
                stream.write_all(text.as_bytes()).await.unwrap();
            }
        });
        port
    }

    fn at_mal(id: u32, name: &str, ty: &str, episodes: u32, status: Value) -> Value {
        json!({ "node": { "id": id, "title": name, "num_episodes": episodes, "media_type": ty, "nsfw": "white" }, "list_status": status })
    }

    const LIST: &str = "GET /users/@me/animelist";

    #[test]
    fn a_whole_list_comes_with_all_that_is_on_it() {
        let app = Try::new("whole", &[Service::Mal]);
        app.answer(LIST, 200, json!({ "paging": {}, "data": [
            at_mal(2, "Sky House Second", "tv", 3, json!({ "status": "watching", "score": 0, "num_episodes_watched": 2, "updated_at": "2026-02-01T10:00:00+00:00" })),
            at_mal(1, "Sky House", "tv", 2, json!({ "status": "completed", "score": 9, "num_episodes_watched": 2, "finish_date": "2026-01-05", "updated_at": "2026-01-05T10:00:00+00:00" })),
            at_mal(3, "Sky Film", "movie", 1, json!({ "status": "completed", "score": 7, "num_episodes_watched": 1, "updated_at": "2026-01-06T10:00:00+00:00" })),
            at_mal(9, "Nobody Mapped This", "tv", 12, json!({ "status": "plan_to_watch", "updated_at": "2026-01-07T10:00:00+00:00" })),
        ] }));
        app.answer("GET /", 404, json!({}));
        let old = Title { name: "Sky House".into(), ..app.title(Kind::Series, "tt1").0 };
        for id in ["mal:1", "anilist:102"] {
            app.backend.toggle_kept(&old, id);
        }
        let brought = app.backend.runtime.block_on(app.backend.clone().bring_list(Service::Mal)).unwrap();
        assert_eq!(brought, Brought { titles: 3, ratings: 2, ..Brought::default() });
        let marked = app.backend.marked();
        assert_eq!(marked.keys().collect::<Vec<_>>(), ["mal:9", "tt1", "tt3"]);
        let show = &marked["tt1"];
        assert_eq!(
            (show.name.as_str(), show.status(), show.halves()),
            ("The Sky House", Some(Status::Watching), Some(9))
        );
        assert_eq!(
            show.marks.iter().map(|mark| (mark.season, mark.seen, mark.anime.anilist)).collect::<Vec<_>>(),
            [(Some(1), 2, Some(101)), (Some(2), 2, Some(102))]
        );
        assert_eq!((marked["tt3"].kind, marked["tt3"].status()), (Kind::Movie, Some(Status::Completed)));
        assert_eq!(app.backend.done("tt1"), ["tt1:1:1", "tt1:1:2", "tt1:2:1", "tt1:2:2"].map(str::to_owned).into());
        assert!(app.backend.done("tt3").contains("tt3"));
        let day = |video: &str| {
            app.backend
                .core
                .progress_for("tt1")
                .into_iter()
                .find(|progress| progress.video_id == video)
                .unwrap()
                .updated_at
        };
        assert_eq!(day("tt1:1:1") / 1000, noon("2026-01-05".parse().unwrap()).unwrap() / 1000, "it was not today");
        // What somebody has finished is no reason to be on the list.
        let kept = |id: &str| app.backend.is_kept(id);
        assert_eq!([kept("tt1"), kept("tt3"), kept("mal:9")], [true, false, true]);
        assert_eq!(app.backend.core.library().len(), 2, "what an older import left is not there twice");
        assert!(
            app.heard().iter().all(|(question, _)| question.starts_with("GET")),
            "nothing is told while a list comes"
        );
        assert!(app.backend.accounts().iter().any(|account| account.synced.is_some()));
        // It comes a second time without a change.
        let brought = app.backend.runtime.block_on(app.backend.clone().bring_list(Service::Mal)).unwrap();
        assert_eq!(brought, Brought::default());
    }

    #[test]
    fn both_accounts_hear_what_the_user_thinks() {
        let app = Try::new("rate", &[Service::Mal, Service::Anilist]);
        app.answer("PATCH /anime/2/", 200, json!({}));
        app.answer("SaveMediaListEntry", 200, json!({ "data": { "SaveMediaListEntry": { "id": 5 } } }));
        let (show, parts) = app.title(Kind::Series, "tt1");
        assert_eq!(
            parts.iter().map(|part| part.name(&parts)).collect::<Vec<_>>(),
            [Some("Season 1".into()), Some("Season 2".into())]
        );
        app.backend.rate(&show, "tt1", &parts[1], Wish::Status(Some(Status::Completed)));
        app.backend.rate(&show, "tt1", &parts[1], Wish::Score(80));
        app.backend.rate(&show, "tt1", &parts[1], Wish::Score(90));
        let heard = app.heard();
        assert_eq!(heard.len(), 2, "three clicks are one message: {heard:?}");
        let mal = heard.iter().find(|(question, _)| question == "PATCH /anime/2/my_list_status").unwrap();
        assert!(
            mal.1.starts_with("status=completed&is_rewatching=false&score=9&num_watched_episodes=3&finish_date="),
            "{}",
            mal.1
        );
        let ani: Value =
            serde_json::from_str(&heard.iter().find(|(question, _)| question == "POST /ani").unwrap().1).unwrap();
        let values = &ani["variables"];
        assert_eq!([&values["mediaId"], &values["scoreRaw"], &values["progress"]], [102, 90, 3]);
        assert_eq!(app.backend.done("tt1").len(), 3, "all of the second season was seen");
        assert_eq!((app.mark("tt1", 2).halves(), app.waiting()), (Some(9), 0));
        // Fewer were seen after all.
        app.backend.rate(&show, "tt1", &parts[1], Wish::Seen(1));
        assert_eq!(app.backend.done("tt1"), ["tt1:2:1".to_owned()].into());
        app.heard();
        assert_eq!(app.mark("tt1", 2).status, Some(Status::Watching));
    }

    #[test]
    fn an_account_that_is_further_is_not_set_back() {
        let app = Try::new("further", &[Service::Mal]);
        let there = |status: &str, seen: u32| json!({ "id": 1, "num_episodes": 2, "my_list_status": { "status": status, "score": 8, "num_episodes_watched": seen } });
        app.answer("GET /anime/1?", 200, there("completed", 2));
        app.answer("PATCH /anime/1/", 200, json!({}));
        let (show, parts) = app.title(Kind::Series, "tt1");
        app.backend.mark(&show, "tt1", None, false);
        app.backend.tell_seen(&show, "tt1", vec!["tt1:1:2".into()]);
        assert_eq!(app.heard().len(), 1, "it was only asked");
        assert_eq!(
            (app.mark("tt1", 1).score, app.mark("tt1", 1).seen),
            (80, 2),
            "and what it knows more is known here"
        );
        app.answer("GET /anime/1?", 200, there("watching", 1));
        app.backend.tell_seen(&show, "tt1", vec!["tt1:1:2".into()]);
        let heard = app.heard();
        assert_eq!(heard.len(), 2);
        assert!(
            heard[1].1.starts_with("status=completed&is_rewatching=false&num_watched_episodes=2&finish_date="),
            "{}",
            heard[1].1
        );
        // Something on a list already is not planned.
        let film = app.title(Kind::Movie, "tt3").0;
        app.answer(
            "GET /anime/3?",
            200,
            json!({ "id": 3, "num_episodes": 1, "my_list_status": { "status": "dropped", "num_episodes_watched": 0 } }),
        );
        app.backend.toggle_planned(&film, "tt3");
        assert_eq!(
            app.heard().iter().map(|(question, _)| question.split('?').next().unwrap()).collect::<Vec<_>>(),
            ["GET /anime/3"]
        );
        assert_eq!(app.mark("tt3", 3).status, Some(Status::Dropped));
        assert_eq!(parts.len(), 2);
    }

    #[test]
    fn what_cannot_be_told_waits() {
        let app = Try::new("waits", &[Service::Mal]);
        let film = app.title(Kind::Movie, "tt3");
        app.answer("GET /anime/3?", 200, json!({ "id": 3, "num_episodes": 1 }));
        app.answer("PATCH /anime/3/", 503, json!({}));
        app.backend.rate(&film.0, "tt3", &film.1[0], Wish::Score(70));
        assert_eq!((app.heard().len(), app.waiting()), (3, 1), "three tries");
        assert_eq!(app.mark("tt3", 3).status, Some(Status::Completed), "somebody who rates a film saw it");
        // While it waits, an older opinion from there does not come in its way.
        let old = json!({ "status": "completed", "score": 2, "num_episodes_watched": 1, "updated_at": "2099-01-01T00:00:00+00:00" });
        app.answer(LIST, 200, json!({ "data": [at_mal(3, "Sky Film", "movie", 1, old)] }));
        app.backend.runtime.block_on(app.backend.clone().bring_list(Service::Mal)).unwrap();
        assert_eq!(app.mark("tt3", 3).score, 70);
        app.answer("PATCH /anime/3/", 401, json!({}));
        app.backend.runtime.block_on(app.backend.clone().sync());
        assert!(app.backend.accounts().iter().any(|account| account.service == Service::Mal && account.is_over));
        assert_eq!(app.waiting(), 1);
        app.backend.refused.lock().unwrap().clear();
        app.answer("PATCH /anime/3/", 200, json!({}));
        app.backend.runtime.block_on(app.backend.clone().sync());
        assert_eq!(app.waiting(), 0);
        assert_eq!(app.backend.book.open_page().titles.len(), 1);
    }

    #[test]
    fn later_changes_come_by_themselves() {
        let app = Try::new("later", &[Service::Anilist]);
        let entry = |id: u32, seen: u32, at: u64| {
            json!({
                "id": 900 + id, "status": "CURRENT", "score": 0, "progress": seen, "repeat": 0, "updatedAt": at,
                "media": { "id": 100 + id, "idMal": id, "title": { "romaji": "Sora" }, "episodes": 3, "format": "TV" },
            })
        };
        let list = |name: &str, is_own: bool, entries: Value| json!({ "name": name, "isCustomList": is_own, "entries": entries });
        app.answer(
            "MediaListCollection",
            200,
            json!({ "data": { "MediaListCollection": { "hasNextChunk": false, "lists": [
            list("Watching", false, json!([entry(2, 1, 1000)])), list("Rainy days", true, json!([entry(2, 1, 1000)])),
        ] } } }),
        );
        app.answer("mediaList(userId", 200, json!({ "data": { "Page": { "mediaList": [entry(2, 2, 3000)] } } }));
        app.backend.runtime.block_on(app.backend.clone().sync());
        assert_eq!(app.heard(), [], "nobody asked for this list yet");
        let brought = app.backend.runtime.block_on(app.backend.clone().bring_list(Service::Anilist)).unwrap();
        assert_eq!(brought, Brought { titles: 1, playlists: 1, ..Brought::default() });
        assert_eq!(app.backend.core.playlists()[0].items[0].id, "tt1");
        assert_eq!(app.backend.done("tt1").len(), 1);
        app.backend.runtime.block_on(app.backend.clone().sync());
        assert_eq!((app.mark("tt1", 2).seen, app.backend.done("tt1").len()), (2, 2));
        app.heard();
        app.backend.runtime.block_on(app.backend.clone().sign_out(Service::Anilist));
        assert_eq!(app.backend.book.open_page().heard.len(), 0);
        assert_eq!(app.backend.marked().len(), 1, "opinions stay");
    }

    #[test]
    fn the_end_of_a_season_is_worth_a_question() {
        let app = Try::new("end", &[]);
        let (show, parts) = app.title(Kind::Series, "tt1");
        let ask = |video: &str| {
            app.backend.runtime.block_on(app.backend.clone().unrated(Kind::Series, "tt1".into(), video.into()))
        };
        let first = Marked::of(&show);
        assert!(ask("tt1:1:2").is_none(), "it was not seen");
        app.backend.tick(&first, "tt1", &parts[0].episodes.iter().collect::<Vec<_>>(), 5000, false);
        assert!(ask("tt1:1:1").is_none());
        let (part, _) = ask("tt1:1:2").unwrap();
        assert_eq!(
            app.backend.mark_of("tt1", &part),
            Mark {
                status: Some(Status::Completed),
                seen: 2,
                total: Some(2),
                season: Some(1),
                anime: part.anime,
                ..Mark::default()
            }
        );
        app.backend.rate(&show, "tt1", &part, Wish::Score(60));
        assert!(ask("tt1:1:2").is_none(), "one answer is enough");
        assert_eq!((app.heard().len(), app.waiting()), (0, 0));
    }
}
