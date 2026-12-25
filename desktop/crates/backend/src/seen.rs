//! What is seen here is written into the diaries at Trakt and Simkl, and what is in those comes here.
//!
//! They hear of films and episodes, of opinions and of what the user wants to see. Nothing goes away here
//! because it went away there.

use crate::accounts::Service;
use crate::backend::Backend;
use crate::diary::{Diary, Entry, News, Now, Page, Pages, Place, is_imdb};
use crate::library::LibraryItem;
use crate::lists::Problem;
use crate::marks::{Mark, Marked, Part, Status};
use crate::presence::Playing;
use crate::sync::{AT_ONCE, Brought};
use crate::title::{Kind, metahub};
use futures::StreamExt as _;
use polar_library::Progress;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

/// How long somebody has to watch, or to pause, until anybody hears of it.
const SETTLED: Duration = Duration::from_secs(3);
const DIARIES: [Service; 2] = [Service::Trakt, Service::Simkl];

pub(crate) fn is_diary(service: Service) -> bool {
    DIARIES.contains(&service)
}

/// The episode a video is of, such as `tt1:2:3`.
pub(crate) fn place_of(id: &str, video: &str) -> Option<Place> {
    let (season, number) = video.strip_prefix(id)?.strip_prefix(':')?.split_once(':')?;
    Some([season.parse().ok()?, number.parse().ok()?])
}

impl Page {
    fn kind(&self) -> Kind {
        if self.is_film { Kind::Movie } else { Kind::Series }
    }
}

impl Backend {
    fn diaries_that_hear(&self) -> impl Iterator<Item = Service> + use<> {
        self.hearing().into_iter().filter(|service| is_diary(*service))
    }

    /// The accounts that hear what the user thinks of a part of a title.
    pub fn hearing_of(&self, id: &str, part: &Part) -> Vec<Service> {
        let mut services = self.hearing();
        services.retain(|service| if is_diary(*service) { is_imdb(id) } else { part.anime.id_at(*service).is_some() });
        services
    }

    /// Has the diaries hear of something in a moment.
    pub(crate) fn note(self: &Arc<Self>, kind: Kind, id: &str, news: News) {
        let is_nothing = match &news {
            News::Seen { episodes, .. } | News::Unseen { episodes } => episodes.is_empty() && kind != Kind::Movie,
            _ => false,
        };
        if is_nothing || !is_imdb(id) {
            return;
        }
        let mut is_any = false;
        for service in self.diaries_that_hear() {
            // A title is on one list at Simkl, and there it would leave the one it is on.
            if service == Service::Simkl && matches!(news, News::Wanted(_)) && !self.done(id).is_empty() {
                continue;
            }
            // A film that was not seen has no opinion there either.
            if service == Service::Simkl
                && kind == Kind::Movie
                && matches!(news, News::Unseen { .. })
                && self.has_score(id)
            {
                continue;
            }
            self.book.open_page().note(Entry {
                service,
                id: id.to_owned(),
                is_film: kind == Kind::Movie,
                news: news.clone(),
            });
            is_any = true;
        }
        if is_any {
            self.write_marks();
            self.speak_soon();
        }
    }

    fn has_score(&self, id: &str) -> bool {
        self.book.open_page().titles.get(id).is_some_and(|title| title.halves().is_some())
    }

    /// Says that a film or some episodes were not seen after all.
    pub fn tell_unseen(self: &Arc<Self>, kind: Kind, id: &str, videos: &[impl AsRef<str>]) {
        let episodes = videos.iter().filter_map(|video| place_of(id, video.as_ref())).collect();
        if !videos.is_empty() {
            self.note(kind, id, News::Unseen { episodes });
        }
    }

