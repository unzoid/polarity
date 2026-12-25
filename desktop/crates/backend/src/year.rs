//! A year of watching, day by day.

use crate::backend::Backend;
use crate::calendar::{Day, today};
use crate::library::Progress;
use crate::many;
use crate::words::{self, list, t};
use chrono::{DateTime, Datelike, Days, Local};
use std::collections::HashMap;
use std::sync::PoisonError;

/// How many weeks are looked at, with the one that is not over.
pub const WEEKS: usize = 53;

/// What was seen on one day. An episode counts on the day it was seen last.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    pub films: usize,
    pub episodes: usize,
    pub seconds: f64,
}

impl Seen {
    /// How much that is, from 0 to 4. A film is as long as two episodes.
    pub fn level(&self) -> usize {
        match self.episodes + 2 * self.films {
            0 => 0,
            1 => 1,
            2..=3 => 2,
            4..=6 => 3,
            _ => 4,
        }
    }

    /// Such as `3 episodes and 1 film, 2 h 10 min`.
    pub fn words(&self) -> String {
        let mut both = Vec::new();
        if self.episodes > 0 {
            both.push(many!(self.episodes; "1 episode", "{} episodes"));
        }
        if self.films > 0 {
            both.push(many!(self.films; "1 film", "{} films"));
        }
        if both.is_empty() {
            return t("Nothing").to_owned();
        }
        let minutes = (self.seconds / 60.0).round() as u64;
        let time = match minutes {
            0 => String::new(),
            minutes => format!("{}{}", words::comma(), words::duration(minutes)),
        };
        format!("{}{time}", list(&both))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Year {
    /// A Monday.
    pub first: Day,
    /// Every day from the first one until today.
    pub days: Vec<Seen>,
    pub all: Seen,
    /// The most days after each other with something seen.
    pub run: usize,
}

impl Year {
    fn window(today: Day) -> (Day, Day, Vec<Seen>) {
        let monday = today - Days::new(today.weekday().num_days_from_monday().into());
        let first = monday - Days::new(7 * (WEEKS as u64 - 1));
        let days = vec![Seen::default(); (today - first).num_days() as usize + 1];
        (first, today, days)
    }

    fn finish(first: Day, days: Vec<Seen>) -> Self {
        let (mut all, mut run, mut now) = (Seen::default(), 0, 0);
        for day in &days {
            now = if day.level() > 0 { now + 1 } else { 0 };
            run = run.max(now);
            all = Seen {
                films: all.films + day.films,
                episodes: all.episodes + day.episodes,
                seconds: all.seconds + day.seconds,
            };
        }
        Self { first, days, all, run }
    }

    #[cfg(test)]
    fn of<'a>(all: impl Iterator<Item = &'a Progress>, watched: f64, today: Day) -> Self {
        let (first, today, mut days) = Self::window(today);
        let (min_ms, max_ms) = day_bounds_ms(first, today);
        for progress in all.filter(|progress| counts(progress, watched)) {
            let Some(ms) = valid_ms(progress.updated_at).filter(|ms| *ms >= min_ms && *ms <= max_ms) else { continue };
            let Some(day) = day_of_ms(ms).and_then(|day| usize::try_from((day - first).num_days()).ok()) else {
                continue;
            };
            let Some(seen) = days.get_mut(day) else { continue };
            if progress.ty == "movie" {
                seen.films += 1
            } else {
                seen.episodes += 1
            }
            seen.seconds += seconds(progress);
        }
        Self::finish(first, days)
    }

    pub fn day(&self, index: usize) -> Day {
        self.first + Days::new(index as u64)
    }

    pub fn on(&self, day: Day) -> Seen {
        usize::try_from((day - self.first).num_days())
            .ok()
            .and_then(|index| self.days.get(index))
            .copied()
            .unwrap_or_default()
    }
}

fn counts(progress: &Progress, watched: f64) -> bool {
    progress.finished(watched) || progress.started()
}

const DAY_MS: i64 = 86_400_000;

fn valid_ms(updated_at: u64) -> Option<i64> {
    i64::try_from(updated_at).ok().filter(|moment| *moment > 0)
}

/// Coarse UTC epoch-ms bounds padded by 1 day on each side (covers UTC-12..UTC+14 and DST shifts)
/// so entries outside the range skip OS local timezone conversion.
fn day_bounds_ms(first: Day, last: Day) -> (i64, i64) {
    let start = first.and_hms_opt(0, 0, 0).map_or(0, |dt| dt.and_utc().timestamp_millis());
    let end = last.and_hms_opt(23, 59, 59).map_or(i64::MAX, |dt| dt.and_utc().timestamp_millis());
    (start.saturating_sub(DAY_MS), end.saturating_add(DAY_MS + 999))
}

fn day_of_ms(moment: i64) -> Option<Day> {
    Some(DateTime::from_timestamp_millis(moment)?.with_timezone(&Local).date_naive())
}

/// What was only marked as seen has a length of one second or none, and says nothing about time.
fn seconds(progress: &Progress) -> f64 {
    const LONGEST: f64 = 24.0 * 60.0 * 60.0;
    if progress.duration > 1.0 { progress.position.clamp(0.0, progress.duration.min(LONGEST)) } else { 0.0 }
}

/// The last thing seen of each title, the newest first, with how many of its episodes were seen that day.
fn on_day<'a>(all: impl Iterator<Item = &'a Progress>, watched: f64, day: Day) -> Vec<(Progress, usize)> {
    let (min_ms, max_ms) = day_bounds_ms(day, day);
    let mut titles: HashMap<&str, (&Progress, usize)> = HashMap::new();
    for progress in all.filter(|progress| counts(progress, watched)) {
        let Some(ms) = valid_ms(progress.updated_at).filter(|ms| *ms >= min_ms && *ms <= max_ms) else { continue };
        if day_of_ms(ms) != Some(day) {
            continue;
        }
        let (last, count) = titles.entry(&progress.meta_id).or_insert((progress, 0));
        *count += 1;
        if progress.updated_at > last.updated_at {
            *last = progress;
        }
    }
    let mut titles: Vec<_> = titles.into_values().map(|(progress, count)| (progress.clone(), count)).collect();
    titles.sort_by(|(one, _), (other, _)| (other.updated_at, &other.meta_id).cmp(&(one.updated_at, &one.meta_id)));
    titles
}

