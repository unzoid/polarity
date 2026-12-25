//! Episodes that are fetched to the disk one after another without anybody choosing a source: those of a
//! whole season, and those of some shows as they come out.

use crate::backend::Backend;
use crate::downloads::{Part, State};
use crate::sources::{Screen, Source};
use crate::title::{Kind, Title, Video};
use crate::{calendar, keep};
use futures::StreamExt as _;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;
use tokio::sync::Notify;

/// How long add-ons have to answer.
const PATIENCE: Duration = Duration::from_secs(45);
/// How often a download is looked at.
const PACE: Duration = Duration::from_secs(1);
const FIRST_CHECK: Duration = Duration::from_secs(40);
const CHECK: u64 = 3 * 60 * 60;
/// A new episode often has no sources in its first hours, so it is asked for this many times.
const ASKS: u32 = 40;
const ASK_AGAIN: u64 = 60 * 60;
/// How many sources are tried when one stops.
const TRIES: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Wanted {
    title: Title,
    /// What the show is kept by.
    show: String,
    video: String,
    season: u32,
    episode: u32,
    name: String,
    #[serde(default)]
    still: Option<String>,
    is_new: bool,
    /// How often nothing was found, and when to look again.
    asked: u32,
    after: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Show {
    title: Title,
    id: String,
    /// Episodes that were there when this began, or were fetched since.
    known: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Plan {
    waiting: Vec<Wanted>,
    shows: Vec<Show>,
    /// How many lines the screen has that they are for.
    lines: u16,
}

#[derive(Default)]
pub(crate) struct Queue {
    file: PathBuf,
    plan: Mutex<Plan>,
    /// Episodes nothing was found for, until somebody asks again.
    missed: Mutex<BTreeSet<String>>,
    wakes: Notify,
    version: AtomicU64,
}

impl Queue {
    pub fn open(folder: &Path) -> Self {
        let file = folder.join("queue.json");
        let plan = std::fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { file, plan: Mutex::new(plan), ..Self::default() }
    }

    fn plan(&self) -> MutexGuard<'_, Plan> {
        self.plan.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn missed(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.missed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn forget(&self, video: &str) {
        self.change(|plan| plan.waiting.retain(|wanted| wanted.video != video));
    }

    fn change<T>(&self, change: impl FnOnce(&mut Plan) -> T) -> T {
        let mut plan = self.plan();
        let answer = change(&mut plan);
        if let Err(error) = keep::write_json(&self.file, &*plan) {
            tracing::error!("what is to be downloaded was not saved: {error}");
        }
        self.version.fetch_add(1, Ordering::Release);
        answer
    }
}

impl Plan {
    fn next(&self, now: u64) -> Option<Wanted> {
        self.waiting.iter().find(|wanted| wanted.after <= now).cloned()
    }

    /// Those of a show that are not there yet. Returns whether there were any.
    fn add_new(&mut self, id: &str, videos: &[Video], is_out: impl Fn(&Video) -> bool) -> bool {
        let Some(show) = self.shows.iter_mut().find(|show| show.id == id) else { return false };
        let mut any = false;
        for video in videos.iter().filter(|video| video.season > 0 && is_out(video)) {
            if show.known.insert(video.id.clone()) && !self.waiting.iter().any(|wanted| wanted.video == video.id) {
                self.waiting.push(wanted(&show.title, id, video, true));
                any = true;
            }
        }
        any
    }

    /// Nothing was found. Returns whether it is looked for again.
    fn miss(&mut self, video: &str, now: u64) -> bool {
        let Some(at) = self.waiting.iter().position(|wanted| wanted.video == video) else { return false };
        let wanted = &mut self.waiting[at];
        wanted.asked += 1;
        wanted.after = now + ASK_AGAIN * u64::from(wanted.asked.min(12));
        let again = wanted.is_new && wanted.asked < ASKS;
        if !again {
            self.waiting.remove(at);
        }
        again
    }
}

fn wanted(title: &Title, show: &str, video: &Video, is_new: bool) -> Wanted {
    Wanted {
        title: title.clone(),
        show: show.to_owned(),
        video: video.id.clone(),
        season: video.season,
        episode: video.episode,
        name: video.title.clone(),
        still: video.thumbnail.clone(),
        is_new,
        asked: 0,
        after: 0,
    }
}

fn is_out(video: &Video) -> bool {
    // Without a day nobody knows, and a new episode without one would be asked for in vain.
    video.released.as_deref().is_some_and(|day| calendar::until(day).is_none())
}

impl Backend {
    /// Fetches `episodes` one after another, except those that are here or on their way.
    pub fn download_all(&self, title: &Title, show: &str, episodes: &[Video], screen: Screen) {
        let new: Vec<_> = episodes
            .iter()
            .filter(|video| {
                !self
                    .core
                    .download_for_video(&video.id)
                    .is_some_and(|known| matches!(known.state, State::Done | State::Downloading))
            })
            .collect();
        self.queue.missed().retain(|missed| !new.iter().any(|video| video.id == *missed));
        self.queue.change(|plan| {
            plan.lines = screen.lines;
            plan.waiting.retain(|wanted| !new.iter().any(|video| video.id == wanted.video));
            plan.waiting.extend(new.into_iter().map(|video| wanted(title, show, video, false)));
        });
        self.queue.wakes.notify_one();
        self.changes.notify_one();
    }

    /// Fetches none of `episodes`, and gives up what is on its way.
    pub fn download_none(&self, episodes: &[Video]) {
        self.queue.change(|plan| plan.waiting.retain(|wanted| !episodes.iter().any(|video| video.id == wanted.video)));
        for video in episodes {
            if self.core.download_for_video(&video.id).is_some_and(|known| known.state != State::Done) {
                self.core.download_delete(&video.id);
            }
        }
        self.changes.notify_one();
    }

    /// Whether an episode is to be fetched, once those before it are here.
    pub fn is_queued(&self, video: &str) -> bool {
        self.queue.plan().waiting.iter().any(|wanted| wanted.video == video && wanted.asked == 0)
    }

    /// How many episodes wait until those before them are here.
    pub fn queued(&self) -> usize {
        let is_here = |video: &str| self.core.download_for_video(video).is_some();
        self.queue.plan().waiting.iter().filter(|wanted| wanted.asked == 0 && !is_here(&wanted.video)).count()
    }

    /// Another number after every change of what is to be fetched.
    pub fn queue_version(&self) -> u64 {
        self.queue.version.load(Ordering::Acquire)
    }

    /// Whether nothing was found for an episode that was to be fetched.
    pub fn was_missed(&self, video: &str) -> bool {
        self.queue.missed().contains(video)
    }

    /// Whether the new episodes of a show are fetched as they come out.
    pub fn follows(&self, show: &str) -> bool {
        self.queue.plan().shows.iter().any(|known| known.id == show)
    }

    /// From now on the new episodes of a show are fetched, or not any more.
    pub fn follow(&self, title: &Title, show: &str, episodes: &[Video], on: bool, screen: Screen) {
        self.queue.change(|plan| {
            plan.lines = screen.lines;
            plan.shows.retain(|known| known.id != show);
            if on {
                let known = episodes.iter().filter(|video| is_out(video)).map(|video| video.id.clone()).collect();
                plan.shows.push(Show { title: title.clone(), id: show.to_owned(), known });
            } else {
                plan.waiting.retain(|wanted| wanted.show != show || !wanted.is_new);
            }
        });
        self.changes.notify_one();
    }

    /// Fetches what is waited for, for as long as the app runs.
    pub fn run_queue(self: &Arc<Self>) {
        let own = Arc::downgrade(self);
        self.spawn(async move {
            let mut check_at = keep::now() + FIRST_CHECK.as_secs();
            loop {
                let (next, wakes, wait) = {
                    let Some(backend) = own.upgrade() else { return };
                    let now = keep::now();
                    if now >= check_at {
                        backend.look_for_new().await;
                        check_at = now + CHECK;
                    }
                    let plan = backend.queue.plan();
                    let due = plan.waiting.iter().map(|wanted| wanted.after).min().unwrap_or(u64::MAX).min(check_at);
                    (plan.next(now), own.clone(), Duration::from_secs(due.saturating_sub(now).clamp(1, CHECK)))
                };
                match next {
                    Some(wanted) => fetch(&own, wanted).await,
                    None => {
                        // The app can close meanwhile.
                        let Some(backend) = wakes.upgrade() else { return };
                        let _ = tokio::time::timeout(wait, backend.queue.wakes.notified()).await;
                    }
                }
            }
        });
    }

    /// Which new episodes came out of the shows that are followed.
    async fn look_for_new(&self) {
        let shows: Vec<_> = self.queue.plan().shows.iter().map(|show| show.id.clone()).collect();
        for id in shows {
            match self.catalog.title(Kind::Series, &id).await {
                Ok(meta) => {
                    let any = self.queue.plan().clone().add_new(&id, &meta.videos, is_out);
                    if any {
                        self.queue.change(|plan| plan.add_new(&id, &meta.videos, is_out));
                        self.changes.notify_one();
                    }
                }
                Err(error) => tracing::info!("no word of new episodes: {error:#}"),
            }
        }
    }

    /// The sources of an episode that can be fetched, the best first.
    async fn sources_for(&self, wanted: &Wanted) -> Vec<Source> {
        let screen = Screen { lines: self.queue.plan().lines.max(1080) };
        let mut answers = self.find_sources(Kind::Series, &wanted.video, None, screen);
        let mut found = Vec::new();
        let all = async {
            while let Some(answer) = answers.next().await {
                found = answer.sources;
                if answer.is_done {
                    break;
                }
            }
        };
        let _ = tokio::time::timeout(PATIENCE, all).await;
        found.retain(|source| source.is_safe() && !source.is_torrent() && source.file.is_none());
        found.truncate(TRIES);
        found
    }

    /// Whether somebody still wants an episode of those that wait.
    fn is_wanted(&self, video: &str) -> bool {
        self.queue.plan().waiting.iter().any(|wanted| wanted.video == video)
    }
}

/// Waits until a download ends. If it is here, or somebody stopped it, it is no longer waited for.
async fn has_failed(own: &Weak<Backend>, video: &str) -> bool {
    loop {
        let Some(backend) = own.upgrade() else { return false };
        match backend.core.download_for_video(video).map(|download| download.state) {
            Some(State::Downloading) => {}
            None | Some(State::Failed) => return true,
            Some(State::Done | State::Paused) => {
                backend.queue.forget(video);
                backend.changes.notify_one();
                return false;
            }
        }
        drop(backend);
        tokio::time::sleep(PACE).await;
    }
}

/// Fetches an episode and waits until it is here. One after another, so that the first one can soon be watched.
async fn fetch(own: &Weak<Backend>, wanted: Wanted) {
    let video = wanted.video.as_str();
    let sources = {
        let Some(backend) = own.upgrade() else { return };
        match backend.core.download_for_video(video).map(|download| download.state) {
            Some(State::Done) => return backend.queue.forget(video),
            // The app was closed meanwhile.
            Some(State::Downloading) => Vec::new(),
            _ => backend.sources_for(&wanted).await,
        }
    };
    if sources.is_empty() && !has_failed(own, video).await {
        return;
    }
    let part = Part {
        title: &wanted.title,
        id: &wanted.show,
        video,
        season: Some(wanted.season),
        episode: Some(wanted.episode),
        episode_title: Some(wanted.name.as_str()).filter(|name| !name.is_empty()),
        still: wanted.still.as_deref(),
    };
    for source in &sources {
        {
            let Some(backend) = own.upgrade() else { return };
            if !backend.is_wanted(video) {
                return;
            }
            if let Err(why) = backend.download(&part, source) {
                tracing::info!("an episode was not fetched: {why}");
                continue;
            }
        }
        // If this one stops, the next one may be better.
        if !has_failed(own, video).await {
            return;
        }
    }
    let Some(backend) = own.upgrade() else { return };
    if backend.is_wanted(video) && !backend.queue.change(|plan| plan.miss(video, keep::now())) {
        backend.queue.missed().insert(wanted.video.clone());
        backend.queue.version.fetch_add(1, Ordering::Release);
    }
    backend.changes.notify_one();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title() -> Title {
        serde_json::from_value(serde_json::json!({
            "kind": "series", "id": "tt1", "imdb": "tt1", "tmdb": null, "name": "Test Show", "year": null, "rating": null, "genres": [],
            "overview": null, "certification": null, "wide": [], "logo": null, "anime": false, "note": null
        }))
        .unwrap()
    }

    fn video(season: u32, episode: u32) -> Video {
        Video { id: format!("tt1:{season}:{episode}"), season, episode, ..Video::default() }
    }

    #[test]
    fn only_new_episodes_are_added_and_each_once() {
        let known = [video(1, 1).id].into();
        let mut plan = Plan { shows: vec![Show { title: title(), id: "tt1".into(), known }], ..Plan::default() };
        let all = [video(0, 1), video(1, 1), video(1, 2), video(1, 3)];
        assert!(plan.add_new("tt1", &all, |video| video.episode < 3));
        assert_eq!(plan.waiting.iter().map(|wanted| wanted.video.as_str()).collect::<Vec<_>>(), ["tt1:1:2"]);
        assert!(!plan.add_new("tt1", &all, |video| video.episode < 3), "it is known now");
        assert!(!plan.add_new("tt2", &all, |_| true), "nobody follows this one");
    }

    #[test]
    fn a_new_episode_is_looked_for_again_and_an_old_one_is_not() {
        let mut plan = Plan {
            waiting: vec![wanted(&title(), "tt1", &video(1, 1), true), wanted(&title(), "tt1", &video(1, 2), false)],
            ..Plan::default()
        };
        assert_eq!(plan.next(0).unwrap().video, "tt1:1:1");
        assert!(plan.miss("tt1:1:1", 100));
        assert_eq!(plan.next(100).unwrap().video, "tt1:1:2", "the others do not wait for it");
        assert!(!plan.miss("tt1:1:2", 100));
        assert!(plan.next(100).is_none());
        assert_eq!(plan.next(100 + ASK_AGAIN).unwrap().video, "tt1:1:1");
        for _ in 0..ASKS {
            plan.miss("tt1:1:1", 0);
        }
        assert!(plan.waiting.is_empty(), "at some point it is enough");
    }
}
