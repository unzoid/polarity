//! Whole lists: what is here and not at an account, sent there if the user wants that, and what somebody took
//! off a list there while it is still here.
//!
//! Neither happens by itself. Nothing at an account is changed or taken off by sending, only what is missing
//! there is added.

use crate::accounts::Service;
use crate::backend::Backend;
use crate::diary::{Entry, News, Page, Pages, Place, is_imdb};
use crate::lists::Listed;
use crate::marks::{Anime, Change, Mark, Part, Set, Status, Waiting};
use crate::say;
use crate::seen::{is_diary, place_of};
use crate::sync::{AT_ONCE, now};
use crate::title::Kind;
use futures::StreamExt as _;
use polar_library::Progress;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, PoisonError};

/// Something that is here, and was at an account the last time.
#[derive(Clone, Debug, PartialEq)]
pub struct Gone {
    /// As one says it, such as `The Sky House, season 2`.
    pub name: String,
    id: String,
    what: What,
}

#[derive(Clone, Debug, PartialEq)]
enum What {
    /// All that is said of an anime.
    Mark(Anime),
    /// The opinion on all of it, or on a season.
    Score(Option<u32>),
    /// That somebody wants to see it.
    Wish,
}

/// What an account would hear.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Missing {
    /// How many titles it does not know from this user.
    pub titles: usize,
    /// How many it knows less of.
    pub more: usize,
    marks: Vec<Waiting>,
    diary: Vec<Entry>,
}

impl Missing {
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty() && self.diary.is_empty()
    }

    pub fn messages(&self) -> usize {
        self.marks.len() + self.diary.len()
    }

    fn count(&mut self, is_new: bool) {
        *if is_new { &mut self.titles } else { &mut self.more } += 1;
    }
}

/// What an anime is called among the names of what is at an account.
pub(crate) fn name_of(service: Service, anime: &Anime) -> Option<String> {
    anime.id_at(service).map(there_name)
}

pub(crate) fn there_name(id: u32) -> String {
    id.to_string()
}

fn wish_name(id: &str) -> String {
    format!("wish {id}")
}

fn score_name(id: &str, season: Option<u32>) -> String {
    season.map_or_else(|| format!("score {id}"), |season| format!("score {id} {season}"))
}

/// The names of what is in a diary and can be taken out of it.
pub(crate) fn names_in(pages: &Pages) -> BTreeSet<String> {
    pages
        .titles
        .iter()
        .flat_map(|(id, page)| {
            let scores = page.scores.keys().map(|season| score_name(id, *season));
            scores.chain(page.wanted.map(|_| wish_name(id)))
        })
        .collect()
}

/// What `there` lacks of what is known here. Whatever it says stays as it is.
fn lacking(there: Option<&Mark>, here: &Mark) -> Set {
    let Some(there) = there else {
        let status = here.status.unwrap_or(Status::Watching);
        return Set { status: Some(status), ..Set::between(&Mark::default(), here) };
    };
    let mut set = Set {
        score: (there.score == 0 && here.score > 0).then_some(here.score),
        notes: (there.notes.is_empty() && !here.notes.is_empty()).then(|| here.notes.clone()),
        ..Set::default()
    };
    let is_going = matches!(there.status, None | Some(Status::Watching | Status::Planned));
    if is_going && here.seen > there.seen && matches!(here.status, Some(Status::Watching | Status::Completed)) {
        set.seen = Some(here.seen);
        set.status = here.status.filter(|status| there.status != Some(*status));
        set.started = here.started.filter(|_| there.started.is_none());
        set.finished = here.finished.filter(|_| there.finished.is_none());
    }
    set
}

impl Backend {
    /// All that was seen to its end, by title.
    fn all_done(&self) -> BTreeMap<String, Vec<Progress>> {
        let watched = self.core.settings().watched_fraction();
        let mut done: BTreeMap<String, Vec<Progress>> = BTreeMap::new();
        let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
        let all = store.data.space().into_iter().flat_map(|space| space.progress.values());
        for progress in all.filter(|progress| progress.finished(watched)) {
            done.entry(progress.meta_id.clone()).or_default().push(progress.clone());
        }
        done
    }

