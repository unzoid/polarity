//! The lists AniList and MyAnimeList keep for whoever is signed in there: read, and changed entry by entry.

use crate::marks::{Anime, Mark, Set, Status};
use chrono::{DateTime, Datelike as _, NaiveDate};
use polar_app::trackers::TrackerService as Service;
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

/// How many entries a look at the last changes brings.
pub const NEWEST: usize = 50;
/// A list with more pages than this is not one.
const MOST_PAGES: u32 = 60;
/// How long a busy service is waited for, and how often.
const LONGEST: Duration = Duration::from_secs(120);
const TRIES: u32 = 3;
/// How long Simkl takes nothing more after one message it has not finished with.
const SIMKL_LOCK: Duration = Duration::from_secs(20);

const ENTRY: &str = "id mediaId status score(format:POINT_100) progress repeat notes updatedAt \
startedAt{year month day} completedAt{year month day}";
const MEDIA: &str =
    "media{id idMal title{english romaji native} episodes format isAdult coverImage{extraLarge large} bannerImage}";
const STATUS: &str =
    "status,score,num_episodes_watched,is_rewatching,num_times_rewatched,updated_at,start_date,finish_date,comments";

static ANILIST_ALL_QUERY: LazyLock<String> = LazyLock::new(|| {
    format!(
        "query($user:Int,$chunk:Int){{MediaListCollection(userId:$user,type:ANIME,chunk:$chunk,perChunk:500)\
        {{hasNextChunk lists{{name isCustomList entries{{{ENTRY} {MEDIA}}}}}}}}}"
    )
});
static ANILIST_NEWEST_QUERY: LazyLock<String> = LazyLock::new(|| {
    format!(
        "query($user:Int){{Page(perPage:{NEWEST}){{mediaList(userId:$user,type:ANIME,sort:UPDATED_TIME_DESC){{{ENTRY} {MEDIA}}}}}}}"
    )
});
static ANILIST_ENTRY_QUERY: LazyLock<String> =
    LazyLock::new(|| format!("query($id:Int){{Media(id:$id,type:ANIME){{id episodes mediaListEntry{{{ENTRY}}}}}}}"));
static MAL_LIST_PATH: LazyLock<String> = LazyLock::new(|| {
    format!(
        "/users/@me/animelist?nsfw=true&fields=list_status{{{STATUS}}},num_episodes,media_type,nsfw,alternative_titles,main_picture"
    )
});

/// Where the services answer, and how long to wait from one question to the next.
#[derive(Clone, Debug)]
pub(crate) struct Services {
    pub anilist: String,
    pub mal: String,
    pub trakt: String,
    pub simkl: String,
    pub pace: Duration,
}

impl Default for Services {
    fn default() -> Self {
        // AniList takes 30 questions a minute, and the catalog has some too.
        Self {
            anilist: "https://graphql.anilist.co".into(),
            mal: "https://api.myanimelist.net/v2".into(),
            trakt: "https://api.trakt.tv".into(),
            simkl: "https://api.simkl.com".into(),
            pace: Duration::from_millis(1500),
        }
    }
}

/// Why a service did not do what it was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// The sign-in is not taken any more.
    Over,
    /// Too much was asked. It may say how long to wait.
    Busy(Option<Duration>),
    /// It knows no such title, or does not take what it was told.
    Unknown,
    /// Nothing came back, or nothing one can read.
    Silent,
}

/// An entry of a list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Listed {
    pub mark: Mark,
    pub name: String,
    pub art: Option<String>,
    pub is_film: bool,
    /// The lists of their own the user put it on.
    pub lists: Vec<String>,
}

/// How a title stands at a service.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct There {
    /// Without a status if it is on no list.
    pub mark: Mark,
    /// What AniList calls the entry itself.
    entry: Option<u64>,
}

/// One service, as whoever is signed in sees it.
pub(crate) struct Lists {
    pub http: reqwest::Client,
    pub service: Service,
    pub services: Services,
    pub token: String,
    /// The number of the account.
    pub user: String,
}

