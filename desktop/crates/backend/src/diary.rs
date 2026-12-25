//! What Trakt and Simkl keep for whoever is signed in there: which films and episodes were seen on which day,
//! what the user thinks of titles, and what they still want to see.

use crate::lists::{
    ApiError, GraphqlError, Listed, Problem, Services, api_error_from, ask, ask_typed, ask_typed_array, de_null_vec,
};
use crate::marks::{Anime, Mark, Status};
use chrono::{DateTime, SecondsFormat};
use polar_app::trackers::TrackerService as Service;
use reqwest::{Method, RequestBuilder};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// Trakt gives a list in pages, of this many titles or fewer.
const PAGE: u32 = 250;
const MOST_PAGES: u32 = 200;

/// The season and the number of an episode.
pub type Place = [u32; 2];

/// What a diary has yet to hear about a title.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub service: Service,
    /// What IMDb calls it.
    pub id: String,
    pub is_film: bool,
    pub news: News,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum News {
    /// Seen to its end at a moment, in milliseconds since 1970. A film has no episodes.
    Seen {
        episodes: Vec<Place>,
        at: u64,
    },
    Unseen {
        episodes: Vec<Place>,
    },
    /// Seen long ago, each at its own moment. A film has the place 0, 0.
    Past(Vec<(Place, u64)>),
    /// From 1 to 10, and 0 for none any more. `season` is there if it is not about all of the show.
    Score {
        score: u8,
        season: Option<u32>,
        anime: Anime,
    },
    /// Somebody wants to see it, or not any more.
    Wanted(bool),
}

/// How far somebody is with what plays now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Now {
    pub id: String,
    /// Nothing for a film.
    pub episode: Option<Place>,
    /// From 0 to 100.
    pub progress: f64,
    pub is_paused: bool,
}

/// All a diary says about one title.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Page {
    pub is_film: bool,
    pub name: String,
    /// With the moment each was seen last. A film has the place 0, 0.
    pub seen: HashMap<Place, u64>,
    /// By season, or for all of it. From 1 to 10, with the moment it was said.
    pub scores: HashMap<Option<u32>, (u8, u64)>,
    /// Since when somebody wants to see it.
    pub wanted: Option<u64>,
}

/// What came from a diary.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Pages {
    /// By what IMDb calls the titles.
    pub titles: HashMap<String, Page>,
    /// Simkl keeps anime apart from shows, as other services do.
    pub anime: Vec<Listed>,
    /// What to look at the next time, so that only what is new comes.
    pub last: Value,
}

/// One service, as whoever is signed in sees it.
pub(crate) struct Diary {
    pub http: reqwest::Client,
    pub service: Service,
    pub services: Services,
    /// What the service calls this app.
    pub app: String,
    pub token: String,
}

impl Diary {
    fn at(&self, method: Method, path: &str) -> RequestBuilder {
        let request = match self.service {
            Service::Simkl => {
                let about = [
                    ("client_id", self.app.as_str()),
                    ("app-name", "polarity"),
                    ("app-version", crate::channel::VERSION),
                ];
                self.http.request(method, format!("{}{path}", self.services.simkl)).query(&about)
            }
            _ => {
                let request = self.http.request(method, format!("{}{path}", self.services.trakt));
                request.header("trakt-api-version", "2").header("trakt-api-key", &self.app)
            }
        };
        request.bearer_auth(&self.token)
    }