    /// What an account does not know yet of what is here.
    pub async fn missing_at(self: Arc<Self>, service: Service) -> Result<Missing, String> {
        let _one = self.syncing.lock().await;
        let again = || say!("Sign in to {} again.", service.display_name());
        if is_diary(service) {
            let diary = self.diaries().await.into_iter().find(|diary| diary.service == service).ok_or_else(again)?;
            let pages = diary.read(&serde_json::Value::Null).await.map_err(|problem| self.excuse(service, problem))?;
            Ok(self.missing_in(service, &pages.unwrap_or_default()).await)
        } else {
            let lists = self.sign_ins().await.into_iter().find(|lists| lists.service == service).ok_or_else(again)?;
            let there = lists.all().await.map_err(|problem| self.excuse(service, problem))?;
            Ok(self.missing_on(service, &there).await)
        }
    }

    /// All marks of anime, also of those that were only watched or put on the list.
    async fn anime_here(self: &Arc<Self>) -> Vec<(String, Mark)> {
        let marked = self.marked();
        let mut here: Vec<_> =
            marked.iter().flat_map(|(id, title)| title.marks.iter().map(|mark| (id.clone(), mark.clone()))).collect();
        let done = self.all_done();
        let mut others: BTreeMap<String, Kind> = BTreeMap::new();
        let known = done
            .values()
            .filter_map(|done| done.first())
            .map(|progress| (progress.meta_id.clone(), progress.ty.clone()));
        for (id, kind) in known.chain(self.core.library().into_iter().map(|item| (item.id, item.ty))) {
            if !marked.contains_key(&id) && crate::files::path_of(&id).is_none() {
                others.insert(id, if kind == "movie" { Kind::Movie } else { Kind::Series });
            }
        }
        let asking = others.into_iter().map(|(id, kind)| {
            let backend = self.clone();
            async move {
                if !backend.core.anime_show_info(&id).await.is_anime {
                    return Vec::new();
                }
                let parts = backend.clone().parts(kind, id.clone()).await;
                let mut marks: Vec<_> =
                    parts.iter().map(|part| backend.mark_of(&id, part)).filter(|mark| mark.status.is_some()).collect();
                if let Some(first) = parts.first().filter(|_| marks.is_empty() && backend.is_kept(&id)) {
                    marks.push(Mark { status: Some(Status::Planned), ..backend.mark_of(&id, first) });
                }
                marks.into_iter().map(|mark| (id.clone(), mark)).collect()
            }
        });
        let found: Vec<Vec<_>> = futures::stream::iter(asking).buffer_unordered(AT_ONCE).collect().await;
        here.extend(found.into_iter().flatten());
        here
    }

    async fn missing_on(self: &Arc<Self>, service: Service, there: &[Listed]) -> Missing {
        let mut by_id: HashMap<u32, &Mark> = HashMap::with_capacity(there.len());
        for entry in there {
            if let Some(id) = entry.mark.anime.id_at(service) {
                by_id.entry(id).or_insert(&entry.mark);
            }
        }
        let mut missing = Missing::default();
        for (title, here) in self.anime_here().await {
            let Some(anime) = here.anime.id_at(service) else { continue };
            // Notes alone are no reason to put something on a list.
            if here.status.is_none() && here.score == 0 {
                continue;
            }
            let there = by_id.get(&anime).copied();
            let set = lacking(there, &here);
            if !set.is_empty() {
                missing.count(there.is_none());
                missing.marks.push(Waiting { service, anime, title, change: Change::Set(set) });
            }
        }
        missing
    }