impl Lists {
    /// Everything on the list.
    pub async fn all(&self) -> Result<Vec<Listed>, Problem> {
        if self.service == Service::Mal {
            return self.all_at_mal().await;
        }
        let user: u64 = self.user.parse().map_err(|_| Problem::Over)?;
        // An entry comes once for each list it is on.
        let mut all: HashMap<u64, Listed> = HashMap::new();
        for chunk in 1..=MOST_PAGES {
            let answer: AnilistCollectionEnvelope =
                self.anilist_typed(&ANILIST_ALL_QUERY, json!({ "user": user, "chunk": chunk })).await?;
            let page = answer.data.and_then(|data| data.collection).ok_or(Problem::Silent)?;
            for list in page.lists {
                let own = list.name.as_deref().filter(|_| list.is_custom_list == Some(true));
                for entry in list.entries {
                    let Some(id) = entry.id else { continue };
                    // Skip re-parsing entries already inserted from another custom list.
                    if let Some(existing) = all.get_mut(&id) {
                        if let Some(name) = own {
                            existing.lists.push(name.to_owned());
                        }
                        continue;
                    }
                    if let Some(mut listed) = entry.into_listed() {
                        if let Some(name) = own {
                            listed.lists.push(name.to_owned());
                        }
                        all.insert(id, listed);
                    }
                }
            }
            if page.has_next_chunk != Some(true) {
                break;
            }
            tokio::time::sleep(self.services.pace).await;
        }
        Ok(all.into_values().collect())
    }

    /// The entries that were changed last.
    pub async fn newest(&self) -> Result<Vec<Listed>, Problem> {
        if self.service == Service::Mal {
            let path = format!("{}&sort=list_updated_at&limit={NEWEST}", *MAL_LIST_PATH);
            let answer: MalListEnvelope = self.ask_typed(|| self.at_mal(Method::GET, &path)).await?;
            return Ok(answer.data.unwrap_or_default().into_iter().filter_map(MalEntry::into_listed).collect());
        }
        let user: u64 = self.user.parse().map_err(|_| Problem::Over)?;
        let answer: AnilistPageEnvelope = self.anilist_typed(&ANILIST_NEWEST_QUERY, json!({ "user": user })).await?;
        let entries = answer.data.and_then(|data| data.page).map(|page| page.media_list).ok_or(Problem::Silent)?;
        Ok(entries.into_iter().filter_map(AnilistEntry::into_listed).collect())
    }

    async fn all_at_mal(&self) -> Result<Vec<Listed>, Problem> {
        let mut all = Vec::new();
        for page in 0..MOST_PAGES {
            let path = format!("{}&limit=1000&offset={}", *MAL_LIST_PATH, page * 1000);
            let answer: MalListEnvelope = self.ask_typed(|| self.at_mal(Method::GET, &path)).await?;
            let entries = answer.data.ok_or(Problem::Silent)?;
            let is_empty = entries.is_empty();
            all.extend(entries.into_iter().filter_map(MalEntry::into_listed));
            if is_empty || answer.paging.and_then(|paging| paging.next).is_none() {
                break;
            }
            tokio::time::sleep(self.services.pace).await;
        }
        Ok(all)
    }

    /// How it stands with one title.
    pub async fn entry(&self, id: u32) -> Result<There, Problem> {
        let (title, mark, total) = match self.service {
            Service::Mal => {
                let answer = self
                    .ask(|| {
                        self.at_mal(Method::GET, &format!("/anime/{id}?fields=num_episodes,my_list_status{{{STATUS}}}"))
                    })
                    .await?;
                let mark = answer.get("my_list_status").filter(|entry| !entry.is_null()).map(mark_of_mal);
                let total = number(&answer["num_episodes"]);
                (answer, mark, total)
            }
            _ => {
                let mut answer = self.anilist(&ANILIST_ENTRY_QUERY, json!({ "id": id })).await?;
                let media = answer.pointer_mut("/data/Media").map(Value::take).ok_or(Problem::Silent)?;
                let mark = media.get("mediaListEntry").filter(|entry| !entry.is_null()).map(mark_of_anilist);
                let total = number(&media["episodes"]);
                (media, mark, total)
            }
        };
        // Without its number this is an answer to something else.
        title["id"].as_u64().ok_or(Problem::Silent)?;
        let entry = &title["mediaListEntry"];
        Ok(There {
            mark: Mark { anime: self.named(id), total: total.filter(|total| *total > 0), ..mark.unwrap_or_default() },
            entry: entry["id"].as_u64(),
        })
    }

    fn named(&self, id: u32) -> Anime {
        match self.service {
            Service::Mal => Anime { mal: Some(id), anilist: None },
            _ => Anime { anilist: Some(id), mal: None },
        }
    }

