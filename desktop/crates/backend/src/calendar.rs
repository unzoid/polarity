//! When the episodes come out of the shows somebody follows.

use crate::backend::Backend;
use crate::say;
use crate::title::{Kind, Title};
use crate::words::{self, t};
use chrono::{DateTime, Datelike as _, Days, Local, NaiveDate, NaiveTime, TimeDelta, Utc, Weekday};
use futures::StreamExt as _;
use polar_addon::Meta;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, PoisonError};

/// How many weeks the calendar goes back, and how many ahead.
pub const WEEKS: [i64; 2] = [-16, 26];
const MOST_SHOWS: usize = 60;
const AT_ONCE: usize = 6;
/// How old, in seconds, what is known of a show can be before it is asked for again.
const LASTS: u64 = 12 * 60 * 60;

/// What comes out of a show on one day.
#[derive(Clone, Debug, PartialEq)]
pub struct Due {
    pub title: Title,
    /// The id of its first episode.
    pub video: String,
    pub day: NaiveDate,
    /// The moment, if anybody knows more than the day.
    pub at: Option<DateTime<Utc>>,
    pub season: u32,
    /// The first and the last of the episodes.
    pub episodes: [u32; 2],
    /// All of them were seen.
    pub is_seen: bool,
}

pub type Day = NaiveDate;

pub fn today() -> Day {
    Local::now().date_naive()
}

/// Such as 24 of the 24th of December.
pub fn number(day: Day) -> u32 {
    day.day()
}

pub fn year(day: Day) -> i32 {
    day.year()
}

/// The days of the week `today` is in, or of the one so many weeks later.
pub fn week(today: Day, later: i64) -> [Day; 7] {
    week_from(words::first_weekday(), today, later)
}

/// The first day of the month `day` is in, or of the one so many months later.
pub fn month(day: Day, later: i32) -> Day {
    let months = day.year() * 12 + day.month0() as i32 + later;
    NaiveDate::from_ymd_opt(months.div_euclid(12), months.rem_euclid(12) as u32 + 1, 1).unwrap_or(day)
}

/// The weeks that have a day of `month`, as weeks after the one of `today`.
pub fn weeks_of(month: Day, today: Day) -> std::ops::RangeInclusive<i64> {
    let [first, own, last] = [month, today, self::month(month, 1) - Days::new(1)].map(|day| week(day, 0)[0]);
    (first - own).num_weeks()..=(last - own).num_weeks()
}

fn week_from(first: Weekday, today: Day, later: i64) -> [Day; 7] {
    let start = today.week(first).first_day() + TimeDelta::weeks(later);
    std::array::from_fn(|day| start + Days::new(day as u64))
}

impl Due {
    /// Such as `S2 E5`, or `S2 E1–8` if all come at once.
    pub fn code(&self) -> String {
        match self.episodes {
            [first, last] if first == last => format!("S{} E{first}", self.season),
            [first, last] => format!("S{} E{first}–{last}", self.season),
        }
    }

    /// The same with its time, as long as somebody may wait for that.
    pub fn code_and_time(&self) -> String {
        match self.at.filter(|at| *at > Utc::now()) {
            Some(at) => format!("{} · {}", self.code(), at.with_timezone(&Local).format("%H:%M")),
            None => self.code(),
        }
    }
}

/// The day a date begins with, and its moment if it is more than that.
pub(crate) fn moment(released: &str) -> Option<(NaiveDate, Option<DateTime<Utc>>)> {
    let day = released.get(..10)?.parse().ok()?;
    let at = DateTime::parse_from_rfc3339(released).ok().map(|at| at.to_utc());
    // Midnight is what a day without a time is written as.
    let at = at.filter(|at| at.time() != NaiveTime::MIN);
    Some((at.map_or(day, |at| at.with_timezone(&Local).date_naive()), at))
}

/// How long it is until something comes out, or `None` if it did already or nobody knows.
pub fn until(released: &str) -> Option<String> {
    until_from(released, Utc::now())
}

