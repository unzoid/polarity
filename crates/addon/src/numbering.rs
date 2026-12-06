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

    let mut accept = |v: Video, v_day: Option<i64>, i: usize, used: &mut [bool]| {
        used[i] = true;
        let r = &imdb[i];
        if r.season != v.season || r.episode != v.episode {
            misaligned_seasons.insert(v.season);
        }
        out.push(merge_video(v, v_day, r, idx.days[i]));
    };
    for v in videos {
        let v_day = v.released.as_deref().and_then(day_number);
        match pick(&v, v_day, imdb, &idx, &used) {
            Some(i) => accept(v, v_day, i, &mut used),
            None => unmatched.push((v, v_day)),
        }
    }
    // Pass 2: pair leftover TMDB episodes against unused IMDb episodes by normalized title.
    let mut after_title: Vec<(Video, Option<i64>)> = Vec::new();
    if !unmatched.is_empty() {
        let by_title = build_title_index(imdb, &used);
        for (v, v_day) in unmatched {
            match pick_by_title(&v, v_day, imdb, &idx.days, &by_title, &used) {
                Some(i) => accept(v, v_day, i, &mut used),
                None => after_title.push((v, v_day)),
            }
        }
    }
    // Pass 1b: pair remaining dated episodes with 2–3 day broadcast/timezone drift when the
    // unused same-parity IMDb candidate is unique (and uncontested by another unmatched episode).
    let mut still_unmatched: Vec<Video> = Vec::new();
    if !after_title.is_empty() {
        let mut drift_picks: Vec<Option<usize>> = Vec::with_capacity(after_title.len());
        let mut target_counts: HashMap<usize, usize> = HashMap::new();
        for (v, v_day) in &after_title {
            let cand = v_day.and_then(|d| pick_unique_drift(v, d, imdb, &idx, &used));
            if let Some(i) = cand {
                *target_counts.entry(i).or_default() += 1;
            }
            drift_picks.push(cand);
        }
        for ((v, v_day), cand) in after_title.into_iter().zip(drift_picks) {
            match cand {
                Some(i) if !used[i] && target_counts.get(&i).copied() == Some(1) => accept(v, v_day, i, &mut used),
                _ => still_unmatched.push(v),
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
        let mut remaining_unmatched = false;
        for (slot, (v, &v_day)) in result.iter_mut().zip(videos.iter().zip(&days)) {
            if slot.is_some() {
                continue;
            }
            if let Some(i) = pick_by_title(v, v_day, imdb, &idx.days, &by_title, &used) {
                used[i] = true;
                *slot = Some(i);
            } else {
                remaining_unmatched = true;
            }
        }
        if remaining_unmatched {
            let mut drift_picks: Vec<Option<usize>> = Vec::with_capacity(videos.len());
            let mut target_counts: HashMap<usize, usize> = HashMap::new();
            for (slot, (v, &v_day)) in result.iter().zip(videos.iter().zip(&days)) {
                let cand = if slot.is_none() {
                    v_day.and_then(|d| pick_unique_drift(v, d, imdb, &idx, &used))
                } else {
                    None
                };
                if let Some(i) = cand {
                    *target_counts.entry(i).or_default() += 1;
                }
                drift_picks.push(cand);
            }
            for (slot, cand) in result.iter_mut().zip(drift_picks) {
                if slot.is_none() {
                    if let Some(i) = cand {
                        if !used[i] && target_counts.get(&i).copied() == Some(1) {
                            used[i] = true;
                            *slot = Some(i);
                        }
                    }
                }
            }
        }
    }
    result
}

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
                out.extend(ch.to_lowercase());
            }
        }
    }
    if out.len() < 4 || matches!(out.as_str(), "tba" | "tbd" | "tobeannounced") {
        return None;
    }
    if out.strip_prefix("episode").is_some_and(|r| r.bytes().all(|b| b.is_ascii_digit())) {
        return None;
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
    let gap = |i: usize| v_day.zip(imdb_days[i]).map(|(a, b)| (a - b).abs());
    by_title
        .get(&normalized_title(&v.title)?)?
        .as_slice()
        .iter()
        .copied()
        .filter(|&i| {
            !used[i]
                && (imdb[i].season == 0) == (v.season == 0)
                && gap(i).is_none_or(|g| g <= TITLE_MATCH_MAX_DAYS)
        })
        .min_by_key(|&i| (gap(i).unwrap_or(i64::MAX), imdb[i].season, imdb[i].episode))
}