    /// Changes an entry, and makes it if there is none.
    pub async fn save(&self, id: u32, set: &Set) -> Result<(), Problem> {
        if self.service == Service::Mal {
            let form = mal_form(set);
            return self
                .ask(|| self.at_mal(Method::PATCH, &format!("/anime/{id}/my_list_status")).form(&form))
                .await
                .map(|_| ());
        }
        let query = "mutation($mediaId:Int,$status:MediaListStatus,$scoreRaw:Int,$progress:Int,$repeat:Int,\
            $startedAt:FuzzyDateInput,$completedAt:FuzzyDateInput,$notes:String){SaveMediaListEntry(mediaId:$mediaId,status:$status,\
            scoreRaw:$scoreRaw,progress:$progress,repeat:$repeat,startedAt:$startedAt,completedAt:$completedAt,notes:$notes){id}}";
        // What is not named stays as it is there.
        let answer = self.anilist(query, anilist_values(id, set)).await?;
        answer.pointer("/data/SaveMediaListEntry/id").map(|_| ()).ok_or(Problem::Silent)
    }

    /// Takes a title off the list.
    pub async fn remove(&self, id: u32, there: &There) -> Result<(), Problem> {
        if self.service == Service::Mal {
            return match self.ask(|| self.at_mal(Method::DELETE, &format!("/anime/{id}/my_list_status"))).await {
                Err(Problem::Unknown) | Ok(_) => Ok(()),
                Err(problem) => Err(problem),
            };
        }
        let Some(entry) = there.entry else { return Ok(()) };
        self.anilist("mutation($id:Int){DeleteMediaListEntry(id:$id){deleted}}", json!({ "id": entry }))
            .await
            .map(|_| ())
    }

    async fn anilist(&self, query: &str, values: Value) -> Result<Value, Problem> {
        let body = json!({ "query": query, "variables": values });
        self.ask(|| self.http.post(&self.services.anilist).json(&body)).await
    }

    async fn anilist_typed<T: DeserializeOwned + ApiError>(&self, query: &str, values: Value) -> Result<T, Problem> {
        let body = json!({ "query": query, "variables": values });
        ask_typed(self.service, self.services.pace, || {
            self.http.post(&self.services.anilist).json(&body).bearer_auth(&self.token)
        })
        .await
    }

    fn at_mal(&self, method: Method, path: &str) -> RequestBuilder {
        self.http.request(method, format!("{}{path}", self.services.mal))
    }

    async fn ask(&self, request: impl Fn() -> RequestBuilder) -> Result<Value, Problem> {
        ask(self.service, self.services.pace, || request().bearer_auth(&self.token)).await
    }

    async fn ask_typed<T: DeserializeOwned + ApiError>(
        &self,
        request: impl Fn() -> RequestBuilder,
    ) -> Result<T, Problem> {
        ask_typed(self.service, self.services.pace, || request().bearer_auth(&self.token)).await
    }
}

/// Asks, and asks once more later if there is too much to do there.
pub(crate) async fn ask(
    service: Service,
    pace: Duration,
    request: impl Fn() -> RequestBuilder,
) -> Result<Value, Problem> {
    ask_with(service, pace, request, |status, wait, body| {
        let value: Value = serde_json::from_slice(body).unwrap_or_default();
        let words = value.pointer("/errors/0/message").and_then(Value::as_str).unwrap_or_default();
        let rate_limited = value["error"] == "RATE_LIMIT";
        check_response(service, status, wait, words, rate_limited).map(|()| value)
    })
    .await
}

/// Asks and deserializes directly into `T` without buffering the whole payload as a `serde_json::Value` DOM.
pub(crate) async fn ask_typed<T: DeserializeOwned + ApiError>(
    service: Service,
    pace: Duration,
    request: impl Fn() -> RequestBuilder,
) -> Result<T, Problem> {
    ask_with(service, pace, request, |status, wait, body| {
        if !status.is_success() {
            let err: ErrorEnvelope = serde_json::from_slice(body).unwrap_or_default();
            return check_response(service, status, wait, err.first_message(), err.is_rate_limit())
                .map(|()| unreachable!());
        }
        let parsed: T = serde_json::from_slice(body).map_err(|_| Problem::Silent)?;
        if let Some((words, rate_limited)) = parsed.api_error() {
            check_response(service, status, wait, words, rate_limited)?;
        }
        Ok(parsed)
    })
    .await
}

/// Asks and deserializes a JSON array endpoint directly into `Vec<T>` in a single pass.
pub(crate) async fn ask_typed_array<T: DeserializeOwned>(
    service: Service,
    pace: Duration,
    request: impl Fn() -> RequestBuilder,
) -> Result<Vec<T>, Problem> {
    ask_with(service, pace, request, |status, wait, body| {
        if !status.is_success() {
            let err: ErrorEnvelope = serde_json::from_slice(body).unwrap_or_default();
            return check_response(service, status, wait, err.first_message(), err.is_rate_limit())
                .map(|()| unreachable!());
        }
        if body.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'[') {
            if let Ok(err) = serde_json::from_slice::<ErrorEnvelope>(body)
                && (err.is_rate_limit() || !err.first_message().is_empty())
            {
                check_response(service, status, wait, err.first_message(), err.is_rate_limit())?;
            }
            return Err(Problem::Silent);
        }
        serde_json::from_slice(body).map_err(|_| Problem::Silent)
    })
    .await
}