/// The same for a moment in seconds since 1970.
pub fn until_second(second: u64) -> Option<String> {
    let at = DateTime::<Utc>::from_timestamp(second.try_into().ok()?, 0)?;
    until(&at.to_rfc3339())
}

fn until_from(released: &str, now: DateTime<Utc>) -> Option<String> {
    let (day, at) = moment(released)?;
    let today = now.with_timezone(&Local).date_naive();
    if at.map_or(day <= today, |at| at <= now) {
        return None;
    }
    Some(match (day - today).num_days() {
        ..=0 => t("Today").to_owned(),
        1 => t("Tomorrow").to_owned(),
        days @ 2..=60 => say!("In {days} days"; days = days),
        _ => words::full_day(day),
    })
}

/// What came and comes out of a show around `today`.
fn of_show(meta: &Meta, title: &Title, today: NaiveDate, seen: &HashSet<String>) -> Vec<Due> {
    let [from, to] = WEEKS.map(|weeks| today + TimeDelta::weeks(weeks));
    // Filter to the calendar window before sorting so long-running shows skip old episodes.
    let mut videos: Vec<_> = meta
        .videos
        .iter()
        .filter(|video| video.season > 0)
        .filter_map(|video| {
            let (day, at) = video.released.as_deref().and_then(moment)?;
            (from..=to).contains(&day).then_some((video, day, at))
        })
        .collect();
    videos.sort_by_key(|(video, _, _)| (video.season, video.episode));
    let mut all: Vec<Due> = Vec::new();
    for (video, day, at) in videos {
        match all
            .last_mut()
            .filter(|due| (due.day, due.season, due.episodes[1] + 1) == (day, video.season, video.episode))
        {
            Some(due) => {
                due.episodes[1] = video.episode;
                due.is_seen &= seen.contains(&video.id);
            }
            None => all.push(Due {
                title: Title { season: Some(video.season), ..title.clone() },
                video: video.id.clone(),
                day,
                at,
                season: video.season,
                episodes: [video.episode; 2],
                is_seen: seen.contains(&video.id),
            }),
        }
    }
    all
}

/// As they come out. What nobody knows the time of begins its day.
fn in_order(all: &mut [Due]) {
    all.sort_by_cached_key(|due| (due.day, due.at, due.title.name.to_lowercase(), due.season, due.episodes[0]));
}

impl Backend {
    /// The shows somebody watches, keeps or has seen.
    fn followed(&self) -> Vec<Title> {
        let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
        let watched = store.data.settings.watched_fraction();
        let Some(space) = store.data.space() else { return Vec::new() };
        let mut known = HashSet::new();
        let mut out = Vec::new();
        let mut push = |title: Title| {
            if out.len() < MOST_SHOWS
                && title.kind == Kind::Series
                && !title.is_file()
                && known.insert(title.id.clone())
            {
                out.push(title);
            }
            out.len() == MOST_SHOWS
        };
        for progress in space.continue_watching(watched) {
            if push(Title::from_progress(&progress)) {
                return out;
            }
        }
        for item in space.library_list() {
            if push(Title::from_library(&item)) {
                return out;
            }
        }
        for progress in space.watch_history(watched) {
            if progress.finished(watched) && push(Title::from_progress(&progress)) {
                break;
            }
        }
        out
    }

    /// Finished episode ids for all `ids`, gathered in a single store lock pass.
    fn seen_by_show(&self, ids: &[String]) -> HashMap<String, HashSet<String>> {
        let mut seen: HashMap<String, HashSet<String>> = HashMap::new();
        if ids.is_empty() {
            return seen;
        }
        let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
        let watched = store.data.settings.watched_fraction();
        let Some(space) = store.data.space() else { return seen };
        if space.links.is_empty() {
            let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
            for progress in space.progress.values() {
                if progress.finished(watched) && wanted.contains(progress.meta_id.as_str()) {
                    seen.entry(progress.meta_id.clone()).or_default().insert(progress.video_id.clone());
                }
            }
        } else {
            for (indices, rows) in space.progress_for_many(ids) {
                let finished: HashSet<String> =
                    rows.into_iter().filter(|p| p.finished(watched)).map(|p| p.video_id).collect();
                if finished.is_empty() {
                    continue;
                }
                if let Some((&last, rest)) = indices.split_last() {
                    for &index in rest {
                        seen.insert(ids[index].clone(), finished.clone());
                    }
                    seen.insert(ids[last].clone(), finished);
                }
            }
        }
        seen
    }