    async fn get(&self, path: &str) -> Result<Value, Problem> {
        ask(self.service, self.services.pace, || self.at(Method::GET, path)).await
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value, Problem> {
        ask(self.service, self.services.pace, || self.at(Method::POST, path).json(body)).await
    }

    /// Tells it what is new. `is_known` says that its whole list was brought here once.
    pub async fn tell(&self, entry: &Entry, is_known: bool) -> Result<(), Problem> {
        if self.service == Service::Simkl && matches!(entry.news, News::Wanted(_)) && !is_known {
            // Whatever is on another list there stays on it.
            let ids = json!([{ "ids": { "imdb": entry.id } }]);
            let there = self.post("/sync/watched", &ids).await?;
            let list = there.pointer("/0/list").and_then(Value::as_str);
            if list != if entry.news == News::Wanted(true) { None } else { Some("plantowatch") } {
                return Ok(());
            }
        }
        let (path, body) = said(self.service, entry);
        self.post(path, &body).await.map(|_| ())
    }

    /// Says what plays, or where it stopped. Nobody waits for the answer.
    pub async fn show(&self, now: &Now) {
        let ids = json!({ "ids": { "imdb": now.id } });
        let mut body = match now.episode {
            Some([season, number]) => json!({ "show": ids, "episode": { "season": season, "number": number } }),
            None => json!({ "movie": ids }),
        };
        body["progress"] = json!((now.progress.clamp(0.0, 100.0) * 100.0).round() / 100.0);
        let path = if now.is_paused { "/scrobble/pause" } else { "/scrobble/start" };
        // By the time a second try got there it would be about something else.
        self.at(Method::POST, path).json(&body).send().await.ok();
    }

    /// What is new since `last`, or everything if that is nothing. `None` if nothing is.
    pub async fn read(&self, last: &Value) -> Result<Option<Pages>, Problem> {
        let now = match self.service {
            Service::Simkl => self.get("/sync/activities").await?,
            _ => self.get("/sync/last_activities").await?,
        };
        let newest = now["all"].as_str().ok_or(Problem::Silent)?;
        if last["all"].as_str() == Some(newest) {
            return Ok(None);
        }
        let mut pages = match self.service {
            Service::Simkl => self.read_simkl(last, &now).await?,
            _ => self.read_trakt(last, &now).await?,
        };
        pages.last = now;
        Ok(Some(pages))
    }

    async fn read_simkl(&self, last: &Value, now: &Value) -> Result<Pages, Problem> {
        const ALL: &str = "/sync/all-items?extended=full&episode_watched_at=yes&include_all_episodes=original";
        let path = match last["all"].as_str() {
            // Exactly as it was said the last time.
            Some(last) => format!("{ALL}&date_from={}", escaped(last)),
            None => ALL.to_owned(),
        };
        let mut pages = Pages::default();
        let items: SimklResponse = ask_typed(self.service, self.services.pace, || self.at(Method::GET, &path)).await?;
        pages.add_simkl(items);
        // Titles where only the opinion changed are not among those.
        if let Some(at) = last["all"].as_str().filter(|_| RATED.iter().any(|at| last.pointer(at) != now.pointer(at))) {
            let rated_path = format!("/sync/ratings?date_from={}", escaped(at));
            let ratings: SimklResponse =
                ask_typed(self.service, self.services.pace, || self.at(Method::GET, &rated_path)).await?;
            pages.add_simkl(ratings);
        }
        Ok(pages)
    }

    async fn read_trakt(&self, last: &Value, now: &Value) -> Result<Pages, Problem> {
        let mut pages = Pages::default();
        for (path, changes, take) in TRAKT {
            // A list where nothing changed is not asked for.
            if changes
                .iter()
                .all(|change| last.pointer(change).is_some() && last.pointer(change) == now.pointer(change))
            {
                continue;
            }
            let sign = if path.contains('?') { '&' } else { '?' };
            for page in 1..=MOST_PAGES {
                let page_path = format!("{path}{sign}page={page}&limit={PAGE}");
                let rows: Vec<TraktRow> =
                    ask_typed_array(self.service, self.services.pace, || self.at(Method::GET, &page_path)).await?;
                // It can give fewer than it was asked for, so only an empty page is the end.
                if rows.is_empty() {
                    break;
                }
                for row in rows {
                    take(&mut pages, row);
                }
                tokio::time::sleep(self.services.pace / 2).await;
            }
        }
        Ok(pages)
    }
}

/// Where Simkl says when an opinion changed.
const RATED: [&str; 3] = ["/movies/rated_at", "/tv_shows/rated_at", "/anime/rated_at"];

/// A list at Trakt, what tells that it changed, and how a row of it is read.
type List = (&'static str, &'static [&'static str], fn(&mut Pages, TraktRow) -> Option<()>);

const TRAKT: [List; 7] = [
    ("/sync/watched/movies", &["/movies/watched_at"], |pages, row| {
        let page = pages.of_media(row.movie, true)?;
        page.seen.insert([0, 0], moment_str(row.last_watched_at.as_deref()));
        Some(())
    }),
    ("/sync/watched/shows?extended=progress", &["/episodes/watched_at"], |pages, row| {
        let page = pages.of_media(row.show, false)?;
        extend_episodes(&mut page.seen, row.seasons, |episode| episode.last_watched_at.as_deref());
        Some(())
    }),
    ("/sync/ratings/movies", &["/movies/rated_at"], |pages, row| {
        pages.of_media(row.movie, true)?.rate_value(None, row.rating, row.rated_at.as_deref())
    }),
    ("/sync/ratings/shows", &["/shows/rated_at"], |pages, row| {
        pages.of_media(row.show, false)?.rate_value(None, row.rating, row.rated_at.as_deref())
    }),
    ("/sync/ratings/seasons", &["/seasons/rated_at"], |pages, row| {
        let season = row.season.and_then(|season| season.number)?;
        pages.of_media(row.show, false)?.rate_value(Some(season), row.rating, row.rated_at.as_deref())
    }),
    ("/sync/watchlist/movies", &["/movies/watchlisted_at", "/watchlist/updated_at"], |pages, row| {
        pages.of_media(row.movie, true)?.wanted = Some(moment_str(row.listed_at.as_deref()));
        Some(())
    }),
    ("/sync/watchlist/shows", &["/shows/watchlisted_at", "/watchlist/updated_at"], |pages, row| {
        pages.of_media(row.show, false)?.wanted = Some(moment_str(row.listed_at.as_deref()));
        Some(())
    }),
];

#[derive(Default, Deserialize)]
struct SimklResponse {
    #[serde(default, deserialize_with = "de_null_vec")]
    movies: Vec<SimklRow>,
    #[serde(default, deserialize_with = "de_null_vec")]
    shows: Vec<SimklRow>,
    #[serde(default, deserialize_with = "de_null_vec")]
    anime: Vec<SimklAnimeRow>,
    #[serde(default)]
    error: Option<Value>,
    #[serde(default, deserialize_with = "de_null_vec")]
    errors: Vec<GraphqlError>,
}

impl ApiError for SimklResponse {
    fn api_error(&self) -> Option<(&str, bool)> {
        api_error_from(self.error.as_ref(), &self.errors)
    }
}

#[derive(Default, Deserialize)]
struct SimklRow {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    user_rating: Option<u32>,
    #[serde(default)]
    user_rated_at: Option<String>,
    #[serde(default)]
    last_watched_at: Option<String>,
    #[serde(default)]
    added_to_watchlist_at: Option<String>,
    #[serde(default)]
    movie: Option<DiaryMedia>,
    #[serde(default)]
    show: Option<DiaryMedia>,
    #[serde(default, deserialize_with = "de_null_vec")]
    seasons: Vec<DiarySeason>,
}

#[derive(Default, Deserialize)]
struct SimklAnimeRow {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    user_rating: Option<u32>,
    #[serde(default)]
    watched_episodes_count: Option<u32>,
    #[serde(default)]
    total_episodes_count: Option<u32>,
    #[serde(default)]
    last_watched_at: Option<String>,
    #[serde(default)]
    added_to_watchlist_at: Option<String>,
    #[serde(default)]
    user_rated_at: Option<String>,
    #[serde(default)]
    anime_type: Option<String>,
    #[serde(default)]
    show: Option<SimklAnimeShow>,
}

#[derive(Default, Deserialize)]
struct SimklAnimeShow {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    ids: Option<SimklAnimeIds>,
}

#[derive(Default, Deserialize)]
struct SimklAnimeIds {
    #[serde(default, deserialize_with = "de_opt_u32_or_str")]
    anilist: Option<u32>,
    #[serde(default, deserialize_with = "de_opt_u32_or_str")]
    mal: Option<u32>,
}

#[derive(Default, Deserialize)]
struct TraktRow {
    #[serde(default)]
    movie: Option<DiaryMedia>,
    #[serde(default)]
    show: Option<DiaryMedia>,
    #[serde(default)]
    season: Option<TraktSeasonRef>,
    #[serde(default, deserialize_with = "de_null_vec")]
    seasons: Vec<DiarySeason>,
    #[serde(default)]
    last_watched_at: Option<String>,
    #[serde(default)]
    rating: Option<u32>,
    #[serde(default)]
    rated_at: Option<String>,
    #[serde(default)]
    listed_at: Option<String>,
}

#[derive(Default, Deserialize)]
struct TraktSeasonRef {
    #[serde(default)]
    number: Option<u32>,
}

#[derive(Default, Deserialize)]
struct DiaryMedia {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    ids: Option<DiaryIds>,
}

#[derive(Default, Deserialize)]
struct DiaryIds {
    #[serde(default)]
    imdb: Option<String>,
}

#[derive(Default, Deserialize)]
struct DiarySeason {
    #[serde(default)]
    number: Option<u32>,
    #[serde(default, deserialize_with = "de_null_vec")]
    episodes: Vec<DiaryEpisode>,
}

#[derive(Default, Deserialize)]
struct DiaryEpisode {
    #[serde(default)]
    number: Option<u32>,
    #[serde(default)]
    last_watched_at: Option<String>,
    #[serde(default)]
    watched_at: Option<String>,
}

/// Simkl sometimes encodes numeric ids as strings.
fn de_opt_u32_or_str<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumOrStr {
        Num(u64),
        Str(String),
        Null,
    }
    Ok(match Option::<NumOrStr>::deserialize(deserializer)? {
        Some(NumOrStr::Num(n)) => n.try_into().ok(),
        Some(NumOrStr::Str(s)) => s.parse().ok(),
        Some(NumOrStr::Null) | None => None,
    })
}

impl Pages {
    fn of_media(&mut self, media: Option<DiaryMedia>, is_film: bool) -> Option<&mut Page> {
        let media = media?;
        let id = media.ids.and_then(|ids| ids.imdb).filter(|id| is_imdb(id))?;
        let page = self.titles.entry(id).or_default();
        page.is_film = is_film;
        if let Some(name) = media.title {
            page.name = name;
        }
        Some(page)
    }

    fn add_simkl(&mut self, answer: SimklResponse) {
        for (rows, is_film) in [(answer.movies, true), (answer.shows, false)] {
            for row in rows {
                let score = row.user_rating.filter(|score| (1..=10).contains(score));
                let seen = moment_str(row.last_watched_at.as_deref());
                let added = moment_str(row.added_to_watchlist_at.as_deref());
                let media = if is_film { row.movie } else { row.show };
                let Some(page) = self.of_media(media, is_film) else { continue };
                if let Some(score) = score {
                    page.scores.insert(None, (score as u8, moment_str(row.user_rated_at.as_deref())));
                }
                match row.status.as_deref() {
                    Some("completed") if page.is_film => {
                        page.seen.insert([0, 0], seen);
                    }
                    Some("plantowatch") => page.wanted = Some(added),
                    _ => {}
                }
                extend_episodes(&mut page.seen, row.seasons, |episode| episode.watched_at.as_deref());
            }
        }
        self.anime.extend(answer.anime.into_iter().filter_map(simkl_anime));
    }

    /// Adds what Simkl answered (JSON value helper for tests).
    #[cfg(test)]
    fn add(&mut self, answer: &Value) {
        if answer.is_null() {
            return;
        }
        if let Ok(parsed) = serde_json::from_value::<SimklResponse>(answer.clone()) {
            self.add_simkl(parsed);
        }
    }
}

impl Page {
    fn rate_value(&mut self, season: Option<u32>, rating: Option<u32>, rated_at: Option<&str>) -> Option<()> {
        let score = rating.filter(|score| (1..=10).contains(score))?;
        self.scores.insert(season, (score as u8, moment_str(rated_at)));
        Some(())
    }
}

/// Everything the diaries take is found by this.
pub(crate) fn is_imdb(id: &str) -> bool {
    id.strip_prefix("tt").is_some_and(|number| !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit()))
}

fn moment_str(value: Option<&str>) -> u64 {
    let time = value.and_then(|text| DateTime::parse_from_rfc3339(text).ok());
    time.and_then(|time| time.timestamp_millis().try_into().ok()).unwrap_or(0)
}

fn written(at: u64) -> String {
    let time = DateTime::from_timestamp_millis(at.try_into().unwrap_or(i64::MAX)).unwrap_or_default();
    time.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '+' => out.push_str("%2B"),
            ':' => out.push_str("%3A"),
            other => out.push(other),
        }
    }
    out
}