impl Backend {
    pub fn year(&self) -> Year {
        let (first, today, mut days) = Year::window(today());
        let (min_ms, max_ms) = day_bounds_ms(first, today);
        let entries: Vec<(bool, i64, f64)> = {
            let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
            let watched = store.data.settings.watched_fraction();
            store
                .data
                .space()
                .into_iter()
                .flat_map(|space| space.progress.values())
                .filter_map(|progress| {
                    if !counts(progress, watched) {
                        return None;
                    }
                    let ms = valid_ms(progress.updated_at).filter(|ms| *ms >= min_ms && *ms <= max_ms)?;
                    Some((progress.ty == "movie", ms, seconds(progress)))
                })
                .collect()
        };
        for (is_movie, ms, secs) in entries {
            let Some(day) = day_of_ms(ms).and_then(|day| usize::try_from((day - first).num_days()).ok()) else {
                continue;
            };
            let Some(seen) = days.get_mut(day) else { continue };
            if is_movie {
                seen.films += 1
            } else {
                seen.episodes += 1
            }
            seen.seconds += secs;
        }
        Year::finish(first, days)
    }

    /// What was seen on a day, one for each title.
    pub fn seen_on(&self, day: Day) -> Vec<(Progress, usize)> {
        let (min_ms, max_ms) = day_bounds_ms(day, day);
        let (candidates, watched): (Vec<Progress>, f64) = {
            let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
            let watched = store.data.settings.watched_fraction();
            let candidates = store
                .data
                .space()
                .into_iter()
                .flat_map(|space| space.progress.values())
                .filter(|progress| {
                    counts(progress, watched)
                        && valid_ms(progress.updated_at).is_some_and(|ms| ms >= min_ms && ms <= max_ms)
                })
                .cloned()
                .collect();
            (candidates, watched)
        };
        on_day(candidates.iter(), watched, day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, TimeZone as _};

    fn on(month: u32, day: u32) -> Day {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }

    fn seen(title: &str, ty: &str, episode: Option<u32>, part: f64, day: Day, hour: u32) -> Progress {
        let moment = Local.from_local_datetime(&day.and_hms_opt(hour, 0, 0).unwrap()).unwrap();
        Progress {
            meta_id: title.into(),
            video_id: format!("{title}:{episode:?}"),
            ty: ty.into(),
            name: title.into(),
            background: None,
            poster: None,
            season: episode.map(|_| 1),
            episode,
            episode_title: None,
            stream: None,
            position: part * 3600.0,
            duration: 3600.0,
            updated_at: moment.timestamp_millis() as u64,
        }
    }

    #[test]
    fn a_year_counts_what_was_seen_on_each_day() {
        // A Wednesday.
        let today = on(12, 23);
        let marked = Progress { position: 1.0, duration: 1.0, ..seen("b", "series", Some(9), 1.0, on(12, 22), 9) };
        let all = [
            seen("a", "movie", None, 1.0, today, 20),
            seen("b", "series", Some(1), 1.0, on(12, 22), 1),
            seen("b", "series", Some(2), 0.5, on(12, 22), 23),
            marked,
            seen("c", "series", Some(1), 1.0, on(12, 20), 12),
            // Too short to count, too old, and from a clock that was ahead.
            seen("d", "movie", None, 0.005, today, 20),
            seen("e", "movie", None, 1.0, NaiveDate::from_ymd_opt(2025, 12, 1).unwrap(), 12),
            seen("f", "movie", None, 1.0, on(12, 24), 12),
        ];
        let year = Year::of(all.iter(), 0.92, today);
        assert_eq!(
            (year.first, year.first.weekday()),
            (NaiveDate::from_ymd_opt(2025, 12, 22).unwrap(), chrono::Weekday::Mon)
        );
        assert_eq!((year.days.len(), year.day(year.days.len() - 1)), (52 * 7 + 3, today));
        assert_eq!(year.on(on(12, 22)), Seen { films: 0, episodes: 3, seconds: 5400.0 });
        assert_eq!(year.on(on(12, 22)).words(), "3 episodes, 1 h 30 min");
        assert_eq!(year.on(on(12, 21)).words(), "Nothing");
        assert_eq!((year.all, year.run), (Seen { films: 1, episodes: 4, seconds: 12_600.0 }, 2));
        assert_eq!(year.on(on(12, 24)), Seen::default());

        let titles: Vec<_> =
            on_day(all.iter(), 0.92, on(12, 22)).into_iter().map(|(last, count)| (last.episode, count)).collect();
        assert_eq!(titles, [(Some(2), 3)]);
    }

    #[test]
    fn a_day_with_more_is_darker() {
        let level = |films, episodes| Seen { films, episodes, seconds: 0.0 }.level();
        assert_eq!([level(0, 0), level(0, 1), level(1, 0), level(1, 2), level(0, 24)], [0, 1, 2, 3, 4]);
        assert_eq!(Seen { films: 1, episodes: 1, seconds: 7200.0 }.words(), "1 episode and 1 film, 2 h");
    }
}