/// Lets typed response envelopes report API-level errors returned with HTTP 200.
pub(crate) trait ApiError {
    fn api_error(&self) -> Option<(&str, bool)> {
        None
    }
}

/// Accepts omitted fields and explicit JSON `null` for array fields.
pub(crate) fn de_null_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Default, Deserialize)]
pub(crate) struct ErrorEnvelope {
    #[serde(default)]
    error: Option<Value>,
    #[serde(default, deserialize_with = "de_null_vec")]
    errors: Vec<GraphqlError>,
}

#[derive(Default, Deserialize)]
pub(crate) struct GraphqlError {
    #[serde(default)]
    message: String,
}

impl ErrorEnvelope {
    fn first_message(&self) -> &str {
        self.errors.first().map_or("", |err| err.message.as_str())
    }

    fn is_rate_limit(&self) -> bool {
        self.error.as_ref().and_then(Value::as_str) == Some("RATE_LIMIT")
    }
}

fn api_error_of<'a>(error: Option<&Value>, errors: &'a [GraphqlError]) -> Option<(&'a str, bool)> {
    let rate_limited = error.and_then(Value::as_str) == Some("RATE_LIMIT");
    let words = errors.first().map_or("", |err| err.message.as_str());
    (rate_limited || !words.is_empty()).then_some((words, rate_limited))
}

async fn ask_with<T>(
    service: Service,
    pace: Duration,
    request: impl Fn() -> RequestBuilder,
    decode: impl Fn(StatusCode, Option<Duration>, &[u8]) -> Result<T, Problem>,
) -> Result<T, Problem> {
    for tried in 1.. {
        let answer = request().send().await.map_err(|error| {
            tracing::info!("{} is silent: {}", service.display_name(), error.without_url());
            Problem::Silent
        });
        let result = match answer {
            Ok(answer) => {
                let status = answer.status();
                let wait = answer
                    .headers()
                    .get("retry-after")
                    .and_then(|wait| wait.to_str().ok()?.parse().ok())
                    .map(Duration::from_secs);
                match answer.bytes().await {
                    Ok(body) => decode(status, wait, &body),
                    Err(_) => Err(Problem::Silent),
                }
            }
            Err(problem) => Err(problem),
        };
        match result {
            Err(Problem::Busy(wait)) if tried < TRIES => {
                let wait = wait.unwrap_or(pace * 10 * tried);
                if wait > LONGEST {
                    return Err(Problem::Busy(Some(wait)));
                }
                tokio::time::sleep(wait).await;
            }
            other => return other,
        }
    }
    unreachable!("the last try is always given back")
}

fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    haystack.as_bytes().windows(needle.len()).any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

fn check_response(
    service: Service,
    status: StatusCode,
    wait: Option<Duration>,
    words: &str,
    rate_limited: bool,
) -> Result<(), Problem> {
    let problem = match status {
        StatusCode::UNAUTHORIZED => Problem::Over,
        _ if contains_ascii_ignore_case(words, "invalid token") => Problem::Over,
        // Somebody asks too much at MyAnimeList when it says this.
        StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN => Problem::Busy(wait),
        // Simkl takes one message at a time.
        _ if rate_limited => Problem::Busy(wait.or(Some(SIMKL_LOCK))),
        _ if status.is_server_error() => Problem::Busy(wait),
        _ if status.is_client_error() => Problem::Unknown,
        _ if !status.is_success() => Problem::Silent,
        _ if !words.is_empty() => Problem::Unknown,
        _ => return Ok(()),
    };
    tracing::info!("{} said {status}", service.display_name());
    Err(problem)
}

#[derive(Deserialize)]
struct AnilistCollectionEnvelope {
    #[serde(default)]
    data: Option<AnilistCollectionData>,
    #[serde(default)]
    error: Option<Value>,
    #[serde(default, deserialize_with = "de_null_vec")]
    errors: Vec<GraphqlError>,
}

impl ApiError for AnilistCollectionEnvelope {
    fn api_error(&self) -> Option<(&str, bool)> {
        api_error_of(self.error.as_ref(), &self.errors)
    }
}

#[derive(Deserialize)]
struct AnilistCollectionData {
    #[serde(rename = "MediaListCollection")]
    collection: Option<AnilistCollection>,
}

#[derive(Deserialize)]
struct AnilistCollection {
    #[serde(rename = "hasNextChunk", default)]
    has_next_chunk: Option<bool>,
    #[serde(default, deserialize_with = "de_null_vec")]
    lists: Vec<AnilistList>,
}