/// Inserts watched episodes directly into `seen` without an intermediate Vec allocation.
fn extend_episodes(
    seen: &mut HashMap<Place, u64>,
    seasons: Vec<DiarySeason>,
    when: impl Fn(&DiaryEpisode) -> Option<&str>,
) {
    for season in seasons {
        let Some(number_of) = season.number else { continue };
        for episode in season.episodes {
            let Some(own) = episode.number else { continue };
            if let Some(at) = when(&episode) {
                seen.insert([number_of, own], moment_str(Some(at)));
            }
        }
    }
}

/// An anime of Simkl as the other lists have it.
fn simkl_anime(row: SimklAnimeRow) -> Option<Listed> {
    let title = row.show?;
    let ids = title.ids.unwrap_or_default();
    let anime = Anime { anilist: ids.anilist, mal: ids.mal };
    let status = match row.status.as_deref()? {
        "completed" => Status::Completed,
        "plantowatch" => Status::Planned,
        "hold" => Status::Paused,
        "dropped" => Status::Dropped,
        _ => Status::Watching,
    };
    let times = [
        moment_str(row.last_watched_at.as_deref()),
        moment_str(row.added_to_watchlist_at.as_deref()),
        moment_str(row.user_rated_at.as_deref()),
    ];
    let mark = Mark {
        anime,
        score: row.user_rating.unwrap_or(0).min(10) as u8 * 10,
        status: Some(status),
        seen: row.watched_episodes_count.unwrap_or(0),
        total: row.total_episodes_count.filter(|total| *total > 0),
        at: times.into_iter().max().unwrap_or(0),
        ..Mark::default()
    };
    let is_film = row.anime_type.as_deref() == Some("movie");
    let name = title.title.unwrap_or_default();
    anime.is_any().then_some(Listed { mark, name, art: None, is_film, lists: Vec::new() })
}

