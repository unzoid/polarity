//! One episode numbering for every `tt…` show: IMDb's, as Cinemeta lists it.
//!
//! TMDB numbers seasons its own way for many shows (anime above all), so
//! `tt…:2:5` from TMDB and from Cinemeta can be different episodes. Stream
//! addons look episodes up by IMDb numbering, and progress is stored under the
//! video id, so the index keeps TMDB's titles, stills and overviews but gives
//! each episode the id IMDb has for it (docs/anime-identity.md, step 6).
//!
//! Episodes are matched by air date, which survives every numbering scheme;
//! the season/episode numbers only decide between episodes of the same day,
//! or stand in when one side has no date or the dates are a few days apart.

use std::collections::{HashMap, HashSet};

use crate::Video;

/// How far apart the same season and episode may be dated and still match;
/// under half a week, so a weekly show's neighbours never do.
const EARLY_DAYS: i64 = 3;
/// Maximum air-date difference when pairing leftover episodes by exact normalized title.
/// Cinemeta/IMDb dates on long-running anime are occasionally a few weeks off TMDB's.
const TITLE_MATCH_MAX_DAYS: i64 = 45;

/// TMDB's `videos` renumbered onto IMDb's (`imdb`, from Cinemeta).
///
/// * A TMDB episode aired within a day of an IMDb one takes that one's id,
///   season and episode; its own title, still, overview and rating stay.
/// * Failing that, the same season and episode up to [`EARLY_DAYS`] apart
///   match: one side often has the streaming release, the other the later TV
///   date. The merged episode carries the earlier of the two dates.
/// * Without a usable date on either side, the same season and episode match.
/// * Any remaining TMDB episode is paired with an unused IMDb episode that has
///   the same normalized title (within [`TITLE_MATCH_MAX_DAYS`] when both are
///   dated), catching shows whose Cinemeta dates drifted by more than a day.
/// * IMDb episodes nothing matched are added as Cinemeta has them, so every
///   episode an addon can resolve is listed.
/// * A TMDB episode nothing matched stays under its own numbers only when its
///   TMDB season aligns with IMDb's numbering and IMDb doesn't use that id for
///   another episode: otherwise it is left out rather than dumped into the
///   wrong IMDb season (e.g. TMDB S4 absolute ep 100 landing inside IMDb S4).
///
/// The result is ordered by season and episode.
/// Inline single-entry bucket: 99% of air-date and (season, episode) buckets have one entry,
/// avoiding thousands of single-element `Vec<usize>` heap allocations on long series.
enum Bucket {
    One(usize),
    Many(Vec<usize>),
}

impl Bucket {
    fn push(&mut self, i: usize) {
        match self {
            Self::One(first) => *self = Self::Many(vec![*first, i]),
            Self::Many(v) => v.push(i),
        }
    }

    fn as_slice(&self) -> &[usize] {
        match self {
            Self::One(i) => std::slice::from_ref(i),
            Self::Many(v) => v.as_slice(),
        }
    }
}

struct ImdbIndex {
    days: Vec<Option<i64>>,
    by_day: HashMap<i64, Bucket>,
    by_num: HashMap<(u32, u32), Bucket>,
}

impl ImdbIndex {
    fn new(imdb: &[Video]) -> Self {
        let mut days = Vec::with_capacity(imdb.len());
        let mut by_day: HashMap<i64, Bucket> = HashMap::with_capacity(imdb.len());
        let mut by_num: HashMap<(u32, u32), Bucket> = HashMap::with_capacity(imdb.len());
        for (i, r) in imdb.iter().enumerate() {
            let d = r.released.as_deref().and_then(day_number);
            days.push(d);
            if let Some(day) = d {
                by_day.entry(day).and_modify(|b| b.push(i)).or_insert(Bucket::One(i));
            }
            by_num.entry((r.season, r.episode)).and_modify(|b| b.push(i)).or_insert(Bucket::One(i));
        }
        Self { days, by_day, by_num }
    }
}