#[derive(Deserialize)]
struct AnilistList {
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "isCustomList", default)]
    is_custom_list: Option<bool>,
    #[serde(default, deserialize_with = "de_null_vec")]
    entries: Vec<AnilistEntry>,
}

#[derive(Deserialize)]
struct AnilistPageEnvelope {
    #[serde(default)]
    data: Option<AnilistPageData>,
    #[serde(default)]
    error: Option<Value>,
    #[serde(default, deserialize_with = "de_null_vec")]
    errors: Vec<GraphqlError>,
}

impl ApiError for AnilistPageEnvelope {
    fn api_error(&self) -> Option<(&str, bool)> {
        api_error_of(self.error.as_ref(), &self.errors)
    }
}

#[derive(Deserialize)]
struct AnilistPageData {
    #[serde(rename = "Page")]
    page: Option<AnilistPage>,
}

#[derive(Deserialize)]
struct AnilistPage {
    #[serde(rename = "mediaList", default, deserialize_with = "de_null_vec")]
    media_list: Vec<AnilistEntry>,
}

#[derive(Deserialize)]
struct AnilistEntry {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    score: Option<f64>,
    #[serde(default)]
    progress: Option<u32>,
    #[serde(default)]
    repeat: Option<u32>,
    #[serde(default)]
    notes: Option<String>,
    #[serde(rename = "updatedAt", default)]
    updated_at: Option<u64>,
    #[serde(rename = "startedAt", default)]
    started_at: Option<FuzzyDate>,
    #[serde(rename = "completedAt", default)]
    completed_at: Option<FuzzyDate>,
    #[serde(default)]
    media: Option<AnilistMedia>,
}

#[derive(Deserialize)]
struct FuzzyDate {
    year: Option<i32>,
    month: Option<u32>,
    day: Option<u32>,
}

impl FuzzyDate {
    fn to_date(&self) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(self.year?, self.month?, self.day?)
    }
}

#[derive(Deserialize)]
struct AnilistMedia {
    id: Option<u32>,
    #[serde(rename = "idMal", default)]
    id_mal: Option<u32>,
    #[serde(default)]
    title: Option<AnilistTitle>,
    #[serde(default)]
    episodes: Option<u32>,
    #[serde(default)]
    format: Option<String>,
    #[serde(rename = "isAdult", default)]
    is_adult: Option<bool>,
    #[serde(rename = "coverImage", default)]
    cover_image: Option<AnilistCover>,
    #[serde(rename = "bannerImage", default)]
    banner_image: Option<String>,
}

#[derive(Deserialize)]
struct AnilistTitle {
    english: Option<String>,
    romaji: Option<String>,
    native: Option<String>,
}

#[derive(Deserialize)]
struct AnilistCover {
    #[serde(rename = "extraLarge", default)]
    extra_large: Option<String>,
    large: Option<String>,
}

impl AnilistEntry {
    fn into_listed(self) -> Option<Listed> {
        let media = self.media?;
        if media.is_adult == Some(true) {
            return None;
        }
        let anime = Anime { anilist: Some(media.id?), mal: media.id_mal };
        let title = media.title?;
        let name = first_non_empty([title.english, title.romaji, title.native])?;
        let (extra_large, large) = match media.cover_image {
            Some(cover) => (cover.extra_large, cover.large),
            None => (None, None),
        };
        let art = first_non_empty([media.banner_image, extra_large, large]);
        let status = match self.status.as_deref() {
            Some("PLANNING") => Status::Planned,
            Some("COMPLETED") => Status::Completed,
            Some("DROPPED") => Status::Dropped,
            Some("PAUSED") => Status::Paused,
            Some("REPEATING") => Status::Again,
            _ => Status::Watching,
        };
        let mark = Mark {
            anime,
            status: Some(status),
            score: (self.score.unwrap_or(0.0) * 1.0).round().clamp(0.0, 100.0) as u8,
            seen: self.progress.unwrap_or(0),
            total: media.episodes.filter(|total| *total > 0),
            again: self.repeat.unwrap_or(0),
            started: self.started_at.and_then(|date| date.to_date()),
            finished: self.completed_at.and_then(|date| date.to_date()),
            notes: self.notes.as_deref().unwrap_or_default().trim().to_owned(),
            at: self.updated_at.unwrap_or(0) * 1000,
            ..Mark::default()
        };
        Some(Listed { mark, name, art, is_film: media.format.as_deref() == Some("MOVIE"), lists: Vec::new() })
    }
}