    async fn missing_in(self: &Arc<Self>, service: Service, there: &Pages) -> Missing {
        let mut missing = Missing::default();
        let (marked, mut done) = (self.marked(), self.all_done());
        let kept: BTreeMap<_, _> = self.core.library().into_iter().map(|item| (item.id, item.ty)).collect();
        let mut kinds: BTreeMap<String, bool> = kept.iter().map(|(id, kind)| (id.clone(), kind == "movie")).collect();
        kinds.extend(marked.iter().map(|(id, title)| (id.clone(), title.kind == Kind::Movie)));
        kinds.extend(done.iter().filter_map(|(id, all)| Some((id.clone(), all.first()?.ty == "movie"))));
        let mut by_anilist: HashMap<u32, usize> = HashMap::with_capacity(there.anime.len());
        let mut by_mal: HashMap<u32, usize> = HashMap::with_capacity(there.anime.len());
        let mut empty_anime: Option<usize> = None;
        for (index, entry) in there.anime.iter().enumerate() {
            let anime = entry.mark.anime;
            if let Some(id) = anime.anilist {
                by_anilist.entry(id).or_insert(index);
            }
            if let Some(id) = anime.mal {
                by_mal.entry(id).or_insert(index);
            }
            if anime.anilist.is_none() && anime.mal.is_none() {
                empty_anime.get_or_insert(index);
            }
        }
        // Simkl counts the episodes of an anime, and does not say which they were.
        let listed = |part: &Part| -> Option<&Mark> {
            let anime = part.anime;
            let first = match (anime.anilist, anime.mal) {
                (None, None) => empty_anime,
                (anilist, mal) => {
                    [anilist.and_then(|id| by_anilist.get(&id).copied()), mal.and_then(|id| by_mal.get(&id).copied())]
                        .into_iter()
                        .flatten()
                        .min()
                }
            };
            first.map(|index| &there.anime[index].mark)
        };
        let nothing = Page::default();
        for (id, is_film) in kinds {
            if !is_imdb(&id) {
                continue;
            }
            let page = there.titles.get(&id);
            let known = page.unwrap_or(&nothing);
            let is_anime = service == Service::Simkl && self.core.anime_show_info(&id).await.is_anime;
            let parts = if is_anime {
                self.clone().parts(if is_film { Kind::Movie } else { Kind::Series }, id.clone()).await
            } else {
                Vec::new()
            };
            let is_counted = |video: &str| {
                parts.iter().any(|part| {
                    let own = part.episodes.iter().find(|episode| episode.video == video);
                    own.zip(listed(part))
                        .is_some_and(|(own, mark)| own.own <= mark.seen || mark.status == Some(Status::Completed))
                })
            };
            let is_new = page.is_none() && !parts.iter().any(|part| listed(part).is_some());
            let before = missing.diary.len();
            let mut say = |news| missing.diary.push(Entry { service, id: id.clone(), is_film, news });

            let done = done.remove(&id).unwrap_or_default();
            let place = |progress: &Progress| -> Option<Place> {
                if is_film {
                    return Some([0, 0]);
                }
                place_of(&id, &progress.video_id).or_else(|| Some([progress.season?, progress.episode?]))
            };
            let past: Vec<_> = done
                .iter()
                .filter(|progress| !is_counted(&progress.video_id))
                .filter_map(|progress| Some((place(progress)?, progress.updated_at)))
                .filter(|(place, _)| !known.seen.contains_key(place))
                .collect();
            if !past.is_empty() {
                say(News::Past(past));
            }
            for mark in marked.get(&id).map_or(&[][..], |title| &title.marks) {
                let Some(score) = mark.halves() else { continue };
                let is_said = known.scores.contains_key(&mark.season)
                    || parts
                        .iter()
                        .filter(|part| part.anime.is_same(&mark.anime))
                        .any(|part| listed(part).is_some_and(|there| there.score > 0));
                if !is_said {
                    say(News::Score { score, season: mark.season, anime: mark.anime });
                }
            }
            // Whoever has begun with it is past wanting it, and a title is on one list only at Simkl.
            if kept.contains_key(&id)
                && done.is_empty()
                && known.wanted.is_none()
                && known.seen.is_empty()
                && (is_new || service != Service::Simkl)
            {
                say(News::Wanted(true));
            }
            if missing.diary.len() > before {
                missing.count(is_new);
            }
        }
        missing
    }

    /// Sends an account what it does not know yet. It hears it one by one, and the rest the next time if the
    /// app is closed meanwhile.
    pub fn send_missing(self: &Arc<Self>, missing: Missing) {
        {
            let mut book = self.book.open_page();
            missing.marks.into_iter().for_each(|waiting| book.wait(waiting));
            missing.diary.into_iter().for_each(|entry| book.note(entry));
        }
        self.write_marks();
        self.speak_soon();
    }