    /// Shows elsewhere what plays, or that nothing does any more.
    pub fn show(self: &Arc<Self>, playing: Option<&Playing>) {
        self.desk.show(playing);
        let presence = self.memory().presence;
        self.profile.lock().unwrap_or_else(PoisonError::into_inner).show(playing, presence);
        if let Some(Playing { id, episode, position, length, is_paused, .. }) =
            playing.filter(|playing| playing.length > 0.0)
        {
            let now =
                Now { id: id.clone(), episode: *episode, progress: position / length * 100.0, is_paused: *is_paused };
            self.show_diaries(now);
        } else {
            *self.shown.lock().unwrap_or_else(PoisonError::into_inner) = None;
            *self.live.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
    }

    /// Shows it at the diaries, if it is still so in a moment.
    fn show_diaries(self: &Arc<Self>, now: Now) {
        if !is_imdb(&now.id) || self.diaries_that_hear().next().is_none() {
            return;
        }
        {
            // Skipping is nothing new.
            let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
            let is_same = shown.as_ref().is_some_and(|shown| {
                (&shown.id, shown.episode, shown.is_paused) == (&now.id, now.episode, now.is_paused)
            });
            if is_same {
                return;
            }
            *shown = Some(now.clone());
        }
        *self.live.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
        if self.is_showing.swap(true, Ordering::AcqRel) {
            return;
        }
        let backend = self.clone();
        self.spawn(async move {
            tokio::time::sleep(SETTLED.min(backend.services.pace * 2)).await;
            backend.is_showing.store(false, Ordering::Release);
            let Some(now) = backend.live.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
            for diary in backend.diaries().await {
                diary.show(&now).await;
            }
        });
    }

    /// The diaries that can be asked now, with sign-ins that were renewed if they ran out.
    pub(crate) async fn diaries(&self) -> Vec<Diary> {
        let mut diaries = Vec::new();
        for service in self.diaries_that_hear() {
            match self.fresh_link(service).await {
                Ok(link) => diaries.push(Diary {
                    http: self.http.clone(),
                    service,
                    services: self.services.clone(),
                    app: crate::accounts::id_of(service),
                    token: link.access_token,
                }),
                Err(problem) => self.stumble(service, problem),
            }
        }
        diaries
    }

    /// Says everything the diaries have yet to hear.
    pub(crate) async fn write_diaries(&self) {
        if self.book.open_page().diary.is_empty() {
            return;
        }
        for diary in self.diaries().await {
            let is_known = self.book.open_page().last.contains_key(diary.service.as_str());
            loop {
                let next = self.book.open_page().diary.iter().find(|entry| entry.service == diary.service).cloned();
                let Some(next) = next else { break };
                match diary.tell(&next, is_known).await {
                    Ok(()) => {
                        self.is_heard_of(&next);
                        tracing::info!("{} heard of a change", diary.service.display_name());
                    }
                    Err(Problem::Unknown) => tracing::warn!("{} does not take a change", diary.service.display_name()),
                    Err(problem) => {
                        self.stumble(diary.service, problem);
                        break;
                    }
                }
                {
                    let mut book = self.book.open_page();
                    if let Some(at) = book.diary.iter().position(|entry| *entry == next) {
                        book.diary.remove(at);
                    }
                }
                self.write_marks();
                tokio::time::sleep(self.services.pace).await;
            }
        }
    }

    /// Reads what is new in the diaries that were brought here once.
    pub(crate) async fn read_diaries(self: &Arc<Self>) {
        let last = self.book.open_page().last.clone();
        if last.is_empty() {
            return;
        }
        for diary in self.diaries().await {
            let Some(last) = last.get(diary.service.as_str()) else { continue };
            match diary.read(last).await {
                Ok(Some(pages)) => {
                    self.take_pages(diary.service, pages, false).await;
                }
                Ok(None) => {
                    self.book.open_page().synced.insert(diary.service.as_str().to_owned(), crate::sync::now());
                }
                Err(problem) => self.stumble(diary.service, problem),
            }
        }
    }

    /// Takes over everything a diary knows. From then on what is new in it comes by itself.
    pub(crate) async fn bring_diary(self: &Arc<Self>, service: Service) -> Result<Brought, Problem> {
        let link = self.diaries().await.into_iter().find(|diary| diary.service == service);
        match link.ok_or(Problem::Over)?.read(&Value::Null).await? {
            Some(pages) => Ok(self.take_pages(service, pages, true).await),
            None => Ok(Brought::default()),
        }
    }

    async fn take_pages(self: &Arc<Self>, service: Service, mut pages: Pages, is_all: bool) -> Brought {
        let there = is_all.then(|| crate::whole::names_in(&pages));
        {
            // What the user did here since then is on its way there.
            let book = self.book.open_page();
            let waiting: HashSet<_> =
                book.diary.iter().filter(|entry| entry.service == service).map(|entry| &entry.id).collect();
            pages.titles.retain(|id, _| !waiting.contains(id));
        }
        let mut brought = if pages.anime.is_empty() {
            Brought::default()
        } else {
            self.take_over(service, std::mem::take(&mut pages.anime), is_all).await
        };
        brought.titles += self.keep_pages(&pages);
        let (backend, titles) = (self.clone(), std::mem::take(&mut pages.titles));
        let rated = titles.into_iter().filter(|title| !title.1.scores.is_empty());
        let learning = rated.map(move |(id, page)| {
            let backend = backend.clone();
            async move { backend.take_scores(&id, &page).await }
        });
        brought.ratings += futures::stream::iter(learning)
            .buffer_unordered(AT_ONCE)
            .fold(0usize, |sum, count| async move { sum + count })
            .await;
        if let Some(there) = there {
            brought.gone = self.is_there(service, there);
        }
        {
            let mut book = self.book.open_page();
            book.last.insert(service.as_str().to_owned(), pages.last);
            book.synced.insert(service.as_str().to_owned(), crate::sync::now());
        }
        self.write_marks();
        brought
    }

    /// Writes down what was seen and what is wanted. Gives back how many titles are new here.
    fn keep_pages(&self, pages: &Pages) -> usize {
        if pages.titles.is_empty() {
            return 0;
        }
        let watched = self.core.settings().watched_fraction();
        let marked: HashSet<&str> = {
            let book = self.book.open_page();
            pages.titles.keys().filter(|id| book.titles.contains_key(*id)).map(String::as_str).collect()
        };
        let mut new = 0;
        let result = self.core.persist_now(|data| {
            let space = data.space_mut();
            for (id, page) in &pages.titles {
                let known: HashMap<_, _> =
                    space.progress_for(id).into_iter().map(|known| (known.video_id.clone(), known)).collect();
                let is_known = !known.is_empty() || space.library.contains_key(id) || marked.contains(id.as_str());
                let mut is_any = false;
                for (place, at) in &page.seen {
                    let video = if page.is_film { id.clone() } else { format!("{id}:{}:{}", place[0], place[1]) };
                    let known = known.get(&video);
                    if known.is_some_and(|known| known.finished(watched) || known.updated_at > *at) {
                        continue;
                    }
                    let duration =
                        known.map(|known| known.duration).filter(|duration| *duration > 60.0).unwrap_or(3600.0);
                    let seen = Progress {
                        meta_id: id.clone(),
                        video_id: video,
                        ty: page.kind().name().to_owned(),
                        name: page.name.clone(),
                        background: Some(metahub("background", id)),
                        poster: None,
                        season: (!page.is_film).then_some(place[0]),
                        episode: (!page.is_film).then_some(place[1]),
                        episode_title: known.and_then(|known| known.episode_title.clone()),
                        stream: None,
                        position: duration,
                        duration,
                        updated_at: 0,
                    };
                    space.progress_save(vec![seen], *at);
                    is_any = true;
                }
                // Somebody who took it off the list here later does not want it.
                let is_off = |at| space.removed.get(id).is_some_and(|off| *off > at);
                if let Some(at) = page.wanted.filter(|at| !space.library.contains_key(id) && !is_off(*at)) {
                    let item = LibraryItem {
                        id: id.clone(),
                        ty: page.kind().name().to_owned(),
                        name: page.name.clone(),
                        poster: Some(metahub("background", id)),
                        added_at: 0,
                        updated_at: 0,
                    };
                    space.library_toggle(item, at);
                    is_any = true;
                }
                new += usize::from(!is_known && (is_any || !page.scores.is_empty()));
            }
        });
        if let Err(error) = result {
            tracing::error!("what was seen was not saved: {error}");
        }
        new
    }

    /// Takes over what the user thinks of a title, if they said nothing here later. Gives back how much was new.
    async fn take_scores(self: &Arc<Self>, id: &str, page: &Page) -> usize {
        let parts = self.clone().parts(page.kind(), id.to_owned()).await;
        let mut new = 0;
        for (season, (score, at)) in &page.scores {
            let part = match season {
                None if parts.len() == 1 => parts.first(),
                Some(_) if parts.len() > 1 => {
                    let mut own = parts.iter().filter(|part| part.season == *season);
                    // Two anime can be one season there.
                    own.next().filter(|_| own.next().is_none())
                }
                _ => None,
            };
            let Some(part) = part else { continue };
            let before = self.mark_of(id, part);
            if before.halves() == Some(*score) || before.score > 0 && before.at > *at {
                continue;
            }
            let status = before.status.unwrap_or(if page.is_film { Status::Completed } else { Status::Watching });
            let then = Mark { score: score * 10, status: Some(status), at: (*at).max(before.at), ..before };
            let title = Marked {
                kind: page.kind(),
                name: page.name.clone(),
                art: Some(metahub("background", id)),
                anime: false,
                marks: Vec::new(),
            };
            self.book.open_page().put(id, title, then);
            new += 1;
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::{Anime, Wish};
    use crate::sync::tests::Try;
    use serde_json::json;

    fn row(kind: &str, id: &str, name: &str, more: Value) -> Value {
        let mut row = json!({ kind: { "title": name, "ids": { "imdb": id } } });
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        row
    }

    const DAY: &str = "2026-01-01T00:00:00.000Z";
    const MOMENT: u64 = 1_767_225_600_000;

    /// A diary with a film, two episodes of a show, and an opinion about each.
    fn trakt(name: &str) -> Try {
        let app = Try::new(name, &[Service::Trakt]);
        app.answer("GET /sync/", 200, json!([]));
        app.answer(
            "GET /sync/last_activities",
            200,
            json!({ "all": "a", "movies": { "watched_at": "a" }, "episodes": { "watched_at": "a" } }),
        );
        app.answer(
            "GET /sync/watched/movies?page=1",
            200,
            json!([row("movie", "tt3", "The Sky Film", json!({ "last_watched_at": DAY }))]),
        );
        app.answer("GET /sync/watched/shows?extended=progress&page=1", 200, json!([row("show", "tt5", "A House", json!({ "seasons": [
            { "number": 1, "episodes": [{ "number": 1, "last_watched_at": DAY }, { "number": 2, "last_watched_at": DAY }] },
        ] }))]));
        app.answer(
            "GET /sync/ratings/movies?page=1",
            200,
            json!([row("movie", "tt3", "The Sky Film", json!({ "rating": 8, "rated_at": DAY }))]),
        );
        app.answer(
            "GET /sync/watchlist/shows?page=1",
            200,
            json!([row("show", "tt6", "Later", json!({ "listed_at": DAY }))]),
        );
        app
    }

    fn bring(app: &Try, service: Service) -> Brought {
        app.backend.runtime.block_on(app.backend.clone().bring_list(service)).unwrap()
    }

    fn sync(app: &Try) {
        app.backend.runtime.block_on(app.backend.clone().sync());
    }

    #[test]
    fn a_whole_diary_comes_page_by_page() {
        let app = trakt("diary");
        app.answer(
            "GET /sync/watched/movies?page=2",
            200,
            json!([row("movie", "tt4", "Another", json!({ "last_watched_at": DAY }))]),
        );
        assert_eq!(bring(&app, Service::Trakt), Brought { titles: 4, ratings: 1, ..Brought::default() });
        assert!(app.backend.done("tt3").contains("tt3") && app.backend.done("tt4").contains("tt4"));
        assert_eq!(app.backend.done("tt5"), ["tt5:1:1", "tt5:1:2"].map(str::to_owned).into());
        assert_eq!(app.backend.core.progress_for("tt5")[0].updated_at, MOMENT);
        assert_eq!((app.backend.is_kept("tt6"), app.backend.is_kept("tt3")), (true, false));
        let film = &app.backend.marked()["tt3"];
        assert_eq!((film.halves(), film.status(), film.at()), (Some(8), Some(Status::Completed), MOMENT));
        assert!(app.heard().iter().all(|(question, _)| question.starts_with("GET")));
        // Nothing has changed, so nothing more is asked for.
        sync(&app);
        assert_eq!(
            app.heard().iter().map(|(question, _)| question.as_str()).collect::<Vec<_>>(),
            ["GET /sync/last_activities"]
        );
        app.answer(
            "GET /sync/last_activities",
            200,
            json!({ "all": "b", "movies": { "watched_at": "b" }, "episodes": { "watched_at": "a" } }),
        );
        sync(&app);
        assert!(
            !app.heard().iter().any(|(question, _)| question.contains("/shows?extended")),
            "no episode was seen since then"
        );
        assert_eq!(bring(&app, Service::Trakt), Brought::default());
    }

    #[test]
    fn a_diary_hears_what_is_seen_and_thought() {
        let app = Try::new("tell-diary", &[Service::Trakt, Service::Simkl]);
        app.answer("POST /sync/", 201, json!({}));
        let (film, parts) = app.title(Kind::Movie, "tt3");
        app.backend.rate(&film, "tt3", &parts[0], Wish::Score(70));
        app.backend.rate(&film, "tt3", &parts[0], Wish::Score(90));
        let heard = app.heard();
        let at_trakt: Vec<_> = heard.iter().filter(|(question, _)| !question.contains("app-name")).collect();
        assert_eq!(
            at_trakt.iter().map(|(question, _)| question.as_str()).collect::<Vec<_>>(),
            ["POST /sync/history", "POST /sync/ratings"]
        );
        assert!(at_trakt[1].1.contains("\"rating\":9"), "only the last opinion counts");
        assert_eq!(heard.len(), 4, "both hear of it: {heard:?}");
        let show = app.title(Kind::Series, "tt1").0;
        app.backend.tell_seen(&show, "tt1", vec!["tt1:2:1".into(), "tt1:2:2".into()]);
        std::thread::sleep(Duration::from_millis(60));
        let seen: Value = serde_json::from_str(&app.heard()[0].1).unwrap();
        assert_eq!(seen["shows"][0]["seasons"][0]["number"], 2);
        assert_eq!(seen["shows"][0]["seasons"][0]["episodes"].as_array().unwrap().len(), 2);
        app.backend.tell_unseen(Kind::Series, "tt1", &["tt1:2:2"]);
        let heard = app.heard();
        assert_eq!(heard.len(), 2);
        assert!(heard[0].0.starts_with("POST /sync/history/remove") && heard[0].1.contains("\"number\":2"));
        assert!(app.backend.book.open_page().diary.is_empty());
    }

    #[test]
    fn a_wish_does_not_move_what_is_on_a_list_at_simkl() {
        let app = Try::new("wish", &[Service::Simkl]);
        app.answer("POST /sync/", 200, json!({}));
        app.answer("POST /sync/watched", 200, json!([{ "result": true, "list": "completed" }]));
        let film = app.title(Kind::Movie, "tt3").0;
        app.backend.toggle_planned(&film, "tt3");
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(app.heard().len(), 1, "it was only asked");
        app.answer("POST /sync/watched", 200, json!([{ "result": true, "list": "plantowatch" }]));
        app.backend.toggle_planned(&film, "tt3");
        std::thread::sleep(Duration::from_millis(60));
        let heard = app.heard();
        assert!(
            heard[1].0.starts_with("POST /sync/history/remove")
                && heard[1].1 == r#"{"movies":[{"ids":{"imdb":"tt3"}}]}"#,
            "{heard:?}"
        );
    }

    #[test]
    fn simkl_brings_anime_with_its_parts() {
        let app = Try::new("simkl", &[Service::Simkl]);
        app.answer(
            "GET /sync/activities",
            200,
            json!({ "all": "2026-02-01T00:00:00Z", "movies": { "rated_at": null } }),
        );
        app.answer("GET /sync/all-items", 200, json!({
            "movies": [row("movie", "tt3", "The Sky Film", json!({ "status": "completed", "last_watched_at": DAY }))],
            "anime": [{ "status": "watching", "user_rating": 9, "watched_episodes_count": 2, "last_watched_at": DAY, "anime_type": "tv",
                "show": { "title": "Sky House Second", "ids": { "mal": "2", "imdb": "tt1" } } }],
        }));
        app.answer("GET /", 404, json!({}));
        let brought = bring(&app, Service::Simkl);
        assert_eq!((brought.titles, brought.ratings), (2, 1));
        assert_eq!((app.mark("tt1", 2).seen, app.mark("tt1", 2).score), (2, 90));
        assert_eq!(app.backend.done("tt1"), ["tt1:2:1", "tt1:2:2"].map(str::to_owned).into());
        app.heard();
        // Later only what is new is asked for, and opinions are asked for on their own.
        app.answer(
            "GET /sync/activities",
            200,
            json!({ "all": "2026-02-02T00:00:00Z", "movies": { "rated_at": "2026-02-02T00:00:00Z" } }),
        );
        app.answer("GET /sync/all-items", 200, json!({}));
        app.answer("GET /sync/ratings", 200, json!({ "movies": [row("movie", "tt3", "The Sky Film", json!({ "status": "completed", "user_rating": 6, "user_rated_at": DAY }))] }));
        sync(&app);
        let heard = app.heard();
        assert!(
            heard[1].0.contains("date_from=2026-02-01T00%3A00%3A00Z")
                && heard[2].0.starts_with("GET /sync/ratings?date_from="),
            "{heard:?}"
        );
        assert_eq!(app.backend.marked()["tt3"].halves(), Some(6));
    }

    #[test]
    fn what_plays_is_shown_once_it_settles() {
        let app = Try::new("live", &[Service::Trakt]);
        let now = |progress, is_paused| Now { id: "tt1".into(), episode: Some([1, 2]), progress, is_paused };
        app.backend.show_diaries(now(1.0, false));
        app.backend.show_diaries(now(12.345, true));
        app.backend.show_diaries(Now { id: "mal:4".into(), ..now(50.0, false) });
        std::thread::sleep(Duration::from_millis(150));
        let heard = app.heard();
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0].0, "POST /scrobble/pause");
        assert_eq!(
            serde_json::from_str::<Value>(&heard[0].1).unwrap(),
            json!({ "show": { "ids": { "imdb": "tt1" } }, "episode": { "season": 1, "number": 2 }, "progress": 12.35 })
        );
    }

    #[test]
    fn a_sign_in_that_runs_out_is_renewed_once() {
        let app = Try::new("renew", &[Service::Trakt]);
        app.run_out(Service::Trakt);
        app.answer(
            "POST /oauth/token",
            200,
            json!({ "access_token": "newer", "refresh_token": "again", "expires_in": 86400 }),
        );
        app.answer("POST /sync/", 201, json!({}));
        app.backend.tell_unseen(Kind::Movie, "tt3", &["tt3"]);
        app.heard();
        app.backend.tell_unseen(Kind::Movie, "tt3", &["tt3"]);
        assert_eq!(app.heard().iter().filter(|(question, _)| question.contains("oauth")).count(), 0);
        assert_eq!(app.backend.link(Service::Trakt).unwrap().access_token, "newer");
        app.run_out(Service::Trakt);
        app.answer("POST /oauth/token", 401, json!({}));
        app.backend.tell_unseen(Kind::Movie, "tt3", &["tt3"]);
        app.heard();
        assert!(app.backend.accounts().iter().any(|account| account.service == Service::Trakt && account.is_over));
        assert_eq!(app.backend.book.open_page().diary.len(), 1, "it waits for the next sign-in");
        assert_eq!(Anime::default().id_at(Service::Trakt), None);
    }

    #[test]
    fn episodes_are_known_by_their_video() {
        assert_eq!(place_of("tt1", "tt1:2:13"), Some([2, 13]));
        assert_eq!([place_of("tt1", "tt1"), place_of("tt1", "tt11:2:1"), place_of("tt1", "kitsu:4:5")], [None; 3]);
    }
}