#[derive(Deserialize)]
struct MalListEnvelope {
    #[serde(default)]
    data: Option<Vec<MalEntry>>,
    #[serde(default)]
    paging: Option<MalPaging>,
    #[serde(default)]
    error: Option<Value>,
    #[serde(default, deserialize_with = "de_null_vec")]
    errors: Vec<GraphqlError>,
}

impl ApiError for MalListEnvelope {
    fn api_error(&self) -> Option<(&str, bool)> {
        api_error_of(self.error.as_ref(), &self.errors)
    }
}

#[derive(Deserialize)]
struct MalPaging {
    #[serde(default)]
    next: Option<String>,
}

#[derive(Deserialize)]
struct MalEntry {
    node: Option<MalNode>,
    #[serde(default)]
    list_status: Option<MalListStatus>,
}

#[derive(Deserialize)]
struct MalNode {
    id: Option<u32>,
    title: Option<String>,
    num_episodes: Option<u32>,
    media_type: Option<String>,
    nsfw: Option<String>,
    alternative_titles: Option<MalAltTitles>,
    main_picture: Option<MalPicture>,
}

#[derive(Deserialize)]
struct MalAltTitles {
    en: Option<String>,
}

#[derive(Deserialize)]
struct MalPicture {
    large: Option<String>,
    medium: Option<String>,
}

#[derive(Default, Deserialize)]
struct MalListStatus {
    status: Option<String>,
    is_rewatching: Option<bool>,
    score: Option<f64>,
    num_episodes_watched: Option<u32>,
    num_watched_episodes: Option<u32>,
    num_times_rewatched: Option<u32>,
    start_date: Option<String>,
    finish_date: Option<String>,
    comments: Option<String>,
    updated_at: Option<String>,
}

impl MalEntry {
    fn into_listed(self) -> Option<Listed> {
        let node = self.node?;
        if node.nsfw.as_deref() == Some("black") {
            return None;
        }
        let anime = Anime { anilist: None, mal: Some(node.id?) };
        let en = node.alternative_titles.and_then(|alt| alt.en);
        let name = first_non_empty([en, node.title])?;
        let (large, medium) = match node.main_picture {
            Some(pic) => (pic.large, pic.medium),
            None => (None, None),
        };
        let art = first_non_empty([large, medium]);
        let ls = self.list_status.unwrap_or_default();
        let status = match ls.status.as_deref() {
            _ if ls.is_rewatching == Some(true) => Status::Again,
            Some("plan_to_watch") => Status::Planned,
            Some("completed") => Status::Completed,
            Some("dropped") => Status::Dropped,
            Some("on_hold") => Status::Paused,
            _ => Status::Watching,
        };
        let at = ls.updated_at.as_deref().and_then(|at| DateTime::parse_from_rfc3339(at).ok());
        let mark = Mark {
            anime,
            status: Some(status),
            score: (ls.score.unwrap_or(0.0) * 10.0).round().clamp(0.0, 100.0) as u8,
            seen: ls.num_episodes_watched.or(ls.num_watched_episodes).unwrap_or(0),
            total: node.num_episodes.filter(|total| *total > 0),
            again: ls.num_times_rewatched.unwrap_or(0),
            started: ls.start_date.as_deref().and_then(|s| s.parse().ok()),
            finished: ls.finish_date.as_deref().and_then(|s| s.parse().ok()),
            notes: ls.comments.as_deref().unwrap_or_default().trim().to_owned(),
            at: at.and_then(|at| at.timestamp_millis().try_into().ok()).unwrap_or(0),
            ..Mark::default()
        };
        Some(Listed { mark, name, art, is_film: node.media_type.as_deref() == Some("movie"), lists: Vec::new() })
    }
}

fn first_non_empty(names: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    names.into_iter().flatten().find_map(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else if trimmed.len() == s.len() {
            Some(s)
        } else {
            Some(trimmed.to_owned())
        }
    })
}

pub(crate) fn number(value: &Value) -> Option<u32> {
    value.as_u64()?.try_into().ok()
}

#[cfg(test)]
fn first_words<'a>(names: impl IntoIterator<Item = &'a Value>) -> Option<String> {
    names.into_iter().filter_map(Value::as_str).map(str::trim).find(|name| !name.is_empty()).map(str::to_owned)
}

pub(crate) fn api_error_from<'a>(error: Option<&Value>, errors: &'a [GraphqlError]) -> Option<(&'a str, bool)> {
    api_error_of(error, errors)
}

fn score(value: &Value, times: f64) -> u8 {
    (value.as_f64().unwrap_or(0.0) * times).round().clamp(0.0, 100.0) as u8
}

fn notes(value: &Value) -> String {
    value.as_str().unwrap_or_default().trim().to_owned()
}