    /// Writes down what is at an account now. Gives back what was there the last time and is still here.
    pub(crate) fn is_there(&self, service: Service, there: BTreeSet<String>) -> Vec<Gone> {
        let mut out = Vec::new();
        let mut wishes = Vec::new();
        {
            let mut book = self.book.open_page();
            let Some(before) = book.there.insert(service.as_str().to_owned(), there.clone()) else {
                return out;
            };
            for name in before.difference(&there) {
                let mut words = name.split(' ');
                match (words.next(), words.next(), words.next(), words.next()) {
                    (Some(number), None, _, _) => {
                        let Ok(number) = number.parse() else { continue };
                        let number = Some(number);
                        let is_it = |mark: &&Mark| mark.anime.id_at(service) == number;
                        let Some((id, title, mark)) = book
                            .titles
                            .iter()
                            .find_map(|(id, title)| Some((id, title, title.marks.iter().find(is_it)?)))
                        else {
                            continue;
                        };
                        if book.is_waiting(&mark.anime) {
                            continue;
                        }
                        let label = match mark.season.filter(|_| title.marks.len() > 1) {
                            Some(0) => say!("{}, specials", title.name),
                            Some(season) => say!("{}, season {season}", title.name; season = season),
                            None => title.name.clone(),
                        };
                        out.push(Gone { name: label, id: id.clone(), what: What::Mark(mark.anime) });
                    }
                    (Some("score"), Some(id), season_word, _) => {
                        if book.diary.iter().any(|entry| entry.service == service && entry.id == id) {
                            continue;
                        }
                        let season = season_word.and_then(|season| season.parse().ok());
                        let Some(title) = book.titles.get(id) else { continue };
                        if !title.marks.iter().any(|mark| {
                            mark.score > 0 && (mark.season == season || season.is_none() && title.marks.len() == 1)
                        }) {
                            continue;
                        }
                        out.push(Gone {
                            name: say!("the rating of {}", title.name),
                            id: id.to_owned(),
                            what: What::Score(season),
                        });
                    }
                    (Some(_), Some(id), _, _)
                        if !book.diary.iter().any(|entry| entry.service == service && entry.id == id) =>
                    {
                        wishes.push(id.to_owned());
                    }
                    _ => {}
                }
            }
        }
        if !wishes.is_empty() {
            // It leaves the list there by itself once it was seen.
            let library = self.core.library();
            for id in wishes {
                if let Some(item) = library.iter().find(|item| item.id == id)
                    && self.done(&id).is_empty()
                {
                    out.push(Gone { name: item.name.clone(), id, what: What::Wish });
                }
            }
        }
        out
    }

    /// Something was put on a list at an account, or taken off it, by this app.
    pub(crate) fn is_there_now(&self, service: Service, name: &str, is_there: bool) {
        // Before its whole list was read once, nobody knows what is on it.
        if let Some(there) = self.book.open_page().there.get_mut(service.as_str()) {
            if is_there {
                there.insert(name.to_owned())
            } else {
                there.remove(name)
            };
        }
    }

    /// The same for what a diary was told.
    pub(crate) fn is_heard_of(&self, entry: &Entry) {
        match &entry.news {
            // Simkl has its anime elsewhere.
            News::Score { anime, .. } if entry.service == Service::Simkl && anime.is_any() => {}
            News::Score { score, season, .. } => {
                self.is_there_now(entry.service, &score_name(&entry.id, *season), *score > 0)
            }
            News::Wanted(is_wanted) => self.is_there_now(entry.service, &wish_name(&entry.id), *is_wanted),
            _ => {}
        }
    }