/// Built lazily only when Pass 1 leaves unmatched episodes, indexing only unused IMDb entries.
fn build_title_index(imdb: &[Video], used: &[bool]) -> HashMap<String, Bucket> {
    let unused = used.iter().filter(|&&u| !u).count();
    let mut by_title: HashMap<String, Bucket> = HashMap::with_capacity(unused);
    for (i, r) in imdb.iter().enumerate() {
        if used[i] {
            continue;
        }
        if let Some(norm) = normalized_title(&r.title) {
            by_title.entry(norm).and_modify(|b| b.push(i)).or_insert(Bucket::One(i));
        }
    }
    by_title
}

pub fn renumber(videos: Vec<Video>, imdb: &[Video]) -> Vec<Video> {
    if imdb.is_empty() {
        return videos;
    }
    let idx = ImdbIndex::new(imdb);
    let mut used = vec![false; imdb.len()];
    let mut out = Vec::with_capacity(imdb.len().max(videos.len()));
    let mut unmatched: Vec<(Video, Option<i64>)> = Vec::new();
    // TMDB seasons whose matched episodes mapped onto a different IMDb season or episode number.
    let mut misaligned_seasons: HashSet<u32> = HashSet::new();

    for v in videos {
        let v_day = v.released.as_deref().and_then(day_number);
        match pick(&v, v_day, imdb, &idx, &used) {
            Some(i) => {
                used[i] = true;
                let r = &imdb[i];
                if r.season != v.season || r.episode != v.episode {
                    misaligned_seasons.insert(v.season);
                }
                out.push(merge_video(v, v_day, r, idx.days[i]));
            }
            None => unmatched.push((v, v_day)),
        }
    }

    // Pass 2: pair leftover TMDB episodes against unused IMDb episodes by normalized title.
    let mut still_unmatched: Vec<Video> = Vec::new();
    if !unmatched.is_empty() {
        let by_title = build_title_index(imdb, &used);
        for (v, v_day) in unmatched {
            match pick_by_title(&v, v_day, imdb, &idx.days, &by_title, &used) {
                Some(i) => {
                    used[i] = true;
                    let r = &imdb[i];
                    if r.season != v.season || r.episode != v.episode {
                        misaligned_seasons.insert(v.season);
                    }
                    out.push(merge_video(v, v_day, r, idx.days[i]));
                }
                None => still_unmatched.push(v),
            }
        }
    }

    out.extend(imdb.iter().zip(&used).filter(|(_, u)| !**u).map(|(r, _)| r.clone()));
    if !still_unmatched.is_empty() {
        let taken: HashSet<&str> = imdb.iter().map(|r| r.id.as_str()).collect();
        out.extend(
            still_unmatched
                .into_iter()
                .filter(|v| !taken.contains(v.id.as_str()) && !misaligned_seasons.contains(&v.season)),
        );
    }
    if !out.windows(2).all(|w| (w[0].season, w[0].episode) <= (w[1].season, w[1].episode)) {
        out.sort_by_key(|v| (v.season, v.episode));
    }
    out
}

fn merge_video(v: Video, v_day: Option<i64>, r: &Video, r_day: Option<i64>) -> Video {
    Video {
        id: r.id.clone(),
        season: r.season,
        episode: r.episode,
        released: earliest_with_days(v.released, v_day, r.released.as_deref(), r_day),
        thumbnail: v.thumbnail.or_else(|| r.thumbnail.clone()),
        overview: v.overview.or_else(|| r.overview.clone()),
        rating: v.rating.or_else(|| r.rating.clone()),
        title: v.title,
    }
}