fn mark_of_anilist(entry: &Value) -> Mark {
    let day = |date: &Value| {
        NaiveDate::from_ymd_opt(date["year"].as_i64()?.try_into().ok()?, number(&date["month"])?, number(&date["day"])?)
    };
    let status = match entry["status"].as_str() {
        Some("PLANNING") => Status::Planned,
        Some("COMPLETED") => Status::Completed,
        Some("DROPPED") => Status::Dropped,
        Some("PAUSED") => Status::Paused,
        Some("REPEATING") => Status::Again,
        _ => Status::Watching,
    };
    Mark {
        status: Some(status),
        score: score(&entry["score"], 1.0),
        seen: number(&entry["progress"]).unwrap_or(0),
        again: number(&entry["repeat"]).unwrap_or(0),
        started: day(&entry["startedAt"]),
        finished: day(&entry["completedAt"]),
        notes: notes(&entry["notes"]),
        at: entry["updatedAt"].as_u64().unwrap_or(0) * 1000,
        ..Mark::default()
    }
}

fn mark_of_mal(entry: &Value) -> Mark {
    let day = |name: &str| entry[name].as_str()?.parse().ok();
    let status = match entry["status"].as_str() {
        _ if entry["is_rewatching"].as_bool() == Some(true) => Status::Again,
        Some("plan_to_watch") => Status::Planned,
        Some("completed") => Status::Completed,
        Some("dropped") => Status::Dropped,
        Some("on_hold") => Status::Paused,
        _ => Status::Watching,
    };
    let at = entry["updated_at"].as_str().and_then(|at| DateTime::parse_from_rfc3339(at).ok());
    Mark {
        status: Some(status),
        score: score(&entry["score"], 10.0),
        // It has two names for this one.
        seen: number(&entry["num_episodes_watched"]).or_else(|| number(&entry["num_watched_episodes"])).unwrap_or(0),
        again: number(&entry["num_times_rewatched"]).unwrap_or(0),
        started: day("start_date"),
        finished: day("finish_date"),
        notes: notes(&entry["comments"]),
        at: at.and_then(|at| at.timestamp_millis().try_into().ok()).unwrap_or(0),
        ..Mark::default()
    }
}

#[cfg(test)]
fn of_anilist(entry: &Value) -> Option<Listed> {
    let media = &entry["media"];
    if media["isAdult"].as_bool() == Some(true) {
        return None;
    }
    let anime = Anime { anilist: Some(number(&media["id"])?), mal: number(&media["idMal"]) };
    let title = &media["title"];
    Some(Listed {
        mark: Mark { anime, total: number(&media["episodes"]).filter(|total| *total > 0), ..mark_of_anilist(entry) },
        name: first_words([&title["english"], &title["romaji"], &title["native"]])?,
        art: first_words([&media["bannerImage"], &media["coverImage"]["extraLarge"], &media["coverImage"]["large"]]),
        is_film: media["format"].as_str() == Some("MOVIE"),
        lists: Vec::new(),
    })
}

#[cfg(test)]
fn of_mal(entry: &Value) -> Option<Listed> {
    let title = &entry["node"];
    if title["nsfw"].as_str() == Some("black") {
        return None;
    }
    let anime = Anime { anilist: None, mal: Some(number(&title["id"])?) };
    Some(Listed {
        mark: Mark {
            anime,
            total: number(&title["num_episodes"]).filter(|total| *total > 0),
            ..mark_of_mal(&entry["list_status"])
        },
        name: first_words([&title["alternative_titles"]["en"], &title["title"]])?,
        art: first_words([&title["main_picture"]["large"], &title["main_picture"]["medium"]]),
        is_film: title["media_type"].as_str() == Some("movie"),
        lists: Vec::new(),
    })
}

fn anilist_values(id: u32, set: &Set) -> Value {
    let mut values = Map::from_iter([("mediaId".to_owned(), json!(id))]);
    let day = |day: NaiveDate| json!({ "year": day.year(), "month": day.month(), "day": day.day() });
    let status = set.status.map(|status| match status {
        Status::Watching => "CURRENT",
        Status::Planned => "PLANNING",
        Status::Completed => "COMPLETED",
        Status::Paused => "PAUSED",
        Status::Dropped => "DROPPED",
        Status::Again => "REPEATING",
    });
    let all = [
        ("status", status.map(Value::from)),
        ("scoreRaw", set.score.map(Value::from)),
        ("progress", set.seen.map(Value::from)),
        ("repeat", set.again.map(Value::from)),
        ("startedAt", set.started.map(day)),
        ("completedAt", set.finished.map(day)),
        ("notes", set.notes.clone().map(Value::from)),
    ];
    values.extend(all.into_iter().filter_map(|(name, value)| Some((name.to_owned(), value?))));
    Value::Object(values)
}