    /// What comes out these days. Without `asks` it is what was known last time, which is there at once.
    pub async fn calendar(self: Arc<Self>, asks: bool) -> Vec<Due> {
        let today = today();
        let followed = self.followed();
        if followed.is_empty() {
            return Vec::new();
        }
        let ids: Vec<String> = followed.iter().map(|title| title.id.clone()).collect();
        let seen_by_show = self.seen_by_show(&ids);
        // Batch synchronous disk reads of cached metadata on the blocking pool.
        let catalog = self.catalog.clone();
        let kept = self
            .runtime
            .spawn_blocking(move || {
                followed
                    .into_iter()
                    .map(|title| {
                        let known = catalog.kept_title(title.kind, &title.id);
                        (title, known)
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();
        let empty = HashSet::new();
        let mut all = Vec::new();
        let mut stale = Vec::new();
        for (title, known) in kept {
            let is_old = known.as_ref().is_none_or(|(_, age)| *age > LASTS);
            if asks && is_old {
                stale.push((title, known.map(|(meta, _)| meta)));
            } else if let Some((meta, _)) = known {
                let seen = seen_by_show.get(&title.id).unwrap_or(&empty);
                all.extend(of_show(&meta, &title, today, seen));
            }
        }
        if !stale.is_empty() {
            let empty_ref = &empty;
            let fetched = futures::stream::iter(stale).map(|(title, fallback)| {
                let backend = self.clone();
                let seen_ref = &seen_by_show;
                async move {
                    let newer = backend.catalog.title(title.kind, &title.id).await.ok();
                    let Some(meta) = newer.or(fallback) else { return Vec::new() };
                    let seen = seen_ref.get(&title.id).unwrap_or(empty_ref);
                    of_show(&meta, &title, today, seen)
                }
            });
            all.extend(fetched.buffer_unordered(AT_ONCE).concat().await);
        }
        in_order(&mut all);
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_month_has_all_weeks_with_a_day_of_it() {
        let day = |day: &str| day.parse::<Day>().unwrap();
        assert_eq!(month(day("2026-12-24"), 0), day("2026-12-01"));
        assert_eq!(month(day("2026-12-24"), 1), day("2027-01-01"));
        assert_eq!(month(day("2027-01-31"), -2), day("2026-11-01"));
        let today = day("2026-12-24");
        for later in -14..14 {
            let first = month(today, later);
            let days: Vec<_> = weeks_of(first, today).flat_map(|later| week(today, later)).collect();
            assert!(days.len() % 7 == 0 && (28..=42).contains(&days.len()));
            let last = month(first, 1) - Days::new(1);
            assert!(days[..7].contains(&first) && days[days.len() - 7..].contains(&last));
        }
    }

    #[test]
    fn it_is_known_how_long_something_takes_to_come_out() {
        let now: DateTime<Utc> = "2026-12-24T12:00:00Z".parse().unwrap();
        let until = |released: &str| until_from(released, now);
        assert_eq!(until("2026-12-23T00:00:00.000Z"), None);
        assert_eq!(until("2026-12-24"), None, "a day without a time counts from its beginning");
        assert_eq!(until("2026-12-24T11:59:00Z"), None);
        assert_eq!(until("2026-12-24T12:30:00Z").as_deref(), Some("Today"));
        assert_eq!(until("2026-12-25T00:00:00.000Z").as_deref(), Some("Tomorrow"));
        assert_eq!(until("2027-01-03").as_deref(), Some("In 10 days"));
        assert_eq!(until("2027-05-03").as_deref(), Some("3 May 2027"));
        assert_eq!(until("soon"), None);
    }

    fn on(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn show(name: &str, episodes: &[(u32, u32, &str)]) -> (Meta, Title) {
        let videos: Vec<_> = episodes
            .iter()
            .map(|(season, episode, day)| {
                serde_json::json!({ "id": format!("{name}:{season}:{episode}"), "title": "", "season": season, "episode": episode, "released": day })
            })
            .collect();
        let meta: Meta =
            serde_json::from_value(serde_json::json!({ "id": name, "type": "series", "name": name, "videos": videos }))
                .unwrap();
        let title = Title::from_preview(meta.preview.clone());
        (meta, title)
    }

    #[test]
    fn what_comes_out_on_one_day_is_one_thing() {
        let (meta, title) = show(
            "a",
            &[
                (0, 1, "2026-12-24"),
                (1, 1, "2020-01-01"),
                (2, 1, "2026-12-20"),
                (2, 2, "2026-12-21"),
                (2, 3, "2026-12-26"),
                (2, 4, "2026-12-26T00:00:00.000Z"),
                (2, 5, "2027-08-01"),
                (2, 6, "soon"),
            ],
        );
        let seen = HashSet::from(["a:2:1".to_owned()]);
        let all = of_show(&meta, &title, on("2026-12-23"), &seen);
        let codes: Vec<_> = all.iter().map(|due| (due.code(), due.day)).collect();
        assert_eq!(
            codes,
            [
                ("S2 E1".to_owned(), on("2026-12-20")),
                ("S2 E2".to_owned(), on("2026-12-21")),
                ("S2 E3–4".to_owned(), on("2026-12-26"))
            ]
        );
        assert_eq!((all[2].title.season, all[2].at), (Some(2), None));
        assert_eq!([all[0].is_seen, all[1].is_seen], [true, false]);
    }

    #[test]
    fn a_week_has_its_days_wherever_it_begins() {
        let days = |first, later| week_from(first, on("2026-12-24"), later);
        assert_eq!([days(Weekday::Mon, 0)[0], days(Weekday::Mon, 0)[6]], [on("2026-12-21"), on("2026-12-27")]);
        assert_eq!(days(Weekday::Sun, 0)[0], on("2026-12-20"));
        assert_eq!(days(Weekday::Mon, 1)[0], on("2026-12-28"));
        assert_eq!(
            [words::span(on("2026-12-21"), on("2026-12-27")), words::span(on("2026-12-28"), on("2027-01-03"))],
            ["21 – 27 December", "28 December – 3 January"]
        );
    }

    #[test]
    fn what_has_a_time_comes_after_what_has_none() {
        let (one, first) = show("b", &[(1, 1, "2026-12-24T20:00:00Z"), (1, 2, "2026-12-25")]);
        let (other, second) = show("a", &[(3, 1, "2026-12-24")]);
        let mut all = [
            of_show(&one, &first, on("2026-12-24"), &HashSet::new()),
            of_show(&other, &second, on("2026-12-24"), &HashSet::new()),
        ]
        .concat();
        in_order(&mut all);
        assert_eq!(all.iter().map(Due::code).collect::<Vec<_>>(), ["S3 E1", "S1 E1", "S1 E2"]);
    }

    #[test]
    fn a_time_is_more_than_a_day() {
        assert_eq!(moment("2026-12-24"), Some((on("2026-12-24"), None)));
        assert_eq!(moment("2026-12-24T00:00:00.000Z"), Some((on("2026-12-24"), None)));
        assert_eq!(
            moment("2026-12-24T12:30:00+00:00").and_then(|(_, at)| at).map(|at| at.timestamp()),
            Some(1_798_115_400)
        );
        assert_eq!(moment("unknown"), None);
    }
}