/// Where a message goes, and what it says.
fn said(service: Service, entry: &Entry) -> (&'static str, Value) {
    let is_simkl = service == Service::Simkl;
    let list = if entry.is_film { "movies" } else { "shows" };
    let mut item = json!({ "ids": { "imdb": entry.id } });
    let (path, list) = match &entry.news {
        News::Seen { episodes, at } => {
            if entry.is_film {
                item["watched_at"] = json!(written(*at));
            } else {
                let episodes: Vec<_> = episodes.iter().map(|place| (*place, Some(*at))).collect();
                item["seasons"] = seasons(&episodes);
            }
            ("/sync/history", list)
        }
        News::Past(episodes) => {
            if entry.is_film {
                item["watched_at"] = json!(written(episodes.first().map_or(0, |(_, at)| *at)));
            } else {
                let episodes: Vec<_> = episodes.iter().map(|(place, at)| (*place, Some(*at))).collect();
                item["seasons"] = seasons(&episodes);
            }
            ("/sync/history", list)
        }
        News::Unseen { episodes } => {
            // A show without its episodes named would go away with all that is known of it.
            if !entry.is_film {
                let episodes: Vec<_> = episodes.iter().map(|place| (*place, None)).collect();
                item["seasons"] = seasons(&episodes);
            }
            ("/sync/history/remove", list)
        }
        News::Score { score, season, anime } => {
            let mut list = list;
            if is_simkl && anime.is_any() {
                list = "anime";
                item = json!({ "ids": { "mal": anime.mal, "anilist": anime.anilist } });
                item["ids"].as_object_mut().expect("it was just made").retain(|_, id| !id.is_null());
            }
            let target = match season.filter(|_| !is_simkl) {
                Some(season) => {
                    item["seasons"] = json!([{ "number": season }]);
                    &mut item["seasons"][0]
                }
                None => &mut item,
            };
            if *score > 0 {
                target["rating"] = json!(score);
            }
            (if *score > 0 { "/sync/ratings" } else { "/sync/ratings/remove" }, list)
        }
        News::Wanted(true) if is_simkl => {
            item["to"] = json!("plantowatch");
            ("/sync/add-to-list", list)
        }
        // It only comes to this if nothing of it was seen.
        News::Wanted(false) if is_simkl => ("/sync/history/remove", list),
        News::Wanted(true) => ("/sync/watchlist", list),
        News::Wanted(false) => ("/sync/watchlist/remove", list),
    };
    if is_simkl && item.get("seasons").is_some() {
        // Anime has the seasons here that shows have elsewhere.
        item["use_tvdb_anime_seasons"] = json!(true);
    }
    (path, json!({ list: [item] }))
}