    /// Takes off here what somebody took off at an account. What was watched stays in the history.
    pub fn let_go(&self, gone: &[Gone]) {
        let mut unwanted = Vec::new();
        {
            let mut book = self.book.open_page();
            for Gone { id, what, .. } in gone {
                if *what == What::Wish {
                    unwanted.push(id.as_str());
                }
                let Some(title) = book.titles.get(id).cloned() else { continue };
                let nothing = |mark: &Mark| Mark {
                    anime: mark.anime,
                    season: mark.season,
                    total: mark.total,
                    at: now(),
                    ..Mark::default()
                };
                match what {
                    What::Mark(anime) => {
                        let Some(mark) = title.mark(anime) else { continue };
                        book.put(id, title.clone(), nothing(mark));
                        if !book.titles.get(id).and_then(|title| title.status()).is_some_and(Status::is_wanted) {
                            unwanted.push(id);
                        }
                    }
                    What::Score(season) => {
                        let own = title
                            .marks
                            .iter()
                            .filter(|mark| mark.season == *season || season.is_none() && title.marks.len() == 1);
                        for mark in own {
                            book.put(id, title.clone(), Mark { score: 0, at: now(), ..mark.clone() });
                        }
                    }
                    What::Wish => {}
                }
            }
        }
        let result = self.core.persist_now_if(|data| {
            let space = data.space_mut();
            let items: Vec<_> = unwanted.iter().filter_map(|id| space.library.get(*id).cloned()).collect();
            let is_any = !items.is_empty();
            items.into_iter().for_each(|item| {
                space.library_toggle(item, now());
            });
            is_any
        });
        if let Err(error) = result {
            tracing::error!("the list was not saved: {error}");
        }
        self.write_marks();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::Wish;
    use crate::sync::tests::Try;
    use serde_json::{Value, json};

    fn at_mal(id: u32, status: &str, score: u8, seen: u32) -> Value {
        json!({ "node": { "id": id, "title": "Sora", "num_episodes": 3, "media_type": if id == 3 { "movie" } else { "tv" }, "nsfw": "white" },
            "list_status": { "status": status, "score": score, "num_episodes_watched": seen, "updated_at": "2026-02-01T10:00:00+00:00" } })
    }

    fn list(app: &Try, entries: Value) {
        app.answer("GET /users/@me/animelist", 200, json!({ "paging": {}, "data": entries }));
    }

    #[test]
    fn a_list_only_gets_what_it_lacks() {
        let there = |status, score, seen| Mark { status: Some(status), score, seen, ..Mark::default() };
        let here = Mark { notes: "Rain".into(), ..there(Status::Completed, 80, 12) };
        let all = lacking(None, &here);
        assert_eq!(
            (all.status, all.score, all.seen, all.notes.as_deref()),
            (Some(Status::Completed), Some(80), Some(12), Some("Rain"))
        );
        let some = lacking(Some(&there(Status::Watching, 60, 3)), &here);
        assert_eq!(
            (some.status, some.score, some.seen),
            (Some(Status::Completed), None, Some(12)),
            "their opinion stays"
        );
        let dropped = lacking(Some(&Mark { notes: "Boring".into(), ..there(Status::Dropped, 20, 3) }), &here);
        assert!(dropped.is_empty(), "so does what somebody dropped there");
        assert!(lacking(Some(&here), &here).is_empty());
    }

    #[test]
    fn a_whole_list_is_sent_once_somebody_says_so() {
        let app = Try::new("send", &[Service::Mal]);
        let (show, parts) = app.title(Kind::Series, "tt1");
        app.alone(|| {
            app.backend.rate(&show, "tt1", &parts[0], Wish::Status(Some(Status::Completed)));
            app.backend.rate(&show, "tt1", &parts[0], Wish::Notes(" The rain ".into()));
            app.backend.rate(&show, "tt1", &parts[1], Wish::Score(70));
        });
        let film = app.title(Kind::Movie, "tt3").0;
        // Only put on the list, without a mark.
        app.backend.toggle_kept(&film, "tt3");
        list(&app, json!([at_mal(2, "watching", 0, 0)]));
        app.answer("PATCH /anime/", 200, json!({}));
        app.answer(
            "GET /anime/2?",
            200,
            json!({ "id": 2, "num_episodes": 3, "my_list_status": { "status": "watching", "score": 0 } }),
        );
        let missing = app.backend.runtime.block_on(app.backend.clone().missing_at(Service::Mal)).unwrap();
        assert_eq!((missing.titles, missing.more, missing.messages()), (2, 1, 3));
        assert!(app.heard().iter().all(|(question, _)| question.starts_with("GET")), "it was only asked so far");
        app.backend.send_missing(missing);
        let mut told: Vec<_> = app.heard().into_iter().filter(|(question, _)| question.starts_with("PATCH")).collect();
        told.sort();
        assert_eq!(told.len(), 3);
        assert!(
            told[0].1.starts_with("status=completed&is_rewatching=false&num_watched_episodes=2")
                && told[0].1.ends_with("comments=The+rain"),
            "{told:?}"
        );
        assert_eq!(told[1].1, "score=7");
        assert_eq!(told[2].1, "status=plan_to_watch&is_rewatching=false");
    }

    #[test]
    fn a_diary_gets_what_it_lacks() {
        let app = Try::new("send-diary", &[Service::Trakt]);
        let (show, parts) = app.title(Kind::Series, "tt1");
        let (film, of_film) = app.title(Kind::Movie, "tt3");
        app.alone(|| {
            app.backend.rate(&show, "tt1", &parts[1], Wish::Seen(2));
            app.backend.rate(&film, "tt3", &of_film[0], Wish::Score(80));
        });
        app.answer("GET /sync/", 200, json!([]));
        app.answer("GET /sync/last_activities", 200, json!({ "all": "a" }));
        let seen = json!([{ "show": { "title": "Sky", "ids": { "imdb": "tt1" } }, "seasons": [{ "number": 2, "episodes": [{ "number": 1, "last_watched_at": "2026-01-05T10:00:00Z" }] }] }]);
        app.answer("GET /sync/watched/shows?extended=progress&page=1", 200, seen);
        app.answer("POST /sync/", 201, json!({}));
        let missing = app.backend.runtime.block_on(app.backend.clone().missing_at(Service::Trakt)).unwrap();
        assert_eq!((missing.titles, missing.more), (1, 1));
        app.heard();
        app.backend.send_missing(missing);
        let told = app.heard();
        assert_eq!(
            told.iter().map(|(question, _)| question.as_str()).collect::<Vec<_>>(),
            ["POST /sync/history", "POST /sync/history", "POST /sync/ratings"]
        );
        let episodes: Value = serde_json::from_str(&told[0].1).unwrap();
        let episodes = &episodes["shows"][0]["seasons"][0]["episodes"];
        assert_eq!(
            (episodes.as_array().unwrap().len(), &episodes[0]["number"]),
            (1, &json!(2)),
            "it knew the first one"
        );
        assert!(episodes[0]["watched_at"].is_string() && told[2].1.contains("\"rating\":8"));
    }

    #[test]
    fn what_was_taken_off_there_goes_here_if_somebody_wants_that() {
        let app = Try::new("gone", &[Service::Mal]);
        let bring = || app.backend.runtime.block_on(app.backend.clone().bring_list(Service::Mal)).unwrap().gone;
        list(
            &app,
            json!([at_mal(1, "completed", 9, 2), at_mal(2, "watching", 0, 1), at_mal(3, "plan_to_watch", 0, 0)]),
        );
        assert_eq!(bring(), []);
        list(&app, json!([at_mal(1, "completed", 9, 2)]));
        let gone = bring();
        let names: Vec<_> = gone.iter().map(|gone| gone.name.as_str()).collect();
        assert_eq!(names, ["The Sky House, season 2", "The Sky Film"]);
        assert_eq!(app.backend.marked().len(), 2, "nothing goes by itself");
        assert_eq!(bring(), [], "nobody is asked twice");
        app.heard();
        app.backend.let_go(&gone);
        let marked = app.backend.marked();
        assert_eq!((marked.len(), marked["tt1"].marks.len()), (1, 1));
        assert_eq!((app.backend.is_kept("tt1"), app.backend.is_kept("tt3")), (false, false));
        assert!(app.backend.done("tt1").contains("tt1:2:1"), "it was seen all the same");
        assert_eq!(app.heard(), [], "and no account hears of it");
    }

    #[test]
    fn a_wish_that_came_true_is_not_gone() {
        let app = Try::new("true", &[Service::Trakt]);
        let row =
            |id: &str| json!({ "movie": { "title": id, "ids": { "imdb": id } }, "listed_at": "2026-01-05T10:00:00Z" });
        let wishes = |state: &str, all: Value| {
            app.answer("GET /sync/", 200, json!([]));
            app.answer("GET /sync/last_activities", 200, json!({ "all": state }));
            app.answer("GET /sync/watchlist/movies?page=1", 200, all);
            app.backend.runtime.block_on(app.backend.clone().bring_list(Service::Trakt)).unwrap().gone
        };
        assert_eq!(wishes("a", json!([row("tt3"), row("tt4"), row("tt5")])), []);
        app.backend.tell_seen(&app.title(Kind::Movie, "tt3").0, "tt3", vec!["tt3".into()]);
        app.heard();
        app.backend.mark(&app.title(Kind::Movie, "tt3").0, "tt3", None, true);
        app.heard();
        let gone = wishes("b", json!([row("tt5")]));
        assert_eq!(
            gone.iter().map(|gone| gone.id.as_str()).collect::<Vec<_>>(),
            ["tt4"],
            "a film that was seen leaves the list by itself"
        );
    }
}