/// Which of `imdb` each of `videos` is, by the rules [`renumber`] matches by; `None` where nothing
/// matches. Each of `imdb` is taken at most once, in the order `videos` come. Used to find the
/// episodes another list (an episode order) names in an already renumbered one.
pub fn matches(videos: &[Video], imdb: &[Video]) -> Vec<Option<usize>> {
    if imdb.is_empty() {
        return vec![None; videos.len()];
    }
    let idx = ImdbIndex::new(imdb);
    let mut used = vec![false; imdb.len()];
    let mut result: Vec<Option<usize>> = Vec::with_capacity(videos.len());
    let mut days: Vec<Option<i64>> = Vec::with_capacity(videos.len());
    let mut any_unmatched = false;
    for v in videos {
        let v_day = v.released.as_deref().and_then(day_number);
        days.push(v_day);
        let found = pick(v, v_day, imdb, &idx, &used);
        if let Some(i) = found {
            used[i] = true;
        } else {
            any_unmatched = true;
        }
        result.push(found);
    }
    if any_unmatched {
        let by_title = build_title_index(imdb, &used);
        for (slot, (v, &v_day)) in result.iter_mut().zip(videos.iter().zip(&days)) {
            if slot.is_some() {
                continue;
            }
            if let Some(i) = pick_by_title(v, v_day, imdb, &idx.days, &by_title, &used) {
                used[i] = true;
                *slot = Some(i);
            }
        }
    }
    result
}