/// Each with the moment it was seen, if that is said.
fn seasons(episodes: &[(Place, Option<u64>)]) -> Value {
    let mut seasons: BTreeMap<u32, Vec<Value>> = BTreeMap::new();
    for ([season, number], at) in episodes {
        let mut episode = json!({ "number": number });
        if let Some(at) = at {
            episode["watched_at"] = json!(written(*at));
        }
        seasons.entry(*season).or_default().push(episode);
    }
    seasons.into_iter().map(|(number, episodes)| json!({ "number": number, "episodes": episodes })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(is_film: bool, news: News) -> Entry {
        Entry { service: Service::Trakt, id: "tt1".into(), is_film, news }
    }

    #[test]
    fn messages_name_what_they_are_about() {
        let at = 1_767_225_600_000;
        let day = "2026-01-01T00:00:00Z";
        assert_eq!(
            said(Service::Trakt, &entry(true, News::Seen { episodes: vec![], at })),
            ("/sync/history", json!({ "movies": [{ "ids": { "imdb": "tt1" }, "watched_at": day }] }))
        );
        let seen = News::Seen { episodes: vec![[1, 2], [2, 1], [1, 3]], at };
        let of = |season: u32, numbers: &[u32]| json!({ "number": season, "episodes": numbers.iter().map(|number| json!({ "number": number, "watched_at": day })).collect::<Value>() });
        let show = json!({ "ids": { "imdb": "tt1" }, "seasons": [of(1, &[2, 3]), of(2, &[1])], "use_tvdb_anime_seasons": true });
        assert_eq!(said(Service::Simkl, &entry(false, seen)), ("/sync/history", json!({ "shows": [show] })));
        let anime = Anime { anilist: None, mal: Some(5) };
        let score = |score| entry(false, News::Score { score, season: Some(2), anime });
        assert_eq!(
            said(Service::Trakt, &score(8)),
            (
                "/sync/ratings",
                json!({ "shows": [{ "ids": { "imdb": "tt1" }, "seasons": [{ "number": 2, "rating": 8 }] }] })
            )
        );
        assert_eq!(
            said(Service::Simkl, &score(8)),
            ("/sync/ratings", json!({ "anime": [{ "ids": { "mal": 5 }, "rating": 8 }] }))
        );
        assert_eq!(
            said(Service::Simkl, &score(0)),
            ("/sync/ratings/remove", json!({ "anime": [{ "ids": { "mal": 5 } }] }))
        );
        assert_eq!(said(Service::Trakt, &entry(true, News::Wanted(false))).0, "/sync/watchlist/remove");
        assert_eq!(said(Service::Simkl, &entry(true, News::Wanted(true))).1["movies"][0]["to"], "plantowatch");
    }

    #[test]
    fn what_simkl_keeps_is_read() {
        let mut pages = Pages::default();
        pages.add(&Value::Null);
        assert_eq!(pages, Pages::default(), "an empty diary");
        pages.add(&json!({
            "movies": [
                { "status": "completed", "last_watched_at": "2026-01-01T00:00:00Z", "user_rating": 9, "user_rated_at": "2026-01-01T00:00:00Z", "movie": { "title": "A", "ids": { "imdb": "tt1" } } },
                { "status": "plantowatch", "added_to_watchlist_at": "2026-01-01T00:00:00Z", "movie": { "title": "B", "ids": { "imdb": "tt2" } } },
                { "status": "completed", "movie": { "title": "Nobody knows it elsewhere", "ids": { "simkl": 5 } } },
            ],
            "shows": [{ "status": "watching", "show": { "title": "C", "ids": { "imdb": "tt3" } }, "seasons": [
                { "number": 1, "episodes": [{ "number": 1, "watched_at": "2026-01-01T00:00:00Z" }, { "number": 2 }] },
            ] }],
            "anime": [{ "status": "hold", "user_rating": 7, "watched_episodes_count": 4, "total_episodes_count": 12, "anime_type": "tv",
                "show": { "title": "D", "ids": { "mal": "31", "anilist": 32 } } }],
        }));
        let at = 1_767_225_600_000;
        assert_eq!(pages.titles.len(), 3);
        assert_eq!((pages.titles["tt1"].seen[&[0, 0]], pages.titles["tt1"].scores[&None]), (at, (9, at)));
        assert_eq!((pages.titles["tt2"].wanted, pages.titles["tt2"].seen.len()), (Some(at), 0));
        assert_eq!(pages.titles["tt3"].seen, [([1, 1], at)].into());
        let anime = &pages.anime[0].mark;
        assert_eq!(
            (anime.anime, anime.status, anime.score),
            (Anime { anilist: Some(32), mal: Some(31) }, Some(Status::Paused), 70)
        );
    }

    #[test]
    fn only_numbers_of_imdb_count() {
        assert_eq!(["tt12", "tt", "tt12:1", "mal:4", "ttx"].map(is_imdb), [true, false, false, false, false]);
        assert_eq!(escaped("2026-01-01T00:00:00+02:00"), "2026-01-01T00%3A00%3A00%2B02%3A00");
    }
}