fn pick_unique_drift(v: &Video, day: i64, imdb: &[Video], idx: &ImdbIndex, used: &[bool]) -> Option<usize> {
    let mut found: Option<usize> = None;
    for d in [day - EARLY_DAYS, day - 2, day + 2, day + EARLY_DAYS] {
        let Some(bucket) = idx.by_day.get(&d) else { continue };
        for &i in bucket.as_slice() {
            if used[i] || (imdb[i].season == 0) != (v.season == 0) {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(i);
        }
    }
    found
}

fn pick(v: &Video, v_day: Option<i64>, imdb: &[Video], idx: &ImdbIndex, used: &[bool]) -> Option<usize> {
    if let Some(day) = v_day {
        // Track best exact (season, episode) match (smallest IMDb index) and best nearby episode
        // requiring matching regular-vs-special parity so season 0 specials never steal regular IDs.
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
                    if (r.season == 0) != (v.season == 0) {
                        continue;
                    }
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
        // Several on one day (double episodes): closest date, then first in IMDb's order,
        // so a day's episodes pair up in order.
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
            ..Default::default()
        }
    }
    fn eps(rows: &[(u32, u32, Option<&str>, &str)]) -> Vec<Video> {
        rows.iter().map(|&(s, e, d, t)| ep(s, e, d, t)).collect()
    }
    fn ids(list: &[Video]) -> Vec<(&str, &str)> {
        list.iter().map(|v| (v.id.as_str(), v.title.as_str())).collect()
    }

    #[test]
    fn date_helpers_and_earliest() {
        for (iso, expected) in [
            ("1970-01-01", Some(0)),
            ("2000-03-01T00:00:00.000Z", Some(11_017)),
            ("2024-02-29", Some(19_782)),
            ("soon", None),
            ("2024-13-01", None),
        ] {
            assert_eq!(day_number(iso), expected, "{iso}");
        }
        let s = |d: &str| Some(d.to_owned());
        assert_eq!(earliest(s("2020-01-05"), s("2020-01-03T00:00:00.000Z")), s("2020-01-03T00:00:00.000Z"));
        assert_eq!(earliest(s("2020-01-03"), s("2020-01-05")), s("2020-01-03"));
        assert_eq!(earliest(s("soon"), s("2020-01-05")), s("2020-01-05"));
        assert_eq!(earliest(None, s("soon")), s("soon"));
    }

    #[test]
    fn renumber_aligns_dates_double_episodes_and_gaps() {
        // Same numbering keeps TMDB text and fills missing thumbnail from IMDb.
        let mut imdb = eps(&[
            (1, 1, Some("2020-01-01T00:00:00.000Z"), "Episode 1"),
            (1, 2, Some("2020-01-08T00:00:00.000Z"), "Episode 2"),
        ]);
        imdb[0].thumbnail = Some("imdb.jpg".into());
        let out = renumber(eps(&[(1, 1, Some("2020-01-01"), "Pilot"), (1, 2, Some("2020-01-08"), "Two")]), &imdb);
        assert_eq!(ids(&out), [("tt1:1:1", "Pilot"), ("tt1:1:2", "Two")]);
        assert_eq!(out[0].thumbnail.as_deref(), Some("imdb.jpg"));

        // TMDB two seasons of two onto IMDb one season of four (with 1-day timezone drift).
        let out = renumber(
            eps(&[
                (1, 1, Some("2020-01-01"), "A"),
                (1, 2, Some("2020-01-08"), "B"),
                (2, 1, Some("2020-07-01"), "C"),
                (2, 2, Some("2020-07-08"), "D"),
            ]),
            &eps(&[
                (1, 1, Some("2020-01-01"), "1"),
                (1, 2, Some("2020-01-08"), "2"),
                (1, 3, Some("2020-07-02"), "3"),
                (1, 4, Some("2020-07-08"), "4"),
            ]),
        );
        assert_eq!(ids(&out), [("tt1:1:1", "A"), ("tt1:1:2", "B"), ("tt1:1:3", "C"), ("tt1:1:4", "D")]);
        assert_eq!((out[2].season, out[2].episode), (1, 3));

        // Double episode days pair up in order.
        let out = renumber(
            eps(&[(1, 1, Some("2020-01-01"), "A"), (1, 2, Some("2020-01-01"), "B")]),
            &eps(&[(3, 7, Some("2020-01-01"), "x"), (3, 8, Some("2020-01-01"), "y")]),
        );
        assert_eq!(ids(&out), [("tt1:3:7", "A"), ("tt1:3:8", "B")]);

        // Undated falls back to numbers; disagreeing dates don't; streaming vs TV keeps earlier date.
        let out = renumber(
            eps(&[(1, 1, None, "A"), (1, 2, Some("2020-05-01"), "B"), (1, 3, Some("2020-05-08"), "C")]),
            &eps(&[(1, 1, Some("2020-04-24"), "1"), (1, 2, Some("2020-02-01"), "2"), (1, 3, None, "3")]),
        );
        assert_eq!(ids(&out), [("tt1:1:1", "A"), ("tt1:1:2", "2"), ("tt1:1:3", "C")]);

        let out = renumber(
            eps(&[(1, 1, Some("2020-01-03"), "A"), (1, 2, Some("2020-01-12"), "B")]),
            &eps(&[(1, 1, Some("2020-01-05T00:00:00.000Z"), "1"), (1, 2, Some("2020-01-09T00:00:00.000Z"), "2")]),
        );
        assert_eq!(ids(&out), [("tt1:1:1", "A"), ("tt1:1:2", "B")]);
        assert_eq!(
            (out[0].released.as_deref(), out[1].released.as_deref()),
            (Some("2020-01-03"), Some("2020-01-09T00:00:00.000Z"))
        );

        // Same numbers a week apart are different; one-sided episodes & empty IMDb preserved; matches once.
        assert_eq!(
            ids(&renumber(eps(&[(1, 2, Some("2020-01-01"), "B")]), &eps(&[(1, 2, Some("2020-01-08"), "2")]))),
            [("tt1:1:2", "2")]
        );
        let out = renumber(
            eps(&[(1, 1, Some("2020-01-01"), "A"), (1, 2, Some("2030-01-01"), "New")]),
            &eps(&[(0, 1, Some("2019-06-01"), "Special"), (1, 1, Some("2020-01-01"), "1")]),
        );
        assert_eq!(ids(&out), [("tt1:0:1", "Special"), ("tt1:1:1", "A"), ("tt1:1:2", "New")]);
        assert_eq!(ids(&renumber(eps(&[(2, 1, Some("2020-01-01"), "A")]), &[])), [("tt1:2:1", "A")]);
        assert_eq!(
            matches(
                &eps(&[(2, 1, Some("2020-07-01"), "C"), (1, 1, Some("2020-01-01"), "A"), (1, 1, None, "again")]),
                &eps(&[(1, 1, Some("2020-01-01"), "1"), (1, 2, Some("2020-07-02"), "2")]),
            ),
            [Some(1), Some(0), None]
        );
    }

    #[test]
    fn drifted_dates_pair_by_title_and_misaligned_seasons_never_leak() {
        let tmdb = eps(&[
            (1, 59, Some("2001-02-21"), "Harbor Ambush! The Secret Strategy!"),
            (1, 60, Some("2001-02-28"), "Through the Sky! The Ancient Legend!"),
            (4, 99, Some("2002-02-03"), "Desert Outpost! False Courage!"),
            (4, 100, Some("2002-02-10"), "Sands of Promise! The Vow!"),
            (4, 101, Some("2002-02-17"), "Showdown in a Heat Haze!"),
            (4, 126, Some("2002-09-15"), "Rain Falls on the Dunes!"),
            (4, 127, Some("2002-09-22"), "Completely Unrelated Translation"),
        ]);
        let imdb = eps(&[
            (4, 12, Some("2001-02-21"), "Harbor Ambush! The Secret Strategy!"),
            (4, 13, Some("2001-02-28"), "Through the Sky! The Ancient Legend!"),
            (7, 8, Some("2002-02-03"), "Desert Outpost! False Courage!"),
            (7, 9, Some("2002-02-19"), "Sands of Promise! The Vow!"),
            (7, 10, Some("2002-03-17"), "Showdown in a Heat Haze!"),
            (7, 35, Some("2002-09-18"), "Rain Falls on the Dunes!"),
            (7, 36, Some("2002-10-06"), "Parting Ways at Dawn!"),
        ]);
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
        assert_eq!(
            (out[3].released.as_deref(), out[4].released.as_deref(), out[5].released.as_deref()),
            (Some("2002-02-10"), Some("2002-02-17"), Some("2002-09-15"))
        );
    }

    #[test]
    fn specials_never_steal_regular_ids_and_unique_two_day_drift_matches() {
        // Same-day OVA (season 0) must not steal a regular episode's ID when seasons differ.
        let tmdb = eps(&[
            (1, 50, Some("2021-04-10"), "Regular Episode Fifty"),
            (0, 3, Some("2021-04-10"), "Bonus OVA"),
        ]);
        let imdb = eps(&[
            (0, 1, Some("2021-04-10"), "IMDb OVA"),
            (3, 5, Some("2021-04-10"), "IMDb Ep 5"),
        ]);
        let out = renumber(tmdb, &imdb);
        assert_eq!(ids(&out), [("tt1:0:1", "Bonus OVA"), ("tt1:3:5", "Regular Episode Fifty")]);

        // 2-day broadcast drift across misaligned seasons with slightly differing titles pairs uniquely via Pass 1b.
        let tmdb_drift = eps(&[(1, 13, Some("2020-04-05"), "The Hero"), (1, 14, Some("2020-04-12"), "Next Day")]);
        let imdb_drift = eps(&[(2, 1, Some("2020-04-07"), "Hero"), (2, 2, Some("2020-04-12"), "Next Day")]);
        let out_drift = renumber(tmdb_drift, &imdb_drift);
        assert_eq!(ids(&out_drift), [("tt1:2:1", "The Hero"), ("tt1:2:2", "Next Day")]);

        // TMDB Season 0 special listed BEFORE regular episode on same day (or matching title)
        // when IMDb only lists the regular episode must NEVER steal the regular episode's ID.
        let tmdb_special_first = eps(&[
            (0, 1, Some("2022-05-01"), "Recap Special"),
            (1, 5, Some("2022-05-01"), "The Real Fifth Episode"),
        ]);
        let imdb_only_regular = eps(&[(2, 5, Some("2022-05-01"), "IMDb Ep 5")]);
        let out_sp = renumber(tmdb_special_first, &imdb_only_regular);
        assert_eq!(ids(&out_sp), [("tt1:0:1", "Recap Special"), ("tt1:2:5", "The Real Fifth Episode")]);

        // Title-fallback pass must also enforce regular-vs-special parity.
        let tmdb_title_sp = eps(&[
            (0, 2, Some("2022-06-01"), "Grand Finale Preview"),
            (1, 12, Some("2022-06-05"), "Grand Finale Preview"),
        ]);
        let imdb_title_reg = eps(&[(1, 12, Some("2022-06-20"), "Grand Finale Preview")]);
        let out_title = renumber(tmdb_title_sp, &imdb_title_reg);
        assert_eq!(ids(&out_title), [("tt1:0:2", "Grand Finale Preview"), ("tt1:1:12", "Grand Finale Preview")]);
    }
}