/// Normalized alphanumeric title for fallback pairing; `None` for blank, very short, or generic
/// placeholder titles (`"Episode 1"`, `"TBA"`…) that would falsely pair unrelated episodes.
fn normalized_title(title: &str) -> Option<String> {
    let mut out = String::with_capacity(title.len());
    if title.is_ascii() {
        for &b in title.as_bytes() {
            if b.is_ascii_alphanumeric() {
                out.push(b.to_ascii_lowercase() as char);
            }
        }
    } else {
        for ch in title.chars() {
            if ch.is_alphanumeric() {
                for lc in ch.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    if out.len() < 4 || out == "tba" || out == "tbd" || out == "tobeannounced" {
        return None;
    }
    if let Some(rest) = out.strip_prefix("episode") {
        if rest.is_empty() || rest.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    Some(out)
}

/// Fallback match against unused IMDb episodes with the same normalized title.
fn pick_by_title(
    v: &Video,
    v_day: Option<i64>,
    imdb: &[Video],
    imdb_days: &[Option<i64>],
    by_title: &HashMap<String, Bucket>,
    used: &[bool],
) -> Option<usize> {
    let norm = normalized_title(&v.title)?;
    let candidates = by_title.get(&norm)?.as_slice();
    candidates
        .iter()
        .copied()
        .filter(|&i| {
            if used[i] {
                return false;
            }
            match (v_day, imdb_days[i]) {
                (Some(a), Some(b)) => (a - b).abs() <= TITLE_MATCH_MAX_DAYS,
                _ => true,
            }
        })
        .min_by_key(|&i| {
            let gap = match (v_day, imdb_days[i]) {
                (Some(a), Some(b)) => (a - b).abs(),
                _ => i64::MAX,
            };
            (gap, imdb[i].season, imdb[i].episode)
        })
}

/// Which unused IMDb episode is `v`?
fn pick(v: &Video, v_day: Option<i64>, imdb: &[Video], idx: &ImdbIndex, used: &[bool]) -> Option<usize> {
    if let Some(day) = v_day {
        // Track best exact (season, episode) match (smallest IMDb index) and best nearby episode
        // by `(gap, season, episode, i)` directly on the stack — zero heap allocation per episode.
        let mut exact_num: Option<usize> = None;
        let mut best_near: Option<(i64, u32, u32, usize)> = None;
        for d in [day - 1, day, day + 1] {
            if let Some(bucket) = idx.by_day.get(&d) {
                let gap = (d - day).abs();
                for &i in bucket.as_slice() {
                    if used[i] {
                        continue;
                    }
                    let r = &imdb[i];
                    if r.season == v.season && r.episode == v.episode {
                        exact_num = Some(exact_num.map_or(i, |prev| prev.min(i)));
                    }
                    let key = (gap, r.season, r.episode, i);
                    if best_near.is_none_or(|prev| key < prev) {
                        best_near = Some(key);
                    }
                }
            }
        }
        if let Some(i) = exact_num {
            return Some(i);
        }
        // Several on one day (double episodes): the closest date, then the
        // first in IMDb's order, so a day's episodes pair up in order.
        if let Some((_, _, _, i)) = best_near {
            return Some(i);
        }
        // Dated here; only the same numbers a few days off, or undated, can still be it.
        return idx
            .by_num
            .get(&(v.season, v.episode))?
            .as_slice()
            .iter()
            .copied()
            .find(|&i| !used[i] && idx.days[i].is_none_or(|d| (d - day).abs() <= EARLY_DAYS));
    }
    idx.by_num.get(&(v.season, v.episode))?.as_slice().iter().copied().find(|&i| !used[i])
}

fn earliest_with_days(a: Option<String>, a_day: Option<i64>, b: Option<&str>, b_day: Option<i64>) -> Option<String> {
    match (a_day, b_day) {
        (Some(x), Some(y)) if y < x => b.map(str::to_owned),
        (Some(_), _) => a,
        (None, Some(_)) => b.map(str::to_owned),
        (None, None) => a.or_else(|| b.map(str::to_owned)),
    }
}

/// The earlier of two air dates; a date that doesn't parse loses to one that does.
#[cfg(test)]
fn earliest(a: Option<String>, b: Option<String>) -> Option<String> {
    let ad = a.as_deref().and_then(day_number);
    let bd = b.as_deref().and_then(day_number);
    earliest_with_days(a, ad, b.as_deref(), bd)
}

/// Days since 1970-01-01 of an ISO date or date-time (`2008-01-20`,
/// `2008-01-20T00:00:00.000Z`); only the date part counts.
fn day_number(iso: &str) -> Option<i64> {
    let b = iso.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let d2 = |hi: u8, lo: u8| -> Option<i64> {
        if hi.is_ascii_digit() && lo.is_ascii_digit() {
            Some(((hi - b'0') as i64) * 10 + (lo - b'0') as i64)
        } else {
            None
        }
    };
    let y = d2(b[0], b[1])? * 100 + d2(b[2], b[3])?;
    let m = d2(b[5], b[6])?;
    let d = d2(b[8], b[9])?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(season: u32, episode: u32, released: Option<&str>, title: &str) -> Video {
        Video {
            id: format!("tt1:{season}:{episode}"),
            title: title.into(),
            season,
            episode,
            released: released.map(Into::into),
            thumbnail: None,
            overview: None,
            rating: None,
        }
    }

    fn ids(list: &[Video]) -> Vec<(&str, &str)> {
        list.iter().map(|v| (v.id.as_str(), v.title.as_str())).collect()
    }

    #[test]
    fn days() {
        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2000-03-01T00:00:00.000Z"), Some(11_017));
        assert_eq!(day_number("2024-02-29"), Some(19_782));
        assert_eq!(day_number("soon"), None);
        assert_eq!(day_number("2024-13-01"), None);
    }

    #[test]
    fn same_numbering_changes_nothing_but_keeps_tmdb_text() {
        let tmdb = vec![ep(1, 1, Some("2020-01-01"), "Pilot"), ep(1, 2, Some("2020-01-08"), "Two")];
        let mut imdb = vec![
            ep(1, 1, Some("2020-01-01T00:00:00.000Z"), "Episode 1"),
            ep(1, 2, Some("2020-01-08T00:00:00.000Z"), "Episode 2"),
        ];
        imdb[0].thumbnail = Some("imdb.jpg".into());
        let out = renumber(tmdb, &imdb);
        assert_eq!(ids(&out), [("tt1:1:1", "Pilot"), ("tt1:1:2", "Two")]);
        assert_eq!(out[0].thumbnail.as_deref(), Some("imdb.jpg"), "fills what TMDB lacks");
    }

    #[test]
    fn tmdb_seasons_split_onto_imdb_one_long_season() {
        // TMDB: two seasons of two; IMDb: one season of four.
        let tmdb = vec![
            ep(1, 1, Some("2020-01-01"), "A"),
            ep(1, 2, Some("2020-01-08"), "B"),
            ep(2, 1, Some("2020-07-01"), "C"),
            ep(2, 2, Some("2020-07-08"), "D"),
        ];
        let imdb = vec![
            ep(1, 1, Some("2020-01-01"), "1"),
            ep(1, 2, Some("2020-01-08"), "2"),
            ep(1, 3, Some("2020-07-02"), "3"), // a day later: time zones
            ep(1, 4, Some("2020-07-08"), "4"),
        ];
        let out = renumber(tmdb, &imdb);
        assert_eq!(ids(&out), [("tt1:1:1", "A"), ("tt1:1:2", "B"), ("tt1:1:3", "C"), ("tt1:1:4", "D")]);
        assert_eq!((out[2].season, out[2].episode), (1, 3));
    }

    #[test]
    fn double_episode_days_pair_up_in_order() {
        let tmdb = vec![ep(1, 1, Some("2020-01-01"), "A"), ep(1, 2, Some("2020-01-01"), "B")];
        let imdb = vec![ep(3, 7, Some("2020-01-01"), "x"), ep(3, 8, Some("2020-01-01"), "y")];
        assert_eq!(ids(&renumber(tmdb, &imdb)), [("tt1:3:7", "A"), ("tt1:3:8", "B")]);
    }

    #[test]
    fn undated_falls_back_to_numbers_but_dates_that_disagree_do_not() {
        let tmdb = vec![ep(1, 1, None, "A"), ep(1, 2, Some("2020-05-01"), "B"), ep(1, 3, Some("2020-05-08"), "C")];
        let imdb = vec![ep(1, 1, Some("2020-04-24"), "1"), ep(1, 2, Some("2020-02-01"), "2"), ep(1, 3, None, "3")];
        let out = renumber(tmdb, &imdb);
        // A has no date: same numbers. B's date matches nothing and IMDb's 1:2
        // is another episode: B is left out, 1:2 listed as IMDb has it. C: IMDb's
        // 1:3 has no date, so the numbers decide.
        assert_eq!(ids(&out), [("tt1:1:1", "A"), ("tt1:1:2", "2"), ("tt1:1:3", "C")]);
    }

    #[test]
    fn released_early_on_streaming_matches_the_later_tv_date_and_keeps_the_earlier() {
        // TMDB has the Friday streaming release, IMDb the Sunday broadcast; and the other way round.
        let tmdb = vec![ep(1, 1, Some("2020-01-03"), "A"), ep(1, 2, Some("2020-01-12"), "B")];
        let imdb =
            vec![ep(1, 1, Some("2020-01-05T00:00:00.000Z"), "1"), ep(1, 2, Some("2020-01-09T00:00:00.000Z"), "2")];
        let out = renumber(tmdb, &imdb);
        assert_eq!(ids(&out), [("tt1:1:1", "A"), ("tt1:1:2", "B")]);
        assert_eq!(out[0].released.as_deref(), Some("2020-01-03"));
        assert_eq!(out[1].released.as_deref(), Some("2020-01-09T00:00:00.000Z"));
    }

    #[test]
    fn same_numbers_a_week_apart_are_different_episodes() {
        let tmdb = vec![ep(1, 2, Some("2020-01-01"), "B")];
        let imdb = vec![ep(1, 2, Some("2020-01-08"), "2")];
        assert_eq!(ids(&renumber(tmdb, &imdb)), [("tt1:1:2", "2")]);
    }

    #[test]
    fn the_earlier_date_wins() {
        let s = |d: &str| Some(d.to_owned());
        assert_eq!(earliest(s("2020-01-05"), s("2020-01-03T00:00:00.000Z")), s("2020-01-03T00:00:00.000Z"));
        assert_eq!(earliest(s("2020-01-03"), s("2020-01-05")), s("2020-01-03"));
        assert_eq!(earliest(s("soon"), s("2020-01-05")), s("2020-01-05"));
        assert_eq!(earliest(None, s("soon")), s("soon"));
    }

    #[test]
    fn episodes_only_one_side_has_are_kept() {
        let tmdb = vec![ep(1, 1, Some("2020-01-01"), "A"), ep(1, 2, Some("2030-01-01"), "New")];
        let imdb = vec![ep(0, 1, Some("2019-06-01"), "Special"), ep(1, 1, Some("2020-01-01"), "1")];
        assert_eq!(ids(&renumber(tmdb, &imdb)), [("tt1:0:1", "Special"), ("tt1:1:1", "A"), ("tt1:1:2", "New")]);
    }

    #[test]
    fn matches_finds_each_episode_once() {
        let imdb = vec![ep(1, 1, Some("2020-01-01"), "1"), ep(1, 2, Some("2020-07-02"), "2")];
        let tmdb = vec![ep(2, 1, Some("2020-07-01"), "C"), ep(1, 1, Some("2020-01-01"), "A"), ep(1, 1, None, "again")];
        assert_eq!(matches(&tmdb, &imdb), [Some(1), Some(0), None]);
    }

    #[test]
    fn nothing_from_imdb_keeps_tmdb() {
        let tmdb = vec![ep(2, 1, Some("2020-01-01"), "A")];
        assert_eq!(ids(&renumber(tmdb, &[])), [("tt1:2:1", "A")]);
    }

    #[test]
    fn drifted_dates_pair_by_title_and_misaligned_seasons_never_leak() {
        // Long-running anime pattern: IMDb S4 has eps 1..13 and S7 starts a later arc,
        // while TMDB S4 holds that later arc under absolute episode numbers (99, 100, 101, 126)
        // with IMDb air dates off by 3..28 days on a few episodes.
        let tmdb = vec![
            ep(1, 59, Some("2001-02-21"), "Harbor Ambush! The Secret Strategy!"),
            ep(1, 60, Some("2001-02-28"), "Through the Sky! The Ancient Legend!"),
            ep(4, 99, Some("2002-02-03"), "Desert Outpost! False Courage!"),
            ep(4, 100, Some("2002-02-10"), "Sands of Promise! The Vow!"),
            ep(4, 101, Some("2002-02-17"), "Showdown in a Heat Haze!"),
            ep(4, 126, Some("2002-09-15"), "Rain Falls on the Dunes!"),
            // Even an episode with both a different title and a drifted date must never leak into IMDb S4.
            ep(4, 127, Some("2002-09-22"), "Completely Unrelated Translation"),
        ];
        let imdb = vec![
            ep(4, 12, Some("2001-02-21"), "Harbor Ambush! The Secret Strategy!"),
            ep(4, 13, Some("2001-02-28"), "Through the Sky! The Ancient Legend!"),
            ep(7, 8, Some("2002-02-03"), "Desert Outpost! False Courage!"),
            ep(7, 9, Some("2002-02-19"), "Sands of Promise! The Vow!"), // 9 days off
            ep(7, 10, Some("2002-03-17"), "Showdown in a Heat Haze!"),  // 28 days off
            ep(7, 35, Some("2002-09-18"), "Rain Falls on the Dunes!"),  // 3 days off
            ep(7, 36, Some("2002-10-06"), "Parting Ways at Dawn!"),
        ];

        let out = renumber(tmdb, &imdb);
        assert_eq!(
            ids(&out),
            [
                ("tt1:4:12", "Harbor Ambush! The Secret Strategy!"),
                ("tt1:4:13", "Through the Sky! The Ancient Legend!"),
                ("tt1:7:8", "Desert Outpost! False Courage!"),
                ("tt1:7:9", "Sands of Promise! The Vow!"),
                ("tt1:7:10", "Showdown in a Heat Haze!"),
                ("tt1:7:35", "Rain Falls on the Dunes!"),
                ("tt1:7:36", "Parting Ways at Dawn!"),
            ]
        );
        // Earlier TMDB dates win on the title-matched episodes.
        assert_eq!(out[3].released.as_deref(), Some("2002-02-10"));
        assert_eq!(out[4].released.as_deref(), Some("2002-02-17"));
        assert_eq!(out[5].released.as_deref(), Some("2002-09-15"));
    }
}