fn mal_form(set: &Set) -> Vec<(&'static str, String)> {
    let status = set.status.map(|status| match status {
        Status::Watching => "watching",
        Status::Planned => "plan_to_watch",
        // Who sees it again has completed it there.
        Status::Completed | Status::Again => "completed",
        Status::Paused => "on_hold",
        Status::Dropped => "dropped",
    });
    let all = [
        ("status", status.map(str::to_owned)),
        ("is_rewatching", set.status.map(|status| (status == Status::Again).to_string())),
        // It knows whole numbers up to 10, and 0 for none.
        ("score", set.score.map(|score| if score == 0 { 0 } else { ((u16::from(score) + 5) / 10).max(1) }.to_string())),
        ("num_watched_episodes", set.seen.map(|seen| seen.to_string())),
        ("num_times_rewatched", set.again.map(|again| again.to_string())),
        ("start_date", set.started.map(|day| day.to_string())),
        ("finish_date", set.finished.map(|day| day.to_string())),
        ("comments", set.notes.clone()),
    ];
    all.into_iter().filter_map(|(name, value)| Some((name, value?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_say_the_same_in_their_own_words() {
        let there = json!({
            "id": 5, "status": "REPEATING", "score": 85, "progress": 3, "repeat": 1, "updatedAt": 1_700_000_000, "notes": " Rain\n",
            "startedAt": { "year": 2024, "month": 2, "day": 3 }, "completedAt": { "year": 2024, "month": null, "day": null },
            "media": { "id": 7, "idMal": 8, "title": { "english": null, "romaji": "Sora no Ie" }, "episodes": 12, "format": "TV", "isAdult": false },
        });
        let listed = of_anilist(&there).unwrap();
        assert_eq!(
            (listed.name.as_str(), listed.is_film, listed.mark.anime),
            ("Sora no Ie", false, Anime { anilist: Some(7), mal: Some(8) })
        );
        let mark = Mark {
            score: 85,
            status: Some(Status::Again),
            seen: 3,
            total: Some(12),
            again: 1,
            started: "2024-02-03".parse().ok(),
            notes: "Rain".into(),
            at: 1_700_000_000_000,
            anime: listed.mark.anime,
            ..Mark::default()
        };
        assert_eq!(listed.mark, mark, "a year alone is no day");
        let there = json!({
            "node": { "id": 8, "title": "Sora no Ie", "alternative_titles": { "en": "The Sky House" }, "num_episodes": 12, "media_type": "movie", "nsfw": "white" },
            "list_status": { "status": "completed", "is_rewatching": true, "score": 9, "num_episodes_watched": 3, "num_times_rewatched": 1, "comments": "Rain",
                "start_date": "2024-02-03", "updated_at": "2023-11-14T22:13:20+00:00" },
        });
        let listed = of_mal(&there).unwrap();
        assert_eq!((listed.name.as_str(), listed.is_film), ("The Sky House", true));
        assert_eq!(listed.mark, Mark { score: 90, anime: Anime { anilist: None, mal: Some(8) }, ..mark });
    }

    #[test]
    fn titles_for_adults_stay_there() {
        assert_eq!(of_anilist(&json!({ "media": { "id": 1, "isAdult": true, "title": { "romaji": "A" } } })), None);
        assert_eq!(of_mal(&json!({ "node": { "id": 1, "title": "A", "nsfw": "black" }, "list_status": {} })), None);
    }

    #[test]
    fn only_what_changed_is_told() {
        let set = Set {
            score: Some(45),
            status: Some(Status::Again),
            seen: Some(0),
            finished: "2026-01-09".parse().ok(),
            notes: Some("Rain".into()),
            ..Set::default()
        };
        assert_eq!(
            anilist_values(7, &set),
            json!({ "mediaId": 7, "scoreRaw": 45, "status": "REPEATING", "progress": 0, "completedAt": { "year": 2026, "month": 1, "day": 9 }, "notes": "Rain" })
        );
        let form = mal_form(&set);
        let form: Vec<_> = form.iter().map(|(name, value)| (*name, value.as_str())).collect();
        assert_eq!(
            form,
            [
                ("status", "completed"),
                ("is_rewatching", "true"),
                ("score", "5"),
                ("num_watched_episodes", "0"),
                ("finish_date", "2026-01-09"),
                ("comments", "Rain")
            ]
        );
        assert_eq!(mal_form(&Set { score: Some(0), ..Set::default() }), [("score", "0".to_owned())]);
    }
}
